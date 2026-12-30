use std::collections::HashMap;

use dme_core::catalog::{Catalog, Hero, Slot};
use dme_core::heroes::Attribute;
use dme_core::loadout::Loadout;
use eframe::egui::{self, Color32, Ui, vec2};

use super::loadout::{Row, gaps_note, set_gaps_note};
use super::tiles::{self, Detail, Look, Tile};
use super::{CatalogStamp, Open, dim, fits, hash_picks, rarity, title_bar, widgets};
use crate::pictures::Pictures;

use crate::theme;

const LOOK: Look = Look { picture: vec2(154.0, 97.0), name_lines: 1, note: false, name_over: true };
const COMPACT: Look = Look { picture: vec2(116.0, 72.0), ..LOOK };
const FOUND_LOOK: Look = Look { picture: vec2(150.0, 100.0), name_lines: 2, note: true, name_over: false };

const LETTERS_FOR_ITEMS: usize = 3;
const MOST_FOUND: usize = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub attribute: Option<Attribute>,
    pub picked: bool,
}

impl Filter {
    fn shows_count(&self, hero: &Hero, pick_count: usize) -> bool {
        self.attribute.is_none_or(|attribute| hero.attribute == Some(attribute)) && (!self.picked || pick_count > 0)
    }

    fn chips(&mut self, ui: &mut Ui, count: usize, any_picks: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 5.0);
            if hero_filter(ui, &tr!(AllCount, count), None, *self == Self::default()) {
                *self = Self::default();
            }
            for attribute in Attribute::ALL {
                let on = self.attribute == Some(attribute);
                if hero_filter(ui, crate::lang::words::attribute(attribute), Some(color_of(attribute)), on) {
                    self.attribute = (!on).then_some(attribute);
                }
            }
            if (any_picks || self.picked) && hero_filter(ui, tr!(WithPicks), Some(theme::accent()), self.picked) {
                self.picked = !self.picked;
            }
        });
        ui.add_space(4.0);
    }
}

fn hero_filter(ui: &mut Ui, label: &str, mark: Option<Color32>, selected: bool) -> bool {
    let text = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), theme::text());
    let pad = if mark.is_some() { 38.0 } else { 22.0 };
    let (rect, button) = ui.allocate_exact_size(vec2(text.size().x + pad, 32.0), egui::Sense::click());
    button.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label));
    let painter = ui.painter();
    if selected || button.hovered() {
        painter.rect_filled(rect, 6, if selected { theme::card() } else { theme::card_hover() });
    }
    if selected {
        let line = rect.center_bottom() - vec2(0.0, 1.0);
        painter.rect_filled(egui::Rect::from_center_size(line, vec2(rect.width() - 14.0, 2.0)), 1, mark.unwrap_or_else(theme::accent));
    }
    if let Some(ink) = mark {
        tiles::facet(painter, rect.left_center() + vec2(14.0, 0.0), 6.0, ink);
    }
    let ink = if selected || button.hovered() { theme::text() } else { theme::text_dim() };
    let origin = rect.right_center() - vec2(text.size().x + 11.0, text.size().y / 2.0);
    painter.galley_with_override_text_color(origin, text, ink);
    theme::focus_ring(ui, &button, rect);
    button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn color_of(attribute: Attribute) -> Color32 {
    match attribute {
        Attribute::Strength => Color32::from_rgb(0xe2, 0x4f, 0x3d),
        Attribute::Agility => Color32::from_rgb(0x4f, 0xc8, 0x5c),
        Attribute::Intelligence => Color32::from_rgb(0x4a, 0xa3, 0xe8),
        Attribute::Universal => Color32::from_rgb(0xb5, 0x86, 0xe8),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub hero: Option<String>,
    pub row: Row,
    pub name: String,
    pub picture: Option<String>,
    pub rarity: Option<usize>,
    pub place: String,
    pub warning: Option<String>,
}

#[derive(Default)]
pub struct Found {
    filter: Filter,
    wanted: String,
    hits_catalog: CatalogStamp,
    hits: Vec<Hit>,
    more: bool,
    counts_catalog: CatalogStamp,
    counts_loadout: u64,
    pick_counts: Vec<usize>,
    heroes_catalog: CatalogStamp,
    heroes_search: String,
    heroes_filter: Filter,
    heroes_loadout: u64,
    hero_indices: Vec<usize>,
    any_named: bool,
}

impl Found {
    fn look_for(&mut self, catalog: &Catalog, wanted: &str) {
        let stamp = CatalogStamp::of(catalog);
        if self.hits_catalog == stamp && self.wanted == wanted {
            return;
        }
        self.hits_catalog = stamp;
        self.wanted = wanted.to_string();
        (self.hits, self.more) = match wanted.chars().count() >= LETTERS_FOR_ITEMS {
            true => hits(catalog, wanted, MOST_FOUND),
            false => (Vec::new(), false),
        };
    }

    fn sync_pick_counts(&mut self, catalog: &Catalog, loadout: &Loadout) -> u64 {
        let stamp = CatalogStamp::of(catalog);
        let loadout_hash = hash_picks(loadout.picks());
        if self.counts_catalog == stamp && self.counts_loadout == loadout_hash {
            return loadout_hash;
        }
        self.counts_catalog = stamp;
        self.counts_loadout = loadout_hash;
        self.pick_counts.clear();
        self.pick_counts.resize(catalog.heroes.len(), 0);
        for pick in loadout.picks() {
            if let Some(hero_id) = pick.hero.as_deref()
                && let Some((true, index)) = catalog.lookup_hero_ref(hero_id)
            {
                self.pick_counts[index] += 1;
            }
        }
        loadout_hash
    }

    fn has_hero_picks(&self) -> bool {
        self.pick_counts.iter().any(|&count| count > 0)
    }

    fn sync_heroes(&mut self, catalog: &Catalog, loadout: &Loadout, raw_search: &str, filter: Filter) {
        let loadout_hash = self.sync_pick_counts(catalog, loadout);
        let stamp = CatalogStamp::of(catalog);
        let trimmed = raw_search.trim();
        let picked_key = if filter.picked { loadout_hash } else { 0 };
        if self.heroes_catalog == stamp && self.heroes_search == trimmed && self.heroes_filter == filter && self.heroes_loadout == picked_key {
            return;
        }
        self.heroes_catalog = stamp;
        self.heroes_search.clear();
        self.heroes_search.push_str(trimmed);
        self.heroes_filter = filter;
        self.heroes_loadout = picked_key;

        let wanted = trimmed.to_lowercase();
        self.look_for(catalog, &wanted);

        self.hero_indices.clear();
        let mut fitting: Vec<(u8, usize)> = catalog
            .heroes
            .iter()
            .enumerate()
            .filter_map(|(index, hero)| Some((hero.fits(&wanted)?, index)))
            .collect();
        self.any_named = !fitting.is_empty();
        fitting.sort_by_key(|(fit, _)| *fit);
        self.hero_indices.extend(
            fitting
                .into_iter()
                .filter(|&(_, index)| filter.shows_count(&catalog.heroes[index], self.pick_counts[index]))
                .map(|(_, index)| index),
        );
    }
}

fn density_picker(ui: &mut Ui, compact: &mut bool) {
    let (room, _) = ui.allocate_exact_size(vec2(76.0, 34.0), egui::Sense::hover());
    ui.painter().rect_filled(room, theme::ROUND, theme::panel());
    ui.painter().rect_stroke(room, theme::ROUND, egui::Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
    for (small, hint) in [(false, tr!(HeroPortraits)), (true, tr!(CompactHeroes))] {
        let center = room.center() + vec2(if small { 18.0 } else { -18.0 }, 0.0);
        let rect = egui::Rect::from_center_size(center, vec2(35.0, 28.0));
        let button = ui.interact(rect, ui.scope_id().with(("grid size", small)), egui::Sense::click());
        let active = small == *compact;
        button.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), active, hint));
        if active || button.hovered() {
            ui.painter().rect_filled(rect, 5, if active { theme::card_picked() } else { theme::card_hover() });
        }
        let ink = if active { theme::accent_text() } else { theme::text_dim() };
        let cells = if small { 3 } else { 2 };
        let step = 18.0 / cells as f32;
        for y in 0..cells {
            for x in 0..cells {
                let offset = vec2(x as f32 * step - 8.0, y as f32 * step - 8.0);
                ui.painter().rect_filled(egui::Rect::from_min_size(center + offset, egui::Vec2::splat(step - 2.0)), 1, ink);
            }
        }
        theme::focus_ring(ui, &button, rect);
        if button.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            *compact = small;
        }
    }
}

pub fn show(ui: &mut Ui, catalog: &Catalog, loadout: &Loadout, pictures: &mut Pictures, search: &mut String, found: &mut Found, compact: &mut bool) -> Option<Open> {
    title_bar(ui, tr!(PickAHero), None, Some((search, tr!(FindHint))), |ui| density_picker(ui, compact));
    let look = if *compact { COMPACT } else { LOOK };
    found.sync_pick_counts(catalog, loadout);
    let any_picks = found.has_hero_picks();
    found.filter.chips(ui, catalog.heroes.len(), any_picks);

    found.sync_heroes(catalog, loadout, search, found.filter);
    if found.hero_indices.is_empty() && found.hits.is_empty() {
        let few = found.wanted.chars().count() < LETTERS_FOR_ITEMS;
        ui.add_space((ui.available_height() * 0.23).max(0.0));
        ui.vertical_centered(|ui| {
            ui.label(theme::title(match (found.any_named, few) {
                (true, _) => tr!(NoHeroOfKind),
                (false, true) => tr!(NoHeroTypeMore),
                (false, false) => tr!(NothingHasThat),
            }, 17.0));
            ui.add_space(6.0);
            if ui.button(tr!(ResetHeroSearch)).clicked() {
                found.filter = Filter::default();
                search.clear();
                ui.memory_mut(|m| m.request_focus(super::search_id()));
            }
        });
        return None;
    }
    let open_hero = |hero: &Hero| Open { hero: Some(hero.id.clone()), row: Row::Sets, search: String::new() };
    let open_hit = |hit: &Hit| Open { hero: hit.hero.clone(), row: hit.row.clone(), search: hit.name.clone() };
    let mut clicked = None;
    if !found.wanted.is_empty() && widgets::enter_pressed(ui) {
        clicked = found.hero_indices.first().map(|&idx| open_hero(&catalog.heroes[idx])).or_else(|| found.hits.first().map(open_hit));
    }

    let hero_tile = |ui: &mut Ui, index: usize, look: Look, pictures: &mut Pictures| {
        let hero_idx = found.hero_indices[index];
        let hero = &catalog.heroes[hero_idx];
        let picks = picks_note(found.pick_counts[hero_idx]);
        let tile = Tile {
            picture: hero.picture.as_deref(),
            name: &hero.name,
            note: None,
            badge: picks.as_deref(),
            band: None,
            picked: picks.is_some(),
            faint: false,
            mark: hero.attribute.map(color_of),
        };
        tiles::tile(ui, pictures, look, &tile).clicked().then(|| open_hero(hero))
    };
    if found.hits.is_empty() {
        tiles::grid(ui, ("heroes", *compact), found.hero_indices.len(), look, |ui, index, look| clicked = hero_tile(ui, index, look, pictures).or(clicked.take()));
        return clicked;
    }

    if !found.hero_indices.is_empty() {
        heading(ui, tr!(HeroesHeading));
        let max_h = (ui.available_height() * 0.35).max(look.size().y + 8.0);
        egui::ScrollArea::vertical().id_salt("found heroes").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            tiles::flow(ui, found.hero_indices.len(), look, |ui, index, look| clicked = hero_tile(ui, index, look, pictures).or(clicked.take()));
        });
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(crate::theme::title(tr!(ItemsAndSets), 16.0));
        if found.more {
            ui.label(dim(tr!(FirstFound, count = MOST_FOUND)).small());
        }
    });
    ui.add_space(2.0);
    tiles::grid(ui, "found hits", found.hits.len(), FOUND_LOOK, |ui, index, look| {
        let hit = &found.hits[index];
        let tile = Tile {
            picture: hit.picture.as_deref(),
            name: &hit.name,
            note: Some(&hit.place),
            badge: None,
            band: rarity::color(&catalog.rarities, hit.rarity),
            picked: false,
            faint: false,
            mark: None,
        };
        let response = tiles::tile_with(ui, pictures, look, &tile, hit.warning.is_some(), || Detail {
            rarity: rarity::named(&catalog.rarities, hit.rarity),
            looks: Vec::new(),
            facts: vec![hit.place.clone()],
            warning: hit.warning.clone(),
        });
        if response.clicked() {
            clicked = Some(open_hit(hit));
        }
    });
    clicked
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(crate::theme::title(text, 16.0));
    ui.add_space(2.0);
}

fn hits(catalog: &Catalog, wanted: &str, most: usize) -> (Vec<Hit>, bool) {
    let mut hits = Vec::with_capacity(most.saturating_add(1).min(256));
    let in_slots = |hero: Option<&Hero>, slots: &[Slot], hits: &mut Vec<Hit>| {
        if hits.len() > most {
            return;
        }
        let owner = hero.map_or(tr!(WorldOwner), |hero| hero.name.as_str());
        for slot in slots {
            let slot_fits = hero.is_none() && world_slot_fits(slot, wanted);
            for entry in slot.items.iter().filter(|entry| slot_fits || fits_either(&catalog.english, &entry.id, &entry.name, wanted)) {
                hits.push(Hit {
                    hero: hero.map(|hero| hero.id.clone()),
                    row: Row::Slot(slot.id.clone()),
                    name: entry.name.clone(),
                    picture: entry.picture.clone(),
                    rarity: entry.rarity,
                    place: tr!(FoundAt, owner, slot = slot.name),
                    warning: gaps_note(&entry.gaps),
                });
                if hits.len() > most {
                    return;
                }
            }
        }
    };
    in_slots(None, &catalog.world, &mut hits);
    for hero in &catalog.heroes {
        if hits.len() > most {
            break;
        }
        for set in hero.sets.iter().filter(|set| fits_either(&catalog.english, &set.key, &set.name, wanted)) {
            hits.push(Hit {
                hero: Some(hero.id.clone()),
                row: Row::Sets,
                name: set.name.clone(),
                picture: set.picture.clone(),
                rarity: set.rarity,
                place: tr!(FoundSet, hero = hero.name),
                warning: set_gaps_note(set, &hero.slots),
            });
            if hits.len() > most {
                break;
            }
        }
        in_slots(Some(hero), &hero.slots, &mut hits);
    }
    let more = hits.len() > most;
    hits.truncate(most);
    (hits, more)
}

fn picks_note(picks: usize) -> Option<String> {
    (picks > 0).then(|| tr!(PickCount, count = picks))
}

fn world_slot_fits(slot: &Slot, wanted: &str) -> bool {
    fits(&slot.name, wanted)
        || (slot.is_for_trails() && fits("walk trail", wanted))
        || (slot.is_for_an_emblem() && fits("emblem", wanted))
}

pub(super) fn fits_either(english: &HashMap<String, String>, key: &str, name: &str, wanted: &str) -> bool {
    fits(name, wanted) || english.get(key).is_some_and(|english| fits(english, wanted))
}

#[cfg(test)]
mod tests {
    use dme_core::apply::Pick;
    use dme_core::catalog::{Entry, Gap, Set};

    use super::*;

    fn hero(name: &str, aliases: &[&str]) -> Hero {
        Hero { id: name.to_lowercase(), name: name.to_string(), aliases: aliases.iter().map(|alias| alias.to_string()).collect(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() }
    }

    fn slot(id: &str, items: &[&str]) -> Slot {
        let entry = |name: &&str| Entry { id: name.to_lowercase(), name: name.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona: None, gaps: Vec::new() };
        Slot { id: id.to_lowercase(), name: id.to_string(), default: entry(&"Default"), items: items.iter().map(entry).collect(), effects: Default::default(), shared_with: Vec::new() }
    }

    #[test]
    fn typing_finds_heroes_by_any_of_their_names_the_best_fit_first() {
        let heroes = vec![hero("Anti-Mage", &["am"]), hero("Phantom Assassin", &["pa"]), hero("Shadow Shaman", &["ss"]), hero("Windranger", &["wr"])];
        let catalog = Catalog { heroes, ..Catalog::default() };
        let names = |typed: &str| -> Vec<&str> {
            let mut found = Found::default();
            found.sync_heroes(&catalog, &Loadout::default(), typed, Filter::default());
            found.hero_indices.iter().map(|&index| catalog.heroes[index].name.as_str()).collect()
        };

        assert_eq!(names(""), ["Anti-Mage", "Phantom Assassin", "Shadow Shaman", "Windranger"]);
        assert_eq!(names("am"), ["Anti-Mage", "Shadow Shaman"]);
        assert_eq!(names("ss"), ["Shadow Shaman", "Phantom Assassin"]);
        assert_eq!(names("wr"), ["Windranger"]);
        assert!(names("zeus").is_empty());
    }

    #[test]
    fn typing_finds_items_and_sets_wherever_they_are() {
        let mut axe = hero("Axe", &[]);
        axe.sets = vec![Set { key: "red".to_string(), name: "Red Mist Reaper".to_string(), picture: None, pieces: vec![Pick::hero("axe", "weapon", "1")], rarity: Some(2) }];
        axe.slots = vec![slot("Weapon", &["Red Mist Axe", "Plain Axe"]), slot("Head", &["Mist Helm"])];
        let catalog = Catalog { heroes: vec![axe, hero("Lina", &[])], world: vec![slot("Courier", &["Misty the Donkey", "Baby Roshan"])], ..Catalog::default() };
        let told = |wanted: &str, most: usize| {
            let (hits, more) = hits(&catalog, wanted, most);
            (hits.into_iter().map(|hit| format!("{} ({})", hit.name, hit.place)).collect::<Vec<_>>(), more)
        };

        let all = ["Misty the Donkey (World · Courier)", "Red Mist Reaper (Axe · Set)", "Red Mist Axe (Axe · Weapon)", "Mist Helm (Axe · Head)"];
        assert_eq!(told("mist", 10), (all.map(str::to_string).to_vec(), false));
        assert_eq!(told("mist", 2), (all[..2].iter().map(|hit| hit.to_string()).collect(), true), "no more than asked for, and said so");
        assert_eq!(told("roshan", 10).0, ["Baby Roshan (World · Courier)"]);
        assert!(told("zzz", 10).0.is_empty());

        let (hits, _) = hits(&catalog, "mist", 10);
        assert_eq!((hits[1].hero.as_deref(), &hits[1].row), (Some("axe"), &Row::Sets));
        assert_eq!((hits[2].hero.as_deref(), &hits[2].row), (Some("axe"), &Row::Slot("weapon".to_string())));
        assert_eq!((hits[0].hero.as_deref(), &hits[0].row), (None, &Row::Slot("courier".to_string())));

        let mut found = Found::default();
        found.look_for(&catalog, "mi");
        assert!(found.hits.is_empty(), "two letters fit too much");
        found.look_for(&catalog, "mist");
        assert_eq!(found.hits.len(), 4);
    }

    #[test]
    fn what_is_found_says_what_may_not_show_of_it() {
        let mut axe = hero("Axe", &[]);
        axe.slots = vec![slot("Weapon", &["Old Axe", "New Axe"])];
        axe.slots[0].items[0].gaps = vec![Gap::Files];
        axe.sets = vec![Set { key: "old".to_string(), name: "Old Axe Set".to_string(), picture: None, pieces: vec![Pick::hero("axe", "weapon", "old axe")], rarity: None }];
        let catalog = Catalog { heroes: vec![axe], ..Catalog::default() };

        let (hits, _) = hits(&catalog, "axe", 10);
        let warned: Vec<(&str, bool)> = hits.iter().map(|hit| (hit.name.as_str(), hit.warning.is_some())).collect();
        assert_eq!(warned, [("Old Axe Set", true), ("Old Axe", true), ("New Axe", false)]);
        assert!(hits[0].warning.as_deref().unwrap().starts_with("Old Axe: Dota no longer has"), "a set names the piece");
    }

    #[test]
    fn the_grid_shows_the_heroes_of_the_kind_that_was_chosen() {
        let mut axe = hero("Axe", &[]);
        axe.attribute = Some(Attribute::Strength);
        let mut lina = hero("Lina", &[]);
        lina.attribute = Some(Attribute::Intelligence);
        let unknown = hero("New", &[]);
        let shown = |filter: Filter| [(&axe, 0), (&lina, 1), (&unknown, 0)].map(|(hero, picks)| filter.shows_count(hero, picks));

        assert_eq!(shown(Filter::default()), [true, true, true]);
        assert_eq!(shown(Filter { attribute: Some(Attribute::Strength), picked: false }), [true, false, false]);
        assert_eq!(shown(Filter { attribute: None, picked: true }), [false, true, false]);
        assert_eq!(shown(Filter { attribute: Some(Attribute::Strength), picked: true }), [false, false, false]);
    }

    #[test]
    fn heroes_with_picks_say_how_many() {
        assert_eq!(picks_note(0), None);
        assert_eq!(picks_note(1).as_deref(), Some("1 pick"));
        assert_eq!(picks_note(5).as_deref(), Some("5 picks"));
    }

    #[test]
    fn found_caches_hero_indices_and_pick_counts_across_frames() {
        let mut axe = hero("Axe", &[]);
        axe.attribute = Some(Attribute::Strength);
        let mut lina = hero("Lina", &[]);
        lina.attribute = Some(Attribute::Intelligence);
        let mut catalog = Catalog { heroes: vec![axe, lina], ..Catalog::default() };
        catalog.rebuild_indexes();

        let mut loadout = Loadout::from_picks([Pick::hero("lina", "head", "1"), Pick::hero("lina", "weapon", "2")]);
        let mut state = Found::default();
        state.sync_heroes(&catalog, &loadout, "", Filter::default());
        assert_eq!(state.hero_indices, [0, 1]);
        assert_eq!(state.pick_counts, [0, 2]);

        state.sync_heroes(&catalog, &loadout, "", Filter { attribute: None, picked: true });
        assert_eq!(state.hero_indices, [1]);

        loadout.set(Pick::hero("axe", "weapon", "3"));
        state.sync_heroes(&catalog, &loadout, "", Filter { attribute: None, picked: true });
        assert_eq!(state.pick_counts, [1, 2]);
        assert_eq!(state.hero_indices, [0, 1]);
    }

    #[test]
    fn hits_stops_collecting_early_at_the_cap_across_world_sets_and_hero_slots() {
        let world_names: Vec<String> = (0..40).map(|i| format!("The Courier {i}")).collect();
        let world_refs: Vec<&str> = world_names.iter().map(String::as_str).collect();
        let mut axe = hero("Axe", &[]);
        axe.sets = (0..40)
            .map(|i| Set { key: format!("s{i}"), name: format!("The Set {i}"), picture: None, pieces: Vec::new(), rarity: None })
            .collect();
        let weapon_names: Vec<String> = (0..40).map(|i| format!("The Blade {i}")).collect();
        let weapon_refs: Vec<&str> = weapon_names.iter().map(String::as_str).collect();
        axe.slots = vec![slot("Weapon", &weapon_refs)];
        let catalog = Catalog { heroes: vec![axe], world: vec![slot("Courier", &world_refs)], ..Catalog::default() };

        let (capped, more) = hits(&catalog, "the", 5);
        assert!(more);
        assert_eq!(capped.len(), 5);
        assert_eq!(capped[0].name, "The Courier 0");
        assert_eq!(capped[4].name, "The Courier 4");

        let (zero, more_zero) = hits(&catalog, "the", 0);
        assert!(more_zero);
        assert!(zero.is_empty());

        let (cross_boundary, more_cross) = hits(&catalog, "the", 42);
        assert!(more_cross);
        assert_eq!(cross_boundary.len(), 42);
        assert_eq!(cross_boundary[39].name, "The Courier 39");
        assert_eq!(cross_boundary[40].name, "The Set 0");
        assert_eq!(cross_boundary[41].name, "The Set 1");
    }

    #[test]
    fn changing_density_preserves_both_filters_and_all_shows_every_hero_again() {
        use super::super::tests::{click, page_frame};
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, false);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(720.0, 200.0));
        let mut filter = Filter { attribute: Some(Attribute::Strength), picked: true };
        let mut compact = false;
        let mut draw = |events| {
            page_frame(&ctx, screen, events, |ui| {
                density_picker(ui, &mut compact);
                filter.chips(ui, 12, true);
            });
            (compact, filter)
        };
        let initial = draw(Vec::new());
        for events in click(egui::pos2(56.0, 17.0)) {
            draw(events);
        }
        assert_eq!(draw(Vec::new()), (true, initial.1));
        for events in click(egui::pos2(25.0, 51.0)) {
            draw(events);
        }
        assert_eq!(draw(Vec::new()), (true, Filter::default()));
        for events in click(egui::pos2(20.0, 17.0)) {
            draw(events);
        }
        assert_eq!(draw(Vec::new()), (false, Filter::default()));
    }

    #[test]
    fn enter_opens_the_first_that_fits_but_not_behind_a_sheet_or_a_popup() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, false);
        let mut axe = hero("Axe", &[]);
        axe.slots = vec![slot("Weapon", &["Red Mist Reaper"])];
        let mut catalog = Catalog { heroes: vec![axe, hero("Lina", &[])], ..Catalog::default() };
        catalog.rebuild_indexes();
        let (loadout, mut pictures, mut state, mut compact) = (Loadout::default(), Pictures::new(&ctx), Found::default(), false);
        let mut enter = |typed: &str, sheet: bool, popup: bool| {
            let (mut search, mut opened) = (typed.to_string(), None);
            for events in [Vec::new(), vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]] {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1172.0, 820.0));
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    if popup {
                        egui::Popup::open_id(ui.ctx(), egui::Id::unique("a popup"));
                    }
                    egui::CentralPanel::default().show(ui, |ui| opened = show(ui, &catalog, &loadout, &mut pictures, &mut search, &mut state, &mut compact));
                    if sheet {
                        egui::Modal::new(egui::Id::unique("a sheet")).show(ui.ctx(), |ui| ui.label("sheet"));
                    }
                });
                out.textures_delta.clear();
            }
            opened.map(|open| (open.hero.unwrap(), open.row))
        };
        for (typed, opens) in [("axe", ("axe".to_string(), Row::Sets)), ("reaper", ("axe".to_string(), Row::Slot("weapon".to_string())))] {
            assert_eq!(enter(typed, false, false), Some(opens.clone()), "{typed}");
            assert_eq!(enter(typed, true, false), None, "{typed} behind a sheet");
            assert_eq!(enter(typed, false, true), None, "{typed} behind a popup");
            assert_eq!(enter(typed, false, false), Some(opens), "{typed} with both closed again");
        }
        assert_eq!(enter("", false, false), None, "nothing is typed");
    }

    #[test]
    fn with_picks_chip_ignores_world_only_picks() {
        let mut catalog = Catalog { heroes: vec![hero("Axe", &[]), hero("Lina", &[])], ..Catalog::default() };
        catalog.rebuild_indexes();
        let mut loadout = Loadout::from_picks([Pick::world("courier", "9")]);
        let mut state = Found::default();
        state.sync_pick_counts(&catalog, &loadout);
        assert!(!state.has_hero_picks(), "world-only picks must not activate the hero With picks chip");

        loadout.set(Pick::hero("axe", "weapon", "1"));
        state.sync_pick_counts(&catalog, &loadout);
        assert!(state.has_hero_picks());
    }

    #[test]
    fn global_search_matches_world_slot_names_for_trails_and_emblems() {
        let ru_trail_slot = Slot { name: "След при ходьбе".to_string(), ..slot(dme_core::trails::SLOT, &["Ethereal Flame", "Sunfire"]) };
        let emblem_slot = slot(dme_core::effects::EMBLEM_SLOT, &["Sunken Relic"]);
        let catalog = Catalog { world: vec![ru_trail_slot, emblem_slot], ..Catalog::default() };

        assert_eq!(hits(&catalog, "след", 10).0.len(), 2);
        assert_eq!(hits(&catalog, "trail", 10).0.len(), 2);
        assert_eq!(hits(&catalog, "walk", 10).0.len(), 2);
        assert_eq!(hits(&catalog, "ethereal", 10).0.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Ethereal Flame"]);
        assert_eq!(hits(&catalog, "emblem", 10).0.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Sunken Relic"]);
    }
}
