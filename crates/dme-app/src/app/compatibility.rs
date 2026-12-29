use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use dme_core::apply::{self, EffectsFor, HERO_EFFECT_SLOT, PERSONA_SELECTOR, Pick};
use dme_core::catalog::{Catalog, Gap};
use dme_core::engine::ITEMS_GAME;
use dme_core::fsutil;
use dme_core::heroes::{HeroFiles, UnitFiles};
use dme_core::items::{self, ItemsGame};
use dme_core::kv::Block;
use dme_core::loadout::Loadout;
use dme_core::resource;
use dme_core::trails;
use dme_core::vpk::Archive;
use eframe::egui::{self, CornerRadius, RichText, Stroke, Ui};
use serde::{Deserialize, Serialize};

use super::chrome::primary;
use super::sheets::modal_sheet;
use super::{App, Sheet};
use crate::http;
use crate::lang;
use crate::status::Tone;
use crate::theme;
use crate::views::loadout::Row;
use crate::views::{self, dim};
use crate::worker::{FileStamp, GameState};

const SNAPSHOT_FILE: &str = "compat_snapshot.json";
const HEROES_MODELS: &str = "models/heroes/";
const HERO_PARTICLE_MODELS: &str = "particles/models/heroes/";
const GAMEPLAY_MODELS: &str = "models/props_gameplay/";
const CREEP_MODELS: &str = "models/creeps/";
const STRUCTURE_MODELS: &str = "models/props_structures/";
const RUBICK_HERO: &str = "npc_dota_hero_rubick";
const RUBICK_MODELS: &str = "models/heroes/rubick/";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct NamedPick {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero_id: Option<String>,
    pub hero_name: String,
    pub slot_id: String,
    pub slot_name: String,
    pub item_id: String,
    pub item_name: String,
}

impl NamedPick {
    pub(super) fn owner_and_slot(&self) -> String {
        format!("{} · {}", self.hero_name, self.slot_name)
    }

    pub(super) fn summary(&self) -> String {
        format!("{} — {}", self.owner_and_slot(), self.item_name)
    }

    pub(super) fn open_target(&self, catalog: &Catalog) -> Option<views::Open> {
        match self.hero_id.as_deref() {
            Some(hero) if catalog.hero(hero).is_some() => {
                let row = if self.slot_id.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
                    Row::Sets
                } else if let Some(slot) = catalog.slot(Some(hero), &self.slot_id) {
                    Row::Slot(slot.id.clone())
                } else {
                    Row::Sets
                };
                Some(views::Open { hero: Some(hero.to_string()), row, search: String::new() })
            }
            Some(_) => None,
            None => {
                let row = catalog
                    .slot(None, &self.slot_id)
                    .map(|slot| Row::Slot(slot.id.clone()))
                    .or_else(|| catalog.world.first().map(|slot| Row::Slot(slot.id.clone())))?;
                Some(views::Open { hero: None, row, search: String::new() })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TargetKind {
    HeroBody,
    HeroForm,
    HeroSummon,
    WorldUnit,
}

impl TargetKind {
    fn label(self) -> &'static str {
        match self {
            TargetKind::HeroBody => tr!(CompatTargetHeroBody),
            TargetKind::HeroForm => tr!(CompatTargetHeroForm),
            TargetKind::HeroSummon => tr!(CompatTargetHeroSummon),
            TargetKind::WorldUnit => tr!(CompatTargetWorldUnit),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BodySwapInfo {
    style: Option<u32>,
    target: String,
    target_kind: TargetKind,
    source_model: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PlacementIndex {
    body_swaps: HashMap<String, Vec<BodySwapInfo>>,
    hero_skins: HashMap<String, Vec<(Option<u32>, u32)>>,
    auto_styled: HashSet<String>,
}

impl PlacementIndex {
    pub(super) fn read_from_archive(archive: &Archive) -> Option<PlacementIndex> {
        let vanilla = archive.read(ITEMS_GAME).ok()??;
        let game = ItemsGame::parse_fast(&vanilla).ok()?;
        let hero_files = HeroFiles::read(archive);
        let unit_files = UnitFiles::read(archive);
        Some(PlacementIndex::from_items_game(&game, &hero_files, &unit_files))
    }

    pub(super) fn from_items_game(game: &ItemsGame<'_>, hero_files: &HeroFiles, unit_files: &UnitFiles) -> PlacementIndex {
        let mut index = PlacementIndex::default();
        for item in game.items() {
            if item.is_default() {
                continue;
            }
            let Some(visuals) = item.visuals() else { continue };
            let switches_itself = item.switches_styles_itself();
            let is_hero = !item.heroes.is_empty();
            let is_rubick = item.used_by(RUBICK_HERO);
            let mut swaps = Vec::new();
            let mut skins = Vec::new();

            for pair in visuals.pairs() {
                let Some(block) = pair.value.as_block() else { continue };
                if block.str("spawn_in_loadout_only").and_then(as_text).is_some_and(|v| v.trim() == "1") {
                    continue;
                }
                let style = block.str("style").and_then(parse_u32);
                let Some(kind) = block.str("type").and_then(as_text).map(str::trim) else { continue };

                if is_hero && kind.eq_ignore_ascii_case("model_skin") {
                    if block.str("asset").is_some() || block.str("criteria").is_some() {
                        continue;
                    }
                    if switches_itself && style.is_some_and(|s| s > 0) {
                        continue;
                    }
                    if let Some(skin) = block.str("skin").and_then(parse_u32).filter(|&s| s > 0) {
                        skins.push((style, skin));
                    }
                    continue;
                }

                let is_swap = kind.eq_ignore_ascii_case("entity_model")
                    || kind.eq_ignore_ascii_case("entity_clientside_model")
                    || kind.eq_ignore_ascii_case("hero_model_change");
                if !is_swap {
                    continue;
                }
                let asset = block.str("asset").and_then(as_text).map(str::trim).unwrap_or("");
                let modifier = block.str("modifier").and_then(as_text).map(str::trim).unwrap_or("");
                if asset.is_empty() || asset.eq_ignore_ascii_case("npc_dota_loadout_generic") {
                    continue;
                }
                let mod_norm = resource::normal(modifier);
                if !mod_norm.ends_with(".vmdl") {
                    continue;
                }
                if is_rubick && !is_rubick_own_target(asset) {
                    continue;
                }
                if !is_hero && is_ancient_event_model(visuals, kind, asset, &mod_norm) {
                    continue;
                }
                if is_hero && !kind.eq_ignore_ascii_case("hero_model_change") && is_cosmetic_upgrade_asset(asset) {
                    continue;
                }
                let Some((target, target_kind)) = resolve_swap_target(kind, asset, is_hero, hero_files, unit_files) else {
                    continue;
                };
                if target == mod_norm {
                    continue;
                }
                let info = BodySwapInfo { style, target, target_kind, source_model: mod_norm };
                if !swaps.contains(&info) {
                    swaps.push(info);
                }
            }

            if !swaps.is_empty() || !skins.is_empty() {
                if switches_itself {
                    index.auto_styled.insert(item.id.to_string());
                }
                if !swaps.is_empty() {
                    index.body_swaps.insert(item.id.to_string(), swaps);
                }
                if !skins.is_empty() {
                    index.hero_skins.insert(item.id.to_string(), skins);
                }
            }
        }
        index
    }

    fn swaps_for(&self, item_id: &str, style: u32) -> impl Iterator<Item = &BodySwapInfo> {
        let active = if self.auto_styled.contains(item_id) { 0 } else { style };
        self.body_swaps
            .get(item_id)
            .into_iter()
            .flat_map(move |list| list.iter().filter(move |info| info.style.is_none() || info.style == Some(active)))
    }

    fn hero_skin_for(&self, item_id: &str, style: u32) -> Option<u32> {
        let active = if self.auto_styled.contains(item_id) { 0 } else { style };
        self.hero_skins
            .get(item_id)?
            .iter()
            .filter(|(s, _)| s.is_none() || *s == Some(active))
            .map(|(_, skin)| *skin)
            .next_back()
    }
}

fn is_rubick_own_target(asset: &str) -> bool {
    asset.eq_ignore_ascii_case(RUBICK_HERO) || resource::normal(asset).starts_with(RUBICK_MODELS)
}

fn is_hero_asset(asset: &str) -> bool {
    asset.as_bytes().get(..14).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"npc_dota_hero_"))
}

fn is_cosmetic_upgrade_asset(asset: &str) -> bool {
    let norm = resource::normal(asset);
    norm.ends_with(".vmdl")
        && norm != apply::EMPTY_MODEL
        && !norm.starts_with(HEROES_MODELS)
        && !norm.starts_with(HERO_PARTICLE_MODELS)
}

fn is_ancient_event_model(visuals: Block<'_>, kind: &str, asset: &str, mod_norm: &str) -> bool {
    kind.eq_ignore_ascii_case("entity_clientside_model")
        && mod_norm.starts_with("models/mh_monsters/")
        && visuals.pairs().filter_map(|p| p.value.as_block()).any(|event| {
            event.str("type") == Some(b"gameevent_ancient_animation")
                && event.block("random_clientside_model_assets").and_then(|names| names.str(asset)) == Some(b"1")
        })
}

fn resolve_swap_target(
    kind: &str,
    asset: &str,
    is_hero: bool,
    hero_files: &HeroFiles,
    unit_files: &UnitFiles,
) -> Option<(String, TargetKind)> {
    if kind.eq_ignore_ascii_case("hero_model_change") {
        if !is_hero {
            return None;
        }
        let norm = resource::normal(asset);
        return norm.starts_with(HEROES_MODELS).then_some((norm, TargetKind::HeroForm));
    }
    if is_hero_asset(asset) {
        let resolved = hero_files
            .model(asset)
            .map(resource::normal)
            .unwrap_or_else(|| asset.to_ascii_lowercase());
        if is_hero {
            let allowed = resolved.starts_with(HEROES_MODELS)
                || resolved.starts_with(HERO_PARTICLE_MODELS)
                || resolved.starts_with("npc_dota_hero_");
            return allowed.then_some((resolved, TargetKind::HeroBody));
        }
        return resolved.starts_with(HEROES_MODELS).then_some((resolved, TargetKind::WorldUnit));
    }
    let norm_asset = resource::normal(asset);
    let resolved = if norm_asset.ends_with(".vmdl") {
        norm_asset
    } else {
        resource::normal(unit_files.model(asset)?)
    };
    if is_hero {
        let allowed = resolved.starts_with(HEROES_MODELS) || resolved.starts_with(HERO_PARTICLE_MODELS);
        allowed.then_some((resolved, TargetKind::HeroSummon))
    } else {
        let allowed = resolved.starts_with(GAMEPLAY_MODELS)
            || resolved.starts_with(CREEP_MODELS)
            || resolved.starts_with(STRUCTURE_MODELS)
            || resolved.starts_with(HEROES_MODELS);
        allowed.then_some((resolved, TargetKind::WorldUnit))
    }
}

fn as_text(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok()
}

fn parse_u32(bytes: &[u8]) -> Option<u32> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Conflict {
    PersonaAndRegular {
        hero_id: String,
        hero_name: String,
        persona_label: String,
        regular_items: Vec<NamedPick>,
    },
    MultiplePersonas {
        hero_id: String,
        hero_name: String,
        groups: Vec<(u32, String, Vec<NamedPick>)>,
    },
    SharedDefault {
        slot_id: String,
        slot_name: String,
        first: NamedPick,
        second: NamedPick,
    },
    DuplicateSlot {
        hero_id: Option<String>,
        place: String,
        slot_id: String,
        items: Vec<String>,
    },
    CompetingBodyModel {
        hero_id: Option<String>,
        hero_name: String,
        target_kind: TargetKind,
        items: Vec<NamedPick>,
    },
    CompetingHeroSkin {
        hero_id: String,
        hero_name: String,
        items: Vec<(NamedPick, u32)>,
    },
    WorldEffectsReachNobody {
        picks: Vec<NamedPick>,
        empty_chosen_list: bool,
    },
    DuplicateHeroEffect {
        hero_id: String,
        hero_name: String,
        effect_name: String,
        slot_pick: NamedPick,
    },
}

impl Conflict {
    pub(super) fn is_blocking(&self) -> bool {
        matches!(
            self,
            Conflict::PersonaAndRegular { .. }
                | Conflict::MultiplePersonas { .. }
                | Conflict::SharedDefault { .. }
                | Conflict::DuplicateSlot { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AssetIssue {
    pub pick: NamedPick,
    pub gap: Gap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PatchChangeKind {
    Removed,
    StyleReset { old_style: String, new_style: String },
    EffectRemoved { effect_name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PatchChange {
    pub pick: NamedPick,
    pub kind: PatchChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PatchStatus {
    NotCheckedYet,
    CheckingUpdate { from_build: String, to_build: String, hotfix: bool },
    Stale { catalog_build: String, game_build: String, hotfix: bool },
    Checked { build: String, updated_from: Option<String>, hotfix: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlacementStatus {
    NotNeeded,
    Ready,
    Pending,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub patch_status: PatchStatus,
    pub placement_status: PlacementStatus,
    pub patch_changes: Vec<PatchChange>,
    pub patch_reviewed: bool,
    pub conflicts: Vec<Conflict>,
    pub missing_files: Vec<AssetIssue>,
    pub catalog_unread: bool,
    pub has_picks: bool,
    pub signature: u64,
}

impl Report {
    pub(super) fn blocking_count(&self) -> usize {
        self.conflicts.iter().filter(|c| c.is_blocking()).count()
    }

    pub(super) fn has_blocking(&self) -> bool {
        self.conflicts.iter().any(Conflict::is_blocking)
    }

    pub(super) fn warning_conflict_count(&self) -> usize {
        self.conflicts.iter().filter(|c| !c.is_blocking()).count()
    }

    pub(super) fn missing_file_count(&self) -> usize {
        self.missing_files.len()
    }

    pub(super) fn unreviewed_update_count(&self) -> usize {
        if self.patch_reviewed { 0 } else { self.patch_changes.len() }
    }

    pub(super) fn is_stale(&self) -> bool {
        matches!(self.patch_status, PatchStatus::Stale { .. })
    }

    pub(super) fn is_checking_update(&self) -> bool {
        matches!(self.patch_status, PatchStatus::CheckingUpdate { .. })
    }

    pub(super) fn is_all_clear(&self) -> bool {
        !self.has_blocking()
            && self.warning_conflict_count() == 0
            && self.missing_file_count() == 0
            && self.unreviewed_update_count() == 0
            && !self.is_stale()
            && !self.is_checking_update()
            && !matches!(self.placement_status, PlacementStatus::Pending | PlacementStatus::Unavailable)
    }

    pub(super) fn needs_pre_play_review(&self, acknowledged: Option<u64>) -> bool {
        if self.has_blocking() {
            return true;
        }
        let has_notice = self.warning_conflict_count() > 0
            || self.missing_file_count() > 0
            || self.unreviewed_update_count() > 0
            || (self.is_stale() && self.has_picks)
            || self.placement_status == PlacementStatus::Pending;
        has_notice && acknowledged != Some(self.signature)
    }

    pub(super) fn footer_badge(&self) -> Option<(Tone, String)> {
        let blocking = self.blocking_count();
        if blocking > 0 {
            return Some((Tone::Warn, tr!(CompatFooterBlocking, count = blocking)));
        }
        if self.is_checking_update() && (self.has_picks || self.unreviewed_update_count() > 0) {
            return Some((Tone::Plain, tr!(CompatFooterChecking).to_string()));
        }
        if self.is_stale() && self.has_picks {
            return Some((Tone::Warn, tr!(CompatFooterStale).to_string()));
        }
        let updates = self.unreviewed_update_count();
        if updates > 0 {
            return Some((Tone::Warn, tr!(CompatFooterUpdated, count = updates)));
        }
        let notices = self.warning_conflict_count() + self.missing_file_count();
        if notices > 0 {
            return Some((Tone::Warn, tr!(CompatFooterWarnings, count = notices)));
        }
        if self.placement_status == PlacementStatus::Pending {
            return Some((Tone::Plain, tr!(CompatPlacementChecking).to_string()));
        }
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SavedPickMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hero: Option<String>,
    hero_name: String,
    slot: String,
    slot_name: String,
    item: String,
    item_name: String,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    style: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect_name: Option<String>,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Snapshot {
    build: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_len: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_mtime_ns: Option<u64>,
    #[serde(default)]
    picks: Vec<SavedPickMeta>,
}

#[derive(Default)]
struct SnapshotWriter {
    latest: Arc<Mutex<Option<(PathBuf, Snapshot)>>>,
    running: Arc<AtomicBool>,
}

impl SnapshotWriter {
    fn enqueue(&self, data_dir: &Path, snapshot: Snapshot) {
        if let Ok(mut slot) = self.latest.lock() {
            *slot = Some((data_dir.to_path_buf(), snapshot));
        }
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let latest = Arc::clone(&self.latest);
        let running = Arc::clone(&self.running);
        if http::try_spawn("compat snapshot", move || {
            loop {
                let next = latest.lock().ok().and_then(|mut slot| slot.take());
                match next {
                    Some((dir, snap)) => snap.save_blocking(&dir),
                    None => {
                        running.store(false, Ordering::Release);
                        let more = latest.lock().ok().is_some_and(|slot| slot.is_some());
                        if !more || running.swap(true, Ordering::AcqRel) {
                            break;
                        }
                    }
                }
            }
        })
        .is_err()
        {
            self.running.store(false, Ordering::Release);
        }
    }
}

impl Snapshot {
    fn load(data_dir: &Path) -> Option<Snapshot> {
        let path = data_dir.join(SNAPSHOT_FILE);
        let bytes = std::fs::read(fsutil::long_path(&path).as_ref()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn save_blocking(&self, data_dir: &Path) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = fsutil::create_dir_all(data_dir);
            let _ = fsutil::write_atomic(&data_dir.join(SNAPSHOT_FILE), &bytes);
        }
    }

    fn stamp_pair(&self) -> (Option<u64>, Option<u64>) {
        (self.archive_len, self.archive_mtime_ns)
    }

    fn find(&self, pick: &Pick) -> Option<&SavedPickMeta> {
        self.picks.iter().find(|meta| {
            same_owner(meta.hero.as_deref(), pick.hero.as_deref())
                && meta.slot.eq_ignore_ascii_case(&pick.slot)
                && meta.item == pick.item
        })
    }
}

fn stamp_to_pair(stamp: FileStamp) -> (Option<u64>, Option<u64>) {
    match stamp {
        Some((len, mtime)) => (
            Some(len),
            mtime.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).and_then(|d| u64::try_from(d.as_nanos()).ok()),
        ),
        None => (None, None),
    }
}

fn same_owner(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ReportKey {
    loadout_rev: u64,
    catalog_ptr: usize,
    placement_gen: u64,
    placement_state_tag: u8,
    patch_rev: u64,
    read_at: Option<String>,
    archive_stamp: FileStamp,
    game_build: Option<String>,
    game_stamp: FileStamp,
    checking: bool,
    lang: &'static str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PlacementState {
    #[default]
    NotLoaded,
    Loading,
    Ready,
    Failed,
}

impl PlacementState {
    fn tag(self) -> u8 {
        match self {
            PlacementState::NotLoaded => 0,
            PlacementState::Loading => 1,
            PlacementState::Ready => 2,
            PlacementState::Failed => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SheetState {
    pub pending_play: Option<bool>,
}

impl SheetState {
    pub(super) fn review() -> SheetState {
        SheetState { pending_play: None }
    }

    pub(super) fn for_play(launch_game: bool) -> SheetState {
        SheetState { pending_play: Some(launch_game) }
    }
}

#[derive(Default)]
pub(super) struct State {
    snapshot: Option<Snapshot>,
    snapshot_saved_key: Option<(u64, usize, String, FileStamp)>,
    snapshot_writer: SnapshotWriter,
    placement: Option<Arc<PlacementIndex>>,
    placement_state: PlacementState,
    placement_gen: u64,
    placement_coming: Option<(u64, Receiver<Option<PlacementIndex>>)>,
    patch_changes: Vec<PatchChange>,
    patch_reviewed: bool,
    patch_rev: u64,
    updated_from: Option<String>,
    hotfix: bool,
    acknowledged_signature: Option<u64>,
    cached_report: Option<(ReportKey, Arc<Report>)>,
}

impl State {
    pub(super) fn open(&mut self, data_dir: &Path) {
        self.snapshot = Snapshot::load(data_dir);
        self.snapshot_saved_key = None;
        self.cached_report = None;
    }

    pub(super) fn load_placement_index(&mut self, archive: &Arc<Archive>, ctx: &egui::Context) {
        self.placement = None;
        self.placement_gen = self.placement_gen.wrapping_add(1);
        self.placement_coming = None;
        self.cached_report = None;
        if !archive.contains(ITEMS_GAME) {
            self.placement_state = PlacementState::NotLoaded;
            return;
        }
        self.placement_state = PlacementState::Loading;
        let generation = self.placement_gen;
        let (tx, rx) = mpsc::channel();
        self.placement_coming = Some((generation, rx));
        let archive = Arc::clone(archive);
        let ctx = ctx.clone();
        if http::try_spawn("placement index", move || {
            let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| PlacementIndex::read_from_archive(&archive)))
                .ok()
                .flatten();
            let _ = tx.send(built);
            ctx.request_repaint();
        })
        .is_err()
        {
            self.placement_coming = None;
            self.placement_state = PlacementState::Failed;
        }
    }

    pub(super) fn poll(&mut self) {
        let Some((generation, rx)) = &self.placement_coming else { return };
        match rx.try_recv() {
            Ok(index) => {
                if *generation == self.placement_gen {
                    match index {
                        Some(index) => {
                            self.placement = Some(Arc::new(index));
                            self.placement_state = PlacementState::Ready;
                        }
                        None => {
                            self.placement = None;
                            self.placement_state = PlacementState::Failed;
                        }
                    }
                    self.placement_gen = self.placement_gen.wrapping_add(1);
                    self.cached_report = None;
                }
                self.placement_coming = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                if *generation == self.placement_gen {
                    self.placement = None;
                    self.placement_state = PlacementState::Failed;
                    self.placement_gen = self.placement_gen.wrapping_add(1);
                    self.cached_report = None;
                }
                self.placement_coming = None;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_reconciliation(
        &mut self,
        old_catalog: Option<&Catalog>,
        new_catalog: &Catalog,
        loadout_before: &Loadout,
        prev_build: Option<&str>,
        prev_stamp: FileStamp,
        new_build: &str,
        new_stamp: FileStamp,
    ) -> Vec<PatchChange> {
        let prev_known_build = prev_build
            .filter(|b| !b.is_empty())
            .or_else(|| self.snapshot.as_ref().map(|s| s.build.as_str()).filter(|b| !b.is_empty()));
        let prev_known_stamp = if prev_stamp.is_some() {
            stamp_to_pair(prev_stamp)
        } else {
            self.snapshot.as_ref().map_or((None, None), Snapshot::stamp_pair)
        };
        let new_stamp_pair = stamp_to_pair(new_stamp);

        let build_changed = prev_known_build.is_some_and(|old| !new_build.is_empty() && old != new_build);
        let stamp_changed = prev_known_stamp.0.is_some()
            && new_stamp_pair.0.is_some()
            && prev_known_stamp != new_stamp_pair;

        let changes = diff_reconciliation(old_catalog, self.snapshot.as_ref(), new_catalog, loadout_before.picks());

        if build_changed {
            self.updated_from = prev_known_build.map(str::to_string);
            self.hotfix = false;
        } else if stamp_changed {
            self.updated_from = None;
            self.hotfix = true;
        }

        if !changes.is_empty() {
            self.patch_changes = changes.clone();
            self.patch_reviewed = false;
            self.acknowledged_signature = None;
            self.patch_rev = self.patch_rev.wrapping_add(1);
            self.cached_report = None;
        } else if build_changed || stamp_changed {
            self.patch_changes.clear();
            self.patch_reviewed = true;
            self.patch_rev = self.patch_rev.wrapping_add(1);
            self.cached_report = None;
        }
        changes
    }

    pub(super) fn save_snapshot_if_dirty(
        &mut self,
        data_dir: &Path,
        catalog: &Arc<Catalog>,
        loadout: &Loadout,
        loadout_rev: u64,
        build: &str,
        stamp: FileStamp,
    ) {
        let key = (loadout_rev, Arc::as_ptr(catalog) as usize, build.to_string(), stamp);
        if self.snapshot_saved_key.as_ref() == Some(&key) {
            return;
        }
        let (archive_len, archive_mtime_ns) = stamp_to_pair(stamp);
        let all_picks = loadout.picks().iter().chain(loadout.kept_away().iter());
        let picks = all_picks.map(|pick| build_saved_meta(catalog, pick)).collect();
        let snapshot = Snapshot { build: build.to_string(), archive_len, archive_mtime_ns, picks };
        self.snapshot = Some(snapshot.clone());
        self.snapshot_saved_key = Some(key);
        self.snapshot_writer.enqueue(data_dir, snapshot);
    }

    pub(super) fn mark_patch_reviewed(&mut self) {
        if !self.patch_reviewed {
            self.patch_reviewed = true;
            self.patch_rev = self.patch_rev.wrapping_add(1);
            self.cached_report = None;
        }
    }

    pub(super) fn acknowledge(&mut self, signature: u64) {
        self.acknowledged_signature = Some(signature);
        self.mark_patch_reviewed();
    }

    #[cfg(test)]
    fn wait_snapshot_for_test(&self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.snapshot_writer.running.load(Ordering::Acquire) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

fn diff_reconciliation(
    old_catalog: Option<&Catalog>,
    snapshot: Option<&Snapshot>,
    new_catalog: &Catalog,
    picks: &[Pick],
) -> Vec<PatchChange> {
    let mut changes = Vec::new();
    for pick in picks {
        match new_catalog.settled(pick) {
            None => {
                let named = resolve_named_pick(pick, old_catalog, snapshot, Some(new_catalog));
                changes.push(PatchChange { pick: named, kind: PatchChangeKind::Removed });
            }
            Some(settled) if settled != *pick => {
                if trails::is_pick(pick) && trails::canonical_legacy(&pick.item).is_some() {
                    continue;
                }
                let named = resolve_named_pick(&settled, Some(new_catalog), snapshot, old_catalog);
                if settled.style != pick.style {
                    let old_style = resolve_style_name(pick, old_catalog, snapshot, Some(new_catalog));
                    let new_style = resolve_style_name(&settled, Some(new_catalog), None, None);
                    changes.push(PatchChange {
                        pick: named.clone(),
                        kind: PatchChangeKind::StyleReset { old_style, new_style },
                    });
                }
                if settled.effect != pick.effect
                    && let Some(old_effect) = pick.effect
                {
                    let effect_name = resolve_effect_name(pick, old_effect, old_catalog, snapshot, Some(new_catalog));
                    changes.push(PatchChange {
                        pick: named,
                        kind: PatchChangeKind::EffectRemoved { effect_name },
                    });
                }
            }
            Some(_) => {}
        }
    }
    changes
}

fn build_saved_meta(catalog: &Catalog, pick: &Pick) -> SavedPickMeta {
    let named = resolve_named_pick(pick, Some(catalog), None, None);
    let style_name = (pick.style > 0).then(|| resolve_style_name(pick, Some(catalog), None, None));
    let effect_name = pick.effect.map(|id| resolve_effect_name(pick, id, Some(catalog), None, None));
    SavedPickMeta {
        hero: pick.hero.clone(),
        hero_name: named.hero_name,
        slot: pick.slot.clone(),
        slot_name: named.slot_name,
        item: pick.item.clone(),
        item_name: named.item_name,
        style: pick.style,
        style_name,
        effect: pick.effect,
        effect_name,
    }
}

fn resolve_named_pick(
    pick: &Pick,
    primary_catalog: Option<&Catalog>,
    snapshot: Option<&Snapshot>,
    fallback_catalog: Option<&Catalog>,
) -> NamedPick {
    let snap = snapshot.and_then(|s| s.find(pick));
    let hero_name = match pick.hero.as_deref() {
        Some(hero) => primary_catalog
            .and_then(|c| c.any_hero(hero))
            .or_else(|| fallback_catalog.and_then(|c| c.any_hero(hero)))
            .map(|h| h.name.clone())
            .or_else(|| snap.map(|s| s.hero_name.clone()))
            .unwrap_or_else(|| items::hero_short_name(hero).replace('_', " ")),
        None => tr!(WorldOwner).to_string(),
    };

    if pick.hero.is_some() && pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
        let item_name = pick
            .item
            .parse::<u32>()
            .ok()
            .and_then(|id| {
                primary_catalog
                    .and_then(|c| c.hero_effects.iter().find(|e| e.id == id))
                    .or_else(|| fallback_catalog.and_then(|c| c.hero_effects.iter().find(|e| e.id == id)))
                    .map(|e| e.name.clone())
            })
            .or_else(|| snap.map(|s| s.item_name.clone()))
            .unwrap_or_else(|| format!("#{}", pick.item));
        return NamedPick {
            hero_id: pick.hero.clone(),
            hero_name,
            slot_id: pick.slot.clone(),
            slot_name: tr!(SpecialEffect).to_string(),
            item_id: pick.item.clone(),
            item_name,
        };
    }

    let slot_name = primary_catalog
        .and_then(|c| c.slot(pick.hero.as_deref(), &pick.slot))
        .or_else(|| fallback_catalog.and_then(|c| c.slot(pick.hero.as_deref(), &pick.slot)))
        .map(|s| s.name.clone())
        .or_else(|| snap.map(|s| s.slot_name.clone()))
        .unwrap_or_else(|| pick.slot.replace('_', " "));

    let item_name = primary_catalog
        .and_then(|c| c.entry(pick))
        .or_else(|| fallback_catalog.and_then(|c| c.entry(pick)))
        .map(|e| e.name.clone())
        .or_else(|| snap.map(|s| s.item_name.clone()))
        .unwrap_or_else(|| format!("#{}", pick.item));

    NamedPick {
        hero_id: pick.hero.clone(),
        hero_name,
        slot_id: pick.slot.clone(),
        slot_name,
        item_id: pick.item.clone(),
        item_name,
    }
}

fn resolve_style_name(
    pick: &Pick,
    primary_catalog: Option<&Catalog>,
    snapshot: Option<&Snapshot>,
    fallback_catalog: Option<&Catalog>,
) -> String {
    if pick.hero.is_some() && pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
        return trails::prismatic_color(pick.style)
            .map(|c| crate::lang::words::prismatic_color(c).to_string())
            .unwrap_or_else(|| tr!(TrailDefaultColor).to_string());
    }
    if let Some(name) = primary_catalog
        .and_then(|c| c.entry(pick))
        .and_then(|e| e.in_style(pick.style).0)
        .or_else(|| fallback_catalog.and_then(|c| c.entry(pick)).and_then(|e| e.in_style(pick.style).0))
    {
        return name.to_string();
    }
    if let Some(name) = snapshot
        .and_then(|s| s.find(pick))
        .filter(|m| m.style == pick.style)
        .and_then(|m| m.style_name.as_deref())
    {
        return name.to_string();
    }
    if pick.style == 0 {
        tr!(Default).to_string()
    } else {
        format!("#{}", pick.style + 1)
    }
}

fn resolve_effect_name(
    pick: &Pick,
    effect_id: u32,
    primary_catalog: Option<&Catalog>,
    snapshot: Option<&Snapshot>,
    fallback_catalog: Option<&Catalog>,
) -> String {
    let find_in = |catalog: &Catalog| {
        catalog
            .slot(pick.hero.as_deref(), &pick.slot)
            .and_then(|slot| slot.effect(effect_id))
            .or_else(|| catalog.hero_effects.iter().find(|fx| fx.id == effect_id))
            .map(|fx| fx.name.clone())
    };
    primary_catalog
        .and_then(find_in)
        .or_else(|| fallback_catalog.and_then(find_in))
        .or_else(|| {
            snapshot
                .and_then(|s| s.find(pick))
                .filter(|m| m.effect == Some(effect_id))
                .and_then(|m| m.effect_name.clone())
        })
        .unwrap_or_else(|| format!("#{effect_id}"))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn analyze(
    catalog: &Catalog,
    picks: &[Pick],
    effects_for: &EffectsFor,
    placement: Option<&PlacementIndex>,
    placement_status: PlacementStatus,
    patch_status: PatchStatus,
    patch_changes: Vec<PatchChange>,
    patch_reviewed: bool,
) -> Report {
    let mut conflicts = Vec::new();
    let mut missing_files = Vec::new();

    let mut by_place: BTreeMap<(Option<String>, String), Vec<&Pick>> = BTreeMap::new();
    for pick in picks {
        by_place
            .entry((pick.hero.as_deref().map(str::to_ascii_lowercase), pick.slot.to_ascii_lowercase()))
            .or_default()
            .push(pick);
    }
    for ((hero_lower, slot_lower), group) in &by_place {
        if group.len() > 1 {
            let first_named = resolve_named_pick(group[0], Some(catalog), None, None);
            let items: Vec<String> = group
                .iter()
                .map(|p| resolve_named_pick(p, Some(catalog), None, None).item_name)
                .collect();
            conflicts.push(Conflict::DuplicateSlot {
                hero_id: hero_lower.clone(),
                place: first_named.owner_and_slot(),
                slot_id: slot_lower.clone(),
                items,
            });
        }
    }

    let mut persona_blocked_heroes: HashSet<String> = HashSet::new();
    let mut by_hero: BTreeMap<String, Vec<&Pick>> = BTreeMap::new();
    for pick in picks {
        if let Some(hero) = pick.hero.as_deref() {
            by_hero.entry(hero.to_ascii_lowercase()).or_default().push(pick);
        }
    }
    for (hero_lower, hero_picks) in &by_hero {
        let hero_name = catalog
            .any_hero(hero_lower)
            .map(|h| h.name.clone())
            .unwrap_or_else(|| items::hero_short_name(hero_lower).replace('_', " "));
        let hero_slots = catalog.slots(Some(hero_lower));
        let mut persona_groups: BTreeMap<u32, (String, Vec<NamedPick>)> = BTreeMap::new();
        let mut regular_conflicts: Vec<NamedPick> = Vec::new();
        let mut unknown_persona_pick: Option<NamedPick> = None;

        for &pick in hero_picks {
            if pick.slot.eq_ignore_ascii_case(PERSONA_SELECTOR) {
                let named = resolve_named_pick(pick, Some(catalog), None, None);
                let num = catalog.entry(pick).and_then(|e| e.persona);
                match num {
                    Some(n) => {
                        let entry = persona_groups.entry(n).or_insert_with(|| (named.item_name.clone(), Vec::new()));
                        entry.0 = named.item_name.clone();
                        entry.1.push(named);
                    }
                    None => unknown_persona_pick = Some(named),
                }
            } else if let Some(n) = items::persona_number_of(&pick.slot) {
                let named = resolve_named_pick(pick, Some(catalog), None, None);
                let persona_title = hero_slots
                    .iter()
                    .find(|s| s.id.eq_ignore_ascii_case(PERSONA_SELECTOR))
                    .and_then(|s| s.items.iter().find(|e| e.persona == Some(n)))
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| format!("Persona #{n}"));
                persona_groups.entry(n).or_insert_with(|| (persona_title, Vec::new())).1.push(named);
            } else if apply::persona_takes_the_place_of(&pick.slot) {
                regular_conflicts.push(resolve_named_pick(pick, Some(catalog), None, None));
            }
        }

        if persona_groups.len() > 1 {
            persona_blocked_heroes.insert(hero_lower.clone());
            let groups = persona_groups
                .into_iter()
                .map(|(num, (label, items))| (num, label, items))
                .collect();
            conflicts.push(Conflict::MultiplePersonas {
                hero_id: hero_lower.clone(),
                hero_name: hero_name.clone(),
                groups,
            });
        } else if (!persona_groups.is_empty() || unknown_persona_pick.is_some()) && !regular_conflicts.is_empty() {
            persona_blocked_heroes.insert(hero_lower.clone());
            let persona_label = persona_groups
                .values()
                .next()
                .map(|(label, _)| label.clone())
                .or_else(|| unknown_persona_pick.map(|p| p.item_name))
                .unwrap_or_default();
            conflicts.push(Conflict::PersonaAndRegular {
                hero_id: hero_lower.clone(),
                hero_name,
                persona_label,
                regular_items: regular_conflicts,
            });
        }
    }

    let mut shared_pairs_seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    for (i, a) in picks.iter().enumerate() {
        let Some(hero_a) = a.hero.as_deref() else { continue };
        let Some(slot_a) = catalog.slot(Some(hero_a), &a.slot) else { continue };
        for b in picks.iter().skip(i + 1) {
            let Some(hero_b) = b.hero.as_deref() else { continue };
            if hero_a.eq_ignore_ascii_case(hero_b) || !a.slot.eq_ignore_ascii_case(&b.slot) {
                continue;
            }
            let shared_by_list = slot_a.shared_with.iter().any(|s| s.id.eq_ignore_ascii_case(hero_b));
            let shared_by_default_id = !slot_a.default.id.is_empty()
                && catalog
                    .slot(Some(hero_b), &b.slot)
                    .is_some_and(|slot_b| slot_b.default.id == slot_a.default.id);
            if !shared_by_list && !shared_by_default_id {
                continue;
            }
            let (low, high) = if hero_a.to_ascii_lowercase() < hero_b.to_ascii_lowercase() {
                (hero_a.to_ascii_lowercase(), hero_b.to_ascii_lowercase())
            } else {
                (hero_b.to_ascii_lowercase(), hero_a.to_ascii_lowercase())
            };
            if shared_pairs_seen.insert((low, high, slot_a.id.to_ascii_lowercase())) {
                conflicts.push(Conflict::SharedDefault {
                    slot_id: slot_a.id.clone(),
                    slot_name: slot_a.name.clone(),
                    first: resolve_named_pick(a, Some(catalog), None, None),
                    second: resolve_named_pick(b, Some(catalog), None, None),
                });
            }
        }
    }

    if let Some(index) = placement {
        type SwapContenders<'a> = (TargetKind, Vec<(&'a Pick, String)>);
        let mut by_target: BTreeMap<(Option<String>, String), SwapContenders<'_>> = BTreeMap::new();
        for pick in picks {
            if !is_wearable_or_unit_pick(pick) {
                continue;
            }
            if let Some(hero) = pick.hero.as_deref()
                && persona_blocked_heroes.contains(&hero.to_ascii_lowercase())
            {
                continue;
            }
            for swap in index.swaps_for(&pick.item, pick.style) {
                let owner_key = pick.hero.as_deref().map(str::to_ascii_lowercase);
                let entry = by_target
                    .entry((owner_key, swap.target.clone()))
                    .or_insert_with(|| (swap.target_kind, Vec::new()));
                entry.1.push((pick, swap.source_model.clone()));
            }
        }
        for ((owner_key, _target), (target_kind, mut contenders)) in by_target {
            if contenders.len() < 2 {
                continue;
            }
            if owner_key.is_some() {
                let has_persona_part = contenders.iter().any(|(p, _)| items::persona_number_of(&p.slot).is_some());
                if has_persona_part {
                    contenders.retain(|(p, _)| !p.slot.eq_ignore_ascii_case(PERSONA_SELECTOR));
                }
            }
            let distinct_models: BTreeSet<&str> = contenders.iter().map(|(_, m)| m.as_str()).collect();
            if distinct_models.len() < 2 {
                continue;
            }
            let mut items_named: Vec<NamedPick> = Vec::new();
            let mut seen_slots: BTreeSet<String> = BTreeSet::new();
            for (pick, _) in contenders {
                if seen_slots.insert(pick.slot.to_ascii_lowercase()) {
                    items_named.push(resolve_named_pick(pick, Some(catalog), None, None));
                }
            }
            if items_named.len() >= 2 {
                let hero_name = match owner_key.as_deref() {
                    Some(hero) => catalog
                        .any_hero(hero)
                        .map(|h| h.name.clone())
                        .unwrap_or_else(|| items::hero_short_name(hero).replace('_', " ")),
                    None => tr!(WorldOwner).to_string(),
                };
                conflicts.push(Conflict::CompetingBodyModel {
                    hero_id: owner_key,
                    hero_name,
                    target_kind,
                    items: items_named,
                });
            }
        }

        for (hero_lower, hero_picks) in &by_hero {
            if persona_blocked_heroes.contains(hero_lower) {
                continue;
            }
            let mut skin_picks: Vec<(NamedPick, u32)> = Vec::new();
            let mut distinct_skins: BTreeSet<u32> = BTreeSet::new();
            for &pick in hero_picks {
                if !is_wearable_or_unit_pick(pick) {
                    continue;
                }
                if let Some(skin) = index.hero_skin_for(&pick.item, pick.style) {
                    distinct_skins.insert(skin);
                    skin_picks.push((resolve_named_pick(pick, Some(catalog), None, None), skin));
                }
            }
            if distinct_skins.len() >= 2 {
                let hero_name = catalog
                    .any_hero(hero_lower)
                    .map(|h| h.name.clone())
                    .unwrap_or_else(|| items::hero_short_name(hero_lower).replace('_', " "));
                conflicts.push(Conflict::CompetingHeroSkin {
                    hero_id: hero_lower.clone(),
                    hero_name,
                    items: skin_picks,
                });
            }
        }
    }

    if apply::reach_nobody(picks, effects_for) {
        let affected: Vec<NamedPick> = picks
            .iter()
            .filter(|pick| apply::is_for_heroes(pick))
            .map(|pick| resolve_named_pick(pick, Some(catalog), None, None))
            .collect();
        if !affected.is_empty() {
            conflicts.push(Conflict::WorldEffectsReachNobody {
                picks: affected,
                empty_chosen_list: matches!(effects_for, EffectsFor::These(list) if list.is_empty()),
            });
        }
    }

    for (hero_lower, hero_picks) in &by_hero {
        let Some(hero_fx_id) = hero_picks
            .iter()
            .find(|p| p.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT))
            .and_then(|p| p.item.parse::<u32>().ok())
        else {
            continue;
        };
        let Some(fx) = catalog.hero_effects.iter().find(|e| e.id == hero_fx_id && e.colorable) else {
            continue;
        };
        for &pick in hero_picks {
            if pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
                continue;
            }
            if pick.effective_effect() == Some(hero_fx_id) {
                let named = resolve_named_pick(pick, Some(catalog), None, None);
                conflicts.push(Conflict::DuplicateHeroEffect {
                    hero_id: hero_lower.clone(),
                    hero_name: named.hero_name.clone(),
                    effect_name: fx.name.clone(),
                    slot_pick: named,
                });
            }
        }
    }

    for pick in picks {
        if let Some(entry) = catalog.entry(pick) {
            for &gap in &entry.gaps {
                missing_files.push(AssetIssue {
                    pick: resolve_named_pick(pick, Some(catalog), None, None),
                    gap,
                });
            }
        }
    }

    conflicts.sort_by_key(|c| !c.is_blocking());

    let signature = compute_signature(&patch_status, placement_status, &patch_changes, patch_reviewed, &conflicts, &missing_files);
    Report {
        patch_status,
        placement_status,
        patch_changes,
        patch_reviewed,
        conflicts,
        missing_files,
        catalog_unread: catalog.unread.is_some(),
        has_picks: !picks.is_empty(),
        signature,
    }
}

fn has_multiple_wearables_on_same_owner(picks: &[Pick]) -> bool {
    let mut world_count = 0usize;
    let mut hero_counts: HashMap<String, usize> = HashMap::new();
    for pick in picks {
        if !is_wearable_or_unit_pick(pick) {
            continue;
        }
        match pick.hero.as_deref() {
            Some(hero) => {
                let count = hero_counts.entry(hero.to_ascii_lowercase()).or_insert(0);
                *count += 1;
                if *count >= 2 {
                    return true;
                }
            }
            None => {
                world_count += 1;
                if world_count >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

fn placement_status_of(state: PlacementState, picks: &[Pick]) -> PlacementStatus {
    if !has_multiple_wearables_on_same_owner(picks) {
        return PlacementStatus::NotNeeded;
    }
    match state {
        PlacementState::Ready => PlacementStatus::Ready,
        PlacementState::Loading => PlacementStatus::Pending,
        PlacementState::Failed => PlacementStatus::Unavailable,
        PlacementState::NotLoaded => PlacementStatus::NotNeeded,
    }
}

fn is_wearable_or_unit_pick(pick: &Pick) -> bool {
    if pick.hero.is_some() {
        !pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) && items::effects_slot(&pick.slot).is_none()
    } else {
        !trails::is_pick(pick)
            && !dme_core::effects::is_emblem_pick(pick)
            && dme_core::effects::kind_of(&pick.slot).is_none()
            && !dme_core::trees::is_pick(pick)
            && !dme_core::map_effect::is_pick(pick)
    }
}

fn compute_signature(
    patch_status: &PatchStatus,
    placement_status: PlacementStatus,
    patch_changes: &[PatchChange],
    patch_reviewed: bool,
    conflicts: &[Conflict],
    missing_files: &[AssetIssue],
) -> u64 {
    let mut h = views::FNV_OFFSET;
    let feed = |h: &mut u64, s: &str| {
        views::fnv1a_bytes(h, s.as_bytes());
        views::fnv1a_bytes(h, &[0xff]);
    };
    views::fnv1a_bytes(&mut h, &[placement_status as u8]);
    match patch_status {
        PatchStatus::Stale { catalog_build, game_build, hotfix } => {
            feed(&mut h, "stale");
            feed(&mut h, catalog_build);
            feed(&mut h, game_build);
            views::fnv1a_bytes(&mut h, &[u8::from(*hotfix)]);
        }
        PatchStatus::CheckingUpdate { to_build, .. } => {
            feed(&mut h, "checking");
            feed(&mut h, to_build);
        }
        PatchStatus::Checked { build, .. } => {
            feed(&mut h, "checked");
            feed(&mut h, build);
        }
        PatchStatus::NotCheckedYet => feed(&mut h, "none"),
    }
    if !patch_reviewed {
        for change in patch_changes {
            feed(&mut h, "patch");
            feed(&mut h, change.pick.hero_id.as_deref().unwrap_or(""));
            feed(&mut h, &change.pick.slot_id);
            feed(&mut h, &change.pick.item_id);
            match &change.kind {
                PatchChangeKind::Removed => feed(&mut h, "removed"),
                PatchChangeKind::StyleReset { old_style, new_style } => {
                    feed(&mut h, "style");
                    feed(&mut h, old_style);
                    feed(&mut h, new_style);
                }
                PatchChangeKind::EffectRemoved { effect_name } => {
                    feed(&mut h, "effect");
                    feed(&mut h, effect_name);
                }
            }
        }
    }
    for conflict in conflicts {
        match conflict {
            Conflict::PersonaAndRegular { hero_id, regular_items, .. } => {
                feed(&mut h, "persona_reg");
                feed(&mut h, hero_id);
                for item in regular_items {
                    feed(&mut h, &item.slot_id);
                    feed(&mut h, &item.item_id);
                }
            }
            Conflict::MultiplePersonas { hero_id, groups, .. } => {
                feed(&mut h, "multi_persona");
                feed(&mut h, hero_id);
                for (num, _, items) in groups {
                    views::fnv1a_bytes(&mut h, &num.to_le_bytes());
                    for item in items {
                        feed(&mut h, &item.slot_id);
                        feed(&mut h, &item.item_id);
                    }
                }
            }
            Conflict::SharedDefault { slot_id, first, second, .. } => {
                feed(&mut h, "shared_def");
                feed(&mut h, slot_id);
                feed(&mut h, first.hero_id.as_deref().unwrap_or(""));
                feed(&mut h, second.hero_id.as_deref().unwrap_or(""));
            }
            Conflict::DuplicateSlot { hero_id, slot_id, items, .. } => {
                feed(&mut h, "dup_slot");
                feed(&mut h, hero_id.as_deref().unwrap_or(""));
                feed(&mut h, slot_id);
                for item in items {
                    feed(&mut h, item);
                }
            }
            Conflict::CompetingBodyModel { hero_id, target_kind, items, .. } => {
                feed(&mut h, "body_model");
                feed(&mut h, hero_id.as_deref().unwrap_or(""));
                views::fnv1a_bytes(&mut h, &[*target_kind as u8]);
                for item in items {
                    feed(&mut h, &item.slot_id);
                    feed(&mut h, &item.item_id);
                }
            }
            Conflict::CompetingHeroSkin { hero_id, items, .. } => {
                feed(&mut h, "hero_skin");
                feed(&mut h, hero_id);
                for (item, skin) in items {
                    feed(&mut h, &item.slot_id);
                    feed(&mut h, &item.item_id);
                    views::fnv1a_bytes(&mut h, &skin.to_le_bytes());
                }
            }
            Conflict::WorldEffectsReachNobody { picks, empty_chosen_list } => {
                feed(&mut h, "reach_nobody");
                views::fnv1a_bytes(&mut h, &[u8::from(*empty_chosen_list)]);
                for item in picks {
                    feed(&mut h, &item.slot_id);
                    feed(&mut h, &item.item_id);
                }
            }
            Conflict::DuplicateHeroEffect { hero_id, slot_pick, .. } => {
                feed(&mut h, "dup_fx");
                feed(&mut h, hero_id);
                feed(&mut h, &slot_pick.slot_id);
                feed(&mut h, &slot_pick.item_id);
            }
        }
    }
    for issue in missing_files {
        feed(&mut h, "gap");
        feed(&mut h, issue.pick.hero_id.as_deref().unwrap_or(""));
        feed(&mut h, &issue.pick.slot_id);
        feed(&mut h, &issue.pick.item_id);
        views::fnv1a_bytes(&mut h, &[issue.gap as u8]);
    }
    h
}

fn patch_status_of(
    read_at: Option<&str>,
    archive_stamp: FileStamp,
    game: Option<&GameState>,
    reading_again: bool,
    pending_load: bool,
    updated_from: Option<&str>,
    hotfix: bool,
) -> PatchStatus {
    let Some(catalog_build) = read_at else {
        return PatchStatus::NotCheckedYet;
    };
    if let Some(game) = game {
        let build_differs = !game.build.is_empty() && !catalog_build.is_empty() && game.build != catalog_build;
        let stamp_differs = game.archive_stamp.is_some() && archive_stamp.is_some() && game.archive_stamp != archive_stamp;
        if build_differs || stamp_differs {
            let is_hotfix = !build_differs && stamp_differs;
            if reading_again || pending_load || game.steam_busy {
                return PatchStatus::CheckingUpdate {
                    from_build: catalog_build.to_string(),
                    to_build: game.build.clone(),
                    hotfix: is_hotfix,
                };
            }
            return PatchStatus::Stale {
                catalog_build: catalog_build.to_string(),
                game_build: game.build.clone(),
                hotfix: is_hotfix,
            };
        }
    }
    PatchStatus::Checked {
        build: catalog_build.to_string(),
        updated_from: updated_from.map(str::to_string),
        hotfix,
    }
}

enum SheetAction {
    Open(views::Open),
    RemovePick { hero: Option<String>, slot: String },
    KeepPersona { hero: String },
    KeepRegular { hero: String },
    KeepOnePersona { hero: String, keep_number: u32 },
    ClearSlotEffect { hero: Option<String>, slot: String },
    ApplyEffectsToEveryHero,
    DeduplicateSlot,
    RecheckPatch,
    DismissPatchNotes,
    ContinuePlay { launch_game: bool, signature: u64 },
}

impl App {
    pub(super) fn compatibility_report(&mut self) -> Option<Arc<Report>> {
        let catalog = self.catalog.as_ref()?;
        let checking = self.reading_again || self.pending_load || self.game.as_ref().is_some_and(|g| g.steam_busy);
        let key = ReportKey {
            loadout_rev: self.loadout_rev,
            catalog_ptr: Arc::as_ptr(catalog) as usize,
            placement_gen: self.compatibility.placement_gen,
            placement_state_tag: self.compatibility.placement_state.tag(),
            patch_rev: self.compatibility.patch_rev,
            read_at: self.read_at.clone(),
            archive_stamp: self.archive_stamp,
            game_build: self.game.as_ref().map(|g| g.build.clone()),
            game_stamp: self.game.as_ref().and_then(|g| g.archive_stamp),
            checking,
            lang: lang::current().code,
        };
        if let Some((cached_key, cached)) = &self.compatibility.cached_report
            && *cached_key == key
        {
            return Some(Arc::clone(cached));
        }
        let patch_status = patch_status_of(
            self.read_at.as_deref(),
            self.archive_stamp,
            self.game.as_ref(),
            self.reading_again,
            self.pending_load,
            self.compatibility.updated_from.as_deref(),
            self.compatibility.hotfix,
        );
        let placement_status = placement_status_of(self.compatibility.placement_state, self.loadout.picks());
        let report = Arc::new(analyze(
            catalog,
            self.loadout.picks(),
            self.loadout.effects_for(),
            self.compatibility.placement.as_deref(),
            placement_status,
            patch_status,
            self.compatibility.patch_changes.clone(),
            self.compatibility.patch_reviewed,
        ));
        self.compatibility.cached_report = Some((key, Arc::clone(&report)));
        Some(report)
    }

    pub(super) fn compatibility_footer_badge(&mut self) -> Option<(Tone, String)> {
        self.compatibility_report()?.footer_badge()
    }

    pub(super) fn should_review_before_play(&mut self) -> bool {
        if self.shop_builds_loading() || self.busy.is_some() || self.catalog.is_none() {
            return false;
        }
        let acknowledged = self.compatibility.acknowledged_signature;
        self.compatibility_report()
            .is_some_and(|report| report.needs_pre_play_review(acknowledged))
    }

    pub(super) fn open_compatibility(&mut self, pending_play: Option<bool>) {
        if self.banner.as_ref().is_some_and(|banner| banner.compatibility) {
            self.banner = None;
        }
        let state = match pending_play {
            Some(launch_game) => SheetState::for_play(launch_game),
            None => SheetState::review(),
        };
        self.sheet = Some(Sheet::Compatibility(state));
    }

    pub(super) fn compatibility_sheet(&mut self, ctx: &egui::Context, state: &mut SheetState) -> bool {
        let Some(catalog) = self.catalog.clone() else { return true };
        let Some(report) = self.compatibility_report() else { return true };
        let facts = self.facts(ctx);
        let can_play = facts.can_play();
        let width = (ctx.content_rect().width() - 80.0).clamp(480.0, 620.0);
        let room = (ctx.content_rect().height() - 230.0).clamp(160.0, 480.0);
        let title = if state.pending_play.is_some() { tr!(CompatTitle) } else { tr!(CompatTitleReview) };
        let mut action: Option<SheetAction> = None;

        let closed = if let Some(launch_game) = state.pending_play {
            let shown = egui::Modal::new(egui::Id::unique("compatibility")).frame(sheet_frame()).show(ctx, |ui| {
                ui.set_width(width);
                ui.label(theme::title(title, 22.0));
                render_compatibility_body(ui, &catalog, &report, room, &mut action);
                ui.add_space(10.0);
                let mut close_clicked = false;
                ui.horizontal(|ui| {
                    let has_blocking = report.has_blocking();
                    let all_clear = report.is_all_clear();
                    let label = if has_blocking {
                        tr!(CompatFixFirst)
                    } else if !can_play {
                        facts.play_label()
                    } else if all_clear {
                        if launch_game { tr!(CompatPlayNow) } else { tr!(CompatApplyNow) }
                    } else if launch_game {
                        tr!(CompatPlayAnyway)
                    } else {
                        tr!(CompatApplyAnyway)
                    };
                    if ui.add_enabled(!has_blocking && can_play, primary(label)).clicked() {
                        action = Some(SheetAction::ContinuePlay { launch_game, signature: report.signature });
                    }
                    ui.add_space(6.0);
                    if ui.button(tr!(Close)).clicked() {
                        close_clicked = true;
                    }
                });
                close_clicked
            });
            shown.inner || shown.should_close()
        } else {
            modal_sheet(ctx, "compatibility", width, title, tr!(Close), true, |ui| {
                render_compatibility_body(ui, &catalog, &report, room, &mut action);
                ui.add_space(6.0);
            })
        };

        if let Some(action) = action {
            return self.apply_compatibility_action(ctx, &catalog, action);
        }
        closed
    }

    fn apply_compatibility_action(&mut self, ctx: &egui::Context, catalog: &Catalog, action: SheetAction) -> bool {
        match action {
            SheetAction::Open(target) => {
                self.go(target);
                true
            }
            SheetAction::RemovePick { hero, slot } => {
                self.loadout.take_off(hero.as_deref(), &slot);
                self.picks_were_changed();
                false
            }
            SheetAction::KeepPersona { hero } => {
                let to_clear: Vec<String> = self
                    .loadout
                    .of(Some(&hero))
                    .filter(|p| apply::persona_takes_the_place_of(&p.slot))
                    .map(|p| p.slot.clone())
                    .collect();
                for slot in to_clear {
                    self.loadout.clear(Some(&hero), &slot);
                }
                self.picks_were_changed();
                false
            }
            SheetAction::KeepRegular { hero } => {
                let to_clear: Vec<String> = self
                    .loadout
                    .of(Some(&hero))
                    .filter(|p| p.slot.eq_ignore_ascii_case(PERSONA_SELECTOR) || !items::persona_of(&p.slot).is_empty())
                    .map(|p| p.slot.clone())
                    .collect();
                for slot in to_clear {
                    self.loadout.clear(Some(&hero), &slot);
                }
                self.picks_were_changed();
                false
            }
            SheetAction::KeepOnePersona { hero, keep_number } => {
                let to_clear: Vec<String> = self
                    .loadout
                    .of(Some(&hero))
                    .filter(|p| {
                        if p.slot.eq_ignore_ascii_case(PERSONA_SELECTOR) {
                            catalog.entry(p).and_then(|e| e.persona).is_some_and(|n| n != keep_number)
                        } else {
                            items::persona_number_of(&p.slot).is_some_and(|n| n != keep_number)
                        }
                    })
                    .map(|p| p.slot.clone())
                    .collect();
                for slot in to_clear {
                    self.loadout.clear(Some(&hero), &slot);
                }
                self.picks_were_changed();
                false
            }
            SheetAction::ClearSlotEffect { hero, slot } => {
                if let Some(pick) = self.loadout.get(hero.as_deref(), &slot).cloned() {
                    let cleared = pick.default_courier_effect().map(|_| 0);
                    self.loadout.set(pick.with_effect(cleared));
                    self.picks_were_changed();
                }
                false
            }
            SheetAction::ApplyEffectsToEveryHero => {
                self.loadout.set_effects_for(EffectsFor::Every);
                self.picks_were_changed();
                false
            }
            SheetAction::DeduplicateSlot => {
                let effects_for = self.loadout.effects_for().clone();
                let mut rebuilt = Loadout::from_picks(self.loadout.picks().iter().cloned());
                rebuilt.set_effects_for(effects_for);
                self.loadout = rebuilt;
                self.picks_were_changed();
                false
            }
            SheetAction::RecheckPatch => {
                self.read_again.1 = 0;
                self.reading_again = true;
                self.send_load_fresh();
                false
            }
            SheetAction::DismissPatchNotes => {
                self.compatibility.mark_patch_reviewed();
                if self.banner.as_ref().is_some_and(|banner| banner.compatibility) {
                    self.banner = None;
                }
                false
            }
            SheetAction::ContinuePlay { launch_game, signature } => {
                if !self.facts(ctx).can_play() {
                    return false;
                }
                self.compatibility.acknowledge(signature);
                if self.banner.as_ref().is_some_and(|banner| banner.compatibility) {
                    self.banner = None;
                }
                self.prepare_game(launch_game, false, None);
                true
            }
        }
    }
}

fn sheet_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(26))
}

fn issue_card(ui: &mut Ui, border: egui::Color32, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

fn render_compatibility_body(
    ui: &mut Ui,
    catalog: &Catalog,
    report: &Report,
    room: f32,
    action: &mut Option<SheetAction>,
) {
    ui.add_space(4.0);
    if report.has_blocking() {
        ui.label(RichText::new(tr!(CompatIntroBlocking)).color(theme::warn()));
    } else if report.is_all_clear() {
        ui.label(RichText::new(tr!(CompatAllGood)).color(theme::good()));
    } else {
        ui.label(dim(tr!(CompatIntroReview)));
    }
    ui.add_space(6.0);

    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::vertical().id_salt("compatibility_scroll").max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;

        render_patch_status(ui, report, action);
        match report.placement_status {
            PlacementStatus::Pending => {
                issue_card(ui, theme::line(), |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr!(CompatPlacementChecking));
                    });
                });
            }
            PlacementStatus::Unavailable => {
                issue_card(ui, theme::warn(), |ui| {
                    ui.label(RichText::new(tr!(CompatPlacementUnavailable)).color(theme::warn()).small());
                    ui.add_space(4.0);
                    if ui.button(tr!(CompatRecheckNow)).clicked() {
                        *action = Some(SheetAction::RecheckPatch);
                    }
                });
            }
            PlacementStatus::NotNeeded | PlacementStatus::Ready => {}
        }

        if !report.conflicts.is_empty() {
            views::settings::heading(ui, tr!(CompatSectionConflicts));
            for (idx, conflict) in report.conflicts.iter().enumerate() {
                ui.push_id(("conflict", idx), |ui| render_conflict_card(ui, catalog, conflict, action));
            }
        }

        if !report.patch_changes.is_empty() {
            views::settings::heading(ui, tr!(CompatSectionUpdate));
            if !report.patch_reviewed && ui.small_button(tr!(CompatMarkReviewed)).clicked() {
                *action = Some(SheetAction::DismissPatchNotes);
            }
            for (idx, change) in report.patch_changes.iter().enumerate() {
                ui.push_id(("patch_change", idx), |ui| render_patch_change_card(ui, catalog, change, action));
            }
        }

        if !report.missing_files.is_empty() {
            views::settings::heading(ui, tr!(CompatSectionFiles));
            for (idx, issue) in report.missing_files.iter().enumerate() {
                ui.push_id(("asset_issue", idx), |ui| render_asset_issue_card(ui, catalog, issue, action));
            }
        }
    });
}

fn render_patch_status(ui: &mut Ui, report: &Report, action: &mut Option<SheetAction>) {
    match &report.patch_status {
        PatchStatus::NotCheckedYet => {}
        PatchStatus::CheckingUpdate { .. } => {
            issue_card(ui, theme::line(), |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!(CompatBuildChecking));
                });
            });
        }
        PatchStatus::Stale { catalog_build, game_build, hotfix } => {
            issue_card(ui, theme::warn(), |ui| {
                let text = if *hotfix {
                    tr!(CompatBuildStaleHotfix, build = game_build)
                } else {
                    tr!(CompatBuildStale, from = catalog_build, to = game_build)
                };
                ui.label(RichText::new(text).color(theme::warn()));
                ui.add_space(4.0);
                if ui.button(tr!(CompatRecheckNow)).clicked() {
                    *action = Some(SheetAction::RecheckPatch);
                }
            });
        }
        PatchStatus::Checked { build, updated_from, hotfix } => {
            let line = if let Some(from) = updated_from {
                tr!(CompatBuildUpdated, from, to = build)
            } else if *hotfix {
                tr!(CompatBuildHotfix, build)
            } else if !build.is_empty() {
                tr!(CompatBuildChecked, build)
            } else {
                String::new()
            };
            if !line.is_empty() || report.catalog_unread {
                issue_card(ui, theme::line(), |ui| {
                    if !line.is_empty() {
                        ui.label(dim(&line).small());
                    }
                    if report.catalog_unread {
                        ui.label(RichText::new(tr!(CompatCatalogUnread)).color(theme::warn()).small());
                    }
                });
            }
        }
    }
}

fn render_conflict_card(ui: &mut Ui, catalog: &Catalog, conflict: &Conflict, action: &mut Option<SheetAction>) {
    let border = if conflict.is_blocking() { theme::warn() } else { theme::line() };
    issue_card(ui, border, |ui| match conflict {
        Conflict::PersonaAndRegular { hero_id, hero_name, persona_label, regular_items } => {
            let names: Vec<&str> = regular_items.iter().map(|i| i.item_name.as_str()).collect();
            ui.label(RichText::new(tr!(CompatConflictPersonaRegular, hero = hero_name, persona = persona_label, items = names.join(", "))).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!(CompatKeepPersona)).clicked() {
                    *action = Some(SheetAction::KeepPersona { hero: hero_id.clone() });
                }
                if ui.button(tr!(CompatKeepRegular)).clicked() {
                    *action = Some(SheetAction::KeepRegular { hero: hero_id.clone() });
                }
                if let Some(target) = regular_items.first().and_then(|p| p.open_target(catalog))
                    && ui.button(tr!(CompatOpen)).clicked()
                {
                    *action = Some(SheetAction::Open(target));
                }
            });
        }
        Conflict::MultiplePersonas { hero_id, hero_name, groups } => {
            let first = groups.first().map(|(_, name, _)| name.as_str()).unwrap_or_default();
            let second = groups.get(1).map(|(_, name, _)| name.as_str()).unwrap_or_default();
            ui.label(RichText::new(tr!(CompatConflictTwoPersonas, hero = hero_name, first, second)).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (num, label, _) in groups {
                    if ui.button(tr!(CompatKeepNamed, name = label)).clicked() {
                        *action = Some(SheetAction::KeepOnePersona { hero: hero_id.clone(), keep_number: *num });
                    }
                }
            });
        }
        Conflict::SharedDefault { slot_id, slot_name, first, second } => {
            ui.label(
                RichText::new(tr!(CompatConflictSharedDefault, first = first.hero_name, second = second.hero_name, slot = slot_name))
                    .strong(),
            );
            ui.label(dim(format!("{} / {}", first.summary(), second.summary())).small());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!(CompatKeepNamed, name = first.hero_name)).clicked() {
                    *action = Some(SheetAction::RemovePick { hero: second.hero_id.clone(), slot: slot_id.clone() });
                }
                if ui.button(tr!(CompatKeepNamed, name = second.hero_name)).clicked() {
                    *action = Some(SheetAction::RemovePick { hero: first.hero_id.clone(), slot: slot_id.clone() });
                }
            });
        }
        Conflict::DuplicateSlot { place, items, .. } => {
            ui.label(RichText::new(tr!(CompatConflictDuplicateSlot, place, items = items.join(", "))).strong());
            ui.add_space(4.0);
            if ui.button(tr!(CompatKeepNamed, name = items.last().map(String::as_str).unwrap_or_default())).clicked() {
                *action = Some(SheetAction::DeduplicateSlot);
            }
        }
        Conflict::CompetingBodyModel { hero_name, target_kind, items, .. } => {
            let names: Vec<String> = items.iter().map(|p| format!("{} ({})", p.item_name, p.slot_name)).collect();
            ui.label(
                RichText::new(tr!(CompatConflictBodyModel, hero = hero_name, target = target_kind.label(), items = names.join(", ")))
                    .strong(),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for item in items {
                    if ui.button(tr!(CompatRemoveNamed, name = item.item_name)).clicked() {
                        *action = Some(SheetAction::RemovePick { hero: item.hero_id.clone(), slot: item.slot_id.clone() });
                    }
                }
                if let Some(target) = items.first().and_then(|p| p.open_target(catalog))
                    && ui.button(tr!(CompatOpen)).clicked()
                {
                    *action = Some(SheetAction::Open(target));
                }
            });
        }
        Conflict::CompetingHeroSkin { hero_name, items, .. } => {
            let names: Vec<String> = items.iter().map(|(p, _)| format!("{} ({})", p.item_name, p.slot_name)).collect();
            ui.label(RichText::new(tr!(CompatConflictHeroSkin, hero = hero_name, items = names.join(", "))).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (item, _) in items {
                    if ui.button(tr!(CompatRemoveNamed, name = item.item_name)).clicked() {
                        *action = Some(SheetAction::RemovePick { hero: item.hero_id.clone(), slot: item.slot_id.clone() });
                    }
                }
            });
        }
        Conflict::WorldEffectsReachNobody { picks, empty_chosen_list } => {
            let names: Vec<&str> = picks.iter().map(|p| p.item_name.as_str()).collect();
            let text = if *empty_chosen_list {
                tr!(CompatConflictReachNobodyEmpty, items = names.join(", "))
            } else {
                tr!(CompatConflictReachNobodyPicked, items = names.join(", "))
            };
            ui.label(RichText::new(text).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!(GiveEveryHero)).clicked() {
                    *action = Some(SheetAction::ApplyEffectsToEveryHero);
                }
                if let Some(target) = picks.first().and_then(|p| p.open_target(catalog))
                    && ui.button(tr!(CompatOpen)).clicked()
                {
                    *action = Some(SheetAction::Open(target));
                }
            });
        }
        Conflict::DuplicateHeroEffect { hero_name, effect_name, slot_pick, .. } => {
            ui.label(
                RichText::new(tr!(CompatConflictDuplicateEffect, hero = hero_name, effect = effect_name, slot = slot_pick.slot_name))
                    .strong(),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!(CompatClearSlotEffect)).clicked() {
                    *action = Some(SheetAction::ClearSlotEffect {
                        hero: slot_pick.hero_id.clone(),
                        slot: slot_pick.slot_id.clone(),
                    });
                }
                if let Some(target) = slot_pick.open_target(catalog)
                    && ui.button(tr!(CompatOpen)).clicked()
                {
                    *action = Some(SheetAction::Open(target));
                }
            });
        }
    });
}

fn render_patch_change_card(ui: &mut Ui, catalog: &Catalog, change: &PatchChange, action: &mut Option<SheetAction>) {
    issue_card(ui, theme::line(), |ui| {
        ui.label(RichText::new(change.pick.summary()).strong());
        let detail = match &change.kind {
            PatchChangeKind::Removed => tr!(CompatUpdateRemoved).to_string(),
            PatchChangeKind::StyleReset { old_style, new_style } => tr!(CompatUpdateStyleReset, old = old_style, new = new_style),
            PatchChangeKind::EffectRemoved { effect_name } => tr!(CompatUpdateEffectRemoved, effect = effect_name),
        };
        ui.label(dim(&detail).small());
        if let Some(target) = change.pick.open_target(catalog) {
            ui.add_space(4.0);
            if ui.button(tr!(CompatOpen)).clicked() {
                *action = Some(SheetAction::Open(target));
            }
        }
    });
}

fn render_asset_issue_card(ui: &mut Ui, catalog: &Catalog, issue: &AssetIssue, action: &mut Option<SheetAction>) {
    issue_card(ui, theme::line(), |ui| {
        ui.label(RichText::new(issue.pick.summary()).strong());
        let detail = match issue.gap {
            Gap::Files => tr!(CompatFileMissing),
            Gap::Checkered => tr!(CompatFileCheckered),
        };
        ui.label(dim(detail).small());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!(CompatRemove)).clicked() {
                *action = Some(SheetAction::RemovePick {
                    hero: issue.pick.hero_id.clone(),
                    slot: issue.pick.slot_id.clone(),
                });
            }
            if let Some(target) = issue.pick.open_target(catalog)
                && ui.button(tr!(CompatOpen)).clicked()
            {
                *action = Some(SheetAction::Open(target));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::catalog::{Effect, Entry, Hero, Sharer, Slot, StyleEntry};
    use dme_core::engine::ModState;

    const AXE: &str = "npc_dota_hero_axe";
    const SVEN: &str = "npc_dota_hero_sven";
    const WR: &str = "npc_dota_hero_windrunner";
    const AM: &str = "npc_dota_hero_antimage";

    fn entry(id: &str, name: &str) -> Entry {
        Entry {
            id: id.to_string(),
            name: name.to_string(),
            picture: None,
            styles: Vec::new(),
            rarity: None,
            worn_in: None,
            persona: None,
            gaps: Vec::new(),
        }
    }

    fn slot(id: &str, name: &str, default_id: &str, items: Vec<Entry>, shared_with: Vec<Sharer>) -> Slot {
        Slot {
            id: id.to_string(),
            name: name.to_string(),
            default: entry(default_id, "Default"),
            items,
            effects: Default::default(),
            shared_with,
        }
    }

    fn sample_catalog() -> Catalog {
        let mut blood_chaser = entry("9040", "Blood Chaser");
        blood_chaser.styles = vec![
            StyleEntry { index: 0, name: "Crimson".to_string(), picture: None, color: None },
            StyleEntry { index: 1, name: "Gilded".to_string(), picture: None, color: None },
        ];
        let mut broken_helm = entry("9041", "Broken Helm");
        broken_helm.gaps = vec![Gap::Files];

        let mut axe_weapon = slot("weapon", "Weapon", "1", vec![blood_chaser, entry("9042", "Axe Unleashed")], vec![]);
        let fx = Effect { id: 15, name: "Ethereal Flame".to_string(), for_couriers: true, colorable: true, default_color: Some([255, 100, 0]) };
        axe_weapon.effects = vec![fx.clone()].into();

        let axe = Hero {
            id: AXE.to_string(),
            name: "Axe".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: vec![
                axe_weapon,
                slot("head", "Head", "2", vec![broken_helm], vec![]),
                slot("belt", "Belt", "3", vec![entry("12964", "Fists of Axe Unleashed")], vec![]),
                slot("pet", "Pet", "999", vec![entry("500", "Almond the Frondillo")], vec![Sharer { id: SVEN.to_string(), name: "Sven".to_string() }]),
            ],
        };
        let sven = Hero {
            id: SVEN.to_string(),
            name: "Sven".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: vec![
                slot("pet", "Pet", "999", vec![entry("501", "Sven Pet")], vec![Sharer { id: AXE.to_string(), name: "Axe".to_string() }]),
            ],
        };
        let wr = Hero {
            id: WR.to_string(),
            name: "Windranger".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: vec![
                slot("hero_base", "Hero Base", "828", vec![entry("13806", "Compass of the Rising Gale")], vec![]),
                slot("shoulder", "Shoulder", "23", vec![entry("33641", "Zinogre Mail")], vec![]),
            ],
        };
        let mut wei = entry("13783", "The Disciple's Path");
        wei.persona = Some(1);
        let mut second_persona = entry("13999", "Second Persona");
        second_persona.persona = Some(2);
        let am = Hero {
            id: AM.to_string(),
            name: "Anti-Mage".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: vec![
                slot("persona_selector", "Persona", "900", vec![wei, second_persona], vec![]),
                slot("weapon", "Weapon", "10", vec![entry("101", "Manta Blade")], vec![]),
                slot("armor_persona_1", "Persona Armor", "901", vec![entry("35833", "Kirin Armor")], vec![]),
                slot("weapon_persona_2", "Persona Weapon 2", "902", vec![entry("202", "Other Persona Blade")], vec![]),
            ],
        };
        let mut aghs_map = entry("18713", "Aghanim's Labyrinth Shader Effect");
        aghs_map.gaps = vec![Gap::Checkered];
        let world = vec![
            slot("trail", "Walk trail", "", vec![entry("ethereal_flame", "Ethereal Flame")], vec![]),
            slot("map_effect", "Map Effect", "", vec![aghs_map], vec![]),
        ];
        let mut catalog = Catalog {
            heroes: vec![am, axe, sven, wr],
            world,
            hero_effects: vec![fx].into(),
            ..Catalog::default()
        };
        catalog.rebuild_indexes();
        catalog
    }

    #[test]
    fn healthy_picks_and_single_arcanas_or_valid_upgrades_produce_zero_warnings() {
        let catalog = sample_catalog();
        let items_src = br#""items_game" { "items" {
            "13806" { "name" "WR Arcana" "used_by_heroes" { "npc_dota_hero_windrunner" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "npc_dota_hero_windrunner" "modifier" "models/items/windrunner/wr_arcana/wr_arcana_base.vmdl" }
            } }
            "33641" { "name" "Zinogre Mail" "used_by_heroes" { "npc_dota_hero_windrunner" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "models/items/windrunner/wr_arcana/wr_arcana_base.vmdl" "modifier" "models/items/windrunner/wr_arcana/wr_arcana_zinogre_mail.vmdl" }
            } }
            "13783" { "name" "AM Persona" "used_by_heroes" { "npc_dota_hero_antimage" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "npc_dota_hero_antimage" "modifier" "models/heroes/antimage_female/antimage_female.vmdl" }
            } }
            "35833" { "name" "AM Kirin" "used_by_heroes" { "npc_dota_hero_antimage" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "npc_dota_hero_antimage" "modifier" "models/items/antimage_female/kirin/am_kirin.vmdl" }
            } }
        } }"#;
        let game = ItemsGame::parse_fast(items_src).unwrap();
        let index = PlacementIndex::from_items_game(&game, &HeroFiles::default(), &UnitFiles::default());

        let picks = vec![
            Pick::hero(WR, "hero_base", "13806"),
            Pick::hero(WR, "shoulder", "33641"),
            Pick::hero(AM, PERSONA_SELECTOR, "13783"),
            Pick::hero(AM, "armor_persona_1", "35833"),
            Pick::hero(AXE, "weapon", "9040"),
        ];
        let report = analyze(
            &catalog,
            &picks,
            &EffectsFor::Picked,
            Some(&index),
            PlacementStatus::Ready,
            PatchStatus::Checked { build: "7050".to_string(), updated_from: None, hotfix: false },
            Vec::new(),
            true,
        );
        assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
        assert!(report.missing_files.is_empty());
        assert!(report.is_all_clear());
        assert!(!report.needs_pre_play_review(None));
        assert!(report.footer_badge().is_none());
    }

    #[test]
    fn incompatible_combinations_are_detected_and_distinguished_from_missing_files() {
        let catalog = sample_catalog();
        let items_src = br#""items_game" { "items" {
            "9042" { "name" "Body A" "used_by_heroes" { "npc_dota_hero_axe" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "npc_dota_hero_axe" "modifier" "models/items/axe/body_a.vmdl" }
                "asset_modifier1" { "type" "model_skin" "skin" "1" }
            } }
            "12964" { "name" "Body B" "used_by_heroes" { "npc_dota_hero_axe" "1" } "visuals" {
                "asset_modifier0" { "type" "entity_model" "asset" "npc_dota_hero_axe" "modifier" "models/items/axe/body_b.vmdl" }
                "asset_modifier1" { "type" "model_skin" "skin" "2" }
            } }
        } }"#;
        let game = ItemsGame::parse_fast(items_src).unwrap();
        let index = PlacementIndex::from_items_game(&game, &HeroFiles::default(), &UnitFiles::default());

        let picks = vec![
            Pick::hero(AM, PERSONA_SELECTOR, "13783"),
            Pick::hero(AM, "weapon", "101"),
            Pick::hero(AXE, "pet", "500"),
            Pick::hero(SVEN, "pet", "501"),
            Pick::hero(AXE, "weapon", "9042"),
            Pick::hero(AXE, "belt", "12964"),
            Pick::hero(AXE, "head", "9041"),
            Pick::world("map_effect", "18713"),
        ];
        let report = analyze(
            &catalog,
            &picks,
            &EffectsFor::Picked,
            Some(&index),
            PlacementStatus::Ready,
            PatchStatus::Checked { build: "7050".to_string(), updated_from: None, hotfix: false },
            Vec::new(),
            true,
        );
        assert!(report.conflicts.iter().any(|c| matches!(c, Conflict::PersonaAndRegular { hero_id, .. } if hero_id == AM)));
        assert!(report.conflicts.iter().any(|c| matches!(c, Conflict::SharedDefault { slot_id, .. } if slot_id == "pet")));
        assert!(report.conflicts.iter().any(|c| matches!(c, Conflict::CompetingBodyModel { hero_id: Some(h), target_kind: TargetKind::HeroBody, .. } if h == AXE)));
        assert!(report.conflicts.iter().any(|c| matches!(c, Conflict::CompetingHeroSkin { hero_id, .. } if hero_id == AXE)));
        assert_eq!(report.blocking_count(), 2, "persona/regular + shared default are blocking");
        assert_eq!(report.missing_files.len(), 2, "Gap::Files and Gap::Checkered stay separate from conflicts");
        assert!(report.missing_files.iter().any(|i| i.gap == Gap::Files && i.pick.item_name == "Broken Helm"));
        assert!(report.missing_files.iter().any(|i| i.gap == Gap::Checkered && i.pick.item_id == "18713"));
        assert!(report.needs_pre_play_review(Some(report.signature)), "blocking conflicts are never bypassed by acknowledgement");

        let two_personas = vec![
            Pick::hero(AM, PERSONA_SELECTOR, "13783"),
            Pick::hero(AM, "weapon_persona_2", "202"),
        ];
        let report2 = analyze(&catalog, &two_personas, &EffectsFor::Picked, None, PlacementStatus::NotNeeded, PatchStatus::NotCheckedYet, Vec::new(), true);
        assert!(report2.conflicts.iter().any(|c| matches!(c, Conflict::MultiplePersonas { hero_id, .. } if hero_id == AM)));
        assert!(report2.has_blocking());

        let nobody = vec![Pick::world("trail", "ethereal_flame")];
        let report3 = analyze(&catalog, &nobody, &EffectsFor::Picked, None, PlacementStatus::NotNeeded, PatchStatus::NotCheckedYet, Vec::new(), true);
        assert!(report3.conflicts.iter().any(|c| matches!(c, Conflict::WorldEffectsReachNobody { empty_chosen_list: false, .. })));
        assert!(!report3.has_blocking());
        assert!(report3.needs_pre_play_review(None));
        assert!(!report3.needs_pre_play_review(Some(report3.signature)), "warning-only reports can be acknowledged");
    }

    #[test]
    fn update_reconciliation_names_removed_items_style_resets_and_effect_drops_even_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let old_catalog = Arc::new(sample_catalog());
        let first_loadout = Loadout::from_picks([Pick::hero(AXE, "weapon", "9040")]);
        let loadout = Loadout::from_picks([
            Pick::hero(AXE, "weapon", "9040").styled(1).with_effect(Some(15)),
            Pick::hero(AXE, "belt", "12964"),
        ]);

        let mut prev_state = State::default();
        prev_state.save_snapshot_if_dirty(dir.path(), &old_catalog, &first_loadout, 1, "7049", Some((100, None)));
        prev_state.save_snapshot_if_dirty(dir.path(), &old_catalog, &loadout, 2, "7049", Some((100, None)));
        prev_state.wait_snapshot_for_test();

        let mut next_catalog = sample_catalog();
        let axe = next_catalog.heroes.iter_mut().find(|h| h.id == AXE).unwrap();
        axe.slots.retain(|s| s.id != "belt");
        let weapon = axe.slots.iter_mut().find(|s| s.id == "weapon").unwrap();
        weapon.effects = Default::default();
        weapon.items.iter_mut().find(|i| i.id == "9040").unwrap().styles.truncate(1);
        next_catalog.rebuild_indexes();

        let mut restarted = State::default();
        restarted.open(dir.path());
        let changes = restarted.record_reconciliation(None, &next_catalog, &loadout, None, None, "7050", Some((200, None)));
        assert_eq!(changes.len(), 3, "{changes:?}");
        assert!(changes.iter().any(|c| {
            c.kind == PatchChangeKind::Removed
                && c.pick.hero_name == "Axe"
                && c.pick.slot_name == "Belt"
                && c.pick.item_name == "Fists of Axe Unleashed"
        }), "removed pick still keeps its hero, slot, and item name after restart: {changes:?}");
        assert!(changes.iter().any(|c| {
            matches!(&c.kind, PatchChangeKind::StyleReset { old_style, new_style } if old_style == "Gilded" && new_style == "Crimson")
                && c.pick.item_name == "Blood Chaser"
        }), "style reset names old and new style: {changes:?}");
        assert!(changes.iter().any(|c| {
            matches!(&c.kind, PatchChangeKind::EffectRemoved { effect_name } if effect_name == "Ethereal Flame")
                && c.pick.item_name == "Blood Chaser"
        }), "effect drop names the removed effect: {changes:?}");
        assert_eq!(restarted.updated_from.as_deref(), Some("7049"));
        assert!(!restarted.patch_reviewed);
    }

    #[test]
    fn stale_build_and_hotfix_states_are_detected_and_cleared_once_reloaded() {
        let game_7050 = GameState {
            archive_stamp: Some((200, None)),
            running: false,
            mods: ModState::Off,
            applied: Vec::new(),
            effects_for: EffectsFor::default(),
            package_is_current: false,
            steam_busy: false,
            build: "7050".to_string(),
            undone: false,
            shop_builds_tag: String::new(),
        };
        assert_eq!(
            patch_status_of(Some("7049"), Some((100, None)), Some(&game_7050), true, false, None, false),
            PatchStatus::CheckingUpdate { from_build: "7049".to_string(), to_build: "7050".to_string(), hotfix: false },
        );
        assert_eq!(
            patch_status_of(Some("7049"), Some((100, None)), Some(&game_7050), false, false, None, false),
            PatchStatus::Stale { catalog_build: "7049".to_string(), game_build: "7050".to_string(), hotfix: false },
        );
        assert_eq!(
            patch_status_of(Some("7050"), Some((100, None)), Some(&game_7050), false, false, None, false),
            PatchStatus::Stale { catalog_build: "7050".to_string(), game_build: "7050".to_string(), hotfix: true },
        );
        assert_eq!(
            patch_status_of(Some("7050"), Some((200, None)), Some(&game_7050), false, false, Some("7049"), false),
            PatchStatus::Checked { build: "7050".to_string(), updated_from: Some("7049".to_string()), hotfix: false },
        );
    }

    #[test]
    fn pending_and_failed_placement_index_never_report_all_clear_while_allowing_healthy_launch() {
        let catalog = sample_catalog();
        let multi = vec![Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "belt", "12964")];
        let single = vec![Pick::hero(AXE, "weapon", "9040")];
        let checked = PatchStatus::Checked { build: "7050".to_string(), updated_from: None, hotfix: false };

        assert_eq!(placement_status_of(PlacementState::Loading, &single), PlacementStatus::NotNeeded);
        assert_eq!(placement_status_of(PlacementState::Failed, &single), PlacementStatus::NotNeeded);

        let pending = analyze(&catalog, &multi, &EffectsFor::Picked, None, PlacementStatus::Pending, checked.clone(), Vec::new(), true);
        assert!(!pending.is_all_clear());
        assert!(!pending.has_blocking());
        assert!(pending.needs_pre_play_review(None));
        assert!(!pending.needs_pre_play_review(Some(pending.signature)));
        assert!(pending.footer_badge().is_some());

        let unavailable = analyze(&catalog, &multi, &EffectsFor::Picked, None, PlacementStatus::Unavailable, checked, Vec::new(), true);
        assert!(!unavailable.is_all_clear());
        assert!(!unavailable.has_blocking());
        assert!(!unavailable.needs_pre_play_review(None));
    }

    #[test]
    fn play_gate_and_sheet_ui_render_conflicts_and_apply_fixes_live() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::app::chrome::headless::app(&ctx, dir.path(), crate::settings::Settings::default());
        let catalog = Arc::new(sample_catalog());
        app.catalog = Some(catalog.clone());
        app.read_at = Some("7050".to_string());

        app.loadout = Loadout::from_picks([Pick::hero(AXE, "weapon", "9040")]);
        app.loadout_rev += 1;
        assert!(!app.should_review_before_play());

        app.loadout = Loadout::from_picks([Pick::hero(AXE, "pet", "500"), Pick::hero(SVEN, "pet", "501")]);
        app.saved = app.loadout.clone();
        app.loadout_rev += 1;
        assert!(app.should_review_before_play());
        app.play(true);
        let Some(Sheet::Compatibility(mut state)) = app.sheet.take() else { panic!("expected Compatibility sheet") };
        assert_eq!(state.pending_play, Some(true));

        let draw = |app: &mut App, state: &mut SheetState, t: f64| {
            crate::app::chrome::headless::frame(&ctx, t, Vec::new(), |ui| {
                app.compatibility_sheet(ui.ctx(), state);
            });
            crate::app::chrome::headless::frame(&ctx, t + 0.05, Vec::new(), |ui| {
                app.compatibility_sheet(ui.ctx(), state);
            })
        };
        let out = draw(&mut app, &mut state, 0.1);
        assert!(crate::app::chrome::headless::drawn(&out, tr!(CompatSectionConflicts)).is_some());
        assert!(crate::app::chrome::headless::drawn(&out, tr!(CompatFixFirst)).is_some());

        let closed = app.apply_compatibility_action(
            &ctx,
            &catalog,
            SheetAction::RemovePick { hero: Some(SVEN.to_string()), slot: "pet".to_string() },
        );
        assert!(!closed, "sheet stays open so the player sees the conflict resolved and can press Play now");
        assert!(app.loadout.get(Some(AXE), "pet").is_some());
        assert!(app.loadout.get(Some(SVEN), "pet").is_none());
        assert!(!app.should_review_before_play());

        let out2 = draw(&mut app, &mut state, 0.3);
        assert!(crate::app::chrome::headless::drawn(&out2, tr!(CompatAllGood)).is_some());
        assert!(crate::app::chrome::headless::drawn(&out2, tr!(CompatPlayNow)).is_some());
    }

    #[test]
    fn continue_play_requires_can_play_and_keeps_safe_checking_non_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::app::chrome::headless::app(&ctx, dir.path(), crate::settings::Settings::default());
        let catalog = Arc::new(sample_catalog());
        app.catalog = Some(catalog.clone());
        app.read_at = Some("7050".to_string());
        app.loadout = Loadout::from_picks([Pick::world("trail", "ethereal_flame")]);
        app.loadout_rev += 1;
        let report = app.compatibility_report().unwrap();
        assert!(!report.has_blocking());
        let sig = report.signature;
        let mut state = SheetState::for_play(true);
        let base_game = || GameState {
            archive_stamp: None,
            running: false,
            mods: ModState::Off,
            applied: Vec::new(),
            effects_for: EffectsFor::default(),
            package_is_current: false,
            steam_busy: false,
            build: "7050".to_string(),
            undone: false,
            shop_builds_tag: String::new(),
        };
        let draw = |app: &mut App, state: &mut SheetState, t: f64| {
            crate::app::chrome::headless::frame(&ctx, t, Vec::new(), |ui| {
                app.compatibility_sheet(ui.ctx(), state);
            });
            crate::app::chrome::headless::frame(&ctx, t + 0.05, Vec::new(), |ui| {
                app.compatibility_sheet(ui.ctx(), state);
            })
        };

        app.game = Some(GameState { steam_busy: true, ..base_game() });
        let out_steam = draw(&mut app, &mut state, 0.1);
        assert!(crate::app::chrome::headless::drawn(&out_steam, tr!(PlaySteamUpdating)).is_some());
        assert!(crate::app::chrome::headless::drawn(&out_steam, tr!(CompatPlayAnyway)).is_none());
        assert!(!app.apply_compatibility_action(&ctx, &catalog, SheetAction::ContinuePlay { launch_game: true, signature: sig }));
        assert_eq!(app.compatibility.acknowledged_signature, None);

        app.game = Some(GameState { running: true, ..base_game() });
        let out_running = draw(&mut app, &mut state, 0.3);
        assert!(crate::app::chrome::headless::drawn(&out_running, tr!(PlayRunning)).is_some());
        assert!(!app.apply_compatibility_action(&ctx, &catalog, SheetAction::ContinuePlay { launch_game: true, signature: sig }));
        assert_eq!(app.compatibility.acknowledged_signature, None);

        app.game = Some(base_game());
        app.busy = Some(crate::status::Busy::Restoring);
        let out_busy = draw(&mut app, &mut state, 0.5);
        assert!(crate::app::chrome::headless::drawn(&out_busy, tr!(Play)).is_some());
        assert!(crate::app::chrome::headless::drawn(&out_busy, tr!(CompatPlayAnyway)).is_none());
        assert!(!app.apply_compatibility_action(&ctx, &catalog, SheetAction::ContinuePlay { launch_game: true, signature: sig }));
        assert_eq!(app.compatibility.acknowledged_signature, None);

        app.busy = None;
        app.loadout = Loadout::from_picks([Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "belt", "12964")]);
        app.loadout_rev += 1;
        app.compatibility.placement_state = PlacementState::Loading;
        app.reading_again = true;
        app.game = Some(GameState { build: "7051".to_string(), ..base_game() });
        let pending_report = app.compatibility_report().unwrap();
        assert!(!pending_report.has_blocking());
        assert!(app.facts(&ctx).can_play());
        let out_safe = draw(&mut app, &mut state, 0.7);
        assert!(crate::app::chrome::headless::drawn(&out_safe, tr!(CompatPlayAnyway)).is_some());
        assert!(app.apply_compatibility_action(&ctx, &catalog, SheetAction::ContinuePlay { launch_game: true, signature: pending_report.signature }));
        assert_eq!(app.compatibility.acknowledged_signature, Some(pending_report.signature));
    }
}
