mod state;

use std::sync::Arc;

use dme_core::catalog::{Catalog, Hero};
use dme_core::draft::{Action, Mode, Numbers, Rank, Role, Style, Suggestion};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub use self::state::Draft;
pub(in crate::views) use self::state::numbers_fingerprint;
use self::state::{
    BanRow, CM_BAN_PHASE_NAMES, CM_BAN_PHASES_FIRST, CM_BAN_PHASES_SECOND, CM_BANS, CM_PICK_PHASE_NAMES, CM_PICK_PHASES, Choices, DraftCache, LaneVerdict, PHASE_NAMES, PHASES, PickRow, SEATS,
    SUGGESTED, Seat, WORTH_NAMING, Whose, all_pick_ban_role, ban_words, is_theirs, list_title, pick_summary, popular_list_title, suggest_line, trend_mark, trend_words, verdict_words,
};
use super::builds::with_spaces;
use super::icons;
use super::tiles;
use super::widgets::{self, Asked, Fetched, LINE_HIGH, Line, RANKS_WIDE, ROLES_WIDE, SOURCE_PAGE};
use super::{dim, hero_name_of, title_bar};
use crate::lang::{self, number, signed, words};
use crate::pictures::Pictures;
use crate::theme;
use crate::worker::Failure;

const BOX_LEAST: f32 = 136.0;
const CHOICE_GAP: f32 = 8.0;
const SHORT_ROW: f32 = 920.0;
const MIN_INLINE_VERDICT: f32 = 124.0;
const ROW: f32 = 58.0;
const ROW_GAP: f32 = 5.0;
const SUGGEST_IN_WORDS: f32 = 780.0;

pub struct View<'a> {
    pub catalog: &'a Catalog,
    pub pictures: &'a mut Pictures,
    pub draft: &'a mut Draft,
    pub numbers: Option<&'a Numbers>,
    pub fetching: bool,
    pub failure: Option<&'a Failure>,
    pub rank: Rank,
    pub role: Option<Role>,
    pub style: Style,
    pub mode: Mode,
    pub mine: &'a [String],
    pub all_heroes: bool,
    pub now: u64,
}

#[derive(Default)]
pub struct Answer {
    pub rank: Option<Rank>,
    pub role: Option<Option<Role>>,
    pub style: Option<Style>,
    pub mode: Option<Mode>,
    pub try_again: bool,
    pub copy_details: bool,
    pub open_source: bool,
    pub to_build: Option<(String, Role, bool)>,
    pub all_heroes: Option<bool>,
    pub suggest: Option<String>,
    pub open_pool: bool,
}

pub fn show(ui: &mut Ui, view: View<'_>) -> Answer {
    let View { catalog, pictures, draft, numbers, fetching, failure, rank, role, style, mode, mine, all_heroes, now } = view;
    let choices = Choices { rank, role, style, mode, mine, all_heroes, now };
    let mut answer = Answer::default();

    if widgets::has_keys(ui)
        && draft.search.is_empty()
        && draft.can_undo()
        && ui.input_mut(|input| {
            let pos = input.events.iter().position(|event| {
                matches!(
                    event,
                    egui::Event::Key { key: egui::Key::Z, pressed: true, modifiers, .. }
                        if modifiers.command && !modifiers.shift && !modifiers.alt
                )
            });
            if let Some(pos) = pos {
                input.events.remove(pos);
                true
            } else {
                false
            }
        })
    {
        draft.undo();
    }

    let mut start_over = false;
    let mut do_undo = false;
    let any = !draft.is_empty_in(mode);
    let can_undo = draft.can_undo();
    let compact_undo = ui.available_width() < 760.0;
    title_bar(ui, tr!(DraftTitle), Some(tr!(DraftNote)), Some((&mut draft.search, tr!(HeroNameHint))), |ui| {
        start_over = ui.add_enabled(any, egui::Button::new(tr!(NewDraft))).on_hover_text(tr!(NewDraftHint)).clicked();
        ui.add_space(4.0);
        do_undo = undo_button(ui, can_undo, compact_undo);
        ui.add_space(4.0);
        answer.style = style_switch(ui, style);
    });
    if start_over {
        draft.start_over();
    } else if do_undo {
        draft.undo();
    }
    draft.leave_taken_place(mode);

    if numbers.is_none() {
        draft.clear_cache();
    }
    let cached = numbers.map(|numbers| draft.cached(catalog, numbers, &choices));
    let chance = cached.as_ref().and_then(|cached| cached.chance);
    let lane_verdicts = cached.as_deref().map_or(&[][..], |cached| cached.lane_verdicts.as_slice());

    self::choices(ui, catalog, pictures, draft, &choices, chance, lane_verdicts, &mut answer);
    seats(ui, catalog, pictures, draft, role, mode, &mut answer);
    if mode == Mode::CaptainsMode {
        ui.add_space(4.0);
        cm_bans(ui, catalog, pictures, draft);
        ui.add_space(4.0);
        cm_step_banner(ui, draft);
    } else {
        ui.add_space(6.0);
        let nominees = cached.as_deref().map_or(&[][..], |cached| cached.nominees.as_slice());
        bans(ui, catalog, pictures, draft, nominees, all_pick_ban_role(role, choices.mine));
    }
    ui.add_space(6.0);
    if draft.is_full() {
        let own = draft.own_hero(role);
        let name = own.map(|(id, _)| hero_name_of(catalog, id));
        if to_build(ui, name) {
            answer.to_build = own.map(|(hero, role)| (hero.to_string(), role, false));
        }
        ui.add_space(8.0);
    }

    let searching = !draft.search.trim().is_empty();
    let cm_full = mode == Mode::CaptainsMode && draft.cm_is_full();
    let cm_ban_active = mode == Mode::CaptainsMode && draft.cm_active_step().is_some_and(|step| step.action == Action::Ban);
    if searching {
        fitting(ui, catalog, pictures, draft, mode, role, cached.as_deref(), &mut answer);
    } else if cm_full {
        cm_completed(ui, draft, numbers, fetching, &choices, &mut answer);
    } else if cm_ban_active {
        if let Some(numbers) = numbers {
            cm_ban_suggestions(ui, catalog, pictures, draft, numbers, fetching, &choices, &mut answer);
        } else {
            apply_waiting(widgets::waiting(ui, fetching, failure, Fetched::Numbers, tr!(StillPutIn)), &mut answer);
        }
    } else if let Some(numbers) = numbers.filter(|numbers| style == Style::Team || numbers.has_lanes()) {
        suggestions(ui, catalog, pictures, draft, numbers, fetching, &choices, &mut answer);
    } else if numbers.is_some() {
        apply_waiting(lanes_waiting(ui, fetching, failure), &mut answer);
    } else {
        apply_waiting(widgets::waiting(ui, fetching, failure, Fetched::Numbers, tr!(StillPutIn)), &mut answer);
    }
    answer
}

fn undo_button(ui: &mut Ui, enabled: bool, compact: bool) -> bool {
    if !compact {
        return ui
            .add_enabled(enabled, egui::Button::new(tr!(DraftUndo)))
            .on_hover_text(tr!(DraftUndoHint))
            .on_disabled_hover_text(tr!(DraftUndoHint))
            .clicked();
    }
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 30.0), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(theme::ROUND);
        let fill = if enabled && response.hovered() { theme::card_hover() } else { theme::card() };
        let stroke = if enabled && response.hovered() { theme::text_dim() } else { theme::line() };
        let ink = if enabled { theme::text() } else { theme::text_dim().gamma_multiply(0.45) };
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, stroke), StrokeKind::Inside);
        undo_icon(painter, rect.center(), ink);
    }
    let response = if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    response.on_hover_text(tr!(DraftUndoHint)).clicked() && enabled
}

fn undo_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let r = 5.2;
    let arc_center = center + vec2(0.5, 1.0);
    let steps = 12;
    let start = 65_f32.to_radians();
    let end = -155_f32.to_radians();
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = start + (end - start) * t;
            pos2(arc_center.x + a.cos() * r, arc_center.y + a.sin() * r)
        })
        .collect();
    if let Some(&tip) = pts.last() {
        painter.add(egui::Shape::line(pts, stroke));
        painter.add(egui::Shape::line(vec![tip + vec2(0.2, -3.6), tip, tip + vec2(3.8, 0.4)], stroke));
    }
}

fn apply_waiting(asked: Option<Asked>, answer: &mut Answer) {
    match asked {
        Some(Asked::Again) => answer.try_again = true,
        Some(Asked::CopyDetails) => answer.copy_details = true,
        None => {}
    }
}

fn show_credit(ui: &mut Ui, draft: &mut Draft, numbers: &Numbers, fetching: bool, now: u64, answer: &mut Answer) {
    let click = widgets::credit_bar(ui, &numbers.source, &numbers.patch, numbers.age_in_days(now), &tr!(Opens, address = SOURCE_PAGE), fetching);
    answer.open_source |= click.open_source;
    if click.refresh {
        draft.refresh_requested = true;
    }
}

fn cm_completed(ui: &mut Ui, draft: &mut Draft, numbers: Option<&Numbers>, fetching: bool, choices: &Choices<'_>, answer: &mut Answer) {
    let avail = ui.available_width().max(0.0);
    let title = tr!(CmDraftDone);
    let title_w = ui.painter().layout_no_wrap(title.to_string(), theme::heavy(16.0), theme::text()).size().x;
    let credit_w = numbers.map_or(0.0, |n| widgets::credit_bar_width(ui, &n.source, &n.patch, n.age_in_days(choices.now)));
    let inline_credit = numbers.is_some() && title_w + 16.0 + credit_w <= avail;
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(theme::title(title, 16.0)).wrap());
        if inline_credit
            && let Some(numbers) = numbers
        {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
        }
    });
    if !inline_credit
        && let Some(numbers) = numbers
    {
        ui.horizontal(|ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
    }
    ui.add_space(4.0);
    ui.label(dim(tr!(TeamsFull)));
}

fn style_switch(ui: &mut Ui, style: Style) -> Option<Style> {
    let short = ui.available_width() < 640.0;
    let words = Style::ALL.map(|each| match (each, short) {
        (Style::Team, true) => tr!(TeamShort),
        (Style::Lane, true) => tr!(LaneShort),
        (each, false) => words::style(each),
    });
    let hints = [tr!(StyleTeamHint), tr!(StyleLaneHint)];
    let on = Style::ALL.iter().position(|each| *each == style).unwrap_or(0);
    widgets::halves(ui, "draft style", 30.0, words, Some(hints), on).map(|index| Style::ALL[index])
}

fn lanes_waiting(ui: &mut Ui, fetching: bool, failure: Option<&Failure>) -> Option<Asked> {
    if fetching || failure.is_some() {
        return widgets::waiting(ui, fetching, failure, Fetched::Lanes, tr!(LanesStill));
    }
    let mut asked = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.2).clamp(0.0, 60.0));
        ui.label(theme::title(tr!(LanesNotYet), 18.0));
        ui.add_space(2.0);
        ui.label(dim(tr!(LanesWhen)));
        ui.add_space(8.0);
        if ui.button(tr!(FetchAgain)).clicked() {
            asked = Some(Asked::Again);
        }
    });
    asked
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChoiceGroup {
    Rank,
    Role,
    Mode,
    FirstPick,
}

fn pack_choice_rows(groups: &[(ChoiceGroup, f32)], row_width: f32, gap: f32) -> Vec<Vec<ChoiceGroup>> {
    let limit = (row_width - 1.0).max(0.0);
    let mut rows: Vec<Vec<ChoiceGroup>> = Vec::new();
    let mut used = 0.0_f32;
    for &(group, width) in groups {
        if let Some(current) = rows.last_mut()
            && used + gap + width <= limit
        {
            current.push(group);
            used += gap + width;
        } else {
            rows.push(vec![group]);
            used = width;
        }
    }
    rows
}

fn choice_groups(row_w: f32, rank_label_w: f32, role_label_w: f32, mode_w: f32, first_pick_w: Option<f32>, verdict: bool) -> (Vec<(ChoiceGroup, f32)>, f32, f32) {
    let short = row_w < SHORT_ROW;
    let fp_reserve = first_pick_w.filter(|_| !short).map_or(0.0, |width| width + CHOICE_GAP);
    let taken = rank_label_w + role_label_w + mode_w + 4.0 * CHOICE_GAP + 4.0 + fp_reserve + if !short && verdict { 140.0 } else { 0.0 };
    let avail = (row_w - taken).max(0.0);
    let rank_wide = (avail * 0.44).floor().clamp(BOX_LEAST, RANKS_WIDE);
    let role_wide = (avail - rank_wide).floor().clamp(BOX_LEAST, ROLES_WIDE);
    let mut groups = vec![
        (ChoiceGroup::Rank, rank_label_w + CHOICE_GAP + rank_wide),
        (ChoiceGroup::Role, role_label_w + CHOICE_GAP + role_wide),
        (ChoiceGroup::Mode, mode_w),
    ];
    groups.extend(first_pick_w.map(|width| (ChoiceGroup::FirstPick, width)));
    (groups, rank_wide, role_wide)
}

#[allow(clippy::too_many_arguments)]
fn choices(
    ui: &mut Ui,
    catalog: &Catalog,
    pictures: &mut Pictures,
    draft: &mut Draft,
    choices: &Choices<'_>,
    chance: Option<f32>,
    lane_verdicts: &[LaneVerdict],
    answer: &mut Answer,
) {
    let (rank, role, mode) = (choices.rank, choices.role, choices.mode);
    let small_font = FontId::proportional(theme::SMALL);
    let layout_label = |ui: &Ui, words: &str| ui.painter().layout_no_wrap(words.to_string(), small_font.clone(), theme::text_dim());
    let paint_label = |ui: &mut Ui, galley: Arc<egui::Galley>| {
        let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x, LINE_HIGH), Sense::hover());
        if ui.is_rect_visible(rect) {
            ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, theme::text_dim());
        }
    };
    let row_w = ui.available_width().max(0.0);
    let short = row_w < SHORT_ROW;
    let mode_words = Mode::ALL.map(|each| match (each, short) {
        (Mode::CaptainsMode, true) => tr!(ModeCaptainsShort),
        (each, _) => words::mode(each),
    });
    let rank_label = layout_label(ui, tr!(MyRank));
    let role_label = layout_label(ui, tr!(MyRole));
    let mut fp_label = (mode == Mode::CaptainsMode).then(|| layout_label(ui, tr!(FirstPickLabel)));
    let mode_w = widgets::halves_width(ui, mode_words);
    let fp_words = [tr!(FirstPickUs), tr!(FirstPickEnemy)];
    let fp_group_w = fp_label.as_ref().map(|label| label.size().x + CHOICE_GAP + widgets::halves_width(ui, fp_words));
    let (groups, rank_wide, role_wide) = choice_groups(row_w, rank_label.size().x, role_label.size().x, mode_w, fp_group_w, chance.is_some());
    let rows = pack_choice_rows(&groups, row_w, CHOICE_GAP);
    let last_row = rows.len().saturating_sub(1);
    let mut verdict_below = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(CHOICE_GAP, 4.0);
        for (row_idx, row) in rows.iter().enumerate() {
            ui.horizontal(|ui| {
                for &group in row {
                    match group {
                        ChoiceGroup::Rank => {
                            paint_label(ui, rank_label.clone());
                            if let Some(other) = widgets::dropdown(ui, pictures, rank, rank_wide, RANKS_WIDE, None, Line::of_rank, Rank::ALL) {
                                answer.rank = Some(other);
                            }
                        }
                        ChoiceGroup::Role => {
                            paint_label(ui, role_label.clone());
                            let all_roles = std::iter::once(None).chain(Role::ALL.map(Some));
                            if let Some(other) = widgets::dropdown(ui, pictures, role, role_wide, ROLES_WIDE, None, Line::of_any_role, all_roles) {
                                answer.role = Some(other);
                            }
                        }
                        ChoiceGroup::Mode => {
                            let on = Mode::ALL.iter().position(|each| *each == mode).unwrap_or(0);
                            let mode_hints = [tr!(ModeAllPickHint), tr!(ModeCaptainsHint)];
                            if let Some(index) = widgets::halves(ui, "draft mode", LINE_HIGH, mode_words, Some(mode_hints), on) {
                                answer.mode = Some(Mode::ALL[index]);
                            }
                        }
                        ChoiceGroup::FirstPick => {
                            if let Some(label) = fp_label.take() {
                                paint_label(ui, label);
                            }
                            let fp_on = usize::from(!draft.we_pick_first);
                            let fp_hints = [tr!(FirstPickUsHint), tr!(FirstPickEnemyHint)];
                            if let Some(index) = widgets::halves(ui, "cm first pick", LINE_HIGH, fp_words, Some(fp_hints), fp_on) {
                                draft.set_first_pick(index == 0);
                            }
                        }
                    }
                }
                if row_idx == last_row
                    && let Some(chance) = chance
                {
                    if ui.available_width() >= MIN_INLINE_VERDICT {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| verdict(ui, catalog, chance, lane_verdicts));
                    } else {
                        verdict_below = true;
                    }
                }
            });
        }
    });
    if verdict_below
        && let Some(chance) = chance
    {
        ui.add_space(2.0);
        verdict_row(ui, catalog, chance, lane_verdicts);
    }
    ui.add_space(4.0);
}

#[allow(clippy::too_many_arguments)]
fn paint_slot_base(
    ui: &Ui,
    pictures: &mut Pictures,
    rect: Rect,
    response: &egui::Response,
    hovered: bool,
    round: u8,
    hero: Option<&Hero>,
    taken: bool,
    filling: bool,
    accent: Color32,
    empty_symbol: &str,
    empty_font: f32,
    ban_style: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered, 0.12);
    let painter = ui.painter();
    let corner = CornerRadius::same(round);
    if taken {
        tiles::fill_with(painter, pictures, hero.and_then(|h| h.picture.as_deref()), rect, round, 1.0);
        if ban_style {
            painter.rect_filled(rect, corner, Color32::from_black_alpha(120));
            painter.line_segment([rect.left_bottom() + vec2(3.0, -3.0), rect.right_top() + vec2(-3.0, 3.0)], Stroke::new(1.6, accent));
        }
        if lit > 0.0 {
            let alpha = if ban_style { 120.0 } else { 150.0 };
            painter.rect_filled(rect, corner, Color32::from_black_alpha((alpha * lit) as u8));
            painter.text(rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(if ban_style { 16.0 } else { 22.0 }), Color32::WHITE.gamma_multiply(lit));
        }
    } else {
        let fill = if filling {
            accent.gamma_multiply(if theme::is_day() { 0.14 } else if ban_style { 0.22 } else { 0.18 })
        } else {
            theme::card().lerp_to_gamma(theme::card_hover(), lit)
        };
        painter.rect_filled(rect, corner, fill);
        let ink = if filling {
            accent
        } else if ban_style {
            theme::text_dim().gamma_multiply(0.7)
        } else {
            theme::text_dim()
        };
        painter.text(rect.center(), Align2::CENTER_CENTER, empty_symbol, FontId::proportional(empty_font), ink);
    }
    let stroke = if filling {
        Stroke::new(2.0, accent)
    } else if ban_style && taken {
        Stroke::new(1.0, accent.gamma_multiply(0.6))
    } else {
        Stroke::new(1.0, theme::line())
    };
    painter.rect_stroke(rect, corner, stroke, StrokeKind::Inside);
}

const PICK_GAP: f32 = 5.0;
const PICK_PHASE_GAP: f32 = 12.0;
const TEAM_BETWEEN: f32 = 24.0;

fn team_pick_width(available: f32) -> (f32, f32) {
    let team_gaps = 2.0 * PICK_GAP + 2.0 * PICK_PHASE_GAP;
    let all_gaps = TEAM_BETWEEN + 2.0 * team_gaps;
    let wide = ((available.max(0.0) - all_gaps) / (2 * SEATS) as f32).clamp(40.0, 116.0).floor();
    let team_total = SEATS as f32 * wide + team_gaps;
    (wide, team_total)
}

fn side_ink(enemy: bool) -> Color32 {
    if enemy { theme::bad() } else { theme::good() }
}

fn team_header(ui: &mut Ui, label: &str, enemy: bool, active: bool, filled: usize, can_choose: bool) -> bool {
    let sense = if can_choose { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, can_choose, active, label));
    let painter = ui.painter_at(rect);
    let ink = side_ink(enemy);
    if active || (can_choose && response.hovered()) {
        painter.rect_filled(rect, CornerRadius::same(6), ink.gamma_multiply(if active { 0.14 } else { 0.08 }));
    }
    let left = rect.left_center();
    painter.rect_filled(Rect::from_center_size(left + vec2(2.0, 0.0), vec2(4.0, 17.0)), CornerRadius::same(2), ink);
    let color = if active { ink } else { theme::text() };
    painter.text(left + vec2(12.0, 0.0), Align2::LEFT_CENTER, label, theme::heavy(13.0), color);
    painter.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, format!("{filled} / {SEATS}"), theme::heavy(12.0), theme::text_dim());
    theme::focus_ring(ui, &response, rect);
    can_choose && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn seats(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, role: Option<Role>, mode: Mode, answer: &mut Answer) {
    let phases = if mode == Mode::CaptainsMode { &CM_PICK_PHASES } else { &PHASES };
    let phase_names = if mode == Mode::CaptainsMode { &CM_PICK_PHASE_NAMES } else { &PHASE_NAMES };
    let (wide, team_total) = team_pick_width(ui.available_width());
    let size = vec2(wide, (wide * 0.56).round());
    let own = draft.own_seat(role);
    let active_cm_pick = (mode == Mode::CaptainsMode)
        .then(|| draft.cm_active_step())
        .flatten()
        .filter(|step| step.action == Action::Pick)
        .map(|step| Seat { enemy: draft.cm_enemy(step), place: step.slot });
    let team_has_free = draft.side(false).iter().any(Option::is_none);
    let enemy_has_free = draft.side(true).iter().any(Option::is_none);
    let (mut clicked, mut asked, mut open_build, mut move_seat) = (None, None, None, None);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
        for enemy in [false, true] {
            let can_move = if enemy { team_has_free } else { enemy_has_free };
            ui.vertical(|ui| {
                ui.set_width(team_total);
                let free = draft.side(enemy).iter().position(Option::is_none);
                let filled = draft.side(enemy).iter().flatten().count();
                let (label, active) = if mode == Mode::AllPick {
                    (if enemy { tr!(EnemySide) } else { tr!(PickSide) }, draft.seat.enemy == enemy && free.is_some())
                } else {
                    (if enemy { tr!(TheEnemy) } else { tr!(YourTeam) }, draft.cm_active_step().is_some_and(|s| draft.cm_enemy(s) == enemy))
                };
                if team_header(ui, label, enemy, active, filled, mode == Mode::AllPick && free.is_some())
                    && let Some(place) = free
                {
                    let same_role = Seat { enemy, place: draft.seat.place };
                    clicked = Some(if draft.at(same_role).is_none() { same_role } else { Seat { enemy, place } });
                }
                ui.horizontal(|ui| {
                    for (phase, places) in phases.iter().enumerate() {
                        for &place in *places {
                            let seat = Seat { enemy, place };
                            if place > 0 {
                                ui.add_space(if place == places[0] { PICK_PHASE_GAP } else { PICK_GAP });
                            }
                            let id = draft.at(seat);
                            let hero = id.and_then(|id| catalog.any_hero(id));
                            let filling = match mode {
                                Mode::AllPick => draft.seat == seat,
                                Mode::CaptainsMode => active_cm_pick == Some(seat),
                            };
                            let seat_role = draft.role(seat);
                            let look = SeatLook { size, filling, yours: own == Some(seat), enemy, can_move, phase: lang::t(phase_names[phase]), role: seat_role };
                            let did = seat_button(ui, pictures, &look, hero, id);
                            if did.open_build
                                && let Some(id) = id
                            {
                                open_build = Some((id.to_string(), seat_role, enemy));
                            } else if did.move_team {
                                move_seat = Some(seat);
                            } else if did.clicked {
                                clicked = Some(seat);
                            }
                            if let Some(other) = did.role {
                                asked = Some((seat, other));
                            }
                        }
                    }
                });
            });
            if !enemy {
                ui.add_space(TEAM_BETWEEN);
            }
        }
    });
    if let Some(build) = open_build {
        answer.to_build = Some(build);
    } else if let Some(seat) = move_seat {
        draft.move_to_other_team(seat, mode);
    } else if let Some(seat) = clicked {
        match mode {
            Mode::AllPick => {
                if draft.at(seat).is_some() {
                    draft.empty(seat);
                }
                draft.focus_seat(seat);
            }
            Mode::CaptainsMode => {
                let step = draft.cm_step_for_seat(seat);
                match draft.at(seat).is_some() {
                    true => draft.cm_clear(step),
                    false => draft.focus_cm_step(step),
                }
            }
        }
    }
    if let Some((seat, other)) = asked {
        draft.set_role(seat, other);
    }
}

fn cm_bans(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft) {
    const GAP: f32 = 4.0;
    const PHASE_GAP: f32 = 10.0;
    let (_, team_total) = team_pick_width(ui.available_width());
    let ban_gaps = 4.0 * GAP + 2.0 * PHASE_GAP;
    let ban_wide = ((team_total - ban_gaps) / CM_BANS as f32).clamp(24.0, 76.0).floor();
    let slack = (team_total - (CM_BANS as f32 * ban_wide + ban_gaps)).max(0.0);
    let (phase_extra, between_extra) = if ban_wide < 76.0 {
        let first = (slack / 2.0).floor();
        ([first, slack - first], 0.0)
    } else {
        ([0.0, 0.0], slack)
    };
    let size = vec2(ban_wide, (ban_wide * 0.56).clamp(18.0, 38.0).round());
    let active = draft
        .cm_active_step()
        .filter(|step| step.action == Action::Ban)
        .map(|step| (draft.cm_enemy(step), step.slot));
    let mut clicked: Option<(bool, usize)> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        for enemy in [false, true] {
            if enemy {
                ui.add_space(TEAM_BETWEEN + between_extra);
            }
            let is_first = enemy != draft.we_pick_first;
            let groups = if is_first { &CM_BAN_PHASES_FIRST } else { &CM_BAN_PHASES_SECOND };
            for (phase, slots) in groups.iter().enumerate() {
                for &slot in *slots {
                    if slot > 0 {
                        ui.add_space(if slot == slots[0] { PHASE_GAP + phase_extra[phase - 1] } else { GAP });
                    }
                    let id = draft.cm_bans_side(enemy)[slot].as_deref();
                    let hero = id.and_then(|id| catalog.any_hero(id));
                    let filling = active == Some((enemy, slot));
                    if cm_ban_slot(ui, pictures, size, filling, lang::t(CM_BAN_PHASE_NAMES[phase]), hero, id) {
                        clicked = Some((enemy, slot));
                    }
                }
            }
        }
    });
    if let Some((enemy, slot)) = clicked {
        let step = draft.cm_step_for_ban(enemy, slot);
        if draft.cm_bans_side(enemy)[slot].is_some() {
            draft.cm_clear(step);
        } else {
            draft.focus_cm_step(step);
        }
    }
}

fn cm_ban_slot(ui: &mut Ui, pictures: &mut Pictures, size: egui::Vec2, filling: bool, phase: &str, hero: Option<&Hero>, id: Option<&str>) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let taken = id.is_some();
    paint_slot_base(ui, pictures, rect, &response, response.hovered(), 6, hero, taken, filling, theme::bad(), "×", 12.0, true);
    let name = hero.map_or(id.unwrap_or_default(), |hero| hero.name.as_str());
    let hint = match (taken, filling) {
        (true, _) => tr!(CmBanSlotTaken, hero = name),
        (false, true) => tr!(CmBanSlotFilling, phase),
        (false, false) => tr!(CmBanSlotFree, phase),
    };
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked()
}

fn cm_step_banner(ui: &mut Ui, draft: &Draft) {
    let (text, color) = match draft.cm_active_step() {
        None => (tr!(CmDraftDone).to_string(), theme::good()),
        Some(step) => {
            let num = draft.cm_step + 1;
            let enemy = draft.cm_enemy(step);
            let phase = match step.action {
                Action::Ban => lang::t(CM_BAN_PHASE_NAMES[step.phase]),
                Action::Pick => lang::t(CM_PICK_PHASE_NAMES[step.phase]),
            };
            match (step.action, enemy) {
                (Action::Ban, false) => (tr!(CmStepYourBan, step = num, phase), theme::bad()),
                (Action::Ban, true) => (tr!(CmStepEnemyBan, step = num, phase), theme::text_dim()),
                (Action::Pick, false) => (tr!(CmStepYourPick, step = num, phase), theme::accent_text()),
                (Action::Pick, true) => (tr!(CmStepEnemyPick, step = num, phase), theme::text_dim()),
            }
        }
    };
    ui.label(egui::RichText::new(text).color(color).strong().size(theme::SMALL + 0.5));
}

struct SeatLook {
    size: egui::Vec2,
    filling: bool,
    yours: bool,
    enemy: bool,
    can_move: bool,
    phase: &'static str,
    role: Role,
}

struct Did {
    clicked: bool,
    role: Option<Role>,
    open_build: bool,
    move_team: bool,
}

fn seat_button(ui: &mut Ui, pictures: &mut Pictures, look: &SeatLook, hero: Option<&Hero>, id: Option<&str>) -> Did {
    let (rect, response) = ui.allocate_exact_size(look.size, Sense::click());
    let narrow = look.size.x < 70.0;
    let side = if narrow { 17.0 } else { 23.0 };
    let plate = Rect::from_min_size(pos2(rect.left() + 4.0, rect.bottom() - side - 4.0), vec2(side, side));
    let badge = ui.interact(plate, response.id.with("role"), Sense::click());
    let (taken, filling) = (id.is_some(), look.filling);
    let build_plate = Rect::from_min_size(pos2(rect.right() - side - 4.0, rect.bottom() - side - 4.0), vec2(side, side));
    let build_badge = taken.then(|| ui.interact(build_plate, response.id.with("build"), Sense::click()));
    let seat_hovered = response.hovered()
        && !badge.hovered()
        && !ui.rect_contains_pointer(plate)
        && !build_badge.as_ref().is_some_and(|b| b.hovered() || ui.rect_contains_pointer(build_plate));
    paint_slot_base(ui, pictures, rect, &response, seat_hovered, 7, hero, taken, filling, side_ink(look.enemy), "+", if narrow { 15.0 } else { 21.0 }, false);
    theme::focus_ring(ui, &response, rect);
    theme::focus_ring(ui, &badge, plate);
    if let Some(build) = &build_badge {
        theme::focus_ring(ui, build, build_plate);
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let corner = CornerRadius::same(if narrow { 4 } else { 6 });
        let over = badge.hovered();
        let fill = match (look.yours, over) {
            (true, _) => theme::calm(),
            (false, true) => Color32::from_black_alpha(240),
            (false, false) => Color32::from_black_alpha(190),
        };
        painter.rect_filled(plate, corner, fill);
        if over {
            painter.rect_stroke(plate, corner, Stroke::new(1.0, Color32::from_white_alpha(150)), StrokeKind::Inside);
        }
        let ink = if over || look.yours { Color32::WHITE } else { Color32::from_gray(0xdc) };
        widgets::role_drawing(painter, pictures, look.role, plate.shrink(if narrow { 2.0 } else { 3.5 }), ink);

        if let Some(build_resp) = &build_badge {
            let b_over = build_resp.hovered();
            let b_fill = if b_over { theme::calm() } else { Color32::from_black_alpha(190) };
            painter.rect_filled(build_plate, corner, b_fill);
            if b_over {
                painter.rect_stroke(build_plate, corner, Stroke::new(1.0, Color32::from_white_alpha(150)), StrokeKind::Inside);
            }
            let b_ink = if b_over { Color32::WHITE } else { Color32::from_gray(0xdc) };
            icons::paint(painter, icons::Icon::Builds, build_plate.shrink(if narrow { 2.0 } else { 3.5 }), b_ink);
        }

        if look.yours && !narrow {
            let words = painter.layout_no_wrap(tr!(You).to_string(), theme::heavy(10.0), Color32::WHITE);
            let tag = Rect::from_min_size(rect.min + vec2(4.0, 4.0), words.size() + vec2(10.0, 4.0));
            painter.rect_filled(tag, CornerRadius::same(7), theme::calm());
            painter.galley(tag.min + vec2(5.0, 2.0), words, Color32::WHITE);
        }
    }

    let chosen = widgets::popup_menu_on(&badge, pictures, look.role, ROLES_WIDE, Line::of_role, Role::ALL);
    let whose = if look.yours { tr!(YourPlace) } else { "" };
    badge.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{}{whose}", tr!(RoleBadgeHint, role = words::role(look.role))));

    let open_build_badge = build_badge.is_some_and(|badge| {
        badge
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr!(OpenBuildForRole, role = words::role(look.role)))
            .clicked()
    });

    let (mut open_build_menu, mut move_team, mut remove) = (false, false, false);
    if taken {
        response.context_menu(|ui| {
            if ui.button(tr!(OpenBuildForRole, role = words::role(look.role))).clicked() {
                open_build_menu = true;
            }
            let move_label = if look.enemy { tr!(MoveToTeam) } else { tr!(MoveToEnemy) };
            if ui.add_enabled(look.can_move, egui::Button::new(move_label)).clicked() {
                move_team = true;
            }
            if ui.button(tr!(RemoveSeat)).clicked() {
                remove = true;
            }
        });
    }

    let name = hero.map_or(id.unwrap_or_default(), |hero| hero.name.as_str());
    let hint = match (taken, filling) {
        (true, _) => tr!(SeatTaken, hero = name),
        (false, true) => format!("{}{whose}", tr!(SeatFilling, phase = look.phase)),
        (false, false) => format!("{}{whose}", tr!(SeatFree, phase = look.phase)),
    };
    let clicked = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked();
    let open_build = open_build_badge || open_build_menu;
    Did { clicked: (clicked || remove) && !open_build && !move_team, role: chosen, open_build, move_team }
}

pub(super) fn delta_color(delta: f32) -> Color32 {
    if delta >= WORTH_NAMING {
        theme::good()
    } else if delta <= -WORTH_NAMING {
        theme::bad()
    } else {
        theme::text_dim()
    }
}

fn paint_verdict_bar(ui: &mut Ui, catalog: &Catalog, chance: f32, lane_verdicts: &[LaneVerdict], room: f32) -> (egui::Response, &'static str, Color32) {
    const BAR: egui::Vec2 = vec2(214.0, 22.0);
    const ROUND: u8 = 7;
    let (words, color) = verdict_words(chance);
    let team = chance.round().clamp(1.0, 99.0);
    let font = theme::heavy(12.0);
    let ours_galley = ui.painter().layout_no_wrap(tr!(BarYourTeam, share = format!("{team:.0}")), font.clone(), Color32::WHITE);
    let theirs_galley = ui.painter().layout_no_wrap(tr!(BarTheEnemy, share = format!("{:.0}", 100.0 - team)), font.clone(), Color32::WHITE);
    let named = (ours_galley.size().x + theirs_galley.size().x + 30.0).max(BAR.x);
    let short = room < named;
    let wide = if short { room.min(130.0) } else { named };
    let (rect, bar) = ui.allocate_exact_size(vec2(wide, BAR.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let split = rect.left() + rect.width() * team / 100.0;
        painter.rect_filled(rect, CornerRadius::same(ROUND), theme::bad());
        painter.rect_filled(Rect::from_min_max(rect.min, pos2(split, rect.bottom())), CornerRadius { nw: ROUND, sw: ROUND, ne: 0, se: 0 }, theme::good());
        if short {
            painter.text(pos2(rect.left() + 9.0, rect.center().y), Align2::LEFT_CENTER, format!("{team:.0}%"), font.clone(), Color32::WHITE);
            painter.text(pos2(rect.right() - 9.0, rect.center().y), Align2::RIGHT_CENTER, format!("{:.0}%", 100.0 - team), font, Color32::WHITE);
        } else {
            painter.galley(pos2(rect.left() + 9.0, rect.center().y - ours_galley.size().y / 2.0), ours_galley, Color32::WHITE);
            painter.galley(pos2(rect.right() - 9.0 - theirs_galley.size().x, rect.center().y - theirs_galley.size().y / 2.0), theirs_galley, Color32::WHITE);
        }
    }
    let bar = bar.on_hover_ui(|ui| {
        ui.set_max_width(400.0);
        ui.label(tr!(VerdictHint, verdict = words, ours = format!("{team:.0}"), theirs = format!("{:.0}", 100.0 - team)));
        if !lane_verdicts.is_empty() {
            ui.add_space(4.0);
            ui.separator();
            for lv in lane_verdicts {
                let ours_str = lv.ours.iter().map(|id| hero_name_of(catalog, id)).collect::<Vec<_>>().join(", ");
                let theirs_str = lv.theirs.iter().map(|id| hero_name_of(catalog, id)).collect::<Vec<_>>().join(", ");
                let mut job = egui::text::LayoutJob::default();
                let small = FontId::proportional(theme::SMALL);
                let bold = theme::heavy(theme::SMALL);
                job.append(&format!("{} ({ours_str}) — {}: ", words::role(lv.lane_role), tr!(LaneVsLabel, names = theirs_str)), 0.0, egui::TextFormat::simple(small, theme::text_dim()));
                job.append(&format!("{}%", signed(lv.delta)), 0.0, egui::TextFormat::simple(bold, delta_color(lv.delta)));
                ui.label(job);
            }
        }
    });
    (bar, words, color)
}

fn verdict(ui: &mut Ui, catalog: &Catalog, chance: f32, lane_verdicts: &[LaneVerdict]) {
    ui.add_space(14.0);
    let room = ui.available_width().max(0.0);
    let (_, words, color) = paint_verdict_bar(ui, catalog, chance, lane_verdicts, room);
    let said = ui.painter().layout_no_wrap(words.to_string(), theme::heavy(13.0), color);
    if said.size().x + 10.0 <= ui.available_width() {
        ui.add_space(2.0);
        let (rect, _) = ui.allocate_exact_size(said.size(), Sense::hover());
        ui.painter().galley(rect.min, said, color);
    }
}

fn verdict_row(ui: &mut Ui, catalog: &Catalog, chance: f32, lane_verdicts: &[LaneVerdict]) {
    ui.horizontal(|ui| {
        let (words, color) = verdict_words(chance);
        let said = ui.painter().layout_no_wrap(words.to_string(), theme::heavy(13.0), color);
        let (rect, _) = ui.allocate_exact_size(vec2(said.size().x, 22.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            ui.painter().galley(pos2(rect.left(), rect.center().y - said.size().y / 2.0), said, color);
        }
        let room = (ui.available_width() - 14.0).max(0.0);
        paint_verdict_bar(ui, catalog, chance, lane_verdicts, room);
    });
}

fn to_build(ui: &mut Ui, own: Option<&str>) -> bool {
    let mut go = false;
    ui.horizontal(|ui| {
        let words = own.map_or_else(|| tr!(GoToBuild).to_string(), |name| tr!(GoToBuildOf, hero = name));
        let button = egui::Button::new(theme::title(words, 17.0).color(Color32::WHITE)).fill(theme::accent()).min_size(vec2(230.0, 44.0));
        let asked = ui.add_enabled(own.is_some(), button);
        match own {
            Some(name) => go = asked.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(GoToBuildHint, hero = name)).clicked(),
            None => {
                ui.add_space(4.0);
                ui.label(dim(tr!(ChooseRoleForBuild)).small());
            }
        }
    });
    go
}

#[allow(clippy::too_many_arguments)]
fn fitting(
    ui: &mut Ui,
    catalog: &Catalog,
    pictures: &mut Pictures,
    draft: &mut Draft,
    mode: Mode,
    my_role: Option<Role>,
    cached: Option<&DraftCache>,
    answer: &mut Answer,
) {
    let fitting = draft.search_heroes(catalog, mode);
    let mut banned = None;
    let mut open_build = None;
    let cm_step = (mode == Mode::CaptainsMode).then(|| draft.cm_active_step()).flatten();
    let free = match mode {
        Mode::AllPick => draft.at(draft.seat).is_none(),
        Mode::CaptainsMode => cm_step.is_some(),
    };
    let (build_role, build_enemy) = match cm_step {
        Some(step) if step.action == Action::Pick => {
            let seat = Seat { enemy: draft.cm_enemy(step), place: step.slot };
            (draft.role(seat), seat.enemy)
        }
        Some(step) => (my_role.unwrap_or(Role::Mid), !draft.cm_enemy(step)),
        None => {
            let seat = cached.map_or(draft.seat, |c| c.pick_seat);
            (draft.role(seat), seat.enemy)
        }
    };
    let note = match (fitting.is_empty(), free, cm_step) {
        (true, _, _) => tr!(NoFreeHero),
        (false, false, _) => tr!(TeamsFull),
        (false, true, Some(step)) if step.action == Action::Ban && draft.cm_enemy(step) => tr!(GoesToEnemyBan),
        (false, true, Some(step)) if step.action == Action::Ban => tr!(GoesToYourBan),
        (false, true, Some(step)) if draft.cm_enemy(step) => tr!(GoesToEnemy),
        (false, true, Some(_)) => tr!(GoesToTeam),
        (false, true, None) if draft.seat.enemy => tr!(GoesToEnemy),
        (false, true, None) => tr!(GoesToTeam),
    };
    let ban = fitting.first().filter(|_| mode == Mode::AllPick).map(|first| (first, tr!(BanHero, hero = first.name)));
    let wide = |text: &str, font: FontId| ui.painter().layout_no_wrap(text.to_string(), font, theme::text()).size().x;
    let spacing = ui.spacing();
    let mut line = wide(tr!(HeroesThatFit), theme::heavy(16.0)) + spacing.item_spacing.x + wide(note, egui::TextStyle::Small.resolve(ui.style()));
    if let Some((_, words)) = &ban {
        line += spacing.item_spacing.x + wide(words, egui::TextStyle::Button.resolve(ui.style())) + 2.0 * spacing.button_padding.x;
    }
    let beside = line <= ui.available_width();
    ui.horizontal(|ui| {
        ui.label(theme::title(tr!(HeroesThatFit), 16.0));
        if beside {
            ui.label(dim(note).small());
        }
        if let Some((first, words)) = ban {
            let ban = ui.add(egui::Button::new(words).small());
            if ban.on_hover_text(tr!(BanHeroHint, hero = first.name)).clicked() {
                banned = Some(first.id.clone());
            }
        }
    });
    if !beside {
        ui.label(dim(note).small());
    }
    if let Some(hero) = banned {
        draft.ban(&hero);
        return;
    }
    if !free {
        return;
    }
    let cm_ban_active = cm_step.is_some_and(|step| step.action == Action::Ban);
    let score_for = |hero_id: &str| -> Option<&str> {
        let cached = cached?;
        if cm_ban_active {
            cached.cm_ban_rows.iter().find(|r| r.suggestion.hero == hero_id).map(|r| r.number_text.as_str())
        } else {
            cached.pick_rows.iter().find(|r| r.suggestion.hero == hero_id).map(|r| r.number_text.as_str())
        }
    };
    let chosen = widgets::hero_search_tiles(ui, "fitting", pictures, &fitting, score_for, |response, hero| {
        response.context_menu(|ui| {
            if ui.button(tr!(OpenBuildShort)).clicked() {
                open_build = Some((hero.id.clone(), build_role, build_enemy));
            }
            if mode == Mode::AllPick && ui.button(tr!(Ban)).clicked() {
                banned = Some(hero.id.clone());
            }
        });
    });
    if let Some((hero, role, for_enemy)) = open_build {
        draft.search.clear();
        answer.to_build = Some((hero, role, for_enemy));
    } else if let Some(hero) = banned {
        draft.ban(&hero);
    } else if let Some(hero) = chosen {
        match mode {
            Mode::AllPick => draft.seat_hero(&hero),
            Mode::CaptainsMode => draft.cm_put(draft.cm_step, &hero),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cm_ban_suggestions(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, numbers: &Numbers, fetching: bool, choices: &Choices<'_>, answer: &mut Answer) {
    let cached = draft.cached(catalog, numbers, choices);
    let enemy_ban = cached.cm_enemy_ban;
    let rows = &cached.cm_ban_rows;
    let avail = ui.available_width().max(0.0);
    let title = if enemy_ban { tr!(CmBansForEnemy) } else { tr!(CmBansForTeam) };
    let hint = if enemy_ban { tr!(CmHintEnemyBan) } else { tr!(CmHintYourBan) };
    let hint_w = ui.painter().layout_no_wrap(hint.to_string(), FontId::proportional(theme::SMALL), theme::text_dim()).size().x;
    let credit_w = widgets::credit_bar_width(ui, &numbers.source, &numbers.patch, numbers.age_in_days(choices.now));

    ui.add(egui::Label::new(theme::title(title, 16.0)).wrap());
    if hint_w + 16.0 + credit_w <= avail {
        ui.horizontal(|ui| {
            ui.label(dim(hint).small());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
        });
    } else {
        ui.add(egui::Label::new(dim(hint).small()).wrap());
        ui.horizontal(|ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
    }
    let widest = ui.painter().layout_no_wrap("+00.0%".to_string(), theme::heavy(16.0), theme::text()).size().x;
    let mut chosen = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        egui::ScrollArea::vertical().id_salt("cm bans").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
            for idx in range {
                if hero_row(ui, pictures, RowInput::Ban { row: &rows[idx], enemy_ban }, widest, catalog) == Some(Clicked::Row) {
                    chosen = Some(rows[idx].suggestion.hero.clone());
                }
            }
        });
    });
    if let Some(hero) = chosen {
        draft.cm_put(draft.cm_step, &hero);
    }
}

#[allow(clippy::too_many_arguments)]
fn suggestions(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, numbers: &Numbers, fetching: bool, choices: &Choices<'_>, answer: &mut Answer) {
    let (role, style, mode) = (choices.role, choices.style, choices.mode);
    let cached = draft.cached(catalog, numbers, choices);
    let (seat, whose, popular) = (cached.pick_seat, cached.whose, cached.popular);
    let rows = &cached.pick_rows;
    let seat_role = draft.role(seat);
    let this_week = !popular && draft.nothing_picked() && style == Style::Team;
    let no_pool = whose == Whose::Everyone && choices.mine.is_empty() && is_theirs(draft, seat, role);

    let avail = ui.available_width().max(0.0);
    let title = if popular {
        popular_list_title(seat, seat_role, draft.own_seat(role) == Some(seat))
    } else {
        list_title(seat, seat_role, draft.own_seat(role) == Some(seat), this_week)
    };
    let show_whose = whose != Whose::Everyone;
    let whose_words = [tr!(MyHeroes), tr!(AllHeroesHalf)];
    let title_w = ui.painter().layout_no_wrap(title.clone(), theme::heavy(16.0), theme::text()).size().x;
    let switch_w = if show_whose { widgets::halves_width(ui, whose_words) } else { 0.0 };

    let mut switch = |ui: &mut Ui| {
        let hints = [tr!(OnlyMine), tr!(EveryInRole)];
        if let Some(index) = widgets::halves(ui, "draft whose", 26.0, whose_words, Some(hints), usize::from(whose != Whose::Mine)) {
            answer.all_heroes = Some(index == 1);
        }
    };
    if show_whose && title_w + 14.0 + switch_w <= avail {
        ui.horizontal(|ui| {
            ui.label(theme::title(&title, 16.0));
            ui.add_space(6.0);
            switch(ui);
        });
    } else {
        ui.add(egui::Label::new(theme::title(&title, 16.0)).wrap());
        if show_whose {
            ui.horizontal(|ui| switch(ui));
        }
    }

    let hint = if popular {
        tr!(HintPopular)
    } else {
        match (style, seat.enemy, this_week && numbers.has_weeks()) {
            (_, _, true) => tr!(HintWeeks),
            (Style::Team, true, false) => tr!(HintEnemyTeam),
            (Style::Team, false, false) => tr!(HintTeam),
            (Style::Lane, true, false) => tr!(HintEnemyLane),
            (Style::Lane, false, false) => tr!(HintLane),
        }
    };
    let left_text = if no_pool { tr!(PoolInSettings) } else { hint };
    let left_w = ui.painter().layout_no_wrap(left_text.to_string(), FontId::proportional(theme::SMALL), theme::text_dim()).size().x + if no_pool { 12.0 } else { 0.0 };
    let credit_w = widgets::credit_bar_width(ui, &numbers.source, &numbers.patch, numbers.age_in_days(choices.now));
    if left_w + 16.0 + credit_w <= avail {
        ui.horizontal(|ui| {
            if no_pool {
                answer.open_pool = pool_link(ui, left_text);
            } else {
                ui.label(dim(left_text).small());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
        });
    } else {
        if no_pool {
            answer.open_pool = pool_link(ui, left_text);
        } else {
            ui.add(egui::Label::new(dim(left_text).small()).wrap());
        }
        ui.horizontal(|ui| show_credit(ui, draft, numbers, fetching, choices.now, answer));
    }
    if whose == Whose::NoneOfMine {
        ui.add(egui::Label::new(dim(tr!(NoneOfMine, role = words::as_played(seat_role))).small()).wrap());
    }
    if rows.is_empty() {
        ui.label(dim(tr!(NoneInRole)));
        return;
    }

    let enemy_picked = !draft.heroes(!seat.enemy).is_empty();
    let widest = ui.painter().layout_no_wrap("+00.0%".to_string(), theme::heavy(16.0), theme::text()).size().x;
    let (mut picks, mut bans) = (None, None);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        egui::ScrollArea::vertical().id_salt("suggestions").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
            for place in range {
                let item = &rows[place];
                let input = RowInput::Pick {
                    row: item,
                    role: seat_role,
                    style,
                    suggest: !seat.enemy && place < SUGGESTED,
                    popular,
                    show_cross: mode == Mode::AllPick,
                    show_pool_star: item.in_pool && whose != Whose::Mine,
                };
                match hero_row(ui, pictures, input, widest, catalog) {
                    Some(Clicked::Row) => picks = Some(item.suggestion.hero.clone()),
                    Some(Clicked::Cross) => bans = Some(item.suggestion.hero.clone()),
                    Some(Clicked::Suggest) => answer.suggest = Some(suggest_line(&item.hero_name, seat_role, enemy_picked)),
                    Some(Clicked::Build) => answer.to_build = Some((item.suggestion.hero.clone(), seat_role, seat.enemy)),
                    None => {}
                }
            }
        });
    });
    if let Some(hero) = bans {
        draft.ban(&hero);
    } else if let Some(hero) = picks {
        match mode {
            Mode::AllPick => draft.seat_hero_at(seat, &hero),
            Mode::CaptainsMode => draft.cm_put(draft.cm_step_for_seat(seat), &hero),
        }
    }
}

fn pool_link(ui: &mut Ui, words: &str) -> bool {
    let link = ui.add(egui::Button::new(egui::RichText::new(words).small().underline().color(theme::text_dim())).frame(false));
    link.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(PoolInSettingsHint)).clicked()
}

fn bans(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, nominees: &[Suggestion], role: Option<Role>) {
    if nominees.is_empty() && draft.banned.is_empty() {
        return;
    }
    let (mut ban, mut unban) = (None, None);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if !nominees.is_empty() {
            ui.label(dim(tr!(NominateBan)).small());
            for nominee in nominees {
                let picture = catalog.any_hero(&nominee.hero).and_then(|hero| hero.picture.as_deref());
                let response = widgets::chip(ui, pictures, picture, hero_name_of(catalog, &nominee.hero), false).on_hover_ui(|ui| {
                    let why = ban_words(nominee, role, catalog);
                    ui.label(tr!(ClickToBan, why));
                });
                if response.clicked() {
                    ban = Some(nominee.hero.clone());
                }
            }
        }
        if !draft.banned.is_empty() {
            if !nominees.is_empty() {
                ui.add_space(10.0);
            }
            ui.label(dim(tr!(BannedLabel)).small());
            for hero in &draft.banned {
                let picture = catalog.any_hero(hero).and_then(|hero| hero.picture.as_deref());
                if widgets::chip(ui, pictures, picture, hero_name_of(catalog, hero), true).on_hover_text(tr!(BannedHint)).clicked() {
                    unban = Some(hero.clone());
                }
            }
        }
    });
    if let Some(hero) = ban {
        draft.ban(&hero);
    }
    if let Some(hero) = unban {
        draft.unban(&hero);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Clicked {
    Row,
    Cross,
    Suggest,
    Build,
}

enum RowInput<'a> {
    Pick {
        row: &'a PickRow,
        role: Role,
        style: Style,
        suggest: bool,
        popular: bool,
        show_cross: bool,
        show_pool_star: bool,
    },
    Ban {
        row: &'a BanRow,
        enemy_ban: bool,
    },
}

fn hero_row(ui: &mut Ui, pictures: &mut Pictures, input: RowInput<'_>, widest: f32, catalog: &Catalog) -> Option<Clicked> {
    const PORTRAIT: egui::Vec2 = vec2(78.0, 44.0);
    let (rect, response) = ui.allocate_exact_size(vec2((ui.available_width() - 14.0).max(0.0), ROW), Sense::click());

    let (suggestion, hero_name, hero_picture, number_text, summary_text, number_color, trend, show_cross, suggest, show_build, show_pool_star) = match input {
        RowInput::Pick { row, popular, show_cross, suggest, show_pool_star, .. } => {
            let color = if popular { theme::accent_text() } else { delta_color(row.suggestion.points) };
            (&row.suggestion, &row.hero_name, row.hero_picture.as_deref(), &row.number_text, &row.short_summary, color, row.trend, show_cross, suggest, true, show_pool_star)
        }
        RowInput::Ban { row, .. } => {
            let color = delta_color(-row.suggestion.points);
            (&row.suggestion, &row.hero_name, row.hero_picture.as_deref(), &row.number_text, &row.summary, color, None, false, false, false, false)
        }
    };

    let cross = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(28.0, 28.0));
    let hide = show_cross.then(|| ui.interact(cross, response.id.with("hide"), Sense::click()));
    let right_anchor = if show_cross { cross.left() - 12.0 } else { rect.right() - 14.0 };
    let worded = rect.width() >= SUGGEST_IN_WORDS;
    let label = (suggest && worded).then(|| ui.painter().layout_no_wrap(tr!(SuggestToTeam).to_string(), FontId::proportional(theme::SMALL + 0.5), theme::text()));
    let number_slot = right_anchor - widest;
    let tell = suggest.then(|| {
        let size = label.as_ref().map_or(vec2(30.0, 28.0), |label| vec2(label.size().x + 22.0, 28.0));
        let area = Rect::from_min_size(pos2(number_slot - 14.0 - size.x, rect.center().y - size.y / 2.0), size);
        (area, ui.interact(area, response.id.with("suggest"), Sense::click()))
    });
    let build_worded = show_build && rect.width() >= 760.0 && !(suggest && worded);
    let build_label = build_worded.then(|| ui.painter().layout_no_wrap(tr!(OpenBuildShort).to_string(), FontId::proportional(theme::SMALL + 0.5), theme::text()));
    let build_btn = show_build.then(|| {
        let size = build_label.as_ref().map_or(vec2(30.0, 28.0), |label| vec2(label.size().x + 20.0, 28.0));
        let right = tell.as_ref().map_or(number_slot - 14.0, |(area, _)| area.left() - 8.0);
        let area = Rect::from_min_size(pos2(right - size.x, rect.center().y - size.y / 2.0), size);
        (area, ui.interact(area, response.id.with("build"), Sense::click()))
    });

    let portrait = Rect::from_min_size(pos2(rect.left() + 7.0, rect.center().y - PORTRAIT.y / 2.0), PORTRAIT);
    let words_end_est = build_btn.as_ref().map_or(number_slot, |(area, _)| area.left());
    let left = portrait.right() + 12.0;
    let room = (words_end_est - 14.0 - left).max(40.0);
    let name_room = if show_pool_star && room > 60.0 { room - 18.0 } else { room };
    let name_galley = widgets::ellipsized_galley(ui.painter(), hero_name, theme::heavy(15.0), theme::text(), name_room, 1);
    let name_right = left + name_galley.size().x;
    let star_center = pos2(name_right + 10.0, rect.top() + 9.0 + 9.0);
    let pool_star = (show_pool_star && star_center.x + 6.0 <= words_end_est - 10.0).then(|| {
        let star_rect = Rect::from_center_size(star_center, vec2(14.0, 14.0));
        (star_center, ui.interact(star_rect, response.id.with("pool"), Sense::click()))
    });

    let hide_hovered = hide.as_ref().is_some_and(egui::Response::hovered);
    let tell_hovered = tell.as_ref().is_some_and(|(_, button)| button.hovered());
    let build_hovered = build_btn.as_ref().is_some_and(|(_, button)| button.hovered());
    let star_hovered = pool_star.as_ref().is_some_and(|(_, resp)| resp.hovered());

    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(
            response.id.with("lit"),
            response.hovered() || hide_hovered || tell_hovered || build_hovered || star_hovered,
            0.12,
        );
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(theme::ROUND), theme::card().lerp_to_gamma(theme::card_hover(), lit));
        tiles::fill_with(painter, pictures, hero_picture, portrait, 6, 1.0);
        theme::focus_ring(ui, &response, rect);

        if show_cross {
            let ink = if hide_hovered { theme::text() } else { theme::text_dim() };
            painter.text(cross.center(), Align2::CENTER_CENTER, "×", FontId::proportional(20.0), ink);
        }
        let number = painter.layout_no_wrap(number_text.clone(), theme::heavy(16.0), number_color);
        let number_left = right_anchor - number.size().x;
        painter.galley(pos2(number_left, rect.center().y - number.size().y / 2.0), number, number_color);

        let mut words_end = number_left;
        if let Some((area, _)) = &tell {
            let fill = if tell_hovered { theme::accent().gamma_multiply(if theme::is_day() { 0.18 } else { 0.26 }) } else { theme::text().gamma_multiply(0.06) };
            let edge = if tell_hovered { theme::accent() } else { theme::line() };
            painter.rect_filled(*area, CornerRadius::same(7), fill);
            painter.rect_stroke(*area, CornerRadius::same(7), Stroke::new(1.0, edge), StrokeKind::Inside);
            let ink = if tell_hovered { theme::accent_text() } else { theme::text() };
            match label {
                Some(label) => painter.galley(pos2(area.center().x - label.size().x / 2.0, area.center().y - label.size().y / 2.0), label, ink),
                None => speech_bubble(painter, area.center(), ink),
            }
        }
        if let Some((area, _)) = &build_btn {
            words_end = area.left();
            let fill = if build_hovered { theme::accent().gamma_multiply(if theme::is_day() { 0.18 } else { 0.26 }) } else { theme::text().gamma_multiply(0.06) };
            let edge = if build_hovered { theme::accent() } else { theme::line() };
            painter.rect_filled(*area, CornerRadius::same(7), fill);
            painter.rect_stroke(*area, CornerRadius::same(7), Stroke::new(1.0, edge), StrokeKind::Inside);
            let ink = if build_hovered { theme::accent_text() } else { theme::text() };
            match build_label {
                Some(label) => painter.galley(pos2(area.center().x - label.size().x / 2.0, area.center().y - label.size().y / 2.0), label, ink),
                None => icons::paint(painter, icons::Icon::Builds, Rect::from_center_size(area.center(), vec2(15.0, 15.0)), ink),
            }
        }

        painter.galley(pos2(left, rect.top() + 9.0), name_galley, theme::text());
        let mut after_name = name_right;
        if let Some((center, _)) = &pool_star {
            paint_star(painter, *center, 5.2, theme::accent());
            after_name = center.x + 7.0;
        }
        if let Some((words, color, up)) = trend.and_then(trend_mark) {
            let said = painter.layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL), color);
            let at = pos2(after_name + 10.0, rect.top() + 9.0 + 9.5);
            if at.x + 12.0 + said.size().x <= words_end - 14.0 {
                let tip = if up { [at + vec2(0.0, -4.5), at + vec2(4.5, 3.0), at + vec2(-4.5, 3.0)] } else { [at + vec2(0.0, 4.5), at + vec2(4.5, -3.0), at + vec2(-4.5, -3.0)] };
                painter.add(egui::Shape::convex_polygon(tip.to_vec(), color, Stroke::NONE));
                painter.galley(pos2(at.x + 8.0, at.y - said.size().y / 2.0), said, color);
            }
        }
        let summary_room = (words_end - 14.0 - left).max(40.0);
        let skip_pct = usize::from(matches!(input, RowInput::Pick { popular: true, .. }));
        let mut words = widgets::painted_skipping_pct(summary_text, FontId::proportional(theme::SMALL), theme::text_dim(), summary_room, skip_pct);
        words.wrap.max_rows = 1;
        words.wrap.overflow_character = Some('…');
        painter.galley(pos2(left, rect.top() + 32.0), painter.layout_job(words), theme::text_dim());
    }

    if let Some(hide) = hide
        && hide.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(BannedCrossHint)).clicked()
    {
        return Some(Clicked::Cross);
    }
    if let Some((_, button)) = tell {
        let hint = if worded { tr!(SuggestHint) } else { tr!(SuggestHintShort) };
        if button.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            return Some(Clicked::Suggest);
        }
    }
    if let Some((_, button)) = build_btn
        && button.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(OpenBuildHint, hero = hero_name)).clicked()
    {
        return Some(Clicked::Build);
    }
    let star_clicked = pool_star.is_some_and(|(_, resp)| resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(InYourPool)).clicked());
    let response = response.on_hover_ui(|ui| {
        ui.set_max_width(420.0);
        ui.label(theme::title(hero_name, 16.0));
        let wr_line = tr!(WrAndMatches, wr = number(f64::from(suggestion.win_rate), 1), matches = with_spaces(suggestion.matches));
        ui.label(widgets::painted(&wr_line, FontId::proportional(theme::SMALL + 0.5), theme::text_dim(), 420.0));
        match input {
            RowInput::Pick { row, role, style, popular, .. } => {
                if popular {
                    let full = pick_summary(&row.suggestion, role, style, true, catalog, usize::MAX);
                    ui.label(widgets::painted_skipping_pct(&full, FontId::proportional(theme::BODY), theme::text(), 420.0, 1));
                } else {
                    paint_structured_reasons(ui, tr!(TipVsEnemies), tr!(TipWithAllies), &row.suggestion.reasons, catalog, 420.0);
                }
                if let Some(trend) = row.trend {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(tr!(TipTrend)).color(theme::text_dim()).strong().small());
                    ui.label(widgets::painted(&trend_words(trend, role), FontId::proportional(theme::BODY), theme::text(), 420.0));
                }
                ui.add_space(2.0);
                ui.label(dim(tr!(ClickToPut)).small());
            }
            RowInput::Ban { row, enemy_ban } => {
                if !row.suggestion.reasons.is_empty() {
                    let (against_head, with_head) = if enemy_ban {
                        (tr!(TipVsEnemies), tr!(TipWithAllies))
                    } else {
                        (tr!(TipCountersTeam), tr!(TipSynergizesEnemy))
                    };
                    paint_structured_reasons(ui, against_head, with_head, &row.suggestion.reasons, catalog, 420.0);
                } else if row.has_role_rule {
                    ui.label(widgets::painted(&row.summary, FontId::proportional(theme::BODY), theme::text(), 420.0));
                }
                ui.add_space(2.0);
                ui.label(dim(tr!(CmClickToBan)).small());
            }
        }
    });
    (response.on_hover_cursor(CursorIcon::PointingHand).clicked() || star_clicked).then_some(Clicked::Row)
}

pub(super) fn paint_structured_reasons(ui: &mut Ui, against_heading: &str, with_heading: &str, reasons: &[dme_core::draft::Reason], catalog: &Catalog, wide: f32) {
    for (heading, beside) in [(against_heading, false), (with_heading, true)] {
        let items: Vec<String> = reasons
            .iter()
            .filter(|r| r.beside == beside)
            .map(|r| tr!(HeroPoints, hero = hero_name_of(catalog, &r.hero), points = signed(r.points)))
            .collect();
        if !items.is_empty() {
            if ui.min_rect().height() > 0.0 {
                ui.add_space(2.0);
            }
            ui.label(egui::RichText::new(heading).color(theme::text_dim()).strong().small());
            ui.label(widgets::painted(&items.join(", "), FontId::proportional(theme::BODY), theme::text(), wide));
        }
    }
}

fn paint_star(painter: &egui::Painter, center: egui::Pos2, outer_r: f32, color: Color32) {
    let inner_r = outer_r * 0.44;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 10.0;
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        mesh.colored_vertex(pos2(center.x + angle.cos() * r, center.y + angle.sin() * r), color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn speech_bubble(painter: &egui::Painter, center: egui::Pos2, ink: Color32) {
    let body = Rect::from_center_size(center + vec2(0.0, -1.5), vec2(15.0, 10.0));
    painter.rect_stroke(body, CornerRadius::same(3), Stroke::new(1.4, ink), StrokeKind::Middle);
    let tail = [pos2(body.left() + 3.5, body.bottom()), pos2(body.left() + 3.0, body.bottom() + 4.5), pos2(body.left() + 7.5, body.bottom())];
    painter.add(egui::Shape::line(tail.to_vec(), Stroke::new(1.4, ink)));
    for dot in [-4.0, 0.0, 4.0] {
        painter.circle_filled(body.center() + vec2(dot, 0.0), 1.1, ink);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::page_frame;
    use super::*;

    #[test]
    fn choice_rows_wrap_first_pick_and_never_exceed_row_width() {
        let cm_760 = [
            (ChoiceGroup::Rank, 56.0 + 8.0 + 168.0),
            (ChoiceGroup::Role, 58.0 + 8.0 + 214.0),
            (ChoiceGroup::Mode, 120.0),
            (ChoiceGroup::FirstPick, 182.0),
        ];
        assert_eq!(
            pack_choice_rows(&cm_760, 652.0, 8.0),
            vec![vec![ChoiceGroup::Rank, ChoiceGroup::Role, ChoiceGroup::Mode], vec![ChoiceGroup::FirstPick]],
        );

        let cm_1280 = [
            (ChoiceGroup::Rank, 56.0 + 8.0 + RANKS_WIDE),
            (ChoiceGroup::Role, 58.0 + 8.0 + ROLES_WIDE),
            (ChoiceGroup::Mode, 195.0),
            (ChoiceGroup::FirstPick, 182.0),
        ];
        assert_eq!(
            pack_choice_rows(&cm_1280, 1172.0, 8.0),
            vec![vec![ChoiceGroup::Rank, ChoiceGroup::Role, ChoiceGroup::Mode, ChoiceGroup::FirstPick]],
        );

        let cm_500 = [
            (ChoiceGroup::Rank, 56.0 + 8.0 + BOX_LEAST),
            (ChoiceGroup::Role, 58.0 + 8.0 + BOX_LEAST),
            (ChoiceGroup::Mode, 120.0),
            (ChoiceGroup::FirstPick, 182.0),
        ];
        assert_eq!(
            pack_choice_rows(&cm_500, 500.0, 8.0),
            vec![vec![ChoiceGroup::Rank, ChoiceGroup::Role], vec![ChoiceGroup::Mode, ChoiceGroup::FirstPick]],
        );

        assert_eq!(
            pack_choice_rows(&cm_500, 350.0, 8.0),
            vec![vec![ChoiceGroup::Rank], vec![ChoiceGroup::Role, ChoiceGroup::Mode], vec![ChoiceGroup::FirstPick]],
        );
    }

    #[test]
    fn draft_choices_never_blow_out_panel_width_at_narrow_or_wide_windows() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);

        for panel_w in [500.0_f32, 652.0, 660.0, 920.0, 1172.0] {
            for mode in Mode::ALL {
                for chance in [None, Some(54.0)] {
                    let mut pictures = Pictures::new(&ctx);
                    let mut draft = Draft::default();
                    let catalog = Catalog::default();
                    let mut answer = Answer::default();
                    let chosen = Choices { rank: Rank::Legend, role: Some(Role::SoftSupport), style: Style::Team, mode, mine: &[], all_heroes: false, now: 0 };
                    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(panel_w, 560.0));
                    let overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                        choices(ui, &catalog, &mut pictures, &mut draft, &chosen, chance, &[], &mut answer);
                    });
                    assert!(overflow <= 0.5, "choices blew out panel at width={panel_w}, mode={mode:?}, chance={chance:?}: overflow={overflow}px");
                }
            }
        }

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1172.0, 560.0));
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let small = FontId::proportional(theme::SMALL);
            for language in lang::LANGUAGES {
                let text = |key| lang::text_in(language, key);
                let rank_label_w = ui.painter().layout_no_wrap(text(lang::T::MyRank).to_string(), small.clone(), theme::text_dim()).size().x;
                let role_label_w = ui.painter().layout_no_wrap(text(lang::T::MyRole).to_string(), small.clone(), theme::text_dim()).size().x;
                let fp_label_w = ui.painter().layout_no_wrap(text(lang::T::FirstPickLabel).to_string(), small.clone(), theme::text_dim()).size().x;
                let fp_group_w = fp_label_w + CHOICE_GAP + widgets::halves_width(ui, [text(lang::T::FirstPickUs), text(lang::T::FirstPickEnemy)]);
                for (row_w, expect_rows) in [(652.0_f32, 2_usize), (660.0, 2), (1172.0, 1)] {
                    let short = row_w < SHORT_ROW;
                    let mode_words = [text(lang::T::ModeAllPick), if short { text(lang::T::ModeCaptainsShort) } else { text(lang::T::ModeCaptains) }];
                    let mode_w = widgets::halves_width(ui, mode_words);
                    let (groups, ..) = choice_groups(row_w, rank_label_w, role_label_w, mode_w, Some(fp_group_w), false);
                    let rows = pack_choice_rows(&groups, row_w, CHOICE_GAP);
                    assert_eq!(rows.len(), expect_rows, "lang={} row_w={row_w}: rows={rows:?}", language.code);
                    for row in &rows {
                        let row_sum: f32 = row.iter().map(|g| groups.iter().find(|(k, _)| k == g).unwrap().1).sum::<f32>() + CHOICE_GAP * row.len().saturating_sub(1) as f32;
                        assert!(row_sum <= row_w, "lang={} row_w={row_w}: row {row:?} sum {row_sum} exceeded row_w", language.code);
                    }
                }
            }
        });
    }

    #[test]
    fn the_line_above_the_heroes_that_fit_never_widens_the_page() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);
        let (catalog, _) = catalog_and_numbers(&["axe", "keeper of the light"], 0, |_, _| 0, |_, _| 0);
        let mut pictures = Pictures::new(&ctx);
        for wide in (440..=1200).step_by(5) {
            for (mode, search) in [(Mode::AllPick, "axe"), (Mode::AllPick, "keeper"), (Mode::AllPick, "nobody"), (Mode::CaptainsMode, "keeper")] {
                let mut draft = Draft::default();
                draft.search = search.to_string();
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(wide as f32, 560.0));
                let overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                    fitting(ui, &catalog, &mut pictures, &mut draft, mode, None, None, &mut Answer::default());
                });
                assert!(overflow <= 0.5, "{search} in {mode:?} at width={wide}: overflow={overflow}px");
            }
        }
    }

    fn test_catalog_and_numbers() -> (Catalog, Numbers) {
        let hero_ids = ["axe", "lina", "sven", "cm", "lion", "pa", "mars", "zeus", "ogre", "jakiro", "pudge", "viper"];
        catalog_and_numbers(&hero_ids, 1_000_000, |i, j| if (i + j) % 2 == 0 { 18 } else { -12 }, |i, j| if (i + j) % 3 == 0 { 10 } else { -5 })
    }

    pub(in crate::views) fn catalog_and_numbers(hero_ids: &[&str], made: u64, against_of: impl Fn(usize, usize) -> i16, with_of: impl Fn(usize, usize) -> i16) -> (Catalog, Numbers) {
        let heroes: Vec<Hero> = hero_ids
            .iter()
            .map(|id| Hero {
                id: (*id).to_string(),
                name: format!("Hero {}", id.to_uppercase()),
                aliases: Vec::new(),
                attribute: None,
                picture: None,
                sets: Vec::new(),
                slots: Vec::new(),
            })
            .collect();
        let mut catalog = Catalog { heroes, ..Catalog::default() };
        catalog.rebuild_indexes();

        let n = hero_ids.len();
        let played_row = vec![500u64; n];
        let won_row = vec![265u64; n];
        let drawn_row = vec![50u64; n];
        let mut against = vec![vec![0i16; n]; n];
        let mut with = vec![vec![0i16; n]; n];
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    against[i][j] = against_of(i, j);
                    with[i][j] = with_of(i, j);
                }
            }
        }
        let rank_val = serde_json::json!({ "played": vec![played_row.clone(); 5], "won": vec![won_row.clone(); 5] });
        let pair_val = serde_json::json!({ "against": against, "with": with });
        let lane_val = serde_json::json!({
            "played": vec![played_row; 5],
            "won": vec![won_row; 5],
            "drawn": vec![drawn_row; 5],
            "against": vec![against; 5],
            "with": vec![with; 5],
        });
        let file = serde_json::json!({
            "format": 1,
            "made": made,
            "source": "STRATZ",
            "patch": "7.42a",
            "weeks": 4,
            "heroes": hero_ids,
            "ranks": vec![rank_val; 8],
            "pairs": vec![pair_val; 4],
            "lanes": vec![lane_val; 4],
        });
        let numbers = Numbers::parse(file.to_string().as_bytes()).unwrap();
        (catalog, numbers)
    }

    const ENEMY: fn(usize) -> Seat = |place| Seat { enemy: true, place };
    const TEAM: fn(usize) -> Seat = |place| Seat { enemy: false, place };

    fn pressed(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[allow(clippy::too_many_arguments)]
    fn view<'a>(of: &'a (Catalog, Numbers), pictures: &'a mut Pictures, draft: &'a mut Draft, rank: Rank, role: Role, mode: Mode, mine: &'a [String], all_heroes: bool) -> View<'a> {
        View {
            catalog: &of.0,
            pictures,
            draft,
            numbers: Some(&of.1),
            fetching: false,
            failure: None,
            rank,
            role: Some(role),
            style: Style::Team,
            mode,
            mine,
            all_heroes,
            now: 1_000_060,
        }
    }

    fn frame(ctx: &egui::Context, of: &(Catalog, Numbers), draft: &mut Draft, mode: Mode, sheet: bool, events: Vec<egui::Event>) -> Vec<egui::Event> {
        let mut pictures = Pictures::new(ctx);
        let mut reached = Vec::new();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1172.0, 820.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(ui, view(of, &mut pictures, draft, Rank::Archon, Role::Mid, mode, &[], false));
            });
            if sheet {
                egui::Modal::new(egui::Id::unique("a sheet")).show(ui.ctx(), |ui| reached = ui.input(|input| input.events.clone()));
            }
        });
        out.textures_delta.clear();
        reached
    }

    #[test]
    fn enter_and_ctrl_z_typed_for_a_sheet_leave_the_draft_behind_it_alone() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let of = test_catalog_and_numbers();
        let (enter, undo) = (pressed(egui::Key::Enter, egui::Modifiers::NONE), pressed(egui::Key::Z, egui::Modifiers::COMMAND));
        for mode in Mode::ALL {
            let mut draft = Draft::default();
            draft.seat_hero("axe");
            frame(&ctx, &of, &mut draft, mode, true, Vec::new());
            let reached = frame(&ctx, &of, &mut draft, mode, true, vec![undo.clone()]);
            assert_eq!(draft.picked(), ["axe"], "{mode:?}");
            assert_eq!(reached.len(), 1, "the sheet's own text box still gets Ctrl+Z");
            draft.search = "lina".to_string();
            frame(&ctx, &of, &mut draft, mode, true, vec![enter.clone()]);
            assert_eq!((draft.search.as_str(), draft.picked()), ("lina", vec!["axe"]), "{mode:?}");
            assert!(draft.banned.is_empty() && [false, true].iter().all(|&enemy| draft.cm_bans_side(enemy).iter().all(Option::is_none)), "{mode:?}");

            frame(&ctx, &of, &mut draft, mode, false, Vec::new());
            frame(&ctx, &of, &mut draft, mode, false, vec![enter.clone()]);
            assert!(draft.search.is_empty() && (draft.is_picked("lina") || draft.is_banned_in(mode, "lina")), "{mode:?}");
            frame(&ctx, &of, &mut draft, mode, false, vec![undo.clone()]);
            assert!(!draft.is_picked("lina") && !draft.is_banned_in(mode, "lina"), "{mode:?}");
        }
    }

    #[test]
    fn a_change_of_mode_or_an_undo_never_leaves_a_taken_place_to_be_filled() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let of = test_catalog_and_numbers();
        let ids: Vec<String> = of.0.heroes.iter().map(|hero| hero.id.clone()).collect();
        let (enter, undo) = (pressed(egui::Key::Enter, egui::Modifiers::NONE), pressed(egui::Key::Z, egui::Modifiers::COMMAND));

        let mut draft = Draft::default();
        for (step, id) in ids.iter().take(10).enumerate() {
            draft.cm_put(step, id);
        }
        assert_eq!((draft.seat, draft.at(ENEMY(0))), (ENEMY(0), Some("ogre")), "All Pick's own place was taken meanwhile");
        draft.search = "viper".to_string();
        frame(&ctx, &of, &mut draft, Mode::AllPick, false, vec![enter.clone()]);
        assert_eq!((draft.at(ENEMY(0)), draft.at(ENEMY(1))), (Some("ogre"), Some("viper")), "the hero typed for goes to a free place");
        frame(&ctx, &of, &mut draft, Mode::AllPick, false, vec![undo.clone()]);
        assert_eq!((draft.at(ENEMY(1)), draft.seat), (None, ENEMY(1)));
        frame(&ctx, &of, &mut draft, Mode::AllPick, false, vec![undo]);
        assert_eq!((draft.at(ENEMY(0)), draft.seat), (Some("ogre"), ENEMY(1)));
        assert!(!draft.is_banned_in(Mode::CaptainsMode, "jakiro"), "the ban after the picks was undone");

        let mut draft = Draft::default();
        for (step, id) in ids.iter().take(7).enumerate() {
            draft.cm_put(step, id);
        }
        assert_eq!((draft.cm_step, draft.cm_step_for_seat(TEAM(0))), (7, 7));
        draft.focus_seat(TEAM(0));
        draft.seat_hero("zeus");
        draft.search = "viper".to_string();
        frame(&ctx, &of, &mut draft, Mode::CaptainsMode, false, vec![enter]);
        assert_eq!((draft.at(TEAM(0)), draft.at(ENEMY(0)), draft.cm_step), (Some("zeus"), Some("viper"), 9));

        frame(&ctx, &of, &mut draft, Mode::AllPick, false, Vec::new());
        let free = TEAM(4);
        draft.focus_seat(free);
        frame(&ctx, &of, &mut draft, Mode::AllPick, false, Vec::new());
        assert_eq!(draft.seat, free);
        let mut whole = Draft::default();
        for id in &ids[..10] {
            whole.seat_hero(id);
        }
        frame(&ctx, &of, &mut whole, Mode::AllPick, false, Vec::new());
        let choices = Choices { rank: Rank::Archon, role: Some(Role::Mid), style: Style::Team, mode: Mode::AllPick, mine: &[], all_heroes: false, now: 1_000_060 };
        let list = whole.cached(&of.0, &of.1, &choices);
        frame(&ctx, &of, &mut whole, Mode::AllPick, false, Vec::new());
        assert!(Arc::ptr_eq(&list, &whole.cached(&of.0, &of.1, &choices)), "the list is not made anew every frame");
        assert_eq!(whole.picked().len(), 10);
    }

    #[test]
    fn draft_view_renders_cleanly_at_narrow_and_wide_windows_with_seats_suggestions_and_ctrl_z() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        theme::apply(&ctx, theme::Theme::Night);
        let of = test_catalog_and_numbers();
        let pool = vec!["axe".to_string(), "lina".to_string(), "pudge".to_string()];

        for (panel_w, panel_h) in [(652.0_f32, 560.0_f32), (1172.0, 820.0)] {
            for mode in Mode::ALL {
                let mut pictures = Pictures::new(&ctx);
                let mut draft = Draft::default();
                draft.seat_hero("axe");
                draft.seat_hero("lion");
                draft.seat_hero("sven");
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(panel_w, panel_h));
                let overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                    let _ = show(ui, view(&of, &mut pictures, &mut draft, Rank::Immortal, Role::Carry, mode, &pool, true));
                });
                assert!(overflow <= 0.5, "Draft page overflowed at {panel_w}x{panel_h}, mode={mode:?}: {overflow}px");

                draft.search = "he".to_string();
                let search_overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                    let _ = show(ui, view(&of, &mut pictures, &mut draft, Rank::Immortal, Role::Carry, mode, &pool, true));
                });
                assert!(search_overflow <= 0.5, "Draft search overflowed at {panel_w}x{panel_h}, mode={mode:?}: {search_overflow}px");
            }

            let mut pictures = Pictures::new(&ctx);
            let mut full = Draft::default();
            for id in ["axe", "lina", "sven", "cm", "lion", "pa", "mars", "zeus", "ogre", "jakiro"] {
                full.seat_hero(id);
            }
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(panel_w, panel_h));
            let overflow = page_frame(&ctx, screen, Vec::new(), |ui| {
                let _ = show(ui, view(&of, &mut pictures, &mut full, Rank::Immortal, Role::Carry, Mode::AllPick, &pool, false));
            });
            assert!(overflow <= 0.5, "Full 5v5 Draft overflowed at {panel_w}x{panel_h}: {overflow}px");
            let cached = full.cached(&of.0, &of.1, &Choices { rank: Rank::Immortal, role: Some(Role::Carry), style: Style::Team, mode: Mode::AllPick, mine: &pool, all_heroes: false, now: 1_000_060 });
            assert_eq!(cached.lane_verdicts.len(), 3, "5v5 draft computes Safe, Mid, and Offlane verdicts");
        }

        let mut pictures = Pictures::new(&ctx);
        let mut draft = Draft::default();
        draft.seat_hero("axe");
        draft.search = "lin".to_string();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1172.0, 820.0));
        let ctrl_z = || pressed(egui::Key::Z, egui::Modifiers::COMMAND);
        page_frame(&ctx, screen, vec![ctrl_z()], |ui| {
            let _ = show(ui, view(&of, &mut pictures, &mut draft, Rank::Archon, Role::Mid, Mode::AllPick, &[], false));
        });
        assert_eq!(draft.at(Seat { enemy: true, place: 0 }), Some("axe"), "Ctrl+Z must not undo draft while search box is non-empty");

        draft.search.clear();
        page_frame(&ctx, screen, vec![ctrl_z()], |ui| {
            let _ = show(ui, view(&of, &mut pictures, &mut draft, Rank::Archon, Role::Mid, Mode::AllPick, &[], false));
        });
        assert_eq!(draft.at(Seat { enemy: true, place: 0 }), None, "Ctrl+Z undoes draft when search is empty and no modal is open");

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1172.0, 560.0));
        page_frame(&ctx, screen, Vec::new(), |ui| {
            let body = FontId::proportional(theme::BODY);
            for language in lang::LANGUAGES {
                let text = |key| lang::text_in(language, key);
                let title_w = ui.painter().layout_no_wrap(text(lang::T::DraftTitle).to_string(), theme::heavy(22.0), theme::text()).size().x;
                let new_draft_w = ui.painter().layout_no_wrap(text(lang::T::NewDraft).to_string(), body.clone(), theme::text()).size().x + 28.0;
                let style_w = widgets::halves_width(ui, [text(lang::T::TeamShort), text(lang::T::LaneShort)]);
                let total = title_w + 8.0 + 20.0 + 8.0 + 220.0 + 8.0 + style_w + 4.0 + 30.0 + 4.0 + new_draft_w;
                assert!(total <= 652.0, "Draft title bar exceeds 652px in {}: total={total}", language.code);
            }
        });
    }

    #[test]
    fn a_hero_of_the_search_is_put_by_a_click_or_enter_and_its_menu_bans_it_or_opens_its_build() {
        let of = test_catalog_and_numbers();
        let after = |mode: Mode, menu: Option<Option<&str>>| {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx, false);
            let (mut pictures, mut draft, mut to_build) = (Pictures::new(&ctx), Draft::default(), None);
            draft.search = "hero".to_string();
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0));
            let mut frame = |events: Vec<egui::Event>| {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    let answer = show(ui, view(&of, &mut pictures, &mut draft, Rank::Archon, Role::Mid, mode, &[], false));
                    to_build = answer.to_build.or(to_build.take());
                });
                out.textures_delta.clear();
                out.shapes
            };
            let mut click = |words: &str, button: egui::PointerButton| {
                let shapes = frame(Vec::new());
                let at = shapes.iter().find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == words => Some(text.visual_bounding_rect().center()),
                    _ => None,
                });
                let Some(at) = at else { return false };
                for pressed in [true, false] {
                    frame(vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }]);
                }
                true
            };
            let there = match menu {
                None => click("Hero SVEN", egui::PointerButton::Primary),
                Some(line) => {
                    assert!(click("Hero SVEN", egui::PointerButton::Secondary));
                    let there = line.is_some_and(|line| click(line, egui::PointerButton::Primary));
                    if line.is_none() {
                        frame(Vec::new());
                        frame(vec![pressed(egui::Key::Enter, egui::Modifiers::NONE)]);
                    }
                    there
                }
            };
            (there, draft.is_picked("sven"), draft.is_banned_in(mode, "sven"), draft.search.clone(), to_build.map(|(hero, _, _)| hero))
        };
        let nothing = (false, false, false, "hero".to_string(), None);
        for mode in Mode::ALL {
            let picks = mode == Mode::AllPick;
            assert_eq!(after(mode, None), (true, picks, !picks, String::new(), None), "{mode:?}");
            assert_eq!(after(mode, Some(Some(tr!(OpenBuildShort)))), (true, false, false, String::new(), Some("sven".to_string())), "{mode:?}");
            assert_eq!(after(mode, Some(Some(tr!(Ban)))), if picks { (true, false, true, String::new(), None) } else { nothing.clone() }, "{mode:?}");
            assert_eq!(after(mode, Some(None)), nothing, "{mode:?}: Enter is not for the page behind the menu");

            let ctx = egui::Context::default();
            theme::install_fonts(&ctx, false);
            let (mut draft, first) = (Draft::default(), &of.0.heroes[0].id);
            draft.search = "hero".to_string();
            frame(&ctx, &of, &mut draft, mode, false, Vec::new());
            frame(&ctx, &of, &mut draft, mode, false, vec![pressed(egui::Key::Enter, egui::Modifiers::NONE)]);
            assert_eq!((draft.is_picked(first), draft.is_banned_in(mode, first)), (picks, !picks), "{mode:?}: Enter takes the first of all that fit");
        }
    }
}
