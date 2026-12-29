use std::borrow::Cow;

use dme_core::catalog::{Effect, Entry, Hero, Set, Slot};
use dme_core::loadout::Loadout;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::{dim, effect_search_id, rarity, search_id, tiles::{self, WHOLE, fit}, widgets};
use super::{
    ColorSwatch, EffectCategory, Page, Row, SetStylePlan, StyleChoice, StyleKind, apply_set_style, choice_colors, choice_head, clear_cross,
    clear_other_personas, effect_category_counts, effect_category_tab, effect_choice_card, effect_color, effect_grid_columns, effect_in_words,
    equip_persona_for, filter_effects, gaps_note, has_distinct_pictures, hero_effect_swatches, hero_effects_pool, is_color_styles,
    make_way, paint_color_dot, paint_sparkle, pick_of, prismatic_swatch_strip, rgb_color, set_gaps_note, set_style_plan,
    step_style_index, style_compact_pill, style_visual_card, worn_set,
};
use crate::pictures::{self, Found, Pictures};
use crate::theme;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PreviewTarget {
    Set(String),
    Item(String),
}

impl Default for PreviewTarget {
    fn default() -> Self {
        Self::Item(String::new())
    }
}

#[derive(Clone, Debug, Default)]
struct PreviewState {
    owner: String,
    row: String,
    target: PreviewTarget,
    style: u32,
    compare_style: Option<u32>,
    focused_piece: Option<String>,
    effect: Option<(u32, u32)>,
    effect_touched: bool,
    effect_open: bool,
    effect_search: String,
    effect_category: EffectCategory,
    just_opened: bool,
}

fn preview_state_id() -> egui::Id {
    egui::Id::unique("cosmetic preview modal state")
}

fn preview_modal_id() -> egui::Id {
    egui::Id::unique("cosmetic preview modal")
}

fn preview_effect_search_id() -> egui::Id {
    egui::Id::unique("cosmetic preview effect search")
}

fn owner_key(hero: Option<&Hero>) -> &str {
    hero.map_or("world", |hero| hero.id.as_str())
}

fn row_key(row: &Row) -> &str {
    match row {
        Row::Sets => "sets",
        Row::Slot(id) => id.as_str(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArtProvenance {
    Direct,
    TrueStyle,
    PieceStyleFallback,
    SharedStyleFallback,
    Representative,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ArtCandidate {
    pub path: String,
    pub provenance: ArtProvenance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ResolvedArt {
    Ready {
        texture: egui::TextureId,
        size: Vec2,
        provenance: ArtProvenance,
    },
    Loading,
    Missing,
}

pub(super) fn open_set(ctx: &egui::Context, hero: &Hero, slots: &[Slot], loadout: &Loadout, set: &Set) {
    let hero_id = Some(hero.id.as_str());
    let plan = set_style_plan(set, slots, loadout, hero_id);
    let worn = loadout.wears(&set.pieces);
    let style = match plan.as_ref() {
        Some(plan) if worn => plan.active.or_else(|| plan.choices.first().map(|c| c.index)).unwrap_or(0),
        Some(plan) => plan.choices.first().map_or(0, |c| c.index),
        None => 0,
    };
    let state = PreviewState {
        owner: hero.id.clone(),
        row: "sets".to_string(),
        target: PreviewTarget::Set(set.key.clone()),
        style,
        compare_style: None,
        focused_piece: None,
        effect: loadout.hero_effect_with_style(&hero.id),
        effect_touched: false,
        effect_open: false,
        effect_search: String::new(),
        effect_category: EffectCategory::All,
        just_opened: true,
    };
    ctx.data_mut(|data| data.insert_temp(preview_state_id(), state));
}

pub(super) fn open_item(ctx: &egui::Context, hero: Option<&Hero>, slot: &Slot, loadout: &Loadout, entry: &Entry) {
    let hero_id = hero.map(|h| h.id.as_str());
    let current = loadout.get(hero_id, &slot.id);
    let picked = current.filter(|pick| pick.item == entry.id);
    let style = match picked {
        Some(pick) => pick.style,
        None if slot.is_for_trails() => current.filter(|p| p.style > 0 && entry.has_style(p.style)).map_or_else(|| entry.first_style(), |p| p.style),
        None => entry.first_style(),
    };
    let effect = match picked {
        Some(pick) => pick.effective_effect().filter(|&id| slot.effect(id).is_some()).map(|id| (id, 0)),
        None => current.and_then(|pick| pick.effect).filter(|&id| slot.effect(id).is_some()).map(|id| (id, 0)),
    };
    let state = PreviewState {
        owner: owner_key(hero).to_string(),
        row: slot.id.clone(),
        target: PreviewTarget::Item(entry.id.clone()),
        style,
        compare_style: None,
        focused_piece: None,
        effect,
        effect_touched: false,
        effect_open: false,
        effect_search: String::new(),
        effect_category: EffectCategory::All,
        just_opened: true,
    };
    ctx.data_mut(|data| data.insert_temp(preview_state_id(), state));
}

pub(super) fn tile_inspect_button(ui: &mut Ui, tile_response: &egui::Response, look: tiles::Look) -> bool {
    const PAD: f32 = 8.0;
    const BTN: f32 = 22.0;
    let well = Rect::from_min_size(tile_response.rect.min + vec2(PAD, PAD), look.picture);
    let btn = Rect::from_min_size(pos2(well.right() - BTN - 4.0, well.bottom() - BTN - 8.0), vec2(BTN, BTN));
    let response = ui.interact(btn, tile_response.id.with("inspect"), Sense::click());
    if ui.is_rect_visible(btn) {
        let painter = ui.painter();
        let round = CornerRadius::same(6);
        let tile_lit = tile_response.hovered();
        let btn_lit = response.hovered();
        let (fill, border, ink) = if btn_lit {
            (Color32::from_black_alpha(230), Stroke::new(1.3, theme::accent()), Color32::WHITE)
        } else if tile_lit {
            (Color32::from_black_alpha(200), Stroke::new(1.0, Color32::from_white_alpha(120)), Color32::from_white_alpha(235))
        } else {
            (Color32::from_black_alpha(145), Stroke::new(1.0, Color32::from_white_alpha(48)), Color32::from_white_alpha(185))
        };
        painter.rect_filled(btn, round, fill);
        painter.rect_stroke(btn, round, border, StrokeKind::Inside);
        paint_magnifier(painter, btn.center(), 4.3, ink);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(PreviewHint)).clicked()
}

fn paint_magnifier(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let lens = center + vec2(-1.4, -1.4);
    let stroke = Stroke::new(1.5, color);
    painter.circle_stroke(lens, radius, stroke);
    let dir = vec2(std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2);
    painter.line_segment([lens + dir * radius, lens + dir * (radius + 4.0)], Stroke::new(1.8, color));
}

pub(super) fn full_size_variant(path: &str) -> Option<String> {
    path.strip_suffix("_small_png.vtex_c").map(|stem| format!("{stem}_png.vtex_c"))
}

pub(super) fn set_style_portrait(path: &str, style: u32) -> Option<String> {
    if style == 0 || !path.contains("econ/sets/") {
        return None;
    }
    let stem = path.strip_suffix("_small_png.vtex_c").or_else(|| path.strip_suffix("_png.vtex_c"))?;
    let base = match stem.rsplit_once("_style_") {
        Some((prefix, num)) if !prefix.is_empty() && !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => prefix,
        _ => stem,
    };
    Some(format!("{base}_style_{style}_png.vtex_c"))
}

fn set_piece_style_picture<'a>(set: &Set, slots: &'a [Slot], style: u32) -> Option<&'a str> {
    set.pieces.iter().find_map(|piece| {
        let slot = slots.iter().find(|s| s.id == piece.slot)?;
        let entry = slot.entry(&piece.item)?;
        if entry.styles.len() < 2 {
            return None;
        }
        let first_pic = entry.styles.first().and_then(|s| s.picture.as_deref()).or(entry.picture.as_deref());
        let found = entry.styles.iter().find(|s| s.index == style)?;
        let pic = found.picture.as_deref()?;
        (Some(pic) != first_pic && Some(pic) != entry.picture.as_deref()).then_some(pic)
    })
}

fn push_candidate(out: &mut Vec<ArtCandidate>, raw_path: String, provenance: ArtProvenance) {
    let key = pictures::large(&raw_path);
    if !out.iter().any(|c| c.path == key) {
        out.push(ArtCandidate { path: key, provenance });
    }
}

pub(super) fn set_art_candidates(set: &Set, slots: &[Slot], style: u32, has_multi_styles: bool) -> Vec<ArtCandidate> {
    let mut out = Vec::new();
    let pic = set.picture.as_deref();
    let is_set_portrait = pic.is_some_and(|p| p.contains("econ/sets/"));

    if has_multi_styles && style > 0 {
        if let Some(style_pic) = pic.and_then(|p| set_style_portrait(p, style)) {
            push_candidate(&mut out, style_pic, ArtProvenance::TrueStyle);
        }
        if let Some(piece_pic) = set_piece_style_picture(set, slots, style) {
            push_candidate(&mut out, piece_pic.to_string(), ArtProvenance::PieceStyleFallback);
        }
        if let Some(p) = pic {
            if let Some(full) = full_size_variant(p) {
                push_candidate(&mut out, full, ArtProvenance::SharedStyleFallback);
            }
            push_candidate(&mut out, p.to_string(), ArtProvenance::SharedStyleFallback);
        }
    } else if let Some(p) = pic {
        let prov = if !is_set_portrait {
            ArtProvenance::Representative
        } else if has_multi_styles {
            ArtProvenance::TrueStyle
        } else {
            ArtProvenance::Direct
        };
        if let Some(full) = full_size_variant(p) {
            push_candidate(&mut out, full, prov);
        }
        push_candidate(&mut out, p.to_string(), prov);
    }

    if out.is_empty()
        && let Some(piece_pic) = set.pieces.iter().find_map(|piece| {
            let entry = slots.iter().find(|s| s.id == piece.slot)?.entry(&piece.item)?;
            entry.in_style(style).1.or(entry.picture.as_deref())
        })
    {
        let prov = if has_multi_styles && style > 0 { ArtProvenance::SharedStyleFallback } else { ArtProvenance::Representative };
        push_candidate(&mut out, piece_pic.to_string(), prov);
    }
    out
}

pub(super) fn item_art_candidates(slot: &Slot, entry: &Entry, style: u32) -> Vec<ArtCandidate> {
    let mut out = Vec::new();
    let color_trail = slot.is_for_trails() && is_color_styles(&entry.styles);
    let is_event = slot.is_for_an_event();
    let has_multi_styles = entry.styles.len() > 1 && !color_trail;
    let distinct = has_multi_styles && has_distinct_pictures(entry.styles.iter().map(|s| s.picture.as_deref().or(entry.picture.as_deref())));
    let first_pic = entry.styles.first().and_then(|s| s.picture.as_deref()).or(entry.picture.as_deref());
    let selected_pic = entry.styles.iter().find(|s| s.index == style).and_then(|s| s.picture.as_deref()).or(entry.picture.as_deref());

    let prov = if color_trail || is_event {
        ArtProvenance::Representative
    } else if has_multi_styles {
        if distinct && (style == entry.first_style() || selected_pic != first_pic) {
            ArtProvenance::TrueStyle
        } else {
            ArtProvenance::SharedStyleFallback
        }
    } else {
        ArtProvenance::Direct
    };

    if let Some(p) = selected_pic {
        if let Some(full) = full_size_variant(p) {
            push_candidate(&mut out, full, prov);
        }
        push_candidate(&mut out, p.to_string(), prov);
    }
    if let Some(base) = entry.picture.as_deref()
        && Some(base) != selected_pic
    {
        let fallback_prov = if has_multi_styles { ArtProvenance::SharedStyleFallback } else { ArtProvenance::Representative };
        if let Some(full) = full_size_variant(base) {
            push_candidate(&mut out, full, fallback_prov);
        }
        push_candidate(&mut out, base.to_string(), fallback_prov);
    }
    out
}

pub(super) fn resolve_candidates(pictures: &mut Pictures, candidates: &[ArtCandidate]) -> ResolvedArt {
    for candidate in candidates {
        match pictures.find(&candidate.path) {
            Found::Ready(texture, size) => return ResolvedArt::Ready { texture, size, provenance: candidate.provenance },
            Found::Coming => return ResolvedArt::Loading,
            Found::Missing => continue,
        }
    }
    ResolvedArt::Missing
}

pub(super) fn show_modal(ui: &mut Ui, page: &mut Page<'_>) -> bool {
    let ctx = ui.ctx().clone();
    let Some(mut state) = ctx.data(|data| data.get_temp::<PreviewState>(preview_state_id())) else {
        return false;
    };
    let expected_owner = owner_key(page.hero);
    let expected_row = row_key(page.row).to_string();
    if state.owner != expected_owner || state.row != expected_row {
        ctx.data_mut(|data| data.remove_temp::<PreviewState>(preview_state_id()));
        return false;
    }

    if std::mem::take(&mut state.just_opened) {
        ctx.memory_mut(|memory| {
            for id in [search_id(), effect_search_id()] {
                if memory.has_focus(id) {
                    memory.surrender_focus(id);
                }
            }
        });
    }

    let valid = match &state.target {
        PreviewTarget::Set(key) => page.hero.is_some_and(|hero| hero.sets.iter().any(|s| s.key == *key)),
        PreviewTarget::Item(id) => matches!(page.row, Row::Slot(_))
            && page.slots.iter().find(|s| s.id == expected_row).is_some_and(|slot| slot.entry(id).is_some()),
    };
    if !valid {
        ctx.data_mut(|data| data.remove_temp::<PreviewState>(preview_state_id()));
        return false;
    }

    if !egui::Popup::is_any_open(&ctx) && state.effect_open {
        let esc = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if esc {
            if !state.effect_search.is_empty() {
                state.effect_search.clear();
            } else {
                state.effect_open = false;
                ctx.memory_mut(|memory| {
                    if memory.has_focus(preview_effect_search_id()) {
                        memory.surrender_focus(preview_effect_search_id());
                    }
                });
            }
        }
    }

    let screen = ctx.content_rect();
    let modal_inner_w = (screen.width() - 64.0).clamp(260.0, 860.0);
    let body_max_h = (screen.height() - 195.0).clamp(140.0, 580.0);

    let mut close_clicked = false;
    let mut commit_clicked = false;
    let frame = egui::Frame::new()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(16, 12));

    let shown = egui::Modal::new(preview_modal_id()).frame(frame).show(&ctx, |ui| {
        ui.set_width(modal_inner_w);
        match state.target.clone() {
            PreviewTarget::Set(key) => {
                if let Some(hero) = page.hero
                    && let Some(set) = hero.sets.iter().find(|s| s.key == key)
                {
                    let res = draw_set_preview(ui, page, hero, set, &mut state, modal_inner_w, body_max_h);
                    close_clicked |= res.close;
                    commit_clicked |= res.commit;
                }
            }
            PreviewTarget::Item(id) => {
                if let Some(slot) = page.slots.iter().find(|s| s.id == expected_row)
                    && let Some(entry) = slot.entry(&id)
                {
                    let res = draw_item_preview(ui, page, slot, entry, &mut state, modal_inner_w, body_max_h);
                    close_clicked |= res.close;
                    commit_clicked |= res.commit;
                }
            }
        }
    });

    let mut changed = false;
    if commit_clicked {
        changed = commit_preview(page, &state);
        ctx.data_mut(|data| data.remove_temp::<PreviewState>(preview_state_id()));
    } else if close_clicked || (!egui::Popup::is_any_open(&ctx) && shown.should_close()) {
        ctx.data_mut(|data| data.remove_temp::<PreviewState>(preview_state_id()));
    } else {
        ctx.data_mut(|data| data.insert_temp(preview_state_id(), state));
    }
    changed
}

#[derive(Default)]
struct ModalButtons {
    close: bool,
    commit: bool,
}

fn commit_preview(page: &mut Page<'_>, state: &PreviewState) -> bool {
    match &state.target {
        PreviewTarget::Set(key) => {
            let Some(hero) = page.hero else { return false };
            let Some(set) = hero.sets.iter().find(|s| s.key == *key) else { return false };
            let hero_id = Some(hero.id.as_str());
            let worn = page.loadout.wears(&set.pieces);
            let mut changed = false;
            if !worn {
                page.loadout.put_set(&set.pieces, hero.sets.iter().map(|s| s.pieces.as_slice()));
                for piece in &set.pieces {
                    clear_other_personas(page.loadout, piece, page.slots);
                    equip_persona_for(page.loadout, &hero.id, &piece.slot, page.slots);
                    if let Some(slot) = page.slots.iter().find(|slot| slot.id == piece.slot) {
                        make_way(page.loadout, slot);
                    }
                }
                changed = true;
            }
            if set_style_plan(set, page.slots, page.loadout, hero_id).is_some() {
                changed |= apply_set_style(set, page.slots, page.loadout, hero_id, state.style);
            }
            if state.effect_touched && page.loadout.hero_effect_with_style(&hero.id) != state.effect {
                match state.effect {
                    Some((id, style)) => page.loadout.set_hero_effect_with_style(&hero.id, Some(id), style),
                    None => page.loadout.set_hero_effect_with_style(&hero.id, None, 0),
                }
                changed = true;
            }
            changed
        }
        PreviewTarget::Item(id) => {
            let row_id = row_key(page.row);
            let Some(slot) = page.slots.iter().find(|s| s.id == row_id) else { return false };
            if slot.is_preview_only() {
                return false;
            }
            let Some(entry) = slot.entry(id) else { return false };
            let hero_id = page.hero.map(|h| h.id.as_str());
            let current = page.loadout.get(hero_id, &slot.id).cloned();
            let already = current.as_ref().filter(|p| p.item == entry.id);
            let mut pick = match already {
                Some(existing) => existing.clone(),
                None => pick_of(hero_id, slot, entry, current.as_ref()),
            };
            if !entry.styles.is_empty() && entry.has_style(state.style) {
                pick = pick.styled(state.style);
            }
            if !slot.effects.is_empty() && state.effect_touched {
                let choice = state.effect.map(|(fx, _)| fx).or_else(|| pick.default_courier_effect().map(|_| 0));
                pick = pick.with_effect(choice);
            }
            if already.is_some_and(|existing| *existing == pick) {
                return false;
            }
            clear_other_personas(page.loadout, &pick, page.slots);
            if let Some(hero) = hero_id {
                equip_persona_for(page.loadout, hero, &slot.id, page.slots);
            }
            page.loadout.set(pick);
            make_way(page.loadout, slot);
            true
        }
    }
}

fn modal_header(ui: &mut Ui, title: &str, subtitle: &str, rarity_info: Option<(&str, Color32)>, width: f32) -> bool {
    let mut closed = false;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let close_rect = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(26.0, 26.0));
    if clear_cross(ui, close_rect, ui.make_persistent_id("preview_close_x"), 5.0, 1.8, theme::text_dim(), tr!(Close)).clicked() {
        closed = true;
    }
    let title_room = (close_rect.left() - rect.left() - 8.0).max(0.0);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let galley = widgets::ellipsized_galley(&painter, title, theme::heavy(19.0), theme::text(), title_room, 1);
        let elided = galley.elided;
        let size = galley.size();
        painter.galley(pos2(rect.left(), rect.center().y - size.y / 2.0), galley, theme::text());
        if elided {
            let text_rect = Rect::from_min_size(rect.min, vec2(size.x, rect.height()));
            ui.interact(text_rect, ui.make_persistent_id("preview_title_tip"), Sense::hover()).on_hover_text(title);
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.label(dim(subtitle).small());
        if let Some((rarity_name, color)) = rarity_info {
            rarity_tag(ui, rarity_name, color);
        }
    });
    ui.add_space(6.0);
    closed
}

fn rarity_tag(ui: &mut Ui, name: &str, color: Color32) {
    let text = ui.painter().layout_no_wrap(name.to_string(), theme::heavy(theme::SMALL - 0.5), color);
    let (rect, _) = ui.allocate_exact_size(vec2(text.size().x + 22.0, 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(10);
        painter.rect_filled(rect, round, color.gamma_multiply(if theme::is_day() { 0.14 } else { 0.18 }));
        painter.rect_stroke(rect, round, Stroke::new(1.0, color.gamma_multiply(0.5)), StrokeKind::Inside);
        painter.circle_filled(pos2(rect.left() + 9.0, rect.center().y), 3.5, color);
        painter.galley(pos2(rect.left() + 16.0, rect.center().y - text.size().y / 2.0), text, color);
    }
}

fn primary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label).strong().color(Color32::WHITE)).fill(theme::calm())
}

fn modal_footer(ui: &mut Ui, width: f32, preview_only: bool, already_equipped: bool, has_changes: bool) -> ModalButtons {
    let (sep, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    ui.painter().line_segment([sep.left_center(), sep.right_center()], Stroke::new(1.0, theme::line()));

    let mut out = ModalButtons::default();
    let note = if preview_only {
        None
    } else if already_equipped && !has_changes {
        Some(tr!(PreviewAlreadyEquippedNote))
    } else if !already_equipped {
        Some(tr!(PreviewUnchangedNote))
    } else {
        None
    };

    ui.horizontal(|ui| {
        ui.set_width(width);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !preview_only {
                let (label, enabled) = if !already_equipped {
                    (tr!(PreviewEquip), true)
                } else if has_changes {
                    (tr!(PreviewApply), true)
                } else {
                    (tr!(PreviewEquipped), false)
                };
                if ui.add_enabled(enabled, primary_button(label)).clicked() {
                    out.commit = true;
                }
            }
            let cancel_label = if preview_only || (already_equipped && !has_changes) { tr!(Close) } else { tr!(KeepAsItIs) };
            if ui.button(cancel_label).clicked() {
                out.close = true;
            }
            if let Some(note) = note {
                let room = ui.available_width().max(0.0);
                if room >= 120.0 {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.set_max_width(room);
                        ui.add(egui::Label::new(dim(note).small()).wrap_mode(egui::TextWrapMode::Wrap));
                    });
                }
            }
        });
    });
    out
}

fn handle_style_arrow_keys(ctx: &egui::Context, choices: &[StyleChoice<'_>], state: &mut PreviewState) {
    if choices.len() < 2 || egui::Popup::is_any_open(ctx) || ctx.egui_wants_keyboard_input() {
        return;
    }
    let delta = if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)) {
        Some(-1)
    } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)) {
        Some(1)
    } else {
        None
    };
    if let Some(delta) = delta
        && let Some(next) = step_style_index(choices, Some(state.style), delta)
    {
        select_primary_style(choices, state, next);
    }
}

fn select_primary_style(choices: &[StyleChoice<'_>], state: &mut PreviewState, next: u32) {
    let prev = state.style;
    state.style = next;
    if state.compare_style == Some(next) {
        state.compare_style = if prev != next { Some(prev) } else { step_style_index(choices, Some(next), 1) };
    }
}

fn artwork_stage_panel(
    ui: &mut Ui,
    resolved: ResolvedArt,
    room: Vec2,
    band: Option<Color32>,
    heading: Option<&str>,
    accent_border: bool,
) {
    let (well, _) = ui.allocate_exact_size(room, Sense::hover());
    let has_art = matches!(resolved, ResolvedArt::Ready { .. } | ResolvedArt::Loading);
    tiles::paint_well(ui.painter(), well, 8, has_art);
    match resolved {
        ResolvedArt::Ready { texture, size, .. } => {
            let fitted = fit(size, well.shrink(4.0));
            ui.painter().image(texture, fitted, WHOLE, Color32::WHITE);
            if let Some(color) = band {
                tiles::rarity_band(ui.painter(), well, color, 8);
            }
        }
        ResolvedArt::Loading => {
            let spinner_rect = Rect::from_center_size(well.center() - vec2(0.0, 12.0), vec2(26.0, 26.0));
            ui.put(spinner_rect, egui::Spinner::new().size(22.0).color(theme::accent_text()));
            ui.painter().text(
                well.center() + vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                tr!(PreviewLoading),
                FontId::proportional(theme::SMALL),
                Color32::from_gray(205),
            );
        }
        ResolvedArt::Missing => {
            let icon_rect = Rect::from_center_size(well.center() - vec2(0.0, 14.0), vec2(28.0, 22.0));
            let muted = theme::text_dim();
            ui.painter().rect_stroke(icon_rect, CornerRadius::same(4), Stroke::new(1.4, muted), StrokeKind::Inside);
            ui.painter().line_segment([icon_rect.left_bottom() + vec2(4.0, -4.0), icon_rect.right_top() + vec2(-4.0, 4.0)], Stroke::new(1.4, muted));
            ui.painter().text(
                well.center() + vec2(0.0, 12.0),
                Align2::CENTER_CENTER,
                tr!(PreviewNoImage),
                FontId::proportional(theme::SMALL),
                muted,
            );
        }
    }
    let border = if accent_border { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::line()) };
    ui.painter().rect_stroke(well, CornerRadius::same(8), border, StrokeKind::Inside);

    if let Some(label) = heading {
        ui.add_space(4.0);
        ui.label(RichText::new(label).strong().size(theme::SMALL + 0.5).color(if accent_border { theme::accent_text() } else { theme::text() }));
    }
    if let ResolvedArt::Ready { provenance, .. } = resolved {
        provenance_badge(ui, provenance, room.x);
    }
}

fn provenance_badge(ui: &mut Ui, provenance: ArtProvenance, max_w: f32) {
    let (label, color, fill_alpha) = match provenance {
        ArtProvenance::Direct => return,
        ArtProvenance::TrueStyle => (tr!(PreviewTrueStyle), theme::good(), 0.14),
        ArtProvenance::PieceStyleFallback => (tr!(PreviewPieceStyleArt), theme::accent_text(), 0.14),
        ArtProvenance::SharedStyleFallback => (tr!(PreviewFallbackStyleArt), theme::warn(), 0.14),
        ArtProvenance::Representative => (tr!(PreviewRepresentativeArt), theme::text_dim(), 0.10),
    };
    ui.add_space(4.0);
    let galley = widgets::ellipsized_galley(ui.painter(), label, FontId::proportional(theme::SMALL - 0.5), color, (max_w - 16.0).max(40.0), 2);
    let size = galley.size() + vec2(14.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(size.x.min(max_w), size.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(6);
        painter.rect_filled(rect, round, color.gamma_multiply(fill_alpha));
        painter.rect_stroke(rect, round, Stroke::new(1.0, color.gamma_multiply(0.45)), StrokeKind::Inside);
        let elided = galley.elided;
        painter.galley(rect.min + vec2(7.0, 3.0), galley, color);
        if elided {
            resp.on_hover_text(label);
        }
    }
}

fn prismatic_color_preview_card(ui: &mut Ui, name: &str, rgb: [u8; 3]) {
    egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(vec2(52.0, 32.0), Sense::hover());
                if ui.is_rect_visible(swatch) {
                    let painter = ui.painter();
                    let round = CornerRadius::same(6);
                    painter.rect_filled(swatch, round, theme::well());
                    let color = rgb_color(rgb);
                    painter.rect_filled(swatch.shrink(2.0), CornerRadius::same(5), color.gamma_multiply(0.28));
                    paint_color_dot(painter, swatch.center(), 10.0, rgb);
                    painter.rect_stroke(swatch, round, Stroke::new(1.0, color.gamma_multiply(0.7)), StrokeKind::Inside);
                }
                ui.add_space(4.0);
                let text_w = (inner_w - 64.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(name).strong().size(theme::SMALL + 0.5));
                        ui.label(RichText::new(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])).monospace().size(theme::SMALL - 0.5).color(theme::text_dim()));
                    });
                    ui.add(egui::Label::new(dim(tr!(PreviewColorNote)).small()).wrap_mode(egui::TextWrapMode::Wrap));
                });
            });
        });
}

fn preview_style_section(
    ui: &mut Ui,
    pictures: &mut Pictures,
    salt: impl std::hash::Hash + std::fmt::Debug,
    kind: StyleKind,
    choices: &[StyleChoice<'_>],
    state: &mut PreviewState,
) {
    let base_id = ui.make_persistent_id(("preview_styles", &salt));
    let pos = choices.iter().position(|c| c.index == state.style).unwrap_or(0);
    let total = choices.len();
    let prefix = match kind {
        StyleKind::Item => tr!(StyleOf, n = pos + 1, total),
        StyleKind::Event => tr!(LevelOf, n = pos + 1, total),
        StyleKind::Set => tr!(SetStyleOf, n = pos + 1, total),
    };
    let active_name = choices.get(pos).map_or("", |c| c.name.as_ref());

    egui::Frame::new()
        .fill(theme::card())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);
            if let Some(delta) = choice_head(ui, base_id, &prefix, active_name, None, choices.len() > 1)
                && let Some(next) = step_style_index(choices, Some(state.style), delta)
            {
                select_primary_style(choices, state, next);
            }
            ui.add_space(5.0);
            let visual = has_distinct_pictures(choices.iter().map(|c| c.picture));
            egui::ScrollArea::horizontal()
                .id_salt(("preview_style_strip", &salt))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (i, choice) in choices.iter().enumerate() {
                            let chosen = state.style == choice.index;
                            let resp = if visual {
                                style_visual_card(ui, pictures, i, total, choice, chosen)
                            } else {
                                style_compact_pill(ui, i, choice, chosen)
                            };
                            if resp.clicked() && !chosen {
                                select_primary_style(choices, state, choice.index);
                            }
                        }
                    });
                });
            if choices.len() >= 2 {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let comparing = state.compare_style.is_some();
                    let label = if comparing { tr!(PreviewSingleView) } else { tr!(PreviewCompare) };
                    if ui.small_button(label).clicked() {
                        state.compare_style = if comparing { None } else { step_style_index(choices, Some(state.style), 1) };
                    }
                    ui.label(dim(tr!(PreviewStyleHint)).small());
                });
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn preview_effect_section(
    ui: &mut Ui,
    pool: &[Effect],
    on_a_hero: bool,
    allow_prismatic: bool,
    state: &mut PreviewState,
    avail_h: f32,
) {
    if pool.is_empty() {
        return;
    }
    let active_id = state.effect.map(|(id, _)| id);
    let active_style = state.effect.map_or(0, |(_, s)| s);
    let active_effect = active_id.and_then(|id| pool.iter().find(|e| e.id == id));
    let active_color = active_effect.filter(|_| allow_prismatic).and_then(|e| effect_color(e, active_style));
    let active_label = active_effect.map(|e| {
        if allow_prismatic {
            effect_in_words(e, active_style)
        } else {
            Cow::Borrowed(e.name.as_str())
        }
    });
    let border = if active_effect.is_some() { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::line()) };

    egui::Frame::new()
        .fill(theme::card())
        .stroke(border)
        .corner_radius(CornerRadius::same(theme::ROUND))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(0.0);
            ui.set_width(inner_w);
            let toggle_label = if state.effect_open {
                tr!(HideEffects)
            } else if active_effect.is_some() {
                tr!(ChangeEffect)
            } else {
                tr!(ChooseEffect)
            };
            ui.horizontal(|ui| {
                ui.set_width(inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button(toggle_label).clicked() {
                        state.effect_open = !state.effect_open;
                        if state.effect_open {
                            ui.memory_mut(|m| m.request_focus(preview_effect_search_id()));
                        }
                    }
                    if active_effect.is_some() {
                        let (x_rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        if clear_cross(ui, x_rect, ui.make_persistent_id("preview_fx_clear"), 4.0, 1.6, theme::text_dim(), tr!(RemoveEffect)).clicked() {
                            state.effect = None;
                            state.effect_touched = true;
                        }
                    }
                    let left_room = ui.available_width().max(0.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(left_room, 22.0), Sense::hover());
                    if ui.is_rect_visible(row_rect) {
                        let painter = ui.painter_at(row_rect);
                        paint_sparkle(&painter, pos2(row_rect.left() + 7.0, row_rect.center().y), 5.8, if active_effect.is_some() { theme::accent() } else { theme::text_dim() });
                        let title_left = row_rect.left() + 19.0;
                        let title_room = (row_rect.right() - title_left).max(0.0);
                        let title_galley = widgets::ellipsized_galley(&painter, tr!(SpecialEffect), theme::heavy(13.0), theme::text(), title_room, 1);
                        let mut x = title_left + title_galley.size().x + 6.0;
                        painter.galley(pos2(title_left, row_rect.center().y - title_galley.size().y / 2.0), title_galley, theme::text());
                        if let Some(rgb) = active_color
                            && x + 12.0 <= row_rect.right()
                        {
                            paint_color_dot(&painter, pos2(x + 4.0, row_rect.center().y), 4.0, rgb);
                            x += 12.0;
                        }
                        let val_room = (row_rect.right() - x).max(0.0);
                        if val_room >= 16.0 {
                            let (text, font, ink) = match &active_label {
                                Some(name) => (name.as_ref(), theme::heavy(theme::SMALL), theme::accent_text()),
                                None => (tr!(NoEffect), FontId::proportional(theme::SMALL), theme::text_dim()),
                            };
                            let galley = widgets::ellipsized_galley(&painter, text, font, ink, val_room, 1);
                            painter.galley(pos2(x, row_rect.center().y - galley.size().y / 2.0), galley, ink);
                        }
                    }
                });
            });

            if allow_prismatic && let Some(effect) = active_effect.filter(|e| e.colorable) {
                ui.add_space(6.0);
                let swatches = hero_effect_swatches(effect);
                if let Some(next_style) = prismatic_swatch_strip(ui, &swatches, active_style, None) {
                    state.effect = Some((effect.id, next_style));
                    state.effect_touched = true;
                }
            }

            if state.effect_open {
                ui.add_space(6.0);
                let (div, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
                ui.painter().line_segment([div.left_center(), div.right_center()], Stroke::new(1.0, theme::line().gamma_multiply(0.75)));
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let edit_w = (inner_w - if state.effect_search.is_empty() { 12.0 } else { 42.0 }).clamp(40.0, inner_w);
                    ui.add(egui::TextEdit::singleline(&mut state.effect_search).id(preview_effect_search_id()).hint_text(tr!(SearchEffects)).desired_width(edit_w));
                    if !state.effect_search.is_empty() {
                        let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        if clear_cross(ui, r, ui.make_persistent_id("preview_fx_search_clear"), 4.0, 1.5, theme::text_dim(), tr!(RemoveEffect)).clicked() {
                            state.effect_search.clear();
                        }
                    }
                });
                ui.add_space(4.0);
                let (all_n, primary_n, secondary_n) = effect_category_counts(pool, on_a_hero);
                let all_label = tr!(AllCount, count = all_n);
                let primary_label = if on_a_hero { tr!(HeroEffectsCount, count = primary_n) } else { tr!(CourierEffectsCount, count = primary_n) };
                let secondary_label = if on_a_hero { tr!(CourierEffectsCount, count = secondary_n) } else { tr!(SpecialEffectsCount, count = secondary_n) };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    for (cat, label) in [
                        (EffectCategory::All, all_label.as_str()),
                        (EffectCategory::Primary, primary_label.as_str()),
                        (EffectCategory::Secondary, secondary_label.as_str()),
                    ] {
                        if effect_category_tab(ui, label, state.effect_category == cat) {
                            state.effect_category = cat;
                        }
                    }
                });
                ui.add_space(6.0);

                let filtered = filter_effects(pool, state.effect_category, on_a_hero, &state.effect_search);
                if filtered.is_empty() {
                    ui.label(dim(tr!(NoMatchingEffects)));
                } else {
                    const CARD_GAP: f32 = 6.0;
                    const CARD_H: f32 = 34.0;
                    let grid_w = (inner_w - 14.0).max(0.0);
                    let cols = effect_grid_columns(grid_w).min(2);
                    let card_w = ((grid_w - CARD_GAP * (cols.saturating_sub(1) as f32)) / cols as f32).max(0.0);
                    let rows = filtered.len().div_ceil(cols);
                    let max_h = (avail_h * 0.42).clamp(110.0, 175.0);
                    let show_tag = state.effect_category == EffectCategory::All;
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing = vec2(CARD_GAP, CARD_GAP);
                        egui::ScrollArea::vertical()
                            .id_salt("preview_effect_grid")
                            .max_height(max_h)
                            .auto_shrink([false, true])
                            .show_rows(ui, CARD_H, rows, |ui, visible| {
                                for row in visible {
                                    ui.horizontal(|ui| {
                                        for &effect in &filtered[row * cols..((row + 1) * cols).min(filtered.len())] {
                                            let selected = active_id == Some(effect.id);
                                            if effect_choice_card(ui, effect, selected, show_tag, on_a_hero, vec2(card_w, CARD_H)).clicked() {
                                                state.effect_touched = true;
                                                if selected {
                                                    state.effect = None;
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
                                                    state.effect = Some((effect.id, keep_style));
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                    });
                }
            }
            ui.add_space(4.0);
            ui.add(egui::Label::new(dim(tr!(PreviewEffectNote)).small()).wrap_mode(egui::TextWrapMode::Wrap));
        });
}

#[allow(clippy::too_many_arguments)]
fn compare_stage(
    ui: &mut Ui,
    choices: &[StyleChoice<'_>],
    state: &mut PreviewState,
    width: f32,
    portrait: bool,
    band: Option<Color32>,
    mut resolve_for_style: impl FnMut(u32) -> ResolvedArt,
) {
    let Some(other_style) = state.compare_style else { return };
    let primary_name = choices.iter().find(|c| c.index == state.style).map_or("", |c| c.name.as_ref());
    let other_name = choices.iter().find(|c| c.index == other_style).map_or("", |c| c.name.as_ref());

    let col_w = ((width - 12.0) / 2.0).max(110.0);
    let room_h = if portrait { (col_w * 1.15).clamp(160.0, 280.0) } else { (col_w * 0.66).clamp(110.0, 190.0) };
    let left_art = resolve_for_style(state.style);
    let right_art = resolve_for_style(other_style);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.set_width(col_w);
            artwork_stage_panel(ui, left_art, vec2(col_w, room_h), band, Some(primary_name), true);
        });
        ui.vertical(|ui| {
            ui.set_width(col_w);
            artwork_stage_panel(ui, right_art, vec2(col_w, room_h), band, Some(other_name), false);
            if choices.len() > 2 {
                ui.add_space(4.0);
                let cmp_id = ui.make_persistent_id("preview_compare_head");
                if let Some(delta) = choice_head(ui, cmp_id, tr!(PreviewCompareWith), other_name, None, true)
                    && let Some(mut next) = step_style_index(choices, Some(other_style), delta)
                {
                    if next == state.style {
                        next = step_style_index(choices, Some(next), delta).unwrap_or(next);
                    }
                    state.compare_style = Some(next);
                }
            }
        });
    });
}

fn draw_set_preview(
    ui: &mut Ui,
    page: &mut Page<'_>,
    hero: &Hero,
    set: &Set,
    state: &mut PreviewState,
    width: f32,
    body_max_h: f32,
) -> ModalButtons {
    let hero_id = Some(hero.id.as_str());
    let band = rarity::color(page.rarities, set.rarity);
    let rarity_info = rarity::named(page.rarities, set.rarity);
    let plan: Option<SetStylePlan<'_>> = set_style_plan(set, page.slots, page.loadout, hero_id);
    if let Some(plan) = &plan {
        if !plan.choices.iter().any(|c| c.index == state.style) {
            state.style = plan.choices.first().map_or(0, |c| c.index);
        }
        handle_style_arrow_keys(ui.ctx(), &plan.choices, state);
    } else {
        state.compare_style = None;
    }

    let subtitle = format!("{} · {}", hero.name, tr!(WholeSet));
    let mut buttons = ModalButtons::default();
    buttons.close |= modal_header(ui, &set.name, &subtitle, rarity_info, width);

    let has_multi_styles = plan.as_ref().is_some_and(|p| p.choices.len() > 1);
    let comparing = has_multi_styles && state.compare_style.is_some();
    let hero_fx_pool = hero_effects_pool(page.slots);
    let staged_fx_color = state.effect.and_then(|(id, st)| {
        let fx = hero_fx_pool.iter().find(|e| e.id == id)?;
        Some((effect_in_words(fx, st), effect_color(fx, st)?))
    });

    let resolve_set_view = |pictures: &mut Pictures, focused: Option<&str>, style: u32| -> ResolvedArt {
        if let Some(slot_id) = focused
            && let Some(piece) = set.pieces.iter().find(|p| p.slot == slot_id)
            && let Some(slot) = page.slots.iter().find(|s| s.id == piece.slot)
            && let Some(entry) = slot.entry(&piece.item)
        {
            let piece_style = if entry.has_style(style) { style } else { entry.first_style() };
            let candidates = item_art_candidates(slot, entry, piece_style);
            return resolve_candidates(pictures, &candidates);
        }
        let candidates = set_art_candidates(set, page.slots, style, has_multi_styles);
        resolve_candidates(pictures, &candidates)
    };

    let two_col = !comparing && width >= 580.0;
    let body_w = (width - 14.0).max(200.0);

    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::vertical().id_salt("preview_set_body").max_height(body_max_h).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_width(body_w);
        if comparing && let Some(plan) = &plan {
            let is_portrait = state.focused_piece.is_none() && set.picture.as_deref().is_some_and(|p| p.contains("econ/sets/"));
            let focused_owned = state.focused_piece.clone();
            compare_stage(ui, &plan.choices, state, body_w, is_portrait, band, |st| {
                resolve_set_view(page.pictures, focused_owned.as_deref(), st)
            });
            ui.add_space(8.0);
            set_details_column(ui, page, set, Some(plan), hero_fx_pool, state, body_max_h, staged_fx_color.as_ref());
        } else if two_col {
            let is_portrait = state.focused_piece.is_none() && set.picture.as_deref().is_some_and(|p| p.contains("econ/sets/"));
            let left_w = if is_portrait { (body_w * 0.38).clamp(210.0, 290.0) } else { (body_w * 0.42).clamp(220.0, 320.0) };
            let right_w = (body_w - left_w - 14.0).max(200.0);
            let art_h = if is_portrait { (left_w * 1.48).min((body_max_h - 44.0).max(180.0)) } else { (left_w * 0.67).clamp(150.0, 220.0) };
            let resolved = resolve_set_view(page.pictures, state.focused_piece.as_deref(), state.style);
            let focused_label = state.focused_piece.as_deref().and_then(|slot_id| {
                let piece = set.pieces.iter().find(|p| p.slot == slot_id)?;
                let slot = page.slots.iter().find(|s| s.id == piece.slot)?;
                let entry = slot.entry(&piece.item)?;
                Some(tr!(Piece, slot = slot.name, item = entry.name))
            });

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    artwork_stage_panel(ui, resolved, vec2(left_w, art_h), band, focused_label.as_deref(), false);
                    if let Some((fx_name, rgb)) = &staged_fx_color {
                        ui.add_space(8.0);
                        prismatic_color_preview_card(ui, fx_name.as_ref(), *rgb);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    set_details_column(ui, page, set, plan.as_ref(), hero_fx_pool, state, body_max_h, None);
                });
            });
        } else {
            let is_portrait = state.focused_piece.is_none() && set.picture.as_deref().is_some_and(|p| p.contains("econ/sets/"));
            let art_w = if is_portrait { body_w.min(240.0) } else { body_w.min(340.0) };
            let art_h = if is_portrait { (art_w * 1.35).min(260.0) } else { (art_w * 0.66).min(200.0) };
            let resolved = resolve_set_view(page.pictures, state.focused_piece.as_deref(), state.style);
            ui.vertical_centered(|ui| {
                artwork_stage_panel(ui, resolved, vec2(art_w, art_h), band, None, false);
            });
            ui.add_space(8.0);
            set_details_column(ui, page, set, plan.as_ref(), hero_fx_pool, state, body_max_h, staged_fx_color.as_ref());
        }
    });

    let worn = worn_set(hero, page.loadout).is_some_and(|w| w.key == set.key) || page.loadout.wears(&set.pieces);
    let style_differs = plan.as_ref().is_some_and(|p| p.active != Some(state.style));
    let effect_differs = state.effect_touched && page.loadout.hero_effect_with_style(&hero.id) != state.effect;
    let footer = modal_footer(ui, width, false, worn, style_differs || effect_differs);
    buttons.close |= footer.close;
    buttons.commit |= footer.commit;
    buttons
}

#[allow(clippy::too_many_arguments)]
fn set_details_column(
    ui: &mut Ui,
    page: &mut Page<'_>,
    set: &Set,
    plan: Option<&SetStylePlan<'_>>,
    hero_fx_pool: &[Effect],
    state: &mut PreviewState,
    avail_h: f32,
    inline_color: Option<&(Cow<'_, str>, [u8; 3])>,
) {
    if let Some(plan) = plan {
        preview_style_section(ui, page.pictures, ("set", &set.key), StyleKind::Set, &plan.choices, state);
        ui.add_space(8.0);
    }
    if let Some((fx_name, rgb)) = inline_color {
        prismatic_color_preview_card(ui, fx_name.as_ref(), *rgb);
        ui.add_space(8.0);
    }
    if !hero_fx_pool.is_empty() {
        preview_effect_section(ui, hero_fx_pool, true, true, state, avail_h);
        ui.add_space(8.0);
    }
    if let Some(warning) = set_gaps_note(set, page.slots) {
        ui.label(RichText::new(warning).color(theme::warn()).size(theme::SMALL));
        ui.add_space(6.0);
    }
    if !set.pieces.is_empty() {
        egui::Frame::new()
            .fill(theme::card())
            .stroke(Stroke::new(1.0, theme::line()))
            .corner_radius(CornerRadius::same(theme::ROUND))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let inner_w = ui.available_width().max(0.0);
                ui.set_width(inner_w);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!(PreviewPiecesHeading)).strong().size(theme::SMALL + 0.5));
                    ui.label(dim(tr!(Pieces, count = set.pieces.len())).small());
                    if state.focused_piece.is_some() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(tr!(PreviewFullSet)).clicked() {
                                state.focused_piece = None;
                            }
                        });
                    }
                });
                ui.label(dim(tr!(PreviewPieceInspectHint)).small());
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                for piece in &set.pieces {
                    let Some(slot) = page.slots.iter().find(|s| s.id == piece.slot) else { continue };
                    let Some(entry) = slot.entry(&piece.item) else { continue };
                    let focused = state.focused_piece.as_deref() == Some(piece.slot.as_str());
                    let label = tr!(Piece, slot = slot.name, item = entry.name);
                    let row_h = 26.0;
                    let (rect, resp) = ui.allocate_exact_size(vec2(inner_w, row_h), Sense::click());
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter_at(rect);
                        let (fill, stroke) = choice_colors(focused, resp.hovered());
                        painter.rect_filled(rect, CornerRadius::same(6), fill);
                        let text_room = (rect.width() - 16.0 - if !entry.gaps.is_empty() { 18.0 } else { 0.0 }).max(0.0);
                        let ink = if focused { theme::accent_text() } else { theme::text() };
                        let font = if focused { theme::heavy(theme::SMALL) } else { FontId::proportional(theme::SMALL) };
                        let galley = widgets::ellipsized_galley(&painter, &label, font, ink, text_room, 1);
                        painter.galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, ink);
                        if !entry.gaps.is_empty() {
                            tiles::warning_mark(&painter, pos2(rect.right() - 12.0, rect.center().y));
                        }
                        painter.rect_stroke(rect, CornerRadius::same(6), stroke, StrokeKind::Inside);
                    }
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        state.focused_piece = if focused { None } else { Some(piece.slot.clone()) };
                    }
                }
            });
    }
}

fn draw_item_preview(
    ui: &mut Ui,
    page: &mut Page<'_>,
    slot: &Slot,
    entry: &Entry,
    state: &mut PreviewState,
    width: f32,
    body_max_h: f32,
) -> ModalButtons {
    let hero_id = page.hero.map(|h| h.id.as_str());
    let band = rarity::color(page.rarities, entry.rarity);
    let rarity_info = rarity::named(page.rarities, entry.rarity);
    let color_trail = slot.is_for_trails() && is_color_styles(&entry.styles);
    let choices: Vec<StyleChoice<'_>> = if !color_trail {
        entry
            .styles
            .iter()
            .map(|s| StyleChoice { index: s.index, name: Cow::Borrowed(s.name.as_str()), picture: s.picture.as_deref().or(entry.picture.as_deref()) })
            .collect()
    } else {
        Vec::new()
    };
    let swatches: Vec<ColorSwatch<'_>> = if color_trail {
        entry
            .styles
            .iter()
            .filter_map(|s| Some(ColorSwatch { index: s.index, name: Cow::Borrowed(s.name.as_str()), rgb: s.color?, is_default: s.index == 0 }))
            .collect()
    } else {
        Vec::new()
    };

    if color_trail {
        state.compare_style = None;
        if !swatches.is_empty() && !egui::Popup::is_any_open(ui.ctx()) && !ui.ctx().egui_wants_keyboard_input() {
            let delta = if ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)) {
                Some(-1isize)
            } else if ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)) {
                Some(1isize)
            } else {
                None
            };
            if let Some(delta) = delta {
                let pos = swatches.iter().position(|s| s.index == state.style).unwrap_or(0);
                state.style = swatches[(pos as isize + delta).rem_euclid(swatches.len() as isize) as usize].index;
            }
        }
    } else if !choices.is_empty() {
        if !choices.iter().any(|c| c.index == state.style) {
            state.style = choices[0].index;
        }
        handle_style_arrow_keys(ui.ctx(), &choices, state);
    } else {
        state.compare_style = None;
    }

    let owner_label = page.hero.map_or_else(|| tr!(WorldOwner), |h| h.name.as_str());
    let subtitle = tr!(FoundAt, owner = owner_label, slot = slot.name);
    let mut buttons = ModalButtons::default();
    buttons.close |= modal_header(ui, &entry.name, &subtitle, rarity_info, width);

    let comparing = choices.len() >= 2 && state.compare_style.is_some();
    let two_col = !comparing && width >= 580.0;
    let body_w = (width - 14.0).max(200.0);
    let active_trail_color = color_trail.then(|| {
        let sw = swatches.iter().find(|s| s.index == state.style).or_else(|| swatches.first())?;
        Some((sw.name.as_ref().to_string(), sw.rgb))
    }).flatten();

    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::vertical().id_salt("preview_item_body").max_height(body_max_h).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_width(body_w);
        if comparing {
            compare_stage(ui, &choices, state, body_w, false, band, |st| {
                let cands = item_art_candidates(slot, entry, st);
                resolve_candidates(page.pictures, &cands)
            });
            ui.add_space(8.0);
            item_details_column(ui, page, slot, entry, &choices, &swatches, state, body_max_h, active_trail_color.as_ref());
        } else if two_col {
            let left_w = (body_w * 0.45).clamp(240.0, 360.0);
            let right_w = (body_w - left_w - 14.0).max(200.0);
            let art_h = (left_w * 0.67).clamp(160.0, 240.0);
            let cands = item_art_candidates(slot, entry, state.style);
            let resolved = resolve_candidates(page.pictures, &cands);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    artwork_stage_panel(ui, resolved, vec2(left_w, art_h), band, None, false);
                    if let Some((color_name, rgb)) = &active_trail_color {
                        ui.add_space(8.0);
                        prismatic_color_preview_card(ui, color_name, *rgb);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    item_details_column(ui, page, slot, entry, &choices, &swatches, state, body_max_h, None);
                });
            });
        } else {
            let art_w = body_w.min(340.0);
            let art_h = (art_w * 0.67).clamp(140.0, 210.0);
            let cands = item_art_candidates(slot, entry, state.style);
            let resolved = resolve_candidates(page.pictures, &cands);
            ui.vertical_centered(|ui| {
                artwork_stage_panel(ui, resolved, vec2(art_w, art_h), band, None, false);
            });
            ui.add_space(8.0);
            item_details_column(ui, page, slot, entry, &choices, &swatches, state, body_max_h, active_trail_color.as_ref());
        }
    });

    let current = page.loadout.get(hero_id, &slot.id);
    let already_picked = current.filter(|p| p.item == entry.id);
    let style_differs = already_picked.is_some_and(|p| !entry.styles.is_empty() && p.style != state.style);
    let effect_differs = already_picked.is_some_and(|p| {
        if !state.effect_touched || slot.effects.is_empty() {
            return false;
        }
        let current_eff = p.effective_effect().filter(|&id| slot.effect(id).is_some());
        current_eff != state.effect.map(|(id, _)| id)
    });
    let footer = modal_footer(ui, width, slot.is_preview_only(), already_picked.is_some(), style_differs || effect_differs);
    buttons.close |= footer.close;
    buttons.commit |= footer.commit;
    buttons
}

#[allow(clippy::too_many_arguments)]
fn item_details_column(
    ui: &mut Ui,
    page: &mut Page<'_>,
    slot: &Slot,
    entry: &Entry,
    choices: &[StyleChoice<'_>],
    swatches: &[ColorSwatch<'_>],
    state: &mut PreviewState,
    avail_h: f32,
    inline_color: Option<&(String, [u8; 3])>,
) {
    if slot.is_preview_only() {
        let note = if page.hero.is_some() { tr!(PreviewMissing) } else { tr!(PreviewAccount) };
        ui.add(egui::Label::new(dim(note)).wrap_mode(egui::TextWrapMode::Wrap));
        ui.add_space(8.0);
    }
    if let Some((color_name, rgb)) = inline_color {
        prismatic_color_preview_card(ui, color_name, *rgb);
        ui.add_space(8.0);
    }
    if !swatches.is_empty() {
        egui::Frame::new()
            .fill(theme::card())
            .stroke(Stroke::new(1.5, theme::accent()))
            .corner_radius(CornerRadius::same(theme::ROUND))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let inner_w = ui.available_width().max(0.0);
                ui.set_width(inner_w);
                let step_id = ui.make_persistent_id(("preview_trail_colors", &entry.id));
                if let Some(next) = prismatic_swatch_strip(ui, swatches, state.style, Some(step_id)) {
                    state.style = next;
                }
            });
        ui.add_space(8.0);
    } else if !choices.is_empty() {
        let kind = if slot.is_for_an_event() { StyleKind::Event } else { StyleKind::Item };
        preview_style_section(ui, page.pictures, ("item", &slot.id, &entry.id), kind, choices, state);
        ui.add_space(8.0);
    }
    if !slot.effects.is_empty() && !slot.is_preview_only() {
        preview_effect_section(ui, &slot.effects, page.hero.is_some(), false, state, avail_h);
        ui.add_space(8.0);
    }
    if let Some(worn_in) = &entry.worn_in {
        ui.add(egui::Label::new(dim(tr!(AbilityEffectsNoteWorn, slot = worn_in)).small()).wrap_mode(egui::TextWrapMode::Wrap));
        ui.add_space(6.0);
    }
    if let Some(warning) = gaps_note(&entry.gaps) {
        ui.add(egui::Label::new(RichText::new(warning).color(theme::warn()).size(theme::SMALL)).wrap_mode(egui::TextWrapMode::Wrap));
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use dme_core::apply::{HERO_EFFECT_SLOT, Pick};
    use dme_core::catalog::{Gap, Rarity, StyleEntry};
    use dme_core::trails;
    use eframe::egui::Shape;

    use super::*;
    use super::super::super::tests::page_frame;

    const JUGG: &str = "npc_dota_hero_juggernaut";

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

    fn style(index: u32, name: &str, picture: Option<&str>) -> StyleEntry {
        StyleEntry { index, name: name.to_string(), picture: picture.map(str::to_string), color: None }
    }

    fn slot(id: &str, name: &str, items: Vec<Entry>) -> Slot {
        Slot { id: id.to_string(), name: name.to_string(), default: entry("0", "Default"), items, effects: Default::default(), shared_with: Vec::new() }
    }

    fn sample_jugg() -> Hero {
        let head = Entry {
            picture: Some("panorama/images/econ/items/juggernaut/arcana_head_png.vtex_c".to_string()),
            styles: vec![
                style(0, "Legacy", Some("panorama/images/econ/items/juggernaut/arcana_head_png.vtex_c")),
                style(1, "Origins", Some("panorama/images/econ/items/juggernaut/arcana_head_red_png.vtex_c")),
            ],
            rarity: Some(0),
            ..entry("9059", "Bladeform Legacy")
        };
        let sword = Entry {
            picture: Some("panorama/images/econ/items/juggernaut/sword_png.vtex_c".to_string()),
            gaps: vec![Gap::Files],
            ..entry("9060", "Bladeform Sword")
        };
        let fx = vec![
            Effect { id: 826, name: "Frostbloom".to_string(), for_couriers: false, colorable: false, default_color: None },
            Effect { id: 15, name: "Ethereal Flame".to_string(), for_couriers: true, colorable: true, default_color: Some([255, 120, 50]) },
        ];
        let slots = vec![
            Slot { effects: fx.clone().into(), ..slot("head", "Head", vec![head]) },
            Slot { effects: fx.into(), ..slot("weapon", "Weapon", vec![sword]) },
        ];
        let set = Set {
            key: "bladeform_legacy".to_string(),
            name: "Bladeform Legacy Bundle".to_string(),
            picture: Some("panorama/images/econ/sets/v2/bladeform_legacy_small_png.vtex_c".to_string()),
            pieces: vec![Pick::hero(JUGG, "head", "9059"), Pick::hero(JUGG, "weapon", "9060")],
            rarity: Some(0),
        };
        Hero {
            id: JUGG.to_string(),
            name: "Juggernaut".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: vec![set],
            slots,
        }
    }

    fn sample_rarities() -> Vec<Rarity> {
        vec![Rarity { id: "arcana".to_string(), name: "Arcana".to_string(), color: [0xad, 0xe5, 0x5c] }]
    }

    #[allow(clippy::too_many_arguments)]
    fn run_loadout_frame(
        ctx: &egui::Context,
        screen: Rect,
        events: Vec<egui::Event>,
        hero: Option<&Hero>,
        slots: &[Slot],
        loadout: &mut Loadout,
        pictures: &mut Pictures,
        row: &mut Row,
        search: &mut String,
        rarities: &[Rarity],
    ) -> (super::super::Answer, Vec<egui::epaint::ClippedShape>, f32) {
        let mut answer = super::super::Answer::default();
        let mut overflow = 0.0;
        let mut asked = BTreeSet::new();
        let english = Default::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            crate::views::type_to_search(ui.ctx(), search);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let right_limit = ui.max_rect().right();
                let page = Page {
                    hero,
                    slots,
                    loadout,
                    pictures,
                    row,
                    search,
                    rarities,
                    asked: &mut asked,
                    english: &english,
                    global_trail: None,
                };
                answer = super::super::show(ui, page);
                overflow = ui.min_rect().right() - right_limit;
            });
        });
        out.textures_delta.clear();
        (answer, out.shapes, overflow)
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], wanted: &str) -> Option<Pos2> {
        shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == wanted => Some(text.visual_bounding_rect().center()),
            _ => None,
        })
    }

    fn click_events(at: Pos2, button: egui::PointerButton) -> [Vec<egui::Event>; 2] {
        [true, false].map(|pressed| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE },
            ]
        })
    }

    #[test]
    fn set_and_item_art_resolution_distinguishes_true_style_piece_fallback_shared_fallback_loading_and_missing() {
        let ctx = egui::Context::default();
        let jugg = sample_jugg();
        let set = &jugg.sets[0];

        assert_eq!(
            full_size_variant("panorama/images/econ/sets/v2/bladeform_legacy_small_png.vtex_c").as_deref(),
            Some("panorama/images/econ/sets/v2/bladeform_legacy_png.vtex_c")
        );
        assert_eq!(
            set_style_portrait("panorama/images/econ/sets/v2/bladeform_legacy_small_png.vtex_c", 1).as_deref(),
            Some("panorama/images/econ/sets/v2/bladeform_legacy_style_1_png.vtex_c")
        );
        assert_eq!(set_style_portrait("panorama/images/econ/sets/v2/bladeform_legacy_small_png.vtex_c", 0), None);
        assert_eq!(
            set_style_portrait("panorama/images/econ/sets/v2/foo_style_1_small_png.vtex_c", 2).as_deref(),
            Some("panorama/images/econ/sets/v2/foo_style_2_png.vtex_c")
        );

        let cands_style1 = set_art_candidates(set, &jugg.slots, 1, true);
        assert_eq!(cands_style1[0].provenance, ArtProvenance::TrueStyle);
        assert!(cands_style1[0].path.ends_with("bladeform_legacy_style_1_png.vtex_c"));
        assert_eq!(cands_style1[1].provenance, ArtProvenance::PieceStyleFallback);
        assert!(cands_style1[1].path.ends_with("arcana_head_red_png.vtex_c"));
        assert_eq!(cands_style1[2].provenance, ArtProvenance::SharedStyleFallback);
        assert!(cands_style1[2].path.ends_with("bladeform_legacy_png.vtex_c"));

        let mut pics = Pictures::test_inert(&ctx);
        pics.test_set_loading(&cands_style1[0].path);
        assert_eq!(resolve_candidates(&mut pics, &cands_style1), ResolvedArt::Loading);

        pics.test_set_ready(&cands_style1[0].path, [448, 678]);
        assert!(matches!(
            resolve_candidates(&mut pics, &cands_style1),
            ResolvedArt::Ready { size, provenance: ArtProvenance::TrueStyle, .. } if size == vec2(448.0, 678.0)
        ));

        pics.test_set_missing(&cands_style1[0].path);
        pics.test_set_ready(&cands_style1[1].path, [256, 170]);
        assert!(matches!(
            resolve_candidates(&mut pics, &cands_style1),
            ResolvedArt::Ready { provenance: ArtProvenance::PieceStyleFallback, .. }
        ));

        pics.test_set_missing(&cands_style1[1].path);
        pics.test_set_ready(&cands_style1[2].path, [448, 678]);
        assert!(matches!(
            resolve_candidates(&mut pics, &cands_style1),
            ResolvedArt::Ready { provenance: ArtProvenance::SharedStyleFallback, .. }
        ));

        pics.test_set_missing(&cands_style1[2].path);
        pics.test_set_missing(&cands_style1[3].path);
        assert_eq!(resolve_candidates(&mut pics, &cands_style1), ResolvedArt::Missing);

        let onibi = Entry {
            picture: Some("panorama/images/econ/courier/onibi_png.vtex_c".to_string()),
            styles: vec![
                style(0, "Upgrade 1", Some("panorama/images/econ/courier/onibi_png.vtex_c")),
                style(1, "Upgrade 2", Some("panorama/images/econ/courier/onibi_png.vtex_c")),
            ],
            ..entry("c1", "Onibi")
        };
        let courier_slot = slot("courier", "Courier", vec![onibi.clone()]);
        let onibi_cands = item_art_candidates(&courier_slot, &onibi, 1);
        assert_eq!(onibi_cands[0].provenance, ArtProvenance::SharedStyleFallback);

        let head_cands = item_art_candidates(&jugg.slots[0], &jugg.slots[0].items[0], 1);
        assert_eq!(head_cands[0].provenance, ArtProvenance::TrueStyle);
    }

    #[test]
    fn inspecting_and_cancelling_or_pressing_escape_leaves_picks_unchanged_and_blocks_page_search() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let jugg = sample_jugg();
        let rarities = sample_rarities();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0));
        let mut loadout = Loadout::default();
        let mut pics = Pictures::test_inert(&ctx);
        let mut row = Row::Sets;
        let mut search = String::new();

        let (_, shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        let tile_text = find_text_center(&shapes, "Bladeform Legacy Bundle").expect("set tile drawn");

        for ev in click_events(tile_text, egui::PointerButton::Secondary) {
            let (ans, _, _) = run_loadout_frame(&ctx, screen, ev, Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
            assert!(!ans.changed, "opening preview must not change picks");
        }
        assert!(loadout.is_empty(), "loadout stays empty while previewing");
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_some(), "preview modal open");

        run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        let keys = vec![
            egui::Event::Text("xyz".to_string()),
            egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
        ];
        run_loadout_frame(&ctx, screen, keys, Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        assert!(search.is_empty(), "typing while preview modal is open must not leak to page search");
        assert_eq!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).unwrap().style, 1, "ArrowRight switched preview style to 1");
        assert!(loadout.is_empty(), "switching styles in preview must not equip");

        let esc = vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let (ans, _, _) = run_loadout_frame(&ctx, screen, esc, Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        assert!(!ans.changed);
        assert!(loadout.is_empty(), "Escape cancel keeps loadout unchanged");
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_none(), "Escape closed preview modal");
    }

    #[test]
    fn preview_equip_applies_staged_style_and_effect_while_quick_equip_still_works() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let jugg = sample_jugg();
        let rarities = sample_rarities();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 680.0));
        let mut loadout = Loadout::default();
        let mut pics = Pictures::test_inert(&ctx);
        let mut row = Row::Sets;
        let mut search = String::new();

        open_set(&ctx, &jugg, &jugg.slots, &loadout, &jugg.sets[0]);
        ctx.data_mut(|d| {
            let mut st = d.get_temp::<PreviewState>(preview_state_id()).unwrap();
            st.style = 1;
            st.effect = Some((15, 13));
            st.effect_touched = true;
            d.insert_temp(preview_state_id(), st);
        });
        run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        let (_, shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        let equip_pos = find_text_center(&shapes, tr!(PreviewEquip)).expect("Equip button visible");

        let mut changed = false;
        for ev in click_events(equip_pos, egui::PointerButton::Primary) {
            let (ans, _, _) = run_loadout_frame(&ctx, screen, ev, Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
            changed |= ans.changed;
        }
        assert!(changed, "Equip button mutates loadout");
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_none(), "Equip closes modal");
        assert_eq!(loadout.get(Some(JUGG), "head").unwrap().style, 1, "staged set style applied");
        assert_eq!(loadout.hero_effect_with_style(JUGG), Some((15, 13)), "staged hero effect & Prismatic color applied");
        assert_eq!(loadout.get(Some(JUGG), HERO_EFFECT_SLOT).unwrap().item, "15");

        let mut quick = Loadout::default();
        let (_, shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut quick, &mut pics, &mut row, &mut search, &rarities);
        let tile_text = find_text_center(&shapes, "Bladeform Legacy Bundle").expect("set tile drawn");
        let mut quick_changed = false;
        for ev in click_events(tile_text, egui::PointerButton::Primary) {
            let (ans, _, _) = run_loadout_frame(&ctx, screen, ev, Some(&jugg), &jugg.slots, &mut quick, &mut pics, &mut row, &mut search, &rarities);
            quick_changed |= ans.changed;
        }
        assert!(quick_changed, "quick left-click still equips immediately");
        assert!(quick.wears(&jugg.sets[0].pieces));
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_none(), "quick equip does not open modal");
    }

    #[test]
    fn preview_modal_fits_760x560_and_wide_in_dark_and_light_for_sets_compare_and_world_trails() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let jugg = sample_jugg();
        let rarities = sample_rarities();
        let mut pics = Pictures::test_inert(&ctx);
        pics.test_set_ready(&pictures::large("panorama/images/econ/sets/v2/bladeform_legacy_png.vtex_c"), [448, 678]);
        pics.test_set_ready(&pictures::large("panorama/images/econ/sets/v2/bladeform_legacy_style_1_png.vtex_c"), [448, 678]);

        let mut trail_styles = vec![StyleEntry { index: 0, name: "Default".to_string(), picture: None, color: Some([255, 120, 50]) }];
        for c in trails::PRISMATIC_COLORS {
            trail_styles.push(StyleEntry { index: c.index, name: c.name.to_string(), picture: None, color: Some(c.rgb) });
        }
        let flame = Entry {
            picture: Some("panorama/images/spellicons/lina_fiery_soul_png.vtex_c".to_string()),
            styles: trail_styles,
            ..entry("ethereal_flame", "Ethereal Flame")
        };
        let world_slots = vec![slot(trails::SLOT, "Walk trail", vec![flame.clone()])];

        for mode in [theme::Theme::Night, theme::Theme::Day] {
            theme::apply(&ctx, mode);
            for (w, h) in [(760.0_f32, 560.0_f32), (1280.0, 820.0)] {
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
                for compare in [None, Some(1u32)] {
                    let mut loadout = Loadout::default();
                    let mut row = Row::Sets;
                    let mut search = String::new();
                    open_set(&ctx, &jugg, &jugg.slots, &loadout, &jugg.sets[0]);
                    ctx.data_mut(|d| {
                        let mut st = d.get_temp::<PreviewState>(preview_state_id()).unwrap();
                        st.compare_style = compare;
                        d.insert_temp(preview_state_id(), st);
                    });
                    for _ in 0..2 {
                        run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
                    }
                    let (_, _, overflow) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
                    assert!(overflow <= 0.5, "set preview overflow at {w}x{h} {mode:?} compare={compare:?}: {overflow}");
                    let modal_rect = ctx.memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id))).expect("set modal rect");
                    assert!(
                        modal_rect.left() >= -1.0 && modal_rect.right() <= w + 1.0 && modal_rect.top() >= -1.0 && modal_rect.bottom() <= h + 1.0,
                        "set modal clipped at {w}x{h} {mode:?} compare={compare:?}: {modal_rect:?}"
                    );
                }
                let mut loadout = Loadout::default();
                let mut row = Row::Slot(trails::SLOT.to_string());
                let mut search = String::new();
                open_item(&ctx, None, &world_slots[0], &loadout, &flame);
                for _ in 0..2 {
                    run_loadout_frame(&ctx, screen, Vec::new(), None, &world_slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
                }
                let (_, _, overflow) = run_loadout_frame(&ctx, screen, Vec::new(), None, &world_slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
                assert!(overflow <= 0.5, "world trail preview overflow at {w}x{h} {mode:?}: {overflow}");
                let modal_rect = ctx.memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id))).expect("trail modal rect");
                assert!(
                    modal_rect.left() >= -1.0 && modal_rect.right() <= w + 1.0 && modal_rect.top() >= -1.0 && modal_rect.bottom() <= h + 1.0,
                    "trail modal clipped at {w}x{h} {mode:?}: {modal_rect:?}"
                );
            }
        }
        theme::apply(&ctx, theme::Theme::Night);

        let mut loadout = Loadout::default();
        let mut row = Row::Sets;
        let mut search = String::new();
        open_set(&ctx, &jugg, &jugg.slots, &loadout, &jugg.sets[0]);
        let _ = page_frame(&ctx, Rect::ZERO, Vec::new(), |ui| {
            let mut asked = BTreeSet::new();
            let english = Default::default();
            let mut page = Page {
                hero: Some(&jugg),
                slots: &jugg.slots,
                loadout: &mut loadout,
                pictures: &mut pics,
                row: &mut row,
                search: &mut search,
                rarities: &rarities,
                asked: &mut asked,
                english: &english,
                global_trail: None,
            };
            show_modal(ui, &mut page);
        });
    }

    #[test]
    fn inspect_button_loading_missing_and_world_preview_only_work_without_unintended_edits() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let jugg = sample_jugg();
        let rarities = sample_rarities();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 680.0));
        let mut pics = Pictures::test_inert(&ctx);

        let mut loadout = Loadout::default();
        let mut row = Row::Sets;
        let mut search = String::new();
        let (_, shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        let lens = shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Circle(circle) if circle.center.x > super::super::LIST_WIDTH && (circle.radius - 4.3).abs() < 0.2 => Some(circle.center),
                _ => None,
            })
            .expect("inspect button magnifier drawn on tile");
        for ev in click_events(lens, egui::PointerButton::Primary) {
            let (ans, _, _) = run_loadout_frame(&ctx, screen, ev, Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
            assert!(!ans.changed, "clicking inspect button must not quick-equip");
        }
        assert!(loadout.is_empty(), "loadout stays untouched after inspect button click");
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_some(), "inspect button opens modal");

        let full_path = pictures::large("panorama/images/econ/sets/v2/bladeform_legacy_png.vtex_c");
        pics.test_set_loading(&full_path);
        let (_, loading_shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        assert!(find_text_center(&loading_shapes, tr!(PreviewLoading)).is_some(), "loading label shown while decoding");
        assert!(find_text_center(&loading_shapes, tr!(PreviewNoImage)).is_none());

        pics.test_set_missing(&full_path);
        pics.test_set_missing(&pictures::large("panorama/images/econ/sets/v2/bladeform_legacy_small_png.vtex_c"));
        let (_, missing_shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), Some(&jugg), &jugg.slots, &mut loadout, &mut pics, &mut row, &mut search, &rarities);
        assert!(find_text_center(&missing_shapes, tr!(PreviewNoImage)).is_some(), "missing label shown when absent");
        assert!(find_text_center(&missing_shapes, tr!(PreviewLoading)).is_none());

        let statue = entry("statue_1", "TI Effigy");
        let preview_slots = vec![slot("preview_heroic_statue", "Heroic Effigy (view only)", vec![statue])];
        let mut world_row = Row::Slot("preview_heroic_statue".to_string());
        let mut world_loadout = Loadout::default();
        let (_, shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), None, &preview_slots, &mut world_loadout, &mut pics, &mut world_row, &mut search, &rarities);
        let tile = find_text_center(&shapes, "TI Effigy").expect("preview-only tile drawn");
        for ev in click_events(tile, egui::PointerButton::Primary) {
            let (ans, _, _) = run_loadout_frame(&ctx, screen, ev, None, &preview_slots, &mut world_loadout, &mut pics, &mut world_row, &mut search, &rarities);
            assert!(!ans.changed);
        }
        run_loadout_frame(&ctx, screen, Vec::new(), None, &preview_slots, &mut world_loadout, &mut pics, &mut world_row, &mut search, &rarities);
        let (_, modal_shapes, _) = run_loadout_frame(&ctx, screen, Vec::new(), None, &preview_slots, &mut world_loadout, &mut pics, &mut world_row, &mut search, &rarities);
        assert!(ctx.data(|d| d.get_temp::<PreviewState>(preview_state_id())).is_some(), "left-click opens preview-only modal");
        assert!(find_text_center(&modal_shapes, tr!(Close)).is_some(), "preview-only modal drawn with Close button");
        assert!(find_text_center(&modal_shapes, tr!(PreviewEquip)).is_none(), "preview-only modal has no Equip button");
        assert!(world_loadout.is_empty());
    }
}
