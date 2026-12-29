pub(super) mod compare;

use std::cmp::Reverse;
use std::path::Path;

use dme_core::apply::EffectsFor;
use dme_core::fsutil;
use dme_core::loadout::{Loadout, same_picks};
use serde::{Deserialize, Serialize};

const LIMIT: usize = 8;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Trial {
    Normal,
    NoWorld,
    NoHeroes,
    NoGuides,
}

impl Trial {
    pub(super) fn includes_guides(self) -> bool {
        matches!(self, Self::NoWorld | Self::NoHeroes)
    }

    pub(super) fn selection(self, source: &Loadout) -> Loadout {
        let mut kept = Loadout::from_picks(source.picks().iter().filter(|p| match self {
            Self::Normal => false,
            Self::NoWorld => p.hero.is_some(),
            Self::NoHeroes => p.hero.is_none(),
            Self::NoGuides => true,
        }).cloned());
        if self == Self::NoHeroes && source.effects_for() == &EffectsFor::Picked {
            let mut heroes = Vec::new();
            for hero in source.picks().iter().filter_map(|p| p.hero.as_ref()) {
                if !heroes.contains(hero) {
                    heroes.push(hero.clone());
                }
            }
            kept.set_effects_for(EffectsFor::These(heroes));
        } else {
            kept.set_effects_for(source.effects_for().clone());
        }
        kept
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Run {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Trial>,
    pub build: String,
    pub selection: Loadout,
    pub worked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guides: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub applied_only: bool,
    #[serde(default)]
    pub number: u32,
}

impl Run {
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn for_test(
        number: u32,
        mode: Option<Trial>,
        build: &str,
        selection: Loadout,
        guides: Option<bool>,
        app: Option<String>,
        applied_only: bool,
        worked: Option<bool>,
    ) -> Self {
        Self { mode, build: build.to_string(), selection, worked, guides, app, applied_only, number }
    }

    pub fn guides(&self) -> Option<bool> {
        self.guides.or_else(|| self.mode.filter(|mode| !mode.includes_guides()).map(|_| false))
    }

    pub fn is_normal(&self) -> bool {
        self.selection.is_empty() && self.guides() == Some(false)
    }

    pub fn on_the_build_of(&self, other: &Run) -> bool {
        !self.build.is_empty() && self.build == other.build
    }

    fn is_the_setup_of(&self, other: &Run) -> bool {
        self.build == other.build
            && self.app == other.app
            && self.guides() == other.guides()
            && compare::same_effective_scope(&self.selection, &other.selection)
            && same_picks(self.selection.picks(), other.selection.picks())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct History {
    pub recent: Vec<Loadout>,
    pub last_applied: Option<Loadout>,
    pub tests: Vec<Run>,
    #[serde(default)]
    pub plays: Vec<Run>,
    #[serde(skip)]
    saved: Loadout,
    #[serde(skip)]
    pending: Option<Run>,
    #[serde(skip)]
    unread: bool,
    #[serde(skip)]
    pub unavailable: bool,
}

impl History {
    pub fn open(folder: &Path, initial: &Loadout) -> Self {
        let mut history = fsutil::read_saved::<Self>(&folder.join("recent.json"))
            .map(Option::unwrap_or_default).unwrap_or_else(|_| Self { unread: true, unavailable: true, ..Self::default() });
        history.recent.truncate(LIMIT);
        history.tests.truncate(LIMIT);
        history.plays.truncate(LIMIT);
        let mut next = history.tests.iter().chain(&history.plays).map(|run| run.number).max().unwrap_or(0);
        for run in history.tests.iter_mut().rev().chain(history.plays.iter_mut().rev()) {
            if run.number == 0 {
                next = next.saturating_add(1);
                run.number = next;
            }
        }
        history.saved = initial.clone();
        history
    }

    pub fn persist(&mut self, folder: &Path) {
        if self.unread {
            return;
        }
        let result = serde_json::to_vec(self).ok().is_some_and(|bytes| {
            fsutil::write_atomic(&folder.join("recent.json"), &bytes).is_ok()
        });
        self.unavailable = !result;
    }

    pub fn changed(&mut self, folder: &Path, now: &Loadout) {
        if now == &self.saved {
            return;
        }
        let mut previous = std::mem::replace(&mut self.saved, now.clone());
        previous.bring_back();
        if !previous.is_empty() {
            self.recent.retain(|item| item != &previous);
            self.recent.insert(0, previous);
            self.recent.truncate(LIMIT);
            self.persist(folder);
        }
    }

    pub fn begin(&mut self, selection: Loadout, trial: Option<Trial>, build: String, guides: bool) {
        let mut used = Loadout::from_picks(selection.picks().iter().cloned());
        used.set_effects_for(selection.effects_for().clone());
        self.pending = Some(Run {
            mode: trial, build, selection: used, worked: None, guides: Some(guides),
            app: Some(super::VERSION.to_string()), applied_only: false, number: 0,
        });
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn success(&mut self, folder: &Path, started: bool) {
        let Some(mut run) = self.pending.take() else { return };
        run.number = self.next_number();
        run.applied_only = !started;
        if run.mode.is_some() {
            if let Some(at) = self.tests.iter().position(|old| old.mode == run.mode && old.worked.is_none() && old.is_the_setup_of(&run)) {
                run.applied_only &= self.tests.remove(at).applied_only;
            }
            add(&mut self.tests, run);
        } else {
            if !run.selection.is_empty() {
                self.last_applied = Some(run.selection.clone());
            }
            if let Some(at) = self.plays.iter().position(|old| old.worked.is_none() && old.is_the_setup_of(&run)) {
                run.applied_only &= self.plays.remove(at).applied_only;
            }
            add(&mut self.plays, run);
        }
        self.persist(folder);
    }

    pub fn found_in_the_game(&mut self, selection: Loadout, build: &str, guides: bool) {
        if self.last_applied.is_none() && self.tests.is_empty() && !selection.is_empty() {
            self.last_applied = Some(selection.clone());
        }
        let is_a_test = self.tests.first().is_some_and(|test| {
            (test.build.is_empty() || test.build == build)
                && test.guides().is_none_or(|g| g == guides)
                && compare::same_effective_scope(&test.selection, &selection)
                && same_picks(test.selection.picks(), selection.picks())
        });
        if self.plays.is_empty() && !is_a_test {
            let number = self.next_number();
            self.plays.push(Run { mode: None, build: build.to_string(), selection, worked: None, guides: Some(guides), app: None, applied_only: false, number });
        }
    }

    pub fn runs(&self) -> Vec<&Run> {
        let mut runs: Vec<&Run> = self.tests.iter().chain(&self.plays).collect();
        runs.sort_by_key(|run| Reverse(run.number));
        runs
    }

    pub fn rate(&mut self, folder: &Path, number: u32, worked: Option<bool>) {
        if let Some(run) = self.tests.iter_mut().chain(&mut self.plays).find(|run| run.number == number) {
            run.worked = worked;
            self.persist(folder);
        }
    }

    fn next_number(&self) -> u32 {
        self.tests.iter().chain(&self.plays).map(|run| run.number).max().unwrap_or(0).saturating_add(1)
    }
}

fn add(runs: &mut Vec<Run>, run: Run) {
    runs.insert(0, run);
    if runs.len() > LIMIT {
        let least = (1..runs.len()).max_by_key(|&at| {
            let same_build = runs[at].on_the_build_of(&runs[0]);
            let sole_anchor = same_build
                && runs[at].worked.is_some()
                && !runs.iter().enumerate().any(|(other, r)| other != at && r.on_the_build_of(&runs[0]) && r.worked == runs[at].worked);
            (!same_build, runs[at].worked.is_none(), !sole_anchor, at)
        });
        runs.remove(least.unwrap_or(LIMIT));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::apply::Pick;

    fn one(id: &str) -> Loadout {
        Loadout::from_picks([Pick::world("ward", id)])
    }

    #[test]
    fn testing_one_group_keeps_the_original_recipients_and_selection() {
        let a = Pick::hero("axe", "weapon", "1");
        let b = Pick::world("trail", "fire");
        let source = Loadout::from_picks([a.clone(), b.clone()]);
        let world = Trial::NoHeroes.selection(&source);
        assert_eq!(world.picks(), &[b]);
        assert!(world.effects_for().reaches("axe", world.picks()));
        assert!(!world.effects_for().reaches("lina", world.picks()));
        assert_eq!(Trial::NoWorld.selection(&source).picks(), &[a]);
        assert_eq!(Trial::NoGuides.selection(&source), source);
        assert!(Trial::Normal.selection(&source).is_empty());
        assert_eq!(source.len(), 2);
        assert!(!Trial::Normal.includes_guides() && !Trial::NoGuides.includes_guides());
    }

    #[test]
    fn only_successful_regular_installs_set_the_restore_point() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut h = History::open(root, &one("1"));
        h.begin(one("1"), None, "12".into(), false);
        h.success(root, true);
        h.begin(one("2"), None, "12".into(), false);
        h.cancel();
        h.success(root, true);
        h.begin(Loadout::default(), Some(Trial::Normal), "12".into(), false);
        h.success(root, true);
        let test_num = h.tests[0].number;
        h.rate(root, test_num, Some(true));
        let saved = History::open(root, &one("2"));
        assert_eq!(saved.last_applied, Some(one("1")));
        assert_eq!(saved.plays.len(), 1);
        assert!(!saved.plays[0].applied_only);
        assert_eq!(saved.tests[0].worked, Some(true));
    }

    #[test]
    fn legacy_v131_history_loads_and_preserves_older_compatibility() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let old_json = r#"{
  "recent": [{"picks": [{"slot": "ward", "item": "1"}]}],
  "last_applied": {"picks": [{"slot": "ward", "item": "2"}]},
  "tests": [
    {"mode": "NoWorld", "build": "7052", "selection": {"picks": [{"hero": "npc_dota_hero_axe", "slot": "weapon", "item": "5"}]}, "worked": false},
    {"mode": "Normal", "build": "7052", "selection": {"picks": []}, "worked": true}
  ]
}"#;
        std::fs::write(root.join("recent.json"), old_json).unwrap();
        let mut h = History::open(root, &Loadout::default());
        assert!(!h.unavailable);
        assert_eq!(h.tests.len(), 2);
        assert_eq!(h.tests[0].mode, Some(Trial::NoWorld));
        assert_eq!(h.tests[0].guides(), None, "NoWorld from 1.3.1 did not record guides");
        assert_eq!(h.tests[1].mode, Some(Trial::Normal));
        assert_eq!(h.tests[1].guides(), Some(false), "Normal never has guides");
        assert!(h.tests[0].number > h.tests[1].number && h.tests[1].number == 1);

        h.begin(one("3"), None, "7052".into(), true);
        h.success(root, true);
        let raw = std::fs::read_to_string(root.join("recent.json")).unwrap();
        #[derive(Deserialize)]
        struct LegacyTest { mode: Trial, build: String, worked: Option<bool> }
        #[derive(Deserialize)]
        struct LegacyFile { tests: Vec<LegacyTest> }
        let legacy: LegacyFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(legacy.tests.len(), 2);
        assert_eq!((legacy.tests[0].mode, legacy.tests[0].build.as_str(), legacy.tests[0].worked), (Trial::NoWorld, "7052", Some(false)));
    }

    #[test]
    fn applied_only_dedup_rating_toggle_and_found_in_game_handle_edge_cases() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut h = History::open(root, &one("1"));

        h.begin(one("1"), None, "7052".into(), false);
        h.success(root, false);
        assert_eq!(h.plays.len(), 1);
        assert!(h.plays[0].applied_only);
        h.begin(one("1"), None, "7052".into(), false);
        h.success(root, true);
        assert_eq!(h.plays.len(), 1, "unmarked identical setup is deduplicated");
        assert!(!h.plays[0].applied_only, "starting Dota clears applied_only");

        let num = h.plays[0].number;
        h.rate(root, num, Some(false));
        assert_eq!(History::open(root, &one("1")).plays[0].worked, Some(false));
        h.rate(root, num, None);
        assert_eq!(History::open(root, &one("1")).plays[0].worked, None);

        let mut h2 = History::open(tmp.path().join("sub").as_path(), &one("9"));
        h2.tests.push(Run::for_test(1, Some(Trial::NoGuides), "7052", one("9"), Some(false), None, false, Some(true)));
        h2.found_in_the_game(one("9"), "7052", true);
        assert_eq!(h2.plays.len(), 1, "regular install with guides is not mistaken for a NoGuides trial");
    }

    #[test]
    fn eviction_protects_sole_working_anchor_on_same_build() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut h = History::open(root, &Loadout::default());
        h.begin(one("1"), None, "7052".into(), false);
        h.success(root, true);
        let anchor = h.plays[0].number;
        h.rate(root, anchor, Some(true));
        for i in 2..=(LIMIT + 3) {
            h.begin(one(&i.to_string()), None, "7052".into(), false);
            h.success(root, true);
            let n = h.plays[0].number;
            h.rate(root, n, Some(false));
        }
        assert_eq!(h.plays.len(), LIMIT);
        assert!(h.plays.iter().any(|r| r.number == anchor && r.worked == Some(true)), "sole working run kept");
    }

    #[test]
    fn previous_picks_survive_updates_and_bad_history_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut away = one("1");
        away.put_away();
        let mut h = History::open(root, &away);
        h.changed(root, &Loadout::default());
        assert_eq!(h.recent, [one("1")]);
        for id in 1..20 {
            h.changed(root, &one(&id.to_string()));
        }
        let saved = History::open(root, &one("19"));
        assert_eq!(saved.recent.len(), LIMIT);
        assert_eq!(saved.recent[0], one("18"));
        let path = root.join("recent.json");
        std::fs::write(&path, b"broken").unwrap();
        let mut bad = History::open(root, &one("2"));
        assert!(bad.unavailable);
        bad.changed(root, &one("3"));
        bad.changed(root, &one("4"));
        assert!(bad.unavailable);
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }

    #[test]
    fn what_could_not_be_saved_is_saved_with_the_next_change() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("data");
        let mut h = History::open(&root, &one("1"));
        h.changed(&root, &one("2"));
        assert!(h.unavailable);
        std::fs::create_dir(&root).unwrap();
        h.changed(&root, &one("3"));
        assert!(!h.unavailable);
        assert_eq!(History::open(&root, &one("3")).recent, [one("2"), one("1")]);
    }
}
