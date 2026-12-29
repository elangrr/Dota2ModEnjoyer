use std::cell::RefCell;
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, RichText, Stroke, StrokeKind, TextStyle, pos2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Night,
    Day,
    System,
}

impl Theme {
    pub fn is_night(&self) -> bool {
        *self == Theme::Night
    }

    fn is_day(self, system: Option<egui::Theme>) -> bool {
        match self {
            Theme::Night => false,
            Theme::Day => true,
            Theme::System => system == Some(egui::Theme::Light),
        }
    }
}

struct Palette {
    background: Color32,
    panel: Color32,
    card: Color32,
    card_hover: Color32,
    card_picked: Color32,
    line: Color32,
    text: Color32,
    text_dim: Color32,
    accent_text: Color32,
    good: Color32,
    warn: Color32,
    bad: Color32,
}

const NIGHT: Palette = Palette {
    background: Color32::from_rgb(0x0e, 0x10, 0x14),
    panel: Color32::from_rgb(0x1a, 0x1d, 0x23),
    card: Color32::from_rgb(0x1f, 0x23, 0x2b),
    card_hover: Color32::from_rgb(0x2a, 0x2f, 0x39),
    card_picked: Color32::from_rgb(0x3a, 0x2b, 0x27),
    line: Color32::from_rgb(0x33, 0x39, 0x45),
    text: Color32::from_rgb(0xe8, 0xea, 0xee),
    text_dim: Color32::from_rgb(0x9a, 0xa3, 0xb2),
    accent_text: Color32::from_rgb(0xf6, 0x8a, 0x66),
    good: Color32::from_rgb(0x5c, 0xc2, 0x8a),
    warn: Color32::from_rgb(0xe6, 0xa8, 0x3c),
    bad: Color32::from_rgb(0xf0, 0x62, 0x6e),
};

const DAY: Palette = Palette {
    background: Color32::from_rgb(0xec, 0xee, 0xf2),
    panel: Color32::from_rgb(0xfb, 0xfb, 0xfd),
    card: Color32::from_rgb(0xff, 0xff, 0xff),
    card_hover: Color32::from_rgb(0xf3, 0xf4, 0xf8),
    card_picked: Color32::from_rgb(0xfd, 0xe9, 0xe2),
    line: Color32::from_rgb(0xd3, 0xd8, 0xe1),
    text: Color32::from_rgb(0x1b, 0x20, 0x30),
    text_dim: Color32::from_rgb(0x5b, 0x64, 0x75),
    accent_text: Color32::from_rgb(0xc8, 0x42, 0x1c),
    good: Color32::from_rgb(0x17, 0x80, 0x4c),
    warn: Color32::from_rgb(0xa5, 0x65, 0x08),
    bad: Color32::from_rgb(0xc2, 0x2f, 0x3f),
};

#[cfg(not(test))]
static IS_DAY: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local!(static IS_DAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

pub fn is_day() -> bool {
    #[cfg(not(test))]
    return IS_DAY.load(Ordering::Relaxed);
    #[cfg(test)]
    IS_DAY.get()
}

fn palette() -> &'static Palette {
    if is_day() { &DAY } else { &NIGHT }
}

pub fn background() -> Color32 {
    palette().background
}
pub fn panel() -> Color32 {
    palette().panel
}
pub fn card() -> Color32 {
    palette().card
}
pub fn card_hover() -> Color32 {
    palette().card_hover
}
pub fn card_picked() -> Color32 {
    palette().card_picked
}
pub fn line() -> Color32 {
    palette().line
}
pub fn text() -> Color32 {
    palette().text
}
pub fn text_dim() -> Color32 {
    palette().text_dim
}
pub fn accent_text() -> Color32 {
    palette().accent_text
}
pub fn good() -> Color32 {
    palette().good
}
pub fn warn() -> Color32 {
    palette().warn
}
pub fn bad() -> Color32 {
    palette().bad
}

pub const fn accent() -> Color32 {
    Color32::from_rgb(0xe5, 0x5a, 0x34)
}

pub const fn calm() -> Color32 {
    Color32::from_rgb(0xc4, 0x69, 0x4a)
}

pub const fn well() -> Color32 {
    Color32::from_rgb(0x12, 0x14, 0x18)
}

pub const ROUND: u8 = 10;
pub const GLASS_ROUND: u8 = 16;

pub const BODY: f32 = 15.0;
pub const SMALL: f32 = 12.5;

const HEAVY: &str = "heavy";

fn heavy_family() -> FontFamily {
    static HEAVY_NAME: OnceLock<Arc<str>> = OnceLock::new();
    FontFamily::Name(Arc::clone(HEAVY_NAME.get_or_init(|| Arc::from(HEAVY))))
}

pub fn title(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(heavy(size)).color(self::text())
}

pub fn heavy(size: f32) -> FontId {
    FontId::new(size, heavy_family())
}

fn valid_font_header(bytes: &[u8]) -> bool {
    let valid_sfnt_at = |offset: usize| -> bool {
        let Some(head) = offset.checked_add(12).and_then(|end| bytes.get(offset..end)) else { return false };
        let valid_tag = matches!(&head[..4], [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"typ1");
        if !valid_tag {
            return false;
        }
        let num_tables = u16::from_be_bytes([head[4], head[5]]) as usize;
        let Some(dir_end) = offset.checked_add(12).and_then(|start| start.checked_add(num_tables.checked_mul(16)?)) else {
            return false;
        };
        if num_tables == 0 || dir_end > bytes.len() {
            return false;
        }
        let (mut has_head, mut has_cmap, mut has_maxp) = (false, false, false);
        for record in bytes[offset + 12..dir_end].as_chunks::<16>().0 {
            let tbl_offset = u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize;
            let tbl_len = u32::from_be_bytes([record[12], record[13], record[14], record[15]]) as usize;
            if tbl_offset.checked_add(tbl_len).is_none_or(|end| end > bytes.len()) {
                return false;
            }
            match &record[..4] {
                b"head" => has_head = tbl_len >= 54,
                b"cmap" => has_cmap = tbl_len >= 4,
                b"maxp" => has_maxp = tbl_len >= 6,
                _ => {}
            }
        }
        has_head && has_cmap && has_maxp
    };
    let Some(magic) = bytes.get(..4) else { return false };
    if magic == b"ttcf" {
        let Some(header) = bytes.get(..16) else { return false };
        let num_fonts = u32::from_be_bytes([header[8], header[9], header[10], header[11]]) as usize;
        if num_fonts == 0 || 12usize.checked_add(num_fonts.saturating_mul(4)).is_none_or(|end| end > bytes.len()) {
            return false;
        }
        let first_offset = u32::from_be_bytes([header[12], header[13], header[14], header[15]]) as usize;
        valid_sfnt_at(first_offset)
    } else {
        valid_sfnt_at(0)
    }
}

fn is_valid_font_data(data: &Arc<FontData>) -> bool {
    if !valid_font_header((*data.font).as_ref()) {
        return false;
    }
    let mut probe = FontDefinitions::empty();
    probe.font_data.insert("han".into(), Arc::clone(data));
    probe.families.insert(FontFamily::Proportional, vec!["han".to_string()]);
    crate::crash::catch_quiet(|| {
        let mut parsed = eframe::epaint::Fonts::new(eframe::epaint::text::TextOptions::default(), probe);
        let height = parsed.with_pixels_per_point(1.0).row_height(&FontId::proportional(14.0));
        height.is_finite() && height > 0.0
    })
    .is_ok_and(|ok| ok)
}

pub fn install_fonts(ctx: &egui::Context, han: bool) -> bool {
    let windows = han.then(han_font).flatten().and_then(|path| std::fs::read(path).ok());
    install_fonts_with_han(ctx, windows)
}

fn install_fonts_with_han(ctx: &egui::Context, han_bytes: Option<Vec<u8>>) -> bool {
    let (fonts, had) = build_fonts(han_bytes, cached_windows_font(&CONSOLA_FONT, "consola.ttf"), cached_windows_font(&SEGOE_FONT, "segoeui.ttf"));
    ctx.set_fonts(fonts);
    had
}

fn build_fonts(han_bytes: Option<Vec<u8>>, consola: Option<Arc<FontData>>, segoe: Option<Arc<FontData>>) -> (FontDefinitions, bool) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("inter".into(), FontData::from_static(include_bytes!("../../../assets/fonts/Inter-Regular.ttf")).into());
    fonts.font_data.insert("inter-heavy".into(), FontData::from_static(include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf")).into());

    let mut fallback: Vec<String> = Vec::new();
    let validated_han = han_bytes.map(|bytes| Arc::new(FontData::from_owned(bytes))).filter(is_valid_font_data);
    let had = validated_han.is_some();
    if let Some(data) = validated_han {
        fonts.font_data.insert("han".into(), data);
        fallback.push("han".into());
    }
    if let Some(data) = segoe {
        fonts.font_data.insert("segoeui".into(), data);
        fallback.push("segoeui".into());
    }

    let mut proportional = Vec::with_capacity(1 + fallback.len());
    proportional.push("inter".to_string());
    proportional.extend(fallback.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, proportional);

    let mut heavy_list = Vec::with_capacity(2 + fallback.len());
    heavy_list.push("inter-heavy".to_string());
    heavy_list.push("inter".to_string());
    heavy_list.extend(fallback.iter().cloned());
    fonts.families.insert(heavy_family(), heavy_list);

    let mut mono = Vec::with_capacity(2 + fallback.len());
    if let Some(data) = consola {
        fonts.font_data.insert("consola".into(), data);
        mono.push("consola".to_string());
    }
    mono.push("inter".to_string());
    mono.extend(fallback);
    fonts.families.insert(FontFamily::Monospace, mono);

    (fonts, had)
}

static CONSOLA_FONT: OnceLock<Option<Arc<FontData>>> = OnceLock::new();
static SEGOE_FONT: OnceLock<Option<Arc<FontData>>> = OnceLock::new();

fn windows_fonts_dir() -> Option<std::path::PathBuf> {
    let windows = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR"))?;
    Some(std::path::Path::new(&windows).join("Fonts"))
}

fn cached_windows_font(slot: &'static OnceLock<Option<Arc<FontData>>>, file: &str) -> Option<Arc<FontData>> {
    slot.get_or_init(|| {
        let path = windows_fonts_dir()?.join(file);
        let bytes = std::fs::read(path).ok()?;
        let data = Arc::new(FontData::from_owned(bytes));
        is_valid_font_data(&data).then_some(data)
    })
    .clone()
}

const HAN_FONTS: [&str; 3] = ["msyh.ttc", "simsun.ttc", "Deng.ttf"];

pub fn han_font() -> Option<std::path::PathBuf> {
    static FOUND: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let folder = windows_fonts_dir()?;
            HAN_FONTS.iter().map(|name| folder.join(name)).find(|path| path.is_file())
        })
        .clone()
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    let day = theme.is_day(ctx.system_theme());
    #[cfg(not(test))]
    IS_DAY.store(day, Ordering::Relaxed);
    #[cfg(test)]
    IS_DAY.set(day);
    ctx.set_theme(if day { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|style| apply_style(style, day));
}

fn apply_style(style: &mut egui::Style, day: bool) {
    let pal = if day { &DAY } else { &NIGHT };
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(SMALL)),
        (TextStyle::Body, FontId::proportional(BODY)),
        (TextStyle::Button, FontId::proportional(BODY)),
        (TextStyle::Heading, heavy(22.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.dormant_handle_opacity = 0.35;
    style.spacing.scroll.dormant_background_opacity = if day { 0.45 } else { 0.25 };

    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = pal.panel;
    visuals.window_stroke = Stroke::new(1.0, pal.line);
    visuals.text_edit_bg_color = Some(if day { Color32::WHITE } else { pal.background });
    visuals.extreme_bg_color = pal.background;
    visuals.faint_bg_color = pal.card;
    visuals.hyperlink_color = pal.accent_text;
    visuals.selection.bg_fill = accent().gamma_multiply(if day { 0.25 } else { 0.45 });
    visuals.selection.stroke = Stroke::new(1.0, pal.text);

    let widgets = &mut visuals.widgets;
    for widget in [&mut widgets.noninteractive, &mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        widget.corner_radius = CornerRadius::same(ROUND);
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.line);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
    widgets.inactive.bg_fill = if day { Color32::from_rgb(0xb8, 0xc0, 0xce) } else { pal.card };
    widgets.inactive.weak_bg_fill = pal.card;
    widgets.inactive.bg_stroke = Stroke::new(1.0, pal.line);
    widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    widgets.hovered.bg_fill = if day { Color32::from_rgb(0x98, 0xa2, 0xb4) } else { pal.card_hover };
    widgets.hovered.weak_bg_fill = pal.card_hover;
    widgets.hovered.bg_stroke = Stroke::new(1.0, pal.text_dim);
    widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text);
    widgets.active.bg_fill = if day { Color32::from_rgb(0x78, 0x83, 0x98) } else { pal.line };
    widgets.active.weak_bg_fill = pal.line;
    widgets.active.bg_stroke = Stroke::new(1.0, pal.text_dim);
    widgets.active.fg_stroke = Stroke::new(1.0, pal.text);
    widgets.open.bg_fill = pal.card_hover;
    widgets.open.weak_bg_fill = pal.card_hover;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    Own,
    SeeThrough,
    StandIn,
}

fn veil() -> Color32 {
    if is_day() { Color32::from_rgba_unmultiplied(0xee, 0xf0, 0xf4, 60) } else { Color32::from_rgba_unmultiplied(0x0e, 0x10, 0x14, 70) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BackdropKey {
    left_px: i32,
    top_px: i32,
    width_px: u32,
    height_px: u32,
    is_day: bool,
    backdrop: Backdrop,
}

struct BackdropCache {
    key: BackdropKey,
    stand_in: Vec<Arc<egui::Mesh>>,
    glows: [Arc<egui::Mesh>; 2],
}

thread_local! {
    static BACKDROP_CACHE: RefCell<Option<BackdropCache>> = const { RefCell::new(None) };
}

pub fn paint_backdrop(painter: &egui::Painter, room: Rect, backdrop: Backdrop) {
    let day = is_day();
    let key = BackdropKey {
        left_px: room.left().round() as i32,
        top_px: room.top().round() as i32,
        width_px: room.width().max(0.0).round() as u32,
        height_px: room.height().max(0.0).round() as u32,
        is_day: day,
        backdrop,
    };

    BACKDROP_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let cache = match slot.as_ref() {
            Some(cached) if cached.key == key => cached,
            _ => {
                let origin = room.left_top().to_vec2();
                let (w, h) = (room.width().max(0.0), room.height().max(0.0));
                let reach = w.max(h);
                let glow = |x: f32, y: f32, r: f32, color: Color32| Arc::new(glow_mesh(pos2(origin.x + x, origin.y + y), r, color));
                let stand_in = if backdrop == Backdrop::StandIn {
                    vec![
                        glow(w * 0.78, h * 0.18, reach * 0.55, Color32::from_rgb(0x2b, 0x9c, 0xa8)),
                        glow(w * 0.18, h * 0.86, reach * 0.60, Color32::from_rgb(0x6c, 0x4a, 0xc4)),
                        glow(w * 0.92, h * 0.92, reach * 0.40, Color32::from_rgb(0xd0, 0x86, 0x48)),
                        glow(w * 0.40, h * 0.30, reach * 0.45, Color32::from_rgb(0x3a, 0x5c, 0xb0)),
                    ]
                } else {
                    Vec::new()
                };
                let (warm, cool) = if day { (0.13, 0.12) } else { (0.20, 0.09) };
                let quieter = if backdrop == Backdrop::Own { 1.0 } else { 0.5 };
                let glows = [
                    glow(w * 0.10, h * 0.06, reach * 0.42, accent().gamma_multiply(warm * quieter)),
                    glow(w * 0.94, h * 0.98, reach * 0.46, Color32::from_rgb(0x78, 0x8c, 0xbe).gamma_multiply(cool * quieter)),
                ];
                slot.insert(BackdropCache { key, stand_in, glows })
            }
        };

        if backdrop == Backdrop::StandIn {
            painter.rect_filled(room, CornerRadius::ZERO, Color32::from_rgb(0x1c, 0x2a, 0x4a));
            for mesh in &cache.stand_in {
                painter.add(egui::Shape::mesh(Arc::clone(mesh)));
            }
            let windows_veil = if day { Color32::from_rgba_unmultiplied(0xf3, 0xf3, 0xf3, 150) } else { Color32::from_rgba_unmultiplied(0x20, 0x20, 0x24, 150) };
            painter.rect_filled(room, CornerRadius::ZERO, windows_veil);
        }
        painter.rect_filled(room, CornerRadius::ZERO, if backdrop == Backdrop::Own { background() } else { veil() });
        for mesh in &cache.glows {
            painter.add(egui::Shape::mesh(Arc::clone(mesh)));
        }
    });
}

fn glow_mesh(middle: Pos2, reach: f32, color: Color32) -> egui::Mesh {
    const SPOKES: u32 = 48;
    const RINGS: u32 = 6;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(middle, color);
    for ring in 1..=RINGS {
        let part = ring as f32 / RINGS as f32;
        let faded = color.gamma_multiply((1.0 - part).powf(1.6));
        for spoke in 0..SPOKES {
            let angle = spoke as f32 / SPOKES as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(pos2(middle.x + angle.cos() * reach * part, middle.y + angle.sin() * reach * part), faded);
        }
    }
    for spoke in 0..SPOKES {
        let next = (spoke + 1) % SPOKES;
        mesh.add_triangle(0, 1 + spoke, 1 + next);
        for ring in 1..RINGS {
            let (inner, outer) = (1 + (ring - 1) * SPOKES, 1 + ring * SPOKES);
            mesh.add_triangle(inner + spoke, outer + spoke, outer + next);
            mesh.add_triangle(inner + spoke, outer + next, inner + next);
        }
    }
    mesh
}

pub fn paint_glass(painter: &egui::Painter, rect: Rect, round: u8) {
    let corners = CornerRadius::same(round);
    let day = is_day();
    for step in 1..=4_u8 {
        let grown = rect.expand(f32::from(step) * 2.0).translate(vec2(0.0, f32::from(step) * 1.5));
        let shade = Color32::from_black_alpha(if day { 6 } else { 14 } / step);
        painter.rect_filled(grown, CornerRadius::same(round.saturating_add(step * 2)), shade);
    }
    let fill = if day { Color32::from_white_alpha(140) } else { Color32::from_white_alpha(14) };
    painter.rect_filled(rect, corners, fill);
    let upper = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + rect.height().min(160.0) / 2.0));
    painter.rect_filled(upper, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, Color32::from_white_alpha(if day { 40 } else { 5 }));
    let rim = if day { Color32::from_white_alpha(210) } else { Color32::from_white_alpha(24) };
    painter.rect_stroke(rect, corners, Stroke::new(1.0, rim), StrokeKind::Inside);
    let inset = f32::from(round) * 0.8;
    if rect.width() > inset * 2.0 {
        let light = if day { Color32::WHITE } else { Color32::from_white_alpha(58) };
        painter.line_segment([pos2(rect.left() + inset, rect.top() + 0.5), pos2(rect.right() - inset, rect.top() + 0.5)], Stroke::new(1.0, light));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_is_the_one_chosen_or_the_one_windows_has() {
        assert!(!Theme::Night.is_day(Some(egui::Theme::Light)));
        assert!(Theme::Day.is_day(Some(egui::Theme::Dark)));
        assert!(Theme::System.is_day(Some(egui::Theme::Light)));
        assert!(!Theme::System.is_day(Some(egui::Theme::Dark)));
        assert!(!Theme::System.is_day(None), "night where Windows does not say");
        assert_eq!(Theme::default(), Theme::Night);
        assert_eq!(serde_json::to_string(&Theme::System).unwrap(), "\"system\"");
    }

    #[test]
    fn a_test_that_changes_the_look_changes_it_for_no_other() {
        let ctx = egui::Context::default();
        let good_elsewhere = || std::thread::spawn(good).join().unwrap();
        apply(&ctx, Theme::Day);
        assert_eq!((good(), good_elsewhere()), (DAY.good, NIGHT.good));
        apply(&ctx, Theme::Night);
        assert_eq!(good(), NIGHT.good);
    }

    #[test]
    fn text_is_readable_on_what_is_behind_it_by_night_and_by_day() {
        let light = |color: Color32| {
            let part = |value: u8| {
                let value = f32::from(value) / 255.0;
                if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(color.r()) + 0.7152 * part(color.g()) + 0.0722 * part(color.b())
        };
        let contrast = |a: Color32, b: Color32| {
            let (a, b) = (light(a), light(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for look in [&NIGHT, &DAY] {
            for behind in [look.background, look.panel, look.card, look.card_picked] {
                assert!(contrast(look.text, behind) >= 7.0);
                assert!(contrast(look.text_dim, behind) >= 4.5);
                assert!(contrast(look.accent_text, behind) >= 4.0);
            }
            assert!(contrast(look.warn, look.card) >= 3.5 && contrast(look.good, look.card) >= 3.5);
        }
        assert!(contrast(Color32::WHITE, calm()) >= 3.5);
        assert!(contrast(Color32::WHITE, calm()) > contrast(Color32::WHITE, accent()), "the calm colour reads no worse than the loud one");
    }

    #[test]
    fn corrupt_or_empty_han_fonts_are_rejected_without_panicking() {
        let ctx = egui::Context::default();
        assert!(!install_fonts_with_han(&ctx, Some(Vec::new())), "zero-byte font");
        assert!(!install_fonts_with_han(&ctx, Some(b"not a real font file".to_vec())), "garbage bytes");

        let real = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
        assert!(!install_fonts_with_han(&ctx, Some(real[..256].to_vec())), "truncated real font rejected");

        let mut hollow = Vec::new();
        hollow.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x01, 0x00, 0x10]);
        let table_start = 12u32 + 3 * 16;
        hollow.extend_from_slice(b"cmap");
        hollow.extend_from_slice(&[0, 0, 0, 0]);
        hollow.extend_from_slice(&table_start.to_be_bytes());
        hollow.extend_from_slice(&8u32.to_be_bytes());
        hollow.extend_from_slice(b"head");
        hollow.extend_from_slice(&[0, 0, 0, 0]);
        hollow.extend_from_slice(&(table_start + 8).to_be_bytes());
        hollow.extend_from_slice(&54u32.to_be_bytes());
        hollow.extend_from_slice(b"maxp");
        hollow.extend_from_slice(&[0, 0, 0, 0]);
        hollow.extend_from_slice(&(table_start + 62).to_be_bytes());
        hollow.extend_from_slice(&6u32.to_be_bytes());
        hollow.resize(table_start as usize + 68, 0);
        assert!(valid_font_header(&hollow));
        assert!(!install_fonts_with_han(&ctx, Some(hollow)), "hollow SFNT rejected by parser probe");

        assert!(!valid_font_header(b"ttcf\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x10"));
        assert!(!valid_font_header(b"ttcf\x00\x01\x00\x00\x00\x00\x00\x01\x00\x00\x99\x99"));

        assert!(install_fonts_with_han(&ctx, Some(real.to_vec())), "valid font accepted");

        if han_font().is_some() {
            assert!(install_fonts(&ctx, true), "real Windows Han TTC accepted");
        }

        let (FontFamily::Name(a), FontFamily::Name(b)) = (heavy(14.0).family, heavy(18.0).family) else { panic!("expected named family") };
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn empty_base_font_definitions_cover_all_app_glyphs_without_default_fonts() {
        let (fonts, had_han) = build_fonts(None, None, None);
        assert!(!had_han);
        assert!(!fonts.font_data.contains_key("Ubuntu-Light"));
        assert!(!fonts.font_data.contains_key("Hack"));
        assert!(fonts.font_data.contains_key("inter") && fonts.font_data.contains_key("inter-heavy"));

        let mut parsed = eframe::epaint::Fonts::new(eframe::epaint::text::TextOptions::default(), fonts);
        let mut view = parsed.with_pixels_per_point(1.0);
        for family in [FontFamily::Proportional, FontFamily::Monospace, heavy_family()] {
            let font_id = FontId::new(14.0, family);
            let height = view.row_height(&font_id);
            assert!(height.is_finite() && height > 0.0);
            let sample = "↻ ▼ × • · «Привет Ёё» — – … 0xAbC123";
            let galley = view.layout_no_wrap(sample.to_string(), font_id.clone(), Color32::WHITE);
            assert!(galley.size().x > 0.0 && galley.size().y > 0.0);
            for ch in ['↻', '▼', '×', '•', '·', '«', '»', '—', '–', '…', 'Ё', 'ё', 'A', '0'] {
                assert!(view.glyph_width(&font_id, ch) > 0.0, "missing glyph {ch:?}");
            }
        }
    }

    #[test]
    fn day_theme_scrollbars_are_distinct_from_white_panels() {
        let mut style = egui::Style::default();
        apply_style(&mut style, true);
        let visuals = &style.visuals;
        assert_ne!(visuals.extreme_bg_color, visuals.window_fill, "scrollbar track stands out on white Day modals");
        assert_ne!(visuals.widgets.inactive.bg_fill, visuals.extreme_bg_color, "scrollbar handle stands out on its track");
        assert_ne!(visuals.widgets.inactive.bg_fill, Color32::WHITE, "scrollbar handle is not white-on-white");
        assert_eq!(visuals.text_edit_bg_color, Some(Color32::WHITE), "text inputs stay crisp white in Day mode");
        assert!(style.spacing.scroll.dormant_handle_opacity > 0.0, "floating horizontal scrollbars stay visible at rest");
    }
}
