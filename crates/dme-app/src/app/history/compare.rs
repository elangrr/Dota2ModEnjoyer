use std::collections::{BTreeMap, BTreeSet};

use dme_core::apply::{self, EffectsFor, HERO_EFFECT_SLOT, Pick};
use dme_core::catalog::Catalog;
use dme_core::items::hero_short_name;
use dme_core::loadout::Loadout;
use dme_core::{trails, trees};

use super::{Run, Trial};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EffectiveScope {
    Unused,
    Every,
    Heroes(BTreeSet<String>),
}

pub(crate) fn effective_scope(loadout: &Loadout) -> EffectiveScope {
    if !loadout.picks().iter().any(apply::is_for_heroes) {
        return EffectiveScope::Unused;
    }
    match loadout.effects_for() {
        EffectsFor::Every => EffectiveScope::Every,
        EffectsFor::Picked => EffectiveScope::Heroes(
            loadout.picks().iter().filter_map(|p| p.hero.as_deref()).map(str::to_ascii_lowercase).collect(),
        ),
        EffectsFor::These(heroes) => EffectiveScope::Heroes(heroes.iter().map(|h| h.to_ascii_lowercase()).collect()),
    }
}

pub(crate) fn same_effective_scope(a: &Loadout, b: &Loadout) -> bool {
    effective_scope(a) == effective_scope(b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuidesDiff {
    OnInCrashed,
    OffInCrashed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScopeDiff {
    pub crashed: EffectiveScope,
    pub worked: EffectiveScope,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunDiff {
    pub only_in_crashed: Vec<Pick>,
    pub changed: Vec<(Pick, Pick)>,
    pub only_in_worked: Vec<Pick>,
    pub scope: Option<ScopeDiff>,
    pub guides: Option<GuidesDiff>,
    pub guides_unknown: bool,
    pub app: Option<(String, String)>,
    pub app_unknown: bool,
}

impl RunDiff {
    pub fn is_same_setup(&self) -> bool {
        self.only_in_crashed.is_empty()
            && self.changed.is_empty()
            && self.only_in_worked.is_empty()
            && self.scope.is_none()
            && self.guides.is_none()
            && self.app.is_none()
    }

    pub fn total_items(&self) -> usize {
        self.only_in_crashed.len()
            + self.changed.len()
            + self.only_in_worked.len()
            + usize::from(self.scope.is_some())
            + usize::from(self.guides.is_some())
            + usize::from(self.app.is_some())
    }

    fn sort_key(&self) -> (usize, usize) {
        (self.total_items(), self.only_in_worked.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NarrowKind {
    Heroes,
    World,
    Mixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NextStep {
    CheckFiles,
    RunTrial(Trial),
    DisableGuides,
    RevertScope,
    RetestSinglePick(Pick),
    NarrowPicks { kind: NarrowKind, count: usize },
    CheckIntermittent,
}

#[derive(Clone, Debug)]
pub(crate) enum Outcome<'a> {
    NoMods,
    NoBuild,
    NoWorkingRun { other_build_worked: bool, normal_also_crashed: bool },
    SameSetup { worked: &'a Run, guides_unknown: bool, app_unknown: bool, normal_also_crashed: bool },
    Compared { worked: &'a Run, diff: RunDiff, normal_also_crashed: bool },
}

#[derive(Clone, Debug)]
pub(crate) struct Diagnosis<'a> {
    pub crashed: &'a Run,
    pub outcome: Outcome<'a>,
    pub next: NextStep,
}

pub(crate) fn diff_runs(crashed: &Run, worked: &Run) -> RunDiff {
    let slot_key = |p: &Pick| (p.hero.as_deref().map(str::to_ascii_lowercase), p.slot.to_ascii_lowercase());
    let mut crashed_slots: BTreeMap<(Option<String>, String), &Pick> = BTreeMap::new();
    for p in crashed.selection.picks() {
        crashed_slots.insert(slot_key(p), p);
    }
    let mut worked_slots: BTreeMap<(Option<String>, String), &Pick> = BTreeMap::new();
    for p in worked.selection.picks() {
        worked_slots.insert(slot_key(p), p);
    }

    let mut only_in_crashed = Vec::new();
    let mut changed = Vec::new();
    let mut only_in_worked = Vec::new();

    for (key, c_pick) in &crashed_slots {
        match worked_slots.get(key) {
            None => only_in_crashed.push((*c_pick).clone()),
            Some(w_pick) if !same_effective_pick(c_pick, w_pick) => changed.push(((*c_pick).clone(), (*w_pick).clone())),
            _ => {}
        }
    }
    for (key, w_pick) in &worked_slots {
        if !crashed_slots.contains_key(key) {
            only_in_worked.push((*w_pick).clone());
        }
    }

    let (c_scope, w_scope) = (effective_scope(&crashed.selection), effective_scope(&worked.selection));
    let scope = (c_scope != EffectiveScope::Unused && w_scope != EffectiveScope::Unused && c_scope != w_scope)
        .then_some(ScopeDiff { crashed: c_scope, worked: w_scope });

    let (guides, guides_unknown) = match (crashed.guides(), worked.guides()) {
        (Some(true), Some(false)) => (Some(GuidesDiff::OnInCrashed), false),
        (Some(false), Some(true)) => (Some(GuidesDiff::OffInCrashed), false),
        (Some(_), Some(_)) => (None, false),
        _ => (None, true),
    };

    let (app, app_unknown) = match (&crashed.app, &worked.app) {
        (Some(c), Some(w)) if c != w => (Some((c.clone(), w.clone())), false),
        (Some(_), Some(_)) => (None, false),
        (None, None) => (None, false),
        _ => (None, true),
    };

    RunDiff { only_in_crashed, changed, only_in_worked, scope, guides, guides_unknown, app, app_unknown }
}

fn same_effective_pick(a: &Pick, b: &Pick) -> bool {
    a.item == b.item && a.style == b.style && a.effective_effect() == b.effective_effect()
}

pub(crate) fn diagnose<'a>(runs: &[&'a Run], selected_crash: Option<u32>) -> Option<Diagnosis<'a>> {
    let crashed = selected_crash
        .and_then(|num| runs.iter().copied().find(|r| r.number == num && r.worked == Some(false)))
        .or_else(|| runs.iter().copied().find(|r| r.worked == Some(false)))?;

    if crashed.is_normal() {
        return Some(Diagnosis { crashed, outcome: Outcome::NoMods, next: NextStep::CheckFiles });
    }
    if crashed.build.is_empty() {
        return Some(Diagnosis { crashed, outcome: Outcome::NoBuild, next: NextStep::RunTrial(Trial::Normal) });
    }

    let same_build: Vec<&Run> = runs.iter().copied().filter(|r| r.on_the_build_of(crashed)).collect();
    let normal_also_crashed = same_build.iter().any(|r| r.is_normal() && r.worked == Some(false));
    let normal_tested = same_build.iter().any(|r| r.is_normal() && r.worked.is_some());

    let working: Vec<&Run> = same_build.iter().copied().filter(|r| r.worked == Some(true)).collect();
    if working.is_empty() {
        let other_build_worked = runs.iter().any(|r| r.worked == Some(true) && !r.on_the_build_of(crashed));
        let next = if normal_also_crashed { NextStep::CheckFiles } else { NextStep::RunTrial(Trial::Normal) };
        return Some(Diagnosis {
            crashed,
            outcome: Outcome::NoWorkingRun { other_build_worked, normal_also_crashed },
            next,
        });
    }

    let (worked, diff) = working
        .into_iter()
        .map(|w| {
            let d = diff_runs(crashed, w);
            (w, d)
        })
        .min_by(|(w_a, d_a), (w_b, d_b)| d_a.sort_key().cmp(&d_b.sort_key()).then_with(|| w_b.number.cmp(&w_a.number)))
        .expect("working is non-empty");

    if diff.is_same_setup() {
        let next = if normal_also_crashed {
            NextStep::CheckFiles
        } else if !normal_tested {
            NextStep::RunTrial(Trial::Normal)
        } else {
            NextStep::CheckIntermittent
        };
        return Some(Diagnosis {
            crashed,
            outcome: Outcome::SameSetup {
                worked,
                guides_unknown: diff.guides_unknown,
                app_unknown: diff.app_unknown,
                normal_also_crashed,
            },
            next,
        });
    }

    let next = choose_next_step(&diff, &same_build, normal_also_crashed);
    Some(Diagnosis { crashed, outcome: Outcome::Compared { worked, diff, normal_also_crashed }, next })
}

fn choose_next_step(diff: &RunDiff, same_build: &[&Run], normal_also_crashed: bool) -> NextStep {
    if normal_also_crashed {
        return NextStep::CheckFiles;
    }
    let trial_done = |mode: Trial| same_build.iter().any(|r| r.mode == Some(mode) && r.worked.is_some());

    let crashed_side = || diff.only_in_crashed.iter().chain(diff.changed.iter().map(|(c, _)| c));
    let diff_heroes = crashed_side().filter(|p| p.hero.is_some()).count();
    let diff_world = crashed_side().filter(|p| p.hero.is_none()).count();
    let diff_guides = diff.guides == Some(GuidesDiff::OnInCrashed);

    if diff_heroes > 0 && diff_world > 0 {
        if !trial_done(Trial::NoWorld) {
            return NextStep::RunTrial(Trial::NoWorld);
        }
        if !trial_done(Trial::NoHeroes) {
            return NextStep::RunTrial(Trial::NoHeroes);
        }
        if diff_guides && !trial_done(Trial::NoGuides) {
            return NextStep::RunTrial(Trial::NoGuides);
        }
    } else if diff_guides && (diff_heroes > 0 || diff_world > 0) {
        if !trial_done(Trial::NoGuides) {
            return NextStep::RunTrial(Trial::NoGuides);
        }
        if diff_world > 0 && !trial_done(Trial::NoWorld) {
            return NextStep::RunTrial(Trial::NoWorld);
        }
        if diff_heroes > 0 && !trial_done(Trial::NoHeroes) {
            return NextStep::RunTrial(Trial::NoHeroes);
        }
    }

    let total_pick_diffs = diff_heroes + diff_world;
    if total_pick_diffs == 0 && diff.scope.is_none() && diff_guides {
        return if !trial_done(Trial::NoGuides) { NextStep::RunTrial(Trial::NoGuides) } else { NextStep::DisableGuides };
    }
    if total_pick_diffs == 0 && diff.scope.is_some() && !diff_guides {
        return NextStep::RevertScope;
    }
    if total_pick_diffs == 1 && diff.only_in_worked.is_empty() && !diff_guides && diff.scope.is_none() {
        let pick = crashed_side().next().cloned().expect("total_pick_diffs == 1");
        return NextStep::RetestSinglePick(pick);
    }
    if total_pick_diffs > 0 {
        let kind = match (diff_heroes > 0, diff_world > 0) {
            (true, false) => NarrowKind::Heroes,
            (false, true) => NarrowKind::World,
            _ => NarrowKind::Mixed,
        };
        return NextStep::NarrowPicks { kind, count: total_pick_diffs };
    }

    let normal_tested = same_build.iter().any(|r| r.is_normal() && r.worked.is_some());
    if !normal_tested {
        NextStep::RunTrial(Trial::Normal)
    } else {
        NextStep::CheckIntermittent
    }
}

pub(crate) fn trial_enabled(mode: Trial, loadout: &Loadout, shop_builds: bool) -> bool {
    let heroes = loadout.picks().iter().filter(|p| p.hero.is_some()).count();
    let world = loadout.len() - heroes;
    match mode {
        Trial::Normal => true,
        Trial::NoWorld => world > 0,
        Trial::NoHeroes => heroes > 0,
        Trial::NoGuides => shop_builds,
    }
}

pub(crate) fn pick_label(catalog: Option<&Catalog>, pick: &Pick) -> String {
    let owner = match pick.hero.as_deref() {
        Some(hero_id) => catalog.and_then(|c| c.any_hero(hero_id)).map_or_else(|| hero_short_name(hero_id).to_string(), |h| h.name.clone()),
        None => tr!(WorldOwner).to_string(),
    };
    let (slot_name, item_value) = pick_slot_and_value(catalog, pick);
    let place = tr!(FoundAt, owner, slot = slot_name);
    tr!(Piece, slot = place, item = item_value)
}

pub(crate) fn pick_value_only(catalog: Option<&Catalog>, pick: &Pick) -> String {
    pick_slot_and_value(catalog, pick).1
}

pub(crate) fn pick_place_only(catalog: Option<&Catalog>, pick: &Pick) -> String {
    let owner = match pick.hero.as_deref() {
        Some(hero_id) => catalog.and_then(|c| c.any_hero(hero_id)).map_or_else(|| hero_short_name(hero_id).to_string(), |h| h.name.clone()),
        None => tr!(WorldOwner).to_string(),
    };
    let slot_name = pick_slot_and_value(catalog, pick).0;
    tr!(FoundAt, owner, slot = slot_name)
}

fn pick_slot_and_value(catalog: Option<&Catalog>, pick: &Pick) -> (String, String) {
    if pick.hero.is_some() && pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT) {
        let effect = pick
            .item
            .parse::<u32>()
            .ok()
            .and_then(|id| catalog.and_then(|c| c.hero_effects.iter().find(|e| e.id == id)));
        let value = match effect {
            Some(fx) => format_hero_effect(fx.name.as_str(), fx.colorable, pick.style),
            None => format_unknown_effect(&pick.item, pick.style),
        };
        return (tr!(SpecialEffect).to_string(), value);
    }

    if let Some(slot) = catalog.and_then(|c| c.slot(pick.hero.as_deref(), &pick.slot)) {
        let value = if let Some(entry) = slot.entry(&pick.item) {
            let mut text = crate::views::loadout::in_words(slot, pick, entry).0.into_owned();
            if pick.style > 0 && entry.in_style(pick.style).0.is_none() {
                let style = tr!(StyleNumber, number = pick.style + 1);
                text = tr!(InStyle, item = text, style);
            }
            if let Some(effect_id) = pick.effective_effect()
                && slot.effect(effect_id).is_none()
            {
                text = tr!(WithEffect, item = text, effect = format!("#{effect_id}"));
            }
            text
        } else {
            fallback_item_value(pick)
        };
        return (slot.name.clone(), value);
    }

    (pick.slot.clone(), fallback_item_value(pick))
}

fn format_hero_effect(name: &str, colorable: bool, style: u32) -> String {
    if colorable
        && style > 0
        && let Some(color) = trails::prismatic_color(style)
    {
        return tr!(InStyle, item = name, style = crate::lang::words::prismatic_color(color));
    }
    if style > 0 {
        return tr!(InStyle, item = name, style = tr!(StyleNumber, number = style + 1));
    }
    name.to_string()
}

fn format_unknown_effect(item: &str, style: u32) -> String {
    let base = format!("#{item}");
    if style > 0 {
        if let Some(color) = trails::prismatic_color(style) {
            return tr!(InStyle, item = base, style = crate::lang::words::prismatic_color(color));
        }
        return tr!(InStyle, item = base, style = tr!(StyleNumber, number = style + 1));
    }
    base
}

fn fallback_item_value(pick: &Pick) -> String {
    let mut text = if trails::is_pick(pick) {
        trails::kind(&pick.item).map_or_else(|| pick.item.clone(), |t| t.name.to_string())
    } else if trees::is_pick(pick) {
        trees::kind(&pick.item).map_or_else(|| pick.item.clone(), |t| t.name.to_string())
    } else {
        pick.item.clone()
    };
    if pick.style > 0 {
        let style = if trails::is_pick(pick)
            && let Some(color) = trails::prismatic_color(pick.style)
        {
            crate::lang::words::prismatic_color(color).to_string()
        } else {
            tr!(StyleNumber, number = pick.style + 1)
        };
        text = tr!(InStyle, item = text, style);
    }
    if let Some(effect_id) = pick.effective_effect() {
        text = tr!(WithEffect, item = text, effect = format!("#{effect_id}"));
    }
    text
}

pub(crate) fn scope_label(catalog: Option<&Catalog>, scope: &EffectiveScope) -> String {
    match scope {
        EffectiveScope::Unused => tr!(PresetScopeNobody).to_string(),
        EffectiveScope::Every => tr!(PresetScopeEvery).to_string(),
        EffectiveScope::Heroes(ids) if ids.is_empty() => tr!(PresetScopeNobody).to_string(),
        EffectiveScope::Heroes(ids) => {
            let mut names: Vec<String> = ids
                .iter()
                .map(|id| match catalog {
                    Some(c) => crate::views::hero_name_of(c, id).to_string(),
                    None => hero_short_name(id).to_string(),
                })
                .collect();
            names.sort_unstable();
            const MAX_INLINE: usize = 3;
            if names.len() <= MAX_INLINE {
                names.join(", ")
            } else {
                let shown = names[..MAX_INLINE].join(", ");
                let more = names.len() - MAX_INLINE;
                tr!(DiagScopeAndMore, names = shown, more)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dme_core::catalog::{Effect, Entry, Hero, Slot, StyleEntry};

    use super::*;

    const AXE: &str = "npc_dota_hero_axe";
    const LINA: &str = "npc_dota_hero_lina";

    fn run(number: u32, mode: Option<Trial>, build: &str, picks: Vec<Pick>, scope: EffectsFor, guides: Option<bool>, worked: Option<bool>) -> Run {
        let mut selection = Loadout::from_picks(picks);
        selection.set_effects_for(scope);
        Run::for_test(number, mode, build, selection, guides, Some("1.4.0".into()), false, worked)
    }

    #[test]
    fn trial_no_heroes_frozen_scope_matches_original_picked_scope() {
        let source = Loadout::from_picks([Pick::hero(AXE, "weapon", "1"), Pick::world("trail", "ethereal_flame")]);
        let trial_sel = Trial::NoHeroes.selection(&source);
        assert!(same_effective_scope(&source, &trial_sel), "NoHeroes keeps the exact same recipients");
        let a = run(1, None, "7052", source.picks().to_vec(), source.effects_for().clone(), Some(false), Some(false));
        let b = run(2, Some(Trial::NoHeroes), "7052", trial_sel.picks().to_vec(), trial_sel.effects_for().clone(), Some(false), Some(true));
        let diff = diff_runs(&a, &b);
        assert_eq!(diff.only_in_crashed, [Pick::hero(AXE, "weapon", "1")]);
        assert!(diff.scope.is_none(), "no false scope diff when recipients stayed identical");
    }

    #[test]
    fn unused_scope_is_not_reported_when_no_hero_overlay_picks_exist() {
        let a = run(1, None, "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Every, Some(false), Some(false));
        let b = run(2, None, "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(false), Some(true));
        let diff = diff_runs(&a, &b);
        assert!(diff.is_same_setup());
    }

    #[test]
    fn same_build_comparison_ignores_other_builds_and_picks_closest_working_run() {
        let old_build_ok = run(1, None, "7051", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(false), Some(true));
        let normal_ok = run(2, Some(Trial::Normal), "7052", vec![], EffectsFor::Picked, Some(false), Some(true));
        let close_ok = run(3, None, "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(false), Some(true));
        let crashed = run(
            4,
            None,
            "7052",
            vec![Pick::hero(AXE, "weapon", "1"), Pick::world("ward", "9")],
            EffectsFor::Picked,
            Some(false),
            Some(false),
        );
        let runs = [&crashed, &close_ok, &normal_ok, &old_build_ok];
        let diag = diagnose(&runs, None).unwrap();
        let Outcome::Compared { worked, diff, normal_also_crashed } = diag.outcome else { panic!("expected Compared") };
        assert_eq!(worked.number, 3, "closer working run wins over Normal Dota");
        assert!(!normal_also_crashed);
        assert_eq!(diff.only_in_crashed, [Pick::world("ward", "9")]);
        assert_eq!(diag.next, NextStep::RetestSinglePick(Pick::world("ward", "9")));

        let no_same_build = [&crashed, &old_build_ok];
        let diag2 = diagnose(&no_same_build, None).unwrap();
        assert!(matches!(diag2.outcome, Outcome::NoWorkingRun { other_build_worked: true, normal_also_crashed: false }));
        assert_eq!(diag2.next, NextStep::RunTrial(Trial::Normal));
    }

    #[test]
    fn no_mods_same_selection_and_normal_also_crashed_are_handled_explicitly() {
        let normal_crash = run(1, Some(Trial::Normal), "7052", vec![], EffectsFor::Picked, Some(false), Some(false));
        let d_normal = diagnose(&[&normal_crash], None).unwrap();
        assert!(matches!(d_normal.outcome, Outcome::NoMods));
        assert_eq!(d_normal.next, NextStep::CheckFiles);

        let p = vec![Pick::hero(AXE, "weapon", "1")];
        let worked = run(2, None, "7052", p.clone(), EffectsFor::Picked, Some(false), Some(true));
        let crashed = run(3, None, "7052", p.clone(), EffectsFor::Picked, Some(false), Some(false));
        let d_same = diagnose(&[&crashed, &worked], None).unwrap();
        assert!(matches!(d_same.outcome, Outcome::SameSetup { normal_also_crashed: false, .. }));
        assert_eq!(d_same.next, NextStep::RunTrial(Trial::Normal));

        let d_both = diagnose(&[&crashed, &worked, &normal_crash], None).unwrap();
        assert!(matches!(d_both.outcome, Outcome::SameSetup { normal_also_crashed: true, .. }));
        assert_eq!(d_both.next, NextStep::CheckFiles);
    }

    #[test]
    fn next_step_progresses_through_untried_groups_and_isolates_guides_or_scope() {
        let normal_ok = run(1, Some(Trial::Normal), "7052", vec![], EffectsFor::Picked, Some(false), Some(true));
        let full_crash = run(
            2,
            None,
            "7052",
            vec![Pick::hero(AXE, "weapon", "1"), Pick::world("ward", "9")],
            EffectsFor::Picked,
            Some(true),
            Some(false),
        );
        let d1 = diagnose(&[&full_crash, &normal_ok], None).unwrap();
        assert_eq!(d1.next, NextStep::RunTrial(Trial::NoWorld));

        let no_world_crash = run(3, Some(Trial::NoWorld), "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(true), Some(false));
        let d2 = diagnose(&[&no_world_crash, &full_crash, &normal_ok], Some(2)).unwrap();
        assert_eq!(d2.next, NextStep::RunTrial(Trial::NoHeroes));

        let d3 = diagnose(&[&no_world_crash, &full_crash, &normal_ok], None).unwrap();
        assert_eq!(d3.next, NextStep::RunTrial(Trial::NoGuides));

        let base_ok = run(4, None, "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(false), Some(true));
        let guides_crash = run(5, None, "7052", vec![Pick::hero(AXE, "weapon", "1")], EffectsFor::Picked, Some(true), Some(false));
        let d_guides = diagnose(&[&guides_crash, &base_ok], None).unwrap();
        assert_eq!(d_guides.next, NextStep::RunTrial(Trial::NoGuides));

        let scope_ok = run(6, None, "7052", vec![Pick::world("trail", "ethereal_flame")], EffectsFor::These(vec![AXE.into()]), Some(false), Some(true));
        let scope_crash = run(7, None, "7052", vec![Pick::world("trail", "ethereal_flame")], EffectsFor::Every, Some(false), Some(false));
        let d_scope = diagnose(&[&scope_crash, &scope_ok], None).unwrap();
        assert_eq!(d_scope.next, NextStep::RevertScope);
    }

    #[test]
    fn pick_label_names_hero_slot_style_effect_and_baby_roshan_defaults_accurately() {
        let style = |index: u32, name: &str| StyleEntry { index, name: name.into(), picture: None, color: None };
        let entry = |id: &str, name: &str, styles: Vec<StyleEntry>| Entry {
            id: id.into(), name: name.into(), picture: None, styles, rarity: None, worn_in: None, persona: None, gaps: Vec::new(),
        };
        let fx_midas = Effect { id: 47, name: "Touch of Midas".into(), for_couriers: true, colorable: true, default_color: None };
        let fx_flame = Effect { id: 15, name: "Ethereal Flame".into(), for_couriers: true, colorable: true, default_color: Some([255, 120, 50]) };
        let weapon = Slot {
            id: "weapon".into(), name: "Weapon".into(), default: entry("0", "Def", vec![]),
            items: vec![entry("500", "Blood Chaser", vec![style(0, "Base"), style(1, "Crimson")])],
            effects: vec![fx_flame.clone()].into(), shared_with: Vec::new(),
        };
        let courier = Slot {
            id: "courier".into(), name: "Courier".into(), default: entry("0", "Def", vec![]),
            items: vec![entry("10096", "Golden Baby Roshan", vec![])],
            effects: vec![fx_midas].into(), shared_with: Vec::new(),
        };
        let axe = Hero { id: AXE.into(), name: "Axe".into(), aliases: vec![], attribute: None, picture: None, sets: vec![], slots: vec![weapon] };
        let lina = Hero { id: LINA.into(), name: "Lina".into(), aliases: vec![], attribute: None, picture: None, sets: vec![], slots: vec![] };
        let mut catalog = Catalog {
            heroes: vec![axe], plain_heroes: vec![lina], world: vec![courier],
            hero_effects: vec![fx_flame].into(), ..Catalog::default()
        };
        catalog.rebuild_indexes();

        let p1 = Pick::hero(AXE, "weapon", "500").styled(1).with_effect(Some(15));
        assert_eq!(pick_label(Some(&catalog), &p1), "Axe · Weapon: Blood Chaser (Crimson) + Ethereal Flame");

        let p_fx = Pick::hero(AXE, HERO_EFFECT_SLOT, "15").styled(3);
        assert_eq!(pick_label(Some(&catalog), &p_fx), "Axe · Special effect: Ethereal Flame (Midas Gold)");

        let rosh_on = Pick::world("courier", "10096");
        let rosh_off = Pick::world("courier", "10096").with_effect(Some(0));
        assert!(!same_effective_pick(&rosh_on, &rosh_off));
        assert_eq!(pick_label(Some(&catalog), &rosh_on), "World · Courier: Golden Baby Roshan + Touch of Midas");
        assert_eq!(pick_label(Some(&catalog), &rosh_off), "World · Courier: Golden Baby Roshan");
    }
}
