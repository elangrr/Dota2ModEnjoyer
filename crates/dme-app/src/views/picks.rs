use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use dme_core::apply::{HERO_EFFECT_SLOT, Pick};
use dme_core::catalog::{Catalog, Hero};
use dme_core::loadout::Loadout;
use dme_core::trails;
use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::loadout::{ROW_HEIGHT, Row, RowLook, clear_cross, effect_color, effect_in_words, gaps_note, in_words, row_with_effect, trail_color};
use super::{FNV_OFFSET, Open, catalog_fingerprint, dim, fnv1a_bytes, fnv1a_u64, hash_picks, hero_index, rarity, title_bar};
use crate::pictures::Pictures;
use crate::presets::{LONGEST_NAME, Preset};
use crate::theme;

const PICK_WIDTH: f32 = 300.0;
const GAP: f32 = 8.0;

#[derive(Default)]
pub struct Answer {
    pub changed: bool,
    pub open: Option<Open>,
    pub save: bool,
    pub use_preset: Option<usize>,
    pub forget_preset: Option<usize>,
    pub share: bool,
    pub share_preset: Option<usize>,
    pub take_code: bool,
    pub apply: bool,
    pub history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CatalogStamp {
    fingerprint: u64,
    lang: &'static str,
}

impl CatalogStamp {
    fn of(catalog: &Catalog) -> CatalogStamp {
        CatalogStamp {
            fingerprint: catalog_fingerprint(catalog),
            lang: crate::lang::current().code,
        }
    }
}

#[derive(Debug)]
struct SettledPresets {
    catalog: CatalogStamp,
    presets_hash: u64,
    settled: Vec<Vec<Pick>>,
}

#[derive(Debug)]
struct PicksCache {
    catalog: CatalogStamp,
    presets_hash: u64,
    loadout_hash: u64,
    applied_hash: u64,
    delta: (usize, usize, usize),
    settled: Arc<SettledPresets>,
    preset_worn: Vec<bool>,
    groups: Vec<(Option<usize>, Vec<Pick>)>,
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
    }
    hash
}

fn group_active_picks(catalog: &Catalog, loadout: &Loadout) -> Vec<(Option<usize>, Vec<Pick>)> {
    let mut world = Vec::new();
    let mut by_hero: HashMap<usize, Vec<Pick>> = HashMap::new();
    for pick in loadout.picks() {
        match pick.hero.as_deref() {
            None => world.push(pick.clone()),
            Some(hero_id) => {
                if let Some(index) = hero_index(catalog, hero_id) {
                    by_hero.entry(index).or_default().push(pick.clone());
                }
            }
        }
    }
    let mut hero_groups: Vec<(usize, Vec<Pick>)> = by_hero.into_iter().collect();
    hero_groups.sort_unstable_by_key(|(index, _)| *index);
    let mut groups = Vec::with_capacity(usize::from(!world.is_empty()) + hero_groups.len());
    if !world.is_empty() {
        groups.push((None, world));
    }
    for (index, picks) in hero_groups {
        groups.push((Some(index), picks));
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
    let loadout_hash = hash_picks(loadout.picks());
    let applied_hash = hash_picks(applied);
    if let Some(cached) = &existing
        && cached.catalog == stamp
        && cached.presets_hash == presets_hash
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
            settled: presets.iter().map(|preset| preset.picks.iter().filter_map(|pick| catalog.settled(pick)).collect()).collect(),
        }),
    };
    let active = loadout.picks();
    let preset_worn = settled
        .settled
        .iter()
        .map(|settled| !active.is_empty() && !settled.is_empty() && dme_core::loadout::same_picks(active, settled))
        .collect();
    let groups = group_active_picks(catalog, loadout);
    Arc::new(PicksCache { catalog: stamp, presets_hash, loadout_hash, applied_hash, delta: changes_since(applied, active), settled, preset_worn, groups })
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui, catalog: &Catalog, loadout: &mut Loadout, pictures: &mut Pictures, presets: &[Preset],
    name: &mut String, game: Option<&crate::worker::GameState>, can_apply: bool,
) -> Answer {
    let mut answer = Answer::default();
    let mut clear_all = false;
    title_bar(ui, tr!(MyPicks), Some(tr!(PresetsNote)), None, |ui| {
        let button = ui.add_enabled(!loadout.is_empty(), egui::Button::new(tr!(ClearAll)));
        clear_all = button.on_hover_text(tr!(ClearAllHint)).clicked();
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
    let cache = refresh_cache(existing.clone(), catalog, presets, loadout, game.map_or(&[], |g| g.applied.as_slice()));
    if existing.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &cache)) {
        ui.data_mut(|data| data.insert_temp(picks_cache_id(), Arc::clone(&cache)));
    }

    if let Some(game) = game {
        let (added, changed, removed) = cache.delta;
        let scope_changed = game.effects_for != *loadout.effects_for() && loadout.picks().iter().any(dme_core::apply::is_for_heroes);
        if !loadout.is_empty() || removed > 0 {
            ui.horizontal_wrapped(|ui| {
                if !loadout.is_empty() {
                    let button = ui.add_enabled(can_apply, egui::Button::new(tr!(ApplyOnly)));
                    answer.apply = button.on_hover_text(tr!(ApplyOnlyHint)).clicked();
                }
                if added + changed + removed > 0 {
                    ui.label(RichText::new(tr!(SelectionDiff, added, changed, removed)).color(theme::accent_text()).small());
                } else if !scope_changed {
                    ui.label(dim(tr!(PicksUnchanged)).small());
                }
                if scope_changed {
                    ui.label(dim(tr!(ScopeDiff)).small());
                }
            });
        }
    }
    preset_bar(ui, presets, &cache.preset_worn, name, loadout, &mut answer);

    if loadout.is_empty() {
        ui.add_space((ui.available_height() * 0.2).max(0.0));
        ui.vertical_centered(|ui| {
            ui.label(crate::theme::title(tr!(NothingPicked), 20.0));
            ui.add_space(4.0);
            ui.label(dim(match loadout.kept_away().len() {
                0 => tr!(NothingPickedHow).to_string(),
                1 => tr!(OneAway).to_string(),
                many => tr!(ManyAway, count = many),
            }));
        });
        return answer;
    }

    egui::ScrollArea::vertical().id_salt("all picks").auto_shrink(false).show(ui, |ui| {
        for (hero_index, picks) in &cache.groups {
            let owner = hero_index.and_then(|index| catalog.heroes.get(index));
            let id = owner.map(|hero| hero.id.as_str());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(owner.map_or(tr!(TheWorld), |hero| hero.name.as_str())).size(17.0).strong());
                ui.label(dim(count(picks.len())).small());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(14.0);
                    let hint = if owner.is_some() { tr!(ResetHeroHint) } else { tr!(ResetWorldHint) };
                    if ui.add(egui::Button::new(dim(tr!(Reset))).frame(false)).on_hover_text(hint).clicked() {
                        loadout.clear_owner(id);
                        answer.changed = true;
                    }
                });
            });
            ui.add_space(2.0);

            let room = (ui.available_width() - 14.0).max(0.0);
            let columns = (((room + GAP) / (PICK_WIDTH + GAP)).floor() as usize).max(1);
            let width = ((room + GAP) / columns as f32 - GAP).max(0.0);
            for line in picks.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(GAP, 4.0);
                    for pick in line {
                        let view = pick_display(catalog, owner, pick);
                        let look = RowLook {
                            label: view.label,
                            picked: true,
                            picture: view.picture,
                            band: view.band,
                            open: false,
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
                                    || view.value,
                                    || view.gaps.and_then(gaps_note),
                                )
                            })
                            .inner;
                        if said.cleared {
                            loadout.clear(id, &pick.slot);
                            answer.changed = true;
                        }
                        if said.clicked {
                            answer.open = Some(Open { hero: id.map(str::to_string), row: view.target_row, search: String::new() });
                        }
                    }
                });
            }
        }
    });
    answer
}

const PRESET_INPUT_PAD: f32 = 48.0;

fn preset_input_width(hint_text_width: f32, bar_wide: f32) -> f32 {
    (hint_text_width + PRESET_INPUT_PAD).clamp(210.0, 290.0).min((bar_wide - 140.0).max(160.0))
}

fn preset_bar(ui: &mut Ui, presets: &[Preset], preset_worn: &[bool], name: &mut String, loadout: &Loadout, answer: &mut Answer) {
    let bar_wide = ui.available_width().max(0.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.label(dim(tr!(Presets)));
        for (place, preset) in presets.iter().enumerate() {
            let worn = preset_worn.get(place).copied().unwrap_or(false);
            let said = preset_chip(ui, &preset.name, preset.picks.len(), worn);
            if said.used && !worn {
                answer.use_preset = Some(place);
            }
            if said.forgotten {
                answer.forget_preset = Some(place);
            }
            if said.shared {
                answer.share_preset = Some(place);
            }
        }
        if presets.is_empty() {
            ui.label(dim(tr!(NoneYet)).small());
        }
        ui.add_space(10.0);
        let can_save = !loadout.is_empty();
        let hint = if can_save { tr!(PresetNameHint) } else { tr!(PickFirst) };
        let hint_text_w = ui.painter().layout_no_wrap(hint.to_string(), FontId::proportional(theme::BODY), theme::text_dim()).size().x;
        let input_wide = preset_input_width(hint_text_w, bar_wide);
        let typed = ui.add_enabled(can_save, egui::TextEdit::singleline(name).hint_text(hint).char_limit(LONGEST_NAME).desired_width(input_wide));
        let entered = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let save = ui.add_enabled(can_save && !name.trim().is_empty(), egui::Button::new(tr!(SaveAsPreset)));
        let known = presets.iter().any(|preset| preset.name.eq_ignore_ascii_case(name.trim()));
        let save = save.on_hover_text(if known { tr!(KeepReplace) } else { tr!(KeepNew) });
        answer.save = can_save && !name.trim().is_empty() && (save.clicked() || entered);
    });
    ui.add_space(6.0);
}

struct ChipAnswer {
    used: bool,
    forgotten: bool,
    shared: bool,
}

fn preset_chip(ui: &mut Ui, name: &str, picks: usize, worn: bool) -> ChipAnswer {
    const CROSS: f32 = 24.0;
    let text = ui.painter().layout_no_wrap(format!("{name}  ·  {picks}"), FontId::proportional(13.5), theme::text());
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 22.0 + CROSS, 28.0), Sense::click());
    let cross = egui::Rect::from_center_size(pos2(rect.right() - CROSS / 2.0 - 3.0, rect.center().y), vec2(20.0, 20.0));
    let cross_id = response.id.with("forget");
    let on_cross_hover = ui.rect_contains_pointer(cross);
    if ui.is_rect_visible(rect) {
        let (fill, line, ink) = if worn {
            (theme::card_picked(), theme::accent(), theme::text())
        } else if response.hovered() || on_cross_hover {
            (theme::card_hover(), theme::line(), theme::text())
        } else {
            (theme::card(), theme::line(), theme::text_dim())
        };
        let painter = ui.painter();
        let round = CornerRadius::same(14);
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, line), StrokeKind::Inside);
        painter.galley_with_override_text_color(pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0), text, ink);
    }
    let on_cross = clear_cross(ui, cross, cross_id, 3.5, 1.4, Color32::from_gray(120), tr!(ForgetPresetHint));
    let mut forgotten = on_cross.clicked();
    let used = response.clicked() && !forgotten;
    let hint = if worn { tr!(PresetWorn) } else { tr!(PresetPick) };
    let mut shared = false;
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).context_menu(|ui| {
        if ui.button(tr!(SharePreset)).on_hover_text(tr!(ShareHint)).clicked() {
            shared = true;
            ui.close();
        }
        if ui.button(tr!(ForgetPreset)).clicked() {
            forgotten = true;
            ui.close();
        }
    });
    ChipAnswer { used, forgotten, shared }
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
    target_row: Row,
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
            target_row: Row::Sets,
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
        target_row: Row::Slot(pick.slot.clone()),
    }
}

fn count(picks: usize) -> String {
    tr!(PickCount, count = picks)
}

#[cfg(test)]
mod tests {
    use dme_core::catalog::{Entry, Hero, Slot};

    use super::*;

    #[test]
    fn changes_count_slots_once_regardless_of_order_and_case() {
        let a = [Pick::world("trail", "fire"), Pick::hero("axe", "head", "1"), Pick::world("trees", "winter")];
        let mut b = [Pick::hero("AXE", "Head", "1"), Pick::world("trail", "fire"), Pick::world("ward", "4")];
        b[1].style = 2;
        assert_eq!(changes_since(&a, &b), (1, 1, 1));
        assert_eq!(changes_since(&a, &a), (0, 0, 0));
    }

    #[test]
    fn the_picks_of_an_owner_are_counted_in_words() {
        assert_eq!(count(1), "1 pick");
        assert_eq!(count(4), "4 picks");
    }

    #[test]
    fn picks_cache_groups_world_then_heroes_and_reuses_settled_presets() {
        let entry = |id: &str| Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, gaps: Vec::new() };
        let slot = |id: &str, items: &[&str]| Slot { id: id.to_string(), name: id.to_string(), default: entry("0"), items: items.iter().map(|i| entry(i)).collect(), effects: Default::default(), shared_with: Vec::new() };
        let hero = |id: &str, name: &str| Hero { id: id.to_string(), name: name.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: vec![slot("weapon", &["1", "2"])] };
        let mut catalog = Catalog {
            heroes: vec![hero("npc_dota_hero_axe", "Axe"), hero("npc_dota_hero_lina", "Lina")],
            world: vec![slot("courier", &["9"])],
            ..Catalog::default()
        };
        catalog.rebuild_indexes();

        let presets = [Preset { name: "Ranked".to_string(), picks: vec![Pick::hero("npc_dota_hero_axe", "weapon", "1"), Pick::world("courier", "9")] }];
        let mut loadout = Loadout::from_picks([Pick::hero("npc_dota_hero_lina", "weapon", "2"), Pick::world("courier", "9"), Pick::hero("npc_dota_hero_axe", "weapon", "1")]);

        let first = refresh_cache(None, &catalog, &presets, &loadout, &[]);
        let second = refresh_cache(Some(Arc::clone(&first)), &catalog, &presets, &loadout, &[]);
        assert!(Arc::ptr_eq(&first, &second), "unchanged state reuses the entire cache");
        assert_eq!(first.groups.iter().map(|(owner, _)| *owner).collect::<Vec<_>>(), [None, Some(0), Some(1)], "world first, then hero grid order");
        assert_eq!(first.preset_worn, [false]);

        loadout.clear(Some("npc_dota_hero_lina"), "weapon");
        let third = refresh_cache(Some(Arc::clone(&first)), &catalog, &presets, &loadout, &[]);
        assert!(!Arc::ptr_eq(&first, &third));
        assert!(Arc::ptr_eq(&first.settled, &third.settled), "loadout edit reuses settled presets");
        assert_eq!(third.preset_worn, [true]);
        assert_eq!(third.groups.iter().map(|(owner, _)| *owner).collect::<Vec<_>>(), [None, Some(0)]);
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
        assert_eq!(view.target_row, Row::Sets);

        let default_style = Pick::hero("npc_dota_hero_axe", HERO_EFFECT_SLOT, "15");
        let view_def = pick_display(&catalog, Some(&catalog.heroes[0]), &default_style);
        assert_eq!(view_def.value, "Ethereal Flame");
        assert_eq!(view_def.color_dot, Some([255, 120, 50]));

        let plain = Pick::hero("npc_dota_hero_axe", HERO_EFFECT_SLOT, "826");
        let view_plain = pick_display(&catalog, Some(&catalog.heroes[0]), &plain);
        assert_eq!(view_plain.value, "Frostbloom");
        assert_eq!(view_plain.color_dot, None);
        assert_eq!(view_plain.target_row, Row::Sets);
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
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out_frame = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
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
            });
            out_frame.textures_delta.clear();
        }
    }
}
