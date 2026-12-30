pub mod builds;
pub mod draft;
pub mod heroes;
pub mod icons;
pub mod loadout;
pub mod picks;
pub mod rarity;
pub mod settings;
pub mod tiles;
pub mod widgets;

use std::borrow::Cow;

use dme_core::apply::Pick;
use dme_core::catalog::{Catalog, Hero};
use eframe::egui::{self, Align, Align2, CornerRadius, CursorIcon, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::theme::{self, Theme};

pub fn search_id() -> egui::Id {
    egui::Id::unique("search")
}

pub fn effect_search_id() -> egui::Id {
    egui::Id::unique("effect_search")
}

pub fn type_to_search(ctx: &egui::Context, search: &mut String) {
    if ctx.memory(|memory| memory.top_modal_layer().is_some()) {
        return;
    }
    let (typed, erased, escaped) = ctx.input(|input| {
        let typed = input.events.iter().any(|event| matches!(event, egui::Event::Text(text) if !text.trim().is_empty()));
        (typed, input.key_pressed(egui::Key::Backspace), input.key_pressed(egui::Key::Escape))
    });
    let has_focus = |id| ctx.memory(|memory| memory.has_focus(id));
    let focus = |id| ctx.memory_mut(|memory| memory.request_focus(id));
    let browsing = ctx.read_response(effect_search_id()).is_some();
    let on_page = has_focus(search_id()) || (escaped && ctx.memory(|m| m.had_focus_last_frame(search_id())));
    let for_effects = browsing && !on_page;
    if escaped && !for_effects && !egui::Popup::is_any_open(ctx) {
        if browsing && !search.is_empty() {
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            focus(search_id());
        }
        search.clear();
    }
    let field = if for_effects { effect_search_id() } else { search_id() };
    if (typed || (erased && (for_effects || !search.is_empty()))) && !has_focus(field) {
        focus(field);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub hero: Option<String>,
    pub row: loadout::Row,
    pub search: String,
}

pub(super) fn search_field(ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, width: f32) {
    let w = ui.available_width().min(width).max(0.0);
    let icon = w >= 158.0;
    let clear = !text.is_empty() && w >= 80.0;
    let margin = egui::Margin { left: if icon { 34 } else { 9 }, right: if clear { 32 } else { 9 }, top: 8, bottom: 8 };
    let in_effects = id == search_id() && ui.ctx().read_response(effect_search_id()).is_some();
    if !in_effects && widgets::has_keys(ui) && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let field = ui.add(egui::TextEdit::singleline(text).id(id).hint_text(hint).margin(margin).desired_width(w));
    field.clone().on_hover_text(format!("{hint}  (Ctrl+F)"));
    let rect = field.rect;
    let ink = if field.has_focus() { theme::accent_text() } else { theme::text_dim() };
    if icon {
        let center = rect.left_center() + vec2(16.0, -1.0);
        let pen = Stroke::new(1.7, ink);
        ui.painter().circle_stroke(center, 5.5, pen);
        ui.painter().line_segment([center + vec2(4.0, 4.0), center + vec2(8.0, 8.0)], pen);
    }
    if clear {
        let center = rect.right_center() - vec2(16.0, 0.0);
        let clear_rect = Rect::from_center_size(center, vec2(26.0, 26.0));
        let button = ui.interact(clear_rect, field.id.with("clear"), Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tr!(ClearSearch)));
        if button.hovered() {
            ui.painter().circle_filled(center, 11.0, theme::card_hover());
        }
        for x in [-4.5, 4.5] {
            let line = vec2(x, 4.5);
            ui.painter().line_segment([center - line, center + line], Stroke::new(1.7, theme::text()));
        }
        theme::focus_ring(ui, &button, clear_rect);
        if button.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!(ClearSearch)).clicked() {
            text.clear();
            field.request_focus();
        }
    }
}

pub fn title_bar(ui: &mut Ui, title: &str, note: Option<&str>, search: Option<(&mut String, &str)>, on_the_right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let large = ui.available_width() >= 880.0;
        ui.label(crate::theme::title(title, if large { 26.0 } else { 22.0 }));
        if let Some(note) = note {
            question_mark(ui, note);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            on_the_right(ui);
            if let Some((text, hint)) = search {
                search_field(ui, search_id(), text, hint, if large { 300.0 } else { 230.0 });
            }
        });
    });
    ui.add_space(4.0);
}

pub fn theme_switch(ui: &mut Ui) -> Option<Theme> {
    let half_size = if ui.available_width() > 150.0 { vec2(72.0, 30.0) } else { vec2(29.0, 24.0) };
    let (rect, _) = ui.allocate_exact_size(vec2(half_size.x * 2.0 + 4.0, half_size.y + 4.0), Sense::hover());
    let day = theme::is_day();
    ui.painter().rect_filled(rect, CornerRadius::same(13), theme::text().gamma_multiply(if day { 0.08 } else { 0.10 }));
    let mut asked = None;
    for (index, (look, icon, hint)) in [(Theme::Day, icons::Icon::Day, tr!(DayLook)), (Theme::Night, icons::Icon::Night, tr!(NightLook))].into_iter().enumerate() {
        let half = Rect::from_min_size(rect.min + vec2(2.0 + half_size.x * index as f32, 2.0), half_size);
        let response = ui.interact(half, egui::Id::unique("look switch").with(index), Sense::click());
        let on = (look == Theme::Day) == day;
        if on {
            ui.painter().rect_filled(half, CornerRadius::same(11), theme::card());
            ui.painter().rect_stroke(half, CornerRadius::same(11), Stroke::new(1.0, theme::line()), StrokeKind::Inside);
        }
        let color = if on || response.hovered() { theme::text() } else { theme::text_dim() };
        icons::paint(ui.painter(), icon, Rect::from_center_size(half.center(), vec2(17.0, 17.0)), color);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), on, hint));
        theme::focus_ring(ui, &response, half);
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() && !on {
            asked = Some(look);
        }
    }
    asked
}

pub fn question_mark(ui: &mut Ui, note: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let color = if response.hovered() { theme::text() } else { theme::text_dim() };
    ui.painter().circle_stroke(rect.center(), 9.0, Stroke::new(1.2, color));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "?", FontId::proportional(12.5), color);
    response.on_hover_ui(|ui| {
        ui.set_max_width(380.0);
        ui.label(note);
    });
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(theme::text_dim())
}

pub fn hero_name_of<'a>(catalog: &'a Catalog, id: &'a str) -> &'a str {
    catalog.any_hero(id).map_or(id, |hero| hero.name.as_str())
}

pub(super) trait HeroNames {
    fn hero_name<'a>(&'a self, id: &'a str) -> Cow<'a, str>;
}

impl HeroNames for Catalog {
    fn hero_name<'a>(&'a self, id: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(hero_name_of(self, id))
    }
}

#[cfg(test)]
pub(super) struct UpperNames;

#[cfg(test)]
impl HeroNames for UpperNames {
    fn hero_name<'a>(&'a self, id: &'a str) -> Cow<'a, str> {
        Cow::Owned(id.to_uppercase())
    }
}

pub(super) const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

pub(super) fn fnv1a_bytes(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
    *hash ^= 0xff;
    *hash = hash.wrapping_mul(FNV_PRIME);
}

pub(super) fn fnv1a_u64(hash: &mut u64, value: u64) {
    fnv1a_bytes(hash, &value.to_le_bytes());
}

pub(super) fn hash_strings(items: &[String]) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, items.len() as u64);
    for item in items {
        fnv1a_bytes(&mut hash, item.as_bytes());
    }
    hash
}

pub(super) fn catalog_fingerprint(catalog: &Catalog) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, catalog as *const Catalog as u64);
    fnv1a_u64(&mut hash, catalog.heroes.as_ptr() as u64);
    fnv1a_u64(&mut hash, catalog.heroes.len() as u64);
    fnv1a_u64(&mut hash, catalog.plain_heroes.as_ptr() as u64);
    fnv1a_u64(&mut hash, catalog.plain_heroes.len() as u64);
    fnv1a_u64(&mut hash, catalog.world.as_ptr() as u64);
    fnv1a_u64(&mut hash, catalog.world.len() as u64);
    fnv1a_u64(&mut hash, catalog.rarities.as_ptr() as u64);
    fnv1a_u64(&mut hash, catalog.rarities.len() as u64);
    fnv1a_u64(&mut hash, catalog.english.len() as u64);
    fnv1a_u64(&mut hash, catalog.all_hero_order.as_ptr() as u64);
    fnv1a_u64(&mut hash, catalog.all_hero_order.len() as u64);
    for hero in catalog.heroes.first().into_iter().chain(catalog.heroes.last()).chain(catalog.plain_heroes.first()).chain(catalog.plain_heroes.last()) {
        fnv1a_u64(&mut hash, hero.name.as_ptr() as u64);
        fnv1a_bytes(&mut hash, hero.id.as_bytes());
        fnv1a_bytes(&mut hash, hero.name.as_bytes());
    }
    hash
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CatalogStamp {
    fingerprint: u64,
    lang: &'static str,
}

impl CatalogStamp {
    fn of(catalog: &Catalog) -> CatalogStamp {
        CatalogStamp { fingerprint: catalog_fingerprint(catalog), lang: crate::lang::current().code }
    }
}

fn hero_at(catalog: &Catalog, slot: (bool, usize)) -> Option<&Hero> {
    if slot.0 { catalog.heroes.get(slot.1) } else { catalog.plain_heroes.get(slot.1) }
}

#[derive(Debug, Default)]
pub(super) struct HeroSearchCache {
    catalog_stamp: u64,
    extra: u64,
    search: String,
    indices: Vec<(bool, usize)>,
}

impl HeroSearchCache {
    pub(super) fn get<'c>(&mut self, catalog: &'c Catalog, raw_search: &str, extra: u64, keep: impl Fn(&Hero) -> bool) -> Vec<&'c Hero> {
        let stamp = catalog_fingerprint(catalog);
        let trimmed = raw_search.trim();
        if self.catalog_stamp != stamp || self.extra != extra || self.search != trimmed {
            self.catalog_stamp = stamp;
            self.extra = extra;
            self.search.clear();
            self.search.push_str(trimmed);
            self.indices.clear();
            let wanted = trimmed.to_lowercase();
            let mut fitting: Vec<(u8, (bool, usize))> = catalog
                .all_hero_order
                .iter()
                .filter_map(|&slot| {
                    let hero = hero_at(catalog, slot)?;
                    keep(hero).then(|| Some((hero.fits(&wanted)?, slot))).flatten()
                })
                .collect();
            fitting.sort_by_key(|(fit, _)| *fit);
            self.indices.extend(fitting.into_iter().map(|(_, slot)| slot));
        }
        self.indices.iter().filter_map(|&slot| hero_at(catalog, slot)).collect()
    }
}

pub(super) fn hash_picks(picks: &[Pick]) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, picks.len() as u64);
    for pick in picks {
        match &pick.hero {
            Some(hero) => {
                fnv1a_u64(&mut hash, 1);
                fnv1a_bytes(&mut hash, hero.as_bytes());
            }
            None => fnv1a_u64(&mut hash, 0),
        }
        fnv1a_bytes(&mut hash, pick.slot.as_bytes());
        fnv1a_bytes(&mut hash, pick.item.as_bytes());
        fnv1a_u64(&mut hash, u64::from(pick.style));
        fnv1a_u64(&mut hash, pick.effect.map_or(u64::MAX, u64::from));
    }
    hash
}

pub fn fits(name: &str, wanted: &str) -> bool {
    if wanted.is_empty() {
        return true;
    }
    if name.is_ascii() && wanted.is_ascii() {
        let (hay, needle) = (name.as_bytes(), wanted.as_bytes());
        return needle.len() <= hay.len() && hay.windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle));
    }
    name.to_lowercase().contains(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn page_frame(ctx: &egui::Context, screen: Rect, events: Vec<egui::Event>, mut draw: impl FnMut(&mut Ui)) -> f32 {
        let mut overflow = 0.0;
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let right_limit = ui.max_rect().right();
                draw(ui);
                overflow = ui.min_rect().right() - right_limit;
            });
        });
        out.textures_delta.clear();
        overflow
    }

    pub(super) fn click(at: egui::Pos2) -> [Vec<egui::Event>; 2] {
        [true, false].map(|pressed| vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }])
    }

    #[test]
    fn the_search_clear_button_keeps_typing_in_the_same_field_in_both_toolbar_directions() {
        for rtl in [false, true] {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx, false);
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(480.0, 88.0));
            let mut value = "sword".to_string();
            let mut frame = |events| {
                page_frame(&ctx, screen, events, |ui| {
                    let layout = if rtl { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
                    ui.with_layout(layout, |ui| search_field(ui, search_id(), &mut value, "Find", 218.0));
                });
                value.clone()
            };
            frame(Vec::new());
            let shortcut = egui::Event::Key {
                key: egui::Key::F, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL,
            };
            frame(vec![shortcut]);
            assert!(ctx.memory(|m| m.has_focus(search_id())));
            let at = ctx.read_response(search_id()).unwrap().rect.right_center() - vec2(16.0, 0.0);
            for events in click(at) {
                frame(events);
            }
            assert!(ctx.memory(|m| m.has_focus(search_id())));
            assert_eq!(frame(vec![egui::Event::Text("axe".into())]), "axe");
        }
    }

    #[test]
    fn searching_ignores_upper_and_lower_case() {
        assert!(fits("Axe of Phractos", "phrac"));
        assert!(fits("Axe of Phractos", "axe"));
        assert!(fits("Axe of Phractos", "tos"));
        assert!(fits("Axe of Phractos", "axe of phractos"));
        assert!(fits("Axe of Phractos", ""));
        assert!(!fits("Axe of Phractos", "helm"));
        assert!(!fits("Axe", "axe of phractos"));
    }

    #[test]
    fn searching_handles_cyrillic_and_mixed_unicode() {
        assert!(fits("Анти-Маг", "анти"));
        assert!(fits("Анти-Маг", "маг"));
        assert!(fits("Топор Фрактоса", "фрактос"));
        assert!(!fits("Топор Фрактоса", "меч"));
        assert!(fits("Меч Blade", "blade"));
        assert!(fits("Blade Меч", "меч"));
        assert!(fits("Öster", "öster"));
    }

    #[test]
    fn hero_search_cache_reuses_indices_and_invalidates_on_search_extra_or_catalog_change() {
        let hero = |id: &str, name: &str, aliases: &[&str]| Hero {
            id: id.to_string(),
            name: name.to_string(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: Vec::new(),
        };
        let mut catalog = Box::new(Catalog {
            heroes: vec![hero("axe", "Axe", &[]), hero("ss", "Shadow Shaman", &["ss"])],
            plain_heroes: vec![hero("pa", "Phantom Assassin", &["pa"])],
            ..Catalog::default()
        });
        catalog.rebuild_indexes();

        let mut cache = HeroSearchCache::default();
        let calls = std::cell::Cell::new(0usize);
        let first: Vec<&str> = cache
            .get(&catalog, "ss", 1, |h| {
                calls.set(calls.get() + 1);
                h.id != "axe"
            })
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(first, ["ss", "pa"], "short-name match precedes substring match");
        let after_first = calls.get();
        assert!(after_first > 0);

        let second: Vec<&str> = cache
            .get(&catalog, " ss ", 1, |_| {
                calls.set(calls.get() + 1);
                false
            })
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(second, ["ss", "pa"]);
        assert_eq!(calls.get(), after_first);

        let filtered: Vec<&str> = cache.get(&catalog, "ss", 2, |h| h.id != "ss").into_iter().map(|h| h.id.as_str()).collect();
        assert_eq!(filtered, ["pa"]);

        let before_ptr = (&*catalog) as *const Catalog as usize;
        *catalog = Catalog { heroes: vec![hero("sven", "Sven", &[])], ..Catalog::default() };
        catalog.rebuild_indexes();
        assert_eq!((&*catalog) as *const Catalog as usize, before_ptr);
        let replaced: Vec<&str> = cache.get(&catalog, "", 2, |_| true).into_iter().map(|h| h.id.as_str()).collect();
        assert_eq!(replaced, ["sven"]);
    }
}
