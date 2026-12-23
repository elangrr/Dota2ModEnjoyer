use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::apply::{self, Pick};
use crate::effects;
use crate::engine::ITEMS_GAME;
use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::heroes::HeroFiles;
use crate::items::{self, AttachedEffect, Item, ItemSet, ItemsGame, Style};
use crate::kv;
use crate::map_effect;
use crate::names::Names;
use crate::pictures;
use crate::resource::{self, Wholeness};
use crate::trails;
use crate::trees;
use crate::vpk::{Archive, OpenFiles};

use super::{
    Catalog, Effect, Effects, Entry, Gap, Group, Hero, NAME_FILES, NO_COLOR, PERSONA_SELECTOR, Rarity, Set, Sharer, Slot, StyleEntry, Words,
    names_file,
};

const COURIER: &str = "courier";
const DEAD_REMAP_PREFIX: &str = "particles/reftononexistentsystem/";
const NO_PICTURE: &str = "econ/testitem_slot_empty";
const NORMAL_MAP_PICTURE: &str = "econ/terrain/default_terrain";
const EVENT_PASS: &[u8] = b"compendium";
const EVENT_KEEPSAKES: [&str; 4] = ["emblem", "treasure_chest", "key", "bundle"];

fn read_language_names(archive: &Archive, open: &OpenFiles, language: &str) -> Names {
    let mut names = Names::default();
    for file in NAME_FILES {
        if let Ok(Some(bytes)) = archive.read_keeping_open(&names_file(file, language), open) {
            names.parse_into(&bytes);
        }
    }
    names
}

pub fn read_names(archive: &Archive, language: &str) -> Names {
    let open = OpenFiles::default();
    let mut names = read_language_names(archive, &open, language);
    if language != "english" {
        names.extend(read_language_names(archive, &open, "english"));
    }
    names
}

fn lookup_name<'a>(names: &'a Names, english: Option<&'a Names>, token: &str) -> Option<&'a str> {
    names.get(token).or_else(|| english.and_then(|en| en.get(token)))
}

pub(super) fn load_in(archive: &Archive, language: &str, words: &dyn Words) -> Result<Catalog> {
    let bytes = archive
        .read(ITEMS_GAME)?
        .ok_or_else(|| Error::format("the game's archive", format!("{ITEMS_GAME} is missing")))?;
    let (game, names, english, hero_files) = std::thread::scope(|scope| -> Result<_> {
        let lang_handle = scope.spawn(|| {
            let open = OpenFiles::default();
            let names = read_language_names(archive, &open, language);
            let english = (language != "english").then(|| read_language_names(archive, &open, "english"));
            (names, english)
        });
        let hero_files_handle = scope.spawn(|| HeroFiles::read(archive));
        let game = ItemsGame::parse(&bytes)?;
        let (names, english) = lang_handle
            .join()
            .map_err(|_| Error::format("the game's names", "reading localization files stopped unexpectedly"))?;
        let hero_files = hero_files_handle
            .join()
            .map_err(|_| Error::format("the heroes' files", "reading hero files stopped unexpectedly"))?;
        Ok((game, names, english, hero_files))
    })?;
    Ok(build_with_hero_files(&game, &names, english.as_ref(), archive, words, hero_files))
}

pub(super) fn build_in(game: &ItemsGame<'_>, names: &Names, english: Option<&Names>, archive: &Archive, words: &dyn Words) -> Catalog {
    build_with_hero_files(game, names, english, archive, words, HeroFiles::read(archive))
}

fn build_with_hero_files(
    game: &ItemsGame<'_>,
    names: &Names,
    english: Option<&Names>,
    archive: &Archive,
    words: &dyn Words,
    hero_files: HeroFiles,
) -> Catalog {
    let rarities: Vec<Rarity> = game
        .rarities()
        .iter()
        .map(|rarity| Rarity {
            id: rarity.id.to_ascii_lowercase(),
            name: match rarity.name_token.and_then(|token| lookup_name(names, english, token)) {
                Some(name) => plain(name).to_string(),
                None => title(rarity.id),
            },
            color: rarity.color.unwrap_or(NO_COLOR),
        })
        .collect();
    let mut rarity_places: FxHashMap<String, usize> = FxHashMap::with_capacity_and_hasher(rarities.len(), FxBuildHasher);
    for (place, rarity) in rarities.iter().enumerate() {
        rarity_places.insert(rarity.id.clone(), place);
    }

    let named = |effect: &AttachedEffect<'_>| {
        let name = lookup_name(names, english, &format!("Attrib_Particle{}", effect.id))?;
        let shown = archive_contains_compiled(archive, effect.system);
        let colorable = trails::is_colorable_attached_effect(effect);
        let default_color = colorable.then(|| trails::default_color_for_attached(effect));
        shown.then(|| Effect {
            id: effect.id,
            name: plain(name).to_string(),
            for_couriers: effect.is_for_couriers(),
            colorable,
            default_color,
        })
    };
    let mut courier_effects: Vec<Effect> = game.attached_effects().iter().filter_map(named).collect();
    courier_effects.sort_by_cached_key(|effect| (effect.name.to_lowercase(), effect.id));
    let mut hero_effects = courier_effects.clone();
    hero_effects.sort_by_key(|effect| effect.for_couriers);
    let for_couriers = Effects::from(courier_effects);
    let for_heroes = Effects::from(hero_effects);

    let hero_ids = game.heroes();
    let events: Vec<&Item<'_>> = game.items().iter().filter(|item| effects::is_pack(game, item)).collect();

    let roots = collect_wholeness_roots(game, &hero_files, &hero_ids, &events, archive);
    let wholeness = Wholeness::new(archive);
    let flags = wholeness.check_batch_with_skins(&roots);
    let mut wholeness_map: FxHashMap<(String, Option<u32>), bool> = FxHashMap::with_capacity_and_hasher(roots.len(), FxBuildHasher);
    for (root, ok) in roots.into_iter().zip(flags) {
        wholeness_map.insert(root, ok);
    }
    let (lost_files, moved_files) = (wholeness.gone(), wholeness.stand_ins());
    drop(wholeness);

    let reader = Reader {
        game,
        names,
        english,
        words,
        archive,
        rarity_places,
        hero_files,
        for_heroes,
        for_couriers,
        wholeness_map,
    };

    struct BuiltHero {
        idx: usize,
        hero: Hero,
        english: Vec<(String, String)>,
    }
    let built_heroes: Vec<BuiltHero> = if hero_ids.len() < 8 {
        hero_ids
            .iter()
            .enumerate()
            .map(|(idx, &hero_id)| {
                let mut english = Vec::new();
                let hero = reader.hero(hero_id, &mut english);
                BuiltHero { idx, hero, english }
            })
            .collect()
    } else {
        let workers = std::thread::available_parallelism()
            .map_or(6, |n| n.get())
            .clamp(2, 8)
            .min(hero_ids.len());
        let next = AtomicUsize::new(0);
        let reader_ref = &reader;
        let hero_ids_ref = &hero_ids;
        let slots: Vec<Option<BuiltHero>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                let next_ref = &next;
                handles.push(scope.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        let Some(&hero_id) = hero_ids_ref.get(idx) else { break };
                        let mut english = Vec::new();
                        let hero = reader_ref.hero(hero_id, &mut english);
                        out.push(BuiltHero { idx, hero, english });
                    }
                    out
                }));
            }
            let mut slots: Vec<Option<BuiltHero>> = (0..hero_ids.len()).map(|_| None).collect();
            for handle in handles {
                if let Ok(part) = handle.join() {
                    for built in part {
                        let idx = built.idx;
                        slots[idx] = Some(built);
                    }
                }
            }
            slots
        });
        let mut indexed = Vec::with_capacity(hero_ids.len());
        for (idx, slot) in slots.into_iter().enumerate() {
            if let Some(built) = slot {
                indexed.push(built);
            } else {
                let mut english = Vec::new();
                let hero = reader.hero(hero_ids[idx], &mut english);
                indexed.push(BuiltHero { idx, hero, english });
            }
        }
        indexed
    };

    let mut english_found: HashMap<String, String> = HashMap::new();
    let mut all_built = Vec::with_capacity(built_heroes.len());
    for BuiltHero { hero, english, .. } in built_heroes {
        all_built.push(hero);
        for (k, v) in english {
            english_found.insert(k, v);
        }
    }

    let (mut heroes, mut plain_heroes): (Vec<Hero>, Vec<Hero>) = all_built
        .into_iter()
        .partition(|hero| !hero.slots.is_empty() || !hero.sets.is_empty());
    heroes.sort_by_cached_key(|hero| hero.name.to_lowercase());
    plain_heroes.sort_by_cached_key(|hero| hero.name.to_lowercase());
    let mut every_hero: Vec<(String, String)> = heroes
        .iter()
        .chain(&plain_heroes)
        .map(|hero| (hero.id.clone(), hero.name.clone()))
        .collect();
    every_hero.sort_by_cached_key(|(_, name)| name.to_lowercase());

    let mut world_english = Vec::new();
    let mut world: Vec<Slot> = Vec::new();
    world.extend(reader.trails_slot(&mut world_english));
    world.extend(reader.emblem_slot(&mut world_english));
    world.extend(
        game.world_slots()
            .iter()
            .filter_map(|slot| reader.slot(None, slot, &mut world_english)),
    );
    let pictures = reader.event_pictures(&events);
    world.extend(effects::KINDS.iter().filter_map(|kind| reader.event_slot(kind, &events, &pictures, &mut world_english)));
    world.extend(reader.trees_slot());
    world.extend(reader.map_slot(&mut world_english));
    for slot in ["heroic_statue", "multikill_banner"] {
        if game.default_item(None, slot).is_none() {
            world.extend(reader.preview(None, slot, &game.items_for(None, slot), &mut world_english));
        }
    }
    for (k, v) in world_english {
        english_found.insert(k, v);
    }

    let mut catalog = Catalog {
        heroes,
        every_hero,
        plain_heroes,
        world,
        rarities,
        hero_effects: Arc::clone(reader.for_heroes.as_arc()),
        lost_files,
        moved_files,
        english: english_found,
        hero_index: HashMap::new(),
        all_hero_order: Vec::new(),
    };
    catalog.rebuild_indexes();
    catalog
}

fn collect_wholeness_roots(
    game: &ItemsGame<'_>,
    hero_files: &HeroFiles,
    hero_ids: &[&str],
    events: &[&Item<'_>],
    archive: &Archive,
) -> Vec<(String, Option<u32>)> {
    let mut seen: FxHashSet<(String, Option<u32>)> = FxHashSet::with_capacity_and_hasher(4096, FxBuildHasher);
    let mut roots: Vec<(String, Option<u32>)> = Vec::with_capacity(4096);

    let mut push_target = |target: (String, Option<u32>)| {
        if seen.insert(target.clone()) {
            roots.push(target);
        }
    };

    for &hero in hero_ids {
        for (slot, _) in game.hero_slots(hero) {
            if !hero_files.has_slot(hero, slot) {
                continue;
            }
            for item in game.items_for(Some(hero), slot) {
                if !item_has_model(archive, item, slot) {
                    continue;
                }
                if let Some(visuals) = item.visuals() {
                    let blocks: Vec<kv::Pair<'_>> = visuals.pairs().collect();
                    for target in whole_targets_for(item, &blocks, archive) {
                        push_target(target);
                    }
                }
            }
        }
        for known in hero_files.ability_slots(hero) {
            let Some(effects) = items::effects_slot(known.slot) else { continue };
            for item in game.items_for(Some(hero), known.slot) {
                let blocks = effects_blocks_for_wholeness(item, effects.number);
                for target in whole_targets_for(item, &blocks, archive) {
                    push_target(target);
                }
            }
        }
    }

    for &slot in game.world_slots() {
        if game.default_item(None, slot).is_none() && !items::supplementary(None, slot) {
            continue;
        }
        for item in game.items_for(None, slot) {
            if !item_has_model(archive, item, slot) {
                continue;
            }
            if let Some(visuals) = item.visuals() {
                let blocks: Vec<kv::Pair<'_>> = visuals.pairs().collect();
                for target in whole_targets_for(item, &blocks, archive) {
                    push_target(target);
                }
            }
        }
    }

    for kind in effects::KINDS {
        for event in events {
            for level in effects::variants(event, kind) {
                let has_all = level.blocks.iter().filter_map(file_of).all(|file| archive_contains_compiled(archive, file));
                if has_all {
                    for pair in &level.blocks {
                        if let Some(file) = whole_file_of(pair) {
                            push_target((resource::normal(file), None));
                        }
                    }
                }
            }
        }
    }

    roots
}

fn effects_blocks_for_wholeness<'a>(item: &Item<'a>, number: u32) -> Vec<kv::Pair<'a>> {
    let first = item.first_effects_style(number);
    if item.effects_picked(number, first).is_empty() {
        return Vec::new();
    }
    let styles = item.effects_styles(number);
    if styles.is_empty() || (styles.len() == 1 && styles[0].index == 0) {
        item.effects_picked(number, first)
    } else {
        styles.into_iter().flat_map(|style| item.effects_picked(number, style.index)).collect()
    }
}

struct Reader<'g, 'a> {
    game: &'g ItemsGame<'a>,
    names: &'g Names,
    english: Option<&'g Names>,
    words: &'g dyn Words,
    archive: &'g Archive,
    rarity_places: FxHashMap<String, usize>,
    hero_files: HeroFiles,
    for_heroes: Effects,
    for_couriers: Effects,
    wholeness_map: FxHashMap<(String, Option<u32>), bool>,
}

impl Reader<'_, '_> {
    fn hero(&self, id: &str, english_found: &mut Vec<(String, String)>) -> Hero {
        let worn = self.game.hero_slots(id).into_iter().filter(|(slot, _)| self.hero_files.has_slot(id, slot));
        let mut slots: Vec<Slot> = worn.filter_map(|(slot, _)| self.slot(Some(id), slot, english_found)).collect();
        for slot in items::TAUNTS {
            if self.game.default_item(Some(id), slot).is_none() {
                slots.extend(self.slot(Some(id), slot, english_found));
            }
        }
        slots.extend(
            self.hero_files
                .ability_slots(id)
                .iter()
                .filter_map(|known| self.effects_slot(id, known.slot, known.ability, english_found)),
        );
        slots.sort_by_key(|slot| (list_place(&slot.id), self.hero_files.place(id, &slot.id).unwrap_or(usize::MAX)));
        self.tell_apart(&mut slots);
        let missing = match id {
            "npc_dota_hero_arc_warden" => Some(("19007", "ambient_effects")),
            "npc_dota_hero_pudge" => Some(("36174", "arms_persona_1")),
            _ => None,
        };
        if let Some((key, slot)) = missing
            && let Some(item) = self.game.item(key).filter(|item| item.used_by(id))
            && slots.iter().all(|s| s.entry(key).is_none())
        {
            slots.extend(self.preview(Some(id), slot, &[item], english_found));
        }
        let mut sets: Vec<Set> = self
            .game
            .sets_for(id)
            .into_iter()
            .filter_map(|set| self.set(id, set, english_found))
            .collect();
        sets.sort_by_cached_key(|set| set.name.to_lowercase());
        let name = self.hero_name(id);
        let mut aliases = self.hero_files.aliases(id).to_vec();
        let short = items::hero_short_name(id).replace('_', " ");
        if !short.eq_ignore_ascii_case(&name) && !aliases.iter().any(|alias| alias.eq_ignore_ascii_case(&short)) {
            aliases.push(short);
        }
        if let Some(english) = self.english.and_then(|english| english.get(&format!("{id}:n"))).map(|english| plain(english).to_string())
            && english != name
        {
            aliases.push(english);
        }
        Hero {
            id: id.to_string(),
            name,
            aliases,
            attribute: self.hero_files.attribute(id),
            picture: self.picture(&format!("heroes/{id}")),
            sets,
            slots,
        }
    }

    fn name(&self, token: &str) -> Option<&str> {
        lookup_name(self.names, self.english, token)
    }

    fn hero_name(&self, id: &str) -> String {
        match self.name(&format!("{id}:n")) {
            Some(name) => plain(name).to_string(),
            None => title(items::hero_short_name(id)),
        }
    }

    fn preview(&self, hero: Option<&str>, slot: &str, entries: &[&Item<'_>], english: &mut Vec<(String, String)>) -> Option<Slot> {
        if entries.is_empty() {
            return None;
        }
        let name = self.words.preview(&self.slot_name(hero, slot));
        let items = entries.iter().map(|item| self.plain_entry(item, english)).collect();
        Some(Slot {
            id: format!("preview_{slot}"), default: self.nothing(&name, None), name, items,
            effects: Effects::empty(), shared_with: Vec::new(),
        })
    }

    fn slot(&self, hero: Option<&str>, slot: &str, english_found: &mut Vec<(String, String)>) -> Option<Slot> {
        let Some(default) = self.game.default_item(hero, slot) else {
            if !items::supplementary(hero, slot) {
                return None;
            }
            let mut items = Vec::new();
            for item in self.game.items_for(hero, slot) {
                let blocks = item.supplementary_visuals(slot);
                if blocks.is_empty() || !item_has_model(self.archive, item, slot) {
                    continue;
                }
                if blocks.iter().any(|p| {
                    let Some(block) = p.value.as_block() else { return false };
                    let key = if slot == "pet_effigy" { "asset" } else { "modifier" };
                    block.str(key).and_then(text).is_some_and(|v| {
                        (v.ends_with(".vmdl") || v.ends_with(".vpcf")) && !archive_contains_compiled(self.archive, v)
                    })
                }) {
                    continue;
                }
                let mut entry = self.plain_entry(item, english_found);
                entry.gaps = self.gaps(item, &blocks);
                items.push(entry);
            }
            if items.is_empty() {
                return None;
            }
            items.sort_by_cached_key(|entry| entry.name.to_lowercase());
            let name = self.slot_name(hero, slot);
            return Some(Slot {
                id: slot.to_string(), default: self.nothing(&name, None), name, items,
                effects: Effects::empty(), shared_with: Vec::new(),
            });
        };
        let shares = |other: &&str| {
            hero.is_some_and(|hero| !other.eq_ignore_ascii_case(hero))
                && self.hero_files.has_slot(other, slot)
                && self.game.default_item(Some(other), slot).is_some_and(|theirs| theirs.id == default.id)
        };
        let mut shared_with: Vec<Sharer> = default
            .heroes
            .iter()
            .copied()
            .filter(shares)
            .map(|other| Sharer { id: other.to_ascii_lowercase(), name: self.hero_name(other) })
            .collect();
        shared_with.sort_by_cached_key(|sharer| sharer.name.to_lowercase());
        let mut items: Vec<Entry> = self
            .game
            .items_for(hero, slot)
            .into_iter()
            .filter_map(|item| self.entry(item, slot, english_found))
            .collect();
        if items.is_empty() {
            return None;
        }
        items.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.parse::<u64>().unwrap_or(u64::MAX)));
        let default_picture = self.item_picture(default).or_else(|| match hero {
            Some(hero) if slot.eq_ignore_ascii_case(PERSONA_SELECTOR) => self.picture(&format!("heroes/{hero}")),
            None if slot.eq_ignore_ascii_case("radiant_siege_creeps") || slot.eq_ignore_ascii_case("dire_siege_creeps") => {
                self.picture("spellicons/creep_siege")
            }
            _ => None,
        });
        let default = Entry {
            id: default.id.to_string(),
            name: self.item_name(default, english_found),
            picture: default_picture,
            styles: Vec::new(),
            rarity: None,
            worn_in: None,
            gaps: Vec::new(),
        };
        let effects = match hero {
            Some(_) if slot.eq_ignore_ascii_case(PERSONA_SELECTOR) => Effects::empty(),
            Some(_) => self.for_heroes.clone(),
            None if slot.eq_ignore_ascii_case(COURIER) => self.for_couriers.clone(),
            None => Effects::empty(),
        };
        Some(Slot { id: slot.to_ascii_lowercase(), name: self.slot_name(hero, slot), default, items, effects, shared_with })
    }

    fn event_slot(
        &self,
        kind: &effects::Kind,
        events: &[&Item<'_>],
        pictures: &FxHashMap<String, String>,
        english_found: &mut Vec<(String, String)>,
    ) -> Option<Slot> {
        let picture = kind.item.and_then(|item| self.picture(&format!("items/{}", item.strip_prefix("item_").unwrap_or(item))));
        let picture_of = |event: &Item<'_>| pictures.get(event.id).or(picture.as_ref()).cloned();
        let mut items: Vec<Entry> = events
            .iter()
            .filter_map(|event| self.event_entry(event, kind, picture_of(event), english_found))
            .collect();
        if items.is_empty() {
            return None;
        }
        items.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.parse::<u64>().unwrap_or(u64::MAX)));
        let game_name = kind.item.and_then(|item| self.name(&format!("DOTA_Tooltip_ability_{item}"))).map(plain);
        let name = self.words.event_kind(kind, game_name);
        Some(Slot { id: kind.slot(), name: name.clone(), default: self.nothing(&name, picture), items, effects: Effects::empty(), shared_with: Vec::new() })
    }

    fn nothing(&self, name: &str, picture: Option<String>) -> Entry {
        Entry { id: String::new(), name: name.to_string(), picture, styles: Vec::new(), rarity: None, worn_in: None, gaps: Vec::new() }
    }

    fn plain_entry(&self, item: &Item<'_>, english_found: &mut Vec<(String, String)>) -> Entry {
        Entry {
            id: item.id.to_string(),
            name: self.item_name(item, english_found),
            picture: self.item_picture(item),
            styles: Vec::new(),
            rarity: self.rarity_of(item),
            worn_in: None,
            gaps: Vec::new(),
        }
    }

    fn emblem_slot(&self, english_found: &mut Vec<(String, String)>) -> Option<Slot> {
        let shows = |item: &&Item<'_>| {
            let blocks = effects::emblem_blocks(self.game, item);
            !blocks.is_empty() && blocks.iter().filter_map(file_of).all(|file| archive_contains_compiled(self.archive, file))
        };
        let mut items: Vec<Entry> = self
            .game
            .items()
            .iter()
            .filter(shows)
            .map(|item| self.plain_entry(item, english_found))
            .collect();
        if items.is_empty() {
            return None;
        }
        items.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.parse::<u64>().unwrap_or(u64::MAX)));
        let name = self.general_name(effects::EMBLEM_SLOT).unwrap_or_else(|| title(effects::EMBLEM_SLOT));
        Some(Slot {
            id: effects::EMBLEM_SLOT.to_string(),
            name,
            default: self.nothing(&self.words.no_emblem(), None),
            items,
            effects: Effects::empty(),
            shared_with: Vec::new(),
        })
    }

    fn trails_slot(&self, english_found: &mut Vec<(String, String)>) -> Option<Slot> {
        let prismatic_styles: Vec<StyleEntry> = trails::PRISMATIC_COLORS
            .iter()
            .map(|c| StyleEntry {
                index: c.index,
                name: self.words.prismatic_color(c),
                picture: None,
                color: Some(c.rgb),
            })
            .collect();
        let default_color_name = self.words.trail_default_color();
        let entry = |trail: &trails::Trail| {
            let name = self.words.trail_kind(trail);
            if self.english.is_some() && name != trail.name {
                english_found.push((trail.id.to_string(), trail.name.to_string()));
            }
            let styles = if trail.is_colorable() {
                let mut list = Vec::with_capacity(1 + prismatic_styles.len());
                list.push(StyleEntry {
                    index: 0,
                    name: default_color_name.clone(),
                    picture: None,
                    color: trail.default_color,
                });
                list.extend(prismatic_styles.iter().cloned());
                list
            } else {
                Vec::new()
            };
            Entry {
                id: trail.id.to_string(),
                styles,
                ..self.nothing(&name, self.picture(trail.picture))
            }
        };
        let items: Vec<Entry> = trails::TRAILS.iter().filter(|trail| trail.is_there(self.archive)).map(entry).collect();
        let default = self.nothing(&self.words.no_trail(), self.picture(trails::DEFAULT_PICTURE));
        (!items.is_empty()).then(|| Slot {
            id: trails::SLOT.to_string(),
            name: self.words.trails(),
            default,
            items,
            effects: Effects::empty(),
            shared_with: Vec::new(),
        })
    }

    fn trees_slot(&self) -> Option<Slot> {
        let entry = |kind: &trees::Kind| Entry {
            id: kind.id.to_string(),
            ..self.nothing(&self.words.tree_kind(kind), self.picture(kind.picture))
        };
        let items: Vec<Entry> = trees::KINDS.iter().filter(|kind| kind.is_there(self.archive)).map(entry).collect();
        let default = self.nothing(&self.words.own_trees(), self.picture(NORMAL_MAP_PICTURE));
        (!items.is_empty()).then(|| Slot {
            id: trees::SLOT.to_string(),
            name: self.words.trees(),
            default,
            items,
            effects: Effects::empty(),
            shared_with: Vec::new(),
        })
    }

    fn map_slot(&self, english_found: &mut Vec<(String, String)>) -> Option<Slot> {
        let shows = |item: &&Item<'_>| map_effect::is_there(self.game, self.archive, item);
        let mut items: Vec<Entry> = self
            .game
            .items()
            .iter()
            .filter(shows)
            .map(|item| {
                let mut entry = self.plain_entry(item, english_found);
                if map_effect::shows_checkered(self.game, item) {
                    entry.gaps.push(Gap::Checkered);
                }
                entry
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        items.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.parse::<u64>().unwrap_or(u64::MAX)));
        let name = self.general_name(map_effect::SLOT).unwrap_or_else(|| title(map_effect::SLOT));
        let default = self.nothing(&self.words.map_as_it_is(), self.picture(NORMAL_MAP_PICTURE));
        Some(Slot {
            id: map_effect::SLOT.to_string(),
            name,
            default,
            items,
            effects: Effects::empty(),
            shared_with: Vec::new(),
        })
    }

    fn event_pictures(&self, events: &[&Item<'_>]) -> FxHashMap<String, String> {
        let event_of = |item: &Item<'_>| item.block.str("event_id").and_then(text).filter(|id| !id.is_empty()).map(str::to_ascii_lowercase);
        let wanted: FxHashSet<String> = events.iter().filter_map(|event| event_of(event)).collect();
        let mut by_event: FxHashMap<String, Vec<&Item<'_>>> = FxHashMap::with_capacity_and_hasher(wanted.len(), FxBuildHasher);
        for item in self.game.items() {
            if let Some(id) = event_of(item).filter(|id| wanted.contains(id)) {
                by_event.entry(id).or_default().push(item);
            }
        }
        let number = |item: &Item<'_>| item.id.parse::<u64>().unwrap_or(u64::MAX);
        let is_a_pass = |item: &&&Item<'_>| item.block.block("tool").and_then(|tool| tool.str("type")).is_some_and(|kind| kind.eq_ignore_ascii_case(EVENT_PASS));
        let is_hero_set_bundle = |item: &Item<'_>| {
            if item
                .image_inventory()
                .is_some_and(|img| resource::normal_cow(img).starts_with("econ/sets/"))
            {
                return true;
            }
            item.block.block("bundle").is_some_and(|bundle| {
                bundle.pairs().any(|pair| {
                    pair.value.as_str().is_some_and(|v| v != b"0")
                        && text(pair.key)
                            .and_then(|name| self.game.item_named(name))
                            .is_some_and(|piece| !piece.heroes.is_empty() && piece.has_prefab("wearable"))
                })
            })
        };
        let event_fallback = |event_id: &str| match event_id {
            "event_id_winter_2025" => self.picture("events/seasonal/artwork/quartero_antique_winter"),
            "event_id_monster_hunter" => self.picture("econ/tools/monster_hunter_expedition_pack"),
            "event_id_crownfall" => self.picture("econ/tools/crownfall_royal_bundle"),
            _ => None,
        };
        let of_the_event = |event: &Item<'_>| {
            let id = event_of(event)?;
            let others = by_event.get(&id)?;
            let mut passes: Vec<&&Item<'_>> = others.iter().filter(is_a_pass).collect();
            passes.sort_by_key(|pass| (pass.name.map_or(0, str::len), number(pass)));
            let pass = passes.into_iter().find_map(|pass| self.item_picture(pass));
            pass.or_else(|| event_fallback(&id)).or_else(|| {
                EVENT_KEEPSAKES.iter().find_map(|prefab| {
                    let mut kept: Vec<&&Item<'_>> = others
                        .iter()
                        .filter(|item| item.has_prefab(prefab) && (*prefab != "bundle" || !is_hero_set_bundle(item)))
                        .collect();
                    if *prefab == "key" {
                        kept.sort_by_key(|item| {
                            let generic = item
                                .image_inventory()
                                .is_some_and(|img| resource::normal_cow(img).as_ref() == "econ/tools/quartero_gold");
                            (generic, number(item))
                        });
                    } else {
                        kept.sort_by_key(|item| number(item));
                    }
                    kept.into_iter().find_map(|item| self.item_picture(item))
                })
            })
        };
        fn files<'a>(event: &Item<'a>) -> Vec<&'a str> {
            event.visuals().into_iter().flat_map(|visuals| visuals.pairs()).filter_map(|pair| file_of(&pair)).collect()
        }
        let team = |event: &Item<'_>| files(event).into_iter().filter_map(team_number).find_map(|team| self.picture(&format!("teams/{team}")));
        let brand = |event: &Item<'_>| {
            let names = files(event).into_iter().flat_map(brand_names);
            names.filter(|_| event_of(event).is_none()).find_map(|name| self.picture(&format!("econ/brands/brand_{name}")))
        };
        let own = |event: &Item<'_>| {
            if event.id == "30238"
                && event.image_inventory().is_some_and(|img| img.eq_ignore_ascii_case("econ/tools/ti2023_effects"))
                && let Some(aegis) = self.picture("econ/tools/ti2024_collectors_aegis")
            {
                return Some(aegis);
            }
            self.item_picture(event)
        };
        let pack_fallback = |event: &Item<'_>| {
            (event.id == "17528")
                .then(|| self.picture("econ/tools/frostivus_2023_key"))
                .flatten()
        };
        let picture = |event: &Item<'_>| own(event).or_else(|| team(event)).or_else(|| of_the_event(event)).or_else(|| brand(event)).or_else(|| pack_fallback(event));
        events.iter().filter_map(|event| Some((event.id.to_string(), picture(event)?))).collect()
    }

    fn event_entry(
        &self,
        event: &Item<'_>,
        kind: &effects::Kind,
        picture: Option<String>,
        english_found: &mut Vec<(String, String)>,
    ) -> Option<Entry> {
        let has_its_files = |level: &effects::Variant<'_>| level.blocks.iter().filter_map(file_of).all(|file| archive_contains_compiled(self.archive, file));
        let levels = effects::variants(event, kind);
        let shown: Vec<(usize, &effects::Variant<'_>)> = levels.iter().enumerate().filter(|(_, level)| has_its_files(level)).collect();
        let styles: Vec<StyleEntry> = shown
            .iter()
            .map(|(place, _)| StyleEntry { index: *place as u32, name: self.words.level(*place as u32 + 1), picture: None, color: None })
            .collect();
        let first = styles.first()?.index;
        let lacking = shown.iter().any(|(_, level)| !self.is_whole(&level.blocks));
        Some(Entry {
            id: event.id.to_string(),
            styles: if styles.len() == 1 && first == 0 { Vec::new() } else { styles },
            gaps: if lacking { vec![Gap::Files] } else { Vec::new() },
            ..self.nothing(&self.item_name(event, english_found), picture)
        })
    }

    fn slot_name(&self, hero: Option<&str>, slot: &str) -> String {
        let listed = hero.and_then(|hero| self.hero_files.slot(hero, slot));
        let own = listed.and_then(|listed| listed.name_token()).and_then(|token| self.name(token)).map(|name| plain(name).to_string());
        match persona_base(slot) {
            Some(base) => {
                let of_the_hero = self.slot_name(hero, base);
                match own {
                    Some(name) if name != of_the_hero => name,
                    _ => self.words.persona(&self.general_name(slot).unwrap_or(of_the_hero)),
                }
            }
            None => own.or_else(|| self.general_name(slot)).unwrap_or_else(|| title(slot)),
        }
    }

    fn general_name(&self, slot: &str) -> Option<String> {
        self.name(&format!("LoadoutSlot_{slot}")).map(|name| plain(name).to_string())
    }

    fn tell_apart(&self, slots: &mut [Slot]) {
        for index in 0..slots.len() {
            let name = &slots[index].name;
            let shared = slots.iter().filter(|other| other.name == *name).count() > 1;
            let Some(general) = self.general_name(&slots[index].id).filter(|_| shared && !slots[index].is_for_effects()) else { continue };
            if !slots.iter().any(|other| other.name == general) {
                slots[index].name = general;
            }
        }
    }

    fn effects_slot(&self, hero: &str, slot: &str, ability: &str, english_found: &mut Vec<(String, String)>) -> Option<Slot> {
        let effects = items::effects_slot(slot)?;
        let mut items: Vec<Entry> = self
            .game
            .items_for(Some(hero), slot)
            .into_iter()
            .filter_map(|item| self.effects_entry(hero, item, effects.number, english_found))
            .collect();
        if items.is_empty() {
            return None;
        }
        items.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.parse::<u64>().unwrap_or(u64::MAX)));
        let ability_name = match self.name(&format!("DOTA_Tooltip_ability_{ability}")) {
            Some(name) => plain(name).to_string(),
            None => title(ability.strip_prefix(items::hero_short_name(hero)).unwrap_or(ability)),
        };
        let default = Entry {
            id: String::new(),
            name: ability_name.clone(),
            picture: self.picture(&format!("spellicons/{ability}")),
            styles: Vec::new(),
            rarity: None,
            worn_in: None,
            gaps: Vec::new(),
        };
        Some(Slot {
            id: slot.to_ascii_lowercase(),
            name: self.words.effects_of(&ability_name, !effects.whose.is_empty()),
            default,
            items,
            effects: Effects::empty(),
            shared_with: Vec::new(),
        })
    }

    fn effects_entry(&self, hero: &str, item: &Item<'_>, number: u32, english_found: &mut Vec<(String, String)>) -> Option<Entry> {
        if item.effects_picked(number, item.first_effects_style(number)).is_empty() {
            return None;
        }
        let picture = self.item_picture(item);
        let styles: Vec<StyleEntry> = item.effects_styles(number).iter().map(|style| self.style_look(item, style, picture.as_deref())).collect();
        let styles = if styles.len() == 1 && styles[0].index == 0 { Vec::new() } else { styles };
        let indexes: Vec<u32> = if styles.is_empty() { vec![item.first_effects_style(number)] } else { styles.iter().map(|style| style.index).collect() };
        let blocks: Vec<kv::Pair<'_>> = indexes.into_iter().flat_map(|index| item.effects_picked(number, index)).collect();
        Some(Entry {
            id: item.id.to_string(),
            name: self.item_name(item, english_found),
            picture,
            styles,
            rarity: self.rarity_of(item),
            worn_in: self.game.slot(item).map(|slot| self.slot_name(Some(hero), &slot)),
            gaps: self.gaps(item, &blocks),
        })
    }

    fn set(&self, hero: &str, set: &ItemSet<'_>, english_found: &mut Vec<(String, String)>) -> Option<Set> {
        let found = apply::set_picks(self.game, hero, set.key, 0).ok()?;
        let can_show = |pick: &Pick| {
            (self.hero_files.has_slot(hero, &pick.slot) || items::supplementary(Some(hero), &pick.slot))
                && self.game.item(&pick.item).is_some_and(|item| item_has_model(self.archive, item, &pick.slot))
        };
        let mut pieces: Vec<Pick> = found.picks.into_iter().filter(can_show).collect();
        let first = self.game.item(&pieces.first()?.item)?;
        if !pieces.iter().any(|pick| pick.slot.eq_ignore_ascii_case(PERSONA_SELECTOR))
            && let Some(number) = pieces.iter().find_map(|pick| items::persona_number_of(&pick.slot))
            && let Some(persona) = self.game.items_for(Some(hero), PERSONA_SELECTOR).into_iter().find(|item| item.persona_number() == Some(number))
        {
            pieces.insert(0, Pick::hero(hero, PERSONA_SELECTOR, persona.id));
        }

        let name = match set.name_token.and_then(|token| self.name(token)) {
            Some(name) => plain(name).to_string(),
            None => title(set.key),
        };
        self.note_english(set.key, set.name_token, &name, english_found);
        if hero == "npc_dota_hero_tiny" {
            let old: &[&str] = match set.key {
                "elemental_ice" => &["6866", "6867", "6868", "6869"],
                "scarlet_quarry" => &["6886", "6998", "6999", "7000"],
                "tiny_igneous_stone" => &["7266", "7267", "7268", "7274"],
                _ => &[],
            };
            if !old.is_empty() {
                let mut aliases = vec![name.as_str()];
                if let Some(english) = self.english.and_then(|en| en.get(set.name_token?)) {
                    aliases.push(plain(english));
                }
                for part in old.iter().filter_map(|id| self.game.item(id)).filter(|item| item.used_by(hero)) {
                    aliases.extend(part.name);
                    aliases.extend(part.item_name().and_then(|token| self.name(token)).map(plain));
                }
                english_found.push((set.key.to_string(), aliases.join(" ")));
            }
        }
        let own_picture = set
            .portrait
            .and_then(|image| self.picture(&format!("{image}_small")).or_else(|| self.picture(image)))
            .or_else(|| {
                let slug = bundle_set_slug(set.key);
                if slug.is_empty() {
                    return None;
                }
                self.picture(&format!("econ/sets/v2/{slug}_small"))
                    .or_else(|| self.picture(&format!("econ/sets/v2/{slug}_style_1_small")))
            });
        let picture = own_picture.or_else(|| self.item_picture(first));
        let bundle = set.bundle.and_then(|name| self.game.item_named(name));
        let rarest_piece = || pieces.iter().filter_map(|piece| self.rarity_of(self.game.item(&piece.item)?)).max();
        let rarity = bundle.and_then(|bundle| self.rarity_of(bundle)).or_else(rarest_piece);
        Some(Set { key: set.key.to_string(), name, picture, pieces, rarity })
    }

    fn rarity_of(&self, item: &Item<'_>) -> Option<usize> {
        let rarity = self.game.rarity(item)?;
        hash::with_ascii_lower(rarity, |lower| self.rarity_places.get(lower).copied())
    }

    fn entry(&self, item: &Item<'_>, slot: &str, english_found: &mut Vec<(String, String)>) -> Option<Entry> {
        if !item_has_model(self.archive, item, slot) {
            return None;
        }
        let picture = self.item_picture(item).or_else(|| {
            if !slot.eq_ignore_ascii_case("loading_screen") {
                return None;
            }
            item.visuals()?.pairs().find_map(|pair| {
                let block = pair.value.as_block()?;
                if !block.str("type").is_some_and(|kind| kind.eq_ignore_ascii_case(b"loading_screen")) {
                    return None;
                }
                let modifier = block.str("modifier").and_then(text)?;
                loading_screen_resolved_path(self.archive, modifier)
            })
        });
        let styles: Vec<StyleEntry> = item
            .styles_to_choose()
            .iter()
            .filter_map(|style| self.style(item, style, picture.as_deref()))
            .collect();
        let blocks: Vec<kv::Pair<'_>> = item.visuals().into_iter().flat_map(|visuals| visuals.pairs()).collect();
        Some(Entry {
            id: item.id.to_string(),
            name: self.item_name(item, english_found),
            picture,
            styles: if styles.len() > 1 { styles } else { Vec::new() },
            rarity: self.rarity_of(item),
            worn_in: None,
            gaps: self.gaps(item, &blocks),
        })
    }

    fn gaps(&self, item: &Item<'_>, blocks: &[kv::Pair<'_>]) -> Vec<Gap> {
        let mut gaps = Vec::new();
        if !self.is_whole_for(item, blocks) {
            gaps.push(Gap::Files);
        }
        gaps
    }

    fn is_whole_for(&self, item: &Item<'_>, blocks: &[kv::Pair<'_>]) -> bool {
        whole_targets_for(item, blocks, self.archive)
            .into_iter()
            .all(|target| self.wholeness_map.get(&target).copied().unwrap_or(true))
    }

    fn is_whole(&self, blocks: &[kv::Pair<'_>]) -> bool {
        blocks.iter().filter_map(whole_file_of).all(|file| {
            let key = (resource::normal(file), None);
            self.wholeness_map.get(&key).copied().unwrap_or(true)
        })
    }

    fn style(&self, item: &Item<'_>, style: &Style<'_>, item_picture: Option<&str>) -> Option<StyleEntry> {
        let own_model = style.block.str("model_player").and_then(text);
        if style.index > 0 && own_model.is_some_and(|model| !archive_contains_compiled(self.archive, model)) {
            return None;
        }
        Some(self.style_look(item, style, item_picture))
    }

    fn style_look(&self, item: &Item<'_>, style: &Style<'_>, item_picture: Option<&str>) -> StyleEntry {
        let icon = style.block.str("alternate_icon").and_then(text).and_then(|index| {
            let icons = item.visuals()?.block("alternate_icons")?;
            icons.block(index)?.str("icon_path").and_then(text)
        });
        let name = match style.name_token.and_then(|token| self.name(token)) {
            Some(name) => plain(name).to_string(),
            None => self.words.style(style.index + 1),
        };
        let picture = icon.and_then(|image| self.picture(image)).or_else(|| item_picture.map(str::to_string));
        StyleEntry { index: style.index, name, picture, color: None }
    }

    fn item_name(&self, item: &Item<'_>, english_found: &mut Vec<(String, String)>) -> String {
        let token = item.item_name();
        let name = match token.and_then(|token| self.name(token)) {
            Some(name) => plain(name).to_string(),
            None => kv::unescape(item.name.unwrap_or(item.id).as_bytes()),
        };
        self.note_english(item.id, token, &name, english_found);
        name
    }

    fn note_english(&self, key: &str, token: Option<&str>, shown: &str, english_found: &mut Vec<(String, String)>) {
        let Some(english) = self.english.and_then(|english| english.get(token?)).map(plain) else { return };
        if english != shown {
            english_found.push((key.to_string(), english.to_string()));
        }
    }

    fn item_picture(&self, item: &Item<'_>) -> Option<String> {
        let img = item.image_inventory()?;
        if let Some(found) = self.picture(img) {
            return Some(found);
        }
        if let Some(stem) = img.trim().strip_suffix('1')
            && !stem.is_empty()
        {
            return self
                .picture(&format!("{stem}_style1"))
                .or_else(|| self.picture(stem));
        }
        None
    }

    fn picture(&self, image: &str) -> Option<String> {
        let trimmed = image.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(NO_PICTURE) || resource::normal_cow(trimmed).as_ref() == NO_PICTURE {
            return None;
        }
        let path = pictures::archive_path(trimmed);
        self.archive.contains(&path).then_some(path)
    }
}

fn archive_contains_compiled(archive: &Archive, path: &str) -> bool {
    const STACK_LEN: usize = 320;
    let total = path.len() + 2;
    if total <= STACK_LEN {
        let mut buf = [0u8; STACK_LEN];
        buf[..path.len()].copy_from_slice(path.as_bytes());
        buf[path.len()..total].copy_from_slice(b"_c");
        let compiled = std::str::from_utf8(&buf[..total]).expect("valid UTF-8 plus ASCII _c");
        archive.contains(compiled)
    } else {
        archive.contains(&format!("{path}_c"))
    }
}

fn item_has_model(archive: &Archive, item: &Item<'_>, slot: &str) -> bool {
    if let Some(model) = item.model {
        return archive_contains_compiled(archive, model);
    }
    if item.heroes.is_empty() {
        if slot.eq_ignore_ascii_case(COURIER) && item.visuals().is_none_or(|v| v.pairs().next().is_none()) {
            return false;
        }
        if let Some(visuals) = item.visuals() {
            let (mut model_declared, mut model_present) = (0usize, 0usize);
            let (mut vs_declared, mut vs_present) = (0usize, 0usize);
            let (mut ls_declared, mut ls_present) = (0usize, 0usize);
            for pair in visuals.pairs() {
                let Some(block) = pair.value.as_block() else { continue };
                let Some(kind) = block.str("type") else { continue };
                let is_world_model = kind.eq_ignore_ascii_case(b"courier")
                    || kind.eq_ignore_ascii_case(b"courier_flying")
                    || kind.eq_ignore_ascii_case(b"entity_model")
                    || kind.eq_ignore_ascii_case(b"entity_clientside_model");
                if is_world_model {
                    if let Some(model) = block.str("modifier").and_then(text)
                        && ends_with_ascii_ci(model, ".vmdl")
                    {
                        model_declared += 1;
                        if archive_contains_compiled(archive, model) {
                            model_present += 1;
                        }
                    }
                    continue;
                }
                if kind.eq_ignore_ascii_case(b"versus_screen") {
                    if let Some(modifier) = block.str("modifier").and_then(text) {
                        vs_declared += 1;
                        if archive.contains(&versus_screen_compiled_path(modifier)) {
                            vs_present += 1;
                        }
                    }
                    continue;
                }
                if kind.eq_ignore_ascii_case(b"loading_screen")
                    && let Some(modifier) = block.str("modifier").and_then(text)
                {
                    ls_declared += 1;
                    if loading_screen_exists(archive, modifier) {
                        ls_present += 1;
                    }
                }
            }
            if (model_declared > 0 && model_present == 0)
                || (vs_declared > 0 && vs_present == 0)
                || (ls_declared > 0 && ls_present == 0)
            {
                return false;
            }
        }
    } else if let Some(visuals) = item.visuals() {
        let mut declared = 0usize;
        let mut present = 0usize;
        let mut has_non_file = false;
        for pair in visuals.pairs() {
            let Some(block) = pair.value.as_block() else { continue };
            if block.str("type").is_none() {
                continue;
            }
            if let Some(modifier) = block.str("modifier").and_then(text)
                && (ends_with_ascii_ci(modifier, ".vmdl") || ends_with_ascii_ci(modifier, ".vpcf"))
            {
                declared += 1;
                let norm = resource::normal_cow(modifier);
                if archive_contains_compiled(archive, norm.as_ref()) {
                    present += 1;
                }
            } else {
                has_non_file = true;
            }
        }
        if !has_non_file && declared > 0 && present == 0 {
            return false;
        }
    }
    true
}

#[inline]
fn ends_with_ascii_ci(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len() && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

fn versus_screen_compiled_path(modifier: &str) -> String {
    let norm = resource::normal_cow(modifier);
    let rel = match norm.strip_prefix("file:/{resources}/").or_else(|| norm.strip_prefix("file://{resources}/")) {
        Some(rest) => format!("panorama/{rest}"),
        None => norm.into_owned(),
    };
    if rel.ends_with(".vxml_c") {
        rel
    } else if rel.ends_with(".vxml") {
        format!("{rel}_c")
    } else if let Some(stem) = rel.strip_suffix(".xml") {
        format!("{stem}.vxml_c")
    } else {
        format!("{rel}.vxml_c")
    }
}

fn loading_screen_resolved_path(archive: &Archive, modifier: &str) -> Option<String> {
    let norm = resource::normal_cow(modifier);
    let base = norm.strip_prefix("panorama/images/").unwrap_or(norm.as_ref());
    if base.is_empty() {
        return None;
    }
    let find = |candidate: &str| -> Option<String> {
        if archive.contains(candidate) {
            return Some(candidate.to_string());
        }
        let under = format!("panorama/images/{candidate}");
        archive.contains(&under).then_some(under)
    };
    if let Some(stem) = base.strip_suffix(".vtex") {
        find(&format!("{base}_c"))
            .or_else(|| find(&format!("{stem}_tga.vtex_c")))
            .or_else(|| find(&format!("{stem}_png.vtex_c")))
            .or_else(|| find(&format!("{stem}_psd.vtex_c")))
            .or_else(|| find(&format!("{stem}_jpg.vtex_c")))
    } else if let Some(stem) = base.strip_suffix(".png") {
        find(&format!("{stem}_png.vtex_c"))
    } else if let Some(stem) = base.strip_suffix(".tga") {
        find(&format!("{stem}_tga.vtex_c"))
    } else if let Some(stem) = base.strip_suffix(".psd") {
        find(&format!("{stem}_psd.vtex_c"))
    } else if let Some(stem) = base.strip_suffix(".jpg") {
        find(&format!("{stem}_jpg.vtex_c"))
    } else {
        find(&format!("{base}.vtex_c"))
            .or_else(|| find(&format!("{base}_tga.vtex_c")))
            .or_else(|| find(&format!("{base}_png.vtex_c")))
            .or_else(|| find(&format!("{base}_psd.vtex_c")))
            .or_else(|| find(&format!("{base}_jpg.vtex_c")))
    }
}

fn loading_screen_exists(archive: &Archive, modifier: &str) -> bool {
    loading_screen_resolved_path(archive, modifier).is_some()
}

fn bundle_set_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case("aghs bp "))
        .map_or(trimmed, |_| trimmed[8..].trim_start());
    let mut out = String::with_capacity(stripped.len());
    let mut prev_sep = true;
    for ch in stripped.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && matches!(ch, ' ' | '_' | '-') {
            out.push('_');
            prev_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn is_dead_remap(path: &str) -> bool {
    resource::normal_cow(path).starts_with(DEAD_REMAP_PREFIX)
}

fn whole_targets_for(item: &Item<'_>, blocks: &[kv::Pair<'_>], archive: &Archive) -> Vec<(String, Option<u32>)> {
    let item_skin: Option<u32> = item
        .visuals()
        .and_then(|v| v.str("skin"))
        .and_then(text)
        .and_then(|s| s.trim().parse().ok());
    let styles = item.styles();
    let style_skins: Vec<(u32, Option<u32>)> = styles
        .iter()
        .map(|style| {
            let s = style
                .block
                .str("skin")
                .and_then(text)
                .and_then(|v| v.trim().parse().ok())
                .or(item_skin);
            (style.index, s)
        })
        .collect();
    let any_style_skin = style_skins.iter().any(|(_, s)| s.is_some());

    let mut targets = Vec::new();
    for pair in blocks {
        let Some(file) = whole_file_of(pair) else { continue };
        let norm = resource::normal(file);
        if !norm.ends_with(".vmdl") {
            let target = if crate::bodies::ambient::fallback(archive, &norm).is_some() {
                crate::bodies::ambient::TEXTURE.to_string()
            } else {
                norm
            };
            targets.push((target, None));
            continue;
        }
        let block_style: Option<u32> = pair
            .value
            .as_block()
            .and_then(|b| b.str("style"))
            .and_then(text)
            .and_then(|s| s.trim().parse().ok());
        if let Some(style_idx) = block_style {
            let skin = style_skins
                .iter()
                .find(|(idx, _)| *idx == style_idx)
                .and_then(|(_, s)| *s)
                .or(item_skin);
            targets.push((norm, skin));
        } else if any_style_skin {
            let mut skins: Vec<u32> = style_skins.iter().map(|(_, s)| s.unwrap_or(0)).collect();
            skins.sort_unstable();
            skins.dedup();
            for skin in skins {
                targets.push((norm.clone(), Some(skin)));
            }
        } else {
            targets.push((norm, item_skin));
        }
    }
    targets
}

fn whole_file_of<'a>(pair: &kv::Pair<'a>) -> Option<&'a str> {
    let block = pair.value.as_block()?;
    if let Some(kind) = block.str("type") {
        if kind.eq_ignore_ascii_case(b"model") || kind.eq_ignore_ascii_case(b"additional_wearable") {
            return None;
        }
        if kind.eq_ignore_ascii_case(b"particle")
            && block.str("asset").and_then(text).is_some_and(is_dead_remap)
        {
            return None;
        }
    }
    let modifier = block.str("modifier").and_then(text)?;
    if is_dead_remap(modifier) {
        return None;
    }
    Some(modifier)
}

fn text(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok()
}

fn file_of<'a>(pair: &kv::Pair<'a>) -> Option<&'a str> {
    pair.value.as_block().and_then(|block| block.str("modifier")).and_then(text)
}

pub(super) fn team_number(file: &str) -> Option<u64> {
    const MARK: &str = "team";
    let lower = file.to_ascii_lowercase();
    let mut after = lower.match_indices(MARK).map(|(at, _)| &lower[at + MARK.len()..]);
    after.find_map(|rest| rest[..rest.bytes().take_while(u8::is_ascii_digit).count()].parse().ok())
}

pub(super) fn brand_names(file: &str) -> Vec<String> {
    let name = file.rsplit('/').next().unwrap_or(file);
    let name = name.rsplit_once('.').map_or(name, |(name, _)| name).to_ascii_lowercase();
    let words: Vec<&str> = name.split('_').collect();
    let Some(numbered) = words.iter().rposition(|word| word.bytes().any(|letter| letter.is_ascii_digit())) else { return Vec::new() };
    let team = &words[numbered + 1..];
    let spelled = (1..=team.len()).rev().flat_map(|count| [team[..count].join("_"), team[..count].concat()]);
    spelled.filter(|name| name.len() > 2).collect()
}

pub(super) fn persona_base(slot: &str) -> Option<&str> {
    let (base, number) = slot.rsplit_once("_persona_")?;
    let numbered = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    (numbered && !base.is_empty()).then_some(base)
}

pub(super) fn list_place(slot: &str) -> (Group, bool) {
    (Group::of(slot), !slot.eq_ignore_ascii_case(PERSONA_SELECTOR))
}

pub(super) fn plain(name: &str) -> &str {
    name.strip_prefix("#|").and_then(|rest| rest.split_once("|#")).map_or(name, |(_, name)| name).trim()
}

pub(super) fn title(id: &str) -> String {
    let words = id.split(['_', ' ']).filter(|word| !word.is_empty()).map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|letter| letter.to_uppercase().collect::<String>()).unwrap_or_default();
        first + letters.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}
