use std::collections::BTreeSet;

use dme_core::catalog::Rarity;
use eframe::egui::{self, Color32, CornerRadius, CursorIcon, FontId, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::dim;
use crate::theme;

pub fn color(rarities: &[Rarity], place: Option<usize>) -> Option<Color32> {
    let [red, green, blue] = rarities.get(place?)?.color;
    Some(Color32::from_rgb(red, green, blue))
}

pub fn named(rarities: &[Rarity], place: Option<usize>) -> Option<(&str, Color32)> {
    Some((rarities.get(place?)?.name.as_str(), color(rarities, place)?))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RarityMask(u64);

impl RarityMask {
    pub fn insert(&mut self, place: usize) {
        if place < 64 {
            self.0 |= 1u64 << place;
        }
    }

    pub fn contains(&self, place: usize) -> bool {
        place < 64 && (self.0 & (1u64 << place)) != 0
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn union(&self, other: &RarityMask) -> RarityMask {
        RarityMask(self.0 | other.0)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let place = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(place)
        })
    }
}

impl FromIterator<usize> for RarityMask {
    fn from_iter<T: IntoIterator<Item = usize>>(iter: T) -> Self {
        let mut mask = RarityMask::default();
        for place in iter {
            mask.insert(place);
        }
        mask
    }
}

pub fn wanted_mask(asked: &RarityMask, place: Option<usize>) -> bool {
    asked.is_empty() || place.is_some_and(|place| asked.contains(place))
}

pub fn chips(ui: &mut Ui, rarities: &[Rarity], present: &RarityMask, asked: &mut BTreeSet<usize>) {
    let asked_mask: RarityMask = asked.iter().copied().collect();
    let shown = present.union(&asked_mask);
    if shown.iter().filter(|&place| place < rarities.len()).take(2).count() < 2 && asked.is_empty() {
        return;
    }
    if ui.available_height() < 470.0 || ui.available_width() < 520.0 {
        let label = if asked.is_empty() { tr!(FilterRarity).to_string() } else { format!("{} ({})", tr!(FilterRarity), asked.len()) };
        ui.horizontal(|ui| {
            let trigger = ui.add(egui::Button::new(format!("{label}     ")).selected(!asked.is_empty()));
            let tip = trigger.rect.right_center() + vec2(-15.0, 2.5);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![tip + vec2(-4.5, -5.5), tip + vec2(4.5, -5.5), tip],
                theme::text_dim(),
                Stroke::NONE,
            ));
            egui::Popup::from_toggle_button_response(&trigger)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(330.0);
                    chip_row(ui, rarities, &shown, asked);
                });
            if !asked.is_empty() && ui.add(egui::Button::new(dim(tr!(ShowAll))).frame(false)).clicked() {
                asked.clear();
            }
        });
    } else {
        chip_row(ui, rarities, &shown, asked);
    }
    ui.add_space(3.0);
}

fn chip_row(ui: &mut Ui, rarities: &[Rarity], shown: &RarityMask, asked: &mut BTreeSet<usize>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for place in shown.iter().filter(|&place| place < rarities.len()) {
            let on = asked.contains(&place);
            if chip(ui, &rarities[place], on).clicked() {
                match on {
                    true => asked.remove(&place),
                    false => asked.insert(place),
                };
            }
        }
        if !asked.is_empty() && ui.add(egui::Button::new(dim(tr!(ShowAll))).frame(false)).clicked() {
            asked.clear();
        }
    });
}

fn chip(ui: &mut Ui, rarity: &Rarity, on: bool) -> Response {
    pill(ui, &rarity.name, Color32::from_rgb(rarity.color[0], rarity.color[1], rarity.color[2]), on)
}

pub fn pill(ui: &mut Ui, name: &str, color: Color32, on: bool) -> Response {
    let name = ui.painter().layout_no_wrap(name.to_string(), FontId::proportional(13.0), theme::text());
    let (rect, response) = ui.allocate_exact_size(vec2(name.size().x + 34.0, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (fill, line, ink) = if on {
            (color.gamma_multiply(0.3), color, theme::text())
        } else if response.hovered() {
            (theme::card_hover(), theme::line(), theme::text())
        } else {
            (theme::card(), theme::line(), theme::text_dim())
        };
        let painter = ui.painter();
        let round = CornerRadius::same(7);
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, line), StrokeKind::Inside);
        let mark = pos2(rect.left() + 13.0, rect.center().y);
        if on {
            let pen = Stroke::new(1.8, theme::text());
            painter.line_segment([mark - vec2(5.0, 0.0), mark + vec2(-1.5, 3.5)], pen);
            painter.line_segment([mark + vec2(-1.5, 3.5), mark + vec2(5.0, -4.0)], pen);
        } else {
            painter.circle_filled(mark, 4.5, color);
        }
        theme::focus_ring(ui, &response, rect);
        painter.galley_with_override_text_color(pos2(rect.left() + 24.0, rect.center().y - name.size().y / 2.0), name, ink);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rarities() -> Vec<Rarity> {
        let rarity = |id: &str, color: [u8; 3]| Rarity { id: id.to_string(), name: id.to_string(), color };
        vec![rarity("common", [0xb0, 0xc3, 0xd9]), rarity("mythical", [0x88, 0x47, 0xff]), rarity("immortal", [0xe4, 0xae, 0x39])]
    }

    #[test]
    fn a_rarity_has_the_colour_the_game_gives_it() {
        let rarities = rarities();
        assert_eq!(color(&rarities, Some(1)), Some(Color32::from_rgb(0x88, 0x47, 0xff)));
        assert_eq!(color(&rarities, None), None);
        assert_eq!(color(&rarities, Some(9)), None, "a place that is not in the list");
    }

    #[test]
    fn everything_is_shown_until_a_rarity_is_asked_for() {
        let a: RarityMask = [3, 0, 63, 3, 64].into_iter().collect();
        let b: RarityMask = [1, 63].into_iter().collect();
        assert_eq!(a.iter().collect::<Vec<_>>(), [0, 3, 63], "in order, once each, and nothing past the last place there is room for");
        assert_eq!(a.union(&b).iter().collect::<Vec<_>>(), [0, 1, 3, 63]);
        let nothing_asked = RarityMask::default();
        assert!(wanted_mask(&nothing_asked, Some(0)) && wanted_mask(&nothing_asked, Some(64)) && wanted_mask(&nothing_asked, None));
        assert!(wanted_mask(&a, Some(0)) && wanted_mask(&a, Some(63)), "several can be asked for");
        assert!(!wanted_mask(&a, Some(1)) && !wanted_mask(&a, Some(64)));
        assert!(!wanted_mask(&a, None), "what has no rarity is not of the rarity asked for");
    }
}
