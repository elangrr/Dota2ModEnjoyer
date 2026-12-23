use std::collections::HashMap;
use std::ops::RangeInclusive;

use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::kv::{self, Block, Cursor, CursorVal, Value};

const WHAT: &str = "items_game.txt";
const HERO_PREFIX: &str = "npc_dota_hero_";
const EFFECTS_PREFIX: &str = "ability_effects_";
const EFFECTS_ATTRIBUTE: &str = "can_equip_as_ability_effects";
pub const EFFECTS_MARK: &str = "apply_when_equipped_in_ability_effects_slot";
pub const AUTO_STYLE_RULE: &str = "auto_style_rule";
const ATTACHED_EFFECTS: &str = "attribute_controlled_attached_particles";
const SOCKET_PREFIX: &str = "static socket ";
pub const SOCKETS: RangeInclusive<u32> = 1..=5;

struct RawPrefab<'a> {
    block: Block<'a>,
    parent: Option<&'a str>,
    slot: Option<&'a str>,
    baseitem: Option<&'a str>,
    rarity: Option<&'a str>,
}

struct PrefabInfo<'a> {
    block: Block<'a>,
    parent: Option<&'a str>,
    slot: Option<&'a str>,
    baseitem: Option<&'a str>,
    rarity: Option<&'a str>,
}

struct Defaults<'a> {
    hero_slots_index: FxHashMap<String, Vec<(String, usize)>>,
    heroes_list: Vec<&'a str>,
    world_defaults: FxHashMap<String, usize>,
    default_item_indices: Vec<usize>,
}

pub struct ItemsGame<'a> {
    src: &'a [u8],
    items: Vec<Item<'a>>,
    by_id: FxHashMap<&'a str, usize>,
    by_name: FxHashMap<&'a str, usize>,
    prefabs: FxHashMap<String, PrefabInfo<'a>>,
    sets: Vec<ItemSet<'a>>,
    raw_sets_len: usize,
    world_slots: Vec<&'a str>,
    hero_slots_index: FxHashMap<String, Vec<(String, usize)>>,
    heroes_list: Vec<&'a str>,
    world_defaults: FxHashMap<String, usize>,
    default_item_indices: Vec<usize>,
    rarities: Vec<RarityDef<'a>>,
    attached: Vec<AttachedEffect<'a>>,
    indexed: bool,
    hero_items: FxHashMap<(String, String), Vec<usize>>,
    hero_effect_items: FxHashMap<String, Vec<usize>>,
    world_items: FxHashMap<String, Vec<usize>>,
    sets_by_key: FxHashMap<String, usize>,
    sets_by_hero: FxHashMap<String, Vec<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachedEffect<'a> {
    pub id: u32,
    pub system: &'a str,
    pub default_color: Option<[u8; 3]>,
}

impl AttachedEffect<'_> {
    pub fn is_for_couriers(&self) -> bool {
        contains_ascii_ci(self.system.as_bytes(), b"/courier/")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RarityDef<'a> {
    pub id: &'a str,
    pub rank: u32,
    pub name_token: Option<&'a str>,
    pub color: Option<[u8; 3]>,
}

#[derive(Debug)]
pub struct Item<'a> {
    pub id: &'a str,
    pub block: Block<'a>,
    pub name: Option<&'a str>,
    pub prefab: Option<&'a str>,
    pub own_slot: Option<&'a str>,
    pub model: Option<&'a str>,
    pub heroes: Vec<&'a str>,
    item_name: Option<&'a str>,
    image_inventory: Option<&'a str>,
    own_rarity: Option<&'a str>,
    own_baseitem: Option<&'a str>,
    visuals: Option<Block<'a>>,
    static_attributes: Option<Block<'a>>,
    bundle: Option<Block<'a>>,
}

#[derive(Debug)]
pub struct ItemSet<'a> {
    pub key: &'a str,
    pub name_token: Option<&'a str>,
    pub item_names: Vec<&'a str>,
    pub portrait: Option<&'a str>,
    pub bundle: Option<&'a str>,
}

#[derive(Clone, Copy, Debug)]
pub struct Style<'a> {
    pub index: u32,
    pub name_token: Option<&'a str>,
    pub block: Block<'a>,
}

pub const TAUNTS: [&str; 2] = ["taunt", "taunt_persona_1"];
pub(crate) const ANCIENT_AMBIENT: &str = "particles/radiant_fx2/good_ancient001_ambient.vpcf";

pub fn supplementary(hero: Option<&str>, slot: &str) -> bool {
    match hero {
        Some(_) => TAUNTS.contains(&slot),
        None => matches!(slot, "tormentor" | "ancient" | "pet_effigy" | "head_effect" | "courier_effect" | "death_effect"),
    }
}

impl<'a> Item<'a> {
    pub fn supplementary_visuals(&self, slot: &str) -> Vec<crate::kv::Pair<'a>> {
        self.visuals().into_iter().flat_map(|v| v.pairs()).filter(|pair| {
            let Some(block) = pair.value.as_block() else { return false };
            let kind = block.str("type").and_then(as_str).unwrap_or("");
            let asset = block.str("asset").and_then(as_str).unwrap_or("");
            let modifier = block.str("modifier").and_then(as_str).unwrap_or("");
            match slot {
                "taunt" | "taunt_persona_1" => self.has_prefab("taunt") && kind == "activity"
                    && asset.eq_ignore_ascii_case("ACT_DOTA_TAUNT") && !modifier.is_empty(),
                "tormentor" | "ancient" => matches!(kind, "entity_clientside_model" | "particle" | "particle_clientside"
                    | "particle_create" | "sound" | "sound_clientside" | "gameevent_ancient_animation"),
                "pet_effigy" => kind == "pet" && asset.starts_with("models/pets/poogie/") && asset.ends_with(".vmdl"),
                "death_effect" => kind == "particle" && matches!(asset, "death_effect_pre" | "death_effect_post"),
                "head_effect" => kind == "diretide_effect" && asset == "extra_cosmetic" && modifier.ends_with(".vpcf"),
                "courier_effect" => kind == "diretide_effect" && matches!(asset, "courier_material" | "courier_particles"),
                _ => false,
            }
        }).collect()
    }

    pub fn is_default(&self) -> bool {
        self.has_prefab("default_item")
    }

    pub fn item_name(&self) -> Option<&'a str> {
        self.item_name
    }

    pub fn image_inventory(&self) -> Option<&'a str> {
        self.image_inventory
    }

    pub fn visuals(&self) -> Option<Block<'a>> {
        self.visuals
    }

    pub fn static_attributes(&self) -> Option<Block<'a>> {
        self.static_attributes
    }

    pub fn styles(&self) -> Vec<Style<'a>> {
        let Some(styles) = self.visuals.and_then(|visuals| visuals.block("styles")) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (index, pair) in styles.pairs().enumerate() {
            let Some(block) = pair.value.as_block().filter(|_| is_decimal(pair.key, index)) else {
                return Vec::new();
            };
            found.push(Style { index: index as u32, name_token: block.str("name").and_then(as_str), block });
        }
        found
    }

    pub fn switches_styles_itself(&self) -> bool {
        let styles = self.visuals.and_then(|visuals| visuals.block("styles"));
        let has_a_rule = |pair: kv::Pair<'a>| pair.value.as_block().is_some_and(|style| style.get(AUTO_STYLE_RULE).is_some());
        styles.is_some_and(|styles| styles.pairs().any(has_a_rule))
    }

    pub fn styles_to_choose(&self) -> Vec<Style<'a>> {
        if self.switches_styles_itself() { Vec::new() } else { self.styles() }
    }

    pub fn has_prefab(&self, prefab: &str) -> bool {
        self.prefab
            .is_some_and(|p| p.split_ascii_whitespace().any(|one| one.eq_ignore_ascii_case(prefab)))
    }

    fn is_pickable_hero_prefab(&self) -> bool {
        self.prefab.is_none() || self.has_prefab("wearable") || self.has_prefab("taunt")
    }

    pub fn used_by(&self, hero: &str) -> bool {
        self.heroes.iter().any(|h| h.eq_ignore_ascii_case(hero))
    }

    fn static_values(&self, name: &str) -> Vec<&'a [u8]> {
        let attributes = self.static_attributes;
        let named = attributes.into_iter().flat_map(|attributes| attributes.pairs()).filter(|pair| pair.key.eq_ignore_ascii_case(name.as_bytes()));
        let values = named.filter_map(|pair| match pair.value {
            Value::Str(value) => Some(value),
            Value::Block(block) => block.str("value"),
        });
        values.collect()
    }

    fn has_effects_attribute(&self) -> bool {
        let Some(attributes) = self.static_attributes else { return false };
        attributes.pairs().any(|pair| {
            if !pair.key.eq_ignore_ascii_case(EFFECTS_ATTRIBUTE.as_bytes()) {
                return false;
            }
            let raw = match pair.value {
                Value::Str(value) => Some(value),
                Value::Block(block) => block.str("value"),
            };
            raw.and_then(number_of).is_some()
        })
    }

    pub fn effects_numbers(&self) -> Vec<u32> {
        self.static_values(EFFECTS_ATTRIBUTE).into_iter().filter_map(number_of).collect()
    }

    pub fn static_sockets(&self) -> Vec<kv::Pair<'a>> {
        let attributes = self.static_attributes;
        attributes.into_iter().flat_map(|attributes| attributes.pairs()).filter(|pair| socket_number(pair.key).is_some()).collect()
    }

    pub fn effects_for(&self, number: u32) -> Vec<kv::Pair<'a>> {
        let visuals = self.visuals;
        let marked = |pair: &kv::Pair<'a>| pair.value.as_block().and_then(|block| block.str(EFFECTS_MARK)).and_then(number_of) == Some(number);
        visuals.into_iter().flat_map(|visuals| visuals.pairs()).filter(marked).collect()
    }

    pub fn effects_in_style(&self, number: u32, style: u32) -> Vec<kv::Pair<'a>> {
        let belongs = |pair: &kv::Pair<'a>| {
            let marked_for = pair.value.as_block().and_then(|block| block.str("style")).and_then(number_of);
            marked_for.is_none_or(|marked_for| marked_for == style)
        };
        self.effects_for(number).into_iter().filter(belongs).collect()
    }

    pub fn effects_picked(&self, number: u32, style: u32) -> Vec<kv::Pair<'a>> {
        if self.switches_styles_itself() { self.effects_for(number) } else { self.effects_in_style(number, style) }
    }

    pub fn effects_styles(&self, number: u32) -> Vec<Style<'a>> {
        if self.switches_styles_itself() {
            return Vec::new();
        }
        let of_a_style = |pair: &kv::Pair<'a>| pair.value.as_block().and_then(|block| block.str("style")).and_then(number_of);
        let named: Vec<u32> = self.effects_for(number).iter().filter_map(of_a_style).collect();
        if !named.iter().any(|&style| style > 0) {
            return Vec::new();
        }
        let has_effects = |style: &Style<'a>| !self.effects_in_style(number, style.index).is_empty();
        self.styles().into_iter().filter(|style| (style.index == 0 || named.contains(&style.index)) && has_effects(style)).collect()
    }

    pub fn visuals_of_type(&self, kind: &str, every_style: bool) -> Vec<Block<'a>> {
        let visuals = self.visuals;
        let of_kind = |block: &Block<'a>| block.str("type").is_some_and(|written| written.eq_ignore_ascii_case(kind.as_bytes()));
        let shown = |block: &Block<'a>| every_style || block.str("style").and_then(number_of).is_none_or(|style| style == 0);
        visuals.into_iter().flat_map(|visuals| visuals.pairs()).filter_map(|pair| pair.value.as_block()).filter(of_kind).filter(shown).collect()
    }

    pub fn first_effects_style(&self, number: u32) -> u32 {
        self.effects_styles(number).first().map_or(0, |style| style.index)
    }

    pub fn persona_number(&self) -> Option<u32> {
        let visuals = self.visuals?;
        visuals
            .pairs()
            .filter_map(|pair| pair.value.as_block())
            .find(|block| block.str("type").is_some_and(|kind| kind.eq_ignore_ascii_case(b"persona")))?
            .str("persona")
            .and_then(number_of)
    }
}

fn number_of(text: &[u8]) -> Option<u32> {
    as_str(text)?.trim().parse().ok()
}

fn is_decimal(bytes: &[u8], expected: usize) -> bool {
    let mut buf = [0u8; 20];
    let mut n = expected;
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    bytes == &buf[at..]
}

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

pub fn socket_number(name: &[u8]) -> Option<u32> {
    let start = name.get(..SOCKET_PREFIX.len())?;
    let digits = &name[SOCKET_PREFIX.len()..];
    let is_one = start.eq_ignore_ascii_case(SOCKET_PREFIX.as_bytes()) && !digits.is_empty() && digits.iter().all(u8::is_ascii_digit);
    number_of(digits).filter(|_| is_one)
}

pub fn socket_name(number: u32) -> String {
    format!("{SOCKET_PREFIX}{number}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectsSlot<'s> {
    pub number: u32,
    pub whose: &'s str,
}

pub fn effects_slot(slot: &str) -> Option<EffectsSlot<'_>> {
    let start = slot.get(..EFFECTS_PREFIX.len())?;
    if !start.eq_ignore_ascii_case(EFFECTS_PREFIX) {
        return None;
    }
    let rest = &slot[EFFECTS_PREFIX.len()..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let number = rest[..digits].parse().ok()?;
    let whose = &rest[digits..];
    (whose.is_empty() || persona_of(whose) == whose).then_some(EffectsSlot { number, whose })
}

pub fn effects_slot_name(number: u32, whose: &str) -> String {
    format!("{EFFECTS_PREFIX}{number}{}", whose.to_ascii_lowercase())
}

pub fn persona_of(slot: &str) -> &str {
    const MARK: &[u8] = b"_persona_";
    let bytes = slot.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i < bytes.len() && i >= MARK.len() && bytes[i - MARK.len()..i].eq_ignore_ascii_case(MARK) {
        return &slot[i - MARK.len()..];
    }
    ""
}

pub fn persona_number_of(slot: &str) -> Option<u32> {
    let suffix = persona_of(slot);
    suffix.get("_persona_".len()..)?.parse().ok()
}

impl<'a> ItemsGame<'a> {
    pub fn parse(src: &'a [u8]) -> Result<ItemsGame<'a>> {
        ItemsGame::parse_inner(src, true)
    }

    pub fn parse_fast(src: &'a [u8]) -> Result<ItemsGame<'a>> {
        ItemsGame::parse_inner(src, false)
    }

    fn parse_inner(src: &'a [u8], full: bool) -> Result<ItemsGame<'a>> {
        let mut items = Vec::with_capacity((src.len() / 2048).min(32_768));
        let mut raw_prefabs: FxHashMap<String, RawPrefab<'a>> = FxHashMap::with_capacity_and_hasher(64, FxBuildHasher);
        let mut sets = if full {
            Vec::with_capacity(if src.len() > 1024 * 1024 { 2048 } else { 16 })
        } else {
            Vec::new()
        };
        let mut raw_sets_len = 0usize;
        let mut world_slots = Vec::new();
        let mut attached = Vec::new();
        let (mut rarities, mut colors) = (None, None);
        let mut found_root = false;

        let mut cursor = Cursor::new(src, WHAT);
        cursor.read_document(|cursor, key, val| {
            if !found_root && key.eq_ignore_ascii_case(b"items_game") && matches!(val, CursorVal::Block) {
                found_root = true;
                cursor.read_block(|cursor, sec_key, sec_val| {
                    if !matches!(sec_val, CursorVal::Block) {
                        return Ok(());
                    }
                    if full && sec_key.eq_ignore_ascii_case(b"rarities") {
                        rarities = Some(cursor.skip_block()?);
                    } else if full && sec_key.eq_ignore_ascii_case(b"colors") {
                        colors = Some(cursor.skip_block()?);
                    } else if sec_key.eq_ignore_ascii_case(ATTACHED_EFFECTS.as_bytes()) {
                        cursor.read_block(|cursor, ek, ev| {
                            if matches!(ev, CursorVal::Block)
                                && let Some(effect) = read_attached_effect_cursor(cursor, ek)?
                            {
                                attached.push(effect);
                            }
                            Ok(())
                        })?;
                    } else if sec_key.eq_ignore_ascii_case(b"items") {
                        cursor.read_block(|cursor, ik, iv| {
                            if matches!(iv, CursorVal::Block)
                                && let Some(item) = read_item_cursor(cursor, ik)?
                            {
                                items.push(item);
                            }
                            Ok(())
                        })?;
                    } else if sec_key.eq_ignore_ascii_case(b"prefabs") {
                        cursor.read_block(|cursor, pk, pv| {
                            if matches!(pv, CursorVal::Block) {
                                let prefab = read_prefab_cursor(cursor)?;
                                if let Some(name) = as_str(pk) {
                                    raw_prefabs.entry(name.to_ascii_lowercase()).or_insert(prefab);
                                }
                            }
                            Ok(())
                        })?;
                    } else if sec_key.eq_ignore_ascii_case(b"item_sets") {
                        if full {
                            cursor.read_block(|cursor, sk, sv| {
                                if matches!(sv, CursorVal::Block)
                                    && let Some(set) = read_set_cursor(cursor, sk)?
                                {
                                    sets.push(set);
                                }
                                Ok(())
                            })?;
                        } else {
                            cursor.read_block(|_, sk, sv| {
                                if matches!(sv, CursorVal::Block) && as_str(sk).is_some() {
                                    raw_sets_len += 1;
                                }
                                Ok(())
                            })?;
                        }
                    } else if sec_key.eq_ignore_ascii_case(b"player_loadout_slots") {
                        cursor.read_block(|_, _, sv| {
                            if let CursorVal::Str(slot) = sv
                                && let Some(slot) = as_str(slot)
                            {
                                world_slots.push(slot);
                            }
                            Ok(())
                        })?;
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;

        if !found_root {
            return Err(Error::format(WHAT, "there is no items_game block"));
        }
        if items.is_empty() {
            return Err(Error::format(WHAT, "there are no items"));
        }

        let prefabs = resolve_prefabs(raw_prefabs);

        let mut by_id = FxHashMap::with_capacity_and_hasher(items.len(), FxBuildHasher);
        let mut by_name = if full {
            FxHashMap::with_capacity_and_hasher(items.len(), FxBuildHasher)
        } else {
            FxHashMap::default()
        };
        for (index, item) in items.iter().enumerate() {
            by_id.entry(item.id).or_insert(index);
            if full && let Some(name) = item.name {
                by_name.entry(name).or_insert(index);
            }
        }
        if full {
            raw_sets_len = sets.len();
        }
        let mut game = ItemsGame {
            src,
            items,
            by_id,
            by_name,
            prefabs,
            sets,
            raw_sets_len,
            world_slots,
            hero_slots_index: FxHashMap::default(),
            heroes_list: Vec::new(),
            world_defaults: FxHashMap::default(),
            default_item_indices: Vec::new(),
            rarities: if full { rarities.map(|rarities| read_rarities(rarities, colors)).unwrap_or_default() } else { Vec::new() },
            attached,
            indexed: full,
            hero_items: FxHashMap::default(),
            hero_effect_items: FxHashMap::default(),
            world_items: FxHashMap::default(),
            sets_by_key: FxHashMap::default(),
            sets_by_hero: FxHashMap::default(),
        };
        let defaults = game.find_defaults();
        game.hero_slots_index = defaults.hero_slots_index;
        game.heroes_list = defaults.heroes_list;
        game.world_defaults = defaults.world_defaults;
        game.default_item_indices = defaults.default_item_indices;
        if full {
            game.complete_sets();
            game.add_bundle_sets();
            game.build_indexes();
        }
        Ok(game)
    }

    fn build_indexes(&mut self) {
        let mut hero_items: FxHashMap<(String, String), Vec<usize>> = FxHashMap::with_capacity_and_hasher(1536, FxBuildHasher);
        let mut hero_effect_items: FxHashMap<String, Vec<usize>> = FxHashMap::with_capacity_and_hasher(160, FxBuildHasher);
        let mut world_items: FxHashMap<String, Vec<usize>> = FxHashMap::with_capacity_and_hasher(64, FxBuildHasher);

        for (index, item) in self.items.iter().enumerate() {
            if item.is_default() {
                continue;
            }
            if item.heroes.is_empty() {
                if !self.is_base(item)
                    && let Some(slot) = self.world_slot(item)
                {
                    world_items.entry(slot).or_default().push(index);
                }
                continue;
            }
            if !item.is_pickable_hero_prefab() {
                continue;
            }
            let slot = self.slot(item);
            let has_effects = item.has_effects_attribute();
            if slot.is_none() && !has_effects {
                continue;
            }
            let mut seen_heroes: Vec<String> = Vec::with_capacity(item.heroes.len());
            for &hero in &item.heroes {
                let lower = hero.to_ascii_lowercase();
                if seen_heroes.contains(&lower) {
                    continue;
                }
                if let Some(slot) = &slot {
                    hero_items.entry((lower.clone(), slot.clone())).or_default().push(index);
                }
                if has_effects {
                    hero_effect_items.entry(lower.clone()).or_default().push(index);
                }
                seen_heroes.push(lower);
            }
        }

        let mut sets_by_key: FxHashMap<String, usize> = FxHashMap::with_capacity_and_hasher(self.sets.len(), FxBuildHasher);
        let mut sets_by_hero: FxHashMap<String, Vec<usize>> = FxHashMap::with_capacity_and_hasher(160, FxBuildHasher);
        for (set_index, set) in self.sets.iter().enumerate() {
            sets_by_key.entry(set.key.to_ascii_lowercase()).or_insert(set_index);
            if set.item_names.is_empty() {
                continue;
            }
            let mut resolved = Vec::with_capacity(set.item_names.len());
            let mut complete = true;
            for name in &set.item_names {
                match self.item_named(name) {
                    Some(item) => resolved.push(item),
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            if !complete {
                continue;
            }
            let first = resolved[0];
            let mut seen_heroes: Vec<String> = Vec::with_capacity(first.heroes.len());
            for &hero in &first.heroes {
                let lower = hero.to_ascii_lowercase();
                if seen_heroes.contains(&lower) {
                    continue;
                }
                seen_heroes.push(lower.clone());
                if resolved[1..].iter().all(|item| item.used_by(&lower)) {
                    sets_by_hero.entry(lower).or_default().push(set_index);
                }
            }
        }

        self.hero_items = hero_items;
        self.hero_effect_items = hero_effect_items;
        self.world_items = world_items;
        self.sets_by_key = sets_by_key;
        self.sets_by_hero = sets_by_hero;
    }

    fn complete_sets(&mut self) {
        let mut sets = std::mem::take(&mut self.sets);
        for set in &mut sets {
            let Some(parts) = self.set_items(set).into_iter().collect::<Option<Vec<_>>>() else { continue };
            let Some(hero) = parts.iter().find(|p| p.has_prefab("wearable") && p.heroes.len() == 1).map(|p| p.heroes[0]) else { continue };
            if !parts.iter().all(|p| p.used_by(hero) || (p.heroes.is_empty() && self.world_slot(p).is_some())) {
                continue;
            }
            set.item_names.retain(|name| self.item_named(name).is_some_and(|p| p.used_by(hero)));
            let Some(bundle) = set.bundle.and_then(|name| self.item_named(name)).and_then(|b| b.bundle) else { continue };
            let mut slots = FxHashSet::default();
            let mut pieces = Vec::new();
            for pair in bundle.pairs().filter(|p| p.value.as_str().is_some_and(|v| v != b"0")) {
                let Some(name) = as_str(pair.key) else { continue };
                let Some(piece) = self.item_named(name).filter(|p| p.has_prefab("wearable")) else { continue };
                let Some(slot) = self.slot(piece) else { continue };
                if piece.heroes.len() != 1 || !piece.used_by(hero) || !slots.insert(slot)
                    || contains_ascii_ci(name.as_bytes(), b"DO NOT USE")
                {
                    pieces.clear();
                    break;
                }
                pieces.push(name);
            }
            let shared = pieces.iter().filter(|p| set.item_names.contains(p)).count();
            if shared < set.item_names.len().min(2) || shared == pieces.len() {
                continue;
            }
            set.item_names.retain(|name| self.item_named(name).is_none_or(|p| {
                !p.has_prefab("wearable") || self.slot(p).is_none_or(|slot| !slots.contains(&slot))
            }));
            set.item_names.extend(pieces);
        }
        self.sets = sets;
    }

    fn add_bundle_sets(&mut self) {
        let existing_bundles: FxHashSet<&str> = self.sets.iter().filter_map(|set| set.bundle).collect();
        let existing_item_sets: Vec<FxHashSet<&str>> = self
            .sets
            .iter()
            .map(|set| set.item_names.iter().copied().collect())
            .collect();
        let mut by_piece: FxHashMap<&str, Vec<usize>> = FxHashMap::with_capacity_and_hasher(existing_item_sets.len() * 4, FxBuildHasher);
        for (set_idx, set) in existing_item_sets.iter().enumerate() {
            for &piece in set {
                by_piece.entry(piece).or_default().push(set_idx);
            }
        }
        let mut extra = Vec::new();
        for item in &self.items {
            if !item.has_prefab("bundle") {
                continue;
            }
            let Some(name) = item.name else { continue };
            if existing_bundles.contains(name) || contains_ascii_ci(name.as_bytes(), b"DO NOT USE") {
                continue;
            }
            let Some(bundle) = item.bundle else { continue };
            let piece_names: Vec<&'a str> = bundle
                .pairs()
                .filter(|pair| pair.value.as_str().is_some_and(|v| v != b"0"))
                .filter_map(|pair| as_str(pair.key))
                .collect();
            let mut hero: Option<&str> = None;
            let mut single_hero = true;
            let mut wearables: Vec<&'a str> = Vec::new();
            for &piece_name in &piece_names {
                let Some(piece) = self.item_named(piece_name) else { continue };
                if piece.heroes.is_empty() || !piece.has_prefab("wearable") {
                    continue;
                }
                if piece.heroes.len() != 1 {
                    single_hero = false;
                    break;
                }
                let piece_hero = piece.heroes[0];
                match hero {
                    None => hero = Some(piece_hero),
                    Some(prev) if prev.eq_ignore_ascii_case(piece_hero) => {}
                    Some(_) => {
                        single_hero = false;
                        break;
                    }
                }
                wearables.push(piece_name);
            }
            if !single_hero || hero.is_none() || wearables.len() < 2 {
                continue;
            }
            let wearable_set: FxHashSet<&str> = wearables.iter().copied().collect();
            let covered = by_piece
                .get(wearables[0])
                .is_some_and(|candidates| candidates.iter().any(|&idx| wearable_set.is_subset(&existing_item_sets[idx])));
            if covered {
                continue;
            }
            extra.push(ItemSet {
                key: name,
                name_token: item.item_name,
                item_names: wearables,
                portrait: item.image_inventory,
                bundle: Some(name),
            });
        }
        self.sets.extend(extra);
    }

    pub fn attached_effects(&self) -> &[AttachedEffect<'a>] {
        &self.attached
    }

    pub fn attached_effect(&self, id: u32) -> Option<&AttachedEffect<'a>> {
        self.attached.iter().find(|effect| effect.id == id)
    }

    pub fn rarities(&self) -> &[RarityDef<'a>] {
        &self.rarities
    }

    pub fn rarity(&self, item: &Item<'a>) -> Option<&'a str> {
        item.own_rarity.or_else(|| self.prefab_field(item.prefab?, |p| p.rarity))
    }

    fn find_defaults(&self) -> Defaults<'a> {
        let mut hero_slots_index: FxHashMap<String, Vec<(String, usize)>> = FxHashMap::with_capacity_and_hasher(160, FxBuildHasher);
        let mut heroes_list: Vec<&'a str> = Vec::with_capacity(160);
        let mut world_defaults: FxHashMap<String, usize> = FxHashMap::with_capacity_and_hasher(64, FxBuildHasher);
        let mut default_item_indices: Vec<usize> = Vec::with_capacity(1536);

        for (index, item) in self.items.iter().enumerate() {
            let is_default = item.is_default();
            if is_default {
                default_item_indices.push(index);
            }
            if !item.heroes.is_empty() {
                if is_default {
                    for &hero in &item.heroes {
                        if hero.starts_with(HERO_PREFIX) {
                            heroes_list.push(hero);
                        }
                    }
                    if let Some(slot) = self.slot(item) {
                        for hero in &item.heroes {
                            let found = hash::with_ascii_lower(hero, |lower| {
                                if let Some(slots) = hero_slots_index.get_mut(lower) {
                                    if !slots.iter().any(|(existing, _)| existing == &slot) {
                                        slots.push((slot.clone(), index));
                                    }
                                    true
                                } else {
                                    false
                                }
                            });
                            if !found {
                                hero_slots_index.insert(hero.to_ascii_lowercase(), vec![(slot.clone(), index)]);
                            }
                        }
                    }
                }
            } else if self.is_base(item)
                && let Some(slot) = self.world_slot(item)
            {
                let older = |other: &usize| numeric_id(self.items[*other].id) <= numeric_id(item.id);
                if !world_defaults.get(&slot).is_some_and(older) {
                    world_defaults.insert(slot, index);
                }
            }
        }
        heroes_list.sort_unstable();
        heroes_list.dedup();
        Defaults { hero_slots_index, heroes_list, world_defaults, default_item_indices }
    }

    pub fn items(&self) -> &[Item<'a>] {
        &self.items
    }

    pub fn default_item_iter(&self) -> impl Iterator<Item = &Item<'a>> {
        self.default_item_indices.iter().map(|&idx| &self.items[idx])
    }

    pub fn hero_default_item_iter(&self) -> impl Iterator<Item = &Item<'a>> {
        self.default_item_indices.iter().map(|&idx| &self.items[idx]).filter(|item| !item.heroes.is_empty())
    }

    pub(crate) fn src_slice(&self, block: Block<'_>) -> &'a [u8] {
        &self.src[block.start()..block.end()]
    }

    pub fn sets(&self) -> &[ItemSet<'a>] {
        &self.sets
    }

    pub(crate) fn raw_sets_len(&self) -> usize {
        self.raw_sets_len
    }

    pub fn item(&self, id: &str) -> Option<&Item<'a>> {
        self.by_id.get(id).map(|&i| &self.items[i])
    }

    pub fn item_named(&self, name: &str) -> Option<&Item<'a>> {
        if self.indexed {
            return self.by_name.get(name).map(|&i| &self.items[i]);
        }
        self.items.iter().find(|item| item.name == Some(name))
    }

    pub fn set(&self, key: &str) -> Option<&ItemSet<'a>> {
        if self.indexed {
            return hash::with_ascii_lower(key, |lower| self.sets_by_key.get(lower).copied()).map(|i| &self.sets[i]);
        }
        self.sets.iter().find(|s| s.key.eq_ignore_ascii_case(key))
    }

    pub fn value(&self, item: &Item<'a>, key: &str) -> Option<&'a str> {
        if key.eq_ignore_ascii_case("item_slot") {
            return self.slot_raw(item);
        }
        if key.eq_ignore_ascii_case("baseitem") {
            return item.own_baseitem.or_else(|| self.prefab_field(item.prefab?, |p| p.baseitem));
        }
        if key.eq_ignore_ascii_case("item_rarity") {
            return self.rarity(item);
        }
        item.block
            .str(key)
            .or_else(|| self.prefab_value(item.prefab?, key, 0))
            .and_then(as_str)
    }

    fn prefab_field(&self, prefab_names: &str, pick: fn(&PrefabInfo<'a>) -> Option<&'a str>) -> Option<&'a str> {
        prefab_names.split_ascii_whitespace().find_map(|name| {
            let info = hash::with_ascii_lower(name, |lower| self.prefabs.get(lower))?;
            pick(info)
        })
    }

    fn prefab_value(&self, prefab_names: &str, key: &str, depth: u8) -> Option<&'a [u8]> {
        if depth > 8 {
            return None;
        }
        prefab_names.split_ascii_whitespace().find_map(|name| {
            let prefab = hash::with_ascii_lower(name, |lower| self.prefabs.get(lower))?;
            prefab.block.str(key).or_else(|| self.prefab_value(prefab.parent?, key, depth + 1))
        })
    }

    fn slot_raw(&self, item: &Item<'a>) -> Option<&'a str> {
        item.own_slot.or_else(|| self.prefab_field(item.prefab?, |p| p.slot))
    }

    pub fn slot(&self, item: &Item<'a>) -> Option<String> {
        self.slot_raw(item).map(str::to_ascii_lowercase)
    }

    pub fn is_base(&self, item: &Item<'a>) -> bool {
        item.own_baseitem
            .or_else(|| self.prefab_field(item.prefab?, |p| p.baseitem))
            == Some("1")
    }

    pub fn world_slots(&self) -> &[&'a str] {
        &self.world_slots
    }

    pub fn world_slot_name(&self, slot: &str) -> Option<&'a str> {
        self.world_slots.iter().copied().find(|known| known.eq_ignore_ascii_case(slot))
    }

    fn is_world_slot(&self, slot: &str) -> bool {
        self.world_slot_name(slot).is_some()
    }

    pub fn world_slot(&self, item: &Item<'a>) -> Option<String> {
        let own = item.own_slot.filter(|slot| self.is_world_slot(slot));
        own.or_else(|| {
            let from_prefab = self.prefab_field(item.prefab?, |p| p.slot)?;
            self.is_world_slot(from_prefab).then_some(from_prefab)
        })
        .map(str::to_ascii_lowercase)
    }

    pub fn default_item(&self, hero: Option<&str>, slot: &str) -> Option<&Item<'a>> {
        match hero {
            Some(hero) => hash::with_ascii_lower(hero, |hero| {
                self.hero_slots_index
                    .get(hero)?
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(slot))
                    .map(|&(_, i)| &self.items[i])
            }),
            None => hash::with_ascii_lower(slot, |slot| self.world_defaults.get(slot).map(|&i| &self.items[i])),
        }
    }

    pub fn fits(&self, item: &Item<'a>, hero: Option<&str>, slot: &str) -> bool {
        match hero {
            Some(hero) if !item.used_by(hero) || item.is_default() || !item.is_pickable_hero_prefab() => false,
            Some(hero) => match effects_slot(slot) {
                Some(effects) => self.gives_effects(item, hero, effects),
                None => self.slot_raw(item).is_some_and(|s| s.eq_ignore_ascii_case(slot)),
            },
            None => {
                item.heroes.is_empty()
                    && !self.is_base(item)
                    && self.world_slot(item).is_some_and(|s| s.eq_ignore_ascii_case(slot))
            }
        }
    }

    fn gives_effects(&self, item: &Item<'a>, hero: &str, effects: EffectsSlot<'_>) -> bool {
        let Some(worn) = self.slot_raw(item) else { return false };
        persona_of(worn).eq_ignore_ascii_case(effects.whose)
            && item.effects_numbers().contains(&effects.number)
            && !item.effects_for(effects.number).is_empty()
            && self.default_item(Some(hero), worn).is_some()
    }

    pub fn carrier(&self, hero: &str, item: &Item<'a>) -> Option<&Item<'a>> {
        self.default_item(Some(hero), self.slot_raw(item)?)
    }

    pub fn effects_slots(&self, hero: &str) -> Vec<String> {
        let mut found = std::collections::BTreeSet::new();
        let candidates: Vec<&Item<'a>> = if self.indexed {
            hash::with_ascii_lower(hero, |lower| self.hero_effect_items.get(lower))
                .map(|idxs| idxs.iter().map(|&i| &self.items[i]).collect())
                .unwrap_or_default()
        } else {
            self.items
                .iter()
                .filter(|item| item.used_by(hero) && !item.is_default() && item.is_pickable_hero_prefab())
                .collect()
        };
        for item in candidates {
            let numbers = item.effects_numbers();
            if numbers.is_empty() {
                continue;
            }
            let Some(worn) = self.slot_raw(item) else { continue };
            let whose = persona_of(worn).to_ascii_lowercase();
            for number in numbers {
                if self.fits(item, Some(hero), &effects_slot_name(number, &whose)) {
                    found.insert((whose.clone(), number));
                }
            }
        }
        found.into_iter().map(|(whose, number)| effects_slot_name(number, &whose)).collect()
    }

    pub fn items_for(&self, hero: Option<&str>, slot: &str) -> Vec<&Item<'a>> {
        if self.indexed {
            return match hero {
                Some(hero) if effects_slot(slot).is_some() => hash::with_ascii_lower(hero, |lower| {
                    self.hero_effect_items
                        .get(lower)
                        .map(|idxs| {
                            idxs.iter()
                                .map(|&i| &self.items[i])
                                .filter(|item| self.fits(item, Some(hero), slot))
                                .collect()
                        })
                        .unwrap_or_default()
                }),
                Some(hero) => self
                    .hero_items
                    .get(&(hero.to_ascii_lowercase(), slot.to_ascii_lowercase()))
                    .map(|idxs| idxs.iter().map(|&i| &self.items[i]).collect())
                    .unwrap_or_default(),
                None => hash::with_ascii_lower(slot, |lower| {
                    self.world_items
                        .get(lower)
                        .map(|idxs| idxs.iter().map(|&i| &self.items[i]).collect())
                        .unwrap_or_default()
                }),
            };
        }
        self.items.iter().filter(|item| self.fits(item, hero, slot)).collect()
    }

    pub fn hero_slots(&self, hero: &str) -> Vec<(&str, &Item<'a>)> {
        hash::with_ascii_lower(hero, |key| {
            self.hero_slots_index
                .get(key)
                .map(|slots| slots.iter().map(|(slot, index)| (slot.as_str(), &self.items[*index])).collect())
                .unwrap_or_default()
        })
    }

    pub fn hero_default_items(&self) -> Vec<(&str, &Item<'a>)> {
        let mut found: Vec<(usize, &str)> = self
            .hero_slots_index
            .iter()
            .flat_map(|(hero, slots)| slots.iter().map(move |&(_, index)| (index, hero.as_str())))
            .collect();
        found.sort_unstable();
        found.dedup_by_key(|(index, _)| *index);
        found.into_iter().map(|(index, hero)| (hero, &self.items[index])).collect()
    }

    pub fn items_to_pick(&self) -> HashMap<(String, String), usize> {
        if self.indexed {
            return self.hero_items.iter().map(|(k, v)| (k.clone(), v.len())).collect();
        }
        let mut found = HashMap::new();
        for item in self
            .items
            .iter()
            .filter(|item| !item.heroes.is_empty() && !item.is_default() && item.is_pickable_hero_prefab())
        {
            let Some(slot) = self.slot(item) else { continue };
            let heroes: FxHashSet<String> = item.heroes.iter().map(|hero| hero.to_ascii_lowercase()).collect();
            for hero in heroes {
                *found.entry((hero, slot.clone())).or_default() += 1;
            }
        }
        found
    }

    pub fn default_items(&self, hero: &str) -> Vec<&Item<'a>> {
        self.hero_slots(hero).into_iter().map(|(_, item)| item).collect()
    }

    pub fn set_items(&self, set: &ItemSet<'a>) -> Vec<Option<&Item<'a>>> {
        set.item_names.iter().map(|name| self.item_named(name)).collect()
    }

    pub fn set_is_for(&self, set: &ItemSet<'a>, hero: &str) -> bool {
        !set.item_names.is_empty()
            && self.set_items(set).iter().all(|item| item.is_some_and(|i| i.used_by(hero)))
    }

    pub fn sets_for(&self, hero: &str) -> Vec<&ItemSet<'a>> {
        if self.indexed {
            return hash::with_ascii_lower(hero, |lower| {
                self.sets_by_hero
                    .get(lower)
                    .map(|idxs| idxs.iter().map(|&i| &self.sets[i]).collect())
                    .unwrap_or_default()
            });
        }
        self.sets.iter().filter(|set| self.set_is_for(set, hero)).collect()
    }

    pub fn heroes(&self) -> Vec<&'a str> {
        self.heroes_list.clone()
    }
}

pub fn hero_id(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    if name.starts_with(HERO_PREFIX) { name } else { format!("{HERO_PREFIX}{name}") }
}

pub fn hero_short_name(hero: &str) -> &str {
    hero.strip_prefix(HERO_PREFIX).unwrap_or(hero)
}

fn read_item_cursor<'a>(cursor: &mut Cursor<'a>, key: &'a [u8]) -> Result<Option<Item<'a>>> {
    let mut name = None;
    let mut prefab = None;
    let mut own_slot = None;
    let mut model = None;
    let mut heroes = Vec::new();
    let mut item_name = None;
    let mut image_inventory = None;
    let mut own_rarity = None;
    let mut own_baseitem = None;
    let mut visuals = None;
    let mut static_attributes = None;
    let mut bundle = None;

    let block = cursor.read_block(|cursor, field_key, field_val| {
        match field_val {
            CursorVal::Str(value) => match field_key.len() {
                4 if field_key.eq_ignore_ascii_case(b"name") => name = as_str(value),
                6 if field_key.eq_ignore_ascii_case(b"prefab") => prefab = as_str(value),
                8 if field_key.eq_ignore_ascii_case(b"baseitem") && own_baseitem.is_none() => {
                    own_baseitem = as_str(value);
                }
                9 if field_key.eq_ignore_ascii_case(b"item_slot") => own_slot = as_str(value),
                9 if field_key.eq_ignore_ascii_case(b"item_name") && item_name.is_none() => {
                    item_name = as_str(value);
                }
                11 if field_key.eq_ignore_ascii_case(b"item_rarity") && own_rarity.is_none() => {
                    own_rarity = as_str(value);
                }
                12 if field_key.eq_ignore_ascii_case(b"model_player") => model = as_str(value),
                14 if field_key.eq_ignore_ascii_case(b"used_by_heroes") => {
                    heroes.extend(as_str(value).filter(|h| is_hero_id(h)));
                }
                15 if field_key.eq_ignore_ascii_case(b"image_inventory") && image_inventory.is_none() => {
                    image_inventory = as_str(value);
                }
                _ => {}
            },
            CursorVal::Block => match field_key.len() {
                6 if field_key.eq_ignore_ascii_case(b"bundle") => {
                    let b = cursor.skip_block()?;
                    if bundle.is_none() {
                        bundle = Some(b);
                    }
                }
                7 if field_key.eq_ignore_ascii_case(b"visuals") => {
                    let b = cursor.skip_block()?;
                    if visuals.is_none() {
                        visuals = Some(b);
                    }
                }
                14 if field_key.eq_ignore_ascii_case(b"used_by_heroes") => {
                    heroes.clear();
                    cursor.read_block(|_, hk, hv| {
                        if let CursorVal::Str(v) = hv
                            && v != b"0"
                            && let Some(h) = as_str(hk)
                            && is_hero_id(h)
                        {
                            heroes.push(h);
                        }
                        Ok(())
                    })?;
                }
                17 if field_key.eq_ignore_ascii_case(b"static_attributes") => {
                    let b = cursor.skip_block()?;
                    if static_attributes.is_none() {
                        static_attributes = Some(b);
                    }
                }
                _ => {}
            },
        }
        Ok(())
    })?;

    let Some(id) = as_str(key) else { return Ok(None) };
    if id == "5971" && own_slot == Some("ability2") && model.is_none()
        && heroes.contains(&"npc_dota_hero_gyrocopter")
        && let Some(missile) = visuals.and_then(|v| v.pairs().find_map(|p| {
            let b = p.value.as_block()?;
            (b.str("asset")? == b"npc_dota_gyrocopter_homing_missile").then(|| as_str(b.str("modifier")?))?
        }))
    {
        own_slot = Some("offhand_weapon");
        model = Some(missile);
    }
    Ok(Some(Item {
        id,
        block,
        name,
        prefab,
        own_slot,
        model,
        heroes,
        item_name,
        image_inventory,
        own_rarity,
        own_baseitem,
        visuals,
        static_attributes,
        bundle,
    }))
}

fn read_prefab_cursor<'a>(cursor: &mut Cursor<'a>) -> Result<RawPrefab<'a>> {
    let mut parent = None;
    let mut slot = None;
    let mut baseitem = None;
    let mut rarity = None;
    let block = cursor.read_block(|_, k, v| {
        if let CursorVal::Str(val) = v {
            match k.len() {
                6 if k.eq_ignore_ascii_case(b"prefab") && parent.is_none() => parent = as_str(val),
                8 if k.eq_ignore_ascii_case(b"baseitem") && baseitem.is_none() => baseitem = as_str(val),
                9 if k.eq_ignore_ascii_case(b"item_slot") && slot.is_none() => slot = as_str(val),
                11 if k.eq_ignore_ascii_case(b"item_rarity") && rarity.is_none() => rarity = as_str(val),
                _ => {}
            }
        }
        Ok(())
    })?;
    Ok(RawPrefab { block, parent, slot, baseitem, rarity })
}

fn resolve_prefabs<'a>(raw: FxHashMap<String, RawPrefab<'a>>) -> FxHashMap<String, PrefabInfo<'a>> {
    fn resolve<'a>(
        raw: &FxHashMap<String, RawPrefab<'a>>,
        names: &str,
        pick: fn(&RawPrefab<'a>) -> Option<&'a str>,
        depth: u8,
    ) -> Option<&'a str> {
        if depth > 8 {
            return None;
        }
        names.split_ascii_whitespace().find_map(|name| {
            let entry = hash::with_ascii_lower(name, |lower| raw.get(lower))?;
            pick(entry).or_else(|| resolve(raw, entry.parent?, pick, depth + 1))
        })
    }

    let mut out = FxHashMap::with_capacity_and_hasher(raw.len(), FxBuildHasher);
    for (name, entry) in &raw {
        let slot = entry.slot.or_else(|| entry.parent.and_then(|p| resolve(&raw, p, |r| r.slot, 1)));
        let baseitem = entry.baseitem.or_else(|| entry.parent.and_then(|p| resolve(&raw, p, |r| r.baseitem, 1)));
        let rarity = entry.rarity.or_else(|| entry.parent.and_then(|p| resolve(&raw, p, |r| r.rarity, 1)));
        out.insert(
            name.clone(),
            PrefabInfo { block: entry.block, parent: entry.parent, slot, baseitem, rarity },
        );
    }
    out
}

fn read_set_cursor<'a>(cursor: &mut Cursor<'a>, key: &'a [u8]) -> Result<Option<ItemSet<'a>>> {
    let mut name_token = None;
    let mut item_names = Vec::new();
    let mut seen_items = false;
    let mut portrait = None;
    let mut bundle = None;
    cursor.read_block(|cursor, k, v| {
        match v {
            CursorVal::Str(val) => match k.len() {
                4 if k.eq_ignore_ascii_case(b"name") && name_token.is_none() => name_token = as_str(val),
                12 if k.eq_ignore_ascii_case(b"store_bundle") && bundle.is_none() => bundle = as_str(val),
                14 if k.eq_ignore_ascii_case(b"portrait_image") && portrait.is_none() => portrait = as_str(val),
                _ => {}
            },
            CursorVal::Block if k.eq_ignore_ascii_case(b"items") && !seen_items => {
                seen_items = true;
                cursor.read_block(|_, ik, _| {
                    if let Some(name) = as_str(ik) {
                        item_names.push(name);
                    }
                    Ok(())
                })?;
            }
            CursorVal::Block => {}
        }
        Ok(())
    })?;
    let Some(key) = as_str(key) else { return Ok(None) };
    Ok(Some(ItemSet { key, name_token, item_names, portrait, bundle }))
}

fn read_attached_effect_cursor<'a>(cursor: &mut Cursor<'a>, key: &'a [u8]) -> Result<Option<AttachedEffect<'a>>> {
    let mut system = None;
    let mut default_color = None;
    cursor.read_block(|cursor, k, v| {
        match v {
            CursorVal::Str(val) if k.eq_ignore_ascii_case(b"system") && system.is_none() => {
                system = as_str(val);
            }
            CursorVal::Block if k.eq_ignore_ascii_case(b"default_color") && default_color.is_none() => {
                let (mut r, mut g, mut b) = (None, None, None);
                cursor.read_block(|_, ck, cv| {
                    if let CursorVal::Str(cval) = cv {
                        let parsed = as_str(cval)
                            .and_then(|s| s.trim().parse::<u32>().ok())
                            .map(|n| n.min(255) as u8);
                        if ck.eq_ignore_ascii_case(b"r") {
                            r = parsed;
                        } else if ck.eq_ignore_ascii_case(b"g") {
                            g = parsed;
                        } else if ck.eq_ignore_ascii_case(b"b") {
                            b = parsed;
                        }
                    }
                    Ok(())
                })?;
                if let (Some(r), Some(g), Some(b)) = (r, g, b) {
                    default_color = Some([r, g, b]);
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    let Some(id) = number_of(key) else { return Ok(None) };
    let Some(system) = system else { return Ok(None) };
    Ok(Some(AttachedEffect { id, system, default_color }))
}

fn read_rarities<'a>(rarities: Block<'a>, colors: Option<Block<'a>>) -> Vec<RarityDef<'a>> {
    let color_of = |rarity: Block<'a>| {
        let entry = colors?.block(rarity.str("color").and_then(as_str)?)?;
        hex_color(entry.str("hex_color").and_then(as_str)?)
    };
    let mut found: Vec<RarityDef<'a>> = rarities
        .pairs()
        .filter_map(|pair| {
            let block = pair.value.as_block()?;
            Some(RarityDef {
                id: as_str(pair.key)?,
                rank: block.str("value").and_then(as_str)?.trim().parse().ok()?,
                name_token: block.str("loc_key").and_then(as_str),
                color: color_of(block),
            })
        })
        .collect();
    found.sort_by_key(|rarity| rarity.rank);
    found
}

fn hex_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

fn as_str(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok()
}

fn numeric_id(id: &str) -> u64 {
    id.parse().unwrap_or(u64::MAX)
}

fn is_hero_id(text: &str) -> bool {
    text.len() > HERO_PREFIX.len()
        && text.get(..HERO_PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(HERO_PREFIX))
}

#[cfg(test)]
pub(crate) mod tests;
