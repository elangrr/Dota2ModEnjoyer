mod preview;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use dme_core::apply::{EffectsFor, HERO_EFFECT_SLOT, Pick};
use dme_core::catalog::{Effect, Entry, Gap, Group, Hero, Rarity, Set, Slot, StyleEntry};
use dme_core::loadout::Loadout;
use dme_core::trails;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::heroes::fits_either;
use super::rarity::RarityMask;
use super::tiles::{self, Detail, Look, Tile, WHOLE, fit};
use super::{dim, effect_search_id, fits, question_mark, rarity, title_bar, widgets};
#[cfg(test)]
use super::search_id;
use crate::pictures::Pictures;
use crate::theme;

const LIST_WIDTH: f32 = 288.0;
pub(super) const ROW_HEIGHT: f32 = 60.0;
const ITEM_LOOK: Look = Look { picture: vec2(150.0, 100.0), name_lines: 2, note: false, name_over: false };
const SET_LOOK: Look = Look { picture: vec2(110.0, 167.0), name_lines: 3, note: true, name_over: false };

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Sets,
    Slot(String),
}

#[derive(Clone, Debug)]
pub struct GlobalTrail<'a> {
    pub name: Option<Cow<'a, str>>,
    pub color: Option<[u8; 3]>,
}

#[derive(Default)]
pub struct Answer {
    pub changed: bool,
    pub open: Option<super::Open>,
}

pub struct Page<'a> {
    pub hero: Option<&'a Hero>,
    pub slots: &'a [Slot],
    pub loadout: &'a mut Loadout,
    pub pictures: &'a mut Pictures,
    pub row: &'a mut Row,
    pub search: &'a mut String,
    pub rarities: &'a [Rarity],
    pub asked: &'a mut BTreeSet<usize>,
    pub english: &'a std::collections::HashMap<String, String>,
    pub global_trail: Option<GlobalTrail<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotMetaKey {
    hero_ptr: usize,
    slots_ptr: usize,
    slots_len: usize,
    english_ptr: usize,
    english_len: usize,
    row: Row,
    items_len: usize,
    lang: &'static str,
}

#[derive(Debug)]
struct SlotMeta {
    key: SlotMetaKey,
    present: RarityMask,
    set_has_gaps: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChoiceCacheKey {
    meta: SlotMetaKey,
    search: String,
    asked: RarityMask,
}

#[derive(Debug)]
struct ChoiceCache {
    key: ChoiceCacheKey,
    meta: Arc<SlotMeta>,
    shown: Vec<usize>,
    any_named: bool,
    default_first: bool,
}

fn choice_cache_id() -> egui::Id {
    egui::Id::unique("loadout choice cache")
}

pub fn show(ui: &mut Ui, mut page: Page<'_>) -> Answer {
    page.open_a_row_that_exists();
    let list_width = (ui.available_width() * 0.325).clamp(210.0, LIST_WIDTH);
    let mut answer = Answer::default();
    egui::Panel::left("slots")
        .exact_size(list_width)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 14, top: 0, bottom: 0 }))
        .show(ui, |ui| answer.changed |= page.list(ui));
    egui::CentralPanel::no_frame().show(ui, |ui| {
        let right = page.choices(ui);
        answer.changed |= right.changed;
        answer.open = right.open;
    });
    answer.changed |= preview::show_modal(ui, &mut page);
    answer
}

fn slot_title_bar(ui: &mut Ui, title: &str, note: Option<&str>, search: &mut String, hint: &str) {
    const SEARCH_MIN_INLINE: f32 = 160.0;
    let avail = ui.available_width().max(0.0);
    let title_w = ui.painter().layout_no_wrap(title.to_string(), theme::heavy(22.0), theme::text()).size().x;
    let note_w = if note.is_some() { 28.0 } else { 0.0 };
    let rem = avail - title_w - note_w - 16.0;
    if rem >= SEARCH_MIN_INLINE {
        title_bar(ui, title, note, Some((search, hint)), |ui| ui.set_max_width(rem));
    } else {
        ui.horizontal(|ui| {
            let max_title_w = (avail - note_w - 8.0).max(80.0);
            if title_w <= max_title_w {
                ui.label(theme::title(title, 22.0));
            } else {
                let galley = widgets::ellipsized_galley(ui.painter(), title, theme::heavy(22.0), theme::text(), max_title_w, 1);
                let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
                if ui.is_rect_visible(rect) {
                    ui.painter().galley(rect.min, galley, theme::text());
                }
                response.on_hover_text(title);
            }
            if let Some(note) = note {
                question_mark(ui, note);
            }
        });
        ui.add_space(4.0);
        let search_w = (avail - 14.0).clamp(180.0, 260.0);
        super::search_field(ui, super::search_id(), search, hint, search_w);
        ui.add_space(4.0);
    }
}

impl<'a> Page<'a> {
    fn hero_id(&self) -> Option<&'a str> {
        self.hero.map(|hero| hero.id.as_str())
    }

    fn open_a_row_that_exists(&mut self) {
        let has_sets = self.hero.is_some_and(|hero| !hero.sets.is_empty());
        let exists = match &*self.row {
            Row::Sets => has_sets,
            Row::Slot(id) => self.slots.iter().any(|slot| slot.id == *id),
        };
        if !exists {
            let first_slot = self.slots.first().map(|slot| Row::Slot(slot.id.clone()));
            *self.row = if has_sets { Row::Sets } else { first_slot.unwrap_or(Row::Sets) };
        }
    }

    fn list(&mut self, ui: &mut Ui) -> bool {
        let hero_id = self.hero_id();
        let mut changed = false;
        egui::ScrollArea::vertical().id_salt("slot list").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;

            if let Some(hero) = self.hero.filter(|hero| !hero.sets.is_empty()) {
                let any_item = self.loadout.of(hero_id).any(|pick| !pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT));
                let hero_fx_pair = self.loadout.hero_effect_with_style(&hero.id);
                let hero_fx = hero_fx_pair.and_then(|(id, style)| {
                    hero_effects_pool(self.slots).iter().find(|effect| effect.id == id).map(|effect| (effect, style))
                });
                let any = any_item || hero_fx_pair.is_some();
                let worn = any_item.then(|| worn_set(hero, self.loadout)).flatten();
                let look = RowLook {
                    label: tr!(WholeSet),
                    picked: any,
                    picture: worn.and_then(|set| set.picture.as_deref()).or(hero.picture.as_deref()),
                    band: worn.and_then(|set| rarity::color(self.rarities, set.rarity)),
                    open: *self.row == Row::Sets,
                    in_picks: false,
                    clear_hint: tr!(BackToDefaultLook),
                    has_warning: worn.is_some_and(|set| set_has_gaps(set, self.slots)),
                    color_dot: hero_fx.and_then(|(effect, style)| effect_color(effect, style)),
                };
                let slots = self.slots;
                let answer = row_with_effect(
                    ui,
                    self.pictures,
                    &look,
                    hero_fx_pair.is_some(),
                    || {
                        let base = match worn {
                            Some(set) => set.name.as_str(),
                            None if any_item => tr!(MixedPieces),
                            None => tr!(DefaultLook),
                        };
                        match hero_fx {
                            Some((effect, style)) => Cow::Owned(tr!(WithEffect, item = base, effect = effect_in_words(effect, style))),
                            None => Cow::Borrowed(base),
                        }
                    },
                    || worn.and_then(|set| set_gaps_note(set, slots)),
                );
                if answer.cleared {
                    self.loadout.clear_owner(hero_id);
                    changed = true;
                }
                if answer.clicked {
                    *self.row = Row::Sets;
                    self.search.clear();
                }
            }

            let on_a_hero = self.hero.is_some();
            let mut group: Option<Group> = None;
            for slot in self.slots {
                if Some(slot.group()) != group {
                    group = Some(slot.group());
                    caption(ui, group_name(slot.group(), on_a_hero));
                }
                let pick = self.loadout.get(hero_id, &slot.id);
                let picked = pick.and_then(|pick| Some((pick, slot.entry(&pick.item)?)));
                let picture = match picked {
                    Some((pick, entry)) => entry.in_style(pick.style).1,
                    None => slot.default.picture.as_deref(),
                };
                let color_dot = picked
                    .filter(|_| slot.is_for_trails())
                    .and_then(|(pick, entry)| trail_color(entry, pick.style));
                let loose = has_loose_persona_pieces(self.loadout, hero_id, slot);
                let look = RowLook {
                    label: &slot.name,
                    picked: picked.is_some() || loose,
                    picture,
                    band: picked.and_then(|(_, entry)| rarity::color(self.rarities, entry.rarity)),
                    open: matches!(&*self.row, Row::Slot(id) if *id == slot.id),
                    in_picks: false,
                    clear_hint: tr!(BackToDefault),
                    has_warning: picked.is_some_and(|(_, entry)| !entry.gaps.is_empty()),
                    color_dot,
                };
                let answer = row_with_effect(
                    ui,
                    self.pictures,
                    &look,
                    picked.is_some_and(|(pick, _)| pick.effective_effect().is_some()),
                    || match picked {
                        Some((pick, entry)) => in_words(slot, pick, entry).0,
                        None if loose => Cow::Borrowed(tr!(MixedPieces)),
                        None => Cow::Borrowed(tr!(Default)),
                    },
                    || picked.and_then(|(_, entry)| gaps_note(&entry.gaps)),
                );
                if answer.cleared {
                    self.loadout.take_off(hero_id, &slot.id);
                    changed = true;
                }
                if answer.clicked {
                    *self.row = Row::Slot(slot.id.clone());
                    self.search.clear();
                }
            }
        });
        changed
    }

    fn choices(&mut self, ui: &mut Ui) -> Answer {
        match self.row.clone() {
            Row::Sets => self.hero.map_or_else(Answer::default, |hero| self.sets(ui, hero)),
            Row::Slot(id) => Answer {
                changed: self.slots.iter().find(|slot| slot.id == id).is_some_and(|slot| self.items(ui, slot)),
                open: None,
            },
        }
    }

    fn meta_matches(&self, meta: &SlotMetaKey, items_len: usize) -> bool {
        meta.hero_ptr == self.hero.map_or(0, |h| h as *const Hero as usize)
            && meta.slots_ptr == self.slots.as_ptr() as usize
            && meta.slots_len == self.slots.len()
            && meta.english_ptr == self.english as *const _ as usize
            && meta.english_len == self.english.len()
            && meta.items_len == items_len
            && meta.lang == crate::lang::current().code
            && meta.row == *self.row
    }

    fn meta_key(&self, items_len: usize) -> SlotMetaKey {
        SlotMetaKey {
            hero_ptr: self.hero.map_or(0, |h| h as *const Hero as usize),
            slots_ptr: self.slots.as_ptr() as usize,
            slots_len: self.slots.len(),
            english_ptr: self.english as *const _ as usize,
            english_len: self.english.len(),
            row: self.row.clone(),
            items_len,
            lang: crate::lang::current().code,
        }
    }

    fn slot_meta<T>(
        &self,
        existing: Option<&Arc<ChoiceCache>>,
        all: &[T],
        rarity_of: impl Fn(&T) -> Option<usize>,
        sets: Option<&[Set]>,
    ) -> Arc<SlotMeta> {
        if let Some(cache) = existing
            && self.meta_matches(&cache.meta.key, all.len())
        {
            return Arc::clone(&cache.meta);
        }
        let present: RarityMask = all.iter().filter_map(rarity_of).collect();
        let set_has_gaps = sets.map_or_else(Vec::new, |sets| sets.iter().map(|set| set_has_gaps(set, self.slots)).collect());
        Arc::new(SlotMeta { key: self.meta_key(all.len()), present, set_has_gaps })
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_choices<T>(
        &self,
        ui: &mut Ui,
        existing: Option<Arc<ChoiceCache>>,
        meta: Arc<SlotMeta>,
        all: &[T],
        key_name: impl Fn(&T) -> (&str, &str),
        rarity_of: impl Fn(&T) -> Option<usize>,
        no_named: &str,
        no_rarity: &str,
    ) -> Option<Arc<ChoiceCache>> {
        let asked_mask: RarityMask = self.asked.iter().copied().collect();
        let cache = match existing {
            Some(cached) if cached.key.meta == meta.key && cached.key.search == *self.search && cached.key.asked == asked_mask => cached,
            _ => {
                let wanted = self.search.trim().to_lowercase();
                let default_first = wanted.is_empty();
                let mut any_named = false;
                let mut shown = Vec::new();
                for (index, item) in all.iter().enumerate() {
                    let (key, name) = key_name(item);
                    if fits_either(self.english, key, name, &wanted) {
                        any_named = true;
                        if rarity::wanted_mask(&asked_mask, rarity_of(item)) {
                            shown.push(index);
                        }
                    }
                }
                let built = Arc::new(ChoiceCache {
                    key: ChoiceCacheKey { meta: meta.key.clone(), search: self.search.clone(), asked: asked_mask },
                    meta,
                    shown,
                    any_named,
                    default_first,
                });
                ui.data_mut(|data| data.insert_temp(choice_cache_id(), Arc::clone(&built)));
                built
            }
        };
        if cache.shown.is_empty() {
            ui.label(dim(if !cache.any_named { no_named } else { no_rarity }));
            if !cache.default_first {
                return None;
            }
        }
        Some(cache)
    }

    fn sets(&mut self, ui: &mut Ui, hero: &Hero) -> Answer {
        let hero_fx_pool = hero_effects_pool(self.slots);
        let browsing = !hero_fx_pool.is_empty() && browsing_effects(ui, &hero.id, "sets");
        let existing = ui.data(|data| data.get_temp::<Arc<ChoiceCache>>(choice_cache_id()));
        let meta = self.slot_meta(existing.as_ref(), &hero.sets, |s| s.rarity, Some(&hero.sets));
        if !browsing {
            slot_title_bar(ui, tr!(WholeSets), None, self.search, tr!(FindSetHint));
            rarity::chips(ui, self.rarities, &meta.present, self.asked);
        }

        let hero_id = Some(hero.id.as_str());
        let mut answer = Answer::default();

        if !browsing && let Some(worn) = worn_set(hero, self.loadout)
            && let Some(plan) = set_style_plan(worn, self.slots, self.loadout, hero_id)
            && let Some(target) = style_selector_card(
                ui,
                self.pictures,
                ("set", hero.id.as_str(), worn.key.as_str()),
                StyleKind::Set,
                &plan.choices,
                plan.active,
            )
        {
            answer.changed |= apply_set_style(worn, self.slots, self.loadout, hero_id, target);
        }

        let mut to_the_trails = false;
        if !hero_fx_pool.is_empty() {
            let active_fx = self.loadout.hero_effect_with_style(&hero.id);
            let card_action = special_effect_card(
                ui,
                &hero.id,
                "sets",
                hero_fx_pool,
                active_fx,
                true,
                true,
                Some(tr!(WholeSetEffectHint)),
                self.global_trail.as_ref(),
            );
            if let Some(next_fx) = card_action.next {
                match next_fx {
                    Some((id, style)) => self.loadout.set_hero_effect_with_style(&hero.id, Some(id), style),
                    None => self.loadout.set_hero_effect_with_style(&hero.id, None, 0),
                }
                answer.changed = true;
            }
            to_the_trails = card_action.open_global_trail;
            if card_action.browsing && !to_the_trails {
                return answer;
            }
        } else if let Some(trail) = &self.global_trail {
            let max_w = ui.available_width().max(0.0);
            to_the_trails = global_trail_shortcut_pill(ui, trail, max_w).clicked();
            ui.add_space(6.0);
        }
        if to_the_trails {
            answer.open = Some(super::Open { hero: None, row: Row::Slot(trails::SLOT.to_string()), search: String::new() });
        }

        let Some(cache) = self.cached_choices(ui, existing, meta, &hero.sets, |s| (&s.key, &s.name), |s| s.rarity, tr!(NoSetNamed), tr!(NoSetOfRarity)) else {
            return answer;
        };
        let default_first = cache.default_first;

        let bare = !self.loadout.of(hero_id).any(|pick| !pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT));
        let look = if ui.available_height() < 350.0 {
            Look { picture: vec2(110.0, 112.0), name_lines: 2, ..SET_LOOK }
        } else {
            SET_LOOK
        };
        tiles::grid(ui, ("sets", &hero.id), cache.shown.len() + usize::from(default_first), look, |ui, index, look| {
            if default_first && index == 0 {
                let tile = Tile { picture: hero.picture.as_deref(), name: tr!(DefaultLook), note: None, badge: None, band: None, picked: bare, faint: true, mark: None };
                if tiles::tile(ui, self.pictures, look, &tile).clicked() && !bare {
                    reset_to_default_look(self.loadout, &hero.id);
                    answer.changed = true;
                }
                return;
            }
            let set_index = cache.shown[index - usize::from(default_first)];
            let set = &hero.sets[set_index];
            let worn = self.loadout.wears(&set.pieces);
            let note = tr!(Pieces, count = set.pieces.len());
            let tile = Tile {
                picture: set.picture.as_deref(),
                name: &set.name,
                note: Some(&note),
                badge: None,
                band: rarity::color(self.rarities, set.rarity),
                picked: worn,
                faint: false,
                mark: None,
            };
            let has_gaps = cache.meta.set_has_gaps.get(set_index).copied().unwrap_or(false);
            let response = tiles::tile_with(ui, self.pictures, look, &tile, has_gaps, || Detail {
                rarity: rarity::named(self.rarities, set.rarity),
                looks: Vec::new(),
                facts: pieces_of(set, self.slots),
                warning: has_gaps.then(|| set_gaps_note(set, self.slots)).flatten(),
            });
            let inspected = preview::tile_inspect_button(ui, &response, look);
            if inspected || response.secondary_clicked() {
                preview::open_set(ui.ctx(), hero, self.slots, self.loadout, set);
            } else if response.clicked() && !worn {
                self.loadout.put_set(&set.pieces, hero.sets.iter().map(|set| set.pieces.as_slice()));
                for piece in &set.pieces {
                    clear_other_personas(self.loadout, piece, self.slots);
                    equip_persona_for(self.loadout, &hero.id, &piece.slot, self.slots);
                    if let Some(slot) = self.slots.iter().find(|slot| slot.id == piece.slot) {
                        make_way(self.loadout, slot);
                    }
                }
                answer.changed = true;
            }
        });
        answer
    }

    fn items(&mut self, ui: &mut Ui, slot: &Slot) -> bool {
        let hero_id = self.hero_id();
        let mut changed = false;
        let current = self.loadout.get(hero_id, &slot.id).cloned();
        let current_entry = current.as_ref().and_then(|pick| slot.entry(&pick.item));
        let preview = slot.is_preview_only();
        let in_the_open = preview || dme_core::items::supplementary(hero_id, &slot.id)
            || slot.id == dme_core::apply::PERSONA_SELECTOR || !slot.shared_with.is_empty();
        let note = match () {
            () if preview && hero_id.is_some() => Some(tr!(PreviewMissing).to_string()),
            () if preview => Some(tr!(PreviewAccount).to_string()),
            () if slot.is_for_effects() => Some(effects_note(current_entry)),
            () if !slot.shared_with.is_empty() && note_of(slot).is_none() => Some(shared_note(slot)),
            () => note_of(slot).map(str::to_string),
        };
        let browsing = current_entry.is_some() && !slot.effects.is_empty() && browsing_effects(ui, hero_id.unwrap_or("world"), &slot.id);
        if !browsing {
            slot_title_bar(ui, &slot.name, note.as_deref().filter(|_| !in_the_open), self.search, tr!(SearchHint));
        }
        if let Some(note) = note.filter(|_| in_the_open) {
            ui.label(dim(note));
            ui.add_space(6.0);
        }
        let for_heroes = self.hero.is_none() && (slot.is_for_an_event() || slot.is_for_an_emblem()
            || slot.is_for_trails() || matches!(slot.id.as_str(), "head_effect" | "death_effect"));
        if for_heroes && let Some(entry) = current_entry {
            ui.label(RichText::new(&entry.name).strong().color(theme::accent_text()));
        }
        if for_heroes && let Some(why) = reaching_nobody(self.loadout) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(why).color(theme::warn()).size(theme::SMALL));
                let every = ui.button(tr!(GiveEveryHero)).on_hover_text(tr!(GiveEveryHeroHint));
                if every.clicked() {
                    self.loadout.set_effects_for(EffectsFor::Every);
                    changed = true;
                }
            });
            ui.add_space(6.0);
        }
        let existing = ui.data(|data| data.get_temp::<Arc<ChoiceCache>>(choice_cache_id()));
        let meta = self.slot_meta(existing.as_ref(), &slot.items, |e| e.rarity, None);
        if !browsing {
            rarity::chips(ui, self.rarities, &meta.present, self.asked);
        }

        if let (Some(pick), Some(entry)) = (&current, current_entry) {
            if !browsing && !entry.styles.is_empty() {
                let chosen = if is_color_styles(&entry.styles) {
                    let swatches: Vec<ColorSwatch<'_>> = entry
                        .styles
                        .iter()
                        .filter_map(|style| {
                            Some(ColorSwatch {
                                index: style.index,
                                name: Cow::Borrowed(style.name.as_str()),
                                rgb: style.color?,
                                is_default: style.index == 0,
                            })
                        })
                        .collect();
                    prismatic_color_card(ui, ("slot_color", hero_id.unwrap_or("world"), slot.id.as_str(), entry.id.as_str()), &swatches, pick.style)
                } else {
                    let choices: Vec<StyleChoice<'_>> = entry
                        .styles
                        .iter()
                        .map(|style| StyleChoice {
                            index: style.index,
                            name: Cow::Borrowed(style.name.as_str()),
                            picture: style.picture.as_deref().or(entry.picture.as_deref()),
                        })
                        .collect();
                    let kind = if slot.is_for_an_event() { StyleKind::Event } else { StyleKind::Item };
                    style_selector_card(
                        ui,
                        self.pictures,
                        ("slot", hero_id.unwrap_or("world"), slot.id.as_str(), entry.id.as_str()),
                        kind,
                        &choices,
                        Some(pick.style),
                    )
                };
                if let Some(style) = chosen {
                    self.loadout.set(pick.clone().styled(style));
                    changed = true;
                }
            }
            if !slot.effects.is_empty() {
                let card_action = special_effect_card(
                    ui,
                    hero_id.unwrap_or("world"),
                    &slot.id,
                    &slot.effects,
                    pick.effective_effect().filter(|&id| slot.effect(id).is_some()).map(|id| (id, 0)),
                    self.hero.is_some(),
                    false,
                    None,
                    None,
                );
                if let Some(next_fx) = card_action.next {
                    let choice = next_fx.map(|(id, _)| id).or_else(|| pick.default_courier_effect().map(|_| 0));
                    self.loadout.set(pick.clone().with_effect(choice));
                    changed = true;
                }
                if card_action.browsing {
                    return changed;
                }
            }
            if let Some(warning) = gaps_note(&entry.gaps) {
                ui.label(RichText::new(warning).color(theme::warn()).size(theme::SMALL));
                ui.add_space(4.0);
            }
        }

        let Some(cache) = self.cached_choices(ui, existing, meta, &slot.items, |e| (&e.id, &e.name), |e| e.rarity, tr!(NothingNamed), tr!(NothingOfRarity)) else {
            return changed;
        };
        let default_first = cache.default_first && !preview;
        let at_default = current.is_none() && !has_loose_persona_pieces(self.loadout, hero_id, slot);

        tiles::grid(ui, ("items", hero_id, &slot.id), cache.shown.len() + usize::from(default_first), ITEM_LOOK, |ui, index, look| {
            if default_first && index == 0 {
                let tile = Tile { picture: slot.default.picture.as_deref(), name: tr!(Default), note: None, badge: None, band: None, picked: at_default, faint: true, mark: None };
                if tiles::tile(ui, self.pictures, look, &tile).clicked() && !at_default {
                    self.loadout.take_off(hero_id, &slot.id);
                    changed = true;
                }
                return;
            }
            let entry = &slot.items[cache.shown[index - usize::from(default_first)]];
            let picked = current.as_ref().filter(|pick| pick.item == entry.id);
            let picture = match picked {
                Some(pick) => entry.in_style(pick.style).1,
                None => entry.picture.as_deref(),
            };
            let colorable_trail = slot.is_for_trails() && is_color_styles(&entry.styles);
            let badge = if colorable_trail {
                match picked.filter(|pick| pick.style > 0) {
                    Some(pick) => entry.in_style(pick.style).0.map(str::to_string),
                    None => Some(tr!(ColorsCount, count = entry.styles.len().saturating_sub(1))),
                }
            } else {
                styles_note(entry.styles.len(), slot.is_for_an_event())
            };
            let mark = colorable_trail
                .then(|| {
                    picked
                        .and_then(|pick| trail_color(entry, pick.style))
                        .or_else(|| entry.styles.first().and_then(|style| style.color))
                })
                .flatten()
                .map(rgb_color);
            let tile = Tile {
                picture,
                name: &entry.name,
                note: None,
                badge: badge.as_deref(),
                band: rarity::color(self.rarities, entry.rarity),
                picked: picked.is_some(),
                faint: false,
                mark,
            };
            let response = tiles::tile_with(ui, self.pictures, look, &tile, !entry.gaps.is_empty(), || {
                if colorable_trail {
                    let active_label = match picked {
                        Some(pick) => entry
                            .in_style(pick.style)
                            .0
                            .map(str::to_string)
                            .unwrap_or_else(|| tr!(TrailDefaultColor).to_string()),
                        None => tr!(ColorsCount, count = entry.styles.len().saturating_sub(1)),
                    };
                    Detail {
                        rarity: rarity::named(self.rarities, entry.rarity),
                        looks: Vec::new(),
                        facts: vec![format!("{}: {active_label}", tr!(PrismaticColor))],
                        warning: gaps_note(&entry.gaps),
                    }
                } else {
                    Detail {
                        rarity: rarity::named(self.rarities, entry.rarity),
                        looks: entry.styles.iter().map(|style| (style.name.as_str(), style.picture.as_deref().or(entry.picture.as_deref()))).collect(),
                        facts: Vec::new(),
                        warning: gaps_note(&entry.gaps),
                    }
                }
            });
            let inspected = preview::tile_inspect_button(ui, &response, look);
            if inspected || response.secondary_clicked() || (preview && response.clicked()) {
                preview::open_item(ui.ctx(), self.hero, slot, self.loadout, entry);
            } else if !preview && response.clicked() && picked.is_none() {
                let pick = pick_of(hero_id, slot, entry, current.as_ref());
                clear_other_personas(self.loadout, &pick, self.slots);
                if let Some(hero) = hero_id {
                    equip_persona_for(self.loadout, hero, &slot.id, self.slots);
                }
                self.loadout.set(pick);
                make_way(self.loadout, slot);
                changed = true;
            }
        });
        changed
    }
}

pub(crate) fn in_words<'a>(slot: &'a Slot, pick: &Pick, entry: &'a Entry) -> (Cow<'a, str>, Option<&'a str>) {
    let (style, picture) = entry.in_style(pick.style);
    let mut value = match style.filter(|_| pick.style > 0) {
        Some(style) => Cow::Owned(tr!(InStyle, item = entry.name, style)),
        None => Cow::Borrowed(entry.name.as_str()),
    };
    if let Some(effect) = pick.effective_effect().and_then(|id| slot.effect(id)) {
        value = Cow::Owned(tr!(WithEffect, item = value, effect = effect.name));
    }
    (value, picture)
}

pub(super) fn effect_in_words(effect: &Effect, style: u32) -> Cow<'_, str> {
    if effect.colorable
        && style > 0
        && let Some(color) = trails::prismatic_color(style)
    {
        return Cow::Owned(tr!(InStyle, item = effect.name, style = crate::lang::words::prismatic_color(color)));
    }
    Cow::Borrowed(effect.name.as_str())
}

pub(super) fn effect_color(effect: &Effect, style: u32) -> Option<[u8; 3]> {
    if !effect.colorable {
        return None;
    }
    if style > 0 {
        trails::prismatic_color(style).map(|color| color.rgb)
    } else {
        effect.default_color
    }
}

pub(crate) fn trail_color(entry: &Entry, style: u32) -> Option<[u8; 3]> {
    entry.styles.iter().find(|s| s.index == style).and_then(|s| s.color)
}

fn is_color_styles(styles: &[StyleEntry]) -> bool {
    styles.len() > 1 && styles.iter().all(|style| style.color.is_some())
}

fn rgb_color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

fn perceived_luma(rgb: [u8; 3]) -> u32 {
    (u32::from(rgb[0]) * 299 + u32::from(rgb[1]) * 587 + u32::from(rgb[2]) * 114) / 1000
}

fn paint_color_dot(painter: &egui::Painter, center: Pos2, radius: f32, rgb: [u8; 3]) {
    painter.circle_filled(center, radius, rgb_color(rgb));
    let rim = if theme::is_day() { Color32::from_black_alpha(70) } else { Color32::from_white_alpha(65) };
    painter.circle_stroke(center, radius, Stroke::new(1.0, rim));
}

fn pieces_of(set: &Set, slots: &[Slot]) -> Vec<String> {
    let piece = |pick: &Pick| {
        let slot = slots.iter().find(|slot| slot.id == pick.slot)?;
        Some(tr!(Piece, slot = slot.name, item = slot.entry(&pick.item)?.name))
    };
    set.pieces.iter().filter_map(piece).collect()
}

fn reset_to_default_look(loadout: &mut Loadout, hero_id: &str) {
    let keep_fx = loadout.hero_effect_with_style(hero_id);
    loadout.clear_owner(Some(hero_id));
    if let Some((fx, style)) = keep_fx {
        loadout.set_hero_effect_with_style(hero_id, Some(fx), style);
    }
}

pub(crate) fn make_way(loadout: &mut Loadout, slot: &Slot) {
    for other in &slot.shared_with {
        loadout.clear(Some(&other.id), &slot.id);
    }
}

pub(crate) fn clear_other_personas(loadout: &mut Loadout, pick: &Pick, slots: &[Slot]) {
    let Some(hero) = pick.hero.as_deref() else { return };
    let number_of = |pick: &Pick| match pick.slot.eq_ignore_ascii_case(dme_core::apply::PERSONA_SELECTOR) {
        true => slots.iter().find(|slot| slot.id.eq_ignore_ascii_case(&pick.slot))?.entry(&pick.item)?.persona,
        false => dme_core::items::persona_number_of(&pick.slot),
    };
    let Some(number) = number_of(pick) else { return };
    let others: Vec<String> = loadout.of(Some(hero)).filter(|other| number_of(other).is_some_and(|other| other != number)).map(|other| other.slot.clone()).collect();
    for slot in others {
        loadout.clear(Some(hero), &slot);
    }
}

pub(crate) fn equip_persona_for(loadout: &mut Loadout, hero: &str, slot_id: &str, slots: &[Slot]) {
    let Some(number) = dme_core::items::persona_number_of(slot_id) else { return };
    if loadout.get(Some(hero), dme_core::apply::PERSONA_SELECTOR).is_some() {
        return;
    }
    let Some(persona_slot) = slots.iter().find(|s| s.id.eq_ignore_ascii_case(dme_core::apply::PERSONA_SELECTOR)) else { return };
    if let Some(persona) = persona_slot.items.iter().find(|persona| persona.persona == Some(number)) {
        loadout.set(Pick::hero(hero, &persona_slot.id, &persona.id));
    }
}

fn has_loose_persona_pieces(loadout: &Loadout, hero: Option<&str>, slot: &Slot) -> bool {
    slot.id.eq_ignore_ascii_case(dme_core::apply::PERSONA_SELECTOR)
        && loadout.get(hero, &slot.id).is_none()
        && loadout.of(hero).any(|pick| !dme_core::items::persona_of(&pick.slot).is_empty())
}

fn shared_note(slot: &Slot) -> String {
    let names: Vec<&str> = slot.shared_with.iter().map(|other| other.name.as_str()).collect();
    tr!(SharedDefault, heroes = names.join(", "))
}

fn pick_of(hero: Option<&str>, slot: &Slot, entry: &Entry, before: Option<&Pick>) -> Pick {
    let effect = before.and_then(|pick| pick.effect).and_then(|id| slot.effect(id));
    let style = if slot.is_for_trails()
        && let Some(prev) = before
        && prev.style > 0
        && entry.has_style(prev.style)
    {
        prev.style
    } else {
        entry.first_style()
    };
    let pick = match hero {
        Some(hero) => Pick::hero(hero, &slot.id, &entry.id),
        None => Pick::world(&slot.id, &entry.id),
    };
    pick.styled(style).with_effect(effect.map(|effect| effect.id))
}

fn hero_effects_pool(slots: &[Slot]) -> &[Effect] {
    slots.iter().find(|slot| !slot.effects.is_empty()).map_or(&[], |slot| slot.effects.as_ref())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StyleKind {
    Item,
    Event,
    Set,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StyleChoice<'a> {
    index: u32,
    name: Cow<'a, str>,
    picture: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SetStylePlan<'a> {
    choices: Vec<StyleChoice<'a>>,
    active: Option<u32>,
}

fn has_distinct_pictures<'a>(pictures: impl IntoIterator<Item = Option<&'a str>>) -> bool {
    let mut pictures = pictures.into_iter().flatten();
    pictures.next().is_some_and(|first| pictures.any(|picture| picture != first))
}

fn set_style_plan<'a>(set: &'a Set, slots: &'a [Slot], loadout: &Loadout, hero_id: Option<&str>) -> Option<SetStylePlan<'a>> {
    let styled_pieces: Vec<(&Pick, &Entry)> = set
        .pieces
        .iter()
        .filter_map(|piece| {
            let slot = slots.iter().find(|slot| slot.id == piece.slot)?;
            let entry = slot.entry(&piece.item)?;
            (!entry.styles.is_empty()).then_some((piece, entry))
        })
        .collect();
    if styled_pieces.is_empty() {
        return None;
    }

    let pic_source = styled_pieces.iter().map(|(_, entry)| *entry).find(|entry| {
        has_distinct_pictures(entry.styles.iter().map(|style| style.picture.as_deref().or(entry.picture.as_deref())))
    });

    let mut indices: Vec<u32> = Vec::new();
    for (_, entry) in &styled_pieces {
        for style in &entry.styles {
            if !indices.contains(&style.index) {
                indices.push(style.index);
            }
        }
    }
    let choices: Vec<StyleChoice<'a>> = indices
        .into_iter()
        .filter_map(|index| {
            let (first, style) = styled_pieces.iter().find_map(|(_, entry)| {
                entry.styles.iter().find(|style| style.index == index).map(|style| (entry, style))
            })?;
            let picture = pic_source
                .and_then(|entry| {
                    entry.styles.iter().find(|style| style.index == index).and_then(|style| style.picture.as_deref().or(entry.picture.as_deref()))
                })
                .or_else(|| style.picture.as_deref().or(first.picture.as_deref()));
            Some(StyleChoice { index, name: Cow::Borrowed(style.name.as_str()), picture })
        })
        .collect();

    let currents: Vec<(&Entry, u32)> = styled_pieces
        .iter()
        .map(|(piece, entry)| {
            let cur = loadout.get(hero_id, &piece.slot).map_or(entry.first_style(), |pick| pick.style);
            (*entry, cur)
        })
        .collect();
    let mut unique_currents: Vec<u32> = Vec::new();
    for &(_, cur) in &currents {
        if !unique_currents.contains(&cur) {
            unique_currents.push(cur);
        }
    }
    let mut matched: Option<u32> = None;
    for candidate in unique_currents {
        if choices.iter().any(|choice| choice.index == candidate)
            && currents.iter().all(|(entry, cur)| !entry.has_style(candidate) || *cur == candidate)
        {
            if matched.is_some() {
                matched = None;
                break;
            }
            matched = Some(candidate);
        }
    }

    Some(SetStylePlan { choices, active: matched })
}

fn apply_set_style(set: &Set, slots: &[Slot], loadout: &mut Loadout, hero_id: Option<&str>, target_style: u32) -> bool {
    let mut changed = false;
    for piece in &set.pieces {
        let Some(slot) = slots.iter().find(|slot| slot.id == piece.slot) else { continue };
        let Some(entry) = slot.entry(&piece.item) else { continue };
        if entry.styles.is_empty() || !entry.has_style(target_style) {
            continue;
        }
        if let Some(current) = loadout.get(hero_id, &piece.slot).cloned()
            && current.style != target_style
        {
            loadout.set(current.styled(target_style));
            changed = true;
        }
    }
    changed
}

fn step_style_index(choices: &[StyleChoice<'_>], active: Option<u32>, delta: isize) -> Option<u32> {
    if choices.is_empty() {
        return None;
    }
    let next_pos = match active.and_then(|idx| choices.iter().position(|choice| choice.index == idx)) {
        Some(pos) => (pos as isize + delta).rem_euclid(choices.len() as isize) as usize,
        None if delta < 0 => choices.len() - 1,
        None => 0,
    };
    Some(choices[next_pos].index)
}

fn paint_sparkle(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let waist = (radius * 0.30).max(0.8);
    let vertical = vec![
        center + vec2(0.0, -radius),
        center + vec2(waist, 0.0),
        center + vec2(0.0, radius),
        center + vec2(-waist, 0.0),
    ];
    let horizontal = vec![
        center + vec2(-radius, 0.0),
        center + vec2(0.0, -waist),
        center + vec2(radius, 0.0),
        center + vec2(0.0, waist),
    ];
    painter.add(Shape::convex_polygon(vertical, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(horizontal, color, Stroke::NONE));
}

fn paint_effect_badge(painter: &egui::Painter, thumb: Rect) {
    let at = pos2(thumb.right() - 10.0, thumb.bottom() - 10.0);
    painter.circle_filled(at, 7.5, Color32::from_black_alpha(205));
    paint_sparkle(painter, at, 5.2, theme::accent());
}

fn paint_h_chevron(painter: &egui::Painter, center: Pos2, dir: f32, half: f32, color: Color32) {
    let stroke = Stroke::new(1.7, color);
    let points = vec![
        center + vec2(-dir * half * 0.55, -half),
        center + vec2(dir * half * 0.55, 0.0),
        center + vec2(-dir * half * 0.55, half),
    ];
    painter.add(Shape::line(points, stroke));
}

fn paint_v_triangle(painter: &egui::Painter, center: Pos2, up: bool, color: Color32) {
    let points = if up {
        vec![center + vec2(-4.0, 2.2), center + vec2(4.0, 2.2), center + vec2(0.0, -2.8)]
    } else {
        vec![center + vec2(-4.0, -2.2), center + vec2(4.0, -2.2), center + vec2(0.0, 2.8)]
    };
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

fn paint_check(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let points = vec![
        center + vec2(-4.2, 0.4),
        center + vec2(-1.2, 3.4),
        center + vec2(4.4, -3.2),
    ];
    painter.add(Shape::line(points, stroke));
}

fn courier_dot_color() -> Color32 {
    if theme::is_day() {
        Color32::from_rgb(0x4a, 0x6b, 0xb8)
    } else {
        Color32::from_rgb(0x7c, 0x9b, 0xe8)
    }
}

fn step_button(ui: &mut Ui, rect: Rect, id: egui::Id, dir: f32, hint: &str) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(6);
        let (fill, border, ink) = if response.hovered() {
            (theme::card_hover(), theme::text_dim(), theme::text())
        } else {
            (theme::panel(), theme::line(), theme::text_dim())
        };
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, border), StrokeKind::Inside);
        paint_h_chevron(painter, rect.center(), dir, 4.2, ink);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked()
}

fn choice_head(ui: &mut Ui, id: egui::Id, label: &str, name: &str, dot: Option<[u8; 3]>, buttons: bool) -> Option<isize> {
    let inner_w = ui.available_width().max(0.0);
    let (least_for_buttons, least_for_name, before_name) = if dot.is_some() { (110.0, 20.0, 13.0 + 10.0) } else { (80.0, 24.0, 8.0) };
    let buttons = buttons && inner_w >= least_for_buttons;
    let high = if buttons || dot.is_none() { 24.0 } else { 20.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(inner_w, high), Sense::hover());
    let mut stepped = None;
    if buttons {
        let next = Rect::from_min_size(pos2(rect.right() - 24.0, rect.top()), vec2(24.0, 24.0));
        let prev = Rect::from_min_size(pos2(next.left() - 28.0, rect.top()), vec2(24.0, 24.0));
        if step_button(ui, prev, id.with("prev"), -1.0, tr!(PrevStyle)) {
            stepped = Some(-1);
        }
        if step_button(ui, next, id.with("next"), 1.0, tr!(NextStyle)) {
            stepped = Some(1);
        }
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let middle = rect.center().y;
        let left_max = (inner_w - if buttons { 24.0 * 2.0 + 4.0 + 8.0 } else { 0.0 }).max(0.0);
        let label = widgets::ellipsized_galley(&painter, label, theme::heavy(theme::SMALL), theme::text(), left_max, 1);
        let label_right = rect.left() + label.size().x;
        painter.galley(pos2(rect.left(), middle - label.size().y / 2.0), label, theme::text());
        let name_left = label_right + before_name;
        let name_room = (rect.left() + left_max - name_left).max(0.0);
        if name_room >= least_for_name {
            if let Some(rgb) = dot {
                paint_color_dot(&painter, pos2(label_right + 13.0, middle), 4.5, rgb);
            }
            let galley = widgets::ellipsized_galley(&painter, name, theme::heavy(theme::SMALL), theme::accent_text(), name_room, 1);
            let (elided, size) = (galley.elided, galley.size());
            painter.galley(pos2(name_left, middle - size.y / 2.0), galley, theme::accent_text());
            if elided {
                let name_rect = Rect::from_min_size(pos2(name_left, rect.top()), vec2(size.x, rect.height()));
                ui.interact(name_rect, id.with("active_name"), Sense::hover()).on_hover_text(name);
            }
        }
    }
    stepped
}

fn style_selector_card(
    ui: &mut Ui,
    pictures: &mut Pictures,
    salt: impl std::hash::Hash + std::fmt::Debug,
    kind: StyleKind,
    choices: &[StyleChoice<'_>],
    active: Option<u32>,
) -> Option<u32> {
    let mut selected: Option<u32> = None;
    let base_id = ui.make_persistent_id(("style_card", &salt));
    let compact = ui.available_height() < 410.0;
    let active_pos = active.and_then(|idx| choices.iter().position(|choice| choice.index == idx));
    let total = choices.len();
    let prefix = match (kind, active_pos) {
        (StyleKind::Item, Some(pos)) => tr!(StyleOf, n = pos + 1, total),
        (StyleKind::Item, None) => tr!(Style).to_string(),
        (StyleKind::Event, Some(pos)) => tr!(LevelOf, n = pos + 1, total),
        (StyleKind::Event, None) => tr!(Level).to_string(),
        (StyleKind::Set, Some(pos)) => tr!(SetStyleOf, n = pos + 1, total),
        (StyleKind::Set, None) => tr!(SetStyleLabel).to_string(),
    };
    let active_name: &str = match active_pos {
        Some(pos) => choices[pos].name.as_ref(),
        None => tr!(MixedStyles),
    };

    egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);

            let mut trigger = None;
            let stepped = if compact {
                let top = ui.next_widget_position();
                let step = ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| choice_head(ui, base_id, &prefix, active_name, None, choices.len() > 1)).inner
                }).inner;
                let rect = Rect::from_min_size(top, vec2((inner_w - 60.0).max(0.0), 24.0));
                let open = ui.interact(rect, base_id.with("choose"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let ink = if open.hovered() { theme::accent_text() } else { theme::text_dim() };
                paint_v_triangle(ui.painter(), rect.left_center() + vec2(6.0, 0.0), false, ink);
                theme::focus_ring(ui, &open, rect);
                open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &prefix));
                trigger = Some(open.on_hover_text(active_name));
                step
            } else {
                choice_head(ui, base_id, &prefix, active_name, None, choices.len() > 1)
            };
            if let Some(delta) = stepped {
                selected = step_style_index(choices, active, delta);
            }

            let visual = has_distinct_pictures(choices.iter().map(|choice| choice.picture));
            let mut strip = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let key = base_id.with(("last_visible", compact));
                let frame = ui.ctx().cumulative_frame_nr();
                let reveal = ui.data_mut(|data| {
                    let last = data.get_temp::<(u64, Option<u32>)>(key);
                    data.insert_temp(key, (frame, active));
                    last.is_none_or(|(when, style)| frame > when + 1 || style != active)
                });
                for (pos, choice) in choices.iter().enumerate() {
                    let chosen = active == Some(choice.index);
                    let response = if visual {
                        style_visual_card(ui, pictures, pos, total, choice, chosen)
                    } else {
                        style_compact_pill(ui, pos, choice, chosen)
                    };
                    theme::focus_ring(ui, &response, response.rect);
                    if response.clicked() && !chosen {
                        selected = Some(choice.index);
                    }
                    if reveal && chosen {
                        response.scroll_to_me(Some(Align::Center));
                    }
                }
            };
            if let Some(trigger) = trigger {
                egui::Popup::from_toggle_button_response(&trigger).show(|ui| {
                    ui.set_width(inner_w.clamp(210.0, 500.0));
                    egui::ScrollArea::vertical().id_salt(("style_menu", &salt)).max_height(188.0).show(ui, |ui| {
                        ui.horizontal_wrapped(&mut strip);
                    });
                });
            } else {
                ui.add_space(3.0);
                egui::ScrollArea::horizontal()
                    .id_salt(("style_strip", &salt))
                    .auto_shrink([false, true])
                    .show(ui, |ui| { ui.horizontal(&mut strip); });
            }
        });
    ui.add_space(6.0);
    selected
}

fn choice_colors(chosen: bool, hovered: bool) -> (Color32, Stroke) {
    if chosen {
        (theme::card_picked(), Stroke::new(2.0, theme::accent()))
    } else if hovered {
        (theme::card_hover(), Stroke::new(1.0, theme::text_dim()))
    } else {
        (theme::panel(), Stroke::new(1.0, theme::line()))
    }
}

fn style_visual_card(ui: &mut Ui, pictures: &mut Pictures, pos: usize, total: usize, choice: &StyleChoice<'_>, chosen: bool) -> egui::Response {
    const CARD_H: f32 = 48.0;
    const THUMB: Vec2 = vec2(48.0, 32.0);
    const PREVIEW: Vec2 = vec2(144.0, 96.0);
    let name_font = if chosen { theme::heavy(theme::SMALL + 0.5) } else { FontId::proportional(theme::SMALL + 0.5) };
    let name_w = ui.painter().layout_no_wrap(choice.name.to_string(), name_font.clone(), theme::text()).size().x;
    let width = (6.0 + THUMB.x + 8.0 + name_w + 10.0).clamp(120.0, 185.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, CARD_H), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let round = CornerRadius::same(8);
        let (fill, stroke) = choice_colors(chosen, response.hovered());
        painter.rect_filled(rect, round, fill);

        let thumb = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - THUMB.y / 2.0), THUMB);
        tiles::paint_well(&painter, thumb, 4, choice.picture.is_some());
        if let Some((texture, size)) = choice.picture.and_then(|path| pictures.get(path)) {
            painter.image(texture, fit(size, thumb), WHOLE, Color32::WHITE);
        }

        let text_left = thumb.right() + 8.0;
        let text_room = (rect.right() - text_left - 8.0).max(0.0);
        let idx_color = if chosen { theme::accent_text() } else { theme::text_dim() };
        let idx_galley = painter.layout_no_wrap(format!("#{}", pos + 1), FontId::proportional(11.0), idx_color);
        let name_color = if chosen { theme::accent_text() } else { theme::text() };
        let name_galley = widgets::ellipsized_galley(&painter, choice.name.as_ref(), name_font, name_color, text_room, 1);
        let total_h = idx_galley.size().y + 1.0 + name_galley.size().y;
        let top = rect.center().y - total_h / 2.0;
        let idx_h = idx_galley.size().y;
        painter.galley(pos2(text_left, top), idx_galley, idx_color);
        painter.galley(pos2(text_left, top + idx_h + 1.0), name_galley, name_color);

        painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
    }
    let pic = choice.picture;
    let name = choice.name.as_ref();
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| {
        ui.set_max_width(PREVIEW.x + 12.0);
        let (room, _) = ui.allocate_exact_size(PREVIEW, Sense::hover());
        tiles::paint_well(ui.painter(), room, 6, pic.is_some());
        if let Some((texture, size)) = pic.and_then(|path| pictures.get(path)) {
            ui.painter().image(texture, fit(size, room), WHOLE, Color32::WHITE);
        }
        ui.add_space(4.0);
        ui.label(theme::title(name, 14.0));
        ui.label(dim(format!("#{} / {total}", pos + 1)).small());
    })
}

fn style_compact_pill(ui: &mut Ui, pos: usize, choice: &StyleChoice<'_>, chosen: bool) -> egui::Response {
    const PILL_H: f32 = 32.0;
    let num_text = (pos + 1).to_string();
    let num_font = theme::heavy(11.0);
    let name_font = if chosen { theme::heavy(theme::SMALL + 0.5) } else { FontId::proportional(theme::SMALL + 0.5) };
    let num_w = ui.painter().layout_no_wrap(num_text.clone(), num_font.clone(), theme::text_dim()).size().x.max(12.0) + 8.0;
    let name_w = ui.painter().layout_no_wrap(choice.name.to_string(), name_font.clone(), theme::text()).size().x;
    let width = (8.0 + num_w + 6.0 + name_w + 10.0).clamp(72.0, 200.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, PILL_H), Sense::click());
    let mut elided = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let round = CornerRadius::same(8);
        let (fill, stroke) = choice_colors(chosen, response.hovered());
        painter.rect_filled(rect, round, fill);

        let badge_rect = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 9.0), vec2(num_w, 18.0));
        let badge_fill = if chosen {
            theme::accent().gamma_multiply(if theme::is_day() { 0.20 } else { 0.28 })
        } else {
            theme::line().gamma_multiply(if theme::is_day() { 0.55 } else { 0.70 })
        };
        let num_ink = if chosen { theme::accent_text() } else { theme::text_dim() };
        painter.rect_filled(badge_rect, CornerRadius::same(5), badge_fill);
        painter.text(badge_rect.center(), Align2::CENTER_CENTER, &num_text, num_font, num_ink);

        let name_left = badge_rect.right() + 6.0;
        let name_room = (rect.right() - name_left - 8.0).max(0.0);
        let name_ink = if chosen { theme::accent_text() } else { theme::text() };
        let galley = widgets::ellipsized_galley(&painter, choice.name.as_ref(), name_font, name_ink, name_room, 1);
        elided = galley.elided;
        painter.galley(pos2(name_left, rect.center().y - galley.size().y / 2.0), galley, name_ink);

        painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if elided { response.on_hover_text(choice.name.as_ref()) } else { response }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum EffectCategory {
    #[default]
    All,
    Primary,
    Secondary,
}

#[derive(Clone, Debug, Default)]
struct EffectPickerState {
    owner: String,
    row: String,
    open: bool,
    search: String,
    category: EffectCategory,
}

fn effect_picker_state_id() -> egui::Id {
    egui::Id::unique("special effect picker state")
}

fn browsing_effects(ui: &Ui, owner: &str, row: &str) -> bool {
    ui.data(|data| data.get_temp::<EffectPickerState>(effect_picker_state_id()))
        .is_some_and(|state| state.open && state.owner == owner && state.row == row)
}

fn effect_matches_category(effect: &Effect, category: EffectCategory, on_a_hero: bool) -> bool {
    match (category, on_a_hero) {
        (EffectCategory::All, _) => true,
        (EffectCategory::Primary, true) => !effect.for_couriers,
        (EffectCategory::Secondary, true) => effect.for_couriers,
        (EffectCategory::Primary, false) => effect.for_couriers,
        (EffectCategory::Secondary, false) => !effect.for_couriers,
    }
}

fn effect_category_counts(pool: &[Effect], on_a_hero: bool) -> (usize, usize, usize) {
    let all = pool.len();
    let couriers = pool.iter().filter(|effect| effect.for_couriers).count();
    let hero_or_special = all - couriers;
    if on_a_hero { (all, hero_or_special, couriers) } else { (all, couriers, hero_or_special) }
}

fn filter_effects<'a>(pool: &'a [Effect], category: EffectCategory, on_a_hero: bool, raw_search: &str) -> Vec<&'a Effect> {
    let wanted = raw_search.trim().to_lowercase();
    pool.iter().filter(|effect| effect_matches_category(effect, category, on_a_hero) && fits(&effect.name, &wanted)).collect()
}

fn effect_grid_columns(grid_w: f32) -> usize {
    const GAP: f32 = 6.0;
    const MIN_CARD_W: f32 = 175.0;
    (((grid_w + GAP) / (MIN_CARD_W + GAP)).floor() as usize).clamp(1, 4)
}

fn effect_tab_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.to_string(), theme::heavy(theme::SMALL), theme::text()).size().x + 18.0
}

fn effect_category_tab(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let font = if selected { theme::heavy(theme::SMALL) } else { FontId::proportional(theme::SMALL) };
    let width = effect_tab_width(ui, label);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(13);
        let (fill, stroke, ink) = if selected {
            (theme::card_picked(), Stroke::new(1.5, theme::accent()), theme::accent_text())
        } else if response.hovered() {
            (theme::card_hover(), Stroke::new(1.0, theme::text_dim()), theme::text())
        } else {
            (theme::panel(), Stroke::new(1.0, theme::line()), theme::text_dim())
        };
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

struct ColorSwatch<'a> {
    index: u32,
    name: Cow<'a, str>,
    rgb: [u8; 3],
    is_default: bool,
}

fn prismatic_swatch_chip(ui: &mut Ui, swatch: &ColorSwatch<'_>, selected: bool) -> egui::Response {
    const SIZE: f32 = 24.0;
    let (rect, response) = ui.allocate_exact_size(vec2(SIZE, SIZE), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let disc_r = if selected { 7.5 } else if response.hovered() { 8.5 } else { 8.0 };
        if selected {
            painter.circle_stroke(center, 11.0, Stroke::new(2.0, theme::text()));
        } else if response.hovered() {
            painter.circle_stroke(center, 10.8, Stroke::new(1.2, theme::text_dim()));
        }
        paint_color_dot(painter, center, disc_r, swatch.rgb);
        if swatch.is_default {
            let mark = if perceived_luma(swatch.rgb) >= 150 {
                Color32::from_rgb(0x16, 0x1a, 0x22)
            } else {
                Color32::WHITE
            };
            paint_sparkle(painter, center, 3.6, mark);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(swatch.name.as_ref())
}

fn prismatic_swatch_strip(ui: &mut Ui, swatches: &[ColorSwatch<'_>], active: u32, steppers: Option<egui::Id>) -> Option<u32> {
    if swatches.is_empty() {
        return None;
    }
    let mut selected: Option<u32> = None;
    let active_swatch = swatches.iter().find(|s| s.index == active).unwrap_or(&swatches[0]);
    let id = steppers.unwrap_or_else(|| ui.make_persistent_id("prismatic_head"));
    let buttons = steppers.is_some() && swatches.len() > 1;
    if let Some(delta) = choice_head(ui, id, tr!(PrismaticColor), active_swatch.name.as_ref(), Some(active_swatch.rgb), buttons) {
        let pos = swatches.iter().position(|s| s.index == active).unwrap_or(0);
        selected = Some(swatches[(pos as isize + delta).rem_euclid(swatches.len() as isize) as usize].index);
    }

    ui.add_space(5.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (idx, swatch) in swatches.iter().enumerate() {
            if idx == 1 && swatches[0].is_default {
                let (sep, _) = ui.allocate_exact_size(vec2(5.0, 24.0), Sense::hover());
                if ui.is_rect_visible(sep) {
                    ui.painter().line_segment(
                        [pos2(sep.center().x, sep.top() + 4.0), pos2(sep.center().x, sep.bottom() - 4.0)],
                        Stroke::new(1.0, theme::line()),
                    );
                }
            }
            let chosen = swatch.index == active;
            if prismatic_swatch_chip(ui, swatch, chosen).clicked() && !chosen {
                selected = Some(swatch.index);
            }
        }
    });
    selected
}

fn prismatic_color_card(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, swatches: &[ColorSwatch<'_>], active: u32) -> Option<u32> {
    let base_id = ui.make_persistent_id(("prismatic_card", &salt));
    let mut selected = None;
    egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.5, theme::accent()))
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);
            selected = prismatic_swatch_strip(ui, swatches, active, Some(base_id));
        });
    ui.add_space(6.0);
    selected
}

fn hero_effect_swatches(effect: &Effect) -> Vec<ColorSwatch<'static>> {
    let mut swatches = Vec::with_capacity(1 + trails::PRISMATIC_COLORS.len());
    swatches.push(ColorSwatch {
        index: 0,
        name: Cow::Borrowed(tr!(TrailDefaultColor)),
        rgb: effect.default_color.unwrap_or([255, 120, 50]),
        is_default: true,
    });
    for color in trails::PRISMATIC_COLORS {
        swatches.push(ColorSwatch {
            index: color.index,
            name: Cow::Borrowed(crate::lang::words::prismatic_color(color)),
            rgb: color.rgb,
            is_default: false,
        });
    }
    swatches
}

fn global_trail_pill_width(ui: &Ui, trail: &GlobalTrail<'_>) -> f32 {
    let prefix = format!("{}: ", tr!(GlobalTrailShortcut));
    let value = trail.name.as_deref().unwrap_or_else(|| tr!(NoEffect));
    let arrow = " →";
    let prefix_w = ui.painter().layout_no_wrap(prefix, FontId::proportional(theme::SMALL), theme::text_dim()).size().x;
    let value_font = if trail.name.is_some() { theme::heavy(theme::SMALL) } else { FontId::proportional(theme::SMALL) };
    let value_w = ui.painter().layout_no_wrap(value.to_string(), value_font, theme::text()).size().x;
    let arrow_w = ui.painter().layout_no_wrap(arrow.to_string(), FontId::proportional(theme::SMALL), theme::text_dim()).size().x;
    let dot_w = if trail.color.is_some() { 13.0 } else { 0.0 };
    18.0 + dot_w + prefix_w + value_w + arrow_w
}

fn global_trail_shortcut_pill(ui: &mut Ui, trail: &GlobalTrail<'_>, max_w: f32) -> egui::Response {
    const PILL_H: f32 = 24.0;
    let prefix = format!("{}: ", tr!(GlobalTrailShortcut));
    let value = trail.name.as_deref().unwrap_or_else(|| tr!(NoEffect));
    let arrow = " →";
    let natural_w = global_trail_pill_width(ui, trail);
    let width = natural_w.min(max_w).max(0.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, PILL_H), Sense::click());
    let mut elided = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let round = CornerRadius::same(12);
        let active = trail.name.is_some();
        let (fill, border) = if response.hovered() {
            (theme::card_hover(), Stroke::new(1.0, theme::accent()))
        } else if active {
            (theme::panel(), Stroke::new(1.0, theme::accent().gamma_multiply(0.45)))
        } else {
            (theme::panel(), Stroke::new(1.0, theme::line()))
        };
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, border, StrokeKind::Inside);

        let mut x = rect.left() + 9.0;
        let arrow_color = if response.hovered() { theme::accent_text() } else { theme::text_dim() };
        let arrow_galley = painter.layout_no_wrap(arrow.to_string(), FontId::proportional(theme::SMALL), arrow_color);
        let arrow_w = arrow_galley.size().x;
        let content_right = (rect.right() - 9.0 - arrow_w).max(x);

        if let Some(rgb) = trail.color
            && x + 12.0 <= content_right
        {
            paint_color_dot(&painter, pos2(x + 4.0, rect.center().y), 3.8, rgb);
            x += 13.0;
        }
        let prefix_room = (content_right - x).max(0.0);
        let prefix_galley = widgets::ellipsized_galley(&painter, &prefix, FontId::proportional(theme::SMALL), theme::text_dim(), prefix_room, 1);
        let prefix_w = prefix_galley.size().x;
        elided |= prefix_galley.elided;
        painter.galley(pos2(x, rect.center().y - prefix_galley.size().y / 2.0), prefix_galley, theme::text_dim());
        x += prefix_w;

        let value_room = (content_right - x).max(0.0);
        if value_room >= 8.0 {
            let value_font = if active { theme::heavy(theme::SMALL) } else { FontId::proportional(theme::SMALL) };
            let value_ink = if active { theme::accent_text() } else { theme::text_dim() };
            let value_galley = widgets::ellipsized_galley(&painter, value, value_font, value_ink, value_room, 1);
            elided |= value_galley.elided;
            painter.galley(pos2(x, rect.center().y - value_galley.size().y / 2.0), value_galley, value_ink);
        }
        painter.galley(pos2(rect.right() - 9.0 - arrow_w, rect.center().y - arrow_galley.size().y / 2.0), arrow_galley, arrow_color);
    }
    let hint = if elided {
        format!("{prefix}{value}\n\n{}", tr!(GlobalTrailShortcutHint))
    } else {
        tr!(GlobalTrailShortcutHint).to_string()
    };
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint)
}

const EFFECT_ROW_HEIGHT: f32 = 40.0;

fn effect_choice_card(ui: &mut Ui, effect: &Effect, selected: bool, show_tag: bool, on_a_hero: bool, size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), selected, &effect.name));
    let mut elided = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let round = CornerRadius::same(8);
        let (fill, stroke) = choice_colors(selected, response.hovered());
        painter.rect_filled(rect, round, fill);

        let dot_center = pos2(rect.left() + 12.0, rect.center().y);
        if let Some(rgb) = effect.default_color {
            paint_color_dot(&painter, dot_center, 4.5, rgb);
        } else {
            let dot_color = if effect.for_couriers { courier_dot_color() } else { theme::accent() };
            painter.circle_filled(dot_center, 4.0, dot_color);
        }

        let mut right = rect.right() - 8.0;
        if selected {
            paint_check(&painter, pos2(right - 6.0, rect.center().y), theme::accent_text());
            right -= 16.0;
        }

        let name_left = rect.left() + 22.0;
        let name_font = if selected { theme::heavy(13.0) } else { FontId::proportional(13.0) };
        let name_ink = if selected { theme::accent_text() } else { theme::text() };
        let galley = widgets::ellipsized_galley(&painter, &effect.name, name_font, name_ink, right - name_left, 2);
        elided = galley.elided;
        painter.galley(pos2(name_left, rect.center().y - galley.size().y / 2.0), galley.clone(), name_ink);

        if show_tag {
            let tag = if effect.for_couriers {
                tr!(EffectTagCourier)
            } else if on_a_hero {
                tr!(EffectTagHero)
            } else {
                tr!(EffectTagSpecial)
            };
            let tag_base = if effect.for_couriers { courier_dot_color() } else { theme::accent() };
            let tag_ink = if effect.for_couriers { courier_dot_color() } else { theme::accent_text() };
            let tag_galley = painter.layout_no_wrap(tag.to_string(), FontId::proportional(10.5), tag_ink);
            let tag_w = tag_galley.size().x + 10.0;
            if name_left + galley.size().x + 6.0 + tag_w <= right {
                let pill = Rect::from_min_size(pos2(right - tag_w, rect.center().y - 9.0), vec2(tag_w, 18.0));
                let pill_fill = tag_base.gamma_multiply(if theme::is_day() { 0.14 } else { 0.18 });
                painter.rect_filled(pill, CornerRadius::same(9), pill_fill);
                painter.galley(pos2(pill.left() + 5.0, pill.center().y - tag_galley.size().y / 2.0), tag_galley, tag_ink);
            }
        }

        painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
        theme::focus_ring(ui, &response, rect);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let ethereal_note = on_a_hero && effect.colorable;
    match (elided, ethereal_note) {
        (true, true) => response.on_hover_text(format!("{}\n\n{}", effect.name, tr!(CourierEffectNote))),
        (true, false) => response.on_hover_text(&effect.name),
        (false, true) => response.on_hover_text(tr!(CourierEffectNote)),
        (false, false) => response,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct EffectCardAction {
    next: Option<Option<(u32, u32)>>,
    open_global_trail: bool,
    browsing: bool,
}

#[allow(clippy::too_many_arguments)]
fn special_effect_card(
    ui: &mut Ui,
    owner_key: &str,
    row_key: &str,
    pool: &[Effect],
    active: Option<(u32, u32)>,
    on_a_hero: bool,
    allow_prismatic: bool,
    whole_set_hint: Option<&str>,
    global_trail: Option<&GlobalTrail<'_>>,
) -> EffectCardAction {
    let pane_avail_h = ui.available_height().max(0.0);
    let state_id = effect_picker_state_id();
    let mut state = ui.data(|data| data.get_temp::<EffectPickerState>(state_id)).unwrap_or_default();
    if state.owner != owner_key || state.row != row_key {
        state = EffectPickerState {
            owner: owner_key.to_string(),
            row: row_key.to_string(),
            open: false,
            search: String::new(),
            category: EffectCategory::All,
        };
    }

    let was_open = state.open;
    if state.open && widgets::has_keys(ui) && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        if !state.search.is_empty() {
            state.search.clear();
        } else {
            state.open = false;
            ui.memory_mut(|memory| {
                if memory.has_focus(effect_search_id()) {
                    memory.surrender_focus(effect_search_id());
                }
            });
        }
    }

    let active_id = active.map(|(id, _)| id);
    let active_style = active.map_or(0, |(_, style)| style);
    let active_effect = active_id.and_then(|id| pool.iter().find(|effect| effect.id == id));
    let active_color = active_effect.filter(|_| allow_prismatic).and_then(|effect| effect_color(effect, active_style));
    let compact_color = allow_prismatic && (pane_avail_h < 410.0 || ui.available_width() < 545.0) && active_effect.is_some_and(|e| e.colorable);
    let active_label = active_effect.map(|effect| effect.name.as_str());
    let mut action = EffectCardAction::default();
    let base_id = ui.make_persistent_id(("special_effect_card", owner_key, row_key));
    let border = if active_effect.is_some() { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::line()) };

    egui::Frame::new()
        .fill(theme::card())
        .stroke(border)
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);

            let (header_rect, _) = ui.allocate_exact_size(vec2(inner_w, 30.0), Sense::hover());
            let toggle_text = if state.open {
                tr!(HideEffects)
            } else if active_effect.is_some() {
                tr!(ChangeEffect)
            } else {
                tr!(ChooseEffect)
            };
            let btn_font = FontId::proportional(theme::SMALL + 0.5);
            let toggle_text_w = ui.painter().layout_no_wrap(toggle_text.to_string(), btn_font.clone(), theme::text()).size().x;
            let min_toggle = 72.0_f32.min(inner_w);
            let toggle_w = (toggle_text_w + 28.0).clamp(min_toggle, (inner_w * 0.48).max(min_toggle));
            let toggle_rect = Rect::from_min_size(pos2(header_rect.right() - toggle_w, header_rect.center().y - 13.0), vec2(toggle_w, 26.0));

            let wide_remove = inner_w >= 540.0;
            let remove_rect = active_effect.map(|_| {
                let remove_w = if wide_remove {
                    ui.painter().layout_no_wrap(tr!(RemoveEffect).to_string(), btn_font.clone(), theme::text()).size().x + 26.0
                } else {
                    26.0
                };
                Rect::from_min_size(pos2(toggle_rect.left() - 6.0 - remove_w, header_rect.center().y - 13.0), vec2(remove_w, 26.0))
            });

            let right_edge = remove_rect.map_or(toggle_rect.left(), |rect| rect.left());
            let left_rect = Rect::from_min_max(header_rect.min, pos2((right_edge - 6.0).max(header_rect.left()), header_rect.max.y));

            let mut remove_hovered = false;
            if let Some(rect) = remove_rect {
                let resp = ui.interact(rect, base_id.with("remove"), Sense::click());
                remove_hovered = resp.hovered();
                if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(RemoveEffect)).clicked() {
                    action.next = Some(None);
                }
            }
            let toggle_resp = ui.interact(toggle_rect, base_id.with("toggle"), Sense::click());
            let toggle_hovered = toggle_resp.hovered();
            let toggle_clicked = toggle_resp.on_hover_cursor(CursorIcon::PointingHand).clicked();

            let left_resp = ui.interact(left_rect, base_id.with("header"), Sense::click());
            let left_hovered = left_resp.hovered();
            let left_clicked = left_resp.clicked();

            if toggle_clicked || left_clicked {
                state.open = !state.open;
                ui.memory_mut(|memory| {
                    if state.open {
                        memory.request_focus(effect_search_id());
                    } else if memory.has_focus(effect_search_id()) {
                        memory.surrender_focus(effect_search_id());
                    }
                });
            }

            let mut badge_elided = false;
            if ui.is_rect_visible(header_rect) {
                let painter = ui.painter_at(header_rect);
                if left_hovered {
                    painter.rect_filled(left_rect, CornerRadius::same(7), theme::text().gamma_multiply(if theme::is_day() { 0.04 } else { 0.05 }));
                }
                let sparkle_color = if active_effect.is_some() { theme::accent() } else { theme::text_dim() };
                paint_sparkle(&painter, pos2(left_rect.left() + 8.0, left_rect.center().y), 6.5, sparkle_color);

                let title_left = left_rect.left() + 22.0;
                let title_room = (left_rect.right() - title_left).max(0.0);
                let title_galley = widgets::ellipsized_galley(&painter, tr!(SpecialEffect), theme::heavy(13.5), theme::text(), title_room, 1);
                let title_w = title_galley.size().x;
                painter.galley(pos2(title_left, left_rect.center().y - title_galley.size().y / 2.0), title_galley, theme::text());

                let pill_left = title_left + title_w + 8.0;
                let pill_room = (left_rect.right() - pill_left - 2.0).max(0.0);
                if pill_room >= 28.0 {
                    match &active_label {
                        Some(label) => {
                            let dot_pad = if active_color.is_some() && pill_room >= 44.0 { 13.0 } else { 0.0 };
                            let text_room = (pill_room - 16.0 - dot_pad).max(12.0);
                            let galley = widgets::ellipsized_galley(&painter, *label, theme::heavy(theme::SMALL), theme::accent_text(), text_room, 1);
                            badge_elided = galley.elided;
                            let pill_w = (galley.size().x + 16.0 + dot_pad).min(pill_room);
                            let pill = Rect::from_min_size(pos2(pill_left, left_rect.center().y - 11.0), vec2(pill_w, 22.0));
                            let pill_fill = theme::accent().gamma_multiply(if theme::is_day() { 0.16 } else { 0.20 });
                            painter.rect_filled(pill, CornerRadius::same(11), pill_fill);
                            painter.rect_stroke(pill, CornerRadius::same(11), Stroke::new(1.0, theme::accent().gamma_multiply(0.45)), StrokeKind::Inside);
                            if dot_pad > 0.0
                                && let Some(rgb) = active_color
                            {
                                paint_color_dot(&painter, pos2(pill.left() + 11.0, pill.center().y), 4.0, rgb);
                            }
                            painter.galley(pos2(pill.left() + 8.0 + dot_pad, pill.center().y - galley.size().y / 2.0), galley, theme::accent_text());
                        }
                        None => {
                            let text_room = (pill_room - 16.0).max(12.0);
                            let galley = widgets::ellipsized_galley(&painter, tr!(NoEffect), FontId::proportional(theme::SMALL), theme::text_dim(), text_room, 1);
                            let pill_w = (galley.size().x + 16.0).min(pill_room);
                            let pill = Rect::from_min_size(pos2(pill_left, left_rect.center().y - 11.0), vec2(pill_w, 22.0));
                            painter.rect_filled(pill, CornerRadius::same(11), theme::panel());
                            painter.rect_stroke(pill, CornerRadius::same(11), Stroke::new(1.0, theme::line()), StrokeKind::Inside);
                            painter.galley(pos2(pill.left() + 8.0, pill.center().y - galley.size().y / 2.0), galley, theme::text_dim());
                        }
                    }
                }

                if let Some(rect) = remove_rect {
                    let round = CornerRadius::same(7);
                    let (fill, stroke, ink) = if remove_hovered {
                        (theme::bad().gamma_multiply(0.16), Stroke::new(1.0, theme::bad().gamma_multiply(0.75)), theme::bad())
                    } else {
                        (theme::panel(), Stroke::new(1.0, theme::line()), theme::text_dim())
                    };
                    painter.rect_filled(rect, round, fill);
                    painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
                    let x_center = if wide_remove { pos2(rect.left() + 12.0, rect.center().y) } else { rect.center() };
                    let arm = 4.0;
                    painter.line_segment([x_center + vec2(-arm, -arm), x_center + vec2(arm, arm)], Stroke::new(1.6, ink));
                    painter.line_segment([x_center + vec2(-arm, arm), x_center + vec2(arm, -arm)], Stroke::new(1.6, ink));
                    if wide_remove {
                        let label = painter.layout_no_wrap(tr!(RemoveEffect).to_string(), btn_font.clone(), ink);
                        painter.galley(pos2(rect.left() + 21.0, rect.center().y - label.size().y / 2.0), label, ink);
                    }
                }

                let round = CornerRadius::same(7);
                let (fill, stroke, ink) = if state.open {
                    (theme::card_picked(), Stroke::new(1.0, theme::accent()), theme::accent_text())
                } else if toggle_hovered {
                    (theme::card_hover(), Stroke::new(1.0, theme::text_dim()), theme::text())
                } else {
                    (theme::panel(), Stroke::new(1.0, theme::line()), theme::text())
                };
                painter.rect_filled(toggle_rect, round, fill);
                painter.rect_stroke(toggle_rect, round, stroke, StrokeKind::Inside);
                let text_room = (toggle_rect.width() - 24.0).max(0.0);
                let galley = widgets::ellipsized_galley(&painter, toggle_text, btn_font, ink, text_room, 1);
                painter.galley(pos2(toggle_rect.left() + 9.0, toggle_rect.center().y - galley.size().y / 2.0), galley, ink);
                paint_v_triangle(&painter, pos2(toggle_rect.right() - 11.0, toggle_rect.center().y), state.open, ink);
            }

            let left_resp = left_resp.on_hover_cursor(CursorIcon::PointingHand);
            if badge_elided || whole_set_hint.is_some() {
                left_resp.on_hover_ui(|ui| {
                    if badge_elided && let Some(label) = &active_label {
                        ui.label(*label);
                    }
                    if let Some(hint) = whole_set_hint {
                        ui.label(hint);
                    }
                });
            }

            if let Some(effect) = active_effect.filter(|_| compact_color) {
                ui.horizontal(|ui| {
                    let label = trails::prismatic_color(active_style).map_or_else(|| tr!(TrailDefaultColor), crate::lang::words::prismatic_color);
                    let trigger = ui.button(RichText::new(label).small()).on_hover_text(tr!(PrismaticColor));
                    egui::Popup::from_toggle_button_response(&trigger).show(|ui| {
                        ui.set_width(340.0);
                        let colors = hero_effect_swatches(effect);
                        if let Some(style) = prismatic_swatch_strip(ui, &colors, active_style, Some(base_id)) {
                            action.next = Some(Some((effect.id, style)));
                        }
                    });
                    if let Some(trail) = global_trail && global_trail_shortcut_pill(ui, trail, ui.available_width()).clicked() {
                        action.open_global_trail = true;
                    }
                });
            }
            if !compact_color && let Some(trail) = global_trail {
                action.open_global_trail = global_trail_shortcut_pill(ui, trail, inner_w).clicked();
            }
            if whole_set_hint.is_none() && on_a_hero && active_effect.is_some_and(|effect| effect.colorable) {
                ui.add_space(2.0);
                ui.label(RichText::new(tr!(CourierEffectNote)).size(theme::SMALL - 0.5).color(theme::text_dim()));
            }

            if allow_prismatic && !compact_color
                && let Some(effect) = active_effect.filter(|effect| effect.colorable)
            {
                let swatches = hero_effect_swatches(effect);
                if let Some(next_style) = prismatic_swatch_strip(ui, &swatches, active_style, None) {
                    action.next = Some(Some((effect.id, next_style)));
                }
            }

            if state.open {
                ui.separator();
                let (all_n, primary_n, secondary_n) = effect_category_counts(pool, on_a_hero);
                let all_label = tr!(AllCount, count = all_n);
                let primary_label = if on_a_hero { tr!(HeroEffectsCount, count = primary_n) } else { tr!(CourierEffectsCount, count = primary_n) };
                let secondary_label = if on_a_hero { tr!(CourierEffectsCount, count = secondary_n) } else { tr!(SpecialEffectsCount, count = secondary_n) };
                let tabs = [
                    (EffectCategory::All, all_label.as_str()),
                    (EffectCategory::Primary, primary_label.as_str()),
                    (EffectCategory::Secondary, secondary_label.as_str()),
                ];
                let tabs_w: f32 = tabs.iter().map(|(_, label)| effect_tab_width(ui, label)).sum::<f32>() + 12.0;
                let single_row = inner_w - tabs_w - 18.0 >= 160.0;

                if single_row {
                    let search_total_w = (inner_w - tabs_w - 18.0).clamp(160.0, 260.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        super::search_field(ui, effect_search_id(), &mut state.search, tr!(SearchEffects), search_total_w);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (cat, label) in tabs.into_iter().rev() {
                                if effect_category_tab(ui, label, state.category == cat) {
                                    state.category = cat;
                                }
                            }
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        super::search_field(ui, effect_search_id(), &mut state.search, tr!(SearchEffects), inner_w);
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        for (cat, label) in tabs {
                            if effect_category_tab(ui, label, state.category == cat) {
                                state.category = cat;
                            }
                        }
                    });
                }

                ui.add_space(6.0);

                let filtered = filter_effects(pool, state.category, on_a_hero, &state.search);
                if filtered.is_empty() {
                    ui.add_space(4.0);
                    ui.label(dim(tr!(NoMatchingEffects)));
                    ui.add_space(4.0);
                } else {
                    const CARD_GAP: f32 = 6.0;
                    let max_height = (ui.available_height() - 10.0).max(EFFECT_ROW_HEIGHT);
                    let grid_w = (inner_w - 14.0).max(0.0);
                    let cols = effect_grid_columns(grid_w);
                    let card_w = ((grid_w - CARD_GAP * (cols.saturating_sub(1) as f32)) / cols as f32).max(0.0);
                    let rows = filtered.len().div_ceil(cols);
                    let show_tag = state.category == EffectCategory::All;
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing = vec2(CARD_GAP, CARD_GAP);
                        egui::ScrollArea::vertical()
                            .id_salt(("effect_grid", owner_key, row_key))
                            .max_height(max_height)
                            .auto_shrink([false, true])
                            .show_rows(ui, EFFECT_ROW_HEIGHT, rows, |ui, visible| {
                                for row in visible {
                                    ui.horizontal(|ui| {
                                        for &effect in &filtered[row * cols..((row + 1) * cols).min(filtered.len())] {
                                            let selected = active_id == Some(effect.id);
                                            if effect_choice_card(ui, effect, selected, show_tag, on_a_hero, vec2(card_w, EFFECT_ROW_HEIGHT)).clicked() {
                                                if selected {
                                                    action.next = Some(None);
                                                } else {
                                                    let keep_style = if allow_prismatic
                                                        && effect.colorable
                                                        && active_effect.is_some_and(|prev| prev.colorable)
                                                        && active_style > 0
                                                    {
                                                        active_style
                                                    } else {
                                                        0
                                                    };
                                                    action.next = Some(Some((effect.id, keep_style)));
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                    });
                }
            }
        });

    if was_open != state.open {
        ui.ctx().request_discard("Reflow the effect browser and item grid");
    }
    action.browsing = state.open;
    ui.data_mut(|data| data.insert_temp(state_id, state));
    ui.add_space(6.0);
    action
}

pub(super) fn gaps_note(gaps: &[Gap]) -> Option<String> {
    let said: Vec<&str> = gaps
        .iter()
        .map(|gap| match gap {
            Gap::Files => tr!(GapFiles),
            Gap::Checkered => tr!(GapCheckered),
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}

fn set_has_gaps(set: &Set, slots: &[Slot]) -> bool {
    set.pieces.iter().any(|pick| {
        slots.iter().find(|slot| slot.id == pick.slot).and_then(|slot| slot.entry(&pick.item)).is_some_and(|entry| !entry.gaps.is_empty())
    })
}

pub(super) fn set_gaps_note(set: &Set, slots: &[Slot]) -> Option<String> {
    let piece = |pick: &Pick| {
        let entry = slots.iter().find(|slot| slot.id == pick.slot)?.entry(&pick.item)?;
        Some((entry.name.as_str(), gaps_note(&entry.gaps)?))
    };
    let mut said: Vec<(Vec<&str>, String)> = Vec::new();
    for (name, note) in set.pieces.iter().filter_map(piece) {
        match said.iter_mut().find(|(_, known)| *known == note) {
            Some((names, _)) => names.push(name),
            None => said.push((vec![name], note)),
        }
    }
    let lines: Vec<String> = said.iter().map(|(names, note)| tr!(Piece, slot = names.join(", "), item = note)).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn worn_set<'a>(hero: &'a Hero, loadout: &Loadout) -> Option<&'a Set> {
    hero.sets.iter().filter(|set| loadout.wears(&set.pieces)).max_by_key(|set| set.pieces.len())
}

fn group_name(group: Group, on_a_hero: bool) -> &'static str {
    match group {
        Group::HeroOverlays => tr!(GroupHeroOverlays),
        Group::Worn => if on_a_hero { tr!(GroupWorn) } else { tr!(GroupWorld) },
        Group::Effects => tr!(GroupEffects),
        Group::Persona => tr!(GroupPersona),
        Group::PersonaEffects => tr!(GroupPersonaEffects),
        Group::Events => tr!(GroupEvents),
        Group::Experiments => tr!(GroupExperiments),
    }
}

fn note_of(slot: &Slot) -> Option<&'static str> {
    if dme_core::items::TAUNTS.contains(&slot.id.as_str()) {
        Some(tr!(TauntNote))
    } else if slot.id == "pet_effigy" {
        Some(tr!(PetNote))
    } else if dme_core::items::supplementary(None, &slot.id) {
        Some(tr!(SeasonalNote))
    } else if slot.id == dme_core::apply::PERSONA_SELECTOR {
        Some(tr!(PersonaNote))
    } else if slot.is_for_an_event() {
        Some(tr!(EventNote))
    } else if slot.is_for_an_emblem() {
        Some(tr!(EmblemNote))
    } else if slot.is_for_trails() {
        Some(tr!(TrailNote))
    } else if slot.is_for_trees() {
        Some(tr!(TreesNote))
    } else if slot.is_for_the_map() {
        Some(tr!(MapNote))
    } else {
        None
    }
}

fn reaching_nobody(loadout: &Loadout) -> Option<&'static str> {
    match loadout.effects_for() {
        _ if loadout.effects_for().reaches_anyone(loadout.picks()) => None,
        EffectsFor::These(_) => Some(tr!(NobodyChosen)),
        _ => Some(tr!(NobodyPicked)),
    }
}

fn effects_note(picked: Option<&Entry>) -> String {
    match picked.and_then(|entry| entry.worn_in.as_deref()) {
        Some(slot) => tr!(AbilityEffectsNoteWorn, slot),
        None => tr!(AbilityEffectsNote).to_string(),
    }
}

fn caption(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), 26.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let line = rect.bottom() - 9.0;
        let words = painter.layout_no_wrap(text.to_string(), FontId::proportional(theme::SMALL), theme::text_dim());
        let width = words.size().x;
        painter.galley(pos2(rect.left() + 12.0, line - words.size().y / 2.0), words, theme::text_dim());
        let start = rect.left() + 22.0 + width;
        let end = rect.right() - 10.0;
        if end > start {
            painter.line_segment([pos2(start, line), pos2(end, line)], Stroke::new(1.0, theme::line()));
        }
    }
}

fn styles_note(styles: usize, of_an_event: bool) -> Option<String> {
    (styles > 1).then(|| if of_an_event { tr!(Levels, count = styles) } else { tr!(Styles, count = styles) })
}

pub(super) struct RowLook<'a> {
    pub label: &'a str,
    pub picked: bool,
    pub picture: Option<&'a str>,
    pub band: Option<Color32>,
    pub open: bool,
    pub in_picks: bool,
    pub clear_hint: &'a str,
    pub has_warning: bool,
    pub color_dot: Option<[u8; 3]>,
}

pub(super) struct RowAnswer {
    pub clicked: bool,
    pub cleared: bool,
}

pub(super) fn row_with_effect<'a>(
    ui: &mut Ui,
    pictures: &mut Pictures,
    look: &RowLook<'_>,
    has_effect: bool,
    value: impl FnOnce() -> Cow<'a, str>,
    warning: impl FnOnce() -> Option<String>,
) -> RowAnswer {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let fill = if look.open || (look.in_picks && response.hovered()) {
            theme::card_hover()
        } else if look.in_picks || response.hovered() {
            theme::card()
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::same(theme::ROUND), fill);
        if look.open {
            let bar = Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(3.0, rect.height() - 24.0));
            painter.rect_filled(bar, CornerRadius::same(2), theme::accent());
        }

        let narrow = rect.width() < 250.0;
        let thumb = if narrow {
            Rect::from_min_size(rect.min + vec2(8.0, 10.0), vec2(40.0, 40.0))
        } else {
            Rect::from_min_size(rect.min + vec2(12.0, 8.0), vec2(66.0, 44.0))
        };
        tiles::paint_well(&painter, thumb, 4, look.picture.is_some());
        if let Some((texture, size)) = look.picture.and_then(|path| pictures.get(path)) {
            let tint = if look.picked { Color32::WHITE } else { Color32::from_gray(120) };
            painter.image(texture, fit(size, thumb), WHOLE, tint);
        }
        if let Some(color) = look.band {
            tiles::rarity_band(&painter, thumb, color, 4);
        }
        if look.has_warning {
            tiles::warning_mark(&painter, pos2(thumb.left() + 10.0, thumb.top() + 10.0));
        }
        if has_effect {
            paint_effect_badge(&painter, thumb);
        }

        let left = thumb.right() + if narrow { 7.0 } else { 10.0 };
        let width = (rect.right() - left - if look.picked { 36.0 } else { 10.0 }).max(0.0);
        let label_color = if look.open { theme::accent_text() } else { theme::text() };
        let label = widgets::ellipsized_galley(&painter, look.label, theme::heavy(13.0), label_color, width, 1);
        let label_cut = label.elided;
        painter.galley(pos2(left, rect.top() + 11.0), label, label_color);
        let color = if look.picked { theme::text() } else { theme::text_dim() };
        let (value_left, value_width) = match look.color_dot.filter(|_| width >= 24.0) {
            Some(rgb) => {
                paint_color_dot(&painter, pos2(left + 5.0, rect.top() + 38.0), 4.2, rgb);
                (left + 14.0, (width - 14.0).max(0.0))
            }
            None => (left, width),
        };
        let value = value();
        let mut job = widgets::ellipsized_job(value.as_ref(), FontId::proportional(13.5), color, value_width, 1);
        job.wrap.break_anywhere = true;
        let name = painter.layout_job(job);
        if label_cut || name.elided || look.has_warning {
            response.clone().on_hover_ui(|ui| {
                ui.label(theme::title(look.label, 14.0));
                ui.label(value.as_ref());
                if look.has_warning && let Some(note) = warning() {
                    ui.label(RichText::new(note).color(theme::warn()));
                }
            });
        }
        painter.galley(pos2(value_left, rect.top() + 30.0), name, color);
        theme::focus_ring(ui, &response, rect);
    }

    let mut cleared = false;
    if look.picked {
        let button = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(26.0, 26.0));
        let cross = clear_cross(ui, button, response.id.with("clear"), 4.5, 1.6, theme::text_dim(), look.clear_hint);
        cleared = cross.clicked();
    }
    let clicked = response.clicked() && !cleared;
    response.on_hover_cursor(CursorIcon::PointingHand);
    RowAnswer { clicked, cleared }
}

pub(crate) fn clear_cross(ui: &mut Ui, rect: Rect, id: egui::Id, arm: f32, stroke_width: f32, idle_color: Color32, hint: &str) -> egui::Response {
    let cross = ui.interact(rect, id, Sense::click());
    cross.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), hint));
    theme::focus_ring(ui, &cross, rect);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if cross.hovered() {
            painter.circle_filled(rect.center(), rect.width().min(rect.height()) / 2.0, theme::line());
        }
        let stroke = Stroke::new(stroke_width, if cross.hovered() { theme::text() } else { idle_color });
        let center = rect.center();
        painter.line_segment([center + vec2(-arm, -arm), center + vec2(arm, arm)], stroke);
        painter.line_segment([center + vec2(-arm, arm), center + vec2(arm, -arm)], stroke);
    }
    cross.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click, page_frame};
    use super::*;

    const AXE: &str = "npc_dota_hero_axe";

    fn set(key: &str, pieces: &[(&str, &str)]) -> Set {
        let pieces = pieces.iter().map(|(slot, item)| Pick::hero(AXE, slot, item)).collect();
        Set { key: key.to_string(), name: key.to_string(), picture: None, pieces, rarity: None }
    }

    fn hero(sets: Vec<Set>) -> Hero {
        Hero { id: AXE.to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets, slots: Vec::new() }
    }

    fn entry(id: &str) -> Entry {
        Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona: None, gaps: Vec::new() }
    }

    fn slot(id: &str, items: Vec<Entry>) -> Slot {
        Slot { id: id.to_string(), name: id.to_string(), default: entry("0"), items, effects: Default::default(), shared_with: Vec::new() }
    }

    #[test]
    fn a_page_for_the_effects_of_events_says_when_they_would_go_on_no_hero() {
        let mut loadout = Loadout::default();
        assert!(reaching_nobody(&loadout).is_some_and(|why| why.contains("picked something for")));
        loadout.set(Pick::world("emblem", "638"));
        assert!(reaching_nobody(&loadout).is_some());
        loadout.set(Pick::hero(AXE, "weapon", "5"));
        assert_eq!(reaching_nobody(&loadout), None, "Axe gets them");

        let mut chosen = Loadout::default();
        chosen.set_effects_for(EffectsFor::These(Vec::new()));
        assert!(reaching_nobody(&chosen).is_some_and(|why| why.contains("Settings")));
        chosen.set_effects_for(EffectsFor::These(vec![AXE.to_string()]));
        assert_eq!(reaching_nobody(&chosen), None);
        chosen.set_effects_for(EffectsFor::Every);
        assert_eq!(reaching_nobody(&chosen), None);

        assert_eq!(note_of(&slot(trails::SLOT, vec![entry("ethereal_flame")])), Some(tr!(TrailNote)));
    }

    #[test]
    fn group_headers_distinguish_hero_overlays_hero_worn_and_world_slots() {
        assert_eq!(group_name(Group::HeroOverlays, false), "Hero trails & emblems");
        assert_eq!(group_name(Group::Worn, false), "World");
        assert_eq!(group_name(Group::Worn, true), "Worn");
        assert_eq!(group_name(Group::Events, false), "Effects");
        assert_eq!(group_name(Group::Experiments, false), "Experiments");
    }

    #[test]
    fn switching_between_colorable_walk_trails_preserves_chosen_prismatic_color() {
        let color_styles = |default_rgb: [u8; 3]| -> Vec<StyleEntry> {
            let mut list = vec![StyleEntry { index: 0, name: "Default".to_string(), picture: None, color: Some(default_rgb) }];
            for c in trails::PRISMATIC_COLORS {
                list.push(StyleEntry { index: c.index, name: c.name.to_string(), picture: None, color: Some(c.rgb) });
            }
            list
        };
        let ef = Entry { name: "Ethereal Flame".to_string(), styles: color_styles([255, 120, 50]), ..entry("ethereal_flame") };
        let tobd = Entry { name: "Trail of Burning Doom".to_string(), styles: color_styles([208, 61, 51]), ..entry("burning_doom") };
        let hellfire = Entry { name: "Hellfire Footprints".to_string(), ..entry("hellfire") };
        let trail_slot = slot(trails::SLOT, vec![ef, tobd, hellfire]);
        let before_midas = Pick::world(trails::SLOT, "ethereal_flame").styled(3);
        assert_eq!(pick_of(None, &trail_slot, &trail_slot.items[1], Some(&before_midas)), Pick::world(trails::SLOT, "burning_doom").styled(3));
        assert_eq!(pick_of(None, &trail_slot, &trail_slot.items[2], Some(&before_midas)), Pick::world(trails::SLOT, "hellfire"));
        let before_default = Pick::world(trails::SLOT, "ethereal_flame");
        assert_eq!(pick_of(None, &trail_slot, &trail_slot.items[1], Some(&before_default)), Pick::world(trails::SLOT, "burning_doom"));
    }

    #[test]
    fn an_effect_stays_with_the_slot_where_it_can() {
        let effect = |id: u32| Effect { id, name: id.to_string(), for_couriers: true, colorable: true, default_color: Some([255, 120, 50]) };
        let courier = Slot { effects: vec![effect(15), effect(21)].into(), ..slot("courier", vec![entry("1"), entry("2")]) };
        let (plain, other) = (&courier.items[0], &courier.items[1]);

        assert_eq!(pick_of(None, &courier, plain, None), Pick::world("courier", "1"));
        assert_eq!(pick_of(Some(AXE), &courier, plain, None), Pick::hero(AXE, "courier", "1"));
        let flame = Pick::world("courier", "1").with_effect(Some(21));
        assert_eq!(pick_of(None, &courier, other, Some(&flame)), Pick::world("courier", "2").with_effect(Some(21)));
        let odd = Pick::world("courier", "1").with_effect(Some(99));
        assert_eq!(pick_of(None, &courier, plain, Some(&odd)), Pick::world("courier", "1"));
    }

    #[test]
    fn what_may_not_show_is_said_in_plain_words() {
        assert_eq!(gaps_note(&[]), None);
        assert!(gaps_note(&[Gap::Files]).unwrap().starts_with("Dota no longer has some of the files"));
        let both = gaps_note(&[Gap::Files, Gap::Checkered]).unwrap();
        assert!(both.contains("missing for everybody. Buggy: its fog of war"));
        assert!(gaps_note(&[Gap::Checkered]).unwrap().starts_with("Buggy: its fog of war"));
    }

    #[test]
    fn a_set_says_which_of_its_pieces_may_not_show() {
        let old = |id: &str, name: &str, gap: Gap| Entry { name: name.to_string(), gaps: vec![gap], ..entry(id) };
        let slots = [slot("weapon", vec![old("1", "Old Axe", Gap::Files)]), slot("head", vec![entry("2")]), slot("belt", vec![old("3", "Old Belt", Gap::Files)]), slot("arms", vec![old("4", "Arms", Gap::Checkered)])];

        assert_eq!(set_gaps_note(&set("whole", &[("head", "2")]), &slots), None);
        let note = set_gaps_note(&set("old", &[("weapon", "1"), ("head", "2"), ("belt", "3"), ("arms", "4")]), &slots).unwrap();
        let lines: Vec<&str> = note.lines().collect();
        assert_eq!(lines.len(), 2, "said once for the pieces it is the same for, and not of the piece that is whole: {note}");
        assert!(lines[0].starts_with("Old Axe, Old Belt: Dota no longer has some of the files"), "{note}");
        assert!(lines[1].starts_with("Arms: Buggy: its fog of war"), "{note}");
    }

    #[test]
    fn the_set_a_hero_wears_all_of_is_named() {
        let hero = hero(vec![
            set("small", &[("weapon", "1"), ("head", "2")]),
            set("large", &[("weapon", "1"), ("head", "2"), ("belt", "3")]),
            set("other", &[("weapon", "9")]),
        ]);
        let mut loadout = Loadout::default();
        assert!(worn_set(&hero, &loadout).is_none());

        loadout.set(Pick::hero(AXE, "weapon", "1"));
        assert!(worn_set(&hero, &loadout).is_none(), "one piece of two is a mix");
        loadout.set(Pick::hero(AXE, "head", "2").styled(1));
        assert_eq!(worn_set(&hero, &loadout).unwrap().key, "small");
        loadout.set(Pick::hero(AXE, "belt", "3"));
        assert_eq!(worn_set(&hero, &loadout).unwrap().key, "large", "the set with the most pieces");
    }

    #[test]
    fn a_pick_for_a_default_item_that_heroes_share_takes_the_place_of_the_others() {
        use dme_core::catalog::Sharer;
        const SVEN: &str = "npc_dota_hero_sven";
        let sharer = |id: &str, name: &str| Sharer { id: id.to_string(), name: name.to_string() };
        let shared_with = vec![sharer(SVEN, "Sven"), sharer("npc_dota_hero_riki", "Riki")];
        let pet = Slot { default: entry("8366"), shared_with, ..slot("summon", vec![entry("1")]) };
        let mut loadout = Loadout::default();
        loadout.set(Pick::hero(SVEN, "summon", "7"));
        loadout.set(Pick::hero(SVEN, "weapon", "8"));
        loadout.set(Pick::hero(AXE, "summon", "1"));
        make_way(&mut loadout, &pet);
        assert_eq!(loadout.picks(), [Pick::hero(SVEN, "weapon", "8"), Pick::hero(AXE, "summon", "1")], "the other hero's pet goes, and nothing else");
        assert!(shared_note(&pet).ends_with("only one of them can have a pick: Sven, Riki."));
    }

    #[test]
    fn a_page_opens_on_a_row_it_has() {
        let slots = [slot("courier", Vec::new()), slot("ward", Vec::new())];
        let with_sets = hero(vec![set("a", &[("weapon", "1")])]);
        let without_sets = hero(Vec::new());
        let opens = |hero: Option<&Hero>, row: Row| {
            let ctx = egui::Context::default();
            let (mut loadout, mut pictures, mut row, mut search) = (Loadout::default(), Pictures::new(&ctx), row, String::new());
            let mut page = Page {
                hero,
                slots: &slots,
                loadout: &mut loadout,
                pictures: &mut pictures,
                row: &mut row,
                search: &mut search,
                rarities: &[],
                asked: &mut BTreeSet::new(),
                english: &Default::default(),
                global_trail: None,
            };
            page.open_a_row_that_exists();
            row
        };
        assert_eq!(opens(None, Row::Sets), Row::Slot("courier".to_string()), "the world has no sets");
        assert_eq!(opens(None, Row::Slot("ward".to_string())), Row::Slot("ward".to_string()));
        assert_eq!(opens(None, Row::Slot("gone".to_string())), Row::Slot("courier".to_string()));
        assert_eq!(opens(Some(&with_sets), Row::Slot("gone".to_string())), Row::Sets);
        assert_eq!(opens(Some(&without_sets), Row::Sets), Row::Slot("courier".to_string()));
    }

    #[test]
    fn notes_count_in_plain_words() {
        assert_eq!(tr!(Pieces, count = 1), "1 piece");
        assert_eq!(tr!(Pieces, count = 5), "5 pieces");
        assert_eq!(styles_note(0, false), None);
        assert_eq!(styles_note(1, true), None);
        assert_eq!(styles_note(3, false).as_deref(), Some("3 styles"));
        assert_eq!(styles_note(3, true).as_deref(), Some("3 levels"));
    }

    #[test]
    fn a_set_has_gaps_where_one_of_its_pieces_does() {
        let gapped = |id: &str| Entry { gaps: vec![Gap::Files], ..entry(id) };
        let slots = [slot("weapon", vec![gapped("1"), entry("2")]), slot("head", vec![entry("3")])];
        let sets = [set("clean", &[("weapon", "2"), ("head", "3")]), set("broken", &[("weapon", "1"), ("head", "3")])];
        let flags = |slots: &[Slot]| sets.each_ref().map(|set| set_has_gaps(set, slots));
        assert_eq!(flags(&slots), [false, true]);
        assert_eq!(flags(&[slot("head", vec![entry("3")])]), [false, false]);
    }

    fn style_entry(index: u32, name: &str, picture: Option<&str>) -> dme_core::catalog::StyleEntry {
        dme_core::catalog::StyleEntry { index, name: name.to_string(), picture: picture.map(str::to_string), color: None }
    }

    fn sample_effects() -> Vec<Effect> {
        let mut out = Vec::new();
        for (i, name) in ["Frostbloom", "Candy Caster", "Snowdrift", "Gold Drop", "Gold Glow", "Smoke", "Featherfall", "Ravenblight"].into_iter().enumerate() {
            out.push(Effect { id: 826 + i as u32, name: name.to_string(), for_couriers: false, colorable: false, default_color: None });
        }
        for i in 0..35u32 {
            let (name, rgb) = match i {
                0 => ("Ethereal Flame".to_string(), [255, 120, 50]),
                1 => ("Orbital Decay".to_string(), [130, 50, 237]),
                2 => ("Trail of the Lotus Blossom".to_string(), [215, 96, 146]),
                _ => (format!("Courier Aura {i}"), [80, 125, 254]),
            };
            out.push(Effect { id: 15 + i, name, for_couriers: true, colorable: true, default_color: Some(rgb) });
        }
        out
    }

    fn run_click(ctx: &egui::Context, screen: Rect, at: Pos2, mut draw: impl FnMut(&mut Ui)) {
        for events in click(at) {
            page_frame(ctx, screen, events, &mut draw);
        }
    }

    fn set_effect_browser(ctx: &egui::Context, row: &str, open: bool, search: &str) {
        let state = EffectPickerState { owner: AXE.to_string(), row: row.to_string(), open, search: search.to_string(), category: EffectCategory::All };
        ctx.data_mut(|data| data.insert_temp(effect_picker_state_id(), state));
    }

    fn click_where(find: impl Fn(&[egui::epaint::ClippedShape]) -> Option<Pos2>, mut draw: impl FnMut(&mut Ui, &mut Pictures)) {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 900.0));
        let mut pictures = Pictures::new(&ctx);
        let mut frame = |events| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| draw(ui, &mut pictures));
            out.textures_delta.clear();
            out.shapes
        };
        let at = find(&frame(Vec::new())).expect("what is to be clicked is drawn");
        for events in click(at) {
            frame(events);
        }
    }

    fn click_on_page(hero: &Hero, loadout: &mut Loadout, row: Row, find: impl Fn(&[egui::epaint::ClippedShape]) -> Option<Pos2>) {
        let (mut row, mut search, mut asked, english) = (row, String::new(), BTreeSet::new(), Default::default());
        click_where(find, |ui, pictures| {
            let page = Page {
                hero: Some(hero),
                slots: &hero.slots,
                loadout: &mut *loadout,
                pictures,
                row: &mut row,
                search: &mut search,
                rarities: &[],
                asked: &mut asked,
                english: &english,
                global_trail: None,
            };
            show(ui, page);
        });
    }

    fn click_tile(hero: &Hero, loadout: &mut Loadout, row: Row, name: &str) {
        click_on_page(hero, loadout, row, |shapes| {
            shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == name && text.pos.x > LIST_WIDTH => Some(text.visual_bounding_rect().center()),
                _ => None,
            })
        });
    }

    fn cross_of(label: &str, shapes: &[egui::epaint::ClippedShape]) -> Option<Pos2> {
        let label = shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == label => Some(text.pos),
            _ => None,
        })?;
        let crosses = shapes.iter().filter_map(|clipped| match &clipped.shape {
            Shape::LineSegment { points: [from, to], .. } if ((to.x - from.x).abs() - (to.y - from.y).abs()).abs() < 0.1 => Some(from.lerp(*to, 0.5)),
            _ => None,
        });
        crosses.filter(|at| at.x > label.x && (label.y..label.y + 40.0).contains(&at.y)).min_by(|a, b| a.x.total_cmp(&b.x))
    }

    fn axe_with_two_personas() -> Hero {
        let persona = |id: &str, number: u32| Entry { persona: Some(number), ..entry(id) };
        let slots = vec![
            slot("weapon", vec![entry("own axe")]),
            slot("ability_effects_1", vec![entry("own call")]),
            slot("persona_selector", vec![persona("acolyte", 2), persona("zealot", 1)]),
            slot("weapon_persona_1", vec![entry("zeal axe")]),
            slot("head_persona_1", vec![entry("zeal hood")]),
            slot("weapon_persona_2", vec![entry("meek axe")]),
            slot("head_persona_2", vec![entry("meek hood")]),
        ];
        let sets = vec![
            set("Zeal", &[("persona_selector", "zealot"), ("weapon_persona_1", "zeal axe"), ("head_persona_1", "zeal hood")]),
            set("Meek", &[("persona_selector", "acolyte"), ("weapon_persona_2", "meek axe")]),
            set("Meek alone", &[("persona_selector", "acolyte")]),
        ];
        Hero { slots, ..hero(sets) }
    }

    #[test]
    fn a_hero_goes_from_one_persona_to_the_other_whole_by_a_piece_the_persona_or_a_set() {
        let axe = axe_with_two_personas();
        let row = |id: &str| Row::Slot(id.to_string());
        let others = [Pick::hero(AXE, "ability_effects_1", "own call"), Pick::hero("npc_dota_hero_pudge", "head_persona_1", "toy hair"), Pick::world("courier", "9")];
        let has = |loadout: &Loadout, picks: &[(&str, &str, u32)]| {
            let of_axe = picks.iter().map(|&(slot, item, style)| Pick::hero(AXE, slot, item).styled(style));
            let wanted: Vec<Pick> = others.iter().cloned().chain(of_axe).collect();
            assert!(dme_core::loadout::same_picks(loadout.picks(), &wanted), "{:?}", loadout.picks());
        };
        let mut loadout = Loadout::from_picks(others.clone());
        loadout.set(Pick::hero(AXE, "weapon", "own axe"));

        click_tile(&axe, &mut loadout, row("weapon_persona_1"), "zeal axe");
        has(&loadout, &[("persona_selector", "zealot", 0), ("weapon_persona_1", "zeal axe", 0)]);
        loadout.set(Pick::hero(AXE, "persona_selector", "zealot").styled(1));
        loadout.set(Pick::hero(AXE, "weapon_persona_1", "zeal axe").styled(2));
        click_tile(&axe, &mut loadout, row("head_persona_1"), "zeal hood");
        let first = [("persona_selector", "zealot", 1), ("weapon_persona_1", "zeal axe", 2), ("head_persona_1", "zeal hood", 0)];
        has(&loadout, &first);
        let first = loadout.clone();

        click_tile(&axe, &mut loadout, row("head_persona_2"), "meek hood");
        has(&loadout, &[("persona_selector", "acolyte", 0), ("head_persona_2", "meek hood", 0)]);
        let mut loadout = first.clone();
        click_tile(&axe, &mut loadout, row("persona_selector"), "acolyte");
        has(&loadout, &[("persona_selector", "acolyte", 0)]);
        let mut loadout = first.clone();
        loadout.clear(Some(AXE), "head_persona_1");
        click_tile(&axe, &mut loadout, Row::Sets, "Meek");
        has(&loadout, &[("persona_selector", "acolyte", 0), ("weapon_persona_2", "meek axe", 0)]);
        let mut loadout = first.clone();
        loadout.clear(Some(AXE), "head_persona_1");
        click_tile(&axe, &mut loadout, Row::Sets, "Meek alone");
        has(&loadout, &[("persona_selector", "acolyte", 0)]);

        click_tile(&axe, &mut loadout, row("weapon"), "own axe");
        has(&loadout, &[("weapon", "own axe", 0)]);
    }

    #[test]
    fn a_piece_of_a_persona_that_is_not_listed_is_picked_and_brings_no_other() {
        let mut axe = axe_with_two_personas();
        axe.slots[2].items.remove(0);
        let (piece, row) = (Pick::hero(AXE, "weapon_persona_2", "meek axe"), Row::Slot("weapon_persona_2".to_string()));
        let mut loadout = Loadout::from_picks([Pick::hero(AXE, "persona_selector", "zealot"), Pick::hero(AXE, "head_persona_1", "zeal hood")]);
        click_tile(&axe, &mut loadout, row, "meek axe");
        assert_eq!(loadout.picks(), [piece], "the first persona cannot stay beside it");

        let unknown = Pick::hero(AXE, "persona_selector", "gone");
        let mut loadout = Loadout::from_picks([unknown.clone()]);
        click_tile(&axe, &mut loadout, Row::Slot("weapon_persona_1".to_string()), "zeal axe");
        assert_eq!(loadout.picks(), [unknown, Pick::hero(AXE, "weapon_persona_1", "zeal axe")]);
    }

    #[test]
    fn default_for_a_persona_takes_its_pieces_off_in_the_list_on_its_page_and_in_all_picks() {
        let axe = axe_with_two_personas();
        let others = [
            Pick::hero(AXE, "ability_effects_1", "own call"),
            Pick::hero(AXE, HERO_EFFECT_SLOT, "826"),
            Pick::hero("npc_dota_hero_pudge", "persona_selector", "toy"),
            Pick::hero("npc_dota_hero_pudge", "head_persona_1", "toy hair"),
            Pick::world("courier", "9"),
        ];
        let persona = [Pick::hero(AXE, "persona_selector", "zealot"), Pick::hero(AXE, "weapon_persona_1", "zeal axe"), Pick::hero(AXE, "head_persona_1", "zeal hood")];
        let whole = Loadout::from_picks(others.iter().chain(&persona).cloned());
        let row = |id: &str| Row::Slot(id.to_string());
        let mut catalog = dme_core::catalog::Catalog { heroes: vec![axe_with_two_personas()], ..Default::default() };
        catalog.rebuild_indexes();
        let in_all_picks = |loadout: &mut Loadout, label: &str| {
            let presets = crate::presets::Presets::default();
            let mut bar = crate::views::picks::PresetBar::default();
            click_where(|shapes| cross_of(label, shapes), |ui, pictures| {
                crate::views::picks::show(ui, &catalog, loadout, pictures, &presets, &mut bar, None, false);
            });
        };

        let mut loadout = whole.clone();
        click_on_page(&axe, &mut loadout, row("weapon"), |shapes| cross_of("persona_selector", shapes));
        assert_eq!(loadout.picks(), others, "the cross in the list");
        let mut loadout = whole.clone();
        click_tile(&axe, &mut loadout, row("persona_selector"), tr!(Default));
        assert_eq!(loadout.picks(), others, "the first tile of its page");
        let mut loadout = whole.clone();
        in_all_picks(&mut loadout, "persona_selector");
        assert_eq!(loadout.picks(), others, "the cross in all picks");

        let without_the_hood = &whole.picks()[..7];
        let mut loadout = whole.clone();
        click_on_page(&axe, &mut loadout, row("weapon"), |shapes| cross_of("head_persona_1", shapes));
        assert_eq!(loadout.picks(), without_the_hood);
        let mut loadout = whole.clone();
        click_tile(&axe, &mut loadout, row("head_persona_1"), tr!(Default));
        assert_eq!(loadout.picks(), without_the_hood);
        let mut loadout = whole.clone();
        in_all_picks(&mut loadout, "head_persona_1");
        assert_eq!(loadout.picks(), without_the_hood);
    }

    #[test]
    fn pieces_of_a_persona_without_the_persona_are_not_called_default_and_default_takes_them_off() {
        let axe = axe_with_two_personas();
        let row = |id: &str| Row::Slot(id.to_string());
        let others = [Pick::hero(AXE, "ability_effects_1", "own call"), Pick::hero("npc_dota_hero_pudge", "head_persona_1", "toy hair"), Pick::world("courier", "9")];
        let with = |pieces: &[(&str, &str)]| Loadout::from_picks(others.iter().cloned().chain(pieces.iter().map(|(slot, item)| Pick::hero(AXE, slot, item))));
        let text_at = |shapes: &[egui::epaint::ClippedShape], wanted: &str, on_the_page: bool| {
            shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == wanted && (text.pos.x > LIST_WIDTH) == on_the_page => Some(text.visual_bounding_rect().center()),
                _ => None,
            })
        };
        let default_is_marked = |shapes: &[egui::epaint::ClippedShape]| {
            let at = text_at(shapes, tr!(Default), true).unwrap();
            let picked = Stroke::new(2.0, theme::accent());
            shapes.iter().any(|clipped| matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke == picked && rect.rect.contains(at)))
        };
        let has_a_cross = |shapes: &[egui::epaint::ClippedShape], label: &str| cross_of(label, shapes).is_some_and(|at| at.x < LIST_WIDTH);

        for pieces in [&[("weapon_persona_1", "zeal axe"), ("head_persona_1", "zeal hood")][..], &[("weapon_persona_1", "zeal axe"), ("weapon_persona_2", "meek axe")]] {
            let before = with(pieces);
            let mut loadout = before.clone();
            click_on_page(&axe, &mut loadout, row("weapon"), |shapes| {
                assert!(text_at(shapes, tr!(MixedPieces), false).is_some() && has_a_cross(shapes, "persona_selector"));
                text_at(shapes, "persona_selector", false)
            });
            assert_eq!(loadout, before, "looking at it changes nothing");
            click_on_page(&axe, &mut loadout, row("persona_selector"), |shapes| {
                assert!(!default_is_marked(shapes));
                text_at(shapes, tr!(Default), true)
            });
            assert_eq!(loadout.picks(), others, "the tile");
            let mut loadout = before.clone();
            click_on_page(&axe, &mut loadout, row("weapon"), |shapes| cross_of("persona_selector", shapes));
            assert_eq!(loadout.picks(), others, "the cross in the list");
        }

        let loose = with(&[("weapon_persona_1", "zeal axe")]);
        let mut away = loose.clone();
        away.put_away();
        for (before, slot) in [(with(&[]), "persona_selector"), (away, "persona_selector"), (loose.clone(), "weapon"), (loose, "head_persona_1")] {
            let mut loadout = before.clone();
            click_on_page(&axe, &mut loadout, row(slot), |shapes| {
                assert!(default_is_marked(shapes) && !has_a_cross(shapes, slot), "{slot}");
                text_at(shapes, tr!(Default), true)
            });
            assert_eq!(loadout, before, "{slot}");
        }
    }

    #[test]
    fn a_piece_picked_while_picks_are_put_away_starts_over_with_its_persona_alone() {
        let axe = axe_with_two_personas();
        let mut loadout = Loadout::from_picks([Pick::hero(AXE, "persona_selector", "zealot"), Pick::hero(AXE, "head_persona_1", "zeal hood"), Pick::world("courier", "9")]);
        loadout.put_away();
        click_tile(&axe, &mut loadout, Row::Slot("weapon_persona_2".to_string()), "meek axe");
        assert_eq!(loadout.picks(), [Pick::hero(AXE, "persona_selector", "acolyte"), Pick::hero(AXE, "weapon_persona_2", "meek axe")]);
        assert!(loadout.kept_away().is_empty());
    }

    #[test]
    fn typing_and_escape_go_to_the_effect_browser_the_page_or_the_sheet_and_to_one_alone() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let effect = |id: u32, name: &str| Effect { id, name: name.to_string(), for_couriers: false, colorable: false, default_color: None };
        let pool = [effect(826, "Frostbloom"), effect(15, "Ethereal Flame")];
        set_effect_browser(&ctx, "sets", true, "frost");
        let mut page_search = "sword".to_string();
        let mut frame = |sheet: bool, event: Option<egui::Event>| {
            let mut closes = false;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))), events: event.into_iter().collect(), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                if !sheet {
                    crate::views::type_to_search(ui.ctx(), &mut page_search);
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut page_search).id(search_id()));
                    special_effect_card(ui, AXE, "sets", &pool, None, true, true, None, None);
                });
                if sheet {
                    closes = egui::Modal::new(egui::Id::unique("a sheet")).show(ui.ctx(), |ui| ui.label("sheet")).should_close();
                }
            });
            out.textures_delta.clear();
            let state = ctx.data(|data| data.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap();
            (state.search, state.open, page_search.clone(), closes)
        };
        let is = |effects: &str, open: bool, page: &str| (effects.to_string(), open, page.to_string(), false);
        let letter = |text: &str| Some(egui::Event::Text(text.to_string()));
        let escape = || Some(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        let focus = |id| ctx.memory_mut(|memory| memory.request_focus(id));

        frame(false, None);
        focus(effect_search_id());
        assert_eq!(frame(false, None), is("frost", true, "sword"));
        assert_eq!(frame(false, escape()), is("", true, "sword"));
        assert_eq!(frame(false, letter("f")), is("f", true, "sword"));
        ctx.memory_mut(|memory| memory.surrender_focus(effect_search_id()));
        frame(false, None);
        assert_eq!(frame(false, letter("l")), is("fl", true, "sword"));

        focus(search_id());
        frame(false, None);
        assert_eq!(frame(false, escape()), is("fl", true, ""));
        assert_eq!(frame(false, letter("a")), is("fl", true, "a"));

        frame(true, None);
        assert_eq!(frame(true, escape()), ("fl".to_string(), true, "a".to_string(), true));
        frame(false, None);

        assert_eq!(frame(false, escape()), is("", true, "a"));
        assert_eq!(frame(false, escape()), is("", false, "a"));
        assert_eq!(frame(false, letter("b")).2.len(), 2, "with the browser closed, typing is for the page");
        assert_eq!(frame(false, escape()), is("", false, ""));
        assert_eq!(frame(false, letter("c")), is("", false, "c"));

        set_effect_browser(&ctx, "sets", true, "frost");
        focus(search_id());
        assert_eq!(frame(false, None), is("frost", true, "c"));
        assert_eq!(frame(false, escape()), is("frost", true, ""));
        assert_eq!(frame(false, escape()), is("", true, ""));
        assert_eq!(frame(false, escape()), is("", false, ""));
    }

    #[test]
    fn style_selector_detects_distinct_pictures_and_cycles_styles() {
        let event_levels = [
            StyleChoice { index: 0, name: Cow::Borrowed("Level 1"), picture: None },
            StyleChoice { index: 1, name: Cow::Borrowed("Level 2"), picture: None },
            StyleChoice { index: 2, name: Cow::Borrowed("Level 3"), picture: None },
        ];
        assert!(!has_distinct_pictures(event_levels.iter().map(|choice| choice.picture)));

        let onibi: Vec<StyleChoice<'_>> = (0..22)
            .map(|i| StyleChoice { index: i, name: Cow::Owned(format!("Upgrade {}", i + 1)), picture: Some("econ/items/courier/onibi.vtex_c") })
            .collect();
        assert!(!has_distinct_pictures(onibi.iter().map(|choice| choice.picture)), "22 identical icons stay compact pills");

        let arcana = [
            StyleChoice { index: 0, name: Cow::Borrowed("Light"), picture: Some("econ/items/wr/arcana_0.vtex_c") },
            StyleChoice { index: 1, name: Cow::Borrowed("Chaotic"), picture: Some("econ/items/wr/arcana_1.vtex_c") },
        ];
        assert!(has_distinct_pictures(arcana.iter().map(|choice| choice.picture)), "distinct style icons use visual cards");

        assert_eq!(step_style_index(&onibi, Some(0), -1), Some(21), "prev wraps to last");
        assert_eq!(step_style_index(&onibi, Some(21), 1), Some(0), "next wraps to first");
        assert_eq!(step_style_index(&onibi, Some(5), 1), Some(6));
        assert_eq!(step_style_index(&arcana, None, 1), Some(0), "mixed next starts at first");
        assert_eq!(step_style_index(&arcana, None, -1), Some(1), "mixed prev starts at last");
    }

    #[test]
    fn whole_set_style_sync_handles_unified_mixed_and_heterogeneous_pieces() {
        let weapon = Entry {
            styles: vec![
                style_entry(0, "Default", Some("w0.vtex_c")),
                style_entry(1, "Crimson", Some("w1.vtex_c")),
                style_entry(2, "Golden", Some("w2.vtex_c")),
            ],
            ..entry("w1")
        };
        let head = Entry {
            styles: vec![
                style_entry(0, "Default", Some("h_same.vtex_c")),
                style_entry(1, "Crimson", Some("h_same.vtex_c")),
            ],
            ..entry("h1")
        };
        let slots = [slot("weapon", vec![weapon]), slot("head", vec![head]), slot("belt", vec![entry("b1")])];
        let worn = set("battleranger", &[("weapon", "w1"), ("head", "h1"), ("belt", "b1")]);
        let mut loadout = Loadout::from_picks([
            Pick::hero(AXE, "weapon", "w1").with_effect(Some(826)),
            Pick::hero(AXE, "head", "h1"),
            Pick::hero(AXE, "belt", "b1"),
        ]);

        let plan = set_style_plan(&worn, &slots, &loadout, Some(AXE)).expect("set has styled pieces");
        assert_eq!(plan.choices.len(), 3);
        assert_eq!(plan.active, Some(0));
        assert!(has_distinct_pictures(plan.choices.iter().map(|choice| choice.picture)), "picks weapon's distinct style pictures");

        assert!(apply_set_style(&worn, &slots, &mut loadout, Some(AXE), 1));
        assert_eq!(loadout.get(Some(AXE), "weapon").unwrap().style, 1);
        assert_eq!(loadout.get(Some(AXE), "weapon").unwrap().effect, Some(826));
        assert_eq!(loadout.get(Some(AXE), "head").unwrap().style, 1);
        assert_eq!(loadout.get(Some(AXE), "belt").unwrap().style, 0);
        assert_eq!(set_style_plan(&worn, &slots, &loadout, Some(AXE)).unwrap().active, Some(1));

        loadout.set(Pick::hero(AXE, "head", "h1").styled(0));
        assert_eq!(set_style_plan(&worn, &slots, &loadout, Some(AXE)).unwrap().active, None);

        assert!(apply_set_style(&worn, &slots, &mut loadout, Some(AXE), 2));
        assert_eq!(loadout.get(Some(AXE), "weapon").unwrap().style, 2);
        assert_eq!(loadout.get(Some(AXE), "head").unwrap().style, 0);
        assert_eq!(set_style_plan(&worn, &slots, &loadout, Some(AXE)).unwrap().active, Some(2));
    }

    #[test]
    fn special_effect_category_and_search_filtering_match_hero_and_courier_pools() {
        let pool = sample_effects();
        assert_eq!(effect_category_counts(&pool, true), (43, 8, 35));
        assert_eq!(effect_category_counts(&pool, false), (43, 35, 8));

        assert_eq!(filter_effects(&pool, EffectCategory::All, true, "").len(), 43);
        assert_eq!(filter_effects(&pool, EffectCategory::Primary, true, "").len(), 8);
        assert_eq!(filter_effects(&pool, EffectCategory::Secondary, true, "").len(), 35);

        assert_eq!(filter_effects(&pool, EffectCategory::Primary, false, "").len(), 35);
        assert_eq!(filter_effects(&pool, EffectCategory::Secondary, false, "").len(), 8);

        let gold = filter_effects(&pool, EffectCategory::Primary, true, "  GOLD ");
        assert_eq!(gold.len(), 2);
        assert!(gold.iter().all(|e| !e.for_couriers));

        assert!(filter_effects(&pool, EffectCategory::Primary, true, "ethereal").is_empty());
        assert_eq!(filter_effects(&pool, EffectCategory::Secondary, true, "ethereal").len(), 1);
        assert!(filter_effects(&pool, EffectCategory::All, true, "definitely_missing_fx").is_empty());

        assert_eq!(effect_grid_columns(406.0), 2);
        assert_eq!(effect_grid_columns(600.0), 3);
        assert_eq!(effect_grid_columns(836.0), 4);
    }

    #[test]
    fn long_effect_names_stay_distinguishable_in_the_smallest_cards_with_tags_and_checkmarks() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(420.0, 200.0));
        for selected in [false, true] {
            for name in ["Champion's Aura 2013", "Champion's Aura 2014", "Trail of the Lotus Blossom"] {
                let effect = Effect { id: 1, name: name.into(), for_couriers: true, colorable: true, default_color: None };
                let mut card = Rect::NOTHING;
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    card = effect_choice_card(ui, &effect, selected, true, true, vec2(175.0, EFFECT_ROW_HEIGHT)).rect;
                });
                out.textures_delta.clear();
                let text = out.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == name => Some(t),
                    _ => None,
                }).expect("effect name");
                assert!(!text.galley.elided, "{name}");
                assert!(card.contains_rect(text.galley.rect.translate(text.pos.to_vec2())));
            }
        }
    }

    #[test]
    fn headless_special_effect_card_and_style_selector_interact_and_fit_all_viewports() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);

        let pool = sample_effects();
        let weapon_entry = Entry {
            name: "Battleranger Blade".to_string(),
            styles: vec![
                style_entry(0, "Light", Some("w0.vtex_c")),
                style_entry(1, "Chaotic", Some("w1.vtex_c")),
            ],
            ..entry("w1")
        };
        let onibi_styles: Vec<_> = (0..22).map(|i| style_entry(i, &format!("Upgrade {}", i + 1), Some("onibi.vtex_c"))).collect();
        let onibi_entry = Entry { name: "Onibi".to_string(), styles: onibi_styles, ..entry("c1") };

        let slots = vec![
            Slot { name: "Weapon".to_string(), effects: pool.clone().into(), ..slot("weapon", vec![weapon_entry]) },
            Slot { name: "Courier".to_string(), effects: pool.clone().into(), ..slot("courier", vec![onibi_entry]) },
        ];
        let axe = Hero {
            id: AXE.to_string(),
            name: "Axe".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: vec![set("battleranger", &[("weapon", "w1")])],
            slots,
        };

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut loadout = Loadout::from_picks([Pick::hero(AXE, "weapon", "w1")]);
        let mut pictures = Pictures::new(&ctx);
        let mut row = Row::Sets;
        let mut search = String::new();
        let mut asked = BTreeSet::new();
        let english = Default::default();
        let sample_trail = GlobalTrail { name: Some(Cow::Borrowed("Ethereal Flame (Midas Gold)")), color: Some([255, 202, 21]) };

        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let page = Page {
                hero: Some(&axe),
                slots: &axe.slots,
                loadout: &mut loadout,
                pictures: &mut pictures,
                row: &mut row,
                search: &mut search,
                rarities: &[],
                asked: &mut asked,
                english: &english,
                global_trail: Some(sample_trail.clone()),
            };
            show(ui, page);
        });
        out.textures_delta.clear();

        let mut header_center = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let top = ui.cursor().top();
            special_effect_card(ui, AXE, "sets", &pool, None, true, true, Some(tr!(WholeSetEffectHint)), Some(&sample_trail));
            header_center = pos2(ui.min_rect().left() + 80.0, top + 22.0);
        });
        assert!(!ctx.data(|d| d.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap().open);

        run_click(&ctx, screen, header_center, |ui| {
            special_effect_card(ui, AXE, "sets", &pool, None, true, true, Some(tr!(WholeSetEffectHint)), Some(&sample_trail));
        });
        assert!(ctx.data(|d| d.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap().open, "header click opens browser");

        page_frame(&ctx, screen, Vec::new(), |ui| {
            special_effect_card(ui, AXE, "weapon", &pool, None, true, false, None, None);
        });
        assert!(!ctx.data(|d| d.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap().open, "switching row collapses browser");

        set_effect_browser(&ctx, "sets", true, "frost");
        let mut frost_center = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let before_y = ui.cursor().top();
            let _ = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, Some(tr!(WholeSetEffectHint)), None);
            frost_center = pos2(ui.min_rect().left() + 80.0, ui.cursor().top() - 30.0);
            assert!(frost_center.y > before_y + 80.0);
        });

        let mut clicked_fx = None;
        run_click(&ctx, screen, frost_center, |ui| {
            let action = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, Some(tr!(WholeSetEffectHint)), None);
            if let Some(next) = action.next {
                clicked_fx = Some(next);
                match next {
                    Some((id, style)) => loadout.set_hero_effect_with_style(AXE, Some(id), style),
                    None => loadout.set_hero_effect_with_style(AXE, None, 0),
                }
            }
        });
        assert_eq!(clicked_fx, Some(Some((826, 0))), "clicking Frostbloom selects hero_effect 826");
        assert_eq!(loadout.hero_effect_with_style(AXE), Some((826, 0)));

        clicked_fx = None;
        run_click(&ctx, screen, frost_center, |ui| {
            let action = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, Some(tr!(WholeSetEffectHint)), None);
            if let Some(next) = action.next {
                clicked_fx = Some(next);
                match next {
                    Some((id, style)) => loadout.set_hero_effect_with_style(AXE, Some(id), style),
                    None => loadout.set_hero_effect_with_style(AXE, None, 0),
                }
            }
        });
        assert_eq!(clicked_fx, Some(None), "clicking active effect toggles it off");
        assert_eq!(loadout.hero_effect_with_style(AXE), None);

        loadout.set_hero_effect_with_style(AXE, Some(15), 3);
        set_effect_browser(&ctx, "sets", true, "orbital");
        let mut orbital_center = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let _ = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, Some(tr!(WholeSetEffectHint)), None);
            orbital_center = pos2(ui.min_rect().left() + 80.0, ui.cursor().top() - 30.0);
        });
        run_click(&ctx, screen, orbital_center, |ui| {
            let action = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, Some(tr!(WholeSetEffectHint)), None);
            if let Some(Some((id, style))) = action.next {
                loadout.set_hero_effect_with_style(AXE, Some(id), style);
            }
        });
        assert_eq!(loadout.hero_effect_with_style(AXE), Some((16, 3)), "switching colorable hero FX preserves Prismatic style");

        set_effect_browser(&ctx, "sets", false, "");
        let mut first_prismatic_swatch = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let _ = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, None, None);
            first_prismatic_swatch = pos2(ui.min_rect().left() + 10.0 + 24.0 + 4.0 + 5.0 + 4.0 + 12.0, ui.cursor().top() - 25.0);
        });
        run_click(&ctx, screen, first_prismatic_swatch, |ui| {
            let action = special_effect_card(ui, AXE, "sets", &pool, loadout.hero_effect_with_style(AXE), true, true, None, None);
            if let Some(Some((id, style))) = action.next {
                loadout.set_hero_effect_with_style(AXE, Some(id), style);
            }
        });
        assert_eq!(loadout.hero_effect_with_style(AXE), Some((16, 1)), "clicking Pyroclastic swatch updates hero_effect style to 1");
        loadout.set_hero_effect_with_style(AXE, None, 0);

        set_effect_browser(&ctx, "sets", true, "frost");
        let escape = || egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        page_frame(&ctx, screen, vec![escape()], |ui| {
            special_effect_card(ui, AXE, "sets", &pool, None, true, true, Some(tr!(WholeSetEffectHint)), None);
        });
        let state_after_first = ctx.data(|d| d.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap();
        assert!(state_after_first.open && state_after_first.search.is_empty(), "1st Escape clears search only");

        page_frame(&ctx, screen, vec![escape()], |ui| {
            special_effect_card(ui, AXE, "sets", &pool, None, true, true, Some(tr!(WholeSetEffectHint)), None);
        });
        let state_after_second = ctx.data(|d| d.get_temp::<EffectPickerState>(effect_picker_state_id())).unwrap();
        assert!(!state_after_second.open, "2nd Escape collapses browser");

        set_effect_browser(&ctx, "weapon", true, "ethereal");
        let mut ethereal_center = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let _ = special_effect_card(ui, AXE, "weapon", &pool, None, true, false, None, None);
            ethereal_center = pos2(ui.min_rect().left() + 80.0, ui.cursor().top() - 30.0);
        });
        run_click(&ctx, screen, ethereal_center, |ui| {
            let pick = loadout.get(Some(AXE), "weapon").cloned().unwrap();
            let action = special_effect_card(ui, AXE, "weapon", &pool, pick.effect.map(|id| (id, 0)), true, false, None, None);
            if let Some(next) = action.next {
                loadout.set(pick.with_effect(next.map(|(id, _)| id)));
            }
        });
        assert_eq!(loadout.get(Some(AXE), "weapon").unwrap().effect, Some(15), "slot special effect writes Pick.effect");

        loadout.set_hero_effect_with_style(AXE, Some(15), 3);
        loadout.set(Pick::hero(AXE, "courier", "c1").styled(10).with_effect(Some(15)));
        let mut trail_styles = vec![StyleEntry { index: 0, name: "Default".to_string(), picture: None, color: Some([255, 120, 50]) }];
        for c in trails::PRISMATIC_COLORS {
            trail_styles.push(StyleEntry { index: c.index, name: c.name.to_string(), picture: None, color: Some(c.rgb) });
        }
        let flame = Entry { name: "Ethereal Flame".to_string(), styles: trail_styles, ..entry("ethereal_flame") };
        let world_slots = vec![
            Slot { name: "Walk trail".to_string(), ..slot(trails::SLOT, vec![flame]) },
            Slot { name: "Emblem".to_string(), ..slot(dme_core::effects::EMBLEM_SLOT, vec![entry("638")]) },
            Slot { name: "Courier".to_string(), ..slot("courier", vec![entry("c1")]) },
        ];
        loadout.set(Pick::world(trails::SLOT, "ethereal_flame").styled(3));

        for theme_mode in [theme::Theme::Night, theme::Theme::Day] {
            theme::apply(&ctx, theme_mode);
            for (win_w, win_h) in [(760.0_f32, 560.0_f32), (1280.0, 820.0)] {
                let content_w = win_w - 108.0;
                let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(content_w, win_h - 140.0));
                for (test_row, row_key) in [(Row::Sets, "sets"), (Row::Slot("courier".to_string()), "courier")] {
                    for (open, fx_search) in [(false, ""), (true, ""), (true, "flame")] {
                        set_effect_browser(&ctx, row_key, open, fx_search);
                        let mut active_row = test_row.clone();
                        let mut overflow = 0.0_f32;
                        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
                            let right_limit = ui.max_rect().right();
                            let page = Page {
                                hero: Some(&axe),
                                slots: &axe.slots,
                                loadout: &mut loadout,
                                pictures: &mut pictures,
                                row: &mut active_row,
                                search: &mut search,
                                rarities: &[],
                                asked: &mut asked,
                                english: &english,
                                global_trail: Some(sample_trail.clone()),
                            };
                            show(ui, page);
                            overflow = ui.min_rect().right() - right_limit;
                        });
                        out.textures_delta.clear();
                        assert!(
                            overflow <= 0.5,
                            "loadout overflowed at {win_w}x{win_h} theme={theme_mode:?} row={row_key} open={open} search={fx_search:?}: overflow={overflow}px"
                        );
                    }
                }
                let mut world_row = Row::Sets;
                let mut world_overflow = 0.0_f32;
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
                    let right_limit = ui.max_rect().right();
                    let page = Page {
                        hero: None,
                        slots: &world_slots,
                        loadout: &mut loadout,
                        pictures: &mut pictures,
                        row: &mut world_row,
                        search: &mut search,
                        rarities: &[],
                        asked: &mut asked,
                        english: &english,
                        global_trail: None,
                    };
                    show(ui, page);
                    world_overflow = ui.min_rect().right() - right_limit;
                });
                out.textures_delta.clear();
                assert_eq!(world_row, Row::Slot(trails::SLOT.to_string()), "World lands immediately on Walk trail");
                assert!(world_overflow <= 0.5, "World trails overflowed at {win_w}x{win_h} theme={theme_mode:?}: {world_overflow}px");
            }
        }
        theme::apply(&ctx, theme::Theme::Night);

        let mut pill_center = Pos2::ZERO;
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let top = ui.cursor().top();
            let resp = global_trail_shortcut_pill(ui, &sample_trail, 400.0);
            pill_center = resp.rect.center();
            assert!(pill_center.y >= top);
        });
        let mut jumped = false;
        run_click(&ctx, screen, pill_center, |ui| {
            if global_trail_shortcut_pill(ui, &sample_trail, 400.0).clicked() {
                jumped = true;
            }
        });
        assert!(jumped, "clicking Global trail shortcut triggers navigation");

        loadout.set(Pick::hero(AXE, "weapon", "w1"));
        loadout.set_hero_effect_with_style(AXE, Some(15), 13);
        reset_to_default_look(&mut loadout, AXE);
        assert!(loadout.get(Some(AXE), "weapon").is_none(), "worn picks cleared");
        assert_eq!(loadout.hero_effect_with_style(AXE), Some((15, 13)), "hero_effect and Prismatic style preserved");

        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::ZERO), ..Default::default() }, |ui| {
            let mut active_row = Row::Sets;
            let page = Page {
                hero: Some(&axe),
                slots: &axe.slots,
                loadout: &mut loadout,
                pictures: &mut pictures,
                row: &mut active_row,
                search: &mut search,
                rarities: &[],
                asked: &mut asked,
                english: &english,
                global_trail: Some(sample_trail.clone()),
            };
            show(ui, page);
        });
        out.textures_delta.clear();

        let measure_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 200.0));
        page_frame(&ctx, measure_rect, Vec::new(), |ui| {
            for language in crate::lang::LANGUAGES {
                let all = crate::lang::fill_in(language, crate::lang::text_in(language, crate::lang::T::AllCount), &[("count", &43)]);
                let hero = crate::lang::fill_in(language, crate::lang::text_in(language, crate::lang::T::HeroEffectsCount), &[("count", &8)]);
                let courier = crate::lang::fill_in(language, crate::lang::text_in(language, crate::lang::T::CourierEffectsCount), &[("count", &35)]);
                let special = crate::lang::fill_in(language, crate::lang::text_in(language, crate::lang::T::SpecialEffectsCount), &[("count", &8)]);
                let hero_tabs_w = effect_tab_width(ui, &all) + effect_tab_width(ui, &hero) + effect_tab_width(ui, &courier) + 12.0;
                let courier_tabs_w = effect_tab_width(ui, &all) + effect_tab_width(ui, &courier) + effect_tab_width(ui, &special) + 12.0;
                assert!(hero_tabs_w <= 400.0, "hero tabs too wide for 760px in {}: {hero_tabs_w}px", language.code);
                assert!(courier_tabs_w <= 400.0, "courier tabs too wide for 760px in {}: {courier_tabs_w}px", language.code);
            }
        });
    }

    #[test]
    fn the_last_equipped_style_is_visible_on_entry_in_the_strip_and_the_short_window_menu() {
        use egui::epaint::Shape;
        for height in [520.0, 350.0] {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx, false);
            let mut pictures = Pictures::test_inert(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(430.0, height));
            let styles: Vec<_> = (1..=17).map(|index| StyleChoice { index, name: Cow::Owned(format!("Style {index}")), picture: None }).collect();
            let mut draw = |ui: &mut Ui| {
                assert_eq!(style_selector_card(ui, &mut pictures, "courier", StyleKind::Item, &styles, Some(17)), None);
            };
            page_frame(&ctx, screen, Vec::new(), &mut draw);
            if height < 410.0 {
                run_click(&ctx, screen, pos2(53.0, 21.0), &mut draw);
            }
            let mut last = None;
            for _ in 0..24 {
                let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    egui::CentralPanel::no_frame().show(ui, &mut draw);
                });
                last = output.shapes.iter().find_map(|clipped| match &clipped.shape {
                    Shape::Text(text) if text.galley.text() == "Style 17" && text.pos.y > 32.0 => {
                        Some(clipped.clip_rect.contains(text.visual_bounding_rect().center()))
                    }
                    _ => None,
                });
            }
            assert_eq!(last, Some(true), "selected choice below the header at height {height}");
        }
    }

    #[test]
    fn the_arrows_of_the_styles_and_of_the_colors_go_one_back_or_one_on_and_around() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let mut pictures = Pictures::new(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(420.0, 200.0));
        let (back, on) = (pos2(screen.right() - 51.0, 21.0), pos2(screen.right() - 23.0, 21.0));
        let click = |at: Pos2, draw: &mut dyn FnMut(&mut Ui) -> Option<u32>| {
            let mut chosen = None;
            page_frame(&ctx, screen, Vec::new(), |ui| assert_eq!(draw(ui), None));
            run_click(&ctx, screen, at, |ui| chosen = chosen.or(draw(ui)));
            chosen
        };
        let styles = [0, 3, 5].map(|index| StyleChoice { index, name: Cow::Owned(format!("Style {index}")), picture: None });
        for (active, before, after) in [(Some(0), 5, 3), (Some(5), 3, 0), (None, 5, 0)] {
            for (at, wanted) in [(back, before), (on, after)] {
                let chosen = click(at, &mut |ui| style_selector_card(ui, &mut pictures, "styles", StyleKind::Set, &styles, active));
                assert_eq!(chosen, Some(wanted), "from {active:?}");
            }
        }
        let colors = hero_effect_swatches(&sample_effects()[8]);
        for (active, before, after) in [(0, 16, 1), (16, 15, 0), (99, 16, 1)] {
            for (at, wanted) in [(back, before), (on, after)] {
                let chosen = click(at, &mut |ui| prismatic_color_card(ui, "colors", &colors, active));
                assert_eq!(chosen, Some(wanted), "from {active}");
            }
        }
    }

    #[test]
    fn the_title_and_the_search_box_of_a_slot_stay_inside_at_every_width() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        for title in ["Head", "Ability effects: Berserker's Call"] {
            for note in [None, Some("note")] {
                for wide in (240..800).step_by(5) {
                    let screen = Rect::from_min_size(Pos2::ZERO, vec2(wide as f32, 80.0));
                    let (mut search, mut beside) = (Rect::NOTHING, Rect::NOTHING);
                    let overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                        slot_title_bar(ui, title, note, &mut String::new(), "Search");
                        search = ui.ctx().read_response(search_id()).unwrap().rect;
                    });
                    assert!(overflow <= 0.5, "{title:?} runs over by {overflow}px at {wide}");
                    page_frame(&ctx, screen, Vec::new(), |ui| title_bar(ui, title, note, None, |ui| beside = ui.max_rect()));
                    assert!(search.left() == screen.left() || search.left() > beside.left(), "{title:?} at {wide}: the box is {search:?} in {beside:?}");
                }
            }
        }
    }
}
