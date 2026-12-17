use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::apply::{self, Change, EffectsFor, Pick};
use crate::dota::{DotaInstall, GameVersion, MOD_FOLDER};
use crate::error::{Error, Result, VERIFY_HINT};
use crate::hash::{FxHashMap, FxHashSet};
use crate::heroes::{HeroFiles, UnitFiles};
use crate::items::ItemsGame;
use crate::loadout::{Loadout, same_picks};
use crate::resource::{self, Wholeness};
use crate::shop_builds::ShopBuilds;
use crate::signatures::{self, Signatures};
use crate::vpk::{self, Archive, NewFile, PackFile};
use crate::{aseq, bodies, effects, fsutil, gameinfo, map_effect, process, sounds, trails, trees};

pub const ITEMS_GAME: &str = "scripts/items/items_game.txt";

const REWRITE_RULES: u32 = 25;

const BRANCH_FILE: &str = "gameinfo_branchspecific.gi";

#[derive(Clone, Debug)]
pub struct Engine {
    pub dota: DotaInstall,
    pub data_dir: PathBuf,
    pub refuse_while_running: bool,
}

#[derive(Debug)]
pub struct Applied {
    pub changes: Vec<Change>,
    pub missing_files: Vec<String>,
    pub package_len: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub gameinfo_restored: bool,
    pub signatures_restored: bool,
    pub package_removed: bool,
    pub notes: Vec<Note>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Note {
    #[error("gameinfo_branchspecific.gi still differs from the file Valve shipped; this app did not make that change. {VERIFY_HINT}")]
    BranchNotValves,
    #[error("dota.signatures has extra lines that belong to another tool's change; they were left alone.")]
    OtherToolsLines,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModState {
    Off,
    On,
    NeedsRepair(String),
    ChangedByOther(String),
}

pub const UNDECLARED: &str = "dota.signatures does not declare the edited file (a Dota update resets it)";
pub const LEFTOVER: &str = "dota.signatures has a leftover line";

impl ModState {
    pub fn is_half_undone(&self) -> bool {
        matches!(self, ModState::NeedsRepair(why) if why == UNDECLARED || why == LEFTOVER)
    }
}

#[derive(Debug)]
pub struct Status {
    pub version: GameVersion,
    pub running: bool,
    pub state: ModState,
    pub picks: Vec<Pick>,
    pub effects_for: EffectsFor,
    pub package_is_current: bool,
    pub steam_busy: bool,
    pub applied_build: String,
    pub shop_builds_tag: String,
}

impl Status {
    pub fn undone_by_an_update(&self) -> bool {
        let had_content = !self.picks.is_empty() || !self.shop_builds_tag.is_empty();
        let other_build = had_content && !self.applied_build.is_empty() && self.applied_build != self.version.build;
        self.state.is_half_undone() || (other_build && matches!(self.state, ModState::Off | ModState::NeedsRepair(_)))
    }
}

#[derive(Debug)]
pub enum Mended {
    Later,
    Back(Applied),
    Normal { why: Error, restored: Restored },
}

#[derive(Debug)]
pub enum Ready {
    Already,
    Applied(Applied),
    Normal(Restored),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    picks: Vec<Pick>,
    #[serde(default, skip_serializing_if = "EffectsFor::is_usual")]
    effects_for: EffectsFor,
    game_build: String,
    applied_unix: u64,
    #[serde(default)]
    rewrite_rules: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    shop_builds_tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pak01_dir_len: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pak01_dir_mtime: Option<u64>,
}

struct GameFiles {
    valve_signatures: String,
    has_extra_lines: bool,
    extra_line_matches_branch: bool,
    declared_path: Option<String>,
    line_break: &'static str,
    has_our_lines: bool,
    branch_without_ours: String,
    branch_is_valves: bool,
}

#[derive(Default)]
pub struct ApplyOptions<'a> {
    pub effects_for: EffectsFor,
    pub archive: Option<&'a Archive>,
    pub shop_builds: Option<&'a ShopBuilds>,
}

impl Engine {
    pub fn new(dota: DotaInstall) -> Engine {
        Engine { dota, data_dir: default_data_dir(), refuse_while_running: true }
    }

    pub fn make_ready(&self, picks: &[Pick], effects_for: &EffectsFor) -> Result<Ready> {
        self.make_ready_with(picks, &ApplyOptions { effects_for: effects_for.clone(), ..ApplyOptions::default() })
    }

    pub fn make_ready_with_archive(&self, picks: &[Pick], effects_for: &EffectsFor, archive: Option<&Archive>) -> Result<Ready> {
        self.make_ready_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive, shop_builds: None })
    }

    pub fn make_ready_with_options(
        &self,
        picks: &[Pick],
        effects_for: &EffectsFor,
        archive: Option<&Archive>,
        shop_builds: Option<&ShopBuilds>,
    ) -> Result<Ready> {
        self.make_ready_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive, shop_builds })
    }

    pub fn make_ready_with(&self, picks: &[Pick], options: &ApplyOptions<'_>) -> Result<Ready> {
        let status = self.status()?;
        let shop = options.shop_builds.filter(|sb| !sb.files.is_empty());
        let wanted_tag = shop.map_or("", |sb| sb.tag.as_str());
        if picks.is_empty() && shop.is_none() {
            return match status.state {
                ModState::Off => Ok(Ready::Normal(Restored::default())),
                _ => self.restore().map(Ready::Normal),
            };
        }
        if status.state == ModState::On
            && status.package_is_current
            && same_picks(&status.picks, picks)
            && status.effects_for == options.effects_for
            && status.shop_builds_tag == wanted_tag
        {
            return Ok(Ready::Already);
        }
        self.apply_with(picks, options).map(Ready::Applied)
    }

    pub fn mend(&self, picks: &[Pick], effects_for: &EffectsFor) -> Result<Mended> {
        self.mend_with(picks, &ApplyOptions { effects_for: effects_for.clone(), ..ApplyOptions::default() })
    }

    pub fn mend_with_archive(&self, picks: &[Pick], effects_for: &EffectsFor, archive: Option<&Archive>) -> Result<Mended> {
        self.mend_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive, shop_builds: None })
    }

    pub fn mend_with_options(
        &self,
        picks: &[Pick],
        effects_for: &EffectsFor,
        archive: Option<&Archive>,
        shop_builds: Option<&ShopBuilds>,
    ) -> Result<Mended> {
        self.mend_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive, shop_builds })
    }

    pub fn mend_with(&self, picks: &[Pick], options: &ApplyOptions<'_>) -> Result<Mended> {
        let shop = options.shop_builds.filter(|sb| !sb.files.is_empty());
        if picks.is_empty() && shop.is_none() {
            return Err(Error::Refused("there are no picks to put back".to_string()));
        }
        let status = self.status()?;
        let in_use = self.refuse_while_running && status.running;
        if !status.undone_by_an_update() || in_use || status.steam_busy {
            return Ok(Mended::Later);
        }
        match self.apply_with(picks, options) {
            Ok(applied) => Ok(Mended::Back(applied)),
            Err(Error::DotaRunning | Error::SteamBusy) => Ok(Mended::Later),
            Err(why) => self.restore().map(|restored| Mended::Normal { why, restored }),
        }
    }

    pub fn loadout_file(&self) -> PathBuf {
        self.data_dir.join("picks.json")
    }

    pub fn loadout(&self) -> Loadout {
        let file = self.loadout_file();
        if fsutil::long_path(&file).exists() { Loadout::load(&file) } else { Loadout::from_picks(self.load().picks) }
    }

    pub fn apply(&self, picks: &[Pick]) -> Result<Applied> {
        self.apply_with(picks, &ApplyOptions { effects_for: EffectsFor::Every, ..ApplyOptions::default() })
    }

    pub fn apply_for(&self, picks: &[Pick], effects_for: &EffectsFor) -> Result<Applied> {
        self.apply_with(picks, &ApplyOptions { effects_for: effects_for.clone(), ..ApplyOptions::default() })
    }

    pub fn apply_for_with_archive(&self, picks: &[Pick], effects_for: &EffectsFor, open_archive: Option<&Archive>) -> Result<Applied> {
        self.apply_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive: open_archive, shop_builds: None })
    }

    pub fn apply_for_with_options(
        &self,
        picks: &[Pick],
        effects_for: &EffectsFor,
        open_archive: Option<&Archive>,
        shop_builds: Option<&ShopBuilds>,
    ) -> Result<Applied> {
        self.apply_with(picks, &ApplyOptions { effects_for: effects_for.clone(), archive: open_archive, shop_builds })
    }

    pub fn apply_with(&self, picks: &[Pick], options: &ApplyOptions<'_>) -> Result<Applied> {
        let effects_for = &options.effects_for;
        let open_archive = options.archive;
        let shop_builds = options.shop_builds;
        self.check_not_running()?;
        self.check_not_busy()?;
        let (pak01_dir_len, pak01_dir_mtime) = self.pak01_dir_stamp();

        let shop = shop_builds.filter(|sb| !sb.files.is_empty());
        let (bytes, own_files, changes, missing_others) = if picks.is_empty() && shop.is_some() {
            let mut own_files: Vec<NewFile> = shop.map(|sb| sb.files.clone()).unwrap_or_default();
            dedup_own_files(&mut own_files);
            (None, own_files, Vec::new(), Vec::new())
        } else {
            let opened;
            let archive = match open_archive {
                Some(archive) => archive,
                None => {
                    opened = Archive::open(&self.dota.game_archive())?;
                    &opened
                }
            };
            let vanilla = archive
                .read(ITEMS_GAME)?
                .ok_or_else(|| Error::format("the game's archive", format!("{ITEMS_GAME} is missing")))?;
            let game = ItemsGame::parse_fast(&vanilla)?;
            let is_a_file = |pick: &Pick| trees::is_pick(pick) || map_effect::is_pick(pick);
            let for_items: Vec<Pick> = picks.iter().filter(|pick| !is_a_file(pick)).cloned().collect();
            let hero_open = crate::vpk::OpenFiles::default();
            let has_world_hero_fx = for_items.iter().any(apply::is_for_heroes);
            let needs_all_hero_files = has_world_hero_fx && effects_for.is_every();
            let mut init_hero_files = if needs_all_hero_files { HeroFiles::read(archive) } else { HeroFiles::default() };
            let mut all_heroes_loaded = needs_all_hero_files;
            if !all_heroes_loaded {
                let mut needed_heroes: Vec<&str> = for_items.iter().filter_map(|pick| pick.hero.as_deref()).collect();
                if has_world_hero_fx
                    && let EffectsFor::These(chosen) = effects_for
                {
                    needed_heroes.extend(chosen.iter().map(String::as_str));
                }
                for hero in needed_heroes {
                    if !init_hero_files.load_hero(archive, &hero_open, hero) {
                        init_hero_files = HeroFiles::read(archive);
                        all_heroes_loaded = true;
                        break;
                    }
                }
            }
            let hero_cell = std::cell::RefCell::new((init_hero_files, all_heroes_loaded));
            let live = |hero: &str, slot: &str| hero_cell.borrow().0.has_slot(hero, slot);
            let mut prepared = apply::prepare_for(&game, &vanilla, &for_items, &live, effects_for)?;

            let compiled = |model: &str| format!("{}_c", resource::normal(model));
            let mut missing_models: Vec<String> = prepared
                .changes
                .iter()
                .filter_map(|change| change.model.as_deref())
                .filter(|model| !game_has_file(&self.dota, archive, model))
                .map(str::to_string)
                .collect();
            missing_models.sort();
            missing_models.dedup();
            let mut model_stand_ins: FxHashMap<String, String> = FxHashMap::default();
            if !missing_models.is_empty() {
                let wholeness = Wholeness::new(archive);
                let refs: Vec<&str> = missing_models.iter().map(String::as_str).collect();
                wholeness.check_batch(&refs);
                for (named, there) in wholeness.stand_ins() {
                    model_stand_ins.insert(named, there);
                }
                missing_models.retain(|file| !model_stand_ins.contains_key(&compiled(file)));
                if !missing_models.is_empty() {
                    return Err(Error::MissingModels(missing_models));
                }
            }
            let particle_wholeness: std::cell::OnceCell<Wholeness<'_>> = std::cell::OnceCell::new();
            let exists = |file: &str| {
                let path = compiled(file);
                if archive.contains(&path) || model_stand_ins.contains_key(&path) {
                    return true;
                }
                let norm = resource::normal(file);
                if norm.ends_with(".vpcf") {
                    let wholeness = particle_wholeness.get_or_init(|| Wholeness::new(archive));
                    let _ = wholeness.is_whole(&norm);
                    return !wholeness.gone().iter().any(|g| g == &norm);
                }
                false
            };
            let hero_model = |hero: &str| {
                let mut state = hero_cell.borrow_mut();
                if !state.1 && !state.0.load_hero(archive, &hero_open, hero) {
                    state.0 = HeroFiles::read(archive);
                    state.1 = true;
                }
                state.0.model(hero).map(str::to_string)
            };
            let unit_cell: std::cell::OnceCell<UnitFiles> = std::cell::OnceCell::new();
            let bodies_placed = prepared.place_models_and_bodies(
                &game,
                &hero_model,
                &|unit| unit_cell.get_or_init(|| UnitFiles::read(archive)).model(unit).map(str::to_string),
                &exists,
            )?;
            let final_referenced = prepared.referenced_files();
            let bodygroups = std::mem::take(&mut prepared.bodygroups);
            let hero_skins = std::mem::take(&mut prepared.hero_skins);
            let preload_particles = std::mem::take(&mut prepared.preload_particles);
            let (patched, swaps) = prepared.finish(&game, &vanilla, true)?;

            let placed_targets: FxHashSet<String> = patched
                .placed
                .iter()
                .chain(&bodies_placed)
                .map(|entry| resource::normal(&entry.at))
                .collect();
            let referenced_compiled: FxHashSet<String> = final_referenced.iter().map(|file| compiled(file)).collect();
            let placed_sources: FxHashSet<String> = patched
                .placed
                .iter()
                .chain(&bodies_placed)
                .map(|entry| compiled(&entry.model))
                .collect();
            let mut files_to_check: Vec<&str> = final_referenced
                .iter()
                .filter(|file| !placed_targets.contains(&resource::normal(file)))
                .map(String::as_str)
                .collect();
            for placed in patched.placed.iter().chain(&bodies_placed) {
                files_to_check.push(placed.model.as_str());
            }
            let mut moved = moved_files(archive, &files_to_check)?;
            moved.retain(|(named, _)| referenced_compiled.contains(named) || !placed_sources.contains(named));
            let moved_bytes = |path: &str| moved.iter().find(|(known, _)| known == path).map(|(_, data)| data.as_slice());

            let change_models: FxHashSet<String> = patched
                .changes
                .iter()
                .filter_map(|change| change.model.as_deref())
                .map(resource::normal)
                .collect();
            let mut missing_others: Vec<String> = final_referenced
                .iter()
                .filter(|file| {
                    let norm = resource::normal(file);
                    !change_models.contains(&norm)
                        && !placed_targets.contains(&norm)
                        && !game_has_file(&self.dota, archive, file)
                        && moved_bytes(&compiled(file)).is_none()
                })
                .cloned()
                .collect();
            missing_others.sort();
            missing_others.dedup();

            let open = crate::vpk::OpenFiles::default();
            let all_placed: Vec<&apply::Placed> = patched.placed.iter().chain(&bodies_placed).collect();
            let read_placed = |placed: &apply::Placed, open_files: &crate::vpk::OpenFiles| -> Result<NewFile> {
                let from = compiled(&placed.model);
                let data = match archive.read_keeping_open(&from, open_files)? {
                    Some(data) => data,
                    None => match model_stand_ins.get(&from) {
                        Some(there) => archive
                            .read_keeping_open(there, open_files)?
                            .ok_or_else(|| Error::format("the game's archive", format!("{there} is missing")))?,
                        None => return Err(Error::format("the game's archive", format!("{from} is missing"))),
                    },
                };
                let data = match aseq::align_model_for_online(&placed.model, &data) {
                    Ok(Some(aligned)) => aligned,
                    Ok(None) | Err(_) => data,
                };
                Ok((compiled(&placed.at), data))
            };
            let mut placed_files: Vec<NewFile> = if all_placed.len() < 8 {
                let mut files = Vec::with_capacity(all_placed.len());
                for placed in &all_placed {
                    files.push(read_placed(placed, &open)?);
                }
                files
            } else {
                let workers = std::thread::available_parallelism()
                    .map_or(4, |n| n.get())
                    .clamp(2, 8)
                    .min(all_placed.len());
                let chunk_size = all_placed.len().div_ceil(workers);
                let chunks: Vec<Result<Vec<NewFile>>> = std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for slice in all_placed.chunks(chunk_size) {
                        handles.push(scope.spawn(move || {
                            let thread_open = crate::vpk::OpenFiles::default();
                            let mut out = Vec::with_capacity(slice.len());
                            for placed in slice {
                                out.push(read_placed(placed, &thread_open)?);
                            }
                            Ok(out)
                        }));
                    }
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|_| Err(Error::format("the game's archive", "background model read panicked"))))
                        .collect()
                });
                let mut files = Vec::with_capacity(all_placed.len());
                for chunk in chunks {
                    files.extend(chunk?);
                }
                files
            };
            if !bodygroups.is_empty() || !hero_skins.is_empty() {
                type BodyPatch = (Vec<(String, u32)>, Option<u32>);
                let mut body_patches: std::collections::BTreeMap<String, BodyPatch> = std::collections::BTreeMap::new();
                for (hero, bgs) in bodygroups {
                    body_patches.entry(hero).or_default().0 = bgs;
                }
                for (hero, skin) in hero_skins {
                    body_patches.entry(hero).or_default().1 = Some(skin);
                }
                for (hero, (bgs, skin)) in body_patches {
                    if bgs.is_empty() && skin.is_none() {
                        continue;
                    }
                    let Some(model_path) = hero_model(&hero) else { continue };
                    let target = compiled(&model_path);
                    if let Some((_, bytes)) = placed_files.iter_mut().find(|(path, _)| path == &target) {
                        if let Ok(Some(patched_vmdl)) = bodies::patch_vmdl_data(bytes, &bgs, skin) {
                            *bytes = patched_vmdl;
                        }
                    } else if let Some(bytes) = archive.read_keeping_open(&target, &open)?
                        && let Ok(Some(patched_vmdl)) = bodies::patch_vmdl_data(&bytes, &bgs, skin)
                    {
                        placed_files.push((target, patched_vmdl));
                    }
                }
            }
            bodies::break_reference_cycles_in_archive(&mut placed_files, archive, &open)?;
            let (extra_swaps, sound_layers) = sounds::companion_edits(&swaps, &patched.changes);
            let mut all_swaps = swaps;
            all_swaps.extend(extra_swaps);
            let sound_files = if all_swaps.is_empty() && sound_layers.is_empty() {
                Vec::new()
            } else {
                let picked_heroes = patched.changes.iter().filter_map(|change| change.hero.as_deref());
                sounds::Sounds::read_for_edits(archive, &all_swaps, &sound_layers, picked_heroes)?
                    .into_files_for_edits(&all_swaps, &sound_layers)?
                    .files
            };
            let mut emblem_files: Vec<NewFile> = Vec::new();
            for change in patched.changes.iter().filter(|change| change.hero.is_none() && change.slot == effects::EMBLEM_SLOT) {
                for path in change.files.iter().map(|file| compiled(file)) {
                    let held = archive.read_keeping_open(&path, &open)?.and_then(|data| effects::held_on_the_hero(&data).ok().flatten());
                    emblem_files.extend(held.map(|data| (path, data)));
                }
            }
            let mut trail_files: Vec<NewFile> = Vec::new();
            for pick in for_items.iter().filter(|pick| trails::is_pick(pick)) {
                if let Some(kind) = trails::kind(&pick.item) {
                    trail_files.extend(kind.files(archive)?);
                }
            }
            let mut hero_fx_files: Vec<NewFile> = Vec::new();
            let mut seen_hero_fx: FxHashSet<u32> = FxHashSet::default();
            for pick in for_items
                .iter()
                .filter(|pick| pick.hero.is_some() && pick.slot.eq_ignore_ascii_case(apply::HERO_EFFECT_SLOT))
            {
                if let Ok(id) = pick.item.parse::<u32>()
                    && seen_hero_fx.insert(id)
                    && let Some(effect) = game.attached_effect(id)
                    && trails::is_colorable_attached_effect(effect)
                {
                    hero_fx_files.extend(trails::hero_fx_files(archive, effect)?);
                }
            }
            let mut preload_files: Vec<NewFile> = Vec::with_capacity(preload_particles.len());
            for (_hero, vpcf_path, vmdls) in &preload_particles {
                if !vmdls.is_empty() {
                    preload_files.push((compiled(vpcf_path), bodies::build_preload_vpcf(vmdls)?));
                }
            }
            let apply::Patched { bytes, mut changes, .. } = patched;
            let mut own_files: Vec<NewFile> = moved;
            own_files.extend(placed_files);
            own_files.extend(preload_files);
            own_files.extend(sound_files);
            own_files.extend(emblem_files);
            own_files.extend(trail_files);
            own_files.extend(hero_fx_files);
            let mut slots_taken: Vec<&str> = Vec::new();
            for (place, pick) in picks.iter().enumerate().filter(|(_, pick)| is_a_file(pick)) {
                if slots_taken.iter().any(|taken| taken.eq_ignore_ascii_case(&pick.slot)) {
                    return Err(Error::Refused(format!("{} is picked more than once", pick.place())));
                }
                slots_taken.push(&pick.slot);
                let (slot, id, name, files) = if trees::is_pick(pick) {
                    let kind = trees::kind(&pick.item).ok_or_else(|| Error::NotFound(format!("there are no trees called {}", pick.item)))?;
                    (trees::SLOT, kind.id, kind.name, kind.files(archive)?)
                } else {
                    let item = game.item(&pick.item).ok_or_else(|| Error::NotFound(format!("there is no item with id {}", pick.item)))?;
                    (map_effect::SLOT, item.id, item.name.unwrap_or(item.id), map_effect::files(&game, archive, item)?)
                };
                own_files.extend(files);
                let change = Change {
                    hero: None,
                    slot: slot.to_string(),
                    default_id: String::new(),
                    item_id: id.to_string(),
                    item_name: name.to_string(),
                    style: 0,
                    model: None,
                    files: Vec::new(),
                };
                changes.insert(place.min(changes.len()), change);
            }
            if let Some(sb) = shop {
                own_files.extend(sb.files.iter().cloned());
            }
            dedup_own_files(&mut own_files);
            (Some(bytes), own_files, changes, missing_others)
        };
        let mut pack_files: Vec<PackFile<'_>> = Vec::with_capacity(own_files.len() + usize::from(bytes.is_some()));
        if let Some(bytes) = &bytes {
            pack_files.push(PackFile { path: ITEMS_GAME, data: bytes });
        }
        pack_files.extend(own_files.iter().map(|(path, data)| PackFile { path, data }));
        let prepared_vpk = vpk::prepare(&pack_files)?;

        let files = self.read_game_files()?;
        if !files.branch_is_valves {
            return Err(Error::NotValves);
        }
        let declared_path = files.declared_path.as_deref().unwrap_or_default();
        let gameinfo = read_text(&self.dota.gameinfo())?;
        let new_branch = gameinfo::add_our_lines(&files.branch_without_ours, &gameinfo, MOD_FOLDER)?;
        let our_line = signatures::make_line(declared_path, new_branch.as_bytes());
        let new_signatures = format!("{}{our_line}{}", files.valve_signatures, files.line_break);

        self.check_not_running()?;
        self.check_not_busy()?;
        self.back_up_originals(&files)?;
        self.forget_applied()?;
        fsutil::create_dir_all(&self.dota.mod_dir())?;
        self.write_loose_shop_builds(shop)?;
        let package_len = vpk::write_prepared(&self.dota.mod_package(), &prepared_vpk)?;
        fsutil::write_atomic(&self.dota.signatures(), new_signatures.as_bytes())?;
        fsutil::write_atomic(&self.dota.gameinfo_branch(), new_branch.as_bytes())?;
        self.save(&Saved {
            picks: picks.to_vec(),
            effects_for: effects_for.clone(),
            game_build: self.dota.version().map(|v| v.build).unwrap_or_default(),
            applied_unix: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            rewrite_rules: REWRITE_RULES,
            shop_builds_tag: shop.map(|sb| sb.tag.clone()).unwrap_or_default(),
            pak01_dir_len,
            pak01_dir_mtime,
        })?;

        Ok(Applied { changes, missing_files: missing_others, package_len })
    }

    fn write_loose_shop_builds(&self, shop: Option<&ShopBuilds>) -> Result<()> {
        let dir = self.dota.mod_itembuilds_dir();
        let staging = dir.with_file_name("itembuilds.dme-new");
        let backup = dir.with_file_name("itembuilds.dme-old");
        fsutil::remove_dir_all_if_exists(&staging)?;
        fsutil::remove_dir_all_if_exists(&backup)?;
        let Some(shop) = shop else {
            fsutil::remove_dir_all_if_exists(&dir)?;
            return Ok(());
        };
        fsutil::create_dir_all(&staging)?;
        for (rel_path, data) in &shop.files {
            if let Some(name) = rel_path.strip_prefix("itembuilds/")
                && !name.is_empty()
                && !name.contains(['/', '\\'])
            {
                let path = staging.join(name);
                let path_io = fsutil::long_path(&path);
                if let Err(source) = fsutil::patiently(|| std::fs::write(path_io.as_ref(), data)) {
                    let _ = fsutil::remove_dir_all_if_exists(&staging);
                    return Err(Error::io("write", &path, source));
                }
            }
        }
        let had_old = fsutil::long_path(&dir).exists();
        if had_old
            && let Err(source) = fsutil::rename_patiently(&dir, &backup)
        {
            let _ = fsutil::remove_dir_all_if_exists(&staging);
            return Err(Error::io("rename", &dir, source));
        }
        if let Err(source) = fsutil::rename_patiently(&staging, &dir) {
            if had_old {
                let _ = fsutil::rename_patiently(&backup, &dir);
            }
            let _ = fsutil::remove_dir_all_if_exists(&staging);
            return Err(Error::io("rename", &dir, source));
        }
        let _ = fsutil::remove_dir_all_if_exists(&backup);
        Ok(())
    }

    pub fn restore(&self) -> Result<Restored> {
        self.check_not_running()?;
        self.check_not_busy()?;
        let files = match self.read_game_files() {
            Ok(files) => files,
            Err(error) => {
                if let Some(done) = self.restore_from_verified_backup()? {
                    return Ok(done);
                }
                return Err(error);
            }
        };
        let mut done = Restored::default();

        if files.has_our_lines {
            if files.branch_is_valves {
                fsutil::write_atomic(&self.dota.gameinfo_branch(), files.branch_without_ours.as_bytes())?;
                done.gameinfo_restored = true;
            } else if let Some(backup_branch) = self.verified_backup_branch(&files.valve_signatures) {
                fsutil::write_atomic(&self.dota.gameinfo_branch(), &backup_branch)?;
                done.gameinfo_restored = true;
            } else {
                fsutil::write_atomic(&self.dota.gameinfo_branch(), files.branch_without_ours.as_bytes())?;
                done.gameinfo_restored = true;
                done.notes.push(Note::BranchNotValves);
            }
        } else if !files.branch_is_valves {
            done.notes.push(Note::BranchNotValves);
        }
        if files.has_extra_lines {
            if files.has_our_lines || files.branch_is_valves {
                fsutil::write_atomic(&self.dota.signatures(), files.valve_signatures.as_bytes())?;
                done.signatures_restored = true;
            } else {
                done.notes.push(Note::OtherToolsLines);
            }
        }
        done.package_removed = fsutil::remove_dir_all_if_exists(&self.dota.mod_dir())?;
        self.forget_applied()?;
        Ok(done)
    }

    fn verified_backup_branch(&self, valve_sigs: &str) -> Option<Vec<u8>> {
        let parsed = Signatures::parse(valve_sigs.as_bytes()).ok()?;
        let declared = parsed.valve_line_for(BRANCH_FILE)?;
        let build = self.dota.version().ok()?.build;
        let path = self.data_dir.join("backup").join(build).join(BRANCH_FILE);
        let bytes = std::fs::read(fsutil::long_path(&path).as_ref()).ok()?;
        signatures::matches(&declared, &bytes).then_some(bytes)
    }

    fn restore_from_verified_backup(&self) -> Result<Option<Restored>> {
        let Ok(build) = self.dota.version().map(|v| v.build) else { return Ok(None) };
        let folder = self.data_dir.join("backup").join(build);
        let backup_branch_path = folder.join(BRANCH_FILE);
        let Ok(backup_branch) = std::fs::read(fsutil::long_path(&backup_branch_path).as_ref()) else { return Ok(None) };

        let live_sig_path = self.dota.signatures();
        let live_sig_bytes = std::fs::read(fsutil::long_path(&live_sig_path).as_ref()).ok();
        let (valve_sigs_bytes, sigs_needed_restore) = match live_sig_bytes.as_deref().and_then(|b| Signatures::parse(b).ok()) {
            Some(parsed) => (parsed.without_extra().into_bytes(), !parsed.extra.trim().is_empty()),
            None => {
                let backup_sigs_path = folder.join("dota.signatures");
                let Ok(backup_sigs) = std::fs::read(fsutil::long_path(&backup_sigs_path).as_ref()) else { return Ok(None) };
                let Ok(parsed) = Signatures::parse(&backup_sigs) else { return Ok(None) };
                if !parsed.extra.trim().is_empty() {
                    return Ok(None);
                }
                (backup_sigs, true)
            }
        };

        let Ok(parsed) = Signatures::parse(&valve_sigs_bytes) else { return Ok(None) };
        let Some(declared) = parsed.valve_line_for(BRANCH_FILE) else { return Ok(None) };
        if !signatures::matches(&declared, &backup_branch) {
            return Ok(None);
        }

        let live_branch_path = self.dota.gameinfo_branch();
        let live_branch = std::fs::read(fsutil::long_path(&live_branch_path).as_ref()).ok();
        let mut done = Restored::default();
        if live_branch.as_deref() != Some(backup_branch.as_slice()) {
            fsutil::write_atomic(&self.dota.gameinfo_branch(), &backup_branch)?;
            done.gameinfo_restored = true;
        }
        if sigs_needed_restore {
            fsutil::write_atomic(&self.dota.signatures(), &valve_sigs_bytes)?;
            done.signatures_restored = true;
        }
        done.package_removed = fsutil::remove_dir_all_if_exists(&self.dota.mod_dir())?;
        self.forget_applied()?;
        Ok(Some(done))
    }

    pub fn status(&self) -> Result<Status> {
        let files = self.read_game_files()?;
        let package = vpk::package_is_complete(&self.dota.mod_package());

        let state = if !files.branch_is_valves {
            ModState::ChangedByOther(format!("{BRANCH_FILE} is not the file Valve shipped"))
        } else if files.has_our_lines {
            if !files.extra_line_matches_branch {
                ModState::NeedsRepair(UNDECLARED.into())
            } else if !package {
                ModState::NeedsRepair("the mod package is missing".into())
            } else {
                ModState::On
            }
        } else if files.has_extra_lines {
            ModState::NeedsRepair(LEFTOVER.into())
        } else if package {
            ModState::NeedsRepair("the mod package is there but the game is not set up to load it".into())
        } else {
            ModState::Off
        };

        let version = self.dota.version()?;
        let saved = self.load();
        let (cur_len, cur_mtime) = self.pak01_dir_stamp();
        let archive_current = saved.pak01_dir_len.is_none_or(|len| cur_len == Some(len))
            && saved.pak01_dir_mtime.is_none_or(|mtime| cur_mtime == Some(mtime));
        Ok(Status {
            package_is_current: saved.game_build == version.build && saved.rewrite_rules == REWRITE_RULES && archive_current,
            version,
            running: process::is_dota_running(),
            steam_busy: self.dota.steam_is_busy(),
            state,
            applied_build: saved.game_build,
            shop_builds_tag: saved.shop_builds_tag,
            picks: saved.picks,
            effects_for: saved.effects_for,
        })
    }

    fn check_not_running(&self) -> Result<()> {
        if self.refuse_while_running && process::is_dota_running() {
            Err(Error::DotaRunning)
        } else {
            Ok(())
        }
    }

    fn check_not_busy(&self) -> Result<()> {
        if self.dota.steam_is_busy() {
            Err(Error::SteamBusy)
        } else {
            Ok(())
        }
    }

    fn read_game_files(&self) -> Result<GameFiles> {
        let signature_bytes = fsutil::read(&self.dota.signatures())?;
        let parsed = Signatures::parse(&signature_bytes)?;
        let branch = read_text(&self.dota.gameinfo_branch())?;
        let branch_without_ours = gameinfo::remove_our_lines(&branch)?;

        let declared = parsed.valve_line_for(BRANCH_FILE);
        Ok(GameFiles {
            valve_signatures: parsed.without_extra(),
            has_extra_lines: !parsed.extra.trim().is_empty(),
            extra_line_matches_branch: parsed
                .extra_lines()
                .any(|line| is_branch_file(line.path) && signatures::matches(&line, branch.as_bytes())),
            declared_path: declared.map(|line| line.path.to_string()),
            line_break: parsed.newline,
            has_our_lines: gameinfo::has_our_lines(&branch),
            branch_is_valves: declared.is_some_and(|line| signatures::matches(&line, branch_without_ours.as_bytes())),
            branch_without_ours,
        })
    }

    fn back_up_originals(&self, files: &GameFiles) -> Result<()> {
        let build = self.dota.version().map(|v| v.build).unwrap_or_else(|_| "unknown".to_string());
        let folder = self.data_dir.join("backup").join(build);
        fsutil::create_dir_all(&folder)?;
        for (name, contents) in [("dota.signatures", &files.valve_signatures), (BRANCH_FILE, &files.branch_without_ours)] {
            let path = folder.join(name);
            let existing = std::fs::read(fsutil::long_path(&path).as_ref()).ok();
            if existing.as_deref() != Some(contents.as_bytes()) {
                fsutil::write_atomic(&path, contents.as_bytes())?;
            }
        }
        Ok(())
    }

    fn pak01_dir_stamp(&self) -> (Option<u64>, Option<u64>) {
        let path = self.dota.game_archive();
        let Ok(meta) = std::fs::metadata(fsutil::long_path(&path).as_ref()) else {
            return (None, None);
        };
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
        (Some(meta.len()), mtime)
    }

    fn state_file(&self) -> PathBuf {
        self.data_dir.join("state.json")
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        fsutil::create_dir_all(&self.data_dir)?;
        let json = serde_json::to_vec_pretty(saved).expect("the saved state is plain data");
        fsutil::write_atomic(&self.state_file(), &json)
    }

    fn forget_applied(&self) -> Result<()> {
        let path = self.state_file();
        match fsutil::remove_file_patiently(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::io("delete", &path, e)),
            _ => Ok(()),
        }
    }

    fn load(&self) -> Saved {
        let path = self.state_file();
        std::fs::read(fsutil::long_path(&path).as_ref())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
}

pub fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Dota2ModEnjoyer")
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MissingFiles {
    pub models: Vec<String>,
    pub others: Vec<String>,
}

pub fn missing_files(dota: &DotaInstall, archive: &Archive, changes: &[Change]) -> MissingFiles {
    let mut missing = MissingFiles::default();
    for change in changes {
        let model = change.model.as_deref();
        if let Some(model) = model
            && !game_has_file(dota, archive, model)
        {
            missing.models.push(model.to_string());
        }
        let others = change
            .files
            .iter()
            .filter(|file| Some(file.as_str()) != model && !apply::is_generated_particle(file));
        missing.others.extend(others.filter(|file| !game_has_file(dota, archive, file)).cloned());
    }
    for list in [&mut missing.models, &mut missing.others] {
        list.sort();
        list.dedup();
    }
    missing
}

fn moved_files(archive: &Archive, files: &[&str]) -> Result<Vec<NewFile>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let wholeness = Wholeness::new(archive);
    wholeness.check_batch(files);
    let stand_ins = wholeness.stand_ins();
    drop(wholeness);
    let open = crate::vpk::OpenFiles::default();
    let copy = |(named, there): (String, String)| {
        let data = archive.read_keeping_open(&there, &open)?.ok_or_else(|| Error::format("the game's archive", format!("{there} is missing")))?;
        Ok((named, data))
    };
    stand_ins.into_iter().map(copy).collect()
}

pub fn game_has_file(dota: &DotaInstall, archive: &Archive, file: &str) -> bool {
    archive.contains(&format!("{file}_c"))
        || dota.map_package(file).is_some_and(|package| fsutil::long_path(&package).is_file())
}

fn read_text(path: &Path) -> Result<String> {
    String::from_utf8(fsutil::read(path)?)
        .map_err(|_| Error::format(path.display().to_string(), "the file is not plain text"))
}

fn dedup_own_files(files: &mut Vec<NewFile>) {
    let mut seen = FxHashSet::default();
    seen.insert(resource::normal(ITEMS_GAME));
    let mut keep = vec![false; files.len()];
    for (index, (path, _)) in files.iter().enumerate().rev() {
        if seen.insert(resource::normal(path)) {
            keep[index] = true;
        }
    }
    let mut cursor = keep.into_iter();
    files.retain(|_| cursor.next().unwrap_or(false));
}

fn is_branch_file(declared_path: &str) -> bool {
    declared_path
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(BRANCH_FILE))
}

#[cfg(test)]
mod tests;
