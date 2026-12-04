mod state;

use dme_core::catalog::{Catalog, Hero};
use dme_core::draft::{Action, Mode, Numbers, Rank, Role, Style, Suggestion};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub use self::state::Draft;
use self::state::{
    BanRow, CM_BAN_PHASE_NAMES, CM_BAN_PHASES_FIRST, CM_BAN_PHASES_SECOND, CM_BANS, CM_PICK_PHASE_NAMES, CM_PICK_PHASES, Choices, PHASE_NAMES, PHASES, PickRow, SEATS, SUGGESTED, Seat, WORTH_NAMING,
    Whose, ban_words, is_theirs, list_title, pick_summary, popular_list_title, suggest_line, trend_mark, trend_words, verdict_words,
};
use super::tiles;
use super::widgets::{self, Asked, Fetched, LINE_HIGH, Line, RANKS_WIDE, ROLES_WIDE};
use super::{dim, heroes, title_bar};
use crate::lang::{self, words};
use crate::pictures::Pictures;
use crate::theme;
use crate::worker::Failure;

pub use super::widgets::SOURCE_PAGE;

const BOX_LEAST: f32 = 124.0;
const ROW: f32 = 58.0;
const ROW_GAP: f32 = 5.0;
const SUGGEST_IN_WORDS: f32 = 720.0;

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
    pub to_build: Option<(String, Role)>,
    pub all_heroes: Option<bool>,
    pub suggest: Option<String>,
    pub open_pool: bool,
}

pub fn show(ui: &mut Ui, view: View<'_>) -> Answer {
    let View { catalog, pictures, draft, numbers, fetching, failure, rank, role, style, mode, mine, all_heroes, now } = view;
    let choices = Choices { rank, role, style, mode, mine, all_heroes, now };
    let mut answer = Answer::default();

    let mut start_over = false;
    let any = !draft.is_empty_in(mode);
    title_bar(ui, tr!(DraftTitle), Some(tr!(DraftNote)), Some((&mut draft.search, tr!(HeroNameHint))), |ui| {
        start_over = ui.add_enabled(any, egui::Button::new(tr!(NewDraft))).on_hover_text(tr!(NewDraftHint)).clicked();
        ui.add_space(4.0);
        answer.style = style_switch(ui, style);
    });
    if start_over {
        draft.start_over();
    }

    let (chance, nominees) = match numbers {
        Some(numbers) => {
            let cached = draft.cached(catalog, numbers, &choices);
            (cached.chance, if mode == Mode::AllPick { cached.nominees.clone() } else { Vec::new() })
        }
        None => (None, Vec::new()),
    };

    self::choices(ui, pictures, draft, &choices, chance, &mut answer);
    seats(ui, catalog, pictures, draft, role, mode);
    if mode == Mode::CaptainsMode {
        ui.add_space(4.0);
        cm_bans(ui, catalog, pictures, draft);
        ui.add_space(4.0);
        cm_step_banner(ui, draft);
    } else {
        ui.add_space(6.0);
        bans(ui, catalog, pictures, draft, &nominees, role);
    }
    ui.add_space(6.0);
    if draft.is_full() {
        let own = draft.own_hero(role);
        let name = own.map(|(id, _)| catalog.any_hero(id).map_or(id, |hero| hero.name.as_str()));
        if to_build(ui, name) {
            answer.to_build = own.map(|(hero, role)| (hero.to_string(), role));
        }
        ui.add_space(8.0);
    }

    let wanted = draft.search.trim().to_lowercase();
    let cm_full = mode == Mode::CaptainsMode && draft.cm_is_full();
    let cm_ban_active = mode == Mode::CaptainsMode && draft.cm_active_step().is_some_and(|step| step.action == Action::Ban);
    if !wanted.is_empty() {
        fitting(ui, catalog, pictures, draft, mode, &wanted);
    } else if cm_full {
        cm_completed(ui, draft, numbers, &choices, &mut answer);
    } else if cm_ban_active {
        if let Some(numbers) = numbers {
            cm_ban_suggestions(ui, catalog, pictures, draft, numbers, &choices, &mut answer);
        } else {
            apply_waiting(widgets::waiting(ui, fetching, failure, Fetched::Numbers, tr!(StillPutIn)), &mut answer);
        }
    } else if let Some(numbers) = numbers.filter(|numbers| style == Style::Team || numbers.has_lanes()) {
        suggestions(ui, catalog, pictures, draft, numbers, &choices, &mut answer);
    } else if numbers.is_some() {
        apply_waiting(lanes_waiting(ui, fetching, failure), &mut answer);
    } else {
        apply_waiting(widgets::waiting(ui, fetching, failure, Fetched::Numbers, tr!(StillPutIn)), &mut answer);
    }
    answer
}

fn apply_waiting(asked: Option<Asked>, answer: &mut Answer) {
    match asked {
        Some(Asked::Again) => answer.try_again = true,
        Some(Asked::CopyDetails) => answer.copy_details = true,
        None => {}
    }
}

fn cm_completed(ui: &mut Ui, draft: &mut Draft, numbers: Option<&Numbers>, choices: &Choices<'_>, answer: &mut Answer) {
    ui.horizontal(|ui| {
        ui.label(theme::title(tr!(CmDraftDone), 16.0));
        if let Some(numbers) = numbers {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let click = widgets::credit_bar(ui, &numbers.source, &numbers.patch, numbers.age_in_days(choices.now), &tr!(Opens, address = SOURCE_PAGE));
                answer.open_source |= click.open_source;
                if click.refresh {
                    draft.refresh_requested = true;
                }
            });
        }
    });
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
    widgets::halves(ui, "draft style", 30.0, words, hints, on).map(|index| Style::ALL[index])
}

fn lanes_waiting(ui: &mut Ui, fetching: bool, failure: Option<&Failure>) -> Option<Asked> {
    if fetching || failure.is_some() {
        return widgets::waiting(ui, fetching, failure, Fetched::Lanes, tr!(LanesStill));
    }
    let mut asked = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.2).min(60.0));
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

fn choices(ui: &mut Ui, pictures: &mut Pictures, draft: &mut Draft, choices: &Choices<'_>, chance: Option<f32>, answer: &mut Answer) {
    let (rank, role, mode) = (choices.rank, choices.role, choices.mode);
    let label = |ui: &mut Ui, words: &str| {
        let words = ui.painter().layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL), theme::text_dim());
        let (rect, _) = ui.allocate_exact_size(vec2(words.size().x, LINE_HIGH), Sense::hover());
        ui.painter().galley(pos2(rect.left(), rect.center().y - words.size().y / 2.0), words, theme::text_dim());
    };
    let short = ui.available_width() < 920.0;
    let mode_words = Mode::ALL.map(|each| match (each, short) {
        (Mode::CaptainsMode, true) => tr!(ModeCaptainsShort),
        (each, _) => words::mode(each),
    });
    let wide_of = |ui: &Ui, words: &str| ui.painter().layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL), theme::text_dim()).size().x;
    let extra = if mode == Mode::CaptainsMode { 280.0 } else { 180.0 };
    let taken = wide_of(ui, tr!(MyRank)) + wide_of(ui, tr!(MyRole)) + 3.0 * 8.0 + 10.0 + extra + if chance.is_some() { 140.0 } else { 0.0 };
    let avail = (ui.available_width() - taken).max(0.0);
    let rank_wide = (avail * 0.46).floor().clamp(BOX_LEAST, RANKS_WIDE);
    let role_wide = (avail - rank_wide).floor().clamp(BOX_LEAST, ROLES_WIDE);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        label(ui, tr!(MyRank));
        if let Some(other) = widgets::dropdown(ui, pictures, rank, rank_wide, RANKS_WIDE, None, true, Line::of_rank, Rank::ALL) {
            answer.rank = Some(other);
        }
        ui.add_space(4.0);
        label(ui, tr!(MyRole));
        let all_roles = std::iter::once(None).chain(Role::ALL.map(Some));
        if let Some(other) = widgets::dropdown(ui, pictures, role, role_wide, ROLES_WIDE, None, true, Line::of_any_role, all_roles) {
            answer.role = Some(other);
        }
        ui.add_space(4.0);
        let on = Mode::ALL.iter().position(|each| *each == mode).unwrap_or(0);
        let mode_hints = [tr!(ModeAllPickHint), tr!(ModeCaptainsHint)];
        if let Some(index) = widgets::halves(ui, "draft mode", LINE_HIGH, mode_words, mode_hints, on) {
            answer.mode = Some(Mode::ALL[index]);
        }
        if mode == Mode::CaptainsMode {
            ui.add_space(4.0);
            label(ui, tr!(FirstPickLabel));
            let fp_on = usize::from(!draft.we_pick_first);
            let fp_hints = [tr!(FirstPickUsHint), tr!(FirstPickEnemyHint)];
            if let Some(index) = widgets::halves(ui, "cm first pick", LINE_HIGH, [tr!(FirstPickUs), tr!(FirstPickEnemy)], fp_hints, fp_on) {
                draft.set_first_pick(index == 0);
            }
        }
        if let Some(chance) = chance {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| verdict(ui, chance));
        }
    });
    ui.add_space(4.0);
}

#[allow(clippy::too_many_arguments)]
fn paint_slot_base(
    ui: &Ui,
    pictures: &mut Pictures,
    rect: Rect,
    response: &egui::Response,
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
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), 0.12);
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
            if ban_style { accent } else { theme::accent_text() }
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

fn seats(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, role: Option<Role>, mode: Mode) {
    const GAP: f32 = 5.0;
    const PHASE_GAP: f32 = 12.0;
    const BETWEEN: f32 = 24.0;
    let phases = if mode == Mode::CaptainsMode { &CM_PICK_PHASES } else { &PHASES };
    let phase_names = if mode == Mode::CaptainsMode { &CM_PICK_PHASE_NAMES } else { &PHASE_NAMES };
    let gaps = BETWEEN + 2.0 * (2.0 * GAP + 2.0 * PHASE_GAP);
    let wide = ((ui.available_width() - gaps) / (2 * SEATS) as f32).clamp(40.0, 116.0).floor();
    let size = vec2(wide, (wide * 0.56).round());
    let own = draft.own_seat(role);
    let active_cm_pick = (mode == Mode::CaptainsMode)
        .then(|| draft.cm_active_step())
        .flatten()
        .filter(|step| step.action == Action::Pick)
        .map(|step| Seat { enemy: draft.cm_enemy(step), place: step.slot });
    let (mut clicked, mut asked) = (None, None);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
        for enemy in [false, true] {
            ui.vertical(|ui| {
                ui.label(dim(if enemy { tr!(TheEnemy) } else { tr!(YourTeam) }).small());
                ui.horizontal(|ui| {
                    for (phase, places) in phases.iter().enumerate() {
                        for &place in *places {
                            let seat = Seat { enemy, place };
                            if place > 0 {
                                ui.add_space(if place == places[0] { PHASE_GAP } else { GAP });
                            }
                            let hero = draft.at(seat).and_then(|id| catalog.any_hero(id));
                            let filling = match mode {
                                Mode::AllPick => draft.seat == seat,
                                Mode::CaptainsMode => active_cm_pick == Some(seat),
                            };
                            let look = SeatLook { size, filling, yours: own == Some(seat), phase: lang::t(phase_names[phase]), role: draft.role(seat) };
                            let did = seat_button(ui, pictures, &look, hero, draft.at(seat));
                            if did.clicked {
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
                ui.add_space(BETWEEN);
            }
        }
    });
    if let Some(seat) = clicked {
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
    const BETWEEN: f32 = 24.0;
    let pick_gaps = BETWEEN + 2.0 * (2.0 * 5.0 + 2.0 * 12.0);
    let pick_wide = ((ui.available_width() - pick_gaps) / (2 * SEATS) as f32).clamp(40.0, 116.0).floor();
    let team_total = 5.0 * pick_wide + 2.0 * 5.0 + 2.0 * 12.0;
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
                ui.add_space(BETWEEN + between_extra);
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
    paint_slot_base(ui, pictures, rect, &response, 6, hero, taken, filling, theme::bad(), "×", 12.0, true);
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
    phase: &'static str,
    role: Role,
}

struct Did {
    clicked: bool,
    role: Option<Role>,
}

fn seat_button(ui: &mut Ui, pictures: &mut Pictures, look: &SeatLook, hero: Option<&Hero>, id: Option<&str>) -> Did {
    let (rect, response) = ui.allocate_exact_size(look.size, Sense::click());
    let narrow = look.size.x < 70.0;
    let side = if narrow { 15.0 } else { 22.0 };
    let plate = Rect::from_min_size(pos2(rect.left() + 4.0, rect.bottom() - side - 4.0), vec2(side, side));
    let badge = ui.interact(plate, response.id.with("role"), Sense::click());
    let (taken, filling) = (id.is_some(), look.filling);
    paint_slot_base(ui, pictures, rect, &response, 9, hero, taken, filling, theme::accent(), "+", if narrow { 15.0 } else { 20.0 }, false);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let over = badge.hovered();
        let fill = match (look.yours, over) {
            (true, _) => theme::accent(),
            (false, true) => Color32::from_black_alpha(240),
            (false, false) => Color32::from_black_alpha(190),
        };
        painter.rect_filled(plate, CornerRadius::same(if narrow { 4 } else { 6 }), fill);
        if over {
            painter.rect_stroke(plate, CornerRadius::same(if narrow { 4 } else { 6 }), Stroke::new(1.0, Color32::from_white_alpha(150)), StrokeKind::Inside);
        }
        let ink = if over || look.yours { Color32::WHITE } else { Color32::from_gray(0xdc) };
        widgets::role_drawing(painter, pictures, look.role, plate.shrink(if narrow { 2.0 } else { 3.5 }), ink);

        if look.yours && !narrow {
            let words = painter.layout_no_wrap(tr!(You).to_string(), theme::heavy(10.0), Color32::WHITE);
            let tag = Rect::from_min_size(rect.min + vec2(4.0, 4.0), words.size() + vec2(10.0, 4.0));
            painter.rect_filled(tag, CornerRadius::same(7), theme::accent());
            painter.galley(tag.min + vec2(5.0, 2.0), words, Color32::WHITE);
        }
    }

    let chosen = widgets::popup_menu_on(&badge, pictures, look.role, ROLES_WIDE, true, Line::of_role, Role::ALL);
    let whose = if look.yours { tr!(YourPlace) } else { "" };
    badge.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{}{whose}", tr!(RoleBadgeHint, role = words::role(look.role))));

    let name = hero.map_or(id.unwrap_or_default(), |hero| hero.name.as_str());
    let hint = match (taken, filling) {
        (true, _) => tr!(SeatTaken, hero = name),
        (false, true) => format!("{}{whose}", tr!(SeatFilling, phase = look.phase)),
        (false, false) => format!("{}{whose}", tr!(SeatFree, phase = look.phase)),
    };
    let clicked = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked();
    Did { clicked, role: chosen }
}

fn verdict(ui: &mut Ui, chance: f32) {
    const BAR: egui::Vec2 = vec2(214.0, 22.0);
    const ROUND: u8 = 7;
    let (words, color) = verdict_words(chance);
    let team = chance.round().clamp(1.0, 99.0);
    ui.add_space(14.0);
    let (ours, theirs) = (tr!(BarYourTeam, share = format!("{team:.0}")), tr!(BarTheEnemy, share = format!("{:.0}", 100.0 - team)));
    let width_of = |text: &str| ui.painter().layout_no_wrap(text.to_string(), theme::heavy(12.0), Color32::WHITE).size().x;
    let named = (width_of(&ours) + width_of(&theirs) + 30.0).max(BAR.x);
    let room = ui.available_width();
    let short = room < named;
    let wide = if short { room.clamp(96.0, 130.0) } else { named };
    let (ours, theirs) = match short {
        true => (format!("{team:.0}%"), format!("{:.0}%", 100.0 - team)),
        false => (ours, theirs),
    };
    let (rect, bar) = ui.allocate_exact_size(vec2(wide, BAR.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let split = rect.left() + rect.width() * team / 100.0;
        painter.rect_filled(rect, CornerRadius::same(ROUND), theme::bad());
        painter.rect_filled(Rect::from_min_max(rect.min, pos2(split, rect.bottom())), CornerRadius { nw: ROUND, sw: ROUND, ne: 0, se: 0 }, theme::good());
        painter.text(pos2(rect.left() + 9.0, rect.center().y), Align2::LEFT_CENTER, ours, theme::heavy(12.0), Color32::WHITE);
        painter.text(pos2(rect.right() - 9.0, rect.center().y), Align2::RIGHT_CENTER, theirs, theme::heavy(12.0), Color32::WHITE);
    }
    bar.on_hover_text(tr!(VerdictHint, verdict = words, ours = format!("{team:.0}"), theirs = format!("{:.0}", 100.0 - team)));
    let said = ui.painter().layout_no_wrap(words.to_string(), theme::heavy(13.0), color);
    if said.size().x + 10.0 <= ui.available_width() {
        ui.add_space(2.0);
        let (rect, _) = ui.allocate_exact_size(said.size(), Sense::hover());
        ui.painter().galley(rect.min, said, color);
    }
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

fn fitting(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, mode: Mode, wanted: &str) {
    let fitting: Vec<&Hero> = heroes::found(catalog.all_heroes(), wanted).into_iter().filter(|hero| !draft.is_picked(&hero.id) && !draft.is_banned_in(mode, &hero.id)).collect();
    let mut banned = None;
    let cm_step = (mode == Mode::CaptainsMode).then(|| draft.cm_active_step()).flatten();
    let free = match mode {
        Mode::AllPick => draft.at(draft.seat).is_none(),
        Mode::CaptainsMode => cm_step.is_some(),
    };
    ui.horizontal(|ui| {
        ui.label(theme::title(tr!(HeroesThatFit), 16.0));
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
        ui.label(dim(note).small());
        if mode == Mode::AllPick
            && let Some(first) = fitting.first()
        {
            let ban = ui.add(egui::Button::new(tr!(BanHero, hero = first.name)).small());
            if ban.on_hover_text(tr!(BanHeroHint, hero = first.name)).clicked() {
                banned = Some(first.id.clone());
            }
        }
    });
    if let Some(hero) = banned {
        draft.ban(&hero);
        return;
    }
    if !free {
        return;
    }
    let chosen = widgets::hero_search_tiles(ui, "fitting", pictures, &fitting, |response, hero| {
        if mode == Mode::AllPick {
            response.context_menu(|ui| {
                if ui.button(tr!(Ban)).clicked() {
                    banned = Some(hero.id.clone());
                }
            });
        }
    });
    if let Some(hero) = banned {
        draft.ban(&hero);
    } else if let Some(hero) = chosen {
        match mode {
            Mode::AllPick => draft.seat_hero(&hero),
            Mode::CaptainsMode => draft.cm_put(draft.cm_step, &hero),
        }
    }
}

fn cm_ban_suggestions(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, numbers: &Numbers, choices: &Choices<'_>, answer: &mut Answer) {
    let cached = draft.cached(catalog, numbers, choices);
    let enemy_ban = cached.cm_enemy_ban;
    let rows = cached.cm_ban_rows.clone();
    let roomy = ui.available_width() > 760.0;
    ui.horizontal(|ui| {
        ui.label(theme::title(if enemy_ban { tr!(CmBansForEnemy) } else { tr!(CmBansForTeam) }, 16.0));
        if roomy {
            ui.label(dim(if enemy_ban { tr!(CmHintEnemyBan) } else { tr!(CmHintYourBan) }).small());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let click = widgets::credit_bar(ui, &numbers.source, &numbers.patch, numbers.age_in_days(choices.now), &tr!(Opens, address = SOURCE_PAGE));
            answer.open_source |= click.open_source;
            if click.refresh {
                draft.refresh_requested = true;
            }
        });
    });
    let widest = ui.painter().layout_no_wrap("+00.0%".to_string(), theme::heavy(16.0), theme::text()).size().x;
    let mut chosen = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        egui::ScrollArea::vertical().id_salt("cm bans").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
            for idx in range {
                if hero_row(ui, pictures, RowInput::Ban(&rows[idx]), widest, catalog) == Some(Clicked::Row) {
                    chosen = Some(rows[idx].suggestion.hero.clone());
                }
            }
        });
    });
    if let Some(hero) = chosen {
        draft.cm_put(draft.cm_step, &hero);
    }
}

fn suggestions(ui: &mut Ui, catalog: &Catalog, pictures: &mut Pictures, draft: &mut Draft, numbers: &Numbers, choices: &Choices<'_>, answer: &mut Answer) {
    let (role, style, mode) = (choices.role, choices.style, choices.mode);
    let cached = draft.cached(catalog, numbers, choices);
    let (seat, whose, popular) = (cached.pick_seat, cached.whose, cached.popular);
    let rows = cached.pick_rows.clone();
    let seat_role = draft.role(seat);
    let this_week = !popular && draft.nothing_picked() && style == Style::Team;
    let no_pool = whose == Whose::Everyone && choices.mine.is_empty() && is_theirs(draft, seat, role);

    let roomy = ui.available_width() > 760.0;
    let title = if popular {
        popular_list_title(seat, seat_role, draft.own_seat(role) == Some(seat))
    } else {
        list_title(seat, seat_role, draft.own_seat(role) == Some(seat), this_week)
    };
    ui.horizontal(|ui| {
        ui.label(theme::title(title, 16.0));
        if whose != Whose::Everyone {
            ui.add_space(6.0);
            let hints = [tr!(OnlyMine), tr!(EveryInRole)];
            let on = usize::from(whose != Whose::Mine);
            if let Some(index) = widgets::halves(ui, "draft whose", 26.0, [tr!(MyHeroes), tr!(AllHeroesHalf)], hints, on) {
                answer.all_heroes = Some(index == 1);
            }
        }
        if no_pool && roomy {
            ui.add_space(4.0);
            answer.open_pool = pool_link(ui, tr!(PoolInSettings));
        }
        if roomy && !no_pool {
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
            ui.label(dim(hint).small());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let click = widgets::credit_bar(ui, &numbers.source, &numbers.patch, numbers.age_in_days(choices.now), &tr!(Opens, address = SOURCE_PAGE));
            answer.open_source |= click.open_source;
            if click.refresh {
                draft.refresh_requested = true;
            }
        });
    });
    if no_pool && !roomy {
        answer.open_pool = pool_link(ui, tr!(PoolInSettings));
    }
    if whose == Whose::NoneOfMine {
        ui.label(dim(tr!(NoneOfMine, role = words::as_played(seat_role))).small());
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
                };
                match hero_row(ui, pictures, input, widest, catalog) {
                    Some(Clicked::Row) => picks = Some(item.suggestion.hero.clone()),
                    Some(Clicked::Cross) => bans = Some(item.suggestion.hero.clone()),
                    Some(Clicked::Suggest) => answer.suggest = Some(suggest_line(&item.hero_name, seat_role, enemy_picked)),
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
    let name_of = |id: &str| catalog.any_hero(id).map_or_else(|| id.to_string(), |hero| hero.name.clone());
    let (mut ban, mut unban) = (None, None);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if !nominees.is_empty() {
            ui.label(dim(tr!(NominateBan)).small());
            for nominee in nominees {
                let picture = catalog.any_hero(&nominee.hero).and_then(|hero| hero.picture.as_deref());
                let response = widgets::chip(ui, pictures, picture, &name_of(&nominee.hero), false).on_hover_ui(|ui| {
                    let why = ban_words(nominee, role, &name_of);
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
                if widgets::chip(ui, pictures, picture, &name_of(hero), true).on_hover_text(tr!(BannedHint)).clicked() {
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
}

enum RowInput<'a> {
    Pick {
        row: &'a PickRow,
        role: Role,
        style: Style,
        suggest: bool,
        popular: bool,
        show_cross: bool,
    },
    Ban(&'a BanRow),
}

fn hero_row(ui: &mut Ui, pictures: &mut Pictures, input: RowInput<'_>, widest: f32, catalog: &Catalog) -> Option<Clicked> {
    const PORTRAIT: egui::Vec2 = vec2(78.0, 44.0);
    let (rect, response) = ui.allocate_exact_size(vec2((ui.available_width() - 14.0).max(0.0), ROW), Sense::click());

    let (hero_name, hero_picture, number_text, summary_text, number_color, trend, show_cross, suggest) = match input {
        RowInput::Pick { row, popular, show_cross, suggest, .. } => {
            let color = if popular {
                theme::accent_text()
            } else {
                match row.suggestion.points {
                    points if points >= WORTH_NAMING => theme::good(),
                    points if points <= -WORTH_NAMING => theme::bad(),
                    _ => theme::text_dim(),
                }
            };
            (&row.hero_name, row.hero_picture.as_deref(), &row.number_text, &row.short_summary, color, row.trend, show_cross, suggest)
        }
        RowInput::Ban(row) => {
            let color = match row.suggestion.points {
                points if points >= WORTH_NAMING => theme::bad(),
                points if points <= -WORTH_NAMING => theme::good(),
                _ => theme::text_dim(),
            };
            (&row.hero_name, row.hero_picture.as_deref(), &row.number_text, &row.summary, color, None, false, false)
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
    let hide_hovered = hide.as_ref().is_some_and(egui::Response::hovered);
    let tell_hovered = tell.as_ref().is_some_and(|(_, button)| button.hovered());

    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered() || hide_hovered || tell_hovered, 0.12);
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(theme::ROUND), theme::card().lerp_to_gamma(theme::card_hover(), lit));
        let portrait = Rect::from_min_size(pos2(rect.left() + 7.0, rect.center().y - PORTRAIT.y / 2.0), PORTRAIT);
        tiles::fill_with(painter, pictures, hero_picture, portrait, 8, 1.0);

        if show_cross {
            let ink = if hide_hovered { theme::text() } else { theme::text_dim() };
            painter.text(cross.center(), Align2::CENTER_CENTER, "×", FontId::proportional(20.0), ink);
        }
        let number = painter.layout_no_wrap(number_text.clone(), theme::heavy(16.0), number_color);
        let number_left = right_anchor - number.size().x;
        painter.galley(pos2(number_left, rect.center().y - number.size().y / 2.0), number, number_color);

        let mut words_end = number_left;
        if let Some((area, _)) = &tell {
            words_end = area.left();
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

        let left = portrait.right() + 12.0;
        let room = (words_end - 14.0 - left).max(40.0);
        let mut name = LayoutJob::simple(hero_name.clone(), theme::heavy(15.0), theme::text(), room);
        name.wrap.max_rows = 1;
        name.wrap.overflow_character = Some('…');
        let name = painter.layout_job(name);
        let name_right = left + name.size().x;
        painter.galley(pos2(left, rect.top() + 9.0), name, theme::text());
        if let Some((words, color, up)) = trend.and_then(trend_mark) {
            let said = painter.layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL), color);
            let at = pos2(name_right + 10.0, rect.top() + 9.0 + 9.5);
            if at.x + 12.0 + said.size().x <= words_end - 14.0 {
                let tip = if up { [at + vec2(0.0, -4.5), at + vec2(4.5, 3.0), at + vec2(-4.5, 3.0)] } else { [at + vec2(0.0, 4.5), at + vec2(4.5, -3.0), at + vec2(-4.5, -3.0)] };
                painter.add(egui::Shape::convex_polygon(tip.to_vec(), color, Stroke::NONE));
                painter.galley(pos2(at.x + 8.0, at.y - said.size().y / 2.0), said, color);
            }
        }
        let mut words = widgets::painted(summary_text, FontId::proportional(theme::SMALL), theme::text_dim(), room);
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
    let response = response.on_hover_ui(|ui| {
        ui.set_max_width(420.0);
        ui.label(theme::title(hero_name, 16.0));
        match input {
            RowInput::Pick { row, role, style, popular, .. } => {
                let name_of = |id: &str| catalog.any_hero(id).map_or_else(|| id.to_string(), |hero| hero.name.clone());
                let full = pick_summary(&row.suggestion, role, style, popular, &name_of, usize::MAX);
                ui.label(widgets::painted(&full, FontId::proportional(theme::BODY), theme::text(), 420.0));
                if let Some(trend) = row.trend {
                    ui.label(widgets::painted(&trend_words(trend, role), FontId::proportional(theme::BODY), theme::text(), 420.0));
                }
                ui.label(dim(tr!(ClickToPut)).small());
            }
            RowInput::Ban(row) => {
                ui.label(widgets::painted(&row.summary, FontId::proportional(theme::BODY), theme::text(), 420.0));
                ui.label(dim(tr!(CmClickToBan)).small());
            }
        }
    });
    response.on_hover_cursor(CursorIcon::PointingHand).clicked().then_some(Clicked::Row)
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
