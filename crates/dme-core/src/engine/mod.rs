mod install;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageCheck {
    Off,
    Verified,
    Outdated,
    Repair,
    Configuration,
}

#[derive(Debug)]
pub struct SetupCheck {
    pub archive_ok: bool,
    pub package: PackageCheck,
    pub picks_ok: bool,
    pub installed_matches: Option<bool>,
    pub installed_guides: Option<bool>,
    pub build: Option<String>,
}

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

const REWRITE_RULES: u32 = 29;

#[derive(Default)]
struct Contents {
    bytes: Option<Vec<u8>>,
    own_files: Vec<NewFile>,
    changes: Vec<Change>,
    missing_others: Vec<String>,
}

fn standalone(pick: &Pick) -> bool {
    trees::is_pick(pick) || map_effect::is_pick(pick)
}

fn world_particles(archive: &Archive, game: &ItemsGame<'_>, picks: &[Pick], open: &vpk::OpenFiles) -> Result<Vec<NewFile>> {
    let mut swaps = std::collections::BTreeMap::new();
    for pick in picks.iter().filter(|p| p.hero.is_none() && matches!(p.slot.as_str(), "ancient" | "tormentor")) {
        let Some(item) = game.item(&pick.item) else { continue };
        for pair in item.supplementary_visuals(&pick.slot) {
            let Some(block) = pair.value.as_block() else { continue };
            let Some(source) = block.str("modifier").and_then(apply::as_text).filter(|p| p.ends_with(".vpcf")) else { continue };
            let target = match block.str("type") {
                Some(b"particle_create") if source.starts_with("particles/econ/world/ancient/") => crate::items::ANCIENT_AMBIENT,
                Some(b"particle" | b"particle_clientside") => block.str("asset").and_then(apply::as_text).unwrap_or(""),
                _ => continue,
            };
            if target.starts_with("particles/") && target.ends_with(".vpcf") && archive.contains(&format!("{target}_c")) {
                swaps.insert(target, source);
            }
        }
    }
    let mut files = Vec::new();
    'root: for (&target, &source) in &swaps {
        let mut todo = vec![source.to_string()];
        let mut seen = FxHashSet::default();
        let mut root = None;
        while let Some(path) = todo.pop() {
            if swaps.contains_key(path.as_str()) || seen.len() >= 512 {
                continue 'root;
            }
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(bytes) = archive.read_keeping_open(&format!("{path}_c"), open)? else { continue 'root };
            let Ok(refs) = resource::references(&bytes) else { continue 'root };
            todo.extend(refs.into_iter().filter(|p| p.ends_with(".vpcf")).map(|p| resource::normal(&p)));
            if root.is_none() {
                root = Some(bytes);
            }
        }
        if let Some(bytes) = root {
            files.push((format!("{target}_c"), bytes));
        }
    }
    Ok(files)
}

fn add_world_files(
    archive: &Archive, game: Option<&ItemsGame<'_>>, picks: &[Pick], changes: &mut Vec<Change>, own_files: &mut Vec<NewFile>,
) -> Result<()> {
    let mut slots_taken: Vec<&str> = Vec::new();
    for (place, pick) in picks.iter().enumerate().filter(|(_, pick)| standalone(pick)) {
        if slots_taken.iter().any(|taken| taken.eq_ignore_ascii_case(&pick.slot)) {
            return Err(Error::Refused(format!("{} is picked more than once", pick.place())));
        }
        slots_taken.push(&pick.slot);
        let (slot, id, name, files) = if trees::is_pick(pick) {
            let kind = trees::kind(&pick.item).ok_or_else(|| Error::NotFound(format!("there are no trees called {}", pick.item)))?;
            (trees::SLOT, kind.id, kind.name, kind.files(archive)?)
        } else {
            let game = game.ok_or_else(|| Error::format(ITEMS_GAME, "missing map effect database"))?;
            let item = game.item(&pick.item).ok_or_else(|| Error::NotFound(format!("there is no item with id {}", pick.item)))?;
            (map_effect::SLOT, item.id, item.name.unwrap_or(item.id), map_effect::files(game, archive, item)?)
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
    Ok(())
}

const COURIER: &str = "courier";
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
    #[serde(default)]
    package_id: String,
    #[serde(default)]
    generation: String,
}

#[derive(PartialEq, Eq)]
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
        let _guard = self.begin_write()?;
        let status = self.status()?;
        let shop = options.shop_builds.filter(|sb| !sb.files.is_empty());
        let wanted_tag = shop.map_or("", |sb| sb.tag.as_str());
        if picks.is_empty() && shop.is_none() {
            return match status.state {
                ModState::Off => Ok(Ready::Normal(Restored::default())),
                _ => self.restore_locked().map(Ready::Normal),
            };
        }
        if status.state == ModState::On
            && status.package_is_current
            && same_picks(&status.picks, picks)
            && status.effects_for == options.effects_for
            && status.shop_builds_tag == wanted_tag
            && install::verify(&self.dota.mod_dir(), shop).is_ok_and(|id| id == self.load().package_id)
        {
            self.check_not_busy()?;
            self.check_not_running()?;
            return Ok(Ready::Already);
        }
        self.apply_locked(picks, options).map(Ready::Applied)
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
        let _guard = match self.begin_write() {
            Err(Error::DotaRunning | Error::SteamBusy) => return Ok(Mended::Later),
            other => other?,
        };
        if !self.status()?.undone_by_an_update() {
            return Ok(Mended::Later);
        }
        match self.apply_locked(picks, options) {
            Ok(applied) => Ok(Mended::Back(applied)),
            Err(Error::DotaRunning | Error::SteamBusy) => Ok(Mended::Later),
            Err(why) if self.status()?.state.is_half_undone() => self.restore_locked().map(|restored| Mended::Normal { why, restored }),
            Err(why) => Err(why),
        }
    }

    pub fn loadout_file(&self) -> PathBuf {
        self.data_dir.join("picks.json")
    }

    pub fn loadout(&self) -> Result<Loadout> {
        let file = self.loadout_file();
        if fsutil::long_path(&file).try_exists().map_err(|e| Error::io("inspect", &file, e))? {
            return Loadout::load(&file);
        }
        let saved = self.load();
        let mut loadout = Loadout::from_picks(saved.picks);
        loadout.set_effects_for(saved.effects_for);
        Ok(loadout)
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
        let _guard = self.begin_write()?;
        self.apply_locked(picks, options)
    }

    fn apply_locked(&self, picks: &[Pick], options: &ApplyOptions<'_>) -> Result<Applied> {
        let build = self.dota.version()?.build;
        let effects_for = &options.effects_for;
        let shop_builds = options.shop_builds;
        self.check_not_running()?;
        self.check_not_busy()?;
        let (pak01_dir_len, pak01_dir_mtime) = self.pak01_dir_stamp();
        let open_archive = options.archive.filter(|archive| archive.matches_source(&self.dota.game_archive()));

        let shop = shop_builds.filter(|sb| !sb.files.is_empty());
        let Contents { bytes, mut own_files, changes, missing_others } = if picks.is_empty() && shop.is_some() {
            Contents::default()
        } else {
            let opened;
            let archive = match open_archive {
                Some(archive) => archive,
                None => {
                    opened = Archive::open(&self.dota.game_archive())?;
                    &opened
                }
            };
            let mut for_items: Vec<Pick> = picks.iter().filter(|pick| !standalone(pick)).cloned().collect();
            self.contents(archive, picks, &mut for_items, effects_for)?
        };
        dedup_own_files(&mut own_files);
        let mut pack_files: Vec<PackFile<'_>> = Vec::with_capacity(own_files.len() + usize::from(bytes.is_some()));
        if let Some(bytes) = &bytes {
            pack_files.push(PackFile { path: ITEMS_GAME, data: bytes });
        }
        pack_files.extend(own_files.iter().map(|(path, data)| PackFile { path, data }));
        if let Some(shop) = shop {
            pack_files.extend(shop.files.iter().map(|(path, data)| PackFile { path, data }));
        }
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
        let package_len = self.stage_and_commit(&prepared_vpk, shop, &files, &new_signatures, &new_branch, Saved {
            picks: picks.to_vec(),
            effects_for: effects_for.clone(),
            game_build: build,
            applied_unix: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            rewrite_rules: REWRITE_RULES,
            shop_builds_tag: shop.map(|sb| sb.tag.clone()).unwrap_or_default(),
            pak01_dir_len,
            pak01_dir_mtime,
            ..Saved::default()
        })?;
        Ok(Applied { changes, missing_files: missing_others, package_len })
    }

    fn contents(&self, archive: &Archive, picks: &[Pick], for_items: &mut [Pick], effects_for: &EffectsFor) -> Result<Contents> {
        if !picks.is_empty() && for_items.is_empty() && !picks.iter().any(map_effect::is_pick) {
            let mut out = Contents::default();
            add_world_files(archive, None, picks, &mut out.changes, &mut out.own_files)?;
            return Ok(out);
        }
        let vanilla = archive
            .read(ITEMS_GAME)?
            .ok_or_else(|| Error::format("the game's archive", format!("{ITEMS_GAME} is missing")))?;
        let game = ItemsGame::parse_fast(&vanilla)?;
        if !picks.is_empty() && for_items.is_empty() {
            let mut out = Contents::default();
            add_world_files(archive, Some(&game), picks, &mut out.changes, &mut out.own_files)?;
            return Ok(out);
        }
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
        let compiled = |model: &str| format!("{}_c", resource::normal(model));
        for pick in for_items.iter_mut() {
            if pick.effect.is_none()
                && let Some(id) = pick.default_courier_effect()
                && let Some(effect) = game.attached_effect(id)
                && !archive.contains(&compiled(effect.system))
            {
                pick.effect = Some(0);
            }
        }
        let mut prepared = apply::prepare_for(&game, &vanilla, for_items, &live, effects_for)?;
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
        let attached_particles = std::mem::take(&mut prepared.attached_particles);
        let bodygroups = std::mem::take(&mut prepared.bodygroups);
        let hero_skins = std::mem::take(&mut prepared.hero_skins);
        let preload_particles = std::mem::take(&mut prepared.preload_particles);
        let open = crate::vpk::OpenFiles::default();
        let mut hero_fx_files: Vec<NewFile> = Vec::new();
        for (id, roshan) in attached_particles {
            let effect = game.attached_effect(id).ok_or_else(|| Error::NotFound(format!("there is no effect numbered {id}")))?;
            if roshan {
                let path = compiled(effect.system);
                let bytes = archive.read_keeping_open(&path, &open)?.ok_or(Error::NotFound(path))?;
                hero_fx_files.push((compiled(&trails::roshan_fx_alias(id)), bytes));
            } else {
                hero_fx_files.extend(trails::hero_fx_files(archive, effect)?);
            }
        }
        let courier = match prepared.world_item(&game, COURIER) {
            Some(item) => bodies::courier::keep_on_models(item, &bodies_placed, &|path| {
                let path = compiled(path);
                if let Some((_, made)) = hero_fx_files.iter().find(|(known, _)| *known == path) {
                    return Ok(Some(made.clone()));
                }
                archive.read_keeping_open(model_stand_ins.get(&path).unwrap_or(&path), &open)
            })?,
            None => None,
        };
        let (courier_models, courier_particles) = match courier {
            Some(kept) => {
                prepared.set_world_item(&game, COURIER, kept.item);
                (kept.models, kept.particles)
            }
            None => Default::default(),
        };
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
        let all_placed: Vec<&apply::Placed> = patched.placed.iter().chain(&bodies_placed)
            .filter(|placed| courier_models.is_empty() || {
                let target = compiled(&placed.at);
                !courier_models.iter().any(|(path, _)| *path == target)
            })
            .collect();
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
        placed_files.extend(courier_models);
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
        own_files.extend(courier_particles);
        own_files.extend(world_particles(archive, &game, for_items, &open)?);
        add_world_files(archive, Some(&game), picks, &mut changes, &mut own_files)?;
        Ok(Contents { bytes: Some(bytes), own_files, changes, missing_others })
    }

    pub fn restore(&self) -> Result<Restored> {
        let _guard = self.begin_write()?;
        self.restore_locked()
    }

    fn restore_locked(&self) -> Result<Restored> {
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
            fsutil::write_atomic(&self.dota.gameinfo_branch(), files.branch_without_ours.as_bytes())?;
            done.gameinfo_restored = true;
            if !files.branch_is_valves {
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
        let clean = live_branch.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| gameinfo::remove_our_lines(text).ok());
        let desired = clean.as_deref().map(str::as_bytes).unwrap_or(&backup_branch);
        if desired != backup_branch {
            done.notes.push(Note::BranchNotValves);
        }
        if let Some(bytes) = live_branch.as_deref().filter(|_| clean.is_none()) {
            fsutil::write_atomic(&folder.join(format!("branch-damaged-{}.gi", crate::hash::sha1_hex(bytes))), bytes)?;
        }
        if live_branch.as_deref() != Some(desired) {
            fsutil::write_atomic(&self.dota.gameinfo_branch(), desired)?;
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

    pub fn check_setup(&self, selected: &Loadout) -> SetupCheck {
        let archive_ok = Archive::open(&self.dota.game_archive()).is_ok_and(|archive| {
            archive.verify_checksums().is_some_and(|s| s.all_ok())
                && archive.find(ITEMS_GAME).is_some_and(|item| {
                    archive.read_entry(item).is_ok_and(|data| !data.is_empty() && crate::hash::crc32(&data) == item.crc())
                })
        });
        let status = self.status().ok();
        let package = match status.as_ref().map(|s| &s.state) {
            Some(ModState::Off) if matches!(self.dota.mod_dir().try_exists(), Ok(false)) => PackageCheck::Off,
            None | Some(ModState::ChangedByOther(_)) => PackageCheck::Configuration,
            Some(ModState::On) => {
                let saved = self.load();
                if !status.as_ref().is_some_and(|s| s.package_is_current) {
                    PackageCheck::Outdated
                } else if install::check_saved(&self.dota.mod_dir(), &saved) {
                    PackageCheck::Verified
                } else {
                    PackageCheck::Repair
                }
            }
            Some(_) => PackageCheck::Repair,
        };
        let (installed_matches, installed_guides) = match (&status, package) {
            (Some(s), PackageCheck::Verified) => (
                Some(same_picks(&s.picks, selected.picks())
                    && (s.picks.is_empty() || s.effects_for == *selected.effects_for())),
                Some(!s.shop_builds_tag.is_empty()),
            ),
            (_, PackageCheck::Off) => (Some(selected.is_empty()), Some(false)),
            _ => (None, None),
        };
        SetupCheck {
            archive_ok, package, installed_matches, installed_guides,
            picks_ok: self.loadout().is_ok_and(|saved| saved == *selected),
            build: status.map(|s| s.version.build),
        }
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
        let archive_current = cur_len.is_some() && cur_mtime.is_some()
            && saved.pak01_dir_len == cur_len && saved.pak01_dir_mtime == cur_mtime;
        Ok(Status {
            package_is_current: !saved.package_id.is_empty() && saved.game_build == version.build && saved.rewrite_rules == REWRITE_RULES && archive_current,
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
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).and_then(|d| u64::try_from(d.as_nanos()).ok());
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
        missing.others.extend(others.filter(|file| !game_has_file(dota, archive, file) && bodies::ambient::fallback(archive, file).is_none()).cloned());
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
    let mut out: Vec<_> = stand_ins.into_iter().map(copy).collect::<Result<_>>()?;
    for &path in files {
        if let Some(color) = bodies::ambient::fallback(archive, path) {
            let target = format!("{path}_c");
            if !out.iter().any(|(known, _)| known == &target) {
                out.push((target, bodies::ambient::glow(color)?));
            }
        }
    }
    Ok(out)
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
