use std::path::Path;
use std::sync::Arc;

use dme_core::apply::Pick;
use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::Catalog;
use dme_core::draft::{Rank, Role};
use dme_core::loadout::Loadout;
use dme_core::share;
use dme_core::shop_builds::ShopBuilds;
use eframe::egui;

use super::{App, Banner, PRESETS_FILE, SETTINGS_FILE};
use crate::status::{Busy, Tone};
use crate::support;
use crate::views;
use crate::worker::{Job, ShopBuildsInput};

impl App {
    pub(super) fn play(&mut self, launch_game: bool) {
        self.prepare_game(launch_game, false, None);
    }

    pub(super) fn prepare_game(&mut self, launch_game: bool, force: bool, trial: Option<super::history::Trial>) {
        if self.shop_builds_loading() || self.busy.is_some() {
            return;
        }
        let (shop_builds, shop_input) = play_shop_plan(
            self.settings.shop_builds && trial.is_none_or(|mode| mode.includes_guides()),
            self.current_shop_builds().cloned(),
            self.builds.get(),
            self.texts.as_ref(),
            self.settings.draft_rank,
            self.settings.draft_role,
        );
        let Some(worker) = &self.worker else { return };
        self.busy = Some(Busy::Playing);
        self.banner = None;
        let selected = trial.map_or_else(|| self.loadout.clone(), |mode| mode.selection(&self.loadout));
        let picks = selected.picks().to_vec();
        let effects_for = selected.effects_for().clone();
        self.history.begin(selected, trial, self.game.as_ref().map(|g| g.build.clone()).unwrap_or_default());
        let start = launch_game && !self.options.no_start;
        let launch = self.settings.launch_options();
        worker.send(Job::Play { picks, effects_for, start, force, launch, shop_builds, shop_input });
    }

    pub(super) fn back_to_normal(&mut self) {
        let Some(worker) = &self.worker else { return };
        self.busy = Some(Busy::Restoring);
        self.banner = None;
        worker.send(Job::Restore);
    }

    fn dota_root(&self) -> &Path {
        self.engine.as_ref().map_or(Path::new(""), |engine| engine.dota.root())
    }

    pub(super) fn bring_back(&mut self) {
        self.banner = None;
        self.loadout.bring_back();
        self.saved = self.loadout.clone();
        self.save_picks();
    }

    pub(super) fn open_folder(&self, path: &Path) -> bool {
        if path == self.data_dir {
            let _ = dme_core::fsutil::create_dir_all(path);
        }
        match self.options.screenshot {
            Some(_) => std::fs::write(self.data_dir.join("opened.txt"), path.display().to_string()).is_ok(),
            None => support::open_folder(path),
        }
    }

    pub(super) fn rebuild_cache(&mut self) {
        if self.pending_load || self.busy.is_some() || self.worker.is_none() {
            return;
        }
        dme_core::catalog::clear_cache(&self.data_dir);
        (self.texts, self.texts_coming) = (None, None);
        self.clear_shop_builds_cache();
        self.banner = None;
        self.send_load_fresh();
        self.cache_rebuild_gen = Some(self.load_gen);
    }

    pub(super) fn reset_settings(&mut self, ctx: &egui::Context) {
        let had_shop_builds = self.settings.shop_builds;
        let auto_mend_was_off = !self.settings.auto_mend;
        self.settings.reset_to_defaults();
        if had_shop_builds {
            self.clear_shop_builds_cache();
        }
        self.banner = Some(Banner::new(Tone::Good, tr!(SettingsReset)));
        self.save_settings();
        if auto_mend_was_off && self.settings.auto_mend {
            self.mend_after_an_update();
        }
        ctx.request_repaint();
    }

    pub(super) fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(&self.data_dir.join(SETTINGS_FILE)) {
            let error = crate::lang::words::error(&error, self.dota_root());
            self.banner = Some(Banner::new(Tone::Warn, tr!(SettingsNotSaved, error)));
        }
    }

    pub(super) fn save_picks(&mut self) -> bool {
        self.loadout_rev = self.loadout_rev.wrapping_add(1);
        let Some(engine) = &self.engine else { return false };
        let dota = engine.dota.root().to_path_buf();
        match self.loadout.save(&engine.loadout_file()) {
            Ok(()) => {
                self.history.changed(&self.data_dir, &self.loadout);
                true
            }
            Err(error) => {
                let error = crate::lang::words::error(&error, &dota);
                self.banner = Some(Banner::new(Tone::Warn, tr!(PicksNotSaved, error)));
                false
            }
        }
    }

    fn save_presets(&mut self) {
        if let Err(error) = self.presets.save(&self.data_dir.join(PRESETS_FILE)) {
            let error = crate::lang::words::error(&error, self.dota_root());
            self.banner = Some(Banner::new(Tone::Warn, tr!(PresetsNotSaved, error)));
        }
    }

    pub(super) fn save_preset(&mut self) {
        let Some(name) = self.presets.keep(&self.preset_name, self.loadout.picks()) else { return };
        self.preset_name.clear();
        self.banner = Some(Banner::new(Tone::Good, tr!(PresetSaved, name)));
        self.save_presets();
    }

    pub(super) fn use_preset(&mut self, catalog: &Catalog, place: usize) {
        let Some(preset) = self.presets.get(place).cloned() else { return };
        let before = self.loadout.clone();
        let mut picked = Loadout::default();
        picked.set_effects_for(before.effects_for().clone());
        let mut gone = 0usize;
        for pick in &preset.picks {
            let Some(settled) = catalog.settled(pick) else {
                gone += 1;
                continue;
            };
            apply_pick(&mut picked, catalog, settled);
        }
        if !preset.picks.is_empty() && picked.is_empty() {
            self.banner = Some(Banner::new(Tone::Warn, tr!(PresetNothingInGame, name = preset.name)));
            return;
        }
        let text = match gone {
            0 => tr!(PresetPicked, name = preset.name),
            1 => tr!(PresetPickedWithoutOne, name = preset.name),
            many => tr!(PresetPickedWithout, name = preset.name, count = many),
        };
        self.loadout = picked;
        self.saved = self.loadout.clone();
        if self.save_picks() {
            self.banner = Some(Banner::with_undo(text, before));
        }
    }

    pub(super) fn share(&mut self, ctx: &egui::Context, name: Option<&str>, picks: &[Pick], said: String) {
        self.copy(ctx, &share::code(name, picks));
        self.banner = Some(Banner::new(Tone::Good, said));
    }

    pub(super) fn take_in(&mut self, catalog: &Catalog, picks: &[Pick], left_out: usize) {
        let before = self.loadout.clone();
        for pick in picks {
            apply_pick(&mut self.loadout, catalog, pick.clone());
        }
        self.saved = self.loadout.clone();
        let text = taken_in_words(picks.len(), left_out, before.kept_away().len());
        if self.save_picks() {
            self.banner = Some(Banner::with_undo(text, before));
        }
    }

    pub(super) fn keep_code(&mut self, name: &str, picks: &[Pick]) {
        let Some(name) = self.presets.keep(name, picks) else { return };
        self.banner = Some(Banner::new(Tone::Good, tr!(CodeKept, name)));
        self.save_presets();
    }

    pub(super) fn forget_preset(&mut self, place: usize) {
        if let Some(preset) = self.presets.forget(place) {
            self.banner = Some(Banner::new(Tone::Plain, tr!(PresetForgotten, name = preset.name)));
            self.save_presets();
        }
    }

    pub(super) fn picks_were_changed(&mut self) {
        let removed = taken_off(&self.saved, &self.loadout);
        let before = std::mem::replace(&mut self.saved, self.loadout.clone());
        if !self.save_picks() {
            return;
        }
        let dropped = if self.loadout.is_put_away() { 0 } else { before.kept_away().len() };
        match removed {
            Some(count) if count > 1 => {
                self.banner = Some(Banner::with_undo(tr!(PicksTakenOff, count), before));
            }
            _ if dropped > 0 => {
                let text = match dropped {
                    1 => tr!(StartedOverOne).to_string(),
                    many => tr!(StartedOver, count = many),
                };
                self.banner = Some(Banner::with_undo(text, before));
            }
            _ if self.banner.as_ref().is_some_and(|banner| banner.undo.is_some()) => self.banner = None,
            _ => {}
        }
    }
}

fn play_shop_plan(
    enabled: bool,
    cached: Option<Arc<ShopBuilds>>,
    builds: Option<&Arc<Builds>>,
    texts: Option<&Arc<GameTexts>>,
    rank: Rank,
    role: Option<Role>,
) -> (Option<Arc<ShopBuilds>>, Option<ShopBuildsInput>) {
    if !enabled {
        return (None, None);
    }
    if cached.is_some() {
        return (cached, None);
    }
    let input = builds.zip(texts).map(|(builds, texts)| ShopBuildsInput {
        builds: Arc::clone(builds),
        texts: Arc::clone(texts),
        rank,
        role,
    });
    (None, input)
}

pub(super) fn apply_pick(loadout: &mut Loadout, catalog: &Catalog, pick: Pick) {
    if let Some(slot) = catalog.slot(pick.hero.as_deref(), &pick.slot) {
        views::loadout::make_way(loadout, slot);
    }
    if let Some(hero_id) = pick.hero.as_deref()
        && let Some(hero) = catalog.hero(hero_id)
    {
        views::loadout::equip_persona_for(loadout, hero_id, &pick.slot, &hero.slots);
    }
    loadout.set(pick);
}

fn taken_in_words(picked: usize, left_out: usize, were_away: usize) -> String {
    let picked = match picked {
        1 => tr!(TakenOne).to_string(),
        many => tr!(TakenMany, count = many),
    };
    let rest = match were_away {
        0 => tr!(TakenOthersStay),
        1 => tr!(TakenAwayOneGone),
        _ => tr!(TakenAwayGone),
    };
    match left_out {
        0 => tr!(TakenAll, picked, rest),
        1 => tr!(TakenWithoutOne, picked, rest),
        gone => tr!(TakenWithout, picked, count = gone, rest),
    }
}

fn taken_off(before: &Loadout, after: &Loadout) -> Option<usize> {
    let kept = |pick: &Pick| before.get(pick.hero.as_deref(), &pick.slot) == Some(pick);
    after.picks().iter().all(kept).then(|| before.len() - after.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXE: &str = "npc_dota_hero_axe";

    #[test]
    fn taking_picks_off_is_told_from_changing_them() {
        let before = Loadout::from_picks([Pick::hero(AXE, "weapon", "1"), Pick::hero(AXE, "head", "2"), Pick::world("courier", "3")]);
        assert_eq!(taken_off(&before, &before), Some(0));
        assert_eq!(taken_off(&before, &Loadout::default()), Some(3), "cleared");

        let mut fewer = before.clone();
        fewer.clear_owner(Some(AXE));
        assert_eq!(taken_off(&before, &fewer), Some(2), "one hero reset");

        let mut other_set = before.clone();
        other_set.clear(Some(AXE), "head");
        other_set.set(Pick::hero(AXE, "weapon", "9"));
        assert_eq!(taken_off(&before, &other_set), None);
        let mut restyled = before.clone();
        restyled.set(Pick::hero(AXE, "weapon", "1").styled(1));
        assert_eq!(taken_off(&before, &restyled), None);

        assert_eq!(taken_off(&Loadout::default(), &before), None, "picks were added");
    }

    #[test]
    fn what_became_of_the_other_picks_is_said_once_a_codes_picks_are_picked() {
        assert_eq!(taken_in_words(1, 0, 0), "The code's pick is picked. Your other picks stay as they were.");
        assert_eq!(taken_in_words(3, 0, 0), "The code's 3 picks are picked. Your other picks stay as they were.");
        assert_eq!(taken_in_words(3, 1, 0), "The code's 3 picks are picked, without one item that your game does not have. Your other picks stay as they were.");
        assert_eq!(taken_in_words(3, 2, 5), "The code's 3 picks are picked, without 2 items that your game does not have. The picks you had put away are gone.");
        assert_eq!(taken_in_words(1, 0, 1), "The code's pick is picked. The pick you had put away is gone.");
    }

    #[test]
    fn play_offloads_uncached_shop_builds_generation_to_worker_input() {
        let builds = Arc::new(Builds::parse(br#"{"format":2,"made":1,"patch":"7.42","items":[],"skills":[],"heroes":{}}"#).unwrap());
        let texts = Arc::new(GameTexts::default());
        let ready = Arc::new(ShopBuilds { tag: "v1:1:7.42:3:9".to_string(), files: vec![] });

        let (sb, input) = play_shop_plan(false, Some(ready.clone()), Some(&builds), Some(&texts), Rank::Legend, None);
        assert!(sb.is_none() && input.is_none());

        let (sb, input) = play_shop_plan(true, Some(ready.clone()), Some(&builds), Some(&texts), Rank::Legend, None);
        assert!(Arc::ptr_eq(&sb.unwrap(), &ready));
        assert!(input.is_none());

        let (sb, input) = play_shop_plan(true, None, Some(&builds), Some(&texts), Rank::Immortal, Some(Role::Mid));
        assert!(sb.is_none());
        let input = input.expect("worker input provided for background generation");
        assert_eq!((input.rank, input.role), (Rank::Immortal, Some(Role::Mid)));

        let (sb, input) = play_shop_plan(true, None, Some(&builds), None, Rank::Legend, None);
        assert!(sb.is_none() && input.is_none());
    }
}
