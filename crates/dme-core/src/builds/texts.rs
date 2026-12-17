use std::collections::{HashMap, HashSet};

use crate::hash::with_ascii_lower;
use crate::heroes::HERO_FILES;
use crate::kv::{self, Block, Value};
use crate::names::Names;
use crate::vpk::{Archive, OpenFiles};

const ITEMS_FILE: &str = "scripts/npc/items.txt";
const SKILLS_FILE: &str = "scripts/npc/npc_abilities.txt";
const NEUTRALS_FILE: &str = "scripts/npc/neutral_items.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talent {
    pub id: String,
    pub text: String,
}

#[derive(Default)]
pub struct GameTexts {
    names: Names,
    talents: HashMap<String, Vec<Talent>>,
    parts: HashMap<String, Vec<String>>,
    costs: HashMap<String, u32>,
    unsold: HashSet<String>,
    pub(super) neutral_tiers: Vec<GameNeutralTier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameNeutralTier {
    pub tier: u32,
    pub minute: u32,
    pub trinkets: Vec<String>,
    pub enhancements: Vec<String>,
}

pub fn neutral_tiers(file: &[u8]) -> Vec<GameNeutralTier> {
    if file.is_empty() || kv::validate(file, "a file of the game's").is_err() {
        return Vec::new();
    }
    let Some(listed) = Block::document(file).block("neutral_items").and_then(|items| items.block("neutral_tiers")) else { return Vec::new() };
    let names = |block: Option<Block<'_>>| -> Vec<String> {
        let mut names: Vec<String> = block.into_iter().flat_map(|block| block.pairs()).filter_map(|pair| pair.value.as_block()).flat_map(|inner| inner.pairs()).map(|pair| String::from_utf8_lossy(pair.key).trim().to_ascii_lowercase()).collect();
        names.sort();
        names.dedup();
        names
    };
    let mut tiers: Vec<GameNeutralTier> = listed
        .pairs()
        .filter_map(|pair| {
            let tier = std::str::from_utf8(pair.key).ok()?.trim().parse().ok()?;
            let body = pair.value.as_block()?;
            let start = String::from_utf8_lossy(body.str("start_time").unwrap_or(b"0:00"));
            let minute = start.split(':').next()?.trim().parse().ok()?;
            let pools = body.block("item_pools");
            let mut trinkets: Vec<String> = pools.into_iter().flat_map(|pools| pools.pairs()).filter_map(|pool| pool.value.as_block()?.block("items")).flat_map(|items| items.pairs()).map(|item| String::from_utf8_lossy(item.key).trim().to_ascii_lowercase()).collect();
            trinkets.sort();
            trinkets.dedup();
            Some(GameNeutralTier { tier, minute, trinkets, enhancements: names(body.block("enhancements")) })
        })
        .collect();
    tiers.sort_by_key(|tier| tier.tier);
    tiers
}

impl std::fmt::Debug for GameTexts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the game's texts for {} heroes", self.talents.len())
    }
}

fn readable_kv(file: &[u8]) -> bool {
    !file.is_empty() && kv::validate(file, "a file of the game's").is_ok()
}

fn parse_hero_talents(file: &[u8], names: &Names, shared: &TalentValues) -> Vec<(String, Vec<Talent>)> {
    if !readable_kv(file) {
        return Vec::new();
    }
    let Some(listed) = Block::document(file).block("DOTAHeroes") else { return Vec::new() };
    let mut out = Vec::new();
    for hero in listed.pairs() {
        let Some(body) = hero.value.as_block() else { continue };
        let mut values = TalentValues::default();
        values.take_in(body, "", None);
        let mut numbered: Vec<(u32, String)> = body
            .pairs()
            .filter_map(|pair| {
                if pair.key.len() <= 7 || !pair.key[..7].eq_ignore_ascii_case(b"ability") {
                    return None;
                }
                let place = std::str::from_utf8(&pair.key[7..]).ok()?.parse().ok()?;
                let raw = pair.value.as_str()?;
                let cow = String::from_utf8_lossy(raw);
                let id = cow.trim();
                (id.len() >= 13 && id.as_bytes()[..13].eq_ignore_ascii_case(b"special_bonus")).then(|| (place, id.to_string()))
            })
            .collect();
        numbered.sort();
        let of_hero: Vec<Talent> = numbered.into_iter().map(|(_, id)| Talent { text: talent_text(names, &id, &values, shared), id }).collect();
        if !of_hero.is_empty() {
            out.push((String::from_utf8_lossy(hero.key).to_ascii_lowercase(), of_hero));
        }
    }
    out
}

#[derive(Default)]
struct ParsedItems {
    parts: HashMap<String, Vec<String>>,
    costs: HashMap<String, u32>,
    unsold: HashSet<String>,
}

fn parse_items_file(items: &[u8]) -> ParsedItems {
    let mut parsed = ParsedItems::default();
    if !readable_kv(items) {
        return parsed;
    }
    let Some(listed) = Block::document(items).block("DOTAAbilities") else { return parsed };
    let parse_u32 = |value: Option<&[u8]>| value.and_then(|bytes| std::str::from_utf8(bytes).ok()?.trim().parse::<u32>().ok());

    for item in listed.pairs() {
        let Some(body) = item.value.as_block() else { continue };
        let (mut cost, mut purchasable, mut obsolete, mut result, mut requirements) = (None, None, None, None, None);
        for pair in body.pairs() {
            if cost.is_none() && pair.key.eq_ignore_ascii_case(b"ItemCost") {
                cost = Some(pair.value.as_str());
            } else if purchasable.is_none() && pair.key.eq_ignore_ascii_case(b"ItemPurchasable") {
                purchasable = Some(pair.value.as_str());
            } else if obsolete.is_none() && pair.key.eq_ignore_ascii_case(b"IsObsolete") {
                obsolete = Some(pair.value.as_str());
            } else if result.is_none() && pair.key.eq_ignore_ascii_case(b"ItemResult") {
                result = Some(pair.value.as_str());
            } else if requirements.is_none() && pair.key.eq_ignore_ascii_case(b"ItemRequirements") {
                requirements = Some(pair.value.as_block());
            }
        }
        let item_cost = parse_u32(cost.flatten());
        let is_unsold = parse_u32(purchasable.flatten()) == Some(0) || parse_u32(obsolete.flatten()) == Some(1);
        if item_cost.is_some() || is_unsold {
            let name = String::from_utf8_lossy(item.key).trim().to_ascii_lowercase();
            if let Some(gold) = item_cost {
                if is_unsold {
                    parsed.costs.insert(name.clone(), gold);
                    parsed.unsold.insert(name);
                } else {
                    parsed.costs.insert(name, gold);
                }
            } else {
                parsed.unsold.insert(name);
            }
        }
        if let (Some(whole_bytes), Some(needed)) = (result.flatten(), requirements.flatten()) {
            let whole = String::from_utf8_lossy(whole_bytes).trim().to_ascii_lowercase();
            if !whole.is_empty()
                && let Some(first) = needed.pairs().find_map(|pair| pair.value.as_str())
            {
                let of_it: Vec<String> = String::from_utf8_lossy(first)
                    .split(';')
                    .map(|part| part.trim().trim_end_matches('*').to_ascii_lowercase())
                    .filter(|part| !part.is_empty())
                    .collect();
                parsed.parts.insert(whole, of_it);
            }
        }
    }
    parsed
}

impl GameTexts {
    pub fn read(archive: &Archive) -> GameTexts {
        GameTexts::read_in(archive, "english")
    }

    pub fn read_in(archive: &Archive, language: &str) -> GameTexts {
        let paths = archive.paths_in_dir(HERO_FILES, None);
        let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, 8);
        let read_file = |path: &str, open: &OpenFiles| archive.read_keeping_open(path, open).ok().flatten().unwrap_or_default();

        let (names, heroes, items_bytes, skills_bytes, neutrals_bytes) = if paths.len() >= 8 && threads > 1 {
            let chunk_size = paths.len().div_ceil(threads);
            std::thread::scope(|scope| {
                let hero_handles: Vec<_> = paths
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let open = OpenFiles::default();
                            chunk.iter().map(|path| read_file(path, &open)).collect::<Vec<Vec<u8>>>()
                        })
                    })
                    .collect();

                let open = OpenFiles::default();
                let mut names = Names::parse(&read_file(&crate::catalog::names_file("abilities", language), &open));
                if language != "english" {
                    names.parse_into(&read_file(&crate::catalog::names_file("abilities", "english"), &open));
                }
                let items_bytes = read_file(ITEMS_FILE, &open);
                let skills_bytes = read_file(SKILLS_FILE, &open);
                let neutrals_bytes = read_file(NEUTRALS_FILE, &open);

                let mut heroes = Vec::with_capacity(paths.len());
                for handle in hero_handles {
                    if let Ok(part) = handle.join() {
                        heroes.extend(part);
                    }
                }
                (names, heroes, items_bytes, skills_bytes, neutrals_bytes)
            })
        } else {
            let open = OpenFiles::default();
            let mut names = Names::parse(&read_file(&crate::catalog::names_file("abilities", language), &open));
            if language != "english" {
                names.parse_into(&read_file(&crate::catalog::names_file("abilities", "english"), &open));
            }
            let heroes: Vec<Vec<u8>> = paths.iter().map(|path| read_file(path, &open)).collect();
            let items_bytes = read_file(ITEMS_FILE, &open);
            let skills_bytes = read_file(SKILLS_FILE, &open);
            let neutrals_bytes = read_file(NEUTRALS_FILE, &open);
            (names, heroes, items_bytes, skills_bytes, neutrals_bytes)
        };
        GameTexts { neutral_tiers: neutral_tiers(&neutrals_bytes), ..GameTexts::from_files(names, &heroes, &items_bytes, &skills_bytes) }
    }

    pub fn from_files(names: Names, heroes: &[Vec<u8>], items: &[u8], skills: &[u8]) -> GameTexts {
        let mut shared = TalentValues::default();
        if readable_kv(skills) {
            shared.take_in(Block::document(skills), "", None);
        }
        let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, 8);
        let (talents, parsed) = if heroes.len() >= 16 && threads > 1 {
            let chunk_size = heroes.len().div_ceil(threads);
            std::thread::scope(|scope| {
                let names_ref = &names;
                let shared_ref = &shared;
                let handles: Vec<_> = heroes
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let mut part = Vec::with_capacity(chunk.len());
                            for file in chunk {
                                part.extend(parse_hero_talents(file, names_ref, shared_ref));
                            }
                            part
                        })
                    })
                    .collect();
                let parsed = parse_items_file(items);
                let mut talents = HashMap::with_capacity(heroes.len());
                for handle in handles {
                    if let Ok(entries) = handle.join() {
                        for (hero, of_hero) in entries {
                            talents.insert(hero, of_hero);
                        }
                    }
                }
                (talents, parsed)
            })
        } else {
            let mut talents = HashMap::with_capacity(heroes.len());
            for file in heroes {
                for (hero, of_hero) in parse_hero_talents(file, &names, &shared) {
                    talents.insert(hero, of_hero);
                }
            }
            (talents, parse_items_file(items))
        };
        GameTexts { names, talents, parts: parsed.parts, costs: parsed.costs, unsold: parsed.unsold, neutral_tiers: Vec::new() }
    }

    pub fn can_be_bought(&self, item: &str) -> bool {
        if self.unsold.is_empty() {
            return true;
        }
        with_ascii_lower(item, |key| !self.unsold.contains(key))
    }

    pub fn item_cost(&self, item: &str) -> Option<u32> {
        if self.costs.is_empty() {
            return None;
        }
        with_ascii_lower(item, |key| self.costs.get(key).copied())
    }

    pub fn item_name(&self, item: &str) -> String {
        self.named(item).map_or_else(|| in_words(item.strip_prefix("item_").unwrap_or(item)), str::to_string)
    }

    pub fn skill_name(&self, skill: &str) -> String {
        self.named(skill).map_or_else(|| in_words(skill), str::to_string)
    }

    pub fn names(&self, item_or_skill: &str) -> bool {
        self.named(item_or_skill).is_some()
    }

    fn named(&self, item_or_skill: &str) -> Option<&str> {
        const PREFIX: &[u8] = b"DOTA_Tooltip_ability_";
        let base_len = PREFIX.len() + item_or_skill.len();
        if base_len + 2 <= 160 {
            let mut buf = [0u8; 160];
            buf[..PREFIX.len()].copy_from_slice(PREFIX);
            buf[PREFIX.len()..base_len].copy_from_slice(item_or_skill.as_bytes());
            buf[base_len] = b':';
            buf[base_len + 1] = b'n';
            let token = std::str::from_utf8(&buf[..base_len]).expect("ASCII prefix + valid UTF-8");
            if let Some(found) = self.names.get(token) {
                return Some(found);
            }
            let with_n = std::str::from_utf8(&buf[..base_len + 2]).expect("ASCII suffix + valid UTF-8");
            return self.names.get(with_n);
        }
        let token = format!("DOTA_Tooltip_ability_{item_or_skill}");
        self.names.get(&token).or_else(|| self.names.get(&format!("{token}:n")))
    }

    pub fn neutral_tiers(&self) -> &[GameNeutralTier] {
        &self.neutral_tiers
    }

    pub fn talents(&self, hero: &str) -> &[Talent] {
        with_ascii_lower(hero, |key| self.talents.get(key).map_or(&[][..], Vec::as_slice))
    }

    pub(super) fn has_recipes(&self) -> bool {
        !self.parts.is_empty()
    }

    pub(super) fn is_part_of_lower(&self, part_lower: &str, whole: &str) -> bool {
        if self.parts.is_empty() {
            return false;
        }
        with_ascii_lower(whole, |whole_lower| self.is_part_within(part_lower, whole_lower, 6))
    }

    pub fn is_part_of(&self, part: &str, whole: &str) -> bool {
        if self.parts.is_empty() {
            return false;
        }
        with_ascii_lower(part, |part_lower| with_ascii_lower(whole, |whole_lower| self.is_part_within(part_lower, whole_lower, 6)))
    }

    fn is_part_within(&self, part: &str, whole: &str, steps: u8) -> bool {
        let Some(parts) = self.parts.get(whole).filter(|_| steps > 0) else { return false };
        parts.iter().any(|of_it| of_it == part || self.is_part_within(part, of_it, steps - 1))
    }
}

pub fn item_picture(item: &str) -> String {
    format!("panorama/images/items/{}_png.vtex_c", item.strip_prefix("item_").unwrap_or(item))
}

pub fn skill_picture(skill: &str) -> String {
    format!("panorama/images/spellicons/{skill}_png.vtex_c")
}

fn in_words(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for part in name.split('_').filter(|part| !part.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut letters = part.chars();
        if let Some(first) = letters.next() {
            for upper in first.to_uppercase() {
                out.push(upper);
            }
            out.push_str(letters.as_str());
        }
    }
    out
}

#[derive(Default)]
struct TalentValues {
    by_talent: HashMap<String, Vec<(String, String)>>,
}

impl TalentValues {
    fn take_in(&mut self, block: Block<'_>, name: &str, owner: Option<&str>) {
        const PREFIX: &[u8] = b"special_bonus";
        for pair in block.pairs() {
            let is_talent = pair.key.len() >= PREFIX.len() && pair.key[..PREFIX.len()].eq_ignore_ascii_case(PREFIX);
            match pair.value {
                Value::Str(value) => {
                    if !is_talent && owner.is_none() {
                        continue;
                    }
                    let key = String::from_utf8_lossy(pair.key).to_ascii_lowercase();
                    let value = String::from_utf8_lossy(value).trim().to_string();
                    if is_talent {
                        self.by_talent.entry(key).or_default().push((name.to_string(), value));
                    } else if let Some(owner) = owner {
                        let named = if key == "value" && name != "abilityvalues" { name.to_string() } else { key };
                        if let Some(list) = self.by_talent.get_mut(owner) {
                            list.push((named, value));
                        } else {
                            self.by_talent.insert(owner.to_string(), vec![(named, value)]);
                        }
                    }
                }
                Value::Block(inner) => {
                    let key = String::from_utf8_lossy(pair.key).to_ascii_lowercase();
                    self.take_in(inner, &key, if is_talent { Some(&key) } else { owner });
                }
            }
        }
    }

    fn get(&self, talent: &str, name: &str) -> Option<&str> {
        self.by_talent.get(talent)?.iter().find(|(named, _)| named == name).map(|(_, value)| value.as_str())
    }

    fn only(&self, talent: &str) -> Option<&str> {
        let values = self.by_talent.get(talent)?;
        let first = values.first()?;
        values.iter().all(|(_, value)| *value == first.1).then_some(first.1.as_str())
    }
}

fn talent_text(names: &Names, talent: &str, of_hero: &TalentValues, shared: &TalentValues) -> String {
    let Some(text) = names.get(&format!("DOTA_Tooltip_ability_{talent}")) else { return in_words(talent) };
    let id = talent.to_ascii_lowercase();
    let amount = |name: &str| -> Option<String> {
        let name = name.to_ascii_lowercase();
        let known = |values: &TalentValues| values.get(&id, &name).or_else(|| values.get(&id, name.strip_prefix("bonus_")?)).map(str::to_string);
        let in_its_name = || id.rsplit('_').next().filter(|last| name == "value" && last.parse::<f64>().is_ok()).map(str::to_string);
        known(of_hero).or_else(|| known(shared)).or_else(in_its_name).or_else(|| of_hero.only(&id).or_else(|| shared.only(&id)).map(str::to_string))
    };
    let mut said = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{s:") {
        let Some(length) = rest[start..].find('}') else { break };
        said.push_str(&rest[..start]);
        said.push_str(&amount(&rest[start + 3..start + length]).map_or_else(|| "?".to_string(), |written| plain_amount(&written)));
        rest = &rest[start + length + 1..];
    }
    said.push_str(rest);
    said.replace("%%", "%")
}

pub(super) fn plain_amount(written: &str) -> String {
    let first = written.split_whitespace().next().unwrap_or_default().trim_start_matches(['+', '-', '=']);
    match first.parse::<f64>() {
        Ok(number) => format!("{number}"),
        Err(_) => first.to_string(),
    }
}
