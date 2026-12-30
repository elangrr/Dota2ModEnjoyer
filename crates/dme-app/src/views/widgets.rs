use std::borrow::Cow;
use std::sync::Arc;

use dme_core::catalog::Hero;
use dme_core::draft::{Rank, Role};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::dim;
use super::tiles::{self, Look, Tile};
use crate::lang::words;
use crate::pictures::Pictures;
use crate::theme;
use crate::worker::Failure;

pub const SOURCE_PAGE: &str = "https://stratz.com";

pub const ROLES_WIDE: f32 = 222.0;
pub const RANKS_WIDE: f32 = 168.0;
pub const LINE_HIGH: f32 = 30.0;
pub const LOOK: Look = Look { picture: vec2(132.0, 78.0), name_lines: 1, note: false, name_over: true };

pub struct Line {
    drawings: Option<&'static str>,
    plain: bool,
    name: &'static str,
}

impl Line {
    pub fn of_role(role: Role) -> Line {
        Line { drawings: Some(role_logo(role)), plain: true, name: words::role(role) }
    }

    pub fn of_any_role(role: Option<Role>) -> Line {
        role.map_or(Line { drawings: None, plain: true, name: tr!(AnyRole) }, Line::of_role)
    }

    pub fn of_rank(rank: Rank) -> Line {
        Line { drawings: Some(rank_medal(rank)), plain: false, name: words::rank(rank) }
    }

    fn paint(&self, painter: &egui::Painter, pictures: &mut Pictures, rect: Rect, ink: Color32, right_pad: f32) {
        let side = if self.plain { 18.0 } else { 29.0 };
        if let Some(drawing) = self.drawings {
            let room = Rect::from_center_size(pos2(rect.left() + 8.0 + side / 2.0, rect.center().y), vec2(side, side));
            if let Some((texture, _)) = pictures.get(drawing) {
                painter.image(texture, room, tiles::WHOLE, if self.plain { ink } else { Color32::WHITE });
            }
        }
        let left = rect.left() + 8.0 + (side + 2.0) + 6.0;
        let max_width = (rect.right() - right_pad - left).max(0.0);
        let galley = ellipsized_galley(painter, self.name, FontId::proportional(theme::BODY - 1.0), ink, max_width, 1);
        painter.galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, ink);
    }
}

pub fn ellipsized_job(text: impl Into<String>, font: FontId, color: Color32, max_width: f32, max_rows: usize) -> LayoutJob {
    let mut job = LayoutJob::simple(text.into(), font, color, max_width.max(0.0));
    job.wrap.max_rows = max_rows;
    job.wrap.overflow_character = Some('…');
    job
}

pub fn ellipsized_galley(painter: &egui::Painter, text: impl Into<String>, font: FontId, color: Color32, max_width: f32, max_rows: usize) -> Arc<egui::Galley> {
    painter.layout_job(ellipsized_job(text, font, color, max_width, max_rows))
}

pub fn list_box(ui: &mut Ui, pictures: &mut Pictures, line: &Line, wide: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(wide, LINE_HIGH), Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), 0.12);
        let painter = ui.painter();
        let round = CornerRadius::same(theme::ROUND);
        painter.rect_filled(rect, round, theme::card().lerp_to_gamma(theme::card_hover(), lit));
        painter.rect_stroke(rect, round, Stroke::new(1.0, theme::line().lerp_to_gamma(theme::text_dim(), lit)), StrokeKind::Inside);
        const ARROW_ROOM: f32 = 28.0;
        let room = Rect::from_min_max(rect.min, pos2((rect.right() - ARROW_ROOM).max(rect.left()), rect.max.y));
        line.paint(&painter.with_clip_rect(room), pictures, rect, theme::text(), ARROW_ROOM);
        let tip = pos2(rect.right() - 13.0, rect.center().y + 3.0);
        let arrow = vec![tip + vec2(-4.5, -5.5), tip + vec2(4.5, -5.5), tip];
        painter.add(egui::Shape::convex_polygon(arrow, theme::text_dim(), Stroke::NONE));
    }
    theme::focus_ring(ui, &response, rect);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn list_line(ui: &mut Ui, pictures: &mut Pictures, line: &Line, chosen: bool, wide: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(wide, LINE_HIGH), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let round = CornerRadius::same(7);
        if chosen {
            painter.rect_filled(rect, round, theme::accent().gamma_multiply(if theme::is_day() { 0.18 } else { 0.26 }));
        } else if response.hovered() {
            painter.rect_filled(rect, round, theme::text().gamma_multiply(0.08));
        }
        line.paint(painter, pictures, rect, if chosen { theme::accent_text() } else { theme::text() }, 8.0);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn popup_menu_on<T: Copy + PartialEq>(
    trigger: &egui::Response,
    pictures: &mut Pictures,
    current: T,
    popup_wide: f32,
    line_of: impl Fn(T) -> Line,
    items: impl IntoIterator<Item = T>,
) -> Option<T> {
    let mut chosen = None;
    egui::Popup::menu(trigger).show(|ui| {
        ui.set_width(popup_wide);
        ui.spacing_mut().item_spacing.y = 2.0;
        for other in items {
            if list_line(ui, pictures, &line_of(other), other == current, popup_wide).clicked() && other != current {
                chosen = Some(other);
            }
        }
    });
    chosen
}

#[allow(clippy::too_many_arguments)]
pub fn dropdown<T: Copy + PartialEq>(
    ui: &mut Ui,
    pictures: &mut Pictures,
    current: T,
    box_wide: f32,
    popup_wide: f32,
    hint: Option<&str>,
    line_of: impl Fn(T) -> Line,
    items: impl IntoIterator<Item = T>,
) -> Option<T> {
    let mut open = list_box(ui, pictures, &line_of(current), box_wide);
    if let Some(hint) = hint {
        open = open.on_hover_text(hint);
    }
    popup_menu_on(&open, pictures, current, popup_wide, line_of, items)
}

pub fn halves_width(ui: &Ui, words: [&str; 2]) -> f32 {
    let font = FontId::proportional(theme::SMALL + 0.5);
    let first = ui.painter().layout_no_wrap(words[0].to_string(), font.clone(), theme::text()).size().x + 24.0;
    let second = ui.painter().layout_no_wrap(words[1].to_string(), font, theme::text()).size().x + 24.0;
    first + second + 4.0
}

pub fn halves<const N: usize>(ui: &mut Ui, salt: &str, high: f32, words: [&str; N], hints: Option<[&str; N]>, on: usize) -> Option<usize> {
    let font = FontId::proportional(theme::SMALL + 0.5);
    let galleys = words.map(|words| ui.painter().layout_no_wrap(words.to_string(), font.clone(), theme::text()));
    let wide = galleys.each_ref().map(|galley| galley.size().x + 24.0);
    let (rect, _) = ui.allocate_exact_size(vec2(wide.iter().sum::<f32>() + 4.0, high), Sense::hover());
    if ui.is_rect_visible(rect) {
        let round = CornerRadius::same(theme::ROUND);
        ui.painter().rect_filled(rect, round, theme::card());
        ui.painter().rect_stroke(rect, round, Stroke::new(1.0, theme::line()), StrokeKind::Inside);
    }
    let mut asked = None;
    let mut left = rect.left() + 2.0;
    for (index, galley) in galleys.into_iter().enumerate() {
        let half = Rect::from_min_size(pos2(left, rect.top() + 2.0), vec2(wide[index], high - 4.0));
        left += wide[index];
        let mut response = ui.interact(half, egui::Id::unique(salt).with(index), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let chosen = index == on;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), chosen, words[index]));
        if ui.is_rect_visible(half) {
            if chosen {
                ui.painter().rect_filled(half, CornerRadius::same(7), theme::accent().gamma_multiply(if theme::is_day() { 0.18 } else { 0.26 }));
            } else if response.hovered() {
                ui.painter().rect_filled(half, CornerRadius::same(7), theme::text().gamma_multiply(0.08));
            }
            let ink = if chosen { theme::accent_text() } else { theme::text() };
            let pos = half.center() - galley.size() / 2.0;
            ui.painter().galley_with_override_text_color(pos, galley, ink);
            theme::focus_ring(ui, &response, half);
        }
        if let Some(hints) = hints {
            response = response.on_hover_text(hints[index]);
        }
        if response.clicked() && !chosen {
            asked = Some(index);
        }
    }
    asked
}

pub fn role_drawing(painter: &egui::Painter, pictures: &mut Pictures, role: Role, room: Rect, ink: Color32) {
    match pictures.get(role_logo(role)) {
        Some((texture, _)) => {
            painter.image(texture, room, tiles::WHOLE, ink);
        }
        None => {
            let first: String = words::role(role).chars().take(1).collect();
            painter.text(room.center(), Align2::CENTER_CENTER, first, theme::heavy(room.height() * 0.8), ink);
        }
    }
}

pub fn role_logo(role: Role) -> &'static str {
    match role {
        Role::Carry => "panorama/images/rank_tier_icons/handicap/safelaneicon_psd.vtex_c",
        Role::Mid => "panorama/images/rank_tier_icons/handicap/midlaneicon_psd.vtex_c",
        Role::Offlane => "panorama/images/rank_tier_icons/handicap/offlaneicon_psd.vtex_c",
        Role::SoftSupport => "panorama/images/rank_tier_icons/handicap/softsupporticon_psd.vtex_c",
        Role::HardSupport => "panorama/images/rank_tier_icons/handicap/hardsupporticon_psd.vtex_c",
    }
}

pub fn rank_medal(rank: Rank) -> &'static str {
    const MEDALS: [&str; 8] = [
        "panorama/images/rank_tier_icons/rank1_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank2_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank3_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank4_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank5_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank6_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank7_psd.vtex_c",
        "panorama/images/rank_tier_icons/rank8_psd.vtex_c",
    ];
    MEDALS[rank.place()]
}

pub fn chip(ui: &mut Ui, pictures: &mut Pictures, picture: Option<&str>, name: &str, banned: bool) -> egui::Response {
    const PORTRAIT: egui::Vec2 = vec2(36.0, 20.0);
    let font = FontId::proportional(theme::SMALL + 0.5);
    let ink = if banned { theme::text_dim() } else { theme::text() };
    let words = ui.painter().layout_no_wrap(name.to_string(), font, ink);
    let (rect, response) = ui.allocate_exact_size(vec2(4.0 + PORTRAIT.x + 7.0 + words.size().x + 10.0, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), 0.12);
        let painter = ui.painter();
        let round = CornerRadius::same(8);
        painter.rect_filled(rect, round, theme::card().lerp_to_gamma(theme::card_hover(), lit));
        painter.rect_stroke(rect, round, Stroke::new(1.0, if banned { theme::bad().gamma_multiply(0.7) } else { theme::line() }), StrokeKind::Inside);
        let portrait = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - PORTRAIT.y / 2.0), PORTRAIT);
        tiles::fill_with(painter, pictures, picture, portrait, 5, 1.0);
        let left = portrait.right() + 7.0;
        let width = words.size().x;
        painter.galley(pos2(left, rect.center().y - words.size().y / 2.0), words, ink);
        if banned {
            painter.rect_filled(portrait, CornerRadius::same(5), Color32::from_black_alpha(120));
            painter.line_segment([pos2(portrait.left() + 2.0, rect.center().y), pos2(left + width, rect.center().y)], Stroke::new(1.5, theme::bad()));
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn has_keys(ui: &Ui) -> bool {
    ui.memory(|memory| memory.allows_interaction(ui.layer_id())) && !egui::Popup::is_any_open(ui.ctx())
}

pub fn enter_pressed(ui: &Ui) -> bool {
    has_keys(ui) && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

pub fn hero_search_tiles<'a>(
    ui: &mut Ui,
    salt: &str,
    pictures: &mut Pictures,
    heroes: &[&'a Hero],
    badge_of: impl Fn(&str) -> Option<&'a str>,
    mut on_tile: impl FnMut(&egui::Response, &Hero),
) -> Option<String> {
    let mut chosen = enter_pressed(ui).then(|| heroes.first().map(|hero| hero.id.clone())).flatten();
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false).show(ui, |ui| {
        tiles::flow(ui, heroes.len(), LOOK, |ui, index, look| {
            let hero = heroes[index];
            let tile = Tile { picture: hero.picture.as_deref(), name: &hero.name, note: None, badge: badge_of(&hero.id), band: None, picked: false, faint: false, mark: None };
            let response = tiles::tile(ui, pictures, look, &tile);
            on_tile(&response, hero);
            if response.clicked() {
                chosen = Some(hero.id.clone());
            }
        });
    });
    chosen
}

pub fn hero_search_chips(ui: &mut Ui, salt: &str, max_height: f32, pictures: &mut Pictures, heroes: &[&Hero], hover_hint: &str) -> Option<String> {
    let mut chosen = enter_pressed(ui).then(|| heroes.first().map(|hero| hero.id.clone())).flatten();
    egui::ScrollArea::vertical().id_salt(salt).max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            for hero in heroes {
                if chip(ui, pictures, hero.picture.as_deref(), &hero.name, false).on_hover_text(hover_hint).clicked() {
                    chosen = Some(hero.id.clone());
                }
            }
        });
    });
    chosen
}

fn parse_number(text: &str) -> Option<f32> {
    let first = *text.as_bytes().first()?;
    if !first.is_ascii_digit() && first != b'+' && first != b'-' && first != b'.' {
        return None;
    }
    if !text.as_bytes().contains(&b',') {
        return text.parse::<f32>().ok();
    }
    if text.len() <= 32 {
        let mut buf = [0u8; 32];
        for (dst, &src) in buf.iter_mut().zip(text.as_bytes()) {
            *dst = if src == b',' { b'.' } else { src };
        }
        return std::str::from_utf8(&buf[..text.len()]).ok()?.parse::<f32>().ok();
    }
    text.replace(',', ".").parse::<f32>().ok()
}

pub fn painted(words: &str, font: FontId, plain: Color32, room: f32) -> LayoutJob {
    painted_skipping_pct(words, font, plain, room, 0)
}

pub fn painted_skipping_pct(words: &str, font: FontId, plain: Color32, room: f32, skip_pct: usize) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = room.max(0.0);
    let mut add = |text: &str, color: Color32| job.append(text, 0.0, egui::TextFormat::simple(font.clone(), color));
    let mut plain_from = 0usize;
    let mut pos = 0usize;
    let mut skipped_pct = 0usize;
    for word in words.split(' ') {
        let start = pos;
        pos += word.len() + 1;
        let Some(&first) = word.as_bytes().first() else { continue };
        if !first.is_ascii_digit() && first != b'+' && first != b'-' && first != b'.' {
            continue;
        }
        let number = word.trim_end_matches([',', '.']);
        let signed = match first {
            b'+' | b'-' if parse_number(&number[1..]).is_some() => Some(first == b'+'),
            _ => None,
        };
        let share = if let Some(value) = number.strip_suffix('%').and_then(parse_number) {
            if skipped_pct < skip_pct {
                skipped_pct += 1;
                None
            } else {
                (value != 50.0).then_some(value > 50.0)
            }
        } else {
            None
        };
        if let Some(good) = signed.or(share) {
            if plain_from < start {
                add(&words[plain_from..start], plain);
            }
            add(number, if good { theme::good() } else { theme::bad() });
            plain_from = start + number.len();
        }
    }
    if plain_from < words.len() {
        add(&words[plain_from..], plain);
    }
    job
}

fn localize_patch<'a>(patch: &'a str, lang_code: &str) -> Cow<'a, str> {
    if lang_code == "ru" && (patch.contains(" and ") || patch.contains(" to ")) {
        Cow::Owned(patch.replace(" and ", " и ").replace(" to ", "–"))
    } else {
        Cow::Borrowed(patch)
    }
}

pub fn credit_of(source: &str, patch: &str, days: u64) -> String {
    credit_of_in(source, patch, days, crate::lang::current().code)
}

fn credit_of_in(source: &str, patch: &str, days: u64, lang_code: &str) -> String {
    let age = match days {
        0 => tr!(MadeToday).to_string(),
        days => tr!(DaysOld, count = days),
    };
    let source = if source.trim().is_empty() { "STRATZ" } else { source.trim() };
    match patch.trim() {
        "" => tr!(NumbersFrom, source, age),
        patch => {
            let patch = localize_patch(patch, lang_code);
            tr!(NumbersFromPatch, source, patch, age)
        }
    }
}

pub fn credit_bar_width(ui: &Ui, source: &str, patch: &str, days: u64) -> f32 {
    let text = credit_of(source, patch, days);
    let text_w = ui.painter().layout_no_wrap(text, FontId::proportional(theme::SMALL), theme::text_dim()).size().x;
    text_w + 48.0 + ui.spacing().item_spacing.x
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CreditClick {
    pub open_source: bool,
    pub refresh: bool,
}

pub fn credit_bar(ui: &mut Ui, source: &str, patch: &str, days: u64, source_hint: &str, fetching: bool) -> CreditClick {
    let refresh = if fetching {
        ui.add(egui::Spinner::new().size(13.0).color(theme::text_dim()));
        false
    } else {
        ui.add(egui::Button::new(dim("↻").small()).frame(false))
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr!(FetchAgain))
            .clicked()
    };
    let credit = ui.add(egui::Button::new(dim(credit_of(source, patch, days)).small()).frame(false));
    let open_source = credit.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(source_hint).clicked();
    CreditClick { open_source, refresh }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Again,
    CopyDetails,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    Numbers,
    Builds,
    Lanes,
}

pub fn waiting(ui: &mut Ui, fetching: bool, failure: Option<&Failure>, what: Fetched, still: &str) -> Option<Asked> {
    let (getting, not_here, failed) = match what {
        Fetched::Numbers => (tr!(GettingNumbers), tr!(NumbersNotHere), tr!(NumbersFailed)),
        Fetched::Builds => (tr!(GettingBuilds), tr!(BuildsNotHere), tr!(BuildsFailed)),
        Fetched::Lanes => (tr!(GettingLanes), tr!(LanesNotHere), tr!(LanesFailed)),
    };
    let mut asked = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.2).clamp(0.0, 60.0));
        if fetching {
            ui.spinner();
            ui.label(dim(getting));
            return;
        }
        if failure.is_none() {
            ui.label(dim(not_here));
            return;
        }
        ui.label(theme::title(failed, 18.0));
        ui.add_space(2.0);
        ui.label(dim(format!("{} {still}", tr!(ComeFromInternet)).trim_end()));
        ui.add_space(8.0);
        if ui.button(tr!(TryAgain)).clicked() {
            asked = Some(Asked::Again);
        }
        if ui.add(egui::Button::new(dim(tr!(CopyDetails)).small()).frame(false)).on_hover_text(tr!(CopyDetailsHint)).clicked() {
            asked = Some(Asked::CopyDetails);
        }
    });
    asked
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use dme_core::draft::Numbers;

    use super::*;

    #[test]
    fn what_a_hero_adds_is_green_and_what_it_takes_is_red() {
        let plain = Color32::from_gray(1);
        let job = painted("Good against Anti-Mage +3.0, Lina +1.2. Weak against Pudge -2.0. Wins 52.3% of its matches.", FontId::proportional(12.0), plain, 300.0);
        assert_eq!(job.text, "Good against Anti-Mage +3.0, Lina +1.2. Weak against Pudge -2.0. Wins 52.3% of its matches.", "the words are as they were");
        let colored: Vec<(&str, Color32)> = job.sections.iter().filter(|section| section.format.color != plain).map(|section| (&job.text[section.byte_range.start.0..section.byte_range.end.0], section.format.color)).collect();
        assert_eq!(colored, [("+3.0", theme::good()), ("+1.2", theme::good()), ("-2.0", theme::bad()), ("52.3%", theme::good())], "the numbers alone, without what follows them");
        assert_eq!(job.wrap.max_width, 300.0);

        let colors = |words: &str| -> Vec<Color32> { painted(words, FontId::proportional(12.0), plain, 300.0).sections.iter().map(|section| section.format.color).filter(|color| *color != plain).collect() };
        assert_eq!(colors("Wins 47.1% of its matches as carry."), [theme::bad()]);
        assert!(colors("Wins 50.0% of its matches.").is_empty());
        assert_eq!(colors("Хорош против Axe +1,4, плох против Lina -0,8. Побеждает 52,3% и 47,1%."), [theme::good(), theme::bad(), theme::good(), theme::bad()]);
    }

    #[test]
    fn every_role_has_a_drawing_of_the_games_own() {
        let logos: BTreeSet<&str> = Role::ALL.into_iter().map(role_logo).collect();
        assert_eq!(logos.len(), Role::ALL.len());
        assert!(logos.iter().all(|logo| logo.starts_with("panorama/images/") && logo.ends_with(".vtex_c")));
    }

    #[test]
    fn the_lists_show_the_games_medals_and_drawings_beside_the_names() {
        let medals: BTreeSet<&str> = Rank::ALL.into_iter().map(rank_medal).collect();
        assert_eq!(medals.len(), 8);
        assert!(rank_medal(Rank::Herald).ends_with("/rank1_psd.vtex_c") && rank_medal(Rank::Immortal).ends_with("/rank8_psd.vtex_c"));
        let rank = Line::of_rank(Rank::Ancient);
        assert_eq!((rank.name, rank.drawings, rank.plain), ("Ancient", Some(rank_medal(Rank::Ancient)), false));

        let role = Line::of_any_role(Some(Role::Offlane));
        assert_eq!((role.name, role.drawings, role.plain), ("Offlane", Some(role_logo(Role::Offlane)), true));
        let any = Line::of_any_role(None);
        assert_eq!((any.name, any.drawings), ("Any role", None));
    }

    #[test]
    fn the_page_says_whose_numbers_it_shows_and_how_old_they_are() {
        let rank = r#"{"played":[[9],[0],[0],[0],[0]],"won":[[4],[0],[0],[0],[0]]}"#;
        let pair = r#"{"against":[[0]],"with":[[0]]}"#;
        let (ranks, pairs) = ([rank; 8].join(","), [pair; 4].join(","));
        let file = |patch: &str| format!(r#"{{"format":1,"made":1000,"source":"STRATZ","patch":"{patch}","heroes":["axe"],"ranks":[{ranks}],"pairs":[{pairs}]}}"#);
        let numbers = Numbers::parse(file("7.41f").as_bytes()).unwrap();
        let day = 24 * 3600;
        let credit = |numbers: &Numbers, now: u64| credit_of(&numbers.source, &numbers.patch, numbers.age_in_days(now));
        assert_eq!(credit(&numbers, 1000 + 60), "Numbers from STRATZ · patch 7.41f · made today");
        assert_eq!(credit(&numbers, 1000 + day), "Numbers from STRATZ · patch 7.41f · 1 day old");
        assert_eq!(credit(&numbers, 1000 + 6 * day), "Numbers from STRATZ · patch 7.41f · 6 days old");
        assert_eq!(credit(&Numbers::parse(file("").as_bytes()).unwrap(), 1000), "Numbers from STRATZ · made today");
        assert_eq!(credit_of(" ", "7.41f", 2), "Numbers from STRATZ · patch 7.41f · 2 days old");
        assert!(SOURCE_PAGE.starts_with("https://"));
    }

    #[test]
    fn first_phase_support_pick_rates_stay_plain_while_win_rates_keep_colour() {
        let plain = Color32::from_gray(1);
        let colored = |words: &str| -> Vec<(String, Color32)> {
            let job = painted_skipping_pct(words, FontId::proportional(12.0), plain, 300.0, 1);
            job.sections
                .iter()
                .filter(|section| section.format.color != plain)
                .map(|section| (job.text[section.byte_range.start.0..section.byte_range.end.0].to_string(), section.format.color))
                .collect()
        };
        assert_eq!(colored("Picked in 14.2% of matches as soft support. Wins 52.1% of its matches."), [("52.1%".to_string(), theme::good())]);
        assert_eq!(colored("Picked in 8.4% of matches as hard support. Wins 47.9% of its matches."), [("47.9%".to_string(), theme::bad())]);
        assert!(colored("Picked in 12.0% of matches as soft support. Wins 50.0% of its matches.").is_empty());
        assert_eq!(
            colored("Выбирают в 14,2% матчей на частичной поддержке. Побеждает в 52,1% матчей."),
            [("52,1%".to_string(), theme::good())]
        );
        assert_eq!(
            colored("Выбирают в 9,5% матчей на полной поддержке. Побеждает в 46,3% матчей."),
            [("46,3%".to_string(), theme::bad())]
        );
    }

    #[test]
    fn enter_is_for_the_sheet_in_front_and_for_nobody_while_a_popup_is_open() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let mut pictures = Pictures::new(&ctx);
        let hero = |id: &str| Hero { id: id.to_string(), name: id.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let (behind, in_front) = (hero("axe"), hero("lina"));
        let mut enter = |sheet: bool, popup: bool| {
            let mut chosen = (None, None);
            for events in [Vec::new(), vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]] {
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    if popup {
                        egui::Popup::open_id(ui.ctx(), egui::Id::unique("a popup"));
                    }
                    egui::CentralPanel::default().show(ui, |ui| chosen.0 = hero_search_tiles(ui, "page", &mut pictures, &[&behind], |_| None, |_, _| {}));
                    if sheet {
                        egui::Modal::new(egui::Id::unique("a sheet")).show(ui.ctx(), |ui| chosen.1 = hero_search_chips(ui, "sheet", 100.0, &mut pictures, &[&in_front], ""));
                    }
                });
                out.textures_delta.clear();
            }
            chosen
        };
        let (axe, lina) = (Some("axe".to_string()), Some("lina".to_string()));
        assert_eq!(enter(false, false), (axe.clone(), None));
        assert_eq!(enter(true, false), (None, lina), "the sheet alone takes it");
        assert_eq!(enter(true, true), (None, None), "a popup of the sheet is in front of both");
        assert_eq!(enter(false, true), (None, None));
        assert_eq!(enter(false, false), (axe, None), "the page has the keys again");
    }

    #[test]
    fn multi_patch_credit_uses_russian_and_in_russian() {
        assert_eq!(localize_patch("7.41f and 7.42", "en"), "7.41f and 7.42");
        assert_eq!(localize_patch("7.41f and 7.42", "ru"), "7.41f и 7.42");
        assert_eq!(localize_patch("7.41e to 7.42", "en"), "7.41e to 7.42");
        assert_eq!(localize_patch("7.41e to 7.42", "ru"), "7.41e–7.42");
        assert!(matches!(localize_patch("7.42", "ru"), Cow::Borrowed("7.42")));
        assert_eq!(credit_of_in("STRATZ", "7.41f and 7.42", 2, "ru"), "Numbers from STRATZ · patch 7.41f и 7.42 · 2 days old");
        assert_eq!(credit_of_in("STRATZ", "7.41f and 7.42", 2, "en"), "Numbers from STRATZ · patch 7.41f and 7.42 · 2 days old");
    }
}
