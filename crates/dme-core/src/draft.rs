use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::hash::with_ascii_lower;

pub const NUMBERS_URL: &str = "https://raw.githubusercontent.com/elangrr/Dota2ModEnjoyer/data/draft.json";

pub const NUMBERS_LIMIT: usize = 4 * 1024 * 1024;

pub const FORMAT: u32 = 1;

const WHAT: &str = "the draft helper's numbers";

const PLAYED_SHARE: f64 = 0.10;
const DOUBT: f64 = 400.0;
const ENOUGH_IN_A_ROLE: u64 = 100;
const PERCENT_TO_A_STEP: f64 = 25.0;
const PARTNER_WEIGHT: f32 = 0.5;
const SUPPORT_WEIGHT: f32 = 0.5;
const TREND_LEAST: f32 = 1.0;
const TREND_SURE: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    AllPick,
    CaptainsMode,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::AllPick, Mode::CaptainsMode];

    pub fn name(self) -> &'static str {
        match self {
            Mode::AllPick => "All Pick",
            Mode::CaptainsMode => "Captain's Mode",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Mode::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Ban,
    Pick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmStep {
    pub first: bool,
    pub action: Action,
    pub phase: usize,
    pub slot: usize,
}

pub const CAPTAINS_STEPS: [CmStep; 24] = [
    CmStep { first: true, action: Action::Ban, phase: 0, slot: 0 },
    CmStep { first: true, action: Action::Ban, phase: 0, slot: 1 },
    CmStep { first: false, action: Action::Ban, phase: 0, slot: 0 },
    CmStep { first: false, action: Action::Ban, phase: 0, slot: 1 },
    CmStep { first: true, action: Action::Ban, phase: 0, slot: 2 },
    CmStep { first: false, action: Action::Ban, phase: 0, slot: 2 },
    CmStep { first: false, action: Action::Ban, phase: 0, slot: 3 },
    CmStep { first: true, action: Action::Pick, phase: 0, slot: 0 },
    CmStep { first: false, action: Action::Pick, phase: 0, slot: 0 },
    CmStep { first: true, action: Action::Ban, phase: 1, slot: 3 },
    CmStep { first: true, action: Action::Ban, phase: 1, slot: 4 },
    CmStep { first: false, action: Action::Ban, phase: 1, slot: 4 },
    CmStep { first: false, action: Action::Pick, phase: 1, slot: 1 },
    CmStep { first: true, action: Action::Pick, phase: 1, slot: 1 },
    CmStep { first: true, action: Action::Pick, phase: 1, slot: 2 },
    CmStep { first: false, action: Action::Pick, phase: 1, slot: 2 },
    CmStep { first: false, action: Action::Pick, phase: 1, slot: 3 },
    CmStep { first: true, action: Action::Pick, phase: 1, slot: 3 },
    CmStep { first: true, action: Action::Ban, phase: 2, slot: 5 },
    CmStep { first: false, action: Action::Ban, phase: 2, slot: 5 },
    CmStep { first: true, action: Action::Ban, phase: 2, slot: 6 },
    CmStep { first: false, action: Action::Ban, phase: 2, slot: 6 },
    CmStep { first: true, action: Action::Pick, phase: 2, slot: 4 },
    CmStep { first: false, action: Action::Pick, phase: 2, slot: 4 },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Team,
    Lane,
}

impl Style {
    pub const ALL: [Style; 2] = [Style::Team, Style::Lane];

    pub fn name(self) -> &'static str {
        match self {
            Style::Team => "Team composition",
            Style::Lane => "Lane winning",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Style::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rank {
    Herald,
    Guardian,
    Crusader,
    #[default]
    Archon,
    Legend,
    Ancient,
    Divine,
    Immortal,
}

impl Rank {
    pub const ALL: [Rank; 8] = [Rank::Herald, Rank::Guardian, Rank::Crusader, Rank::Archon, Rank::Legend, Rank::Ancient, Rank::Divine, Rank::Immortal];

    pub fn name(self) -> &'static str {
        match self {
            Rank::Herald => "Herald",
            Rank::Guardian => "Guardian",
            Rank::Crusader => "Crusader",
            Rank::Archon => "Archon",
            Rank::Legend => "Legend",
            Rank::Ancient => "Ancient",
            Rank::Divine => "Divine",
            Rank::Immortal => "Immortal",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Rank::default()
    }

    pub fn place(self) -> usize {
        self as usize
    }

    fn pair(self) -> usize {
        self.place() / 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Carry,
    Mid,
    Offlane,
    SoftSupport,
    HardSupport,
}

impl Role {
    pub const ALL: [Role; 5] = [Role::Carry, Role::Mid, Role::Offlane, Role::SoftSupport, Role::HardSupport];

    pub fn name(self) -> &'static str {
        match self {
            Role::Carry => "Carry",
            Role::Mid => "Mid",
            Role::Offlane => "Offlane",
            Role::SoftSupport => "Soft support",
            Role::HardSupport => "Hard support",
        }
    }

    pub fn as_played(self) -> &'static str {
        match self {
            Role::Carry => "as carry",
            Role::Mid => "in mid",
            Role::Offlane => "in the offlane",
            Role::SoftSupport => "as soft support",
            Role::HardSupport => "as hard support",
        }
    }

    pub fn place(self) -> usize {
        self as usize
    }

    pub fn lane_opponents(self) -> &'static [Role] {
        match self {
            Role::Carry | Role::HardSupport => &[Role::Offlane, Role::SoftSupport],
            Role::Mid => &[Role::Mid],
            Role::Offlane | Role::SoftSupport => &[Role::Carry, Role::HardSupport],
        }
    }

    pub fn lane_weight(self, enemy: Role) -> f32 {
        let core = matches!(self, Role::Carry | Role::Offlane);
        let support = matches!(enemy, Role::SoftSupport | Role::HardSupport);
        if core && support { SUPPORT_WEIGHT } else { 1.0 }
    }

    pub fn lane_partner(self) -> Option<Role> {
        match self {
            Role::Carry => Some(Role::HardSupport),
            Role::HardSupport => Some(Role::Carry),
            Role::Offlane => Some(Role::SoftSupport),
            Role::SoftSupport => Some(Role::Offlane),
            Role::Mid => None,
        }
    }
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
    weeks: u32,
    heroes: Vec<String>,
    ranks: Vec<Played>,
    pairs: Vec<Pairs>,
    #[serde(default)]
    lanes: Vec<Lanes>,
    #[serde(default)]
    weekly: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Weekly {
    ranks: Vec<[Played; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trend {
    pub now: f32,
    pub before: f32,
    pub way: Way,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Rising,
    Falling,
    Level,
}

#[derive(Deserialize)]
struct Played {
    played: Vec<Vec<u64>>,
    won: Vec<Vec<u64>>,
}

#[derive(Deserialize)]
struct Pairs {
    against: Vec<Vec<i16>>,
    with: Vec<Vec<i16>>,
}

#[derive(Deserialize)]
struct Lanes {
    played: Vec<Vec<u64>>,
    won: Vec<Vec<u64>>,
    drawn: Vec<Vec<u64>>,
    against: Vec<Vec<Vec<i16>>>,
    with: Vec<Vec<Vec<i16>>>,
}

#[derive(Debug)]
pub struct Numbers {
    pub made: u64,
    pub source: String,
    pub patch: String,
    pub weeks: u32,
    heroes: Vec<String>,
    places: HashMap<String, usize>,
    ranks: Vec<Played>,
    pairs: Vec<Pairs>,
    lanes: Vec<Lanes>,
    weekly: Vec<[Played; 2]>,
}

impl std::fmt::Debug for Lanes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the lanes of a pair of ranks")
    }
}

impl std::fmt::Debug for Played {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the matches of a rank")
    }
}

impl std::fmt::Debug for Pairs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the tables of {} heroes", self.against.len())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub hero: String,
    pub points: f32,
    pub win_rate: f32,
    pub matches: u64,
    pub pick_rate: f32,
    pub reasons: Vec<Reason>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub hero: String,
    pub beside: bool,
    pub points: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeroMatchup {
    pub vs_enemies: f32,
    pub win_rate: Option<f32>,
    pub enemy_reasons: Vec<Reason>,
    pub lane_points: Option<f32>,
    pub lane_reasons: Vec<Reason>,
}

#[derive(Default)]
struct HeroMask([u64; 16]);

impl HeroMask {
    fn insert(&mut self, hero: usize) {
        if let Some(word) = self.0.get_mut(hero >> 6) {
            *word |= 1u64 << (hero & 63);
        }
    }

    fn contains(&self, hero: usize) -> bool {
        self.0.get(hero >> 6).is_some_and(|word| (word & (1u64 << (hero & 63))) != 0)
    }
}

enum SmallList<T, const N: usize> {
    Stack { buf: [T; N], len: usize },
    Heap(Vec<T>),
}

impl<T: Copy, const N: usize> SmallList<T, N> {
    fn with_fill(fill: T) -> Self {
        Self::Stack { buf: [fill; N], len: 0 }
    }

    fn push(&mut self, value: T) {
        match self {
            Self::Stack { buf, len } if *len < N => {
                buf[*len] = value;
                *len += 1;
            }
            Self::Stack { buf, len } => {
                let mut vec = Vec::with_capacity(*len + 1);
                vec.extend_from_slice(&buf[..*len]);
                vec.push(value);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.push(value),
        }
    }

    fn as_slice(&self) -> &[T] {
        match self {
            Self::Stack { buf, len } => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }

    fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }
}

impl<T: Copy + Default, const N: usize> SmallList<T, N> {
    fn new() -> Self {
        Self::with_fill(T::default())
    }
}

impl Numbers {
    pub fn parse(bytes: &[u8]) -> Result<Numbers> {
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
        let heroes = file.heroes.len();
        if heroes == 0 || heroes > 1000 {
            return Err(wrong("the list of heroes is not one"));
        }
        if file.ranks.len() != Rank::ALL.len() {
            return Err(wrong("there are not eight ranks"));
        }
        if file.pairs.len() != Rank::ALL.len() / 2 {
            return Err(wrong("there are not four pairs of ranks"));
        }
        let by_role = |table: &[Vec<u64>]| table.len() == Role::ALL.len() && table.iter().all(|row| row.len() == heroes);
        let by_hero = |table: &[Vec<i16>]| table.len() == heroes && table.iter().all(|row| row.len() == heroes);
        let fits = file.ranks.iter().all(|rank| by_role(&rank.played) && by_role(&rank.won)) && file.pairs.iter().all(|pair| by_hero(&pair.against) && by_hero(&pair.with));
        if !fits {
            return Err(wrong("a table does not fit the list of heroes"));
        }
        if !file.lanes.is_empty() {
            if file.lanes.len() != Rank::ALL.len() / 2 {
                return Err(wrong("the lanes are not of four pairs of ranks"));
            }
            let by_role_and_hero = |tables: &[Vec<Vec<i16>>]| tables.len() == Role::ALL.len() && tables.iter().all(|table| by_hero(table));
            let lanes_fit = file.lanes.iter().all(|lanes| by_role(&lanes.played) && by_role(&lanes.won) && by_role(&lanes.drawn) && by_role_and_hero(&lanes.against) && by_role_and_hero(&lanes.with));
            if !lanes_fit {
                return Err(wrong("a table of the lanes does not fit the list of heroes"));
            }
        }
        let weekly = file.weekly.and_then(|weekly| serde_json::from_value::<Weekly>(weekly).ok()).map(|weekly| weekly.ranks).filter(|ranks| ranks.len() == Rank::ALL.len() && ranks.iter().flatten().all(|week| by_role(&week.played) && by_role(&week.won))).unwrap_or_default();
        let mut places = HashMap::with_capacity(file.heroes.len());
        for (place, hero) in file.heroes.iter().enumerate() {
            places.insert(hero.to_ascii_lowercase(), place);
        }
        Ok(Numbers { made: file.made, source: file.source, patch: file.patch, weeks: file.weeks, heroes: file.heroes, places, ranks: file.ranks, pairs: file.pairs, lanes: file.lanes, weekly })
    }

    fn place(&self, hero: &str) -> Option<usize> {
        with_ascii_lower(hero, |key| self.places.get(key).copied())
    }

    fn place_list<const N: usize>(&self, heroes: &[&str], excluded: &mut HeroMask) -> SmallList<usize, N> {
        let mut out = SmallList::new();
        for hero in heroes {
            if let Some(place) = self.place(hero) {
                excluded.insert(place);
                out.push(place);
            }
        }
        out
    }

    fn exclude_all(&self, heroes: &[&str], excluded: &mut HeroMask) {
        for hero in heroes {
            if let Some(place) = self.place(hero) {
                excluded.insert(place);
            }
        }
    }

    pub fn has_weeks(&self) -> bool {
        !self.weekly.is_empty()
    }

    pub fn trend(&self, rank: Rank, role: Role, hero: &str) -> Option<Trend> {
        let [newest, before] = self.weekly.get(rank.place())?;
        let hero = self.place(hero)?;
        let at = role.place();
        let week = |week: &Played| -> Option<(f64, f64)> {
            let (matches, wins) = (week.played[at][hero], week.won[at][hero]);
            (matches >= ENOUGH_IN_A_ROLE && wins <= matches).then(|| (wins as f64 / matches as f64, matches as f64))
        };
        let ((now, n_now), (then, n_then)) = (week(newest)?, week(before)?);
        let change = ((now - then) * 100.0) as f32;
        let middle = (now * n_now + then * n_then) / (n_now + n_then);
        let luck = (((middle * (1.0 - middle)).max(0.0) * (1.0 / n_now + 1.0 / n_then)).sqrt() * 100.0) as f32;
        let way = match change {
            change if change >= TREND_LEAST && change >= TREND_SURE * luck => Way::Rising,
            change if change <= -TREND_LEAST && -change >= TREND_SURE * luck => Way::Falling,
            _ => Way::Level,
        };
        Some(Trend { now: (now * 100.0) as f32, before: (then * 100.0) as f32, way })
    }

    pub fn to_ban(&self, rank: Rank, role: Option<Role>, mine: &[&str], left_out: &[&str]) -> Vec<Suggestion> {
        let (ranked, paired) = (&self.ranks[rank.place()], &self.pairs[rank.pair()]);
        let mut excluded = HeroMask::default();
        let mine_list: SmallList<usize, 16> = self.place_list(mine, &mut excluded);
        self.exclude_all(left_out, &mut excluded);
        let mine = mine_list.as_slice();
        let role_targets: Vec<(usize, f64)> = match (mine.is_empty(), role) {
            (true, Some(role)) => (0..self.heroes.len()).filter_map(|hero| Some((hero, ranked.record(hero, Some(role))?.0 as f64))).collect(),
            _ => Vec::new(),
        };

        let mut suggestions = Vec::with_capacity(self.heroes.len());
        for hero in 0..self.heroes.len() {
            if excluded.contains(hero) {
                continue;
            }
            let Some((matches, wins)) = ranked.record(hero, None) else { continue };
            let share = wins as f64 / matches as f64;
            let own = (share - 0.5) * 100.0 * matches as f64 / (matches as f64 + DOUBT);
            let row = &paired.against[hero];
            let (threat, reasons) = if !mine.is_empty() {
                let mut sum = 0.0;
                let mut reasons = Vec::new();
                for &target in mine {
                    let raw = row[target];
                    sum += f64::from(raw) / 10.0;
                    if raw != 0 {
                        reasons.push(Reason { hero: self.heroes[target].clone(), beside: false, points: f32::from(raw) / 10.0 });
                    }
                }
                (sum / mine.len() as f64, reasons)
            } else if !role_targets.is_empty() {
                let (mut sum, mut weight) = (0.0, 0.0);
                for &(target, w) in &role_targets {
                    if target != hero {
                        sum += (f64::from(row[target]) / 10.0) * w;
                        weight += w;
                    }
                }
                (if weight > 0.0 { sum / weight } else { 0.0 }, Vec::new())
            } else {
                (0.0, Vec::new())
            };
            suggestions.push(Suggestion::with_points(self.heroes[hero].clone(), (own + threat) as f32, share, matches, reasons));
        }
        best_first(&mut suggestions);
        suggestions
    }

    pub fn to_ban_in_draft(&self, rank: Rank, role: Option<Role>, mine: &[&str], team: &[&str], enemies: &[&str], left_out: &[&str]) -> Vec<Suggestion> {
        if team.is_empty() && enemies.is_empty() {
            return self.to_ban(rank, role, mine, left_out);
        }
        let (ranked, paired) = (&self.ranks[rank.place()], &self.pairs[rank.pair()]);
        let mut excluded = HeroMask::default();
        let mine_list: SmallList<usize, 16> = self.place_list(mine, &mut excluded);
        let team_list: SmallList<usize, 8> = self.place_list(team, &mut excluded);
        let enemies_list: SmallList<usize, 8> = self.place_list(enemies, &mut excluded);
        self.exclude_all(left_out, &mut excluded);
        let targets = if team_list.is_empty() { mine_list.as_slice() } else { team_list.as_slice() };
        let enemies = enemies_list.as_slice();

        let mut suggestions = Vec::with_capacity(self.heroes.len());
        for hero in 0..self.heroes.len() {
            if excluded.contains(hero) {
                continue;
            }
            let Some((matches, wins)) = ranked.record(hero, None) else { continue };
            let share = wins as f64 / matches as f64;
            let own = (share - 0.5) * 100.0 * matches as f64 / (matches as f64 + DOUBT);
            let against_row = &paired.against[hero];
            let with_row = &paired.with[hero];
            let mut against_sum = 0.0;
            let mut with_sum = 0.0;
            let mut reasons = Vec::new();
            for &ally in targets {
                let raw = against_row[ally];
                against_sum += f64::from(raw) / 10.0;
                if raw != 0 {
                    reasons.push(Reason { hero: self.heroes[ally].clone(), beside: false, points: f32::from(raw) / 10.0 });
                }
            }
            for &enemy in enemies {
                let raw = with_row[enemy];
                with_sum += f64::from(raw) / 10.0;
                if raw != 0 {
                    reasons.push(Reason { hero: self.heroes[enemy].clone(), beside: true, points: f32::from(raw) / 10.0 });
                }
            }
            let threat = if targets.is_empty() { 0.0 } else { against_sum / targets.len() as f64 };
            let synergy = if enemies.is_empty() { 0.0 } else { with_sum / enemies.len() as f64 };
            suggestions.push(Suggestion::with_points(self.heroes[hero].clone(), (own + threat + synergy) as f32, share, matches, reasons));
        }
        best_first(&mut suggestions);
        suggestions
    }

    pub fn suggest_popular(&self, rank: Rank, role: Role, picked: &[&str]) -> Vec<Suggestion> {
        let ranked = &self.ranks[rank.place()];
        let mut excluded = HeroMask::default();
        self.exclude_all(picked, &mut excluded);
        let total_role_picks: u64 = ranked.played[role.place()].iter().copied().fold(0u64, u64::saturating_add);
        let total_matches = (total_role_picks as f64 / 2.0).max(1.0);
        let mut suggestions = Vec::with_capacity(self.heroes.len() / 2);
        for hero in 0..self.heroes.len() {
            if excluded.contains(hero) {
                continue;
            }
            let Some((matches, wins)) = ranked.record(hero, Some(role)) else { continue };
            let share = wins as f64 / matches as f64;
            let own = (share - 0.5) * 100.0 * matches as f64 / (matches as f64 + DOUBT);
            let mut suggestion = Suggestion::with_points(self.heroes[hero].clone(), own as f32, share, matches, Vec::new());
            suggestion.pick_rate = ((matches as f64 / total_matches) * 100.0).min(100.0) as f32;
            suggestions.push(suggestion);
        }
        suggestions.sort_by(|a, b| b.matches.cmp(&a.matches).then_with(|| b.win_rate.total_cmp(&a.win_rate)));
        suggestions
    }

    pub fn knows(&self, hero: &str) -> bool {
        self.place(hero).is_some()
    }

    pub fn is_played_in(&self, rank: Rank, role: Role, hero: &str) -> bool {
        self.place(hero).is_some_and(|hero| self.ranks[rank.place()].record(hero, Some(role)).is_some())
    }

    pub fn has_lanes(&self) -> bool {
        !self.lanes.is_empty()
    }

    pub fn age_in_days(&self, now: u64) -> u64 {
        now.saturating_sub(self.made) / (24 * 3600)
    }

    pub fn suggest(&self, rank: Rank, role: Option<Role>, team: &[&str], enemies: &[&str]) -> Vec<Suggestion> {
        let (ranked, paired) = (&self.ranks[rank.place()], &self.pairs[rank.pair()]);
        let mut excluded = HeroMask::default();
        let team_list: SmallList<usize, 8> = self.place_list(team, &mut excluded);
        let enemies_list: SmallList<usize, 8> = self.place_list(enemies, &mut excluded);
        let (team, enemies) = (team_list.as_slice(), enemies_list.as_slice());

        let mut suggestions = Vec::with_capacity(if role.is_some() { self.heroes.len() / 2 } else { self.heroes.len() });
        for hero in 0..self.heroes.len() {
            if excluded.contains(hero) {
                continue;
            }
            let Some((matches, wins)) = ranked.record(hero, role) else { continue };
            let share = wins as f64 / matches as f64;
            let own = (share - 0.5) * 100.0 * matches as f64 / (matches as f64 + DOUBT);
            let against_row = &paired.against[hero];
            let with_row = &paired.with[hero];
            let mut reason_sum = 0.0_f32;
            let mut reasons = Vec::new();
            for &enemy in enemies {
                let raw = against_row[enemy];
                if raw != 0 {
                    let points = f32::from(raw) / 10.0;
                    reason_sum += points;
                    reasons.push(Reason { hero: self.heroes[enemy].clone(), beside: false, points });
                }
            }
            for &friend in team {
                let raw = with_row[friend];
                if raw != 0 {
                    let points = f32::from(raw) / 10.0;
                    reason_sum += points;
                    reasons.push(Reason { hero: self.heroes[friend].clone(), beside: true, points });
                }
            }
            suggestions.push(Suggestion::with_points(self.heroes[hero].clone(), own as f32 + reason_sum, share, matches, reasons));
        }
        best_first(&mut suggestions);
        suggestions
    }

    pub fn suggest_in_lane(&self, rank: Rank, role: Role, partner: &[&str], opponents: &[(&str, Role)], picked: &[&str]) -> Vec<Suggestion> {
        let Some(lanes) = self.lanes.get(rank.pair()) else { return Vec::new() };
        let ranked = &self.ranks[rank.place()];
        let at = role.place();
        let mut excluded = HeroMask::default();
        self.exclude_all(picked, &mut excluded);
        let mut partner_list: SmallList<usize, 4> = SmallList::new();
        for hero in partner {
            if let Some(place) = self.place(hero) {
                partner_list.push(place);
            }
        }
        let mut opponent_list: SmallList<(usize, f32), 4> = SmallList::new();
        for (hero, enemy) in opponents {
            if let Some(place) = self.place(hero) {
                opponent_list.push((place, role.lane_weight(*enemy)));
            }
        }
        let (partner, opponents) = (partner_list.as_slice(), opponent_list.as_slice());

        let (played_row, won_row, drawn_row) = (&lanes.played[at], &lanes.won[at], &lanes.drawn[at]);
        let (mut all, mut won_all, mut drawn_all) = (0u64, 0u64, 0u64);
        for hero in 0..self.heroes.len() {
            let (met, won, drawn) = (played_row[hero], won_row[hero], drawn_row[hero]);
            if met > 0 && won.checked_add(drawn).is_some_and(|total| total <= met) {
                all = all.saturating_add(met);
                won_all = won_all.saturating_add(won);
                drawn_all = drawn_all.saturating_add(drawn);
            }
        }
        if all == 0 {
            return Vec::new();
        }
        let usual = (won_all as f64 + drawn_all as f64 / 2.0) / all as f64;
        let against_table = &lanes.against[at];
        let with_table = &lanes.with[at];

        let mut suggestions = Vec::with_capacity(self.heroes.len() / 2);
        for hero in 0..self.heroes.len() {
            if excluded.contains(hero) || ranked.record(hero, Some(role)).is_none() {
                continue;
            }
            let (met, won, drawn) = (played_row[hero], won_row[hero], drawn_row[hero]);
            if met == 0 || !won.checked_add(drawn).is_some_and(|total| total <= met) {
                continue;
            }
            let share = (won as f64 + drawn as f64 / 2.0) / met as f64;
            let own = (share - usual) * 100.0 * met as f64 / (met as f64 + DOUBT);
            let against_row = &against_table[hero];
            let with_row = &with_table[hero];
            let mut reason_sum = 0.0_f32;
            let mut reasons = Vec::new();
            for &(enemy, weight) in opponents {
                let points = f32::from(against_row[enemy]) / 10.0 * weight;
                if points != 0.0 {
                    reason_sum += points;
                    reasons.push(Reason { hero: self.heroes[enemy].clone(), beside: false, points });
                }
            }
            for &friend in partner {
                let points = f32::from(with_row[friend]) / 10.0 * PARTNER_WEIGHT;
                if points != 0.0 {
                    reason_sum += points;
                    reasons.push(Reason { hero: self.heroes[friend].clone(), beside: true, points });
                }
            }
            suggestions.push(Suggestion::with_points(self.heroes[hero].clone(), own as f32 + reason_sum, share, met, reasons));
        }
        best_first(&mut suggestions);
        suggestions
    }

    pub fn hero_matchup(
        &self,
        rank: Rank,
        role: Role,
        hero: &str,
        enemies: &[&str],
        lane_partner: Option<&str>,
        lane_opponents: &[(&str, Role)],
    ) -> Option<HeroMatchup> {
        let hero_idx = self.place(hero)?;
        let ranked = &self.ranks[rank.place()];
        let paired = &self.pairs[rank.pair()];
        let win_rate = ranked.record(hero_idx, Some(role)).map(|(matches, wins)| (wins as f64 / matches as f64 * 100.0) as f32);

        let against_row = &paired.against[hero_idx];
        let mut seen_enemies = HeroMask::default();
        seen_enemies.insert(hero_idx);
        let mut vs_enemies = 0.0_f32;
        let mut enemy_reasons = Vec::new();
        for enemy in enemies {
            if let Some(enemy_idx) = self.place(enemy)
                && !seen_enemies.contains(enemy_idx)
            {
                seen_enemies.insert(enemy_idx);
                let raw = against_row[enemy_idx];
                if raw != 0 {
                    let points = f32::from(raw) / 10.0;
                    vs_enemies += points;
                    enemy_reasons.push(Reason { hero: self.heroes[enemy_idx].clone(), beside: false, points });
                }
            }
        }
        if enemy_reasons.len() > 1 {
            enemy_reasons.sort_by(|a, b| b.points.abs().total_cmp(&a.points.abs()));
        }

        let partner_idx = lane_partner.and_then(|p| self.place(p)).filter(|&idx| idx != hero_idx);
        let mut seen_opponents = HeroMask::default();
        seen_opponents.insert(hero_idx);
        let mut resolved_opponents: SmallList<(usize, f32), 4> = SmallList::new();
        for &(opp, opp_role) in lane_opponents {
            if let Some(opp_idx) = self.place(opp)
                && !seen_opponents.contains(opp_idx)
            {
                seen_opponents.insert(opp_idx);
                resolved_opponents.push((opp_idx, role.lane_weight(opp_role)));
            }
        }

        let (lane_points, lane_reasons) = match self.lanes.get(rank.pair()) {
            Some(lanes) if partner_idx.is_some() || !resolved_opponents.is_empty() => {
                let at = role.place();
                let lane_against = &lanes.against[at][hero_idx];
                let lane_with = &lanes.with[at][hero_idx];
                let mut sum = 0.0_f32;
                let mut reasons = Vec::new();
                for &(opp_idx, weight) in resolved_opponents.as_slice() {
                    let points = f32::from(lane_against[opp_idx]) / 10.0 * weight;
                    if points != 0.0 {
                        sum += points;
                        reasons.push(Reason { hero: self.heroes[opp_idx].clone(), beside: false, points });
                    }
                }
                if let Some(partner) = partner_idx {
                    let points = f32::from(lane_with[partner]) / 10.0 * PARTNER_WEIGHT;
                    if points != 0.0 {
                        sum += points;
                        reasons.push(Reason { hero: self.heroes[partner].clone(), beside: true, points });
                    }
                }
                if reasons.len() > 1 {
                    reasons.sort_by(|a, b| b.points.abs().total_cmp(&a.points.abs()));
                }
                (Some(sum), reasons)
            }
            _ => (None, Vec::new()),
        };

        Some(HeroMatchup { vs_enemies, win_rate, enemy_reasons, lane_points, lane_reasons })
    }
}

impl Suggestion {
    fn with_points(hero: String, points: f32, share: f64, matches: u64, mut reasons: Vec<Reason>) -> Suggestion {
        if reasons.len() > 1 {
            reasons.sort_by(|a, b| b.points.abs().total_cmp(&a.points.abs()));
        }
        Suggestion { hero, points, win_rate: (share * 100.0) as f32, matches, pick_rate: 0.0, reasons }
    }
}

fn best_first(suggestions: &mut [Suggestion]) {
    suggestions.sort_by(|a, b| b.points.total_cmp(&a.points));
}

impl Numbers {
    pub fn chance(&self, rank: Rank, team: &[(&str, Role)], enemies: &[(&str, Role)]) -> f32 {
        let (ranked, paired) = (&self.ranks[rank.place()], &self.pairs[rank.pair()]);
        let place_side = |heroes: &[(&str, Role)]| -> SmallList<(usize, Role), 8> {
            let mut out = SmallList::with_fill((0, Role::Carry));
            for (hero, role) in heroes {
                if let Some(place) = self.place(hero) {
                    out.push((place, *role));
                }
            }
            out
        };
        let (team_list, enemies_list) = (place_side(team), place_side(enemies));
        let (team, enemies) = (team_list.as_slice(), enemies_list.as_slice());
        let own = |side: &[(usize, Role)]| -> f64 { side.iter().map(|(hero, role)| ranked.edge(*hero, *role)).sum() };
        let beside = |side: &[(usize, Role)]| -> f64 {
            let pairs = side.iter().enumerate().flat_map(|(place, (hero, _))| side[place + 1..].iter().map(move |(other, _)| (*hero, *other)));
            pairs.map(|(hero, other)| f64::from(paired.with[hero][other]) / 10.0).sum()
        };
        let against: f64 = team.iter().flat_map(|(hero, _)| enemies.iter().map(move |(enemy, _)| f64::from(paired.against[*hero][*enemy]) / 10.0)).sum();
        let ahead = own(team) - own(enemies) + beside(team) - beside(enemies) + against;
        (100.0 / (1.0 + (-ahead / PERCENT_TO_A_STEP).exp())) as f32
    }
}

impl Played {
    fn edge(&self, hero: usize, role: Role) -> f64 {
        let sum = |table: &[Vec<u64>]| -> u64 { table.iter().map(|row| row[hero]).fold(0u64, u64::saturating_add) };
        let there = (self.played[role.place()][hero], self.won[role.place()][hero]);
        let (matches, wins) = if there.0 >= ENOUGH_IN_A_ROLE { there } else { (sum(&self.played), sum(&self.won)) };
        if matches == 0 || wins > matches {
            return 0.0;
        }
        (wins as f64 / matches as f64 - 0.5) * 100.0 * matches as f64 / (matches as f64 + DOUBT)
    }

    fn record(&self, hero: usize, role: Option<Role>) -> Option<(u64, u64)> {
        let sum = |table: &[Vec<u64>]| -> u64 { table.iter().map(|row| row[hero]).fold(0u64, u64::saturating_add) };
        match role {
            Some(role) => {
                let at = role.place();
                let (matches, wins) = (self.played[at][hero], self.won[at][hero]);
                if matches == 0 || wins > matches {
                    return None;
                }
                let all = sum(&self.played);
                (matches as f64 >= PLAYED_SHARE * all as f64).then_some((matches, wins))
            }
            None => {
                let all = sum(&self.played);
                if all == 0 {
                    return None;
                }
                let wins = sum(&self.won);
                (wins <= all).then_some((all, wins))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const AXE: &str = "npc_dota_hero_axe";
    const LINA: &str = "npc_dota_hero_lina";
    const PUDGE: &str = "npc_dota_hero_pudge";
    const SVEN: &str = "npc_dota_hero_sven";

    fn file() -> serde_json::Value {
        let played = json!([[0, 0, 2000, 8000], [0, 9000, 2000, 0], [10000, 0, 2000, 0], [0, 1000, 2000, 0], [0, 0, 2000, 0]]);
        let won = json!([[0, 0, 1000, 4000], [0, 4500, 1000, 0], [5000, 0, 1000, 0], [0, 500, 1000, 0], [0, 0, 1000, 0]]);
        let against = json!([[0, -30, 5, 0], [30, 0, -20, 0], [-5, 20, 0, 0], [0, 0, 0, 0]]);
        let with = json!([[0, 0, 0, 0], [0, 0, 0, 15], [0, 0, 0, 0], [0, 15, 0, 0]]);
        let rank = json!({ "played": played, "won": won });
        let pair = json!({ "against": against, "with": with });
        let ranks = json!([rank, rank, rank, rank, rank, rank, rank, rank]);
        json!({ "format": 1, "made": 1_000_000, "source": "STRATZ", "patch": "7.41f", "weeks": 4, "heroes": [AXE, LINA, PUDGE, SVEN], "ranks": ranks, "pairs": [pair, pair, pair, pair] })
    }

    fn read(file: &serde_json::Value) -> Result<Numbers> {
        Numbers::parse(file.to_string().as_bytes())
    }

    fn names(suggestions: &[Suggestion]) -> Vec<&str> {
        suggestions.iter().map(|suggestion| suggestion.hero.as_str()).collect()
    }

    #[test]
    fn the_file_says_whose_numbers_it_has_and_how_old_they_are() {
        let numbers = read(&file()).unwrap();
        assert_eq!((numbers.source.as_str(), numbers.patch.as_str(), numbers.weeks), ("STRATZ", "7.41f", 4));
        assert!(numbers.knows(AXE) && !numbers.knows("npc_dota_hero_new"));
        let day = 24 * 3600;
        assert_eq!(numbers.age_in_days(1_000_000 + 3 * day + 5), 3);
        assert_eq!(numbers.age_in_days(1_000_000 + day - 1), 0);
        assert_eq!(numbers.age_in_days(5), 0, "a clock that is behind makes them new, not older than time");
    }

    #[test]
    fn a_file_of_another_shape_is_refused() {
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut file = file();
            change(&mut file);
            read(&file).unwrap_err().to_string()
        };
        assert!(refused(&|file| file["format"] = json!(2)).contains("this version of the app does not read"));
        assert!(refused(&|file| file["heroes"] = json!([])).contains("list of heroes"));
        assert!(refused(&|file| file["ranks"].as_array_mut().unwrap().truncate(7)).contains("eight ranks"));
        assert!(refused(&|file| file["pairs"].as_array_mut().unwrap().truncate(3)).contains("four pairs"));
        assert!(refused(&|file| file["pairs"][2]["against"][1] = json!([30, 0, -20])).contains("does not fit"));
        assert!(refused(&|file| file["pairs"][0]["with"].as_array_mut().unwrap().truncate(3)).contains("does not fit"));
        assert!(refused(&|file| file["ranks"][1]["played"].as_array_mut().unwrap().truncate(4)).contains("does not fit"));
        assert!(refused(&|file| file["ranks"][3]["won"][0] = json!([1])).contains("does not fit"));
        assert!(Numbers::parse(b"nonsense").is_err());
        assert!(Numbers::parse(b"{}").is_err());
    }

    #[test]
    fn with_nothing_picked_every_hero_is_suggested_by_its_own_share_of_wins() {
        let mut file = file();
        file["ranks"][1]["won"][0][3] = json!(4800);
        let numbers = read(&file).unwrap();
        let suggestions = numbers.suggest(Rank::Guardian, None, &[], &[]);
        assert_eq!(names(&suggestions), [SVEN, AXE, LINA, PUDGE], "the best first, the rest in the order of the file");
        assert_eq!((suggestions[0].win_rate, suggestions[0].matches), (60.0, 8000));
        assert!(suggestions[0].points > 9.0 && suggestions[0].points < 10.0, "a little less than the 10% it shows");
        assert_eq!((suggestions[2].win_rate, suggestions[2].matches), (50.0, 10000));
        assert!(suggestions[0].reasons.is_empty());
        assert_eq!(names(&numbers.suggest(Rank::Immortal, None, &[], &[])), [AXE, LINA, PUDGE, SVEN]);
        assert_eq!(names(&numbers.suggest(Rank::Herald, None, &[], &[])), [AXE, LINA, PUDGE, SVEN]);
    }

    #[test]
    fn heroes_that_do_well_against_the_enemy_come_first() {
        let numbers = read(&file()).unwrap();
        let suggestions = numbers.suggest(Rank::Legend, None, &[], &[AXE]);
        assert_eq!(names(&suggestions), [LINA, SVEN, PUDGE], "the enemy's hero is not there to pick");
        assert_eq!(suggestions[0].points, 3.0);
        assert_eq!(suggestions[0].reasons, [Reason { hero: AXE.to_string(), beside: false, points: 3.0 }]);
        assert_eq!(suggestions[2].points, -0.5);
        assert!(suggestions[1].reasons.is_empty(), "a hero that changes nothing is no reason");

        let lina = &numbers.suggest(Rank::Legend, None, &[], &[PUDGE, AXE])[0];
        assert_eq!((lina.hero.as_str(), lina.points), (LINA, 1.0));
        let said: Vec<(&str, f32)> = lina.reasons.iter().map(|reason| (reason.hero.as_str(), reason.points)).collect();
        assert_eq!(said, [(AXE, 3.0), (PUDGE, -2.0)]);
    }

    #[test]
    fn heroes_that_do_well_beside_the_team_come_first() {
        let numbers = read(&file()).unwrap();
        let suggestions = numbers.suggest(Rank::Herald, None, &[LINA], &[]);
        assert_eq!(names(&suggestions), [SVEN, AXE, PUDGE]);
        assert_eq!(suggestions[0].reasons, [Reason { hero: LINA.to_string(), beside: true, points: 1.5 }]);
        assert_eq!(numbers.suggest(Rank::Herald, None, &[LINA, "npc_dota_hero_new"], &["npc_dota_hero_newer"]), suggestions);
    }

    #[test]
    fn a_role_shows_the_heroes_that_are_played_in_it() {
        let numbers = read(&file()).unwrap();
        let in_role = |role: Role| numbers.suggest(Rank::Guardian, Some(role), &[], &[]);
        assert_eq!(names(&in_role(Role::Carry)), [PUDGE, SVEN]);
        assert_eq!(names(&in_role(Role::Mid)), [LINA, PUDGE]);
        assert_eq!(names(&in_role(Role::Offlane)), [AXE, PUDGE]);
        assert_eq!(names(&in_role(Role::SoftSupport)), [LINA, PUDGE]);
        assert_eq!(names(&in_role(Role::HardSupport)), [PUDGE]);
        assert_eq!(in_role(Role::Carry)[1].matches, 8000, "the matches in that role");
    }

    #[test]
    fn a_hero_with_few_matches_in_a_role_is_not_believed_much() {
        let mut file = file();
        (file["ranks"][0]["played"][0][3], file["ranks"][0]["won"][0][3]) = (json!(100), json!(60));
        (file["ranks"][1]["played"][0][3], file["ranks"][1]["won"][0][3]) = (json!(10000), json!(6000));
        let numbers = read(&file).unwrap();
        let sven = |rank: Rank| numbers.suggest(rank, Some(Role::Carry), &[], &[]).into_iter().find(|suggestion| suggestion.hero == SVEN).unwrap();
        let (few, many) = (sven(Rank::Herald), sven(Rank::Guardian));
        assert_eq!((few.win_rate, many.win_rate), (60.0, 60.0));
        assert_eq!(few.points, 2.0, "10% more than half, of which a fifth is believed");
        assert!(many.points > 9.5 && many.points < 10.0);
    }

    #[test]
    fn a_hero_the_file_is_wrong_about_is_left_out() {
        let mut file = file();
        file["ranks"][1]["won"][2][0] = json!(99_999);
        let numbers = read(&file).unwrap();
        assert_eq!(names(&numbers.suggest(Rank::Guardian, Some(Role::Offlane), &[], &[])), [PUDGE]);
        for role in 0..5 {
            file["ranks"][1]["played"][role][2] = json!(0);
            file["ranks"][1]["won"][role][2] = json!(0);
        }
        file["ranks"][1]["won"][2][0] = json!(5000);
        let numbers = read(&file).unwrap();
        assert_eq!(names(&numbers.suggest(Rank::Guardian, None, &[], &[])), [AXE, LINA, SVEN]);
    }

    #[test]
    fn a_whole_draft_is_weighed_one_team_against_the_other() {
        let numbers = read(&file()).unwrap();
        let rank = Rank::Guardian;
        let chance = |team: &[(&str, Role)], enemies: &[(&str, Role)]| numbers.chance(rank, team, enemies);
        assert_eq!(chance(&[(AXE, Role::Offlane)], &[(SVEN, Role::Carry)]), 50.0);
        assert_eq!(chance(&[], &[]), 50.0);

        let lina = chance(&[(LINA, Role::Mid)], &[(AXE, Role::Offlane)]);
        assert!(lina > 52.9 && lina < 53.1, "{lina}");
        let axe = chance(&[(AXE, Role::Offlane)], &[(LINA, Role::Mid)]);
        assert!((lina + axe - 100.0).abs() < 0.001, "what one team has, the other lacks");

        let with_sven = chance(&[(LINA, Role::Mid), (SVEN, Role::Carry)], &[(AXE, Role::Offlane)]);
        assert!(with_sven > lina + 1.3 && with_sven < lina + 1.6, "{with_sven}");
        let against_pudge = chance(&[(LINA, Role::Mid), (SVEN, Role::Carry)], &[(AXE, Role::Offlane), (PUDGE, Role::Mid)]);
        assert!(against_pudge < with_sven - 1.9 && against_pudge > 50.0, "{against_pudge}");

        assert_eq!(chance(&[(LINA, Role::Mid), ("npc_dota_hero_new", Role::Carry)], &[(AXE, Role::Offlane)]), lina);
        let mut file = file();
        file["pairs"][0]["against"][1][0] = json!(3000);
        let sure = read(&file).unwrap().chance(rank, &[(LINA, Role::Mid)], &[(AXE, Role::Offlane)]);
        assert!(sure > 99.0 && sure < 100.0, "{sure}");
    }

    #[test]
    fn a_hero_counts_by_how_it_does_in_the_role_it_is_played_in() {
        let mut file = file();
        file["ranks"][1]["won"][3][1] = json!(600);
        let numbers = read(&file).unwrap();
        let chance = |role: Role| numbers.chance(Rank::Guardian, &[(LINA, role)], &[]);
        assert_eq!(chance(Role::Mid), 50.0);
        let support = chance(Role::SoftSupport);
        assert!(support > 57.0 && support < 57.2, "10% more than half, of which 1000 matches make 7% believed: {support}");
        let carry = chance(Role::Carry);
        assert!(carry > 50.9 && carry < 51.0, "{carry}");
    }

    #[test]
    fn the_two_ranks_of_a_pair_share_what_heroes_do_to_each_other() {
        let mut file = file();
        file["pairs"][2]["against"][1][0] = json!(80);
        let numbers = read(&file).unwrap();
        let lina = |rank: Rank| numbers.suggest(rank, None, &[], &[AXE])[0].points;
        assert_eq!((lina(Rank::Legend), lina(Rank::Ancient)), (8.0, 8.0));
        assert_eq!((lina(Rank::Archon), lina(Rank::Divine)), (3.0, 3.0));
        let chance = |rank: Rank| numbers.chance(rank, &[(LINA, Role::Mid)], &[(AXE, Role::Offlane)]);
        assert_eq!(chance(Rank::Legend), chance(Rank::Ancient));
        assert!(chance(Rank::Legend) > chance(Rank::Archon));
    }

    fn file_with_lanes() -> serde_json::Value {
        let mut file = file();
        let none = json!([[0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]]);
        let lanes = json!({
            "played": [[0, 0, 1000, 1000], [0, 1000, 1000, 0], [1000, 0, 1000, 0], [0, 1000, 1000, 0], [0, 0, 1000, 0]],
            "won": [[0, 0, 500, 600], [0, 400, 500, 0], [400, 0, 500, 0], [0, 500, 500, 0], [0, 0, 500, 0]],
            "drawn": [[0, 0, 0, 0], [0, 200, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
            "against": [none, none, none, none, none],
            "with": [none, none, none, none, none],
        });
        file["lanes"] = json!([lanes, lanes, lanes, lanes]);
        file
    }

    #[test]
    fn a_file_without_lanes_is_read_and_says_nothing_of_them() {
        let numbers = read(&file()).unwrap();
        assert!(!numbers.has_lanes());
        assert!(numbers.suggest_in_lane(Rank::Legend, Role::Carry, &[], &[], &[]).is_empty());
        assert!(numbers.suggest(Rank::Legend, Some(Role::Carry), &[], &[]).len() == 2, "the rest of the page is as before");
        assert!(read(&file_with_lanes()).unwrap().has_lanes());

        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut file = file_with_lanes();
            change(&mut file);
            read(&file).unwrap_err().to_string()
        };
        assert!(refused(&|file| file["lanes"].as_array_mut().unwrap().truncate(3)).contains("four pairs"));
        assert!(refused(&|file| file["lanes"][1]["drawn"].as_array_mut().unwrap().truncate(4)).contains("lanes does not fit"));
        assert!(refused(&|file| file["lanes"][2]["against"][4][3] = json!([0, 0])).contains("lanes does not fit"));
        assert!(refused(&|file| file["lanes"][0]["with"].as_array_mut().unwrap().truncate(4)).contains("lanes does not fit"));
    }

    #[test]
    fn in_a_lane_a_hero_is_weighed_by_how_its_lanes_go() {
        let mut file = file_with_lanes();
        let numbers = read(&file).unwrap();
        let carries = numbers.suggest_in_lane(Rank::Legend, Role::Carry, &[], &[], &[]);
        assert_eq!(names(&carries), [SVEN, PUDGE], "only the heroes played in the role");
        assert_eq!(carries[0].win_rate, 60.0);
        assert!((carries[0].points - 5.0 * 1000.0 / 1400.0).abs() < 0.001, "{}", carries[0].points);
        assert!((carries[1].points + carries[0].points).abs() < 0.001, "Pudge loses as much against the usual");
        let mids = numbers.suggest_in_lane(Rank::Legend, Role::Mid, &[], &[], &[]);
        assert_eq!((names(&mids), mids[0].win_rate, mids[0].points), (vec![LINA, PUDGE], 50.0, 0.0));

        file["lanes"][2]["against"][0][2][0] = json!(80);
        file["lanes"][2]["with"][0][3][1] = json!(30);
        let numbers = read(&file).unwrap();
        let carries = numbers.suggest_in_lane(Rank::Ancient, Role::Carry, &[LINA], &[(AXE, Role::Offlane)], &[LINA, AXE]);
        assert_eq!(names(&carries), [SVEN, PUDGE]);
        assert_eq!(carries[0].reasons, [Reason { hero: LINA.to_string(), beside: true, points: 1.5 }]);
        assert_eq!(carries[1].reasons, [Reason { hero: AXE.to_string(), beside: false, points: 8.0 }]);
        assert!((carries[1].points - (8.0 - 5.0 * 1000.0 / 1400.0)).abs() < 0.001);
        assert_eq!(names(&numbers.suggest_in_lane(Rank::Ancient, Role::Carry, &[], &[(AXE, Role::Offlane)], &[AXE])), [PUDGE, SVEN]);
        let half = &numbers.suggest_in_lane(Rank::Ancient, Role::Carry, &[], &[(AXE, Role::SoftSupport)], &[AXE])[1];
        assert_eq!(half.reasons, [Reason { hero: AXE.to_string(), beside: false, points: 4.0 }]);
        assert_eq!(Role::HardSupport.lane_weight(Role::SoftSupport), 1.0);
        assert_eq!(names(&numbers.suggest_in_lane(Rank::Herald, Role::Carry, &[], &[(AXE, Role::Offlane)], &[AXE, SVEN])), [PUDGE]);
        assert!(numbers.suggest_in_lane(Rank::Herald, Role::Carry, &[], &[(AXE, Role::Offlane)], &[])[1].reasons.is_empty(), "nothing in that pair");
    }

    #[test]
    fn each_role_meets_the_roles_of_its_lane() {
        assert_eq!(Role::Mid.lane_opponents(), [Role::Mid]);
        assert_eq!(Role::Carry.lane_opponents(), [Role::Offlane, Role::SoftSupport]);
        assert_eq!(Role::Offlane.lane_opponents(), [Role::Carry, Role::HardSupport]);
        assert_eq!(Role::Mid.lane_partner(), None);
        assert_eq!((Role::Carry.lane_weight(Role::Offlane), Role::Carry.lane_weight(Role::SoftSupport)), (1.0, 0.5));
        assert_eq!((Role::Offlane.lane_weight(Role::Carry), Role::Offlane.lane_weight(Role::HardSupport)), (1.0, 0.5));
        assert_eq!((Role::Mid.lane_weight(Role::Mid), Role::SoftSupport.lane_weight(Role::HardSupport)), (1.0, 1.0));
        for role in Role::ALL {
            if let Some(partner) = role.lane_partner() {
                assert_eq!(partner.lane_partner(), Some(role));
                assert_eq!(partner.lane_opponents(), role.lane_opponents());
                assert!(role.lane_opponents().iter().all(|enemy| enemy.lane_opponents().contains(&role)), "what {role:?} meets meets it");
            }
        }
        assert_eq!(Style::default(), Style::Team);
        assert!(Style::Team.is_default() && !Style::Lane.is_default());
        assert_eq!(serde_json::to_string(&Style::ALL).unwrap(), r#"["team","lane"]"#);
    }

    fn file_with_weeks() -> serde_json::Value {
        let mut file = file();
        let newest = json!({
            "played": [[0, 0, 2000, 150], [0, 2000, 0, 0], [2000, 0, 2000, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
            "won": [[0, 0, 1000, 81], [0, 1000, 0, 0], [1100, 0, 960, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
        });
        let before = json!({
            "played": [[0, 0, 2000, 150], [0, 2000, 0, 0], [2000, 0, 2000, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
            "won": [[0, 0, 1000, 75], [0, 1000, 0, 0], [1000, 0, 1040, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
        });
        let week = json!([newest, before]);
        file["weekly"] = json!({ "weeks": [1_000_000, 395_200], "ranks": [week, week, week, week, week, week, week, week] });
        file
    }

    #[test]
    fn the_newest_week_and_the_one_before_say_who_is_rising_and_who_is_falling() {
        let numbers = read(&file_with_weeks()).unwrap();
        assert!(numbers.has_weeks());
        let axe = numbers.trend(Rank::Legend, Role::Offlane, AXE).unwrap();
        assert_eq!((axe.now, axe.before, axe.way), (55.0, 50.0, Way::Rising));
        assert_eq!(numbers.trend(Rank::Herald, Role::Offlane, PUDGE).unwrap().way, Way::Falling);
        assert_eq!(numbers.trend(Rank::Legend, Role::Mid, LINA).unwrap().way, Way::Level);
        let sven = numbers.trend(Rank::Legend, Role::Carry, SVEN).unwrap();
        assert_eq!((sven.now, sven.way), (54.0, Way::Level));
        assert_eq!(numbers.trend(Rank::Legend, Role::Carry, LINA), None);
        assert_eq!(numbers.trend(Rank::Legend, Role::Carry, "npc_dota_hero_new"), None);
    }

    #[test]
    fn a_file_without_the_weeks_apart_or_with_them_wrong_is_read_as_ever() {
        let numbers = read(&file()).unwrap();
        assert!(!numbers.has_weeks());
        assert_eq!(numbers.trend(Rank::Legend, Role::Offlane, AXE), None);
        for wrong in [json!("weeks"), json!({ "ranks": [] }), json!({ "ranks": [[{ "played": [[1]], "won": [[1]] }]] })] {
            let mut file = file_with_weeks();
            file["weekly"] = wrong;
            let numbers = read(&file).expect("the rest of the file stands");
            assert!(!numbers.has_weeks());
            assert_eq!(names(&numbers.suggest(Rank::Legend, None, &[], &[])), [AXE, LINA, PUDGE, SVEN]);
        }
        let mut file = file_with_weeks();
        file["weekly"]["ranks"][7][1]["won"].as_array_mut().unwrap().truncate(4);
        assert!(!read(&file).unwrap().has_weeks(), "one rank that does not fit, and none are taken");
    }

    #[test]
    fn heroes_to_ban_are_those_that_win_most_and_do_best_against_the_players_heroes() {
        let mut file = file();
        for role in 0..5 {
            file["ranks"][4]["won"][role][2] = json!(1100);
        }
        let numbers = read(&file).unwrap();
        let bans = numbers.to_ban(Rank::Legend, None, &[], &[]);
        assert_eq!(names(&bans)[0], PUDGE);
        assert!(bans.iter().all(|ban| ban.reasons.is_empty()));
        let bans = numbers.to_ban(Rank::Legend, None, &[LINA], &[]);
        assert_eq!(names(&bans), [PUDGE, SVEN, AXE], "never the player's own hero");
        assert_eq!(bans[0].reasons, [Reason { hero: LINA.to_string(), beside: false, points: 2.0 }]);
        assert!((bans[0].points - (bans[1].points + 2.0 + 5.0 * 10000.0 / 10400.0)).abs() < 0.01, "{}", bans[0].points);
        let lina_and_sven = numbers.to_ban(Rank::Legend, None, &[LINA, SVEN], &[]);
        assert_eq!(names(&lina_and_sven), [PUDGE, AXE]);
        assert!((lina_and_sven[1].points + 1.5).abs() < 0.01, "Axe is weak against Lina, and does nothing to Sven");
        let mid = numbers.to_ban(Rank::Legend, Some(Role::Mid), &[], &[]);
        let axe = mid.iter().find(|ban| ban.hero == AXE).unwrap();
        assert!((axe.points - (-3.0 * 9000.0 + 0.5 * 2000.0) / 11000.0).abs() < 0.01, "{}", axe.points);
        assert_eq!(names(&numbers.to_ban(Rank::Legend, None, &[LINA], &[PUDGE])), [SVEN, AXE]);
        assert!(numbers.is_played_in(Rank::Legend, Role::Mid, LINA) && !numbers.is_played_in(Rank::Legend, Role::Carry, LINA));
    }

    #[test]
    fn ranks_and_roles_have_names_and_keep_theirs_when_saved() {
        assert_eq!(Rank::ALL.map(Rank::place), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(Rank::ALL.map(Rank::pair), [0, 0, 1, 1, 2, 2, 3, 3], "two ranks to a pair");
        assert_eq!(Role::ALL.map(Role::place), [0, 1, 2, 3, 4]);
        assert_eq!(Rank::default().name(), "Archon");
        assert!(Rank::Archon.is_default() && !Rank::Immortal.is_default());
        assert_eq!(serde_json::to_string(&(Rank::Ancient, Role::SoftSupport)).unwrap(), r#"["ancient","soft_support"]"#);
        assert_eq!(Role::Mid.as_played(), "in mid");
        assert_eq!(Mode::default(), Mode::AllPick);
        assert!(Mode::AllPick.is_default() && !Mode::CaptainsMode.is_default());
        assert_eq!(serde_json::to_string(&Mode::ALL).unwrap(), r#"["all_pick","captains_mode"]"#);
    }

    #[test]
    fn captains_mode_steps_match_patch_740_24_step_order() {
        assert_eq!(CAPTAINS_STEPS.len(), 24);
        let first_bans: Vec<(usize, usize)> = CAPTAINS_STEPS.iter().filter(|s| s.first && s.action == Action::Ban).map(|s| (s.phase, s.slot)).collect();
        let second_bans: Vec<(usize, usize)> = CAPTAINS_STEPS.iter().filter(|s| !s.first && s.action == Action::Ban).map(|s| (s.phase, s.slot)).collect();
        let first_picks: Vec<(usize, usize)> = CAPTAINS_STEPS.iter().filter(|s| s.first && s.action == Action::Pick).map(|s| (s.phase, s.slot)).collect();
        let second_picks: Vec<(usize, usize)> = CAPTAINS_STEPS.iter().filter(|s| !s.first && s.action == Action::Pick).map(|s| (s.phase, s.slot)).collect();
        assert_eq!(first_bans, [(0, 0), (0, 1), (0, 2), (1, 3), (1, 4), (2, 5), (2, 6)]);
        assert_eq!(second_bans, [(0, 0), (0, 1), (0, 2), (0, 3), (1, 4), (2, 5), (2, 6)]);
        assert_eq!(first_picks, [(0, 0), (1, 1), (1, 2), (1, 3), (2, 4)]);
        assert_eq!(second_picks, [(0, 0), (1, 1), (1, 2), (1, 3), (2, 4)]);
    }

    #[test]
    fn popular_supports_rank_by_pick_count_and_report_pick_rate() {
        let numbers = read(&file()).unwrap();
        let popular = numbers.suggest_popular(Rank::Archon, Role::SoftSupport, &[]);
        assert_eq!(names(&popular), [PUDGE, LINA]);
        assert_eq!((popular[0].matches, popular[1].matches), (2000, 1000));
        assert!((popular[0].pick_rate - 100.0).abs() < 0.01);
        assert!((popular[1].pick_rate - 66.67).abs() < 0.1);
        assert_eq!(names(&numbers.suggest_popular(Rank::Archon, Role::SoftSupport, &[PUDGE])), [LINA]);
    }

    #[test]
    fn mid_draft_bans_weigh_counters_against_team_and_synergies_with_enemy() {
        let numbers = read(&file()).unwrap();
        assert_eq!(numbers.to_ban_in_draft(Rank::Legend, None, &[LINA], &[], &[], &[]), numbers.to_ban(Rank::Legend, None, &[LINA], &[]));
        let mid = numbers.to_ban_in_draft(Rank::Legend, None, &[], &[LINA], &[AXE], &[]);
        assert_eq!(names(&mid), [PUDGE, SVEN]);
        assert!(mid[0].points > mid[1].points);
        let against_axe_with_sven = numbers.to_ban_in_draft(Rank::Legend, None, &[], &[AXE], &[SVEN], &[]);
        assert_eq!(names(&against_axe_with_sven), [LINA, PUDGE]);
        assert!((against_axe_with_sven[0].points - 4.5).abs() < 0.01, "{}", against_axe_with_sven[0].points);
    }

    #[test]
    fn hero_lookups_ignore_case_and_huge_counts_do_not_overflow() {
        let numbers = read(&file()).unwrap();
        assert!(numbers.knows("NPC_DOTA_HERO_AXE"));
        assert!(numbers.is_played_in(Rank::Archon, Role::Offlane, "Npc_Dota_Hero_Axe"));
        assert_eq!(numbers.suggest(Rank::Legend, None, &[], &["NPC_DOTA_HERO_AXE"]), numbers.suggest(Rank::Legend, None, &[], &[AXE]));

        let mut huge = file();
        huge["ranks"][0]["played"][0][0] = json!(u64::MAX);
        huge["ranks"][0]["played"][1][0] = json!(u64::MAX);
        let parsed = read(&huge).unwrap();
        let _ = parsed.suggest_popular(Rank::Herald, Role::Carry, &[]);
        let _ = parsed.chance(Rank::Herald, &[(AXE, Role::Carry)], &[(LINA, Role::Mid)]);

        let long_unknown = "NPC_DOTA_HERO_".to_string() + &"X".repeat(150);
        assert!(!numbers.knows(&long_unknown));
        let many_mine: Vec<&str> = std::iter::repeat_n(LINA, 20).collect();
        let bans = numbers.to_ban(Rank::Legend, None, &many_mine, &[]);
        assert_eq!(names(&bans), [PUDGE, SVEN, AXE]);
    }

    #[test]
    fn hero_matchup_computes_enemy_and_weighted_lane_advantages() {
        let mut with_lanes = file();
        let zeros4 = json!([0, 0, 0, 0]);
        let lane_played = json!([[1000, 1000, 1000, 1000], [1000, 1000, 1000, 1000], [1000, 1000, 1000, 1000], [1000, 1000, 1000, 1000], [1000, 1000, 1000, 1000]]);
        let lane_won = json!([[500, 500, 500, 500], [500, 500, 500, 500], [500, 500, 500, 500], [500, 500, 500, 500], [500, 500, 500, 500]]);
        let lane_drawn = json!([zeros4, zeros4, zeros4, zeros4, zeros4]);
        let zero_mat = json!([zeros4, zeros4, zeros4, zeros4]);
        let carry_against = json!([zeros4, zeros4, zeros4, [24, 0, -20, 0]]);
        let carry_with = json!([zeros4, zeros4, zeros4, [0, 16, 0, 0]]);
        let lane = json!({
            "played": lane_played,
            "won": lane_won,
            "drawn": lane_drawn,
            "against": [carry_against, zero_mat, zero_mat, zero_mat, zero_mat],
            "with": [carry_with, zero_mat, zero_mat, zero_mat, zero_mat],
        });
        with_lanes["lanes"] = json!([lane, lane, lane, lane]);
        let numbers = read(&with_lanes).unwrap();

        assert!(numbers.hero_matchup(Rank::Archon, Role::Carry, "npc_dota_hero_unknown", &[AXE], None, &[]).is_none());

        let lina = numbers.hero_matchup(Rank::Legend, Role::Mid, LINA, &[AXE, PUDGE, AXE], None, &[]).unwrap();
        assert!((lina.vs_enemies - 1.0).abs() < 0.01);
        assert_eq!(lina.win_rate, Some(50.0));
        assert_eq!(lina.enemy_reasons.len(), 2);
        assert_eq!(lina.enemy_reasons[0].hero, AXE);
        assert_eq!(lina.enemy_reasons[1].hero, PUDGE);
        assert_eq!(lina.lane_points, None);
        assert!(lina.lane_reasons.is_empty());

        let off_role = numbers.hero_matchup(Rank::Legend, Role::Carry, AXE, &[LINA], None, &[]).unwrap();
        assert_eq!(off_role.win_rate, None);
        assert!((off_role.vs_enemies - (-3.0)).abs() < 0.01);

        let sven = numbers
            .hero_matchup(Rank::Archon, Role::Carry, SVEN, &[AXE, PUDGE], Some(LINA), &[(AXE, Role::Offlane), (PUDGE, Role::SoftSupport)])
            .unwrap();
        assert_eq!(sven.win_rate, Some(50.0));
        assert!((sven.lane_points.unwrap() - 2.2).abs() < 0.01, "{:?}", sven.lane_points);
        assert_eq!(sven.lane_reasons.len(), 3);
        assert_eq!(sven.lane_reasons[0], Reason { hero: AXE.to_string(), beside: false, points: 2.4 });
        assert_eq!(sven.lane_reasons[1], Reason { hero: PUDGE.to_string(), beside: false, points: -1.0 });
        assert_eq!(sven.lane_reasons[2], Reason { hero: LINA.to_string(), beside: true, points: 0.8 });

        let no_lanes = read(&file()).unwrap();
        let plain = no_lanes.hero_matchup(Rank::Archon, Role::Carry, SVEN, &[AXE], Some(LINA), &[(AXE, Role::Offlane)]).unwrap();
        assert_eq!(plain.lane_points, None);
        assert!(plain.lane_reasons.is_empty());
    }
}
