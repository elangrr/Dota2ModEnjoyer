use std::collections::BTreeSet;

use dme_core::catalog::{Catalog, Hero};
use dme_core::draft::{Action, CAPTAINS_STEPS, CmStep, Mode, Numbers, Rank, Role, Style, Suggestion, Trend, Way};
use eframe::egui::Color32;

use crate::lang::{self, T, number, signed, words};
use crate::theme;

pub(super) const SEATS: usize = 5;
pub(super) const CM_BANS: usize = 7;
pub(super) const PHASES: [&[usize]; 3] = [&[0, 1], &[2, 3], &[4]];
pub(super) const CM_PICK_PHASES: [&[usize]; 3] = [&[0], &[1, 2, 3], &[4]];
pub(super) const CM_BAN_PHASES_FIRST: [&[usize]; 3] = [&[0, 1, 2], &[3, 4], &[5, 6]];
pub(super) const CM_BAN_PHASES_SECOND: [&[usize]; 3] = [&[0, 1, 2, 3], &[4], &[5, 6]];
pub(super) const PHASE_NAMES: [T; 3] = [T::FirstPicks, T::SecondPicks, T::LastPick];
pub(super) const CM_BAN_PHASE_NAMES: [T; 3] = [T::CmBanPhase1, T::CmBanPhase2, T::CmBanPhase3];
pub(super) const CM_PICK_PHASE_NAMES: [T; 3] = [T::CmPickPhase1, T::CmPickPhase2, T::CmPickPhase3];
pub(super) const ROLES_BY_PLACE: [Role; SEATS] = [Role::SoftSupport, Role::HardSupport, Role::Carry, Role::Offlane, Role::Mid];
const NOMINEES: usize = 3;
pub(super) const SUGGESTED: usize = 3;
const EVEN_WITHIN: f32 = 1.0;
pub(super) const NAMED_IN_A_ROW: usize = 2;
pub(super) const WORTH_NAMING: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seat {
    pub enemy: bool,
    pub place: usize,
}

pub(super) struct Choices<'a> {
    pub rank: Rank,
    pub role: Option<Role>,
    pub style: Style,
    pub mode: Mode,
    pub mine: &'a [String],
    pub all_heroes: bool,
    pub now: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    Everyone,
    Mine,
    AllChosen,
    NoneOfMine,
}

impl Whose {
    pub(super) fn of(theirs: bool, mine: usize, listed: usize, all_heroes: bool) -> Whose {
        match (theirs && mine > 0, all_heroes, listed) {
            (false, _, _) => Whose::Everyone,
            (true, true, _) => Whose::AllChosen,
            (true, false, 0) => Whose::NoneOfMine,
            (true, false, _) => Whose::Mine,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct PickRow {
    pub suggestion: Suggestion,
    pub hero_name: String,
    pub hero_picture: Option<String>,
    pub trend: Option<Trend>,
    pub number_text: String,
    pub short_summary: String,
}

#[derive(Clone, Debug)]
pub(super) struct BanRow {
    pub suggestion: Suggestion,
    pub hero_name: String,
    pub hero_picture: Option<String>,
    pub number_text: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DraftCacheKey {
    made: u64,
    draft_rev: u64,
    rank: Rank,
    role: Option<Role>,
    style: Style,
    mode: Mode,
    first_pick: bool,
    pool_hash: u64,
    all_heroes: bool,
}

#[derive(Clone, Debug)]
pub(super) struct DraftCache {
    pub key: DraftCacheKey,
    pub chance: Option<f32>,
    pub nominees: Vec<Suggestion>,
    pub pick_seat: Seat,
    pub pick_rows: Vec<PickRow>,
    pub whose: Whose,
    pub popular: bool,
    pub cm_ban_rows: Vec<BanRow>,
    pub cm_enemy_ban: bool,
}

fn hash_pool(mine: &[String]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for hero in mine {
        for byte in hero.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[derive(Debug)]
pub struct Draft {
    team: [Option<String>; SEATS],
    enemies: [Option<String>; SEATS],
    team_roles: [Role; SEATS],
    enemy_roles: [Role; SEATS],
    pub(super) seat: Seat,
    pub search: String,
    pub(super) banned: BTreeSet<String>,
    by_hand: bool,
    pub(super) we_pick_first: bool,
    team_bans: [Option<String>; CM_BANS],
    enemy_bans: [Option<String>; CM_BANS],
    pub(super) cm_step: usize,
    draft_rev: u64,
    cache: Option<DraftCache>,
    pub(super) refresh_requested: bool,
}

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        self.team == other.team
            && self.enemies == other.enemies
            && self.team_roles == other.team_roles
            && self.enemy_roles == other.enemy_roles
            && self.seat == other.seat
            && self.search == other.search
            && self.banned == other.banned
            && self.by_hand == other.by_hand
            && self.we_pick_first == other.we_pick_first
            && self.team_bans == other.team_bans
            && self.enemy_bans == other.enemy_bans
            && self.cm_step == other.cm_step
    }
}

impl Eq for Draft {}

impl Default for Draft {
    fn default() -> Draft {
        Draft {
            team: Default::default(),
            enemies: Default::default(),
            team_roles: ROLES_BY_PLACE,
            enemy_roles: ROLES_BY_PLACE,
            seat: Seat { enemy: true, place: 0 },
            search: String::new(),
            banned: BTreeSet::new(),
            by_hand: false,
            we_pick_first: true,
            team_bans: Default::default(),
            enemy_bans: Default::default(),
            cm_step: 0,
            draft_rev: 0,
            cache: None,
            refresh_requested: false,
        }
    }
}

impl Draft {
    #[allow(dead_code)]
    pub fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh_requested)
    }

    fn touch(&mut self) {
        self.draft_rev = self.draft_rev.wrapping_add(1);
    }

    pub(super) fn side(&self, enemy: bool) -> &[Option<String>; SEATS] {
        if enemy { &self.enemies } else { &self.team }
    }

    fn side_mut(&mut self, enemy: bool) -> &mut [Option<String>; SEATS] {
        if enemy { &mut self.enemies } else { &mut self.team }
    }

    pub(super) fn at(&self, seat: Seat) -> Option<&str> {
        self.side(seat.enemy)[seat.place].as_deref()
    }

    pub(super) fn role(&self, seat: Seat) -> Role {
        if seat.enemy { self.enemy_roles[seat.place] } else { self.team_roles[seat.place] }
    }

    pub(super) fn set_role(&mut self, seat: Seat, role: Role) {
        let roles = if seat.enemy { &mut self.enemy_roles } else { &mut self.team_roles };
        if roles[seat.place] == role {
            return;
        }
        if let Some(other) = roles.iter().position(|had| *had == role) {
            roles[other] = roles[seat.place];
        }
        roles[seat.place] = role;
        self.touch();
    }

    pub(super) fn focus_seat(&mut self, seat: Seat) {
        self.seat = seat;
        self.by_hand = true;
        self.touch();
    }

    pub(super) fn focus_cm_step(&mut self, step: usize) {
        if self.cm_step != step {
            self.cm_step = step;
            self.touch();
        }
    }

    pub(super) fn own_seat(&self, role: Option<Role>) -> Option<Seat> {
        let place = self.team_roles.iter().position(|had| Some(*had) == role)?;
        Some(Seat { enemy: false, place })
    }

    pub(super) fn list_seat(&self, role: Option<Role>) -> Seat {
        match self.own_seat(role) {
            Some(own) if self.nothing_picked() && !self.by_hand => own,
            _ => self.seat,
        }
    }

    pub fn own_hero(&self, role: Option<Role>) -> Option<(&str, Role)> {
        Some((self.at(self.own_seat(role)?)?, role?))
    }

    pub fn against(&self, hero: &str) -> Vec<String> {
        let of_the_enemy = self.enemies.iter().flatten().any(|picked| picked == hero);
        self.heroes(!of_the_enemy).into_iter().map(str::to_string).collect()
    }

    pub(super) fn heroes(&self, enemy: bool) -> Vec<&str> {
        self.side(enemy).iter().flatten().map(String::as_str).collect()
    }

    pub(super) fn seated(&self, enemy: bool) -> Vec<(&str, Role)> {
        (0..SEATS).filter_map(|place| Some((self.at(Seat { enemy, place })?, self.role(Seat { enemy, place })))).collect()
    }

    pub(super) fn is_full(&self) -> bool {
        self.team.iter().chain(&self.enemies).all(Option::is_some)
    }

    pub(super) fn is_picked(&self, hero: &str) -> bool {
        self.team.iter().chain(&self.enemies).flatten().any(|picked| picked == hero)
    }

    pub(super) fn is_empty_in(&self, mode: Mode) -> bool {
        let no_bans = match mode {
            Mode::AllPick => self.banned.is_empty(),
            Mode::CaptainsMode => self.team_bans.iter().chain(&self.enemy_bans).all(Option::is_none),
        };
        self.nothing_picked() && no_bans && self.team_roles == ROLES_BY_PLACE && self.enemy_roles == ROLES_BY_PLACE
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.is_empty_in(Mode::AllPick) && self.is_empty_in(Mode::CaptainsMode)
    }

    pub(super) fn is_banned_in(&self, mode: Mode, hero: &str) -> bool {
        match mode {
            Mode::AllPick => self.banned.contains(hero),
            Mode::CaptainsMode => self.team_bans.iter().chain(&self.enemy_bans).flatten().any(|h| h == hero),
        }
    }

    pub(super) fn all_banned(&self, mode: Mode) -> Vec<&str> {
        match mode {
            Mode::AllPick => self.banned.iter().map(String::as_str).collect(),
            Mode::CaptainsMode => self.team_bans.iter().chain(&self.enemy_bans).flatten().map(String::as_str).collect(),
        }
    }

    pub(super) fn cm_enemy(&self, step: CmStep) -> bool {
        step.first != self.we_pick_first
    }

    pub(super) fn cm_bans_side(&self, enemy: bool) -> &[Option<String>; CM_BANS] {
        if enemy { &self.enemy_bans } else { &self.team_bans }
    }

    fn cm_bans_side_mut(&mut self, enemy: bool) -> &mut [Option<String>; CM_BANS] {
        if enemy { &mut self.enemy_bans } else { &mut self.team_bans }
    }

    pub(super) fn cm_at(&self, index: usize) -> Option<&str> {
        let step = *CAPTAINS_STEPS.get(index)?;
        let enemy = self.cm_enemy(step);
        match step.action {
            Action::Ban => self.cm_bans_side(enemy)[step.slot].as_deref(),
            Action::Pick => self.side(enemy)[step.slot].as_deref(),
        }
    }

    pub(super) fn cm_is_full(&self) -> bool {
        (0..CAPTAINS_STEPS.len()).all(|step| self.cm_at(step).is_some())
    }

    pub(super) fn cm_active_step(&self) -> Option<CmStep> {
        (!self.cm_is_full()).then(|| CAPTAINS_STEPS[self.cm_step])
    }

    pub(super) fn cm_step_for_seat(&self, seat: Seat) -> usize {
        CAPTAINS_STEPS
            .iter()
            .position(|&step| step.action == Action::Pick && self.cm_enemy(step) == seat.enemy && step.slot == seat.place)
            .unwrap_or(0)
    }

    pub(super) fn cm_step_for_ban(&self, enemy: bool, slot: usize) -> usize {
        CAPTAINS_STEPS
            .iter()
            .position(|&step| step.action == Action::Ban && self.cm_enemy(step) == enemy && step.slot == slot)
            .unwrap_or(0)
    }

    fn cm_next_free(&self, from: usize) -> usize {
        (from + 1..CAPTAINS_STEPS.len())
            .chain(0..=from)
            .find(|&step| self.cm_at(step).is_none())
            .unwrap_or(from)
    }

    fn clear_cm_ban(&mut self, hero: &str) {
        for slot in self.team_bans.iter_mut().chain(&mut self.enemy_bans) {
            if slot.as_deref() == Some(hero) {
                *slot = None;
            }
        }
    }

    pub(super) fn cm_put(&mut self, index: usize, hero: &str) {
        let Some(&step) = CAPTAINS_STEPS.get(index) else { return };
        self.unseat(hero);
        self.clear_cm_ban(hero);
        let enemy = self.cm_enemy(step);
        match step.action {
            Action::Ban => self.cm_bans_side_mut(enemy)[step.slot] = Some(hero.to_string()),
            Action::Pick => {
                self.banned.remove(hero);
                self.side_mut(enemy)[step.slot] = Some(hero.to_string());
            }
        }
        self.cm_step = self.cm_next_free(index);
        self.search.clear();
        self.touch();
    }

    pub(super) fn cm_clear(&mut self, index: usize) {
        let Some(&step) = CAPTAINS_STEPS.get(index) else { return };
        let enemy = self.cm_enemy(step);
        match step.action {
            Action::Ban => self.cm_bans_side_mut(enemy)[step.slot] = None,
            Action::Pick => self.side_mut(enemy)[step.slot] = None,
        }
        self.cm_step = index;
        self.touch();
    }

    pub(super) fn set_first_pick(&mut self, we_pick_first: bool) {
        if self.we_pick_first == we_pick_first {
            return;
        }
        let we_were_first = self.we_pick_first;
        remap_cm_bans(&mut self.team_bans, we_were_first);
        remap_cm_bans(&mut self.enemy_bans, !we_were_first);
        self.we_pick_first = we_pick_first;
        self.cm_step = (0..CAPTAINS_STEPS.len()).find(|&step| self.cm_at(step).is_none()).unwrap_or(0);
        self.touch();
    }

    pub(super) fn nothing_picked(&self) -> bool {
        self.team.iter().chain(&self.enemies).all(Option::is_none)
    }

    pub(super) fn ban(&mut self, hero: &str) {
        self.unseat(hero);
        self.banned.insert(hero.to_string());
        self.search.clear();
        self.touch();
    }

    pub(super) fn unban(&mut self, hero: &str) {
        if self.banned.remove(hero) {
            self.touch();
        }
    }

    fn unseat(&mut self, hero: &str) {
        for place in self.team.iter_mut().chain(&mut self.enemies) {
            if place.as_deref() == Some(hero) {
                *place = None;
            }
        }
    }

    fn next_free(&self, seat: Seat) -> Seat {
        let phase = PHASES.iter().position(|places| places.contains(&seat.place)).unwrap_or(0);
        let in_its_phase = [seat.enemy, !seat.enemy].map(|enemy| (phase, enemy));
        let in_the_others = (1..PHASES.len()).flat_map(|later| [true, false].map(|enemy| ((phase + later) % PHASES.len(), enemy)));
        in_its_phase
            .into_iter()
            .chain(in_the_others)
            .flat_map(|(phase, enemy)| PHASES[phase].iter().map(move |&place| Seat { enemy, place }))
            .find(|free| self.at(*free).is_none())
            .unwrap_or(seat)
    }

    pub(super) fn seat_hero(&mut self, hero: &str) {
        self.unseat(hero);
        self.banned.remove(hero);
        self.clear_cm_ban(hero);
        let seat = self.seat;
        self.side_mut(seat.enemy)[seat.place] = Some(hero.to_string());
        self.seat = self.next_free(seat);
        self.search.clear();
        self.touch();
    }

    pub(super) fn seat_hero_at(&mut self, seat: Seat, hero: &str) {
        let lit = self.seat;
        self.seat = seat;
        self.seat_hero(hero);
        if seat != lit && self.at(lit).is_none() {
            self.seat = lit;
            self.touch();
        }
    }

    pub(super) fn around(&self, seat: Seat) -> (Vec<&str>, Vec<&str>) {
        let own = self.at(seat);
        let beside = self.heroes(seat.enemy).into_iter().filter(|hero| Some(*hero) != own).collect();
        (beside, self.heroes(!seat.enemy))
    }

    pub(super) fn in_the_lane_of(&self, seat: Seat) -> (Vec<&str>, Vec<(&str, Role)>) {
        let role = self.role(seat);
        let partner = self.seated(seat.enemy).into_iter().filter(|(_, other)| Some(*other) == role.lane_partner()).map(|(hero, _)| hero).collect();
        let opponents = self.seated(!seat.enemy).into_iter().filter(|(_, other)| role.lane_opponents().contains(other)).collect();
        (partner, opponents)
    }

    pub(super) fn picked(&self) -> Vec<&str> {
        self.team.iter().chain(&self.enemies).flatten().map(String::as_str).collect()
    }

    pub(super) fn empty(&mut self, seat: Seat) {
        self.side_mut(seat.enemy)[seat.place] = None;
        self.seat = seat;
        self.touch();
    }

    pub(super) fn start_over(&mut self) {
        let we_pick_first = self.we_pick_first;
        let next_rev = self.draft_rev.wrapping_add(1);
        *self = Draft { we_pick_first, draft_rev: next_rev, ..Draft::default() };
    }

    pub(super) fn cached(&mut self, catalog: &Catalog, numbers: &Numbers, choices: &Choices<'_>) -> &DraftCache {
        let key = DraftCacheKey {
            made: numbers.made,
            draft_rev: self.draft_rev,
            rank: choices.rank,
            role: choices.role,
            style: choices.style,
            mode: choices.mode,
            first_pick: self.we_pick_first,
            pool_hash: hash_pool(choices.mine),
            all_heroes: choices.all_heroes,
        };
        if self.cache.as_ref().is_some_and(|cached| cached.key == key) {
            return self.cache.as_ref().expect("cache just checked");
        }
        let computed = compute_cache(self, catalog, numbers, choices, key);
        self.cache = Some(computed);
        self.cache.as_ref().expect("cache just populated")
    }
}

fn remap_cm_bans(bans: &mut [Option<String>; CM_BANS], was_first: bool) {
    if was_first {
        if bans[3].is_some() && bans[4].is_none() {
            bans.swap(3, 4);
        }
    } else {
        if bans[3].is_none() && bans[4].is_some() {
            bans.swap(3, 4);
        }
    }
}

fn compute_cache(draft: &Draft, catalog: &Catalog, numbers: &Numbers, choices: &Choices<'_>, key: DraftCacheKey) -> DraftCache {
    let chance = draft.is_full().then(|| numbers.chance(choices.rank, &draft.seated(false), &draft.seated(true)));
    let name_of = |id: &str| catalog.any_hero(id).map_or_else(|| id.to_string(), |hero| hero.name.clone());

    let active_cm = (choices.mode == Mode::CaptainsMode).then(|| draft.cm_active_step()).flatten();
    let cm_ban_active = active_cm.is_some_and(|step| step.action == Action::Ban);

    let (cm_ban_rows, cm_enemy_ban) = if let Some(step) = active_cm.filter(|step| step.action == Action::Ban) {
        let enemy_ban = draft.cm_enemy(step);
        let banned = draft.all_banned(Mode::CaptainsMode);
        let (our_picks, enemy_picks) = (draft.heroes(false), draft.heroes(true));
        let mine: Vec<&str> = choices.mine.iter().map(String::as_str).collect();
        let suggestions = if enemy_ban {
            numbers.to_ban_in_draft(choices.rank, None, &[], &enemy_picks, &our_picks, &banned)
        } else {
            numbers.to_ban_in_draft(choices.rank, choices.role, &mine, &our_picks, &enemy_picks, &banned)
        };
        let role_rule = (!enemy_ban && draft.nothing_picked() && choices.mine.is_empty()).then_some(choices.role).flatten();
        let rows = suggestions
            .into_iter()
            .filter_map(|suggestion| {
                let hero = catalog.any_hero(&suggestion.hero)?;
                let number_text = format!("{}%", signed(suggestion.points));
                let summary = ban_words(&suggestion, role_rule, &name_of);
                Some(BanRow {
                    suggestion,
                    hero_name: hero.name.clone(),
                    hero_picture: hero.picture.clone(),
                    number_text,
                    summary,
                })
            })
            .collect();
        (rows, enemy_ban)
    } else {
        (Vec::new(), false)
    };

    let pick_seat = match choices.mode {
        Mode::CaptainsMode => match active_cm {
            Some(step) if step.action == Action::Pick => Seat { enemy: draft.cm_enemy(step), place: step.slot },
            _ => draft.list_seat(choices.role),
        },
        Mode::AllPick => draft.list_seat(choices.role),
    };
    let need_picks = !cm_ban_active
        && !(choices.mode == Mode::CaptainsMode && draft.cm_is_full())
        && (choices.style == Style::Team || numbers.has_lanes());

    let (pick_rows, whose, popular) = if need_picks {
        let seat_role = draft.role(pick_seat);
        let (listed, whose, popular) = list_for(catalog, draft, numbers, choices, pick_seat);
        let rows = listed
            .into_iter()
            .map(|(suggestion, hero)| {
                let trend = numbers.trend(choices.rank, seat_role, &suggestion.hero).filter(|_| choices.style == Style::Team || popular);
                let number_text = if popular {
                    format!("{}%", number(f64::from(suggestion.pick_rate), 1))
                } else {
                    format!("{}%", signed(suggestion.points))
                };
                let short_summary = pick_summary(&suggestion, seat_role, choices.style, popular, &name_of, NAMED_IN_A_ROW);
                PickRow {
                    suggestion,
                    hero_name: hero.name.clone(),
                    hero_picture: hero.picture.clone(),
                    trend,
                    number_text,
                    short_summary,
                }
            })
            .collect();
        (rows, whose, popular)
    } else {
        (Vec::new(), Whose::Everyone, false)
    };

    let nominees = if choices.mode == Mode::AllPick && draft.nothing_picked() {
        let own = match draft.own_seat(choices.role).map(|seat| (seat, draft.at(seat))) {
            Some((_, Some(hero))) => vec![hero.to_string()],
            Some((seat, None)) if seat == pick_seat && need_picks => pick_rows.iter().take(SUGGESTED).map(|row| row.suggestion.hero.clone()).collect(),
            Some((seat, None)) => list_for(catalog, draft, numbers, choices, seat).0.into_iter().take(SUGGESTED).map(|(suggestion, _)| suggestion.hero).collect(),
            None => Vec::new(),
        };
        nominate(catalog, draft, numbers, choices, &own)
    } else {
        Vec::new()
    };

    DraftCache { key, chance, nominees, pick_seat, pick_rows, whose, popular, cm_ban_rows, cm_enemy_ban }
}

pub(super) fn is_theirs(draft: &Draft, seat: Seat, role: Option<Role>) -> bool {
    !seat.enemy && (role.is_none() || draft.own_seat(role) == Some(seat))
}

pub(super) fn is_popular_support(draft: &Draft, seat: Seat, style: Style, mode: Mode) -> bool {
    if mode != Mode::AllPick || !matches!(draft.role(seat), Role::SoftSupport | Role::HardSupport) {
        return false;
    }
    match style {
        Style::Team => draft.nothing_picked(),
        Style::Lane => {
            let (partner, opponents) = draft.in_the_lane_of(seat);
            partner.is_empty() && opponents.is_empty()
        }
    }
}

fn list_for<'c>(catalog: &'c Catalog, draft: &Draft, numbers: &Numbers, choices: &Choices<'_>, seat: Seat) -> (Vec<(Suggestion, &'c Hero)>, Whose, bool) {
    let seat_role = draft.role(seat);
    let popular = is_popular_support(draft, seat, choices.style, choices.mode);
    let all = if popular {
        numbers.suggest_popular(choices.rank, seat_role, &draft.picked())
    } else {
        match choices.style {
            Style::Team => {
                let (beside, against) = draft.around(seat);
                numbers.suggest(choices.rank, Some(seat_role), &beside, &against)
            }
            Style::Lane => {
                let (partner, opponents) = draft.in_the_lane_of(seat);
                numbers.suggest_in_lane(choices.rank, seat_role, &partner, &opponents, &draft.picked())
            }
        }
    };
    let there = draft.at(seat);
    let listed: Vec<(Suggestion, &Hero)> = all
        .into_iter()
        .filter(|suggestion| !draft.is_banned_in(choices.mode, &suggestion.hero) && Some(suggestion.hero.as_str()) != there)
        .filter_map(|suggestion| catalog.any_hero(&suggestion.hero).map(|hero| (suggestion, hero)))
        .collect();
    let of_mine = listed.iter().filter(|(suggestion, _)| choices.mine.contains(&suggestion.hero)).count();
    let whose = Whose::of(is_theirs(draft, seat, choices.role), choices.mine.len(), of_mine, choices.all_heroes);
    match whose {
        Whose::Mine => (listed.into_iter().filter(|(suggestion, _)| choices.mine.contains(&suggestion.hero)).collect(), whose, popular),
        _ => (listed, whose, popular),
    }
}

fn nominate(catalog: &Catalog, draft: &Draft, numbers: &Numbers, choices: &Choices<'_>, own: &[String]) -> Vec<Suggestion> {
    if !draft.nothing_picked() {
        return Vec::new();
    }
    let all: Vec<&str> = choices.mine.iter().map(String::as_str).collect();
    let in_role: Vec<&str> = match choices.role {
        Some(role) => all.iter().copied().filter(|hero| numbers.is_played_in(choices.rank, role, hero)).collect(),
        None => Vec::new(),
    };
    let mine = if in_role.is_empty() { all } else { in_role };
    let left_out: Vec<&str> = draft.banned.iter().chain(own).map(String::as_str).collect();
    let all = numbers.to_ban(choices.rank, choices.role, &mine, &left_out);
    all.into_iter().filter(|suggestion| !choices.mine.contains(&suggestion.hero) && catalog.any_hero(&suggestion.hero).is_some()).take(NOMINEES).collect()
}

pub(super) fn pick_summary(suggestion: &Suggestion, role: Role, style: Style, popular: bool, name_of: &dyn Fn(&str) -> String, most: usize) -> String {
    if popular {
        tr!(
            PickedInMatches,
            rate = number(f64::from(suggestion.pick_rate), 1),
            role = words::as_played(role),
            share = number(f64::from(suggestion.win_rate), 1)
        )
    } else {
        in_words(suggestion, Some(role), style, name_of, most)
    }
}

pub(super) fn ban_words(nominee: &Suggestion, role: Option<Role>, name_of: &dyn Fn(&str) -> String) -> String {
    let words = in_words(nominee, None, Style::Team, name_of, usize::MAX);
    match (nominee.reasons.is_empty(), role) {
        (true, Some(role)) => {
            let matches = nominee.matches as f32;
            let own = (nominee.win_rate - 50.0) * matches / (matches + 400.0);
            tr!(AgainstRoleRule, words, role = words::as_played(role), points = signed(nominee.points - own))
        }
        _ => words,
    }
}

pub(super) fn in_words(suggestion: &Suggestion, role: Option<Role>, style: Style, name_of: &dyn Fn(&str) -> String, most: usize) -> String {
    let least = if most == usize::MAX { 0.0 } else { WORTH_NAMING };
    let named = |beside: bool, good: bool| -> Option<String> {
        let heroes: Vec<String> = suggestion
            .reasons
            .iter()
            .filter(|reason| reason.beside == beside && (reason.points > 0.0) == good && reason.points.abs() >= least)
            .take(most)
            .map(|reason| tr!(HeroPoints, hero = name_of(&reason.hero), points = signed(reason.points)))
            .collect();
        (!heroes.is_empty()).then(|| heroes.join(", "))
    };
    let starts = match style {
        Style::Team => [T::GoodAgainst, T::WeakAgainst, T::GoesWellWith, T::NotGoodWith],
        Style::Lane => [T::StrongInLane, T::WeakInLane, T::LanesWell, T::LanesBadly],
    };
    let mut sentences = Vec::new();
    for ((beside, good), start) in [(false, true), (false, false), (true, true), (true, false)].into_iter().zip(starts) {
        sentences.extend(named(beside, good).map(|heroes| lang::fill(lang::t(start), &[("heroes", &heroes)])));
    }
    let share = number(f64::from(suggestion.win_rate), 1);
    sentences.push(match (style, role) {
        (Style::Team, None) => tr!(WinsMatches, share),
        (Style::Team, Some(role)) => tr!(WinsMatchesAs, share, role = words::as_played(role)),
        (Style::Lane, None) => tr!(WinsLanes, share),
        (Style::Lane, Some(role)) => tr!(WinsLanesAs, share, role = words::as_played(role)),
    });
    sentences.join(" ")
}

pub(super) fn trend_mark(trend: Trend) -> Option<(&'static str, Color32, bool)> {
    match trend.way {
        Way::Rising => Some((tr!(Rising), theme::good(), true)),
        Way::Falling => Some((tr!(Falling), theme::bad(), false)),
        Way::Level => None,
    }
}

pub(super) fn trend_words(trend: Trend, role: Role) -> String {
    let (now, before, role) = (number(f64::from(trend.now), 1), number(f64::from(trend.before), 1), words::as_played(role));
    match trend.way {
        Way::Rising => tr!(TrendRising, now, role, before),
        Way::Falling => tr!(TrendFalling, now, role, before),
        Way::Level => tr!(TrendLevel, now, role, before),
    }
}

pub(super) fn suggest_line(hero: &str, role: Role, enemy_picked: bool) -> String {
    match enemy_picked {
        true => tr!(SuggestAgainst, hero),
        false => tr!(SuggestInRole, hero, role = words::as_played(role)),
    }
}

pub(super) fn list_title(seat: Seat, role: Role, yours: bool, this_week: bool) -> String {
    let who = words::player(role);
    match (this_week, seat.enemy, yours) {
        (true, true, _) => tr!(BestThisWeekEnemy, who),
        (true, false, true) => tr!(BestThisWeekYou, role = words::as_played(role)),
        (true, false, false) => tr!(BestThisWeekTeam, who),
        (false, true, _) => tr!(HeroesForEnemy, who),
        (false, false, true) => tr!(HeroesForYou, role = words::as_played(role)),
        (false, false, false) => tr!(HeroesForTeam, who),
    }
}

pub(super) fn popular_list_title(seat: Seat, role: Role, yours: bool) -> String {
    let who = words::player(role);
    match (seat.enemy, yours) {
        (true, _) => tr!(PopularSupportsEnemy, who),
        (false, true) => tr!(PopularSupportsYou, role = words::as_played(role)),
        (false, false) => tr!(PopularSupportsTeam, who),
    }
}

pub(super) fn verdict_words(chance: f32) -> (&'static str, Color32) {
    if chance >= 50.0 + EVEN_WITHIN {
        (tr!(DraftBetter), theme::good())
    } else if chance <= 50.0 - EVEN_WITHIN {
        (tr!(EnemyBetter), theme::bad())
    } else {
        (tr!(DraftsEven), theme::text())
    }
}

#[cfg(test)]
mod tests {
    use dme_core::draft::Reason;

    use super::*;

    const ENEMY: fn(usize) -> Seat = |place| Seat { enemy: true, place };
    const TEAM: fn(usize) -> Seat = |place| Seat { enemy: false, place };

    #[test]
    fn heroes_that_are_typed_for_go_in_the_order_of_a_ranked_draft() {
        let mut draft = Draft::default();
        assert!(draft.is_empty());
        assert_eq!(draft.seat, ENEMY(0));
        draft.search = "ax".to_string();
        draft.seat_hero("axe");
        assert_eq!((draft.heroes(true), draft.seat), (vec!["axe"], ENEMY(1)));
        assert!(draft.search.is_empty(), "what was typed has done its part");
        assert!(draft.is_picked("axe") && !draft.is_picked("lina") && !draft.is_empty());

        let mut order = Vec::new();
        for hero in ["b", "c", "d", "e", "f", "g", "h", "i", "j"] {
            order.push(draft.seat);
            draft.seat_hero(hero);
        }
        assert_eq!(order, [ENEMY(1), TEAM(0), TEAM(1), ENEMY(2), ENEMY(3), TEAM(2), TEAM(3), ENEMY(4), TEAM(4)]);
        assert_eq!(draft.heroes(true), ["axe", "b", "e", "f", "i"]);
        assert_eq!(draft.heroes(false), ["c", "d", "g", "h", "j"]);
        assert_eq!(draft.seat, TEAM(4), "every place is taken: it stays where it is");
    }

    #[test]
    fn a_team_that_is_begun_is_gone_on_with_before_the_other() {
        let mut draft = Draft { seat: TEAM(0), ..Draft::default() };
        draft.seat_hero("axe");
        assert_eq!(draft.seat, TEAM(1), "the other first pick of the same team");
        draft.seat_hero("lina");
        assert_eq!(draft.seat, ENEMY(0), "then the enemy's first picks");
        draft.seat = TEAM(4);
        draft.seat_hero("sven");
        assert_eq!(draft.seat, ENEMY(4));
        draft.seat_hero("zeus");
        assert_eq!(draft.seat, ENEMY(0));
    }

    #[test]
    fn a_hero_has_one_place() {
        let mut draft = Draft::default();
        draft.seat_hero("axe");
        draft.seat = TEAM(2);
        draft.seat_hero("axe");
        assert_eq!((draft.heroes(true), draft.heroes(false)), (vec![], vec!["axe"]));
        assert_eq!(draft.at(TEAM(2)), Some("axe"));
        assert_eq!(draft.seat, TEAM(3), "the other place of that phase is next");
    }

    #[test]
    fn a_click_on_a_hero_takes_it_off_and_its_place_is_filled_next() {
        let mut draft = Draft::default();
        for hero in ["axe", "lina"] {
            draft.seat_hero(hero);
        }
        draft.empty(ENEMY(0));
        assert_eq!((draft.heroes(true), draft.seat), (vec!["lina"], ENEMY(0)));
        draft.seat_hero("sven");
        assert_eq!(draft.heroes(true), ["sven", "lina"]);
        assert_eq!(draft.seat, TEAM(0));
    }

    #[test]
    fn the_first_picks_are_taken_for_supports_the_next_for_cores_and_the_last_for_the_mid() {
        let mut draft = Draft::default();
        let roles = |draft: &Draft, enemy: bool| [0, 1, 2, 3, 4].map(|place| draft.role(Seat { enemy, place }));
        let by_place = [Role::SoftSupport, Role::HardSupport, Role::Carry, Role::Offlane, Role::Mid];
        assert_eq!((roles(&draft, false), roles(&draft, true)), (by_place, by_place));
        assert_eq!(draft.own_seat(Some(Role::Mid)), Some(TEAM(4)));
        assert_eq!(draft.own_seat(Some(Role::Carry)), Some(TEAM(2)));
        assert_eq!(draft.own_seat(None), None, "with no role chosen, no place is the player's");
        assert_eq!(draft.own_hero(Some(Role::Mid)), None);
        draft.seat = TEAM(4);
        draft.seat_hero("lina");
        assert_eq!(draft.own_hero(Some(Role::Mid)), Some(("lina", Role::Mid)));
        assert_eq!((draft.own_hero(Some(Role::Carry)), draft.own_hero(None)), (None, None));
        draft.empty(TEAM(4));
        draft.seat = ENEMY(0);

        draft.set_role(ENEMY(0), Role::Mid);
        assert_eq!(roles(&draft, true), [Role::Mid, Role::HardSupport, Role::Carry, Role::Offlane, Role::SoftSupport]);
        assert_eq!(roles(&draft, false), by_place, "the other team is as it was");
        assert!(!draft.is_empty(), "there is something to start over from");
        draft.set_role(ENEMY(0), Role::Mid);
        assert_eq!(roles(&draft, true)[0], Role::Mid, "choosing what it has changes nothing");

        draft.set_role(TEAM(1), Role::Mid);
        assert_eq!(draft.own_seat(Some(Role::Mid)), Some(TEAM(1)));
        assert_eq!(draft.own_seat(Some(Role::HardSupport)), Some(TEAM(4)));
    }

    #[test]
    fn the_list_is_for_the_place_that_is_being_filled() {
        let mut draft = Draft::default();
        for hero in ["lion", "cm", "ogre", "jakiro"] {
            draft.seat_hero(hero);
        }
        assert_eq!((draft.seat, draft.role(draft.seat)), (ENEMY(2), Role::Carry));
        assert_eq!(draft.around(draft.seat), (vec!["lion", "cm"], vec!["ogre", "jakiro"]));
        assert_eq!(list_title(draft.seat, Role::Carry, false, false), "Heroes for the enemy's carry");

        draft.seat_hero("pa");
        draft.seat_hero("axe");
        assert_eq!(draft.heroes(true), ["lion", "cm", "pa", "axe"]);
        assert_eq!((draft.seat, draft.role(draft.seat)), (TEAM(2), Role::Carry));
        assert_eq!(draft.around(draft.seat), (vec!["ogre", "jakiro"], vec!["lion", "cm", "pa", "axe"]));
        assert_eq!(list_title(draft.seat, Role::Carry, false, false), "Heroes for your team's carry");
        assert_eq!(list_title(draft.seat, Role::Carry, true, false), "Heroes for you, as carry");
        draft.seat_hero("sven");
        draft.seat_hero("mars");
        assert_eq!(draft.heroes(false), ["ogre", "jakiro", "sven", "mars"]);
        assert_eq!((draft.seat, draft.role(draft.seat)), (ENEMY(4), Role::Mid), "the last picks, the enemy's first");
        assert_eq!(list_title(TEAM(4), Role::Mid, true, false), "Heroes for you, in mid");

        assert_eq!(draft.against("sven"), ["lion", "cm", "pa", "axe"]);
        assert_eq!(draft.against("pa"), ["ogre", "jakiro", "sven", "mars"]);
        assert_eq!(draft.against("zeus"), ["lion", "cm", "pa", "axe"]);

        draft.seat = TEAM(3);
        assert_eq!(draft.around(draft.seat).0, ["ogre", "jakiro", "sven"]);

        draft.start_over();
        assert_eq!(draft, Draft::default());
    }

    #[test]
    fn in_a_lane_the_list_looks_at_the_heroes_of_that_lane_alone() {
        let mut draft = Draft::default();
        for hero in ["lion", "cm", "ogre", "jakiro", "pa", "axe"] {
            draft.seat_hero(hero);
        }
        assert_eq!(draft.picked(), ["ogre", "jakiro", "lion", "cm", "pa", "axe"]);
        assert_eq!((draft.seat, draft.role(draft.seat)), (TEAM(2), Role::Carry));
        assert_eq!(draft.in_the_lane_of(draft.seat), (vec!["jakiro"], vec![("lion", Role::SoftSupport), ("axe", Role::Offlane)]));
        draft.seat = TEAM(3);
        assert_eq!(draft.in_the_lane_of(draft.seat), (vec!["ogre"], vec![("cm", Role::HardSupport), ("pa", Role::Carry)]));
        draft.seat = TEAM(4);
        assert_eq!(draft.in_the_lane_of(draft.seat), (vec![], vec![]));
        draft.set_role(ENEMY(3), Role::Mid);
        assert_eq!(draft.in_the_lane_of(draft.seat), (vec![], vec![("axe", Role::Mid)]));
        draft.seat = ENEMY(4);
        assert_eq!(draft.role(draft.seat), Role::Offlane);
        assert_eq!(draft.in_the_lane_of(draft.seat), (vec!["lion"], vec![("jakiro", Role::HardSupport)]));
    }

    #[test]
    fn in_a_lane_a_suggestion_speaks_of_lanes() {
        let reason = |hero: &str, beside: bool, points: f32| Reason { hero: hero.to_string(), beside, points };
        let suggestion = Suggestion { hero: "viper".to_string(), points: 4.0, win_rate: 55.04, matches: 9000, pick_rate: 0.0, reasons: vec![reason("axe", false, 3.0), reason("lion", false, -1.0), reason("cm", true, 1.5)] };
        let name_of = |id: &str| id.to_uppercase();
        assert_eq!(
            in_words(&suggestion, Some(Role::Carry), Style::Lane, &name_of, 2),
            "Strong in lane against AXE +3.0. Weak in lane against LION -1.0. Lanes well with CM +1.5. Wins 55.0% of its lanes as carry."
        );
    }

    #[test]
    fn a_suggestion_says_what_speaks_for_it_and_against_it() {
        let reason = |hero: &str, beside: bool, points: f32| Reason { hero: hero.to_string(), beside, points };
        let reasons = vec![reason("axe", false, 3.0), reason("cm", true, 2.5), reason("pudge", false, -2.0), reason("lina", false, 1.2), reason("zeus", false, 0.6), reason("sven", true, -0.2)];
        let suggestion = Suggestion { hero: "viper".to_string(), points: 6.1, win_rate: 52.34, matches: 9000, pick_rate: 0.0, reasons };
        let name_of = |id: &str| id.to_uppercase();

        assert_eq!(
            in_words(&suggestion, Some(Role::Mid), Style::Team, &name_of, 2),
            "Good against AXE +3.0, LINA +1.2. Weak against PUDGE -2.0. Goes well with CM +2.5. Wins 52.3% of its matches in mid.",
            "two of each at most, and nothing that hardly matters"
        );
        assert_eq!(
            in_words(&suggestion, None, Style::Team, &name_of, usize::MAX),
            "Good against AXE +3.0, LINA +1.2, ZEUS +0.6. Weak against PUDGE -2.0. Goes well with CM +2.5. Not good with SVEN -0.2. Wins 52.3% of its matches.",
            "everything, where there is room"
        );
        let alone = Suggestion { reasons: Vec::new(), ..suggestion };
        assert_eq!(in_words(&alone, Some(Role::Carry), Style::Team, &name_of, 2), "Wins 52.3% of its matches as carry.");
    }

    #[test]
    fn a_whole_draft_is_said_to_be_better_worse_or_even() {
        assert_eq!(verdict_words(57.0).0, "Your draft is better");
        assert_eq!(verdict_words(44.0).0, "The enemy's draft is better");
        for even in [49.2, 50.0, 50.9] {
            assert_eq!(verdict_words(even).0, "The two drafts are even");
        }
        assert_eq!((verdict_words(51.0).0, verdict_words(49.0).0), ("Your draft is better", "The enemy's draft is better"));

        let mut draft = Draft::default();
        for hero in ["a", "b", "c", "d", "e", "f", "g", "h", "i"] {
            draft.seat_hero(hero);
        }
        assert!(!draft.is_full());
        draft.seat_hero("j");
        assert!(draft.is_full());
        assert_eq!(draft.seated(true), [("a", Role::SoftSupport), ("b", Role::HardSupport), ("e", Role::Carry), ("f", Role::Offlane), ("i", Role::Mid)]);
        draft.set_role(TEAM(0), Role::Mid);
        assert_eq!(draft.seated(false)[0], ("c", Role::Mid));
        draft.empty(TEAM(4));
        assert_eq!(draft.seated(false).len(), 4);
    }

    #[test]
    fn with_nothing_picked_the_list_is_of_the_best_heroes_this_week() {
        assert_eq!(list_title(TEAM(4), Role::Mid, true, true), "Best heroes this week for you, in mid");
        assert_eq!(list_title(TEAM(0), Role::SoftSupport, false, true), "Best heroes this week for your team's soft support");
        let trend = |now: f32, before: f32, way: Way| Trend { now, before, way };
        assert_eq!(trend_words(trend(55.04, 51.2, Way::Rising), Role::Mid), "Rising: won 55.0% in mid last week, and 51.2% the week before.");
        assert_eq!(trend_words(trend(47.0, 49.5, Way::Falling), Role::Carry), "Falling: won 47.0% as carry last week, and 49.5% the week before.");
        assert_eq!(trend_words(trend(50.5, 50.1, Way::Level), Role::Carry), "won 50.5% as carry last week, and 50.1% the week before.");
        assert!(trend_mark(trend(55.0, 51.0, Way::Rising)).is_some_and(|(words, _, up)| words == "Rising" && up));
        assert!(trend_mark(trend(47.0, 49.0, Way::Falling)).is_some_and(|(words, _, up)| words == "Falling" && !up));
        assert_eq!(trend_mark(trend(50.0, 50.0, Way::Level)), None, "a hero that is neither has no mark");
    }

    #[test]
    fn a_banned_hero_leaves_its_place_and_the_lists_until_new_draft() {
        let mut draft = Draft::default();
        assert!(draft.nothing_picked());
        draft.search = "rik".to_string();
        draft.ban("riki");
        assert!(draft.banned.contains("riki") && draft.search.is_empty());
        assert!(draft.nothing_picked() && !draft.is_empty(), "a ban is no pick, but there is something to start over from");
        assert_eq!(draft.seat, ENEMY(0), "banning goes on to no other place");

        draft.seat_hero("axe");
        assert!(!draft.nothing_picked());
        draft.ban("axe");
        assert_eq!((draft.heroes(true), draft.banned.len()), (vec![], 2));
        draft.seat_hero("riki");
        assert!(!draft.banned.contains("riki") && draft.is_picked("riki"));

        draft.by_hand = true;
        draft.start_over();
        assert_eq!(draft, Draft::default());
    }

    #[test]
    fn my_heroes_are_for_the_players_own_place_alone() {
        let mut draft = Draft::default();
        assert!(is_theirs(&draft, TEAM(4), Some(Role::Mid)) && !is_theirs(&draft, TEAM(2), Some(Role::Mid)));
        assert!(is_theirs(&draft, TEAM(2), None) && !is_theirs(&draft, ENEMY(4), None));
        draft.set_role(TEAM(2), Role::Mid);
        assert!(is_theirs(&draft, TEAM(2), Some(Role::Mid)), "the own place follows the role");

        assert_eq!(Whose::of(true, 5, 2, false), Whose::Mine);
        assert_eq!(Whose::of(true, 5, 0, false), Whose::NoneOfMine, "none in the role: all heroes, and the page says so");
        assert_eq!(Whose::of(true, 5, 2, true), Whose::AllChosen);
        assert_eq!(Whose::of(true, 0, 0, false), Whose::Everyone, "no heroes chosen: no switch");
        assert_eq!(Whose::of(false, 5, 2, false), Whose::Everyone, "the enemy's place, or a teammate's");
    }

    #[test]
    fn a_hero_suggested_to_the_team_is_good_against_the_enemy_once_the_enemy_has_a_hero() {
        assert_eq!(suggest_line("Outworld Destroyer", Role::Mid, true), "Outworld Destroyer is a good pick against the enemy");
        assert_eq!(suggest_line("Outworld Destroyer", Role::Mid, false), "Outworld Destroyer is a good pick in mid", "before that, good in its role");
        assert_eq!(suggest_line("Lion", Role::SoftSupport, false), "Lion is a good pick as soft support");
    }

    #[test]
    fn with_nothing_picked_the_list_follows_my_role() {
        let mut draft = Draft::default();
        assert_eq!(draft.seat, ENEMY(0));
        assert_eq!(draft.list_seat(Some(Role::Mid)), TEAM(4));
        assert_eq!(draft.role(draft.list_seat(Some(Role::Mid))), Role::Mid);
        assert_eq!(draft.list_seat(Some(Role::Carry)), TEAM(2));
        assert_eq!(draft.role(draft.list_seat(Some(Role::HardSupport))), Role::HardSupport);
        assert_eq!(list_title(TEAM(2), Role::Carry, true, true), "Best heroes this week for you, as carry");
        assert_eq!(draft.list_seat(None), ENEMY(0));
        assert_eq!(list_title(ENEMY(0), Role::SoftSupport, false, true), "Best heroes this week for the enemy's soft support");

        draft.seat_hero_at(draft.list_seat(Some(Role::Mid)), "lina");
        assert_eq!((draft.at(TEAM(4)), draft.seat), (Some("lina"), ENEMY(0)));
        draft.seat_hero("axe");
        assert_eq!(draft.seat, ENEMY(1));
        assert_eq!(draft.list_seat(Some(Role::Mid)), ENEMY(1));

        let mut draft = Draft { by_hand: true, ..Draft::default() };
        assert_eq!(draft.list_seat(Some(Role::Mid)), ENEMY(0));
        draft.seat_hero_at(ENEMY(0), "axe");
        assert_eq!(draft.seat, ENEMY(1));
    }

    #[test]
    fn a_hero_to_ban_says_why() {
        let name_of = |id: &str| id.to_uppercase();
        let reason = |hero: &str, points: f32| Reason { hero: hero.to_string(), beside: false, points };
        let against_mine = Suggestion { hero: "riki".to_string(), points: 4.0, win_rate: 53.0, matches: 10000, pick_rate: 0.0, reasons: vec![reason("lina", 2.0), reason("axe", -1.0)] };
        assert_eq!(ban_words(&against_mine, Some(Role::Mid), &name_of), "Good against LINA +2.0. Weak against AXE -1.0. Wins 53.0% of its matches.");
        let own = 3.0 * 10000.0 / 10400.0;
        let against_role = Suggestion { hero: "riki".to_string(), points: own + 0.8, win_rate: 53.0, matches: 10000, pick_rate: 0.0, reasons: Vec::new() };
        assert_eq!(ban_words(&against_role, Some(Role::Mid), &name_of), "Wins 53.0% of its matches. Against the heroes played in mid: +0.8 as a rule.");
        assert_eq!(ban_words(&against_role, None, &name_of), "Wins 53.0% of its matches.");
    }

    #[test]
    fn captains_mode_advances_through_all_24_steps_and_tracks_bans_and_picks() {
        let mut draft = Draft::default();
        assert_eq!(draft.cm_step, 0);
        draft.cm_put(0, "pudge");
        assert_eq!(draft.team_bans[0].as_deref(), Some("pudge"));
        assert!(draft.is_banned_in(Mode::CaptainsMode, "pudge"));
        assert_eq!(draft.cm_step, 1);

        for i in 1..24 {
            draft.cm_put(draft.cm_step, &format!("h{i}"));
        }
        assert!(draft.cm_is_full() && draft.is_full());
        assert_eq!(draft.cm_active_step(), None, "a completed draft has no active step to overwrite");
        assert_eq!(draft.heroes(false).len(), 5);
        assert_eq!(draft.heroes(true).len(), 5);
        assert_eq!(draft.all_banned(Mode::CaptainsMode).len(), 14);

        draft.cm_clear(7);
        assert!(!draft.cm_is_full() && !draft.is_full());
        assert_eq!(draft.cm_step, 7);
        assert_eq!(draft.at(TEAM(0)), None);

        draft.set_first_pick(false);
        draft.start_over();
        assert!(!draft.we_pick_first && draft.is_empty());
    }

    #[test]
    fn toggling_first_pick_mid_draft_keeps_phase_two_bans_aligned() {
        let mut draft = Draft::default();
        for i in 0..10 {
            draft.cm_put(i, &format!("h{i}"));
        }
        assert_eq!(draft.team_bans[3].as_deref(), Some("h9"));
        assert_eq!(draft.team_bans[4], None);

        draft.set_first_pick(false);
        assert_eq!(draft.team_bans[3], None);
        assert_eq!(draft.team_bans[4].as_deref(), Some("h9"));
        assert_eq!(draft.cm_step, 6, "points to our team's newly open 4th Phase 1 ban");

        draft.set_first_pick(true);
        assert_eq!(draft.team_bans[3].as_deref(), Some("h9"));
        assert_eq!(draft.team_bans[4], None);
    }

    #[test]
    fn all_pick_and_captains_mode_bans_stay_isolated_and_picks_never_conflict() {
        let mut draft = Draft::default();
        draft.cm_put(0, "pudge");
        assert!(!draft.is_empty_in(Mode::CaptainsMode));
        assert!(draft.is_empty_in(Mode::AllPick));
        assert!(!draft.is_banned_in(Mode::AllPick, "pudge"));

        draft.seat_hero("pudge");
        assert!(draft.is_picked("pudge"));
        assert!(!draft.is_banned_in(Mode::CaptainsMode, "pudge"));

        draft.start_over();
        draft.ban("riki");
        assert!(!draft.is_empty_in(Mode::AllPick));
        assert!(draft.is_empty_in(Mode::CaptainsMode));
        assert!(!draft.is_banned_in(Mode::CaptainsMode, "riki"));
        draft.cm_put(0, "riki");
        assert!(draft.is_banned_in(Mode::AllPick, "riki"));
        draft.cm_put(7, "riki");
        assert!(draft.is_picked("riki") && !draft.is_banned_in(Mode::AllPick, "riki"));
    }

    #[test]
    fn draft_cache_reuses_work_and_invalidates_on_state_or_choice_change() {
        let rank = r#"{"played":[[90,90],[0,0],[0,0],[0,0],[0,0]],"won":[[50,40],[0,0],[0,0],[0,0],[0,0]]}"#;
        let pair = r#"{"against":[[0,10],[-10,0]],"with":[[0,5],[5,0]]}"#;
        let (ranks, pairs) = ([rank; 8].join(","), [pair; 4].join(","));
        let json = format!(r#"{{"format":1,"made":1000,"source":"STRATZ","patch":"7.42","heroes":["axe","lina"],"ranks":[{ranks}],"pairs":[{pairs}]}}"#);
        let numbers = Numbers::parse(json.as_bytes()).unwrap();
        let catalog = Catalog::default();
        let mut draft = Draft::default();
        let choices = Choices { rank: Rank::Archon, role: Some(Role::Mid), style: Style::Team, mode: Mode::AllPick, mine: &[], all_heroes: false, now: 1060 };

        let first_rev = draft.cached(&catalog, &numbers, &choices).key.draft_rev;
        let second_rev = draft.cached(&catalog, &numbers, &choices).key.draft_rev;
        assert_eq!(first_rev, second_rev);

        draft.seat_hero("axe");
        let after_pick = draft.cached(&catalog, &numbers, &choices).key.draft_rev;
        assert!(after_pick > first_rev, "seating a hero invalidates the cache");

        let cm_choices = Choices { mode: Mode::CaptainsMode, ..choices };
        let cm_cache = draft.cached(&catalog, &numbers, &cm_choices);
        assert!(cm_cache.cm_ban_rows.iter().all(|row| !row.summary.contains("as a rule")));
        draft.refresh_requested = true;
        assert!(draft.take_refresh());
        assert!(!draft.take_refresh());
    }

    #[test]
    fn popular_supports_apply_only_for_all_pick_supports_without_lane_matchups() {
        let mut draft = Draft::default();
        assert!(is_popular_support(&draft, TEAM(0), Style::Team, Mode::AllPick));
        assert!(is_popular_support(&draft, TEAM(1), Style::Lane, Mode::AllPick));
        assert!(!is_popular_support(&draft, TEAM(2), Style::Lane, Mode::AllPick), "carry is not a support");
        assert!(!is_popular_support(&draft, TEAM(0), Style::Team, Mode::CaptainsMode), "not in Captain's Mode");
        draft.seat = ENEMY(2);
        draft.seat_hero("sven");
        assert!(!is_popular_support(&draft, TEAM(0), Style::Lane, Mode::AllPick), "soft support now faces enemy carry in lane");
        assert!(is_popular_support(&draft, TEAM(1), Style::Lane, Mode::AllPick), "hard support lane is still unknown");
        assert!(!is_popular_support(&draft, TEAM(1), Style::Team, Mode::AllPick), "team mode switches once a hero is picked");
    }
}
