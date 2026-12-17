mod texts;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use serde::Deserialize;

use crate::draft::{Rank, Role};
use crate::error::{Error, Result};
use crate::hash::with_ascii_lower;

pub use texts::{GameNeutralTier, GameTexts, Talent, item_picture, neutral_tiers, skill_picture};

pub const BUILDS_FILE: &str = "builds.json";

pub const BUILDS_LIMIT: usize = 8 * 1024 * 1024;

pub const FORMAT: u32 = 2;

const WHAT: &str = "the builds";

pub const STARTING_GOLD: u32 = 600;

const GOES_ON_SHARE: f64 = 0.6;

const CORE_SHARE: f64 = 0.35;

const MOST_SHARE: f32 = 99.0;

const PRO_CORE_SHARE: f32 = 50.0;

pub const POINT_LEVELS: [u32; 23] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 25, 27, 28, 29, 30];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bought {
    pub item: String,
    pub copies: u32,
    pub minute: u32,
    pub matches: u64,
    pub wins: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub role: Role,
    pub matches: u64,
    pub skills: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Other<'b> {
    pub item: &'b Bought,
    pub share: f32,
    pub against: Vec<(String, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProItem {
    pub item: String,
    pub share: f32,
    pub minute: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProBuild {
    pub role: Role,
    pub players: u64,
    pub items: Vec<ProItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeutralBuild {
    pub role: Option<Role>,
    pub players: u64,
    pub tiers: Vec<NeutralTaken>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeutralTaken {
    pub tier: u32,
    pub reached: u64,
    pub kept: u64,
    pub trinkets: Vec<(String, u64)>,
    pub enhancements: Vec<(String, u64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeutralTier<'b> {
    pub tier: u32,
    pub minute: u32,
    pub minute_from_pros: bool,
    pub reached: u64,
    pub kept: u64,
    pub trinkets: Vec<(&'b str, f32)>,
    pub enhancements: Vec<(&'b str, f32)>,
}

impl NeutralTaken {
    pub fn share(&self, count: u64) -> f32 {
        if self.reached == 0 { 0.0 } else { (count as f64 / self.reached as f64 * 100.0).min(100.0) as f32 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub talent: String,
    pub matches: u64,
    pub wins: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub role: Role,
    pair: usize,
    pub matches: u64,
    pub start: Vec<Bought>,
    pub items: Vec<Bought>,
    pub talents: Vec<Taken>,
}

impl Build {
    pub fn share(&self, matches: u64) -> f32 {
        if self.matches == 0 { 0.0 } else { (matches as f64 / self.matches as f64 * 100.0).min(100.0) as f32 }
    }

    pub fn starting(&self, texts: &GameTexts) -> Vec<Bought> {
        let mut left = STARTING_GOLD;
        let mut bought = Vec::new();
        for item in self.start.iter().filter(|item| texts.can_be_bought(&item.item)) {
            let cost = texts.item_cost(&item.item).unwrap_or(0);
            let copies = left.checked_div(cost).map_or(item.copies, |pays_for| item.copies.min(pays_for));
            if copies > 0 {
                left -= copies * cost;
                bought.push(Bought { copies, ..item.clone() });
            }
        }
        bought
    }

    pub fn starting_cost(bought: &[Bought], texts: &GameTexts) -> u32 {
        bought.iter().fold(0u32, |total, item| {
            let cost = texts.item_cost(&item.item).unwrap_or(0);
            total.saturating_add(item.copies.saturating_mul(cost))
        })
    }

    pub fn whole_items(&self, texts: &GameTexts) -> Vec<&Bought> {
        self.items.iter().filter(|item| texts.can_be_bought(&item.item) && !self.goes_on(item, texts)).collect()
    }

    pub(crate) fn partition_items(&self, texts: &GameTexts) -> (Vec<&Bought>, Vec<&Bought>) {
        let mut core = Vec::new();
        let mut non_core = Vec::new();
        for item in &self.items {
            if texts.can_be_bought(&item.item) && !self.goes_on(item, texts) {
                if self.is_core(item) {
                    core.push(item);
                } else {
                    non_core.push(item);
                }
            }
        }
        (core, non_core)
    }

    pub fn core(&self, texts: &GameTexts) -> Vec<&Bought> {
        self.items.iter().filter(|item| self.is_core(item) && texts.can_be_bought(&item.item) && !self.goes_on(item, texts)).collect()
    }

    fn is_core(&self, item: &Bought) -> bool {
        item.matches as f64 >= CORE_SHARE * self.matches as f64
    }

    fn goes_on(&self, part: &Bought, texts: &GameTexts) -> bool {
        if !texts.has_recipes() {
            return false;
        }
        let min_matches = GOES_ON_SHARE * part.matches as f64;
        with_ascii_lower(&part.item, |part_lower| {
            self.items.iter().any(|whole| whole.matches as f64 >= min_matches && texts.is_part_of_lower(part_lower, &whole.item))
        })
    }

    pub fn talent(&self, talent: &str) -> Option<&Taken> {
        self.talents.iter().find(|taken| taken.talent.eq_ignore_ascii_case(talent))
    }

    pub fn is_new_talent(&self, own: &[Talent], talent: &str) -> bool {
        self.talent(talent).is_none_or(|taken| taken.matches == 0) && self.talents.iter().any(|taken| taken.matches > 0 && !own.iter().any(|talent| talent.id.eq_ignore_ascii_case(&taken.talent)))
    }
}

pub fn win_rate(matches: u64, wins: u64) -> Option<f32> {
    (matches > 0).then(|| (wins as f64 / matches as f64 * 100.0) as f32)
}

#[derive(Deserialize)]
struct Header {
    format: u32,
}

#[derive(Deserialize)]
struct File {
    format: u32,
    made: u64,
    #[serde(default)]
    source: String,
    #[serde(default)]
    patch: String,
    #[serde(default)]
    sampled: u64,
    items: Vec<String>,
    skills: Vec<String>,
    heroes: HashMap<String, Vec<BuildInFile>>,
    #[serde(default)]
    orders: HashMap<String, Vec<(usize, u64, Vec<usize>)>>,
    #[serde(default)]
    against: HashMap<String, Vec<(usize, u32)>>,
    #[serde(default)]
    pros: ProsInFile,
    #[serde(default)]
    neutrals: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct NeutralsInFile {
    #[serde(default)]
    source: String,
    #[serde(default)]
    patch: String,
    #[serde(default)]
    matches: u64,
    #[serde(default)]
    minutes: Vec<u32>,
    names: Vec<String>,
    heroes: HashMap<String, Vec<(usize, u64, Vec<NeutralTierInFile>)>>,
}

type NeutralTierInFile = (u32, u64, u64, Vec<(usize, u64)>, Vec<(usize, u64)>);

const ANY_ROLE: usize = 5;

type NeutralsRead = (String, String, u64, Vec<u32>, HashMap<String, Vec<NeutralBuild>>);

fn neutrals_from(value: serde_json::Value) -> Option<NeutralsRead> {
    let file: NeutralsInFile = serde_json::from_value(value).ok()?;
    let named = |entries: &[(usize, u64)]| entries.iter().map(|(place, count)| Some((file.names.get(*place)?.clone(), *count))).collect::<Option<Vec<_>>>();
    let mut heroes = HashMap::with_capacity(file.heroes.len());
    for (hero, in_file) in &file.heroes {
        let mut of_hero = Vec::with_capacity(in_file.len());
        for (role, players, tiers) in in_file {
            let role = if *role == ANY_ROLE { None } else { Some(*Role::ALL.get(*role)?) };
            let tiers = tiers.iter().map(|(tier, reached, kept, trinkets, enhancements)| Some(NeutralTaken { tier: *tier, reached: *reached, kept: *kept, trinkets: named(trinkets)?, enhancements: named(enhancements)? })).collect::<Option<Vec<_>>>()?;
            of_hero.push(NeutralBuild { role, players: *players, tiers });
        }
        heroes.insert(hero.to_ascii_lowercase(), of_hero);
    }
    Some((file.source, file.patch, file.matches, file.minutes, heroes))
}

#[derive(Deserialize, Default)]
struct ProsInFile {
    #[serde(default)]
    source: String,
    #[serde(default)]
    matches: u64,
    #[serde(default)]
    heroes: HashMap<String, Vec<(usize, u64, Vec<ProBoughtInFile>)>>,
}

type ProBoughtInFile = (usize, u64, u32);

#[derive(Deserialize)]
struct BuildInFile {
    role: usize,
    pair: usize,
    matches: u64,
    #[serde(default)]
    start: Vec<Vec<u64>>,
    #[serde(default)]
    items: Vec<Vec<u64>>,
    #[serde(default)]
    talents: Vec<Vec<u64>>,
}

#[derive(Debug)]
pub struct Builds {
    pub made: u64,
    pub source: String,
    pub patch: String,
    pub sampled: u64,
    heroes: HashMap<String, Vec<Build>>,
    orders: HashMap<String, Vec<Order>>,
    against: HashMap<String, HashMap<String, f32>>,
    pub pro_source: String,
    pub pro_matches: u64,
    pros: HashMap<String, Vec<ProBuild>>,
    pub neutral_source: String,
    pub neutral_patch: String,
    pub neutral_matches: u64,
    neutral_minutes: Vec<u32>,
    neutrals: HashMap<String, Vec<NeutralBuild>>,
}

impl Builds {
    pub fn parse(bytes: &[u8]) -> Result<Builds> {
        let wrong = |detail: &str| Error::format(WHAT, detail);
        let file: File = match serde_json::from_slice(bytes) {
            Ok(file) => file,
            Err(error) => {
                if serde_json::from_slice::<Header>(bytes).is_ok_and(|header| header.format != FORMAT) {
                    return Err(wrong("they are of a shape this version of the app does not read"));
                }
                return Err(wrong(&error.to_string()));
            }
        };
        if file.format != FORMAT {
            return Err(wrong("they are of a shape this version of the app does not read"));
        }
        let named = |names: &[String], entry: &[u64], numbers: usize| -> Result<String> {
            let name = (entry.len() == numbers + 1).then(|| names.get(entry[0] as usize)).flatten();
            name.cloned().ok_or_else(|| wrong("a build names something its lists do not have"))
        };
        let bought = |entries: &[Vec<u64>], at_start: bool| -> Result<Vec<Bought>> {
            let read = |entry: &Vec<u64>| {
                let item = named(&file.items, entry, 3)?;
                let (copies, minute) = if at_start { (entry[1].clamp(1, 99) as u32, 0) } else { (1, entry[1].min(999) as u32) };
                Ok(Bought { item, copies, minute, matches: entry[2], wins: entry[3] })
            };
            entries.iter().map(read).collect()
        };
        let taken = |entries: &[Vec<u64>]| -> Result<Vec<Taken>> {
            entries.iter().map(|entry| Ok(Taken { talent: named(&file.skills, entry, 2)?, matches: entry[1], wins: entry[2] })).collect()
        };
        let mut heroes = HashMap::with_capacity(file.heroes.len());
        for (hero, in_file) in &file.heroes {
            let mut builds = Vec::with_capacity(in_file.len());
            for build in in_file {
                let role = Role::ALL.get(build.role).copied().ok_or_else(|| wrong("a build is for a role there is none of"))?;
                if build.pair >= Rank::ALL.len() / 2 {
                    return Err(wrong("a build is for a pair of ranks there is none of"));
                }
                builds.push(Build {
                    role,
                    pair: build.pair,
                    matches: build.matches,
                    start: bought(&build.start, true)?,
                    items: bought(&build.items, false)?,
                    talents: taken(&build.talents)?,
                });
            }
            heroes.insert(hero.to_ascii_lowercase(), builds);
        }
        let listed = |names: &[String], place: usize| names.get(place).cloned().ok_or_else(|| wrong("a build names something its lists do not have"));
        let mut orders = HashMap::with_capacity(file.orders.len());
        for (hero, in_file) in &file.orders {
            let mut of_hero = Vec::with_capacity(in_file.len());
            for (role, matches, points) in in_file {
                let role = Role::ALL.get(*role).copied().ok_or_else(|| wrong("an order of skills is for a role there is none of"))?;
                let skills = points.iter().map(|point| listed(&file.skills, *point)).collect::<Result<Vec<String>>>()?;
                of_hero.push(Order { role, matches: *matches, skills });
            }
            orders.insert(hero.to_ascii_lowercase(), of_hero);
        }
        let mut against = HashMap::with_capacity(file.against.len());
        for (enemy, in_file) in &file.against {
            let mut items = HashMap::with_capacity(in_file.len());
            for (item, hundredths) in in_file {
                items.insert(listed(&file.items, *item)?, *hundredths as f32 / 100.0);
            }
            against.insert(enemy.to_ascii_lowercase(), items);
        }
        let mut pros = HashMap::with_capacity(file.pros.heroes.len());
        for (hero, in_file) in &file.pros.heroes {
            let mut of_hero = Vec::with_capacity(in_file.len());
            for (role, players, bought) in in_file {
                let role = Role::ALL.get(*role).copied().ok_or_else(|| wrong("what pros buy is for a role there is none of"))?;
                let share = |count: u64| if *players == 0 { 0.0 } else { (count as f64 / *players as f64 * 100.0).min(100.0) as f32 };
                let items = bought.iter().map(|(item, count, minute)| Ok(ProItem { item: listed(&file.items, *item)?, share: share(*count), minute: (*minute).min(999) })).collect::<Result<Vec<ProItem>>>()?;
                of_hero.push(ProBuild { role, players: *players, items });
            }
            pros.insert(hero.to_ascii_lowercase(), of_hero);
        }
        let (pro_source, pro_matches) = (file.pros.source, file.pros.matches);
        let (neutral_source, neutral_patch, neutral_matches, neutral_minutes, neutrals) = file.neutrals.and_then(neutrals_from).unwrap_or_default();
        Ok(Builds { made: file.made, source: file.source, patch: file.patch, sampled: file.sampled, heroes, orders, against, pro_source, pro_matches, pros, neutral_source, neutral_patch, neutral_matches, neutral_minutes, neutrals })
    }

    pub fn age_in_days(&self, now: u64) -> u64 {
        now.saturating_sub(self.made) / (24 * 3600)
    }

    fn hero_builds(&self, hero: &str) -> &[Build] {
        with_ascii_lower(hero, |key| self.heroes.get(key).map_or(&[][..], Vec::as_slice))
    }

    fn in_rank(&self, hero: &str, rank: Rank) -> impl Iterator<Item = &Build> {
        let pair = rank.place() / 2;
        self.hero_builds(hero).iter().filter(move |build| build.pair == pair)
    }

    pub fn roles(&self, hero: &str, rank: Rank) -> Vec<Role> {
        let mut builds: Vec<&Build> = self.in_rank(hero, rank).collect();
        builds.sort_by_key(|build| std::cmp::Reverse(build.matches));
        builds.into_iter().map(|build| build.role).collect()
    }

    pub fn of(&self, hero: &str, rank: Rank, role: Role) -> Option<&Build> {
        self.in_rank(hero, rank).find(|build| build.role == role)
    }

    pub fn order(&self, hero: &str, role: Role) -> Option<&Order> {
        let of_hero = with_ascii_lower(hero, |key| self.orders.get(key))?;
        of_hero.iter().find(|order| order.role == role)
    }

    pub fn order_or_fallback(&self, hero: &str, rank: Rank, role: Role) -> Option<(&Order, Option<Role>)> {
        if let Some(exact) = self.order(hero, role) {
            return Some((exact, None));
        }
        let of_hero = with_ascii_lower(hero, |key| self.orders.get(key))?;
        let in_rank = of_hero
            .iter()
            .filter_map(|order| {
                let build = self.of(hero, rank, order.role)?;
                Some((order, build.matches))
            })
            .max_by_key(|(order, build_matches)| (order.matches, *build_matches))
            .map(|(order, _)| order);
        let chosen = in_rank.or_else(|| of_hero.iter().max_by_key(|order| order.matches))?;
        Some((chosen, Some(chosen.role)))
    }

    pub fn times_against(&self, enemy: &str, item: &str) -> Option<f32> {
        let items = with_ascii_lower(enemy, |key| self.against.get(key))?;
        items.get(item).copied().filter(|times| *times > 1.0)
    }

    pub fn bought_against(&self, item: &str) -> Vec<(&str, f32)> {
        let mut against: Vec<(&str, f32)> = self.against.iter().filter_map(|(enemy, items)| Some((enemy.as_str(), *items.get(item)?))).filter(|(_, times)| *times > 1.0).collect();
        against.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        against
    }

    pub fn pro_build(&self, hero: &str, role: Role) -> Option<&ProBuild> {
        let of_hero = with_ascii_lower(hero, |key| self.pros.get(key))?;
        of_hero.iter().find(|pro| pro.role == role)
    }

    pub(crate) fn pro_core_with(&self, hero: &str, role: Role, core: &[&Bought], texts: &GameTexts) -> Vec<&ProItem> {
        let Some(pro) = self.pro_build(hero, role) else { return Vec::new() };
        let most: Vec<&ProItem> = pro.items.iter().filter(|pro| pro.share >= PRO_CORE_SHARE && texts.can_be_bought(&pro.item)).collect();
        let has_recipes = texts.has_recipes();
        most.iter()
            .copied()
            .filter(|pro| {
                with_ascii_lower(&pro.item, |pro_lower| {
                    let in_core = core.iter().any(|item| item.item.eq_ignore_ascii_case(pro_lower) || (has_recipes && texts.is_part_of_lower(pro_lower, &item.item)));
                    if in_core {
                        return false;
                    }
                    if !has_recipes {
                        return true;
                    }
                    let min_share = GOES_ON_SHARE as f32 * pro.share;
                    !most.iter().any(|whole| whole.share >= min_share && texts.is_part_of_lower(pro_lower, &whole.item))
                })
            })
            .collect()
    }

    pub fn pro_core(&self, hero: &str, build: &Build, texts: &GameTexts) -> Vec<&ProItem> {
        if self.pro_build(hero, build.role).is_none() {
            return Vec::new();
        }
        let core = build.core(texts);
        self.pro_core_with(hero, build.role, &core, texts)
    }

    pub(crate) fn others_with<'b>(&self, build: &'b Build, non_core: &[&'b Bought], pro_core: &[&ProItem], enemies: &[&str]) -> Vec<Other<'b>> {
        let by_pros = |item: &Bought| pro_core.iter().any(|pro| pro.item.eq_ignore_ascii_case(&item.item));
        let enemy_tables: Vec<(&str, &HashMap<String, f32>)> = if enemies.is_empty() {
            Vec::new()
        } else {
            enemies.iter().filter_map(|&enemy| Some((enemy, with_ascii_lower(enemy, |key| self.against.get(key))?))).collect()
        };
        let mut others: Vec<Other<'b>> = non_core
            .iter()
            .copied()
            .filter(|item| !by_pros(item))
            .map(|item| {
                let usual = build.share(item.matches);
                if enemy_tables.is_empty() {
                    return Other { item, share: usual, against: Vec::new() };
                }
                let mut against: Vec<(String, f32)> = enemy_tables
                    .iter()
                    .filter_map(|&(enemy, table)| {
                        let times = *table.get(&item.item)?;
                        (times > 1.0).then(|| (enemy.to_string(), times))
                    })
                    .collect();
                against.sort_by(|a, b| b.1.total_cmp(&a.1));
                let more: f32 = against.iter().map(|(_, times)| times).product();
                let share = if against.is_empty() || usual <= 0.0 || !usual.is_finite() || usual >= MOST_SHARE {
                    usual
                } else {
                    let odds = usual / (100.0 - usual) * more;
                    if odds == f32::INFINITY {
                        MOST_SHARE
                    } else if !odds.is_finite() || odds <= 0.0 {
                        usual
                    } else {
                        (100.0 * (odds / (1.0 + odds))).min(MOST_SHARE)
                    }
                };
                Other { item, share, against }
            })
            .collect();
        others.sort_by(|a, b| b.share.total_cmp(&a.share).then(b.item.matches.cmp(&a.item.matches)));
        others
    }

    pub fn others<'b>(&self, hero: &str, build: &'b Build, texts: &GameTexts, enemies: &[&str]) -> Vec<Other<'b>> {
        let (core, non_core) = build.partition_items(texts);
        let pros = self.pro_core_with(hero, build.role, &core, texts);
        self.others_with(build, &non_core, &pros, enemies)
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, &[Build])> {
        self.heroes.iter().map(|(hero, builds)| (hero.as_str(), builds.as_slice()))
    }

    pub fn all_orders(&self) -> impl Iterator<Item = (&str, &Order)> {
        self.orders.iter().flat_map(|(hero, orders)| orders.iter().map(move |order| (hero.as_str(), order)))
    }

    pub fn all_against(&self) -> impl Iterator<Item = (&str, &str, f32)> {
        self.against.iter().flat_map(|(enemy, items)| items.iter().map(move |(item, times)| (enemy.as_str(), item.as_str(), *times)))
    }

    pub fn all_pro_builds(&self) -> impl Iterator<Item = (&str, &ProBuild)> {
        self.pros.iter().flat_map(|(hero, builds)| builds.iter().map(move |pro| (hero.as_str(), pro)))
    }

    pub fn neutral_build(&self, hero: &str, role: Role) -> Option<&NeutralBuild> {
        let of_hero = with_ascii_lower(hero, |key| self.neutrals.get(key))?;
        of_hero.iter().find(|neutral| neutral.role == Some(role)).or_else(|| of_hero.iter().find(|neutral| neutral.role.is_none()))
    }

    pub fn neutral_tiers<'b>(&'b self, hero: &str, role: Role, texts: &GameTexts) -> Option<(&'b NeutralBuild, Vec<NeutralTier<'b>>)> {
        let neutral = self.neutral_build(hero, role)?;
        let game_tiers = texts.neutral_tiers();
        let shown: Vec<NeutralTier<'b>> = neutral
            .tiers
            .iter()
            .filter_map(|taken| {
                let game = game_tiers.iter().find(|tier| tier.tier == taken.tier)?;
                let kept = |entries: &'b [(String, u64)], known: &[String]| -> Vec<(&'b str, f32)> { entries.iter().filter(|(name, _)| known.iter().any(|known| known.eq_ignore_ascii_case(name))).map(|(name, count)| (name.as_str(), taken.share(*count))).collect() };
                let (trinkets, enhancements) = (kept(&taken.trinkets, &game.trinkets), kept(&taken.enhancements, &game.enhancements));
                let pro_minute = taken.tier.checked_sub(1).and_then(|idx| self.neutral_minutes.get(idx as usize)).copied().filter(|&m| m > 0);
                let (minute, minute_from_pros) = match pro_minute {
                    Some(m) => (m, true),
                    None => (game.minute, false),
                };
                (!trinkets.is_empty() || !enhancements.is_empty()).then_some(NeutralTier { tier: taken.tier, minute, minute_from_pros, reached: taken.reached, kept: taken.kept, trinkets, enhancements })
            })
            .collect();
        (!shown.is_empty()).then_some((neutral, shown))
    }

    pub fn all_neutral_builds(&self) -> impl Iterator<Item = (&str, &NeutralBuild)> {
        self.neutrals.iter().flat_map(|(hero, builds)| builds.iter().map(move |neutral| (hero.as_str(), neutral)))
    }
}
