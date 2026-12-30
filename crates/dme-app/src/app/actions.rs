use std::path::Path;
use std::sync::Arc;

use dme_core::apply::{EffectsFor, Pick};
use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::Catalog;
use dme_core::draft::{Rank, Role};
use dme_core::loadout::Loadout;
use dme_core::share;
use dme_core::shop_builds::ShopBuilds;
use eframe::egui;

use super::{App, Banner, PRESETS_FILE, SETTINGS_FILE};
use crate::presets::{ItemPreset, Presets, place_of, settled_scope};
use crate::status::{Busy, Tone};
use crate::support;
use crate::views;
use crate::worker::{Job, ShopBuildsInput};

impl App {
    pub(super) fn play(&mut self, launch_game: bool) {
        if self.should_review_before_play() {
            self.open_compatibility(Some(launch_game));
            return;
        }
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
        let guides = shop_builds.is_some() || shop_input.is_some();
        self.history.begin(selected, trial, self.game.as_ref().map(|g| g.build.clone()).unwrap_or_default(), guides);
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
        self.saved = self.loadout.clone();
        self.loadout_rev = self.loadout_rev.wrapping_add(1);
        let Some(engine) = &self.engine else { return false };
        match self.loadout.save(&engine.loadout_file()) {
            Ok(()) => {
                self.history.changed(&self.data_dir, &self.loadout);
                true
            }
            Err(error) => {
                let error = crate::lang::words::error(&error, self.dota_root());
                self.banner = Some(Banner::new(Tone::Warn, tr!(PicksNotSaved, error)));
                false
            }
        }
    }

    fn change_presets<T>(&mut self, change: impl FnOnce(&mut Presets) -> Option<T>) -> Option<T> {
        let mut presets = self.presets.clone();
        let done = change(&mut presets)?;
        if let Err(error) = presets.save(&self.data_dir.join(PRESETS_FILE)) {
            let error = crate::lang::words::error(&error, self.dota_root());
            self.banner = Some(Banner::new(Tone::Warn, tr!(PresetsNotSaved, error)));
            return None;
        }
        self.presets = presets;
        Some(done)
    }

    pub(super) fn save_preset(&mut self, place: Option<usize>) {
        let name = match place {
            Some(place) => self.presets.all().get(place).map(|preset| preset.name.clone()),
            None => Some(self.preset_bar.name.clone()),
        };
        let (Some(name), now) = (name, self.loadout.clone()) else { return };
        let Some(name) = self.change_presets(|presets| presets.keep(&name, now.picks(), Some(now.effects_for()))) else { return };
        if place.is_none() || place_of(self.presets.all(), &self.preset_bar.name) == place {
            self.preset_bar.name.clear();
        }
        self.preset_bar.asked = None;
        self.banner = Some(Banner::new(Tone::Good, tr!(PresetSaved, name)));
    }

    pub(super) fn rename_preset(&mut self, place: usize, name: &str) {
        if self.change_presets(|presets| presets.rename(place, name).then_some(())).is_some() {
            self.preset_bar.asked = None;
        }
    }

    pub(super) fn use_preset(&mut self, catalog: &Catalog, place: usize) {
        let Some(preset) = self.presets.all().get(place).cloned() else { return };
        let effects_for = preset.effects_for.as_ref().map_or_else(|| self.loadout.effects_for().clone(), |scope| settled_scope(catalog, scope).0);
        let (picked, gone) = settled_picks(catalog, &preset.picks, &effects_for);
        if picked.is_empty() {
            self.banner = Some(Banner::new(Tone::Warn, tr!(PresetNothingInGame, name = preset.name)));
            return;
        }
        let text = match gone {
            0 => tr!(PresetPicked, name = preset.name),
            1 => tr!(PresetPickedWithoutOne, name = preset.name),
            many => tr!(PresetPickedWithout, name = preset.name, count = many),
        };
        self.apply_preset(picked, text);
    }

    pub(super) fn use_item_preset(&mut self, catalog: &Catalog, preset: ItemPreset) {
        let (picked, heroes) = preset.pick(catalog, &self.loadout);
        if heroes == 0 {
            self.banner = Some(Banner::new(Tone::Warn, tr!(NoUsableSets)));
        } else if picked == self.loadout {
            if !self.banner.as_ref().is_some_and(|b| b.undo.is_some()) {
                self.banner = Some(Banner::new(Tone::Plain, tr!(SameSets)));
            }
        } else {
            self.apply_preset(picked, tr!(SetsPicked, name = preset.name(), count = heroes));
        }
    }

    fn apply_preset(&mut self, picked: Loadout, text: String) {
        let before = std::mem::replace(&mut self.loadout, picked);
        let saved_before = std::mem::take(&mut self.saved);
        if self.save_picks() {
            self.preset_bar.close();
            self.banner = Some(Banner::with_undo(text, before));
        } else {
            (self.loadout, self.saved) = (before, saved_before);
        }
    }

    pub(super) fn share(&mut self, ctx: &egui::Context, name: Option<&str>, picks: &[Pick], said: String) {
        self.copy(ctx, &share::code(name, picks));
        self.banner = Some(Banner::new(Tone::Good, said));
    }

    pub(super) fn take_in(&mut self, catalog: &Catalog, picks: &[Pick], left_out: usize) -> bool {
        let (before, saved_before) = (self.loadout.clone(), self.saved.clone());
        take_picks(&mut self.loadout, catalog, picks);
        let text = taken_in_words(picks.len(), left_out, before.kept_away().len());
        if self.save_picks() {
            self.banner = Some(Banner::with_undo(text, before));
            true
        } else {
            (self.loadout, self.saved) = (before, saved_before);
            false
        }
    }

    pub(super) fn keep_code(&mut self, name: &str, picks: &[Pick]) -> bool {
        let Some(name) = self.change_presets(|presets| presets.keep(&presets.free_name(name), picks, None)) else { return false };
        self.banner = Some(Banner::new(Tone::Good, tr!(CodeKept, name)));
        true
    }

    pub(super) fn forget_preset(&mut self, place: usize) {
        if let Some(preset) = self.change_presets(|presets| presets.forget(place)) {
            self.preset_bar.close();
            self.banner = Some(Banner::new(Tone::Plain, tr!(PresetForgotten, name = preset.name)));
        }
    }

    pub(super) fn picks_were_changed(&mut self) {
        let removed = taken_off(&self.saved, &self.loadout);
        let before = std::mem::take(&mut self.saved);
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

pub(crate) fn settled_picks(catalog: &Catalog, picks: &[Pick], effects_for: &EffectsFor) -> (Loadout, usize) {
    let mut settled = Loadout::default();
    settled.set_effects_for(effects_for.clone());
    let mut gone = 0;
    for pick in picks {
        match catalog.settled(pick) {
            Some(pick) => apply_pick(&mut settled, catalog, pick),
            None => gone += 1,
        }
    }
    (settled, gone)
}

fn apply_pick(loadout: &mut Loadout, catalog: &Catalog, pick: Pick) {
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

fn take_picks(loadout: &mut Loadout, catalog: &Catalog, picks: &[Pick]) {
    for pick in picks {
        views::loadout::clear_other_personas(loadout, pick, catalog.slots(pick.hero.as_deref()));
    }
    for pick in picks {
        apply_pick(loadout, catalog, pick.clone());
    }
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
    fn a_code_of_another_persona_leaves_no_pieces_of_the_one_before_and_stored_picks_stay_whole() {
        use dme_core::catalog::{Entry, Hero, Slot};
        let entry = |id: &str, persona: Option<u32>| Entry { id: id.to_string(), name: id.to_string(), picture: None, styles: Vec::new(), rarity: None, worn_in: None, persona, gaps: Vec::new() };
        let slot = |id: &str, items: Vec<Entry>| Slot { id: id.to_string(), name: id.to_string(), default: entry("0", None), items, effects: Default::default(), shared_with: Vec::new() };
        let slots = vec![
            slot("persona_selector", vec![entry("acolyte", Some(2)), entry("zealot", Some(1))]),
            slot("weapon_persona_1", vec![entry("zeal axe", None)]),
            slot("head_persona_1", vec![entry("zeal hood", None)]),
            slot("weapon_persona_2", vec![entry("meek axe", None)]),
        ];
        let axe = Hero { id: AXE.to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots };
        let mut catalog = Catalog { heroes: vec![axe], ..Catalog::default() };
        catalog.rebuild_indexes();
        let take = |loadout: &mut Loadout, picks: &[Pick]| take_picks(loadout, &catalog, picks);

        let zealot = [Pick::hero(AXE, "persona_selector", "zealot").styled(1), Pick::hero(AXE, "weapon_persona_1", "zeal axe").styled(2), Pick::hero(AXE, "head_persona_1", "zeal hood")];
        let acolyte = [Pick::hero(AXE, "persona_selector", "acolyte").styled(1), Pick::hero(AXE, "weapon_persona_2", "meek axe")];
        let mut first = Loadout::default();
        take(&mut first, &zealot);
        assert_eq!(first.picks(), zealot, "with its styles");
        let same = dme_core::loadout::same_picks;
        for code in [[0, 1], [1, 0]].map(|order| order.map(|place| acolyte[place].clone())) {
            let mut loadout = first.clone();
            take(&mut loadout, &code);
            assert!(same(loadout.picks(), &acolyte), "{:?}", loadout.picks());
        }
        for (code, wanted) in [(&acolyte[..1], &acolyte[..1]), (&acolyte[1..], &[Pick::hero(AXE, "persona_selector", "acolyte"), acolyte[1].clone()][..])] {
            let mut loadout = first.clone();
            take(&mut loadout, code);
            assert!(same(loadout.picks(), wanted), "{:?}", loadout.picks());
        }
        let mixed = [zealot[0].clone(), zealot[1].clone(), zealot[2].clone(), acolyte[1].clone()];
        let mut by_code = Loadout::default();
        take(&mut by_code, &mixed);
        assert_eq!(by_code.picks(), mixed);
        let mut by_preset = Loadout::default();
        mixed.iter().for_each(|pick| apply_pick(&mut by_preset, &catalog, pick.clone()));
        assert_eq!(by_preset.picks(), mixed);
        let mut from_the_last_run = Loadout::from_picks(mixed.clone());
        from_the_last_run.settle(|pick| catalog.settled(pick).map(|settled| settled.styled(pick.style)));
        assert_eq!(from_the_last_run.picks(), mixed);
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

    fn preset_test_catalog() -> Catalog {
        use dme_core::catalog::{Effect, Entry, Hero, Slot, StyleEntry};
        let styled = |id: &str, styles: u32| Entry {
            id: id.to_string(),
            name: id.to_string(),
            picture: None,
            styles: (0..styles).map(|index| StyleEntry { index, name: format!("s{index}"), picture: None, color: None }).collect(),
            rarity: None,
            worn_in: None,
            persona: None,
            gaps: Vec::new(),
        };
        let slot = |id: &str, items: Vec<Entry>, effects: Vec<Effect>| Slot {
            id: id.to_string(),
            name: id.to_string(),
            default: styled("0", 0),
            items,
            effects: effects.into(),
            shared_with: Vec::new(),
        };
        let fx = |id: u32, name: &str, colorable: bool| Effect { id, name: name.to_string(), for_couriers: true, colorable, default_color: None };
        let axe = Hero {
            id: AXE.to_string(),
            name: "Axe".to_string(),
            aliases: Vec::new(),
            attribute: None,
            picture: None,
            sets: Vec::new(),
            slots: vec![slot("weapon", vec![styled("9040", 3), styled("9041", 1)], Vec::new())],
        };
        let kez = Hero { id: "npc_dota_hero_kez".to_string(), name: "Kez".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let mut catalog = Catalog {
            heroes: vec![axe],
            plain_heroes: vec![kez],
            world: vec![
                slot("courier", vec![styled("10003", 2), styled("10096", 1)], vec![fx(15, "Ethereal Flame", true)]),
                slot(dme_core::trails::SLOT, vec![styled("ethereal_flame", 17)], Vec::new()),
                slot("emblem", vec![styled("12996", 1)], Vec::new()),
            ],
            hero_effects: vec![fx(15, "Ethereal Flame", true)].into(),
            ..Catalog::default()
        };
        catalog.rebuild_indexes();
        catalog
    }

    #[test]
    fn item_presets_save_once_keep_named_presets_and_leave_undo_on_a_second_click() {
        use dme_core::catalog::{Rarity, Set};
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::chrome::headless::app(&egui::Context::default(), dir.path(), Default::default());
        let mut catalog = preset_test_catalog();
        catalog.rarities.push(Rarity { id: "arcana".into(), name: "Arcana".into(), color: [0; 3] });
        catalog.heroes[0].sets.push(Set {
            key: "set".into(), name: "Axe".into(), picture: None, pieces: vec![Pick::hero(AXE, "weapon", "9040")], rarity: Some(0),
        });
        let before = Loadout::from_picks([Pick::hero(AXE, "weapon", "9041"), Pick::world("courier", "10003")]);
        app.loadout = before.clone();
        assert!(app.save_picks());
        app.preset_bar.name = ItemPreset::HighRarity.name().into();
        app.save_preset(None);
        let presets = app.presets.clone();
        let rev = app.loadout_rev;
        let path = app.engine.as_ref().unwrap().loadout_file();
        app.use_item_preset(&catalog, ItemPreset::HighRarity);
        app.use_item_preset(&catalog, ItemPreset::HighRarity);
        assert_eq!(app.loadout_rev, rev + 1);
        assert_eq!(app.loadout.get(Some(AXE), "weapon").unwrap().item, "9040");
        assert_eq!(app.loadout.get(None, "courier"), before.get(None, "courier"));
        assert_eq!(Loadout::load(&path).unwrap(), app.loadout);
        assert_eq!(app.banner.take().unwrap().undo, Some(before.clone()));
        assert_eq!(app.presets, presets);
        assert_eq!(Presets::load(&app.data_dir.join(PRESETS_FILE)).unwrap(), presets);

        app.loadout = before.clone();
        assert!(app.save_picks());
        std::fs::write(&path, b"{broken").unwrap();
        app.use_item_preset(&catalog, ItemPreset::SurpriseMe);
        assert_eq!(app.loadout, before);
        assert_eq!(app.saved, before);
        assert_eq!(app.banner.unwrap().tone, Tone::Warn);
        assert_eq!(std::fs::read(path).unwrap(), b"{broken");
    }

    #[test]
    fn preset_save_use_undo_legacy_scope_share_and_failed_saves_behave_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let catalog = preset_test_catalog();
        let mut app = crate::app::chrome::headless::app(&ctx, dir.path(), crate::settings::Settings::default());

        let full_picks = [
            Pick::hero(AXE, "weapon", "9040").styled(2),
            Pick::hero(AXE, dme_core::apply::HERO_EFFECT_SLOT, "15").styled(3),
            Pick::world("courier", "10003").styled(1).with_effect(Some(15)),
            Pick::world(dme_core::trails::SLOT, "ethereal_flame").styled(13),
        ];
        app.loadout = Loadout::from_picks(full_picks.clone());
        app.loadout.set_effects_for(EffectsFor::These(vec![AXE.to_string(), "npc_dota_hero_kez".to_string()]));
        app.preset_bar.name = "  Ranked   Full ".to_string();
        app.save_preset(None);
        assert!(app.preset_bar.name.is_empty());
        assert_eq!(app.presets.all().len(), 1);
        assert_eq!(app.presets.all()[0].name, "Ranked Full");
        assert_eq!(app.presets.all()[0].effects_for, Some(EffectsFor::These(vec![AXE.to_string(), "npc_dota_hero_kez".to_string()])));

        let reloaded = Presets::load(&app.data_dir.join(PRESETS_FILE)).unwrap();
        assert_eq!(reloaded, app.presets);

        let code = share::code(Some(&app.presets.all()[0].name), &app.presets.all()[0].picks);
        let shared = share::read(&code).unwrap();
        assert_eq!(shared.picks, full_picks);
        assert!(app.keep_code(shared.name.as_deref().unwrap(), &shared.picks));
        assert_eq!(app.presets.all().len(), 2);
        assert_eq!(app.presets.all()[1].name, "Ranked Full 2");
        assert_eq!(app.presets.all()[1].effects_for, None);

        app.loadout = Loadout::from_picks([Pick::hero(AXE, "weapon", "9041")]);
        app.loadout.set_effects_for(EffectsFor::Every);
        app.loadout.put_away();
        let before_away = app.loadout.clone();
        app.use_preset(&catalog, 1);
        assert!(!app.loadout.is_put_away());
        assert_eq!(app.loadout.effects_for(), &EffectsFor::Every, "missing scope keeps current recipients");
        assert_eq!(app.loadout.picks(), full_picks);
        let undo = app.banner.take().and_then(|banner| banner.undo).expect("undo offered");
        assert_eq!(undo, before_away, "undo restores put-away picks and previous scope");

        app.loadout = before_away.clone();
        app.presets.keep(
            "Partial",
            &[Pick::hero(AXE, "weapon", "9040").styled(2), Pick::hero(AXE, "head", "gone")],
            Some(&EffectsFor::These(vec![AXE.to_string(), "npc_dota_hero_gone".to_string()])),
        );
        app.presets.save(&app.data_dir.join(PRESETS_FILE)).unwrap();
        app.use_preset(&catalog, 2);
        assert_eq!(app.loadout.picks(), [Pick::hero(AXE, "weapon", "9040").styled(2)]);
        assert_eq!(app.loadout.effects_for(), &EffectsFor::These(vec![AXE.to_string()]));
        assert!(app.banner.as_ref().is_some_and(|banner| banner.undo.as_ref() == Some(&before_away)));

        let current = app.loadout.clone();
        app.presets.keep("Dead", &[Pick::hero(AXE, "head", "gone")], Some(&EffectsFor::Every));
        app.presets.save(&app.data_dir.join(PRESETS_FILE)).unwrap();
        app.use_preset(&catalog, 3);
        assert_eq!(app.loadout, current);
        assert!(app.banner.as_ref().is_some_and(|banner| banner.tone == Tone::Warn && banner.undo.is_none()));

        app.rename_preset(0, "Ranked Main");
        assert_eq!(app.presets.all()[0].name, "Ranked Main");

        std::fs::write(app.data_dir.join(PRESETS_FILE), b"{broken").unwrap();
        let snapshot = app.presets.clone();
        app.preset_bar.name = "Unsaved".to_string();
        app.preset_bar.open = Some(0);
        app.preset_bar.asked = Some(views::picks::Asked::Forget);
        app.save_preset(None);
        assert_eq!(app.presets, snapshot);
        assert_eq!(app.preset_bar.name, "Unsaved");
        assert!(app.banner.as_ref().is_some_and(|banner| banner.tone == Tone::Warn));
        app.rename_preset(0, "Other");
        assert_eq!(app.presets, snapshot);
        app.forget_preset(0);
        assert_eq!(app.presets, snapshot);
        assert_eq!(app.preset_bar.open, Some(0));
        assert!(!app.keep_code("From code", &full_picks));
        assert_eq!(app.presets, snapshot);

        let picks_path = app.engine.as_ref().unwrap().loadout_file();
        std::fs::write(&picks_path, b"{broken").unwrap();
        let before_fail = app.loadout.clone();
        app.preset_bar.open = Some(0);
        app.use_preset(&catalog, 0);
        assert_eq!(app.loadout, before_fail);
        assert_eq!(app.saved, before_fail);
        assert_eq!(app.preset_bar.open, Some(0), "card stays open to retry");
        assert!(!app.take_in(&catalog, &[Pick::world("emblem", "12996")], 0));
        assert_eq!(app.loadout, before_fail);
        assert_eq!(app.saved, before_fail);
    }
}
