use std::path::Path;

use dme_core::apply::EffectsFor;
use dme_core::fsutil;
use dme_core::loadout::Loadout;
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

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct TestRun {
    pub mode: Trial,
    pub build: String,
    pub selection: Loadout,
    pub worked: Option<bool>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct History {
    pub recent: Vec<Loadout>,
    pub last_applied: Option<Loadout>,
    pub tests: Vec<TestRun>,
    #[serde(skip)]
    saved: Loadout,
    #[serde(skip)]
    pending: Option<(Loadout, Option<Trial>, String)>,
    #[serde(skip)]
    pub unavailable: bool,
}

impl History {
    pub fn open(folder: &Path, initial: &Loadout) -> Self {
        let mut history = fsutil::read_saved::<Self>(&folder.join("recent.json"))
            .map(Option::unwrap_or_default).unwrap_or_else(|_| Self { unavailable: true, ..Self::default() });
        history.recent.truncate(LIMIT);
        history.tests.truncate(LIMIT);
        history.saved = initial.clone();
        history
    }

    pub fn persist(&mut self, folder: &Path) {
        if self.unavailable {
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

    pub fn begin(&mut self, selection: Loadout, trial: Option<Trial>, build: String) {
        self.pending = Some((selection, trial, build));
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn success(&mut self, folder: &Path) {
        let Some((selection, trial, build)) = self.pending.take() else { return };
        if let Some(mode) = trial {
            self.tests.insert(0, TestRun { mode, build, selection, worked: None });
            self.tests.truncate(LIMIT);
        } else if !selection.is_empty() && self.last_applied.as_ref() != Some(&selection) {
            self.last_applied = Some(selection);
        } else {
            return;
        }
        self.persist(folder);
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
        h.begin(one("1"), None, "12".into());
        h.success(root);
        h.begin(one("2"), None, "12".into());
        h.cancel();
        h.success(root);
        h.begin(Loadout::default(), Some(Trial::Normal), "12".into());
        h.success(root);
        h.tests[0].worked = Some(true);
        h.persist(root);
        let saved = History::open(root, &one("2"));
        assert_eq!(saved.last_applied, Some(one("1")));
        assert_eq!(saved.tests[0].worked, Some(true));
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
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }
}
