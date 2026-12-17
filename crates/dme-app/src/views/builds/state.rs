use std::sync::Arc;

use dme_core::builds::{self, Bought, Build, Builds, GameTexts, NeutralBuild, POINT_LEVELS, ProItem, STARTING_GOLD, Talent};
use dme_core::catalog::{Catalog, Hero};
use dme_core::draft::{HeroMatchup, Numbers, Rank, Role};
use eframe::egui::{self, vec2};

use super::super::draft::numbers_fingerprint;
use super::super::{FNV_OFFSET, HeroNames, HeroSearchCache, catalog_fingerprint, fnv1a_bytes, fnv1a_u64};
use crate::lang::{self, number, words};

pub(super) const ITEM: egui::Vec2 = vec2(44.0, 32.0);
pub(super) const LEAST_ITEM_WIDE: f32 = 30.0;
pub(super) const GAP: f32 = 6.0;
pub(super) const CORE_GAP: f32 = 14.0;
const MOST_COPIES: u32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CachedRole {
    pub role: Role,
    pub share_pct: u32,
}

#[derive(Clone, Debug)]
pub(super) enum OwnedCore {
    Ours(Bought),
    Pros(ProItem),
}

impl OwnedCore {
    fn minute(&self) -> u32 {
        match self {
            OwnedCore::Ours(bought) => bought.minute,
            OwnedCore::Pros(pro) => pro.minute,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct CachedStart {
    pub bought: Bought,
    pub picture: String,
    pub under: String,
}

#[derive(Clone, Debug)]
pub(super) struct CachedCore {
    pub entry: OwnedCore,
    pub picture: String,
    pub corner: String,
    pub under: String,
}

#[derive(Clone, Debug)]
pub(super) struct OwnedOther {
    pub item: Bought,
    pub share: f32,
    pub against: Vec<(String, f32)>,
}

#[derive(Clone, Debug)]
pub(super) struct CachedOther {
    pub other: OwnedOther,
    pub picture: String,
    pub under: String,
    pub face: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct CachedNeutralItem {
    pub item: String,
    pub picture: String,
    pub share: f32,
    pub under: String,
}

#[derive(Clone, Debug)]
pub(super) struct OwnedNeutralTier {
    pub tier: u32,
    pub minute: u32,
    pub minute_from_pros: bool,
    pub reached: u64,
    pub kept: u64,
    pub tier_label: String,
    pub minute_label: String,
    pub trinkets: Vec<CachedNeutralItem>,
    pub enhancements: Vec<CachedNeutralItem>,
}

#[derive(Clone, Debug)]
pub(super) struct CachedPoint {
    pub skill: String,
    pub level: u32,
    pub level_label: String,
    pub tier_label: Option<String>,
    pub picture: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct CachedTalentSide {
    pub talent: Talent,
    pub more: bool,
    pub is_new: bool,
    pub badge: String,
}

#[derive(Clone, Debug)]
pub(super) struct CachedTalentRow {
    pub tier: usize,
    pub level_label: String,
    pub left: CachedTalentSide,
    pub right: CachedTalentSide,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BuildCacheKey {
    pub builds_stamp: u64,
    pub texts_stamp: u64,
    pub catalog_stamp: u64,
    pub numbers_stamp: u64,
    pub lang: &'static str,
    pub hero_id: String,
    pub role: Option<Role>,
    pub rank: Rank,
    pub enemies: Vec<String>,
    pub lane_partner: Option<String>,
    pub lane_opponents: Vec<(String, Role)>,
}

fn builds_fingerprint(builds: &Builds, hero_id: &str, rank: Rank) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, builds as *const Builds as u64);
    fnv1a_u64(&mut hash, builds.made);
    fnv1a_u64(&mut hash, builds.sampled);
    fnv1a_u64(&mut hash, builds.pro_matches);
    fnv1a_u64(&mut hash, builds.neutral_matches);
    for text in [&builds.source, &builds.patch, &builds.pro_source, &builds.neutral_source, &builds.neutral_patch] {
        fnv1a_u64(&mut hash, text.as_ptr() as u64);
        fnv1a_bytes(&mut hash, text.as_bytes());
    }
    for role in Role::ALL {
        if let Some(build) = builds.of(hero_id, rank, role) {
            fnv1a_u64(&mut hash, role.place() as u64 + 1);
            fnv1a_u64(&mut hash, build as *const Build as u64);
            fnv1a_u64(&mut hash, build.matches);
            fnv1a_u64(&mut hash, build.start.as_ptr() as u64);
            fnv1a_u64(&mut hash, build.start.len() as u64);
            fnv1a_u64(&mut hash, build.items.as_ptr() as u64);
            fnv1a_u64(&mut hash, build.items.len() as u64);
            fnv1a_u64(&mut hash, build.talents.as_ptr() as u64);
            fnv1a_u64(&mut hash, build.talents.len() as u64);
        } else {
            fnv1a_u64(&mut hash, 0);
        }
    }
    hash
}

fn texts_fingerprint(texts: &GameTexts, own: &[Talent], builds: &Builds, hero_id: &str, rank: Rank) -> u64 {
    let mut hash = FNV_OFFSET;
    fnv1a_u64(&mut hash, texts as *const GameTexts as u64);
    fnv1a_u64(&mut hash, own.as_ptr() as u64);
    fnv1a_u64(&mut hash, own.len() as u64);
    for talent in own {
        fnv1a_u64(&mut hash, talent.id.as_ptr() as u64);
        fnv1a_bytes(&mut hash, talent.id.as_bytes());
        fnv1a_u64(&mut hash, talent.text.as_ptr() as u64);
        fnv1a_bytes(&mut hash, talent.text.as_bytes());
    }
    let tiers = texts.neutral_tiers();
    fnv1a_u64(&mut hash, tiers.as_ptr() as u64);
    fnv1a_u64(&mut hash, tiers.len() as u64);
    for tier in tiers {
        fnv1a_u64(&mut hash, u64::from(tier.tier));
        fnv1a_u64(&mut hash, u64::from(tier.minute));
        fnv1a_u64(&mut hash, tier.trinkets.as_ptr() as u64);
        fnv1a_u64(&mut hash, tier.trinkets.len() as u64);
        for item in &tier.trinkets {
            fnv1a_bytes(&mut hash, item.as_bytes());
        }
        fnv1a_u64(&mut hash, tier.enhancements.as_ptr() as u64);
        fnv1a_u64(&mut hash, tier.enhancements.len() as u64);
        for item in &tier.enhancements {
            fnv1a_bytes(&mut hash, item.as_bytes());
        }
    }
    let mix_item = |hash: &mut u64, item: &str| {
        fnv1a_u64(hash, u64::from(texts.can_be_bought(item)));
        fnv1a_u64(hash, texts.item_cost(item).map_or(u64::MAX, u64::from));
        fnv1a_u64(hash, u64::from(texts.names(item)));
    };
    for sentinel in ["item_tango", "item_branches", "item_blink"] {
        mix_item(&mut hash, sentinel);
    }
    for role in Role::ALL {
        if let Some(build) = builds.of(hero_id, rank, role) {
            for bought in build.start.iter().chain(&build.items) {
                mix_item(&mut hash, &bought.item);
            }
        }
    }
    hash
}

#[derive(Debug)]
pub(super) struct BuildCache {
    pub key: BuildCacheKey,
    pub shown_role: Option<Role>,
    pub role_pills: Vec<CachedRole>,
    pub build: Option<Build>,
    pub start: Vec<CachedStart>,
    pub start_cost: u32,
    pub start_note: String,
    pub core: Vec<CachedCore>,
    pub pros: u64,
    pub others: Vec<CachedOther>,
    pub neutrals: Option<(NeutralBuild, Vec<OwnedNeutralTier>)>,
    pub points: Vec<CachedPoint>,
    pub fallback_order_role: Option<Role>,
    pub talent_rows: Vec<CachedTalentRow>,
    pub counted_talents: bool,
    pub matches_label: String,
    pub matchup: Option<HeroMatchup>,
}

#[derive(Debug, Default)]
pub struct Chosen {
    pub hero: Option<String>,
    pub role: Option<Role>,
    pub from_draft: bool,
    pub for_enemy: bool,
    pub search: String,
    cache: Option<Arc<BuildCache>>,
    search_cache: HeroSearchCache,
    pub(super) refresh_requested: bool,
}

impl PartialEq for Chosen {
    fn eq(&self, other: &Self) -> bool {
        self.hero == other.hero
            && self.role == other.role
            && self.from_draft == other.from_draft
            && self.for_enemy == other.for_enemy
            && self.search == other.search
    }
}

impl Eq for Chosen {}

impl Chosen {
    pub fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh_requested)
    }

    pub(super) fn clear_cache(&mut self) {
        self.cache = None;
    }

    pub(super) fn search_heroes<'c>(&mut self, catalog: &'c Catalog) -> Vec<&'c Hero> {
        self.search_cache.get(catalog, &self.search, 0, |_| true)
    }

    pub fn set(&mut self, hero: &str, role: Option<Role>) {
        self.hero = Some(hero.to_string());
        self.role = role;
        self.from_draft = false;
        self.for_enemy = false;
        self.search.clear();
    }

    pub fn set_from_draft(&mut self, hero: &str, role: Option<Role>, for_enemy: bool) {
        self.hero = Some(hero.to_string());
        self.role = role;
        self.from_draft = true;
        self.for_enemy = for_enemy;
        self.search.clear();
    }

    pub(super) fn role_of(&self, roles: &[Role]) -> Option<Role> {
        self.role.filter(|role| roles.contains(role)).or(roles.first().copied())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cached(
        &mut self,
        catalog: &Catalog,
        hero_id: &str,
        builds: &Builds,
        texts: &GameTexts,
        numbers: Option<&Numbers>,
        rank: Rank,
        enemies: &[String],
        lane_partner: Option<&str>,
        lane_opponents: &[(String, Role)],
    ) -> Arc<BuildCache> {
        self.cached_for_lang(catalog, hero_id, builds, texts, numbers, rank, enemies, lane_partner, lane_opponents, lang::current().code)
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_for_lang(
        &mut self,
        catalog: &Catalog,
        hero_id: &str,
        builds: &Builds,
        texts: &GameTexts,
        numbers: Option<&Numbers>,
        rank: Rank,
        enemies: &[String],
        lane_partner: Option<&str>,
        lane_opponents: &[(String, Role)],
        lang_code: &'static str,
    ) -> Arc<BuildCache> {
        let own = texts.talents(hero_id);
        let builds_stamp = builds_fingerprint(builds, hero_id, rank);
        let texts_stamp = texts_fingerprint(texts, own, builds, hero_id, rank);
        let catalog_stamp = catalog_fingerprint(catalog);
        let numbers_stamp = numbers.map_or(0, numbers_fingerprint);

        if let Some(cached) = &self.cache
            && cached.key.builds_stamp == builds_stamp
            && cached.key.texts_stamp == texts_stamp
            && cached.key.catalog_stamp == catalog_stamp
            && cached.key.numbers_stamp == numbers_stamp
            && cached.key.lang == lang_code
            && cached.key.hero_id == hero_id
            && cached.key.role == self.role
            && cached.key.rank == rank
            && cached.key.enemies == enemies
            && cached.key.lane_partner.as_deref() == lane_partner
            && cached.key.lane_opponents == lane_opponents
        {
            return Arc::clone(cached);
        }

        let key = BuildCacheKey {
            builds_stamp,
            texts_stamp,
            catalog_stamp,
            numbers_stamp,
            lang: lang_code,
            hero_id: hero_id.to_string(),
            role: self.role,
            rank,
            enemies: enemies.to_vec(),
            lane_partner: lane_partner.map(str::to_string),
            lane_opponents: lane_opponents.to_vec(),
        };
        let roles = builds.roles(hero_id, rank);
        let total_role_matches: u64 = roles
            .iter()
            .filter_map(|&r| builds.of(hero_id, rank, r))
            .map(|b| b.matches)
            .fold(0u64, u64::saturating_add);
        let role_pills: Vec<CachedRole> = roles
            .iter()
            .map(|&r| {
                let m = builds.of(hero_id, rank, r).map_or(0, |b| b.matches);
                let share_pct = if total_role_matches > 0 { ((m as f64 / total_role_matches as f64) * 100.0).round() as u32 } else { 0 };
                CachedRole { role: r, share_pct }
            })
            .collect();
        let shown_role = self.role_of(&roles);
        let matchup = numbers.zip(shown_role.or(self.role)).and_then(|(numbers, role)| {
            if enemies.is_empty() && lane_partner.is_none() && lane_opponents.is_empty() {
                return None;
            }
            let enemy_refs: Vec<&str> = enemies.iter().map(String::as_str).collect();
            let opp_refs: Vec<(&str, Role)> = lane_opponents.iter().map(|(h, r)| (h.as_str(), *r)).collect();
            numbers.hero_matchup(rank, role, hero_id, &enemy_refs, lane_partner, &opp_refs)
        });
        let build = shown_role.and_then(|role| builds.of(hero_id, rank, role)).cloned();
        let computed = if let Some(build) = build {
            let against: Vec<&str> = enemies.iter().map(String::as_str).collect();
            let others: Vec<CachedOther> = builds
                .others(hero_id, &build, texts, &against)
                .into_iter()
                .map(|other| {
                    let face = other.against.first().and_then(|(enemy, _)| catalog.any_hero(enemy)).and_then(|enemy| enemy.picture.clone());
                    let picture = builds::item_picture(&other.item.item);
                    let under = format!("{:.0}%", other.share);
                    CachedOther {
                        other: OwnedOther { item: other.item.clone(), share: other.share, against: other.against },
                        picture,
                        under,
                        face,
                    }
                })
                .collect();

            let mut core_entries: Vec<OwnedCore> = build.core(texts).into_iter().cloned().map(OwnedCore::Ours).collect();
            core_entries.extend(builds.pro_core(hero_id, &build, texts).into_iter().cloned().map(OwnedCore::Pros));
            core_entries.sort_by_key(OwnedCore::minute);
            let core: Vec<CachedCore> = core_entries
                .into_iter()
                .map(|entry| match &entry {
                    OwnedCore::Ours(bought) => CachedCore {
                        picture: builds::item_picture(&bought.item),
                        corner: tr!(Minutes, minute = bought.minute),
                        under: format!("{:.0}%", build.share(bought.matches)),
                        entry,
                    },
                    OwnedCore::Pros(pro) => CachedCore {
                        picture: builds::item_picture(&pro.item),
                        corner: tr!(Minutes, minute = pro.minute),
                        under: format!("{:.0}%", pro.share),
                        entry,
                    },
                })
                .collect();

            let pros = builds.pro_build(hero_id, build.role).map_or(0, |pro| pro.players);
            let (order, fallback_order_role) = match builds.order_or_fallback(hero_id, rank, build.role) {
                Some((ord, fb)) => (Some(ord), fb),
                None => (None, None),
            };
            let points: Vec<CachedPoint> = order.map_or_else(Vec::new, |ord| {
                ord.skills
                    .iter()
                    .zip(POINT_LEVELS)
                    .map(|(skill, level)| {
                        let tier = talent_tier_of(own, skill);
                        let tier_label = tier.map(|t| if t == 0 { "T".to_string() } else { t.to_string() });
                        let picture = tier.is_none().then(|| builds::skill_picture(skill));
                        CachedPoint { skill: skill.clone(), level, level_label: level.to_string(), tier_label, picture }
                    })
                    .collect()
            });

            let start_raw = build.starting(texts);
            let start_cost = Build::starting_cost(&start_raw, texts);
            let start_note = tr!(StartNote, cost = start_cost, gold = STARTING_GOLD);
            let start: Vec<CachedStart> = start_raw
                .into_iter()
                .map(|bought| CachedStart {
                    picture: builds::item_picture(&bought.item),
                    under: format!("{:.0}%", build.share(bought.matches)),
                    bought,
                })
                .collect();

            let neutrals = builds.neutral_tiers(hero_id, build.role, texts).map(|(neutral, tiers)| {
                let to_item = |(name, share): (&str, f32)| CachedNeutralItem {
                    item: name.to_string(),
                    picture: builds::item_picture(name),
                    share,
                    under: format!("{share:.0}%"),
                };
                let owned_tiers = tiers
                    .into_iter()
                    .map(|tier| OwnedNeutralTier {
                        tier: tier.tier,
                        minute: tier.minute,
                        minute_from_pros: tier.minute_from_pros,
                        reached: tier.reached,
                        kept: tier.kept,
                        tier_label: tr!(Tier, tier = tier.tier),
                        minute_label: tr!(Minutes, minute = tier.minute),
                        trinkets: tier.trinkets.into_iter().map(to_item).collect(),
                        enhancements: tier.enhancements.into_iter().map(to_item).collect(),
                    })
                    .collect();
                (neutral.clone(), owned_tiers)
            });

            let counted_talents = own.iter().any(|talent| build.talent(&talent.id).is_some_and(|taken| taken.matches > 0));
            let talent_rows = precompute_talents(own, &build, counted_talents);
            let matches_label = tr!(FromMatches, count = with_spaces(build.matches));

            BuildCache {
                key,
                shown_role,
                role_pills,
                build: Some(build),
                start,
                start_cost,
                start_note,
                core,
                pros,
                others,
                neutrals,
                points,
                fallback_order_role,
                talent_rows,
                counted_talents,
                matches_label,
                matchup,
            }
        } else {
            BuildCache {
                key,
                shown_role,
                role_pills,
                build: None,
                start: Vec::new(),
                start_cost: 0,
                start_note: String::new(),
                core: Vec::new(),
                pros: 0,
                others: Vec::new(),
                neutrals: None,
                points: Vec::new(),
                fallback_order_role: None,
                talent_rows: Vec::new(),
                counted_talents: false,
                matches_label: String::new(),
                matchup,
            }
        };
        let arc = Arc::new(computed);
        self.cache = Some(Arc::clone(&arc));
        arc
    }
}

fn precompute_talents(own: &[Talent], build: &Build, counted: bool) -> Vec<CachedTalentRow> {
    let mut rows = Vec::with_capacity((own.len() / 2).min(4));
    for tier in (0..(own.len() / 2).min(4)).rev() {
        let (right, left) = (&own[2 * tier], &own[2 * tier + 1]);
        let left_taken = build.talent(&left.id).map_or(0, |taken| taken.matches);
        let right_taken = build.talent(&right.id).map_or(0, |taken| taken.matches);
        let left_new = counted && build.is_new_talent(own, &left.id);
        let right_new = counted && build.is_new_talent(own, &right.id);
        let either_new = left_new || right_new;
        let badge = |taken: u64, is_new: bool| match (counted, is_new) {
            (false, _) => String::new(),
            (true, true) => tr!(NewMark).to_string(),
            (true, false) => format!("{:.0}%", build.share(taken)),
        };
        rows.push(CachedTalentRow {
            tier,
            level_label: (10 + 5 * tier).to_string(),
            left: CachedTalentSide {
                talent: left.clone(),
                more: !either_new && left_taken > right_taken,
                is_new: left_new,
                badge: badge(left_taken, left_new),
            },
            right: CachedTalentSide {
                talent: right.clone(),
                more: !either_new && right_taken > left_taken,
                is_new: right_new,
                badge: badge(right_taken, right_new),
            },
        });
    }
    rows
}

fn is_special_bonus(skill: &str) -> bool {
    skill.as_bytes().get(..13).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"special_bonus"))
}

pub(super) fn talent_tier_of(own: &[Talent], skill: &str) -> Option<u32> {
    match own.iter().position(|talent| talent.id.eq_ignore_ascii_case(skill)) {
        Some(place) => Some(10 + 5 * (place as u32 / 2)),
        None if is_special_bonus(skill) => Some(0),
        None => None,
    }
}

pub(super) fn point_of(texts: &GameTexts, own: &[Talent], skill: &str) -> (String, Option<u32>) {
    match own.iter().position(|talent| talent.id.eq_ignore_ascii_case(skill)) {
        Some(place) => {
            let tier = 10 + 5 * (place as u32 / 2);
            (tr!(TalentOfLevel, tier, talent = own[place].text), Some(tier))
        }
        None if is_special_bonus(skill) => (tr!(ATalent).to_string(), Some(0)),
        None => (texts.skill_name(skill), None),
    }
}

pub(super) fn in_its_place(hero: &str, asked: Role, shown: Role) -> Option<String> {
    (asked != shown).then(|| tr!(InItsPlace, hero, asked = words::role(asked), shown = words::role(shown)))
}

pub(super) fn row_stack_height(line_high: f32, rows: usize) -> f32 {
    let n = rows.max(1) as f32;
    n * line_high + (n - 1.0) * GAP
}

pub(super) fn wrap_item_rows<T>(items: &[T], size: egui::Vec2, room: f32, copies_of: impl Fn(&T) -> u32) -> Vec<Vec<usize>> {
    wrap_item_rows_with_gap(items, size, room, GAP, copies_of)
}

pub(super) fn wrap_item_rows_with_gap<T>(items: &[T], size: egui::Vec2, room: f32, gap: f32, copies_of: impl Fn(&T) -> u32) -> Vec<Vec<usize>> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut used = 0.0_f32;
    for (idx, item) in items.iter().enumerate() {
        let copies = copies_of(item).max(1);
        let (count, _) = drawn(copies, size, room).unwrap_or((1, None));
        let wide = size.x * count as f32 + 2.0 * (count as f32 - 1.0);
        let step = if current.is_empty() { wide } else { gap + wide };
        if !current.is_empty() && used + step > room {
            rows.push(std::mem::take(&mut current));
            used = 0.0;
        }
        used += if current.is_empty() { wide } else { gap + wide };
        current.push(idx);
    }
    if !current.is_empty() {
        rows.push(current);
    }
    rows
}

pub(super) fn neutral_tier_rows(tiers: &[OwnedNeutralTier], tier_wide: f32, room: f32) -> Vec<Vec<usize>> {
    if tiers.is_empty() {
        return Vec::new();
    }
    let min_tier_width = |tier: &OwnedNeutralTier| -> f32 {
        let items = tier.trinkets.len() + tier.enhancements.len().min(1);
        tier_wide + items as f32 * (LEAST_ITEM_WIDE + GAP)
    };
    let total_min: f32 = tiers.iter().map(min_tier_width).sum::<f32>() + (tiers.len().saturating_sub(1) as f32) * GAP;
    if total_min <= room {
        return vec![(0..tiers.len()).collect()];
    }
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut used = 0.0_f32;
    for (idx, tier) in tiers.iter().enumerate() {
        let w = min_tier_width(tier);
        let step = if current.is_empty() { w } else { GAP + w };
        if !current.is_empty() && used + step > room {
            rows.push(std::mem::take(&mut current));
            used = 0.0;
        }
        used += if current.is_empty() { w } else { GAP + w };
        current.push(idx);
    }
    if !current.is_empty() {
        rows.push(current);
    }
    rows
}

pub(super) fn fitted(size: egui::Vec2, count: usize, room: f32) -> egui::Vec2 {
    fitted_with_gap(size, count, room, GAP)
}

pub(super) fn fitted_with_gap(size: egui::Vec2, count: usize, room: f32, gap: f32) -> egui::Vec2 {
    if count == 0 {
        return size;
    }
    let wide = ((room + gap) / count as f32 - gap).floor();
    if wide >= size.x {
        size
    } else {
        let wide = wide.max(LEAST_ITEM_WIDE);
        vec2(wide, (wide * ITEM.y / ITEM.x).round())
    }
}

pub(super) fn drawn(copies: u32, size: egui::Vec2, room: f32) -> Option<(u32, Option<String>)> {
    let wide = |count: u32| size.x * count as f32 + 2.0 * (count as f32 - 1.0);
    let copies = copies.max(1);
    if copies <= MOST_COPIES && wide(copies) <= room {
        Some((copies, None))
    } else if wide(1) <= room {
        Some((1, (copies > 1).then(|| format!("×{copies}"))))
    } else {
        None
    }
}

fn neutral_pros(hero: &str, neutral: &NeutralBuild) -> String {
    match neutral.role {
        Some(role) => tr!(NeutralPros, hero, role = words::as_played(role)),
        None => tr!(NeutralProsAny, hero),
    }
}

pub(super) fn neutral_words(hero: &str, neutral: &NeutralBuild, tier: &OwnedNeutralTier, share: f32, trinket: bool, patch: &str) -> String {
    let (share, pros) = (format!("{share:.0}"), neutral_pros(hero, neutral));
    match trinket {
        true => tr!(TrinketWords, share, tier = tier.tier, players = neutral.players, pros, reached = tier.reached, patch),
        false => tr!(EnhancementWords, share, tier = tier.tier, players = neutral.players, pros, reached = tier.reached, patch),
    }
}

pub(super) fn tier_words(hero: &str, neutral: &NeutralBuild, tier: &OwnedNeutralTier, patch: &str) -> String {
    let pros = neutral_pros(hero, neutral);
    let mut words = if tier.minute_from_pros {
        tr!(TierWordsPros, minute = tier.minute, players = neutral.players, pros, reached = tier.reached, patch)
    } else {
        tr!(TierWords, minute = tier.minute, players = neutral.players, pros, reached = tier.reached, patch)
    };
    if tier.kept > 0 {
        words.push_str(&tr!(TierKept, count = tier.kept));
    }
    words
}

pub(super) fn item_words(build: &Build, item: &Bought) -> String {
    let share = format!("{:.0}", build.share(item.matches));
    let bought = match (item.minute, item.copies) {
        (0, copies) if copies > 1 => tr!(BoughtStartTimes, copies, share),
        (0, _) => tr!(BoughtStart, share),
        (minute, _) => tr!(BoughtAt, share, minute),
    };
    match builds::win_rate(item.matches, item.wins) {
        Some(wins) => tr!(BoughtWins, bought, wins = number(f64::from(wins), 1)),
        None => bought,
    }
}

pub(super) fn pro_words(hero: &str, build: &Build, pro: &ProItem, players: u64) -> String {
    let pros = tr!(ProWords, hero, role = words::as_played(build.role), share = format!("{:.0}", pro.share), players, minute = pro.minute);
    match build.items.iter().find(|item| item.item.eq_ignore_ascii_case(&pro.item)) {
        Some(item) => tr!(ProWordsRank, pros, share = format!("{:.0}", build.share(item.matches))),
        None => pros,
    }
}

pub(super) fn good_vs_summary(other: &OwnedOther, names: &impl HeroNames) -> Option<String> {
    if other.against.is_empty() {
        return None;
    }
    let list = other
        .against
        .iter()
        .map(|(enemy, times)| format!("{} ({}×)", names.hero_name(enemy), number(f64::from(*times), 1)))
        .collect::<Vec<_>>()
        .join(", ");
    let pct = format!("{:.0}", other.share);
    Some(tr!(GoodVsSummary, list, pct))
}

pub(super) fn build_summary(hero: &str, rank: Rank, role: Role, patch: &str, cache: &BuildCache, texts: &GameTexts) -> String {
    let mut lines = Vec::new();
    let patch_part = match patch.trim() {
        "" => String::new(),
        patch => format!(" · {patch}"),
    };
    lines.push(format!("{hero} ({} · {}{patch_part})", words::role(role), words::rank(rank)));

    if !cache.start.is_empty() {
        let items: Vec<String> = cache
            .start
            .iter()
            .map(|entry| {
                let name = texts.item_name(&entry.bought.item);
                if entry.bought.copies > 1 { format!("{name} ×{}", entry.bought.copies) } else { name }
            })
            .collect();
        lines.push(format!("{}: {} ({}/{}g)", tr!(PartStart), items.join(", "), cache.start_cost, STARTING_GOLD));
    }

    if !cache.core.is_empty() {
        let items: Vec<String> = cache
            .core
            .iter()
            .map(|entry| {
                let (item, minute) = match &entry.entry {
                    OwnedCore::Ours(bought) => (bought.item.as_str(), bought.minute),
                    OwnedCore::Pros(pro) => (pro.item.as_str(), pro.minute),
                };
                format!("{} ({})", texts.item_name(item), tr!(Minutes, minute))
            })
            .collect();
        lines.push(format!("{}: {}", tr!(PartCore), items.join(" > ")));
    }

    let mut stats: Vec<(&str, usize, u32, u32)> = Vec::new();
    for point in cache.points.iter().filter(|p| p.tier_label.is_none()) {
        if let Some(entry) = stats.iter_mut().find(|(id, _, _, _)| id.eq_ignore_ascii_case(&point.skill)) {
            entry.1 += 1;
            entry.3 = point.level;
        } else {
            stats.push((point.skill.as_str(), 1, point.level, point.level));
        }
    }
    if stats.len() >= 4 {
        stats.retain(|&(_, count, first, _)| !(first >= 6 && count <= 2));
    }
    stats.sort_by(|a, b| b.1.cmp(&a.1).then(a.3.cmp(&b.3)).then(a.2.cmp(&b.2)));
    if !stats.is_empty() {
        let priority: Vec<String> = stats.into_iter().map(|(id, _, _, _)| texts.skill_name(id)).collect();
        lines.push(format!("{}: {}", tr!(PartSkills), priority.join(" > ")));
    }

    let talents: Vec<String> = cache
        .talent_rows
        .iter()
        .rev()
        .filter_map(|row| {
            let chosen = if row.left.more {
                Some(&row.left.talent.text)
            } else if row.right.more {
                Some(&row.right.talent.text)
            } else {
                None
            }?;
            Some(format!("{}: {chosen}", row.level_label))
        })
        .collect();
    if !talents.is_empty() {
        lines.push(format!("{}: {}", tr!(PartTalents), talents.join(" | ")));
    }

    lines.join("\n")
}

pub(super) fn other_words(build: &Build, other: &OwnedOther, usually: &[(&str, f32)], names: &impl HeroNames) -> String {
    let mut words = item_words(build, &other.item);
    for (enemy, times) in &other.against {
        words.push_str(&tr!(AgainstTimes, hero = names.hero_name(enemy), times = number(f64::from(*times), 1)));
    }
    if !other.against.is_empty() {
        words.push_str(&tr!(InThisMatch, share = format!("{:.0}", other.share)));
    }
    let more: Vec<String> = usually
        .iter()
        .filter(|(enemy, _)| !other.against.iter().any(|(named, _)| named.eq_ignore_ascii_case(enemy)))
        .take(3)
        .map(|(enemy, times)| tr!(HeroTimes, hero = names.hero_name(enemy), times = number(f64::from(*times), 1)))
        .collect();
    if !more.is_empty() {
        match other.against.is_empty() {
            true => words.push_str(&tr!(MoreOftenAgainst, heroes = in_a_list(&more))),
            false => words.push_str(&tr!(AlsoMoreOftenAgainst, heroes = in_a_list(&more))),
        }
    }
    words
}

fn in_a_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [before @ .., last] => tr!(ListAnd, first = before.join(", "), last),
    }
}

pub(super) fn talent_words(build: &Build, talent: &Talent) -> String {
    let Some(taken) = build.talent(&talent.id).filter(|taken| build.share(taken.matches) >= 0.5) else { return tr!(HardlyAnybody).to_string() };
    let share = format!("{:.0}", build.share(taken.matches));
    match builds::win_rate(taken.matches, taken.wins) {
        Some(wins) => tr!(TakeItWins, share, wins = number(f64::from(wins), 1)),
        None => tr!(TakeIt, share),
    }
}

pub(in crate::views) fn with_spaces(number: u64) -> String {
    let digits = number.to_string();
    let mut said = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            said.push(' ');
        }
        said.push(digit);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"format":2,"made":5,"source":"STRATZ","patch":"7.41f","items":["item_branches","item_bfury","item_basher"],"skills":["special_bonus_x","special_bonus_y","axe_berserkers_call"],
        "heroes":{"axe":[{"role":2,"pair":1,"matches":1000,"start":[[0,2,900,500]],"items":[[1,16,880,495],[2,24,200,110]],"talents":[[0,600,330],[1,0,0]]},{"role":4,"pair":1,"matches":200}]},
        "against":{"lina":[[2,250]],"zeus":[[2,150]]}}"#;

    fn build() -> Build {
        let builds = Builds::parse(FILE.as_bytes()).unwrap();
        builds.of("axe", Rank::Archon, Role::Offlane).unwrap().clone()
    }

    #[test]
    fn an_item_says_how_many_buy_it_when_and_how_often_they_win() {
        let build = build();
        let (branches, bfury) = (&build.start[0], &build.items[0]);
        assert_eq!(item_words(&build, branches), "Bought 2 times at the start, in 90 of 100 matches. Those who buy it win 55.6% of their matches.");
        assert_eq!(item_words(&build, bfury), "Bought in 88 of 100 matches, around minute 16. Those who buy it win 56.2% of their matches.");
        let once = Bought { copies: 1, ..branches.clone() };
        assert!(item_words(&build, &once).starts_with("Bought at the start, in 90 of 100 matches."));
        let never = Bought { matches: 0, wins: 0, ..bfury.clone() };
        assert_eq!(item_words(&build, &never), "Bought in 0 of 100 matches, around minute 16.");
    }

    #[test]
    fn an_other_item_says_which_enemies_it_is_bought_against() {
        use super::super::super::UpperNames;
        let builds = Builds::parse(FILE.as_bytes()).unwrap();
        let build = builds.of("axe", Rank::Archon, Role::Offlane).unwrap();
        let texts = GameTexts::default();
        let to_owned = |other: dme_core::builds::Other<'_>| OwnedOther { item: other.item.clone(), share: other.share, against: other.against };
        let alone = to_owned(builds.others("axe", build, &texts, &[]).remove(0));
        let usually = builds.bought_against("item_basher");
        assert_eq!(other_words(build, &alone, &[], &UpperNames), item_words(build, &build.items[1]));
        assert_eq!(other_words(build, &alone, &usually, &UpperNames), format!("{} It is bought more often against LINA (2.5 times) and ZEUS (1.5 times).", item_words(build, &build.items[1])));
        let met = to_owned(builds.others("axe", build, &texts, &["zeus", "lina", "sven"]).remove(0));
        assert_eq!(
            other_words(build, &met, &usually, &UpperNames),
            "Bought in 20 of 100 matches, around minute 24. Those who buy it win 55.0% of their matches. Against LINA it is bought 2.5 times as often. Against ZEUS it is bought 1.5 times as often. That makes about 48 of 100 in this match."
        );
        let some = to_owned(builds.others("axe", build, &texts, &["zeus"]).remove(0));
        assert!(other_words(build, &some, &usually, &UpperNames).ends_with("in this match. It is also bought more often against LINA (2.5 times)."));
        assert_eq!([in_a_list(&[]), in_a_list(&["A".to_string()]), in_a_list(&["A".into(), "B".into(), "C".into()])], ["", "A", "A, B and C"]);
    }

    #[test]
    fn what_most_pros_buy_says_so_beside_what_the_players_of_the_rank_do() {
        let build = build();
        let bottle = ProItem { item: "item_bottle".to_string(), share: 96.4, minute: 2 };
        assert_eq!(
            pro_words("Axe", &build, &bottle, 109),
            "Most pros who play Axe in the offlane buy it: 96 of 100 of the 109 who did in recent pro matches, around minute 2."
        );
        let basher = ProItem { item: "item_basher".to_string(), share: 60.0, minute: 22 };
        assert!(pro_words("Axe", &build, &basher, 20).ends_with("Of the players of your rank, 20 of 100 buy it."));
    }

    #[test]
    fn a_core_with_more_items_than_room_has_smaller_pictures() {
        let size = vec2(44.0, 32.0);
        assert_eq!(fitted(size, 10, 600.0), size);
        assert_eq!(fitted(size, 10, 494.0), size);
        assert_eq!(fitted(size, 12, 494.0), vec2(35.0, 25.0));
        assert_eq!(fitted(size, 40, 494.0), vec2(30.0, 22.0));
        assert_eq!(fitted(size, 0, 10.0), size);
    }

    #[test]
    fn copies_are_drawn_side_by_side_where_they_fit_and_are_said_where_they_do_not() {
        let size = vec2(44.0, 32.0);
        assert_eq!(drawn(3, size, 200.0), Some((3, None)));
        assert_eq!(drawn(3, size, 136.0), Some((3, None)));
        assert_eq!(drawn(3, size, 135.0), Some((1, Some("×3".to_string()))));
        assert_eq!(drawn(6, size, 900.0), Some((1, Some("×6".to_string()))), "too many to draw");
        assert_eq!(drawn(1, size, 44.0), Some((1, None)));
        assert_eq!(drawn(0, size, 44.0), Some((1, None)));
        assert_eq!(drawn(2, size, 43.0), None, "no room for even one");
    }

    #[test]
    fn a_skill_point_says_what_it_is_put_in() {
        let talent = |id: &str, text: &str| Talent { id: id.to_string(), text: text.to_string() };
        let own = [talent("special_bonus_a", "+1 A"), talent("special_bonus_b", "+2 B"), talent("special_bonus_c", "+3 C"), talent("special_bonus_d", "+4 D")];
        let texts = GameTexts::default();
        assert_eq!(point_of(&texts, &own, "axe_berserkers_call"), ("Axe Berserkers Call".to_string(), None));
        assert_eq!(point_of(&texts, &own, "special_bonus_b"), ("the talent of level 10, +2 B".to_string(), Some(10)));
        assert_eq!(point_of(&texts, &own, "SPECIAL_BONUS_C"), ("the talent of level 15, +3 C".to_string(), Some(15)));
        assert_eq!(point_of(&texts, &own, "special_bonus_other"), ("a talent".to_string(), Some(0)), "one that is not among the hero's own");
    }

    #[test]
    fn non_ascii_skill_ids_crossing_byte_thirteen_never_panic() {
        let texts = GameTexts::default();
        let crossing = "special_bonuж_hp";
        assert!(!crossing.is_char_boundary(13));
        assert_eq!(talent_tier_of(&[], crossing), None);
        assert_eq!(point_of(&texts, &[], crossing).1, None);

        let cyrillic = "навыкгероя_тест";
        assert!(!cyrillic.is_char_boundary(13));
        assert_eq!(talent_tier_of(&[], cyrillic), None);
        assert_eq!(point_of(&texts, &[], cyrillic).1, None);
    }

    #[test]
    fn a_talent_says_how_many_take_it_and_how_often_they_win() {
        let build = build();
        let talent = |id: &str| Talent { id: id.to_string(), text: String::new() };
        assert_eq!(talent_words(&build, &talent("special_bonus_x")), "60 of 100 take it. They win 55.0% of their matches.");
        assert_eq!(talent_words(&build, &talent("special_bonus_y")), "Hardly anybody takes it.");
        assert_eq!(talent_words(&build, &talent("special_bonus_unknown")), "Hardly anybody takes it.");
        let mut few = build.clone();
        (few.talents[0].matches, few.talents[0].wins) = (3, 3);
        assert_eq!(talent_words(&few, &talent("special_bonus_x")), "Hardly anybody takes it.");
    }

    #[test]
    fn the_build_shown_is_of_the_role_asked_for_or_of_the_one_played_most() {
        let roles = [Role::Offlane, Role::HardSupport];
        let mut chosen = Chosen::default();
        assert_eq!(chosen.role_of(&roles), Some(Role::Offlane), "nothing asked for: the most played");
        chosen.set("axe", Some(Role::HardSupport));
        assert_eq!((chosen.hero.as_deref(), chosen.role_of(&roles)), (Some("axe"), Some(Role::HardSupport)));
        chosen.search = "ax".to_string();
        chosen.set("axe", Some(Role::Mid));
        assert_eq!(chosen.role_of(&roles), Some(Role::Offlane));
        assert!(chosen.search.is_empty(), "what was typed has done its part");
        assert_eq!(chosen.role_of(&[]), None);
        assert_eq!(
            in_its_place("Crystal Maiden", Role::Carry, Role::HardSupport).as_deref(),
            Some("Too few play Crystal Maiden as Carry in this rank for a build of its own. This is the build of Hard support, the role Crystal Maiden is played in most.")
        );
        assert_eq!(in_its_place("Axe", Role::Offlane, Role::Offlane), None);
    }

    #[test]
    fn a_neutral_item_says_how_many_pros_take_it_and_who_they_are() {
        let neutral = NeutralBuild { role: Some(Role::Carry), players: 12, tiers: Vec::new() };
        let item = |name: &str, share: f32| CachedNeutralItem { item: name.to_string(), picture: builds::item_picture(name), share, under: format!("{share:.0}%") };
        let tier = OwnedNeutralTier {
            tier: 2,
            minute: 15,
            minute_from_pros: false,
            reached: 9,
            kept: 2,
            tier_label: "Tier 2".to_string(),
            minute_label: "15m".to_string(),
            trinkets: vec![item("item_brick", 44.4)],
            enhancements: Vec::new(),
        };
        assert_eq!(neutral_words("Slark", &neutral, &tier, 44.4, true, "7.42"), "44 of 100 took it as their trinket of tier 2: of the 12 pros who played Slark as carry, the 9 who got that far, in pro matches of patch 7.42.");
        assert_eq!(
            tier_words("Slark", &neutral, &tier, "7.42"),
            "Opens at minute 15. Of the 12 pros who played Slark as carry, 9 made something of it, in pro matches of patch 7.42. 2 of them kept the trinket they had and took only a new enhancement."
        );
        let from_pros = OwnedNeutralTier { minute: 18, minute_from_pros: true, ..tier.clone() };
        assert!(tier_words("Slark", &neutral, &from_pros, "7.42").starts_with("Crafted around minute 18 in pro matches."));
        let any = NeutralBuild { role: None, ..neutral };
        assert!(tier_words("Slark", &any, &OwnedNeutralTier { kept: 0, ..tier }, "7.42").ends_with("pros who played Slark in any role (too few played it in this one), 9 made something of it, in pro matches of patch 7.42."));
    }

    #[test]
    fn neutral_tiers_stay_on_one_row_when_wide_and_wrap_when_narrow() {
        let item = |name: &str, share: f32| CachedNeutralItem { item: name.to_string(), picture: String::new(), share, under: format!("{share:.0}%") };
        let tier = |n: u32| OwnedNeutralTier {
            tier: n,
            minute: n * 9,
            minute_from_pros: true,
            reached: 10,
            kept: 0,
            tier_label: format!("Tier {n}"),
            minute_label: format!("{}m", n * 9),
            trinkets: vec![item("a", 50.0), item("b", 30.0)],
            enhancements: vec![item("c", 40.0)],
        };
        let tiers = vec![tier(1), tier(2), tier(3), tier(4)];
        assert_eq!(neutral_tier_rows(&tiers, 44.0, 900.0), vec![vec![0, 1, 2, 3]]);
        let wrapped = neutral_tier_rows(&tiers, 44.0, 480.0);
        assert_eq!(wrapped.len(), 2);
        let flat: Vec<usize> = wrapped.into_iter().flatten().collect();
        assert_eq!(flat, vec![0, 1, 2, 3]);
    }

    #[test]
    fn builds_cache_reuses_arc_and_invalidates_on_role_rank_enemies_lang_or_texts_change() {
        let catalog = Catalog::default();
        let builds = Builds::parse(FILE.as_bytes()).unwrap();
        let texts_a = GameTexts::default();
        let texts_b = GameTexts::default();
        let mut chosen = Chosen::default();
        chosen.set("axe", Some(Role::Offlane));

        let first = chosen.cached_for_lang(&catalog, "axe", &builds, &texts_a, None, Rank::Archon, &[], None, &[], "en");
        let again = chosen.cached_for_lang(&catalog, "axe", &builds, &texts_a, None, Rank::Archon, &[], None, &[], "en");
        assert!(Arc::ptr_eq(&first, &again), "repeated calls reuse the same Arc without cloning");
        assert_eq!(first.shown_role, Some(Role::Offlane));
        assert_eq!(first.core.len(), 1);
        assert_eq!(first.core[0].picture, builds::item_picture("item_bfury"));
        assert_eq!(first.others.len(), 1);
        assert!(first.others[0].other.against.is_empty());

        let russian = chosen.cached_for_lang(&catalog, "axe", &builds, &texts_a, None, Rank::Archon, &[], None, &[], "ru");
        assert!(!Arc::ptr_eq(&first, &russian), "language switch invalidates BuildCache");
        assert_eq!(russian.key.lang, "ru");

        let reloaded = chosen.cached_for_lang(&catalog, "axe", &builds, &texts_b, None, Rank::Archon, &[], None, &[], "ru");
        assert!(!Arc::ptr_eq(&russian, &reloaded), "reloaded GameTexts invalidates BuildCache");

        let enemies = vec!["lina".to_string()];
        let against = chosen.cached_for_lang(&catalog, "axe", &builds, &texts_b, None, Rank::Archon, &enemies, None, &[], "en");
        assert_eq!(against.key.enemies, enemies);
        assert_eq!(against.others[0].other.against.len(), 1);

        chosen.refresh_requested = true;
        assert!(chosen.take_refresh());
        assert!(!chosen.take_refresh());
    }

    #[test]
    fn builds_cache_defeats_in_place_pointer_reuse_on_texts_builds_and_catalog() {
        let mut catalog = Box::new(Catalog::default());
        let mut builds = Box::new(Builds::parse(FILE.as_bytes()).unwrap());
        let items_v1 = br#""DOTAAbilities" { "item_branches" { "ItemCost" "50" } }"#;
        let items_v2 = br#""DOTAAbilities" { "item_branches" { "ItemCost" "60" } }"#;
        let mut texts = Box::new(GameTexts::from_files(dme_core::names::Names::default(), &[], items_v1, b""));
        let mut chosen = Chosen::default();
        chosen.set("axe", Some(Role::Offlane));

        let texts_ptr = (&*texts) as *const GameTexts as usize;
        let builds_ptr = (&*builds) as *const Builds as usize;
        let catalog_ptr = (&*catalog) as *const Catalog as usize;

        let first = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, None, Rank::Archon, &[], None, &[], "en");
        assert!(first.start_note.contains("100"), "2 branches * 50 gold = 100");

        *texts = GameTexts::from_files(dme_core::names::Names::default(), &[], items_v2, b"");
        assert_eq!((&*texts) as *const GameTexts as usize, texts_ptr);
        let after_texts = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, None, Rank::Archon, &[], None, &[], "en");
        assert!(!Arc::ptr_eq(&first, &after_texts), "in-place GameTexts replacement invalidates BuildCache");
        assert!(after_texts.start_note.contains("120"), "2 branches * 60 gold = 120");

        let file_v2 = FILE.replace("7.41f", "7.42");
        *builds = Builds::parse(file_v2.as_bytes()).unwrap();
        assert_eq!((&*builds) as *const Builds as usize, builds_ptr);
        let after_builds = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, None, Rank::Archon, &[], None, &[], "en");
        assert!(!Arc::ptr_eq(&after_texts, &after_builds), "in-place Builds replacement invalidates BuildCache");

        *catalog = Catalog {
            heroes: vec![Hero { id: "axe".to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() }],
            ..Catalog::default()
        };
        assert_eq!((&*catalog) as *const Catalog as usize, catalog_ptr);
        let after_catalog = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, None, Rank::Archon, &[], None, &[], "en");
        assert!(!Arc::ptr_eq(&after_builds, &after_catalog), "in-place Catalog replacement invalidates BuildCache");

        chosen.clear_cache();
        let rebuilt = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, None, Rank::Archon, &[], None, &[], "en");
        assert!(!Arc::ptr_eq(&after_catalog, &rebuilt));
    }

    #[test]
    fn large_numbers_are_easy_to_read() {
        assert_eq!([with_spaces(0), with_spaces(950), with_spaces(1000), with_spaces(137_179), with_spaces(1_234_567)], ["0", "950", "1 000", "137 179", "1 234 567"]);
    }

    #[test]
    fn chosen_draft_flags_role_pills_fallback_order_matchup_cache_and_copy_summary() {
        let mut chosen = Chosen::default();
        chosen.set_from_draft("axe", Some(Role::Offlane), true);
        assert!(chosen.from_draft && chosen.for_enemy);
        chosen.set("lina", None);
        assert!(!chosen.from_draft && !chosen.for_enemy);

        let file = r#"{
            "format":2,"made":10,"source":"STRATZ","patch":"7.42a",
            "items":["item_branches","item_bfury","item_basher"],
            "skills":["special_bonus_x","special_bonus_y","axe_counter_helix","axe_berserkers_call","axe_battle_hunger","axe_culling_blade"],
            "heroes":{"axe":[
                {"role":2,"pair":1,"matches":800,"start":[[0,2,700,400]],"items":[[1,16,700,400],[2,24,150,80]],"talents":[[0,600,330],[1,100,40]]},
                {"role":4,"pair":1,"matches":200,"start":[[0,1,150,80]],"items":[],"talents":[]}
            ]},
            "orders":{"axe":[[4,120,[2,3,2,4,2,5,2,3,3,0,3,5,4,4,1]]]},
            "against":{"lina":[[2,250]],"zeus":[[2,150]]}
        }"#;
        let builds = Builds::parse(file.as_bytes()).unwrap();
        let items_txt = br#""DOTAAbilities" { "item_branches" { "ItemCost" "50" } "item_bfury" { "ItemCost" "3900" } "item_basher" { "ItemCost" "2875" } }"#;
        let heroes_txt = br#""DOTAHeroes" { "npc_dota_hero_axe" { "Ability10" "special_bonus_x" "Ability11" "special_bonus_y" } }"#;
        let texts = GameTexts::from_files(dme_core::names::Names::default(), &[], items_txt, heroes_txt);
        let catalog = Catalog::default();

        let rank = r#"{"played":[[500,500,500],[500,500,500],[500,500,500],[500,500,500],[500,500,500]],"won":[[260,250,240],[260,250,240],[260,250,240],[260,250,240],[260,250,240]]}"#;
        let pair = r#"{"against":[[0,20,-10],[-20,0,0],[10,0,0]],"with":[[0,0,15],[0,0,0],[15,0,0]]}"#;
        let lane = r#"{"played":[[500,500,500],[500,500,500],[500,500,500],[500,500,500],[500,500,500]],"won":[[260,250,240],[260,250,240],[260,250,240],[260,250,240],[260,250,240]],"drawn":[[40,40,40],[40,40,40],[40,40,40],[40,40,40],[40,40,40]],"against":[ [[0,30,0],[0,0,0],[0,0,0]], [[0,30,0],[0,0,0],[0,0,0]], [[0,30,0],[0,0,0],[0,0,0]], [[0,30,0],[0,0,0],[0,0,0]], [[0,30,0],[0,0,0],[0,0,0]] ],"with":[ [[0,0,12],[0,0,0],[0,0,0]], [[0,0,12],[0,0,0],[0,0,0]], [[0,0,12],[0,0,0],[0,0,0]], [[0,0,12],[0,0,0],[0,0,0]], [[0,0,12],[0,0,0],[0,0,0]] ]}"#;
        let num_json = format!(
            r#"{{"format":1,"made":1000,"source":"STRATZ","patch":"7.42a","heroes":["axe","lina","zeus"],"ranks":[{}],"pairs":[{}],"lanes":[{}]}}"#,
            [rank; 8].join(","),
            [pair; 4].join(","),
            [lane; 4].join(",")
        );
        let numbers = Numbers::parse(num_json.as_bytes()).unwrap();

        chosen.set_from_draft("axe", Some(Role::Offlane), false);
        let enemies = vec!["lina".to_string()];
        let lane_opps = vec![("lina".to_string(), Role::Carry)];
        let cached = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, Some(&numbers), Rank::Archon, &enemies, Some("zeus"), &lane_opps, "en");
        assert_eq!(cached.role_pills, vec![CachedRole { role: Role::Offlane, share_pct: 80 }, CachedRole { role: Role::HardSupport, share_pct: 20 }]);
        assert_eq!(cached.fallback_order_role, Some(Role::HardSupport));
        assert!(!cached.points.is_empty());
        let matchup = cached.matchup.as_ref().expect("matchup cached");
        assert!((matchup.vs_enemies - 2.0).abs() < 0.01);
        assert!(matchup.lane_points.is_some());

        let cached_no_lane = chosen.cached_for_lang(&catalog, "axe", &builds, &texts, Some(&numbers), Rank::Archon, &enemies, None, &[], "en");
        assert!(!Arc::ptr_eq(&cached, &cached_no_lane));
        assert_eq!(cached_no_lane.matchup.as_ref().unwrap().lane_points, None);

        let lead = good_vs_summary(&cached.others[0].other, &super::super::super::UpperNames).unwrap();
        assert!(lead.starts_with("Good vs LINA (2.5×) → ~"), "{lead}");

        let summary = build_summary("Axe", Rank::Archon, Role::Offlane, "7.42a", &cached, &texts);
        assert!(summary.contains("Axe (Offlane · Archon · 7.42a)"), "{summary}");
        assert!(summary.contains("100/600g"), "{summary}");
        assert!(summary.contains("16 min"), "{summary}");
        assert!(summary.contains("Axe Counter Helix > Axe Berserkers Call > Axe Battle Hunger"), "{summary}");
        assert!(!summary.contains("Axe Culling Blade"), "standard 2-point ult excluded from basic max order: {summary}");
    }
}
