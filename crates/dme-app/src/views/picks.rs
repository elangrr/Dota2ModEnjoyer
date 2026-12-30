use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use dme_core::apply::{self, EffectsFor, HERO_EFFECT_SLOT, Pick};
use dme_core::catalog::{Catalog, Hero, Set};
use dme_core::loadout::Loadout;
use dme_core::trails;
use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::loadout::{ROW_HEIGHT, Row, RowLook, clear_cross, effect_color, effect_in_words, gaps_note, in_words, row_with_effect, trail_color};
use super::{CatalogStamp, FNV_OFFSET, Open, dim, fnv1a_bytes, fnv1a_u64, hash_picks, hash_strings, hero_name_of, rarity, title_bar};
use crate::pictures::Pictures;
use crate::presets::{ItemPreset, LONGEST_NAME, Preset, Presets, place_of, same_scope, settled_scope};
use crate::theme;

const PICK_WIDTH: f32 = 300.0;
const GAP: f32 = 8.0;

#[derive(Default)]
pub struct Answer {
    pub changed: bool,
    pub open: Option<Open>,
    pub save: bool,
    pub replace_preset: Option<usize>,
    pub rename_preset: Option<(usize, String)>,
    pub item_preset: Option<ItemPreset>,
    pub use_preset: Option<usize>,
    pub forget_preset: Option<usize>,
    pub share: bool,
    pub share_preset: Option<usize>,
    pub take_code: bool,
    pub apply: bool,
    pub history: bool,
    pub browse_heroes: bool,
}

#[derive(Debug, Default)]
pub struct PresetBar {
    pub name: String,
    filter: String,
    pub open: Option<usize>,
    pub asked: Option<Asked>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Name { typed: String, opened: bool },
    Replace,
    Forget,
}

const NEW_NAME: &str = "new preset name";
const RENAME: &str = "rename preset";

impl PresetBar {
    pub fn type_to_search(&mut self, ctx: &egui::Context) {
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let editing = ctx.memory(|m| [NEW_NAME, RENAME].into_iter().any(|name| {
            let id = egui::Id::unique(name);
            m.has_focus(id) || (escape && m.had_focus_last_frame(id))
        }));
        if !editing && !(escape && self.open.is_some()) {
            super::type_to_search(ctx, &mut self.filter);
        }
    }

    pub fn close(&mut self) {
        (self.open, self.asked) = (None, None);
    }

    fn ask(&mut self, place: usize, asked: Asked) {
        (self.open, self.asked) = (Some(place), Some(asked));
    }
}

#[derive(Debug)]
struct SettledPreset {
    picks: Vec<Pick>,
    gone: usize,
    scope_gone: usize,
    effects_for: Option<EffectsFor>,
    whose: String,
    who: Option<String>,
}

impl SettledPreset {
    fn of(catalog: &Catalog, preset: &Preset) -> SettledPreset {
        let (picked, gone) = crate::app::settled_picks(catalog, &preset.picks, &EffectsFor::default());
        let picks = picked.picks().to_vec();
        let scope = preset.effects_for.as_ref().map(|scope| settled_scope(catalog, scope));
        let scope_gone = scope.as_ref().map_or(0, |(_, gone)| *gone);
        let who = scope.as_ref().map(|(scope, gone)| {
            let who = match scope {
                EffectsFor::Every => tr!(PresetScopeEvery).to_string(),
                EffectsFor::Picked => tr!(PresetScopePicked).to_string(),
                EffectsFor::These(heroes) if heroes.is_empty() => tr!(PresetScopeNobody).to_string(),
                EffectsFor::These(heroes) => heroes.iter().map(|hero| hero_name_of(catalog, hero)).collect::<Vec<_>>().join(", "),
            };
            if *gone == 0 { who } else { tr!(PresetScopeGone, who, count = gone) }
        });
        let mut owners: Vec<(Option<&str>, usize)> = Vec::new();
        for owner in picks.iter().map(|pick| pick.hero.as_deref().map(|hero| hero_name_of(catalog, hero))) {
            match owners.iter_mut().find(|(known, _)| *known == owner) {
                Some((_, count)) => *count += 1,
                None => owners.push((owner, 1)),
            }
        }
        owners.sort_unstable();
        let whose = owners.iter().map(|(owner, count)| tr!(CodeOwner, who = owner.unwrap_or(tr!(CodeWorld)), count)).collect::<Vec<_>>().join(", ");
        SettledPreset { gone, scope_gone, effects_for: scope.map(|(scope, _)| scope), whose, who, picks }
    }

    fn reaches_nobody(&self) -> bool {
        self.effects_for.as_ref().is_some_and(|scope| apply::reach_nobody(&self.picks, scope))
    }
}

#[derive(Debug)]
struct SettledPresets {
    catalog: CatalogStamp,
    presets_hash: u64,
    settled: Vec<SettledPreset>,
}

#[derive(Debug, PartialEq, Eq)]
struct PresetChanges {
    picks: (usize, usize, usize),
    scope: bool,
}

impl PresetChanges {
    fn none(&self) -> bool {
        self.picks == (0, 0, 0) && !self.scope
    }
}

#[derive(Debug)]
struct PicksCache {
    loadout_hash: (u64, u64),
    applied_hash: u64,
    delta: (usize, usize, usize),
    settled: Arc<SettledPresets>,
    preset_changes: Vec<PresetChanges>,
    groups: Vec<PickGroup>,
}

#[derive(Debug)]
struct PickGroup {
    owner: Option<usize>,
    set: Option<usize>,
    picks: Vec<Pick>,
}

fn picks_cache_id() -> egui::Id {
    egui::Id::unique("picks view cache")
}

fn hash_presets(presets: &[Preset]) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, presets.len() as u64);
    for preset in presets {
        fnv1a_bytes(&mut hash, preset.name.as_bytes());
        fnv1a_u64(&mut hash, hash_picks(&preset.picks));
        fnv1a_u64(&mut hash, preset.effects_for.as_ref().map_or(0, hash_scope));
    }
    hash
}

fn hash_scope(effects_for: &EffectsFor) -> u64 {
    match effects_for {
        EffectsFor::Every => 1,
        EffectsFor::Picked => 2,
        EffectsFor::These(heroes) => hash_strings(heroes),
    }
}

fn group_active_picks(catalog: &Catalog, loadout: &Loadout) -> Vec<PickGroup> {
    let mut world = Vec::new();
    let mut by_hero: HashMap<usize, Vec<Pick>> = HashMap::new();
    for pick in loadout.picks() {
        match pick.hero.as_deref() {
            None => world.push(pick.clone()),
            Some(hero_id) => {
                if let Some((true, index)) = catalog.lookup_hero_ref(hero_id) {
                    by_hero.entry(index).or_default().push(pick.clone());
                }
            }
        }
    }
    let mut hero_groups: Vec<(usize, Vec<Pick>)> = by_hero.into_iter().collect();
    hero_groups.sort_unstable_by_key(|(index, _)| *index);
    let mut groups = Vec::with_capacity(usize::from(!world.is_empty()) + hero_groups.len());
    if !world.is_empty() {
        groups.push(PickGroup { owner: None, set: None, picks: world });
    }
    for (index, picks) in hero_groups {
        let gear = picks.iter().filter(|p| !p.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT)).count();
        let set = catalog.heroes[index].sets.iter().position(|s| s.pieces.len() == gear && loadout.wears(&s.pieces));
        groups.push(PickGroup { owner: Some(index), set, picks });
    }
    groups
}

fn changes_since(applied: &[Pick], current: &[Pick]) -> (usize, usize, usize) {
    let key = |pick: &Pick| (pick.hero.as_deref().map(str::to_ascii_lowercase), pick.slot.to_ascii_lowercase());
    let mut slots: std::collections::HashMap<_, _> = applied.iter().map(|p| (key(p), p)).collect();
    let (mut added, mut changed) = (0, 0);
    for p in current {
        match slots.remove(&key(p)) {
            None => added += 1,
            Some(old) if (old.item.as_str(), old.style, old.effect) != (p.item.as_str(), p.style, p.effect) => changed += 1,
            _ => {}
        }
    }
    (added, changed, slots.len())
}

fn refresh_cache(existing: Option<Arc<PicksCache>>, catalog: &Catalog, presets: &[Preset], loadout: &Loadout, applied: &[Pick]) -> Arc<PicksCache> {
    let stamp = CatalogStamp::of(catalog);
    let presets_hash = hash_presets(presets);
    let loadout_hash = (hash_picks(loadout.picks()), hash_scope(loadout.effects_for()));
    let applied_hash = hash_picks(applied);
    if let Some(cached) = &existing
        && cached.settled.catalog == stamp
        && cached.settled.presets_hash == presets_hash
        && cached.loadout_hash == loadout_hash
        && cached.applied_hash == applied_hash
    {
        return Arc::clone(cached);
    }
    let settled = match existing.as_ref().map(|c| &c.settled) {
        Some(prev) if prev.catalog == stamp && prev.presets_hash == presets_hash => Arc::clone(prev),
        _ => Arc::new(SettledPresets {
            catalog: stamp,
            presets_hash,
            settled: presets.iter().map(|preset| SettledPreset::of(catalog, preset)).collect(),
        }),
    };
    let active = loadout.picks();
    let scope = settled_scope(catalog, loadout.effects_for()).0;
    let changes = |preset: &SettledPreset| PresetChanges {
        picks: changes_since(active, &preset.picks),
        scope: preset.effects_for.as_ref().is_some_and(|other| !same_scope(other, &scope)),
    };
    let preset_changes = settled.settled.iter().map(changes).collect();
    let groups = group_active_picks(catalog, loadout);
    Arc::new(PicksCache { loadout_hash, applied_hash, delta: changes_since(applied, active), settled, preset_changes, groups })
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui, catalog: &Catalog, loadout: &mut Loadout, pictures: &mut Pictures, presets: &Presets,
    bar: &mut PresetBar, game: Option<&crate::worker::GameState>, can_apply: bool,
) -> Answer {
    let mut answer = Answer::default();
    let mut clear_all = false;
    title_bar(ui, tr!(MyPicks), Some(tr!(PresetsNote)), None, |ui| {
        let button = ui.add_enabled(!loadout.is_empty() && bar.filter.trim().is_empty(), egui::Button::new(tr!(ClearAll)));
        clear_all = button.on_hover_text(tr!(ClearAllHint))
            .on_disabled_hover_text(if loadout.is_empty() { tr!(PickFirst) } else { tr!(ClearFilterFirst) }).clicked();
        let share = ui.add_enabled(!loadout.is_empty(), egui::Button::new(tr!(Share)));
        answer.share = share.on_hover_text(tr!(ShareHint)).on_disabled_hover_text(tr!(PickFirst)).clicked();
        answer.take_code = ui.button(tr!(UseCode)).on_hover_text(tr!(UseCodeHint)).clicked();
        answer.history = ui.button(tr!(RecentPicks)).clicked();
    });
    if clear_all {
        loadout.clear_all();
        answer.changed = true;
    }

    let existing = ui.data(|data| data.get_temp::<Arc<PicksCache>>(picks_cache_id()));
    let cache = refresh_cache(existing.clone(), catalog, presets.all(), loadout, game.map_or(&[], |g| g.applied.as_slice()));
    if existing.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &cache)) {
        ui.data_mut(|data| data.insert_temp(picks_cache_id(), Arc::clone(&cache)));
    }

    if !loadout.is_empty() || cache.delta.2 > 0 {
        ui.horizontal_wrapped(|ui| {
            if !loadout.is_empty() {
                super::search_field(ui, super::search_id(), &mut bar.filter, tr!(FindPick), 222.0);
            }
            if let Some(game) = game {
                let (added, changed, removed) = cache.delta;
                let scope_changed = game.effects_for != *loadout.effects_for() && loadout.picks().iter().any(dme_core::apply::is_for_heroes);
                if !loadout.is_empty() {
                    let button = ui.add_enabled(can_apply, egui::Button::new(tr!(ApplyOnly)));
                    answer.apply = button.on_hover_text(tr!(ApplyOnlyHint)).clicked();
                }
                if added + changed + removed > 0 {
                    ui.label(dim(tr!(SelectionDiff)).small());
                    for (count, label, ink) in [
                        (added, tr!(ChangesAdded, added), theme::good()),
                        (changed, tr!(ChangesChanged, changed), theme::accent_text()),
                        (removed, tr!(ChangesRemoved, removed), theme::warn()),
                    ] {
                        if count > 0 {
                            ui.label(RichText::new(label).color(ink).strong().small());
                        }
                    }
                } else if !scope_changed {
                    ui.label(dim(tr!(PicksUnchanged)).small());
                }
                if scope_changed {
                    ui.label(dim(tr!(ScopeDiff)).small());
                }
            }
        });
        ui.add_space(4.0);
    }
    let has_sets = catalog.heroes.iter().any(|hero| !hero.sets.is_empty());
    if has_sets || !loadout.is_empty() || !presets.all().is_empty() {
        egui::Frame::new()
            .fill(theme::panel())
            .stroke(Stroke::new(1.0, theme::line()))
            .corner_radius(CornerRadius::same(theme::ROUND))
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if has_sets {
                    answer.item_preset = item_presets(ui, bar.filter.trim().is_empty());
                }
                if !loadout.is_empty() || !presets.all().is_empty() {
                    preset_bar(ui, presets.all(), &cache.preset_changes, bar, loadout, &mut answer);
                }
            });
        preset_card(ui, presets, &cache, bar, loadout, &mut answer);
    }

    if loadout.is_empty() {
        bar.filter.clear();
        ui.add_space(((ui.available_height() - 160.0) * 0.4).max(0.0));
        ui.vertical_centered(|ui| {
            let (icon, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
            super::icons::paint(ui.painter(), super::icons::Icon::Picks, icon, theme::accent_text());
            ui.add_space(6.0);
            ui.label(theme::title(tr!(NothingPicked), 20.0));
            ui.add_space(4.0);
            ui.label(dim(match loadout.kept_away().len() {
                0 => tr!(NothingPickedHow).to_string(),
                1 => tr!(OneAway).to_string(),
                many => tr!(ManyAway, count = many),
            }));
            if loadout.kept_away().is_empty() {
                ui.add_space(10.0);
                ui.allocate_ui(vec2(264.0, 36.0), |ui| {
                    ui.horizontal(|ui| {
                        answer.browse_heroes = ui.add_sized([128.0, 36.0], egui::Button::new(tr!(NavHeroes))).clicked();
                        if ui.add_sized([128.0, 36.0], egui::Button::new(tr!(NavWorld))).clicked() {
                            answer.open = Some(Open { hero: None, row: Row::Slot(trails::SLOT.to_string()), search: String::new() });
                        }
                    });
                });
            }
        });
        return answer;
    }

    let filter = bar.filter.trim().to_lowercase();
    let mut any = false;
    egui::ScrollArea::vertical().id_salt("all picks").auto_shrink(false).show(ui, |ui| {
        for group in &cache.groups {
            let owner = group.owner.and_then(|index| catalog.heroes.get(index));
            let set = owner.and_then(|hero| hero.sets.get(group.set?));
            let id = owner.map(|hero| hero.id.as_str());
            let group_name = owner.map_or(tr!(TheWorld), |hero| hero.name.as_str());
            let show_group = super::fits(group_name, &filter)
                || owner.is_some_and(|hero| hero.aliases.iter().any(|s| super::fits(s, &filter)))
                || set.is_some_and(|set| matches_set(catalog, set, &filter));
            let visible: Vec<_> = group.picks.iter().filter(|pick| {
                if show_group {
                    return true;
                }
                let view = pick_display(catalog, owner, pick);
                super::fits(view.label, &filter) || super::fits(&view.value, &filter)
                    || (pick.slot != HERO_EFFECT_SLOT && catalog.english.get(&pick.item).is_some_and(|name| super::fits(name, &filter)))
            }).collect();
            if visible.is_empty() {
                continue;
            }
            any = true;
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (portrait, _) = ui.allocate_exact_size(vec2(44.0, 27.0), Sense::hover());
                if ui.is_rect_visible(portrait) {
                    if let Some(owner) = owner {
                        super::tiles::fill_with(ui.painter(), pictures, owner.picture.as_deref(), portrait, 5, 1.0);
                    } else {
                        ui.painter().rect_filled(portrait, CornerRadius::same(5), theme::card_hover());
                        super::icons::paint(ui.painter(), super::icons::Icon::World, egui::Rect::from_center_size(portrait.center(), vec2(21.0, 21.0)), theme::text());
                    }
                }
                ui.label(theme::title(group_name, 17.0));
                ui.label(dim(tr!(PickCount, count = visible.len())).small());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(14.0);
                    if filter.is_empty() {
                        let hint = if owner.is_some() { tr!(ResetHeroHint) } else { tr!(ResetWorldHint) };
                        if ui.add(egui::Button::new(dim(tr!(Reset))).frame(false)).on_hover_text(hint).clicked() {
                            loadout.clear_owner(id);
                            answer.changed = true;
                        }
                    }
                    if let Some(set) = set {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if set_link(ui, catalog, set) {
                                answer.open = Some(Open { hero: id.map(str::to_string), row: Row::Sets, search: set.name.clone() });
                            }
                        });
                    }
                });
            });
            ui.add_space(2.0);

            let room = (ui.available_width() - 14.0).max(0.0);
            let columns = (((room + GAP) / (PICK_WIDTH + GAP)).floor() as usize).max(1);
            let width = ((room + GAP) / columns as f32 - GAP).max(0.0);
            for line in visible.chunks(columns) {
                if !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, vec2(room, ROW_HEIGHT))) {
                    ui.allocate_space(vec2(room, ROW_HEIGHT));
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(GAP, 4.0);
                    for &pick in line {
                        let view = pick_display(catalog, owner, pick);
                        let look = RowLook {
                            label: view.label,
                            picked: true,
                            picture: view.picture,
                            band: view.band,
                            open: false,
                            in_picks: true,
                            clear_hint: tr!(TakePickOff),
                            has_warning: view.has_warning,
                            color_dot: view.color_dot,
                        };
                        let said = ui
                            .allocate_ui(vec2(width, ROW_HEIGHT), |ui| {
                                row_with_effect(
                                    ui,
                                    pictures,
                                    &look,
                                    view.has_effect,
                                    || Cow::Borrowed(view.value.as_ref()),
                                    || view.gaps.and_then(gaps_note),
                                )
                            })
                            .inner;
                        if said.cleared {
                            loadout.take_off(id, &pick.slot);
                            answer.changed = true;
                        }
                        if said.clicked {
                            answer.open = Some(Open { hero: id.map(str::to_string), row: view.target_row(), search: String::new() });
                        }
                    }
                });
            }
        }
        if !any {
            ui.add_space(22.0);
            ui.vertical_centered(|ui| {
                ui.label(dim(tr!(NothingNamed)));
                if ui.button(tr!(ClearSearch)).clicked() {
                    bar.filter.clear();
                }
            });
        }
    });
    answer
}

fn matches_set(catalog: &Catalog, set: &Set, filter: &str) -> bool {
    super::fits(&set.name, filter)
        || catalog.english.get(&set.key).is_some_and(|name| super::fits(name, filter))
        || set.rarity.and_then(|rank| catalog.rarities.get(rank)).is_some_and(|rarity| {
            super::fits(&rarity.name, filter) || super::fits(&rarity.id, filter)
        })
}

fn set_link(ui: &mut Ui, catalog: &Catalog, set: &Set) -> bool {
    let (title, ink) = match rarity::named(&catalog.rarities, set.rarity) {
        Some((rarity, color)) => (format!("{rarity} · {}", set.name), color),
        None => (set.name.clone(), theme::text_dim()),
    };
    let facet = egui::Atom::paint(vec2(12.0, 12.0), move |ui, args| super::tiles::facet(ui.painter(), args.rect.center(), 6.0, ink));
    let label = egui::Button::new((facet, dim(&title).small())).gap(5.0).truncate().frame_when_inactive(false);
    ui.add(label).on_hover_text(format!("{}\n{title}", tr!(WholeSets))).clicked()
}

fn item_presets(ui: &mut Ui, unfiltered: bool) -> Option<ItemPreset> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.add_sized([0.0, 32.0], egui::Label::new(theme::title(tr!(ItemPresets), theme::BODY)).extend());
        for (preset, hint) in [(ItemPreset::HighRarity, tr!(HighRarityHint)), (ItemPreset::SurpriseMe, tr!(SurpriseMeHint))] {
            let icon = egui::Atom::paint(vec2(18.0, 18.0), move |ui, args| {
                match preset {
                    ItemPreset::HighRarity => super::tiles::facet(ui.painter(), args.rect.center(), 8.0, theme::warn()),
                    ItemPreset::SurpriseMe => super::icons::paint(ui.painter(), super::icons::Icon::Die, args.rect, theme::accent_text()),
                }
            });
            let button = ui.add_enabled(unfiltered, egui::Button::new((icon, preset.name())).gap(6.0));
            if button.on_hover_text(hint).on_disabled_hover_text(tr!(ClearFilterForSets)).clicked() {
                picked = Some(preset);
            }
        }
        ui.label(dim(tr!(SetPerHero)).small());
    });
    picked
}

const PRESET_INPUT_PAD: f32 = 48.0;

fn preset_input_width(hint_text_width: f32, bar_wide: f32) -> f32 {
    (hint_text_width + PRESET_INPUT_PAD).clamp(210.0, 290.0).min((bar_wide - 140.0).max(160.0))
}

const CHIPS_HIGH: f32 = 112.0;

fn preset_bar(ui: &mut Ui, presets: &[Preset], changes: &[PresetChanges], bar: &mut PresetBar, loadout: &Loadout, answer: &mut Answer) {
    let bar_wide = ui.available_width().max(0.0);
    let max_chip_wide = (bar_wide - 16.0).max(120.0);
    if !presets.is_empty() {
        egui::ScrollArea::vertical().id_salt("presets").max_height(CHIPS_HIGH).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add_sized([0.0, 28.0], egui::Label::new(dim(tr!(Presets))).extend());
                for (place, preset) in presets.iter().enumerate() {
                    let worn = !loadout.is_empty() && changes.get(place).is_some_and(PresetChanges::none);
                    let said = preset_chip(ui, &preset.name, preset.picks.len(), worn, bar.open == Some(place), max_chip_wide);
                    if said.clicked {
                        let opens = bar.open != Some(place);
                        bar.close();
                        bar.open = opens.then_some(place);
                    }
                    if said.forgotten {
                        bar.ask(place, Asked::Forget);
                    }
                    if said.shared {
                        answer.share_preset = Some(place);
                    }
                }
            });
        });
        ui.add_space(2.0);
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let can_save = !loadout.is_empty();
        let hint = if can_save { tr!(PresetNameHint) } else { tr!(PickFirst) };
        let hint_text_w = ui.painter().layout_no_wrap(hint.to_string(), FontId::proportional(theme::BODY), theme::text_dim()).size().x;
        let input_wide = preset_input_width(hint_text_w, bar_wide);
        let typed = ui.add_enabled(can_save, egui::TextEdit::singleline(&mut bar.name)
            .id(egui::Id::unique(NEW_NAME)).hint_text(hint).char_limit(LONGEST_NAME).desired_width(input_wide));
        let entered = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let named = can_save && !bar.name.trim().is_empty();
        let save = ui.add_enabled(named, egui::Button::new(tr!(SaveAsPreset)));
        let known = place_of(presets, &bar.name);
        let save = save.on_hover_text(if known.is_some() { tr!(KeepReplace) } else { tr!(KeepNew) });
        if named && (save.clicked() || entered) {
            match known {
                Some(place) => bar.ask(place, Asked::Replace),
                None => answer.save = true,
            }
        }
    });
}

fn preset_card(ui: &mut Ui, presets: &Presets, cache: &PicksCache, bar: &mut PresetBar, loadout: &Loadout, answer: &mut Answer) {
    let Some(place) = bar.open else { return };
    let (Some(preset), Some(settled), Some(changes)) = (presets.all().get(place), cache.settled.settled.get(place), cache.preset_changes.get(place)) else {
        return bar.close();
    };
    if bar.asked == Some(Asked::Replace) && loadout.is_empty() {
        bar.asked = None;
    }
    let name = preset.name.as_str();
    let nothing = settled.picks.is_empty();
    let worn = !loadout.is_empty() && changes.none();
    let escaped = !ui.ctx().memory(|memory| memory.top_modal_layer().is_some())
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input(|input| input.key_pressed(egui::Key::Escape));
    let line = |ui: &mut Ui, text: String| ui.add(egui::Label::new(dim(text)).truncate());
    let warning = |ui: &mut Ui, text: String| ui.label(RichText::new(text).color(theme::warn()));
    let mut close = false;
    let high = (ui.available_height() * 0.75).max(120.0);
    egui::ScrollArea::vertical().id_salt("preset card").max_height(high).auto_shrink([false, true]).show(ui, |ui| {
        let frame = egui::Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, theme::line())).corner_radius(CornerRadius::same(10));
        frame.inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            let narrow_header = worn && ui.available_width() < 460.0;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button(tr!(Close)).clicked();
                    if worn && !narrow_header {
                        ui.label(RichText::new(tr!(PresetWorn)).color(theme::accent_text()));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(name).size(17.0).strong()).truncate()));
                });
            });
            if narrow_header {
                ui.label(RichText::new(tr!(PresetWorn)).color(theme::accent_text()));
            }
            if nothing {
                warning(ui, tr!(PresetNothingInGame, name));
            } else {
                line(ui, tr!(PresetHas, count = settled.picks.len(), whose = settled.whose));
                if settled.gone > 0 {
                    warning(ui, tr!(PresetGone, count = settled.gone));
                }
                match &settled.who {
                    Some(who) if settled.reaches_nobody() => warning(ui, tr!(PresetScope, who)),
                    Some(who) => line(ui, tr!(PresetScope, who)),
                    None => ui.label(dim(tr!(PresetScopeKept))),
                };
                let (added, changed, removed) = changes.picks;
                if added + changed + removed > 0 {
                    ui.label(RichText::new(tr!(PresetChanges, added, changed, removed)).color(theme::accent_text()));
                }
                if changes.scope {
                    ui.label(RichText::new(tr!(PresetScopeChanges)).color(theme::accent_text()));
                }
                if loadout.is_put_away() {
                    warning(ui, tr!(PresetAwayGoes).to_string());
                }
            }
            ui.add_space(3.0);
            let mut cancelled = false;
            match &mut bar.asked {
                None => {
                    ui.horizontal_wrapped(|ui| {
                        let pick = egui::Button::new(RichText::new(tr!(UsePreset)).color(Color32::WHITE).strong()).fill(theme::calm());
                        if ui.add_enabled(!worn && !nothing, pick).on_hover_text(tr!(UsePresetHint)).clicked() {
                            answer.use_preset = Some(place);
                        }
                        let same = worn && settled.gone == 0 && settled.scope_gone == 0 && preset.effects_for.is_some();
                        let replace = ui.add_enabled(!loadout.is_empty() && !same, egui::Button::new(tr!(ReplacePreset))).on_hover_text(tr!(ReplacePresetHint));
                        if replace.on_disabled_hover_text(if same { tr!(PresetWorn) } else { tr!(PickFirst) }).clicked() {
                            bar.asked = Some(Asked::Replace);
                        }
                        if ui.button(tr!(RenamePreset)).clicked() {
                            bar.asked = Some(Asked::Name { typed: name.to_string(), opened: true });
                        }
                        if ui.button(tr!(Share)).on_hover_text(tr!(ShareHint)).clicked() {
                            answer.share_preset = Some(place);
                        }
                        if ui.button(tr!(ForgetPreset)).on_hover_text(tr!(ForgetPresetHint)).clicked() {
                            bar.asked = Some(Asked::Forget);
                        }
                    });
                }
                Some(Asked::Name { typed, opened }) => {
                    ui.horizontal_wrapped(|ui| {
                        let wide = ui.available_width().clamp(120.0, 240.0);
                        let edit = ui.add(egui::TextEdit::singleline(typed).id(egui::Id::unique(RENAME)).char_limit(LONGEST_NAME).desired_width(wide));
                        if std::mem::take(opened) {
                            edit.request_focus();
                        }
                        let entered = edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        let taken = presets.is_taken(place, typed);
                        let can = !taken && !typed.trim().is_empty();
                        if (ui.add_enabled(can, egui::Button::new(tr!(RenameYes))).clicked() || entered) && can {
                            answer.rename_preset = Some((place, typed.clone()));
                        }
                        cancelled = ui.button(tr!(KeepAsItIs)).clicked();
                        if taken {
                            warning(ui, tr!(NameTaken).to_string());
                        }
                    });
                }
                Some(asked @ (Asked::Replace | Asked::Forget)) => {
                    let replace = *asked == Asked::Replace;
                    ui.label(if replace { tr!(ReplaceAsk, count = loadout.len(), name) } else { tr!(ForgetAsk, name) });
                    ui.horizontal_wrapped(|ui| {
                        let yes = if replace { tr!(ReplaceYes) } else { tr!(ForgetPreset) };
                        if ui.add_enabled(!replace || !loadout.is_empty(), egui::Button::new(yes)).clicked() {
                            *(if replace { &mut answer.replace_preset } else { &mut answer.forget_preset }) = Some(place);
                        }
                        cancelled = ui.button(tr!(KeepAsItIs)).clicked();
                    });
                }
            }
            if cancelled {
                bar.asked = None;
            }
        });
    });
    ui.add_space(6.0);
    if escaped {
        if bar.asked.is_some() {
            bar.asked = None;
        } else {
            close = true;
        }
    }
    if close {
        bar.close();
    }
}

struct ChipAnswer {
    clicked: bool,
    forgotten: bool,
    shared: bool,
}

fn preset_chip(ui: &mut Ui, name: &str, picks: usize, worn: bool, open: bool, max_wide: f32) -> ChipAnswer {
    const CROSS: f32 = 24.0;
    let font = FontId::proportional(13.5);
    let max_text = (max_wide - 22.0 - CROSS).max(48.0);
    let suffix = format!("  ·  {picks}");
    let full = ui.painter().layout_no_wrap(format!("{name}{suffix}"), font.clone(), theme::text());
    let (elided, name_galley, suffix_galley, text_w) = if full.size().x <= max_text {
        let w = full.size().x;
        (false, full, None, w)
    } else {
        let tail = ui.painter().layout_no_wrap(suffix, font.clone(), theme::text());
        let name_max = (max_text - tail.size().x).max(24.0);
        let head = super::widgets::ellipsized_galley(ui.painter(), name, font, theme::text(), name_max, 1);
        let w = head.size().x + tail.size().x;
        (head.elided, head, Some(tail), w)
    };
    let (rect, response) = ui.allocate_exact_size(vec2((text_w + 22.0 + CROSS).min(max_wide), 28.0), Sense::click());
    let cross = egui::Rect::from_center_size(pos2(rect.right() - CROSS / 2.0 - 3.0, rect.center().y), vec2(20.0, 20.0));
    let cross_id = response.id.with("forget");
    let on_cross_hover = ui.rect_contains_pointer(cross);
    if ui.is_rect_visible(rect) {
        let (fill, line, ink) = if worn {
            (theme::card_picked(), theme::accent(), theme::text())
        } else if open || response.hovered() || on_cross_hover {
            (theme::card_hover(), if open { theme::text_dim() } else { theme::line() }, theme::text())
        } else {
            (theme::card(), theme::line(), theme::text_dim())
        };
        let painter = ui.painter();
        let round = CornerRadius::same(14);
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, line), StrokeKind::Inside);
        let left = rect.left() + 12.0;
        let name_w = name_galley.size().x;
        painter.galley_with_override_text_color(pos2(left, rect.center().y - name_galley.size().y / 2.0), name_galley, ink);
        if let Some(tail) = suffix_galley {
            painter.galley_with_override_text_color(pos2(left + name_w, rect.center().y - tail.size().y / 2.0), tail, ink);
        }
    }
    let on_cross = clear_cross(ui, cross, cross_id, 3.5, 1.4, Color32::from_gray(120), tr!(ForgetPresetHint));
    let mut forgotten = on_cross.clicked();
    let clicked = response.clicked() && !forgotten;
    let hint = if worn { tr!(PresetWorn) } else { tr!(PresetPick) };
    let hint = if elided { Cow::Owned(format!("{name}\n{hint}")) } else { Cow::Borrowed(hint) };
    let mut shared = false;
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint.as_ref()).context_menu(|ui| {
        if ui.button(tr!(SharePreset)).on_hover_text(tr!(ShareHint)).clicked() {
            shared = true;
            ui.close();
        }
        if ui.button(tr!(ForgetPreset)).clicked() {
            forgotten = true;
            ui.close();
        }
    });
    ChipAnswer { clicked, forgotten, shared }
}

struct PickDisplay<'a> {
    label: &'a str,
    value: Cow<'a, str>,
    picture: Option<&'a str>,
    band: Option<Color32>,
    has_warning: bool,
    has_effect: bool,
    color_dot: Option<[u8; 3]>,
    gaps: Option<&'a [dme_core::catalog::Gap]>,
    slot: Option<&'a str>,
}

impl PickDisplay<'_> {
    fn target_row(&self) -> Row {
        self.slot.map_or(Row::Sets, |id| Row::Slot(id.to_owned()))
    }
}

fn pick_display<'a>(catalog: &'a Catalog, owner: Option<&'a Hero>, pick: &'a Pick) -> PickDisplay<'a> {
    if pick.hero.is_some() && pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
        let effect = pick.item.parse::<u32>().ok().and_then(|fx_id| catalog.hero_effects.iter().find(|e| e.id == fx_id));
        let value = match effect {
            Some(effect) => effect_in_words(effect, pick.style),
            None => Cow::Borrowed(pick.item.as_str()),
        };
        let picture = owner
            .and_then(|hero| hero.picture.as_deref())
            .or_else(|| catalog.slot(None, trails::SLOT).and_then(|slot| slot.default.picture.as_deref()));
        return PickDisplay {
            label: tr!(SpecialEffect),
            value,
            picture,
            band: None,
            has_warning: false,
            has_effect: true,
            color_dot: effect.and_then(|effect| effect_color(effect, pick.style)),
            gaps: None,
            slot: None,
        };
    }
    let id = owner.map(|hero| hero.id.as_str());
    let slot = catalog.slot(id, &pick.slot);
    let entry = slot.and_then(|slot| slot.entry(&pick.item));
    let picture = entry.and_then(|entry| entry.in_style(pick.style).1);
    let value = match (slot, entry) {
        (Some(slot), Some(entry)) => in_words(slot, pick, entry).0,
        _ => Cow::Borrowed(pick.item.as_str()),
    };
    let color_dot = slot
        .filter(|slot| slot.is_for_trails())
        .and(entry)
        .and_then(|entry| trail_color(entry, pick.style));
    PickDisplay {
        label: slot.map_or(pick.slot.as_str(), |slot| slot.name.as_str()),
        value,
        picture,
        band: entry.and_then(|entry| rarity::color(&catalog.rarities, entry.rarity)),
        has_warning: entry.is_some_and(|entry| !entry.gaps.is_empty()),
        has_effect: pick.effective_effect().is_some(),
        color_dot,
        gaps: entry.map(|entry| entry.gaps.as_slice()),
        slot: Some(&pick.slot),
    }
}

#[cfg(test)]
mod tests {
    use dme_core::catalog::{Entry, Hero, Slot};

    use super::super::tests::page_frame;
    use super::*;

    #[test]
    fn typing_filters_picks_without_stealing_preset_names_or_their_escape_key() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(656.0, 620.0));
        let mut loadout = Loadout::from_picks([Pick::world("courier", "1")]);
        let mut pictures = Pictures::test_inert(&ctx);
        let mut bar = PresetBar::default();
        let mut draw = |bar: &mut PresetBar, events| {
            page_frame(&ctx, screen, events, |ui| {
                bar.type_to_search(&ctx);
                show(ui, &Catalog::default(), &mut loadout, &mut pictures, &Presets::default(), bar, None, false);
            });
        };
        let escape = || vec![egui::Event::Key {
            key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE,
        }];
        draw(&mut bar, Vec::new());
        draw(&mut bar, vec![egui::Event::Text("courier".into())]);
        assert_eq!(bar.filter, "courier");
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique(NEW_NAME)));
        draw(&mut bar, vec![egui::Event::Text("Evening".into())]);
        assert_eq!(bar.name, "Evening");
        draw(&mut bar, escape());
        assert_eq!(bar.filter, "courier");
        draw(&mut bar, escape());
        assert!(bar.filter.is_empty());
        assert_eq!(bar.name, "Evening");
    }

    #[test]
    fn filtering_picks_finds_the_hero_slot_or_item_and_hides_group_resets_until_cleared() {
        use egui::epaint::Shape;
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let mut pictures = Pictures::test_inert(&ctx);
        let entry = |id: &str, name: &str| Entry {
            id: id.into(), name: name.into(), picture: None, styles: vec![], rarity: None, worn_in: None, persona: None, gaps: vec![],
        };
        let slot = |id: &str, name: &str| Slot {
            id: id.into(), name: id.into(), default: entry("0", "Default"), items: vec![entry(if id == "head" { "2" } else { "1" }, name)], effects: Default::default(), shared_with: vec![],
        };
        let axe = Hero {
            id: "npc_dota_hero_axe".into(), name: "Axe".into(), aliases: vec!["Mogul".into()], attribute: None, picture: None, sets: vec![],
            slots: vec![slot("weapon", "Blade"), slot("head", "Шлем")],
        };
        let mut catalog = Catalog { heroes: vec![axe], world: vec![slot("courier", "Hyeonmu")], ..Default::default() };
        catalog.english.insert("2".into(), "Helmet".into());
        catalog.rebuild_indexes();
        let mut loadout = Loadout::from_picks([
            Pick::hero("npc_dota_hero_axe", "weapon", "1"),
            Pick::hero("npc_dota_hero_axe", "head", "2"),
            Pick::world("courier", "1"),
        ]);
        let before = loadout.clone();
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(656.0, 620.0)));
        for (filter, expected) in [
            ("", [true, true, true]),
            (" aXe ", [true, true, false]),
            ("mogul", [true, true, false]),
            ("weap", [true, false, false]),
            ("шле", [false, true, false]),
            ("helm", [false, true, false]),
            ("hye", [false, false, true]),
            ("missing", [false, false, false]),
        ] {
            let mut bar = PresetBar { filter: filter.into(), ..Default::default() };
            let mut output = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    show(ui, &catalog, &mut loadout, &mut pictures, &Presets::default(), &mut bar, None, false);
                });
            });
            output.textures_delta.clear();
            let seen = |s: &str| output.shapes.iter().any(|c| matches!(&c.shape, Shape::Text(t) if t.galley.text() == s));
            for clipped in &output.shapes {
                if let Shape::Text(t) = &clipped.shape && matches!(t.galley.text(), "Blade" | "Шлем" | "Hyeonmu") {
                    let name = t.galley.rect.translate(t.pos.to_vec2());
                    assert!(output.shapes.iter().any(|c| matches!(&c.shape,
                        Shape::Rect(r) if r.fill == theme::card() && r.rect.contains_rect(name) && r.rect.height() == ROW_HEIGHT
                    )), "pick name should fit inside its card");
                }
            }
            assert_eq!(["Blade", "Шлем", "Hyeonmu"].map(seen), expected, "{filter}");
            assert_eq!(seen(tr!(Reset)), filter.is_empty());
            assert_eq!(seen(tr!(NothingNamed)), !expected.contains(&true));
            assert_eq!(loadout, before);
        }
    }

    #[test]
    fn a_whole_set_can_be_found_in_both_languages_and_loses_its_label_with_a_piece() {
        use dme_core::catalog::Rarity;
        let pieces = [Pick::hero("axe", "back", "1"), Pick::hero("axe", "head", "2")];
        let set = Set { key: "stone".into(), name: "Камень".into(), picture: None, pieces: pieces.to_vec(), rarity: Some(0) };
        let hero = Hero {
            id: "axe".into(), name: "Axe".into(), aliases: vec![], attribute: None, picture: None, sets: vec![set], slots: vec![],
        };
        let mut catalog = Catalog { heroes: vec![hero], ..Default::default() };
        catalog.rarities.push(Rarity { id: "immortal".into(), name: "Бессмертный".into(), color: [0; 3] });
        catalog.english.insert("stone".into(), "Stone Armor".into());
        catalog.rebuild_indexes();
        let mut loadout = Loadout::from_picks(pieces);
        loadout.set(Pick::hero("axe", "head", "2").styled(2));
        loadout.set_hero_effect_with_style("axe", Some(15), 3);
        let groups = group_active_picks(&catalog, &loadout);
        let set = &catalog.heroes[0].sets[groups[0].set.unwrap()];
        for query in ["stone", "каме", "immortal", "бессмер"] {
            assert!(matches_set(&catalog, set, query));
        }
        assert!(!matches_set(&catalog, set, "arcana"));
        loadout.set(Pick::hero("axe", "weapon", "4"));
        assert_eq!(group_active_picks(&catalog, &loadout)[0].set, None);
        loadout.clear(Some("axe"), "weapon");
        loadout.clear(Some("axe"), "head");
        assert_eq!(group_active_picks(&catalog, &loadout)[0].set, None);
    }

    #[test]
    fn changes_count_slots_once_regardless_of_order_and_case() {
        let a = [Pick::world("trail", "fire"), Pick::hero("axe", "head", "1"), Pick::world("trees", "winter")];
        let mut b = [Pick::hero("AXE", "Head", "1"), Pick::world("trail", "fire"), Pick::world("ward", "4")];
        b[1].style = 2;
        assert_eq!(changes_since(&a, &b), (1, 1, 1));
        assert_eq!(changes_since(&a, &a), (0, 0, 0));
    }

    #[test]
    fn picks_cache_groups_world_then_heroes_and_reuses_settled_presets() {
        let entry = |id: &str| Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona: None, gaps: Vec::new() };
        let slot = |id: &str, items: &[&str]| Slot { id: id.to_string(), name: id.to_string(), default: entry("0"), items: items.iter().map(|i| entry(i)).collect(), effects: Default::default(), shared_with: Vec::new() };
        let hero = |id: &str, name: &str| Hero { id: id.to_string(), name: name.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: vec![slot("weapon", &["1", "2"])] };
        let mut catalog = Catalog {
            heroes: vec![hero("npc_dota_hero_axe", "Axe"), hero("npc_dota_hero_lina", "Lina")],
            world: vec![slot("courier", &["9"])],
            ..Catalog::default()
        };
        catalog.rebuild_indexes();

        let mut presets = [Preset { name: "Ranked".to_string(), picks: vec![Pick::hero("npc_dota_hero_axe", "weapon", "1"), Pick::world("courier", "9")], effects_for: None }];
        let mut loadout = Loadout::from_picks([Pick::hero("npc_dota_hero_lina", "weapon", "2"), Pick::world("courier", "9"), Pick::hero("npc_dota_hero_axe", "weapon", "1")]);

        let first = refresh_cache(None, &catalog, &presets, &loadout, &[]);
        let second = refresh_cache(Some(Arc::clone(&first)), &catalog, &presets, &loadout, &[]);
        assert!(Arc::ptr_eq(&first, &second), "unchanged state reuses the entire cache");
        assert_eq!(first.groups.iter().map(|g| g.owner).collect::<Vec<_>>(), [None, Some(0), Some(1)], "world first, then hero grid order");
        assert_eq!(first.preset_changes, [PresetChanges { picks: (0, 0, 1), scope: false }]);

        loadout.clear(Some("npc_dota_hero_lina"), "weapon");
        let third = refresh_cache(Some(Arc::clone(&first)), &catalog, &presets, &loadout, &[]);
        assert!(!Arc::ptr_eq(&first, &third));
        assert!(Arc::ptr_eq(&first.settled, &third.settled), "loadout edit reuses settled presets");
        assert!(third.preset_changes[0].none());
        assert_eq!(third.groups.iter().map(|g| g.owner).collect::<Vec<_>>(), [None, Some(0)]);

        loadout.set_effects_for(EffectsFor::Every);
        let fourth = refresh_cache(Some(Arc::clone(&third)), &catalog, &presets, &loadout, &[]);
        assert!(fourth.preset_changes[0].none() && Arc::ptr_eq(&third.settled, &fourth.settled), "this one does not");
        presets[0].effects_for = Some(EffectsFor::Picked);
        let fifth = refresh_cache(Some(Arc::clone(&fourth)), &catalog, &presets, &loadout, &[]);
        assert_eq!(fifth.preset_changes, [PresetChanges { picks: (0, 0, 0), scope: true }]);
        loadout.set_effects_for(EffectsFor::Picked);
        assert!(refresh_cache(Some(fifth), &catalog, &presets, &loadout, &[]).preset_changes[0].none());
    }

    #[test]
    fn a_preset_says_whose_picks_it_has_who_gets_the_effects_and_what_is_gone() {
        let entry = |id: &str| Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona: None, gaps: Vec::new() };
        let slot = |id: &str| Slot { id: id.to_string(), name: id.to_string(), default: entry("0"), items: vec![entry("1")], effects: Default::default(), shared_with: Vec::new() };
        let hero = |id: &str, name: &str, slots| Hero { id: format!("npc_dota_hero_{id}"), name: name.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots };
        let mut catalog = Catalog {
            heroes: vec![hero("zuus", "Zeus", vec![slot("head")]), hero("axe", "Axe", vec![slot("head"), slot("weapon")])],
            plain_heroes: vec![hero("kez", "Kez", Vec::new())],
            world: vec![slot("emblem")],
            ..Catalog::default()
        };
        catalog.rebuild_indexes();
        let picks = vec![
            Pick::hero("npc_dota_hero_zuus", "head", "1"),
            Pick::hero("npc_dota_hero_axe", "head", "1"),
            Pick::hero("npc_dota_hero_axe", "weapon", "1"),
            Pick::hero("npc_dota_hero_axe", "belt", "1"),
            Pick::world("emblem", "1"),
        ];
        let these = |heroes: &[&str]| Some(EffectsFor::These(heroes.iter().map(|hero| format!("npc_dota_hero_{hero}")).collect()));
        let of = |picks: &[Pick], effects_for| SettledPreset::of(&catalog, &Preset { name: "x".to_string(), picks: picks.to_vec(), effects_for });
        let whole = of(&picks, None);
        assert_eq!((whole.whose.as_str(), whole.picks.len(), whole.gone), ("the world (1), Axe (2), Zeus (1)", 4, 1));
        assert_eq!((whole.who.as_deref(), whole.reaches_nobody()), (None, false));
        for (scope, who, nobody) in [
            (Some(EffectsFor::Every), "every hero", false),
            (Some(EffectsFor::Picked), "the heroes it has picks for", false),
            (these(&["kez", "axe"]), "Kez, Axe", false),
            (these(&["axe", "gone"]), "Axe (1 more is not in your game)", false),
            (these(&["gone", "lost"]), "no hero (2 more are not in your game)", true),
            (these(&[]), "no hero", true),
        ] {
            let settled = of(&picks, scope);
            assert_eq!((settled.who.as_deref(), settled.reaches_nobody()), (Some(who), nobody));
        }
        assert!(of(&picks[4..], Some(EffectsFor::Picked)).reaches_nobody(), "no hero has a pick in it");
        assert_eq!(of(&picks[4..], Some(EffectsFor::Picked)).who.as_deref(), Some("the heroes it has picks for"), "selected scope stays distinct from an empty hero list");
        assert_eq!(of(&picks, these(&["axe", "gone"])).scope_gone, 1);
        assert!(!of(&picks[..1], these(&[])).reaches_nobody(), "it has no effects to give");
    }

    #[test]
    fn hero_effect_pick_displays_localized_slot_prismatic_color_portrait_and_opens_sets() {
        use dme_core::catalog::Effect;
        let axe = Hero {
            id: "npc_dota_hero_axe".to_string(),
            name: "Axe".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: Some("heroes/npc_dota_hero_axe.vtex_c".to_string()),
            sets: Vec::new(),
            slots: Vec::new(),
        };
        let mut catalog = Catalog {
            heroes: vec![axe],
            hero_effects: vec![
                Effect { id: 15, name: "Ethereal Flame".to_string(), for_couriers: true, colorable: true, default_color: Some([255, 120, 50]) },
                Effect { id: 826, name: "Frostbloom".to_string(), for_couriers: false, colorable: false, default_color: None },
            ]
            .into(),
            ..Catalog::default()
        };
        catalog.rebuild_indexes();

        let colored = Pick::hero("npc_dota_hero_axe", HERO_EFFECT_SLOT, "15").styled(3);
        let view = pick_display(&catalog, Some(&catalog.heroes[0]), &colored);
        assert_eq!(view.label, "Special effect");
        assert_eq!(view.value, "Ethereal Flame (Midas Gold)");
        assert_eq!(view.picture, Some("heroes/npc_dota_hero_axe.vtex_c"));
        assert!(view.has_effect);
        assert_eq!(view.color_dot, Some([255, 202, 21]));
        assert_eq!(view.target_row(), Row::Sets);

        let default_style = Pick::hero("npc_dota_hero_axe", HERO_EFFECT_SLOT, "15");
        let view_def = pick_display(&catalog, Some(&catalog.heroes[0]), &default_style);
        assert_eq!(view_def.value, "Ethereal Flame");
        assert_eq!(view_def.color_dot, Some([255, 120, 50]));

        let plain = Pick::hero("npc_dota_hero_axe", HERO_EFFECT_SLOT, "826");
        let view_plain = pick_display(&catalog, Some(&catalog.heroes[0]), &plain);
        assert_eq!(view_plain.value, "Frostbloom");
        assert_eq!(view_plain.color_dot, None);
        assert_eq!(view_plain.target_row(), Row::Sets);
    }

    #[test]
    fn the_tip_of_the_save_button_says_whether_the_name_as_it_is_kept_is_there_already() {
        let presets = [Preset { name: "Ranked look".to_string(), picks: vec![Pick::world("courier", "1")], effects_for: None }];
        let mut loadout = Loadout::default();
        loadout.set(presets[0].picks[0].clone());
        for (typed, there) in [("Ranked look", true), ("  ranked   LOOK ", true), ("Rankedlook", false), ("Ranked look 2", false)] {
            let ctx = egui::Context::default();
            let drawn = |time: f64, events: Vec<egui::Event>, texts: &[&str]| {
                let screen_rect = Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 600.0)));
                let input = egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() };
                let mut bar = PresetBar { name: typed.to_string(), ..PresetBar::default() };
                let mut output = ctx.run_ui(input, |ui| preset_bar(ui, &presets, &[], &mut bar, &loadout, &mut Answer::default()));
                output.textures_delta.clear();
                let at = |text: &&str| {
                    output.shapes.iter().find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(said) if said.galley.text() == *text => Some(said.visual_bounding_rect().center()),
                        _ => None,
                    })
                };
                texts.iter().map(at).collect::<Vec<_>>()
            };
            let button = drawn(0.0, Vec::new(), &[tr!(SaveAsPreset)])[0].expect("the button is there");
            drawn(1.0, vec![egui::Event::PointerMoved(button)], &[]);
            let mut said = [false, false];
            for time in 2..6 {
                let tips = drawn(f64::from(time), Vec::new(), &[tr!(KeepReplace), tr!(KeepNew)]);
                said = [said[0] || tips[0].is_some(), said[1] || tips[1].is_some()];
            }
            assert_eq!(said, [there, !there], "{typed:?}");
        }
    }

    #[test]
    fn preset_input_width_fits_all_localized_hints_without_clipping() {
        assert_eq!(preset_input_width(220.0, 300.0), 160.0);
        assert_eq!(preset_input_width(100.0, 1172.0), 210.0);

        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);
        let hints: Vec<(&str, &str)> = crate::lang::LANGUAGES
            .iter()
            .flat_map(|language| {
                [
                    (language.code, crate::lang::text_in(language, crate::lang::T::PresetNameHint)),
                    (language.code, crate::lang::text_in(language, crate::lang::T::PickFirst)),
                ]
            })
            .collect();

        for bar_wide in [652.0_f32, 1172.0] {
            let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(bar_wide, 560.0));
            page_frame(&ctx, screen, Vec::new(), |ui| {
                for &(code, hint) in &hints {
                    let hint_w = ui.painter().layout_no_wrap(hint.to_string(), FontId::proportional(theme::BODY), theme::text_dim()).size().x;
                    let desired = preset_input_width(hint_w, bar_wide);
                    let mut text = String::new();
                    let out = egui::TextEdit::singleline(&mut text).hint_text(hint).char_limit(LONGEST_NAME).desired_width(desired).show(ui);
                    assert!(
                        out.text_clip_rect.width() >= hint_w - 0.5,
                        "hint {hint:?} ({code}) clipped at bar_wide={bar_wide}: hint_w={hint_w} clip={} desired={desired} box_w={}",
                        out.text_clip_rect.width(),
                        out.response.rect.width(),
                    );
                }
            });
        }
    }

    #[test]
    fn long_preset_names_stay_within_narrow_bar_and_card_flows_protect_against_accidents() {
        let entry = |id: &str| Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona: None, gaps: Vec::new() };
        let slot = |id: &str| Slot { id: id.to_string(), name: id.to_string(), default: entry("0"), items: vec![entry("1")], effects: Default::default(), shared_with: Vec::new() };
        let hero = |id: &str, name: &str| Hero { id: format!("npc_dota_hero_{id}"), name: name.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: vec![slot("head")] };
        let mut catalog = Catalog { heroes: vec![hero("axe", "Axe")], world: vec![slot("emblem")], ..Catalog::default() };
        catalog.rebuild_indexes();

        let long_latin = "W".repeat(LONGEST_NAME);
        let long_cyrillic = "Щ".repeat(LONGEST_NAME);
        let mut presets = Presets::default();
        presets.keep(&long_latin, &[Pick::hero("npc_dota_hero_axe", "head", "1")], Some(&EffectsFor::These(vec!["npc_dota_hero_axe".to_string(), "npc_dota_hero_gone".to_string()])));
        presets.keep(&long_cyrillic, &[Pick::world("emblem", "1")], Some(&EffectsFor::Picked));

        let mut loadout = Loadout::from_picks([Pick::hero("npc_dota_hero_axe", "head", "1")]);
        loadout.set_effects_for(EffectsFor::These(vec!["npc_dota_hero_axe".to_string()]));
        let cache = refresh_cache(None, &catalog, presets.all(), &loadout, &[]);

        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);
        let narrow = vec2(420.0, 560.0);
        let mut bar = PresetBar { name: long_latin.clone(), open: Some(0), ..Default::default() };
        let mut answer = Answer::default();
        let mut time = 0.0;
        let mut run = |events: Vec<egui::Event>, bar: &mut PresetBar, answer: &mut Answer| {
            time += 0.5;
            let screen_rect = Some(egui::Rect::from_min_size(pos2(0.0, 0.0), narrow));
            let mut output = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, |ui| {
                preset_bar(ui, presets.all(), &cache.preset_changes, bar, &loadout, answer);
                preset_card(ui, &presets, &cache, bar, &loadout, answer);
            });
            output.textures_delta.clear();
            output
        };
        let find_text = |out: &egui::FullOutput, wanted: &str| {
            out.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(said) if said.galley.text() == wanted => Some(said.visual_bounding_rect().center()),
                _ => None,
            })
        };
        let output = run(Vec::new(), &mut bar, &mut answer);
        assert!(answer.use_preset.is_none() && answer.replace_preset.is_none() && answer.forget_preset.is_none());
        for clipped in &output.shapes {
            let bounds = clipped.shape.visual_bounding_rect().intersect(clipped.clip_rect);
            if bounds.is_positive() {
                assert!(bounds.right() <= narrow.x + 2.0, "overflowed narrow layout: {bounds:?}");
            }
        }
        assert!(find_text(&output, "  ·  1").is_some(), "ellipsized chip keeps its pick count");
        let click = |pos: egui::Pos2| {
            let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            [vec![egui::Event::PointerMoved(pos)], vec![btn(true)], vec![btn(false)]]
        };
        let replace_pos = find_text(&output, tr!(ReplacePreset)).expect("replace button shown");
        for ev in click(replace_pos) {
            run(ev, &mut bar, &mut answer);
        }
        assert_eq!(bar.asked, Some(Asked::Replace), "Replace asks before overwriting");
        assert!(answer.replace_preset.is_none());

        let esc = vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }];
        run(esc.clone(), &mut bar, &mut answer);
        assert_eq!((bar.open, bar.asked.clone()), (Some(0), None));
        run(esc, &mut bar, &mut answer);
        assert_eq!((bar.open, bar.asked.clone()), (None, None));

        let save_out = run(Vec::new(), &mut bar, &mut answer);
        let save_pos = find_text(&save_out, tr!(SaveAsPreset)).expect("save button shown");
        for ev in click(save_pos) {
            run(ev, &mut bar, &mut answer);
        }
        assert!(!answer.save);
        assert_eq!((bar.open, bar.asked.clone()), (Some(0), Some(Asked::Replace)));
    }
}
