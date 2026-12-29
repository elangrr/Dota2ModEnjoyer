use std::time::Duration;

use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, Sense, Ui, pos2, vec2};

use super::{App, Sheet, Tab};
use crate::report;
use crate::status::{Facts, Tone};
use crate::theme;
use crate::views::icons::Icon;
use crate::views::{self, dim};

impl App {
    pub(super) fn nav(&mut self, ui: &mut Ui, app_frame: &mut eframe::Frame) {
        const WIDTH: f32 = 72.0;
        let mut update = false;
        let mut look = None;
        let frame = egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 0, top: 8, bottom: 8 });
        egui::Panel::left("nav").exact_size(WIDTH).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            theme::paint_glass(ui.painter(), ui.max_rect(), theme::GLASS_ROUND);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                let (mark, _) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::hover());
                crate::logo::paint(ui.painter(), mark);
                ui.add_space(10.0);
                let picks = self.loadout.len();
                for (tab, icon, name, count) in [
                    (Tab::Heroes, Icon::Heroes, tr!(NavHeroes), 0),
                    (Tab::World, Icon::World, tr!(NavWorld), 0),
                    (Tab::Picks, Icon::Picks, tr!(NavPicks), picks),
                    (Tab::Draft, Icon::Draft, tr!(NavDraft), 0),
                    (Tab::Builds, Icon::Builds, tr!(NavBuilds), 0),
                ] {
                    if nav_button(ui, icon, name, self.tab == tab, count).clicked() && self.tab != tab {
                        self.tab = tab;
                        self.item_search.clear();
                    }
                }
            });
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(10.0);
                look = views::theme_switch(ui);
                ui.add_space(8.0);
                if nav_button(ui, Icon::Help, tr!(NavHelp), matches!(self.sheet, Some(Sheet::Help)), 0).clicked() {
                    self.sheet = Some(Sheet::Help);
                }
                if nav_button(ui, Icon::Settings, tr!(NavSettings), matches!(self.sheet, Some(Sheet::Settings { .. })), 0).clicked() {
                    self.sheet = Some(Sheet::settings(false));
                }
                if nav_button(ui, Icon::Support, tr!(NavSupport), matches!(self.sheet, Some(Sheet::Support)), 0).on_hover_text(tr!(NavSupportHint)).clicked() {
                    self.sheet = Some(Sheet::Support);
                }
                if let Some(updater) = &self.updater
                    && let Some(offer) = updater.offer()
                {
                    let coming = updater.is_fetching() || updater.is_installed();
                    let come = updater.progress();
                    let label = match (updater.is_installed(), coming, come) {
                        (true, _, _) => tr!(NavUpdated).to_string(),
                        (false, true, Some(come)) => format!("{}%", (come * 100.0).floor() as u32),
                        (false, true, None) => tr!(NavUpdating).to_string(),
                        (false, false, _) => tr!(NavUpdate).to_string(),
                    };
                    let button = if coming {
                        let time = ui.input(|input| input.time);
                        nav_button_drawn(ui, &label, true, 0, |painter, room, color| views::icons::paint_coming(painter, room, come, color, time))
                    } else {
                        nav_button(ui, Icon::Update, &label, true, 0)
                    };
                    let hint = match (self.restart_failed, coming) {
                        (true, _) => tr!(VersionInPlace, version = offer.version),
                        (false, true) => tr!(UpdateComingHint, version = offer.version),
                        (false, false) => tr!(UpdateOutHint, version = offer.version),
                    };
                    update = button.on_hover_text(hint).clicked() && !coming;
                }
            });
        });
        if update {
            self.update(ui.ctx());
        }
        if let Some(look) = look {
            self.settings.theme = look;
            self.apply_theme(ui.ctx(), app_frame);
            self.save_settings();
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn footer(&mut self, ui: &mut Ui) {
        let facts = self.facts(ui.ctx());
        let compat = self.compatibility_footer_badge();
        let frame = egui::Frame::new().outer_margin(egui::Margin { left: 12, right: 12, top: 4, bottom: 10 }).inner_margin(egui::Margin::symmetric(14, 10));
        let bar = egui::Panel::bottom("footer").show_separator_line(false).frame(frame).show(ui, |ui| {
            theme::paint_glass(ui.painter(), ui.max_rect().expand2(vec2(14.0, 10.0)), theme::GLASS_ROUND);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if play_button(ui, facts.play_label(), facts.can_play()).clicked() {
                    self.play(true);
                }
                let switch = egui::Button::new(facts.switch_label()).min_size(vec2(0.0, 40.0));
                let hint = match facts.brings_back() {
                    true => tr!(BringBackHint),
                    false => tr!(BackToNormalHint),
                };
                let switch = ui.add_enabled(facts.can_switch(), switch).on_hover_text(hint).on_disabled_hover_text(facts.why_no_switch());
                if switch.clicked() {
                    match facts.brings_back() {
                        true => self.bring_back(),
                        false => self.back_to_normal(),
                    }
                }
                ui.add_space(8.0);
                match said(ui, &facts, compat.as_ref()) {
                    FooterClick::Setup => self.open_setup(false),
                    FooterClick::Compatibility => self.open_compatibility(None),
                    FooterClick::None => {}
                }
            });
        });
        self.footer_top = bar.response.rect.top();
    }

    pub(super) fn message(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if self.updater.as_ref().is_some_and(|u| u.is_fetching() && u.progress().is_none()) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        let Some(banner) = &mut self.banner else { return self.coming(ctx) };
        let since = *banner.since.get_or_insert(now);
        let (mut close, mut undo, mut update, mut reported, mut review_compat) = (false, false, false, false, false);
        let mut check = false;
        let (mut copied, mut report_at) = (None, None);
        if let Some(stays) = banner.stays() {
            let elapsed = (now - since).max(0.0);
            if elapsed >= stays {
                close = true;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(stays - elapsed));
            }
        }
        let banner = &*banner;
        let room = ctx.content_rect();
        let width = (room.width() - 140.0).clamp(240.0, 460.0);
        let above_the_bar = -(room.bottom() - self.footer_top + 10.0);
        egui::Area::new(egui::Id::unique("message")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, above_the_bar)).order(egui::Order::Foreground).show(ctx, |ui| {
            message_frame().show(ui, |ui| {
                ui.set_width(width);
                let color = match banner.tone {
                    Tone::Plain => theme::text(),
                    tone => tone_color(tone),
                };
                let text = views::widgets::ellipsized_galley(ui.painter(), banner.text.as_str(), FontId::proportional(theme::BODY), color, width, 6);
                let (rect, _) = ui.allocate_exact_size(vec2(width, text.size().y), Sense::hover());
                ui.painter().galley(rect.min, text, color);
                ui.add_space(2.0);
                let row = vec2(width, ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center).with_main_wrap(true), |ui| {
                    close |= ui.button(if banner.update { tr!(Later) } else { tr!(Close) }).clicked();
                    review_compat = banner.compatibility && ui.button(tr!(CompatReview)).clicked();
                    update = banner.update && ui.button(tr!(Update)).on_hover_text(tr!(UpdateHint)).clicked();
                    undo = banner.undo.is_some() && ui.button(tr!(Undo)).on_hover_text(tr!(UndoHint)).clicked();
                    if let Some(details) = &banner.details {
                        check = ui.small_button(tr!(CheckSetup)).clicked();
                        if ui.button(tr!(CopyDetails)).on_hover_text(tr!(CopyHint)).clicked() {
                            copied = Some(report::without_the_profile(details));
                        }
                        if ui.button(tr!(Report)).on_hover_text(tr!(ReportHint)).clicked() {
                            report_at = Some(report::address(&report::title_of(banner.title.as_deref().unwrap_or(&banner.text)), Some(details)));
                        }
                    }
                });
            });
        });
        if let Some(text) = copied {
            self.copy(ctx, &text);
        }
        if let Some(address) = report_at {
            reported = self.open_page(&address);
        }
        if check {
            self.open_setup(false);
        } else if review_compat {
            self.open_compatibility(None);
        } else if reported {
            self.banner = None;
        } else if undo {
            if let Some(before) = self.banner.take().and_then(|banner| banner.undo) {
                self.loadout = before;
                self.save_picks();
            }
        } else if update {
            self.update(ctx);
        } else if close {
            self.banner = None;
        }
    }

    fn coming(&self, ctx: &egui::Context) {
        if self.restart_failed {
            return;
        }
        let Some(updater) = self.updater.as_ref().filter(|updater| updater.is_fetching() || updater.is_installed()) else { return };
        let version = updater.offer().map(|offer| offer.version.as_str()).unwrap_or_default();
        let come = updater.progress();
        let what = match (updater.is_installed(), come) {
            (true, _) => tr!(StartingVersion, version),
            (false, Some(come)) if come >= 1.0 => tr!(PuttingVersionInPlace, version),
            (false, _) => tr!(DownloadingVersion, version),
        };
        let now = ctx.input(|input| input.time);
        let room = ctx.content_rect();
        let width = (room.width() - 140.0).clamp(240.0, 400.0);
        let above_the_bar = -(room.bottom() - self.footer_top + 10.0);
        egui::Area::new(egui::Id::unique("coming")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, above_the_bar)).order(egui::Order::Foreground).show(ctx, |ui| {
            message_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let (ring, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                    views::icons::paint_coming(ui.painter(), ring, come, theme::accent_text(), now);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(what).strong());
                        ui.label(dim(tr!(ComingNote)).small());
                    });
                });
            });
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterClick {
    None,
    Setup,
    Compatibility,
}

fn said(ui: &mut Ui, facts: &Facts, compat: Option<&(Tone, String)>) -> FooterClick {
    let (tone, sentence) = facts.sentence();
    let width = ui.available_width().max(0.0);
    let status_badge = facts.badge();
    let badge = status_badge.filter(|_| width > 520.0).map(|(tone, words)| {
        let color = tone_color(tone);
        (ui.painter().layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL + 0.5), color), color)
    });
    let before = badge.as_ref().map_or(24.0, |(words, _)| words.size().x + 32.0);
    let text_width = (width - before).max(80.0);
    let lay_out = |text: &str, size: f32, color: Color32, rows: usize| {
        views::widgets::ellipsized_galley(ui.painter(), text, FontId::proportional(size), color, text_width, rows)
    };
    let sentence = lay_out(&sentence, 16.0, theme::text(), 3);
    let repair = matches!(facts.mods, dme_core::engine::ModState::NeedsRepair(_) | dme_core::engine::ModState::ChangedByOther(_));
    let show_setup = repair || facts.tip().is_some();
    let compat_galley = compat.map(|(compat_tone, label)| {
        let color = tone_color(*compat_tone);
        let max_w = if show_setup { (text_width * 0.65).max(80.0) } else { text_width };
        (views::widgets::ellipsized_galley(ui.painter(), label, FontId::proportional(theme::SMALL), color, max_w, 1), color, label.as_str())
    });
    let sep_galley = (compat_galley.is_some() && show_setup)
        .then(|| ui.painter().layout_no_wrap("  ·  ".to_string(), FontId::proportional(theme::SMALL), theme::text_dim()));
    let setup_max_w = match (&compat_galley, &sep_galley) {
        (Some((cg, ..)), Some(sg)) => (text_width - cg.size().x - sg.size().x).max(0.0),
        _ => text_width,
    };
    let tip = (show_setup && setup_max_w >= 48.0).then(|| {
        views::widgets::ellipsized_galley(ui.painter(), tr!(CheckSetup), FontId::proportional(theme::SMALL), theme::accent_text(), setup_max_w, 1)
    });
    let sub_h = compat_galley
        .as_ref()
        .map_or(0.0, |(g, ..)| g.size().y)
        .max(tip.as_ref().map_or(0.0, |g| g.size().y));
    let first_line = sentence.rows.first().map_or(sentence.size().y, |placed| placed.row.height());
    let height = sentence.size().y + if sub_h > 0.0 { sub_h + 2.0 } else { 0.0 };

    let (rect, _) = ui.allocate_exact_size(vec2(width, height.max(46.0)), Sense::hover());
    let top = rect.center().y - height / 2.0;
    let mark = Rect::from_center_size(pos2(rect.left() + 8.0, top + first_line / 2.0), vec2(16.0, 16.0));
    if facts.working() {
        ui.put(mark, egui::Spinner::new().size(14.0));
    } else if let Some((words, color)) = badge {
        let plate = Rect::from_min_size(pos2(rect.left(), rect.center().y - 13.0), vec2(words.size().x + 20.0, 26.0));
        let round = CornerRadius::same(13);
        ui.painter().rect_filled(plate, round, color.gamma_multiply(0.16));
        ui.painter().rect_stroke(plate, round, egui::Stroke::new(1.0, color.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        ui.painter().galley(plate.center() - words.size() / 2.0, words, color);
    } else {
        let dot_tone = status_badge.map_or(tone, |(badge_tone, _)| badge_tone);
        ui.painter().circle_filled(mark.center(), 4.0, tone_color(dot_tone));
    }
    let painter = ui.painter();
    let tip_top = top + sentence.size().y + 2.0;
    painter.galley(pos2(rect.left() + before, top), sentence, theme::text());
    let mut x = rect.left() + before;
    let mut clicked = FooterClick::None;
    if let Some((galley, color, full_label)) = compat_galley {
        let origin = pos2(x, tip_top);
        let size = galley.size();
        let elided = galley.elided;
        let area = Rect::from_min_size(origin, size);
        painter.galley(origin, galley, color);
        let link = ui.interact(area, ui.scope_id().with("compatibility check"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let link = if elided { link.on_hover_text(full_label) } else { link };
        if link.clicked() {
            clicked = FooterClick::Compatibility;
        }
        x += size.x;
    }
    if let Some(sep) = sep_galley.filter(|_| tip.is_some()) {
        let size = sep.size();
        painter.galley(pos2(x, tip_top), sep, theme::text_dim());
        x += size.x;
    }
    if let Some(tip) = tip {
        let origin = pos2(x, tip_top);
        let area = Rect::from_min_size(origin, tip.size());
        painter.galley(origin, tip, theme::accent_text());
        let link = ui.interact(area, ui.scope_id().with("check setup"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let resp = match facts.tip() {
            Some(words) => link.on_hover_text(words),
            None => link,
        };
        if resp.clicked() {
            clicked = FooterClick::Setup;
        }
    }
    clicked
}

fn message_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(egui::Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::GLASS_ROUND - 2))
        .shadow(egui::Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(if theme::is_day() { 40 } else { 110 }) })
        .inner_margin(egui::Margin::symmetric(14, 12))
}

pub(super) fn primary(text: &str) -> egui::Button<'static> {
    let label = theme::title(text.to_string(), 16.0).color(Color32::WHITE);
    egui::Button::new(label).fill(theme::calm()).min_size(vec2(150.0, 38.0))
}

fn nav_button(ui: &mut Ui, icon: Icon, name: &str, open: bool, count: usize) -> egui::Response {
    nav_button_drawn(ui, name, open, count, |painter, room, color| views::icons::paint(painter, icon, room, color))
}

fn nav_button_drawn(ui: &mut Ui, name: &str, open: bool, count: usize, draw: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(56.0, 46.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered() || open, 0.12);
        let enabled = ui.is_enabled();
        let color = match (open && enabled, enabled) {
            (true, _) => theme::text(),
            (false, true) => theme::text_dim().lerp_to_gamma(theme::text(), lit),
            (false, false) => theme::text_dim().gamma_multiply(0.6),
        };
        let painter = ui.painter();
        let plate = rect.shrink2(vec2(1.0, 1.0));
        if open && enabled {
            painter.rect_filled(plate, CornerRadius::same(10), theme::text().gamma_multiply(if theme::is_day() { 0.07 } else { 0.09 }));
            let mark = Rect::from_center_size(pos2(rect.left() - 3.0, rect.center().y), vec2(3.0, 16.0));
            painter.rect_filled(mark, CornerRadius::same(2), theme::calm());
        } else if lit > 0.0 {
            painter.rect_filled(plate, CornerRadius::same(10), theme::text().gamma_multiply(0.05 * lit));
        }
        let drawing = Rect::from_center_size(pos2(rect.center().x, rect.top() + 17.0), vec2(18.0, 18.0));
        draw(painter, drawing, color);
        let label = views::widgets::ellipsized_galley(painter, name, FontId::proportional(10.0), color, rect.width(), 1);
        painter.galley(pos2(rect.center().x - label.size().x / 2.0, rect.bottom() - 10.0 - label.size().y / 2.0), label, color);
        if count > 0 {
            let number = painter.layout_no_wrap(count.to_string(), theme::heavy(9.0), Color32::WHITE);
            let plate = Rect::from_center_size(pos2(drawing.right() + 4.0, drawing.top() + 1.0), vec2((number.size().x + 8.0).max(15.0), 15.0));
            painter.rect_filled(plate, CornerRadius::same(8), theme::calm());
            painter.galley(plate.center() - number.size() / 2.0, number, Color32::WHITE);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn play_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(172.0, 42.0), sense);
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), enabled && response.hovered(), 0.12);
        let painter = ui.painter();
        let round = CornerRadius::same(12);
        let strength = if enabled { 1.0 } else { 0.45 };
        if enabled {
            for step in 1..=3_u8 {
                let grown = rect.expand(f32::from(step) * 1.5).translate(vec2(0.0, 2.0));
                painter.rect_filled(grown, CornerRadius::same(12 + step), Color32::from_black_alpha(if theme::is_day() { 10 } else { 22 } / step));
            }
        }
        painter.rect_filled(rect, round, theme::calm().gamma_multiply(strength));
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.center().y));
        painter.rect_filled(top, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, Color32::from_white_alpha((16.0 + 14.0 * lit) as u8).gamma_multiply(strength));
        painter.rect_stroke(rect, round, egui::Stroke::new(1.0, Color32::from_white_alpha(40).gamma_multiply(strength)), egui::StrokeKind::Inside);
        let ink = Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.7 });
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::heavy(16.5), ink);
    }
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Plain => theme::text_dim(),
        Tone::Good => theme::good(),
        Tone::Warn => theme::warn(),
    }
}

#[cfg(test)]
pub(super) mod headless {
    use std::path::Path;

    use dme_core::dota::DotaInstall;
    use dme_core::engine::Engine;

    use super::*;
    use crate::settings::Settings;

    pub fn app(ctx: &egui::Context, dir: &Path, settings: Settings) -> App {
        let options = crate::Options { dota: Some(dir.join("no dota")), data_dir: Some(dir.join("data")), update_from: Some(String::new()), ..Default::default() };
        let settings = Settings { language: Some("en".to_string()), ..settings };
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), options, settings, false);
        assert!(app.engine.is_none() && app.worker.is_none() && app.updater.is_none());
        let exe = dir.join("dota/game/bin/win64/dota2.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(exe, b"").unwrap();
        app.engine = Some(Engine { dota: DotaInstall::at(dir.join("dota")).unwrap(), data_dir: dir.join("data"), refuse_while_running: true });
        app
    }

    pub fn frame(ctx: &egui::Context, time: f64, events: Vec<egui::Event>, show: impl FnMut(&mut Ui)) -> egui::FullOutput {
        frame_in(ctx, vec2(1280.0, 1400.0), time, events, show)
    }

    pub fn frame_in(ctx: &egui::Context, size: egui::Vec2, time: f64, events: Vec<egui::Event>, show: impl FnMut(&mut Ui)) -> egui::FullOutput {
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), size));
        let mut output = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, show);
        output.textures_delta.clear();
        output
    }

    pub fn drawn(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        output.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(said) if said.galley.text() == text => Some(said.visual_bounding_rect().center()),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use dme_core::engine::ModState;

    use super::headless::{drawn, frame, frame_in};
    use super::*;
    use crate::app::Banner;
    use crate::settings::Settings;
    use crate::worker::Failure;

    #[test]
    fn a_failure_whose_buttons_need_two_rows_stays_where_it_is_and_later_messages_still_show() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = super::headless::app(&ctx, dir.path(), Settings::default());
        let window = vec2(400.0, 800.0);
        app.footer_top = 700.0;
        let mut time = 0.0;
        let mut places = |app: &mut App, texts: [&str; 3]| {
            time += 1.0 / 60.0;
            let output = frame_in(&ctx, window, time, Vec::new(), |ui| app.message(ui.ctx()));
            texts.map(|text| drawn(&output, text))
        };
        let failed = ["It went wrong.", tr!(Close), tr!(Report)];
        app.banner = Some(Banner::failure(Failure { sentence: failed[0].to_string(), english: String::new(), details: "why".to_string() }));
        places(&mut app, failed);
        let first = places(&mut app, failed);
        let [Some(text), Some(close), Some(report)] = first else { panic!("{first:?}") };
        assert!(text.y < close.y && close.y < report.y && report.y < app.footer_top, "{first:?}");
        for _ in 0..150 {
            assert_eq!(places(&mut app, failed), first);
        }
        for later in [Banner::new(Tone::Good, "Done."), Banner::with_undo("Taken off.".to_string(), Default::default())] {
            let texts = [later.text.clone(), tr!(Close).to_string()];
            app.banner = Some(later);
            places(&mut app, failed);
            let [text, close, _] = places(&mut app, [&texts[0], &texts[1], ""]);
            let window = Rect::from_min_size(pos2(0.0, 0.0), window);
            assert!([text, close].iter().all(|at| at.is_some_and(|at| window.contains(at))), "{} at {text:?}, {close:?}", texts[0]);
        }
    }

    #[test]
    fn the_link_to_the_setup_check_has_the_tip_about_missing_items_only_where_it_fits() {
        let nothing = || Facts {
            loaded: true, load_failed: false, busy: None, starting: false, running: false, mods: ModState::Off, picks: 0, away: false, in_game: false,
            reach_nobody: false, half_undone: false, undone: false, steam_busy: false, shop_builds: false, shop_builds_loading: false,
        };
        for (facts, fits) in [
            (Facts { picks: 1, mods: ModState::On, ..nothing() }, true),
            (Facts { mods: ModState::NeedsRepair("x".to_string()), ..nothing() }, false),
            (Facts { picks: 1, mods: ModState::ChangedByOther("x".to_string()), ..nothing() }, false),
        ] {
            let ctx = egui::Context::default();
            let first = frame(&ctx, 0.0, Vec::new(), |ui| { said(ui, &facts, None); });
            let link = drawn(&first, tr!(CheckSetup)).expect("the link is there");
            frame(&ctx, 1.0, vec![egui::Event::PointerMoved(link)], |ui| { said(ui, &facts, None); });
            let tips = (2..6).filter(|&time| drawn(&frame(&ctx, f64::from(time), Vec::new(), |ui| { said(ui, &facts, None); }), tr!(Tip)).is_some()).count();
            assert_eq!(tips > 0, fits, "{:?}", facts.mods);
        }
    }
}
