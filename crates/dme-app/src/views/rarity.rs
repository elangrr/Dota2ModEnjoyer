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
pub struct RarityMask {
    low: u64,
    high: Vec<usize>,
}

impl RarityMask {
    pub fn insert(&mut self, place: usize) {
        if place < 64 {
            self.low |= 1u64 << place;
        } else if let Err(at) = self.high.binary_search(&place) {
            self.high.insert(at, place);
        }
    }

    pub fn contains(&self, place: usize) -> bool {
        if place < 64 { (self.low & (1u64 << place)) != 0 } else { self.high.binary_search(&place).is_ok() }
    }

    pub fn is_empty(&self) -> bool {
        self.low == 0 && self.high.is_empty()
    }

    pub fn from_set(set: &BTreeSet<usize>) -> RarityMask {
        let mut mask = RarityMask::default();
        for &place in set {
            mask.insert(place);
        }
        mask
    }

    pub fn union(&self, other: &RarityMask) -> RarityMask {
        let mut merged = RarityMask { low: self.low | other.low, high: Vec::new() };
        if !self.high.is_empty() || !other.high.is_empty() {
            merged.high.reserve(self.high.len() + other.high.len());
            merged.high.extend_from_slice(&self.high);
            for &place in &other.high {
                if let Err(at) = merged.high.binary_search(&place) {
                    merged.high.insert(at, place);
                }
            }
        }
        merged
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let mut bits = self.low;
        let low_iter = std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let place = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(place)
        });
        low_iter.chain(self.high.iter().copied())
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

#[cfg(test)]
pub fn wanted(asked: &BTreeSet<usize>, place: Option<usize>) -> bool {
    asked.is_empty() || place.is_some_and(|place| asked.contains(&place))
}

pub fn wanted_mask(asked: &RarityMask, place: Option<usize>) -> bool {
    asked.is_empty() || place.is_some_and(|place| asked.contains(place))
}

pub fn chips(ui: &mut Ui, rarities: &[Rarity], present: &RarityMask, asked: &mut BTreeSet<usize>) {
    let asked_mask = RarityMask::from_set(asked);
    let shown = present.union(&asked_mask);
    if shown.iter().filter(|&place| place < rarities.len()).take(2).count() < 2 && asked.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for place in shown.iter().filter(|&place| place < rarities.len()) {
            let on = asked_mask.contains(place);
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
    ui.add_space(4.0);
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
        let round = CornerRadius::same(13);
        painter.rect_filled(rect, round, fill);
        painter.rect_stroke(rect, round, Stroke::new(1.0, line), StrokeKind::Inside);
        painter.circle_filled(pos2(rect.left() + 13.0, rect.center().y), 4.5, color);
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
    fn everything_is_shown_until_a_rarity_is_asked_for() {
        let mut asked = BTreeSet::new();
        assert!(wanted(&asked, Some(0)) && wanted(&asked, Some(2)) && wanted(&asked, None));

        asked.insert(2);
        assert!(wanted(&asked, Some(2)));
        assert!(!wanted(&asked, Some(1)));
        assert!(!wanted(&asked, None), "what has no rarity is not of the rarity asked for");

        asked.insert(1);
        assert!(wanted(&asked, Some(1)) && wanted(&asked, Some(2)) && !wanted(&asked, Some(0)), "several can be asked for");
    }

    #[test]
    fn a_rarity_has_the_colour_the_game_gives_it() {
        let rarities = rarities();
        assert_eq!(color(&rarities, Some(1)), Some(Color32::from_rgb(0x88, 0x47, 0xff)));
        assert_eq!(color(&rarities, None), None);
        assert_eq!(color(&rarities, Some(9)), None, "a place that is not in the list");
    }

    #[test]
    fn rarity_bitmask_handles_low_and_overflow_indices_in_order() {
        let a: RarityMask = [3, 0, 63, 70, 64, 70].into_iter().collect();
        let b: RarityMask = [1, 63, 65].into_iter().collect();
        assert_eq!(a.iter().collect::<Vec<_>>(), [0, 3, 63, 64, 70]);
        assert_eq!(a.union(&b).iter().collect::<Vec<_>>(), [0, 1, 3, 63, 64, 65, 70]);
        assert!(wanted_mask(&RarityMask::default(), None));
        assert!(wanted_mask(&a, Some(0)) && wanted_mask(&a, Some(70)));
        assert!(!wanted_mask(&a, Some(1)) && !wanted_mask(&a, None));
    }
}
