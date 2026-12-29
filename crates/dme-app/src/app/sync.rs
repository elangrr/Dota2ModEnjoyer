use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::Catalog;
use dme_core::dota::DotaInstall;
use dme_core::draft::{Rank, Role};
use dme_core::engine::{ModState, Ready};
use dme_core::fsutil;
use dme_core::shop_builds::{self, ShopBuilds};
use eframe::egui;

use super::{App, Banner, SETTINGS_FILE, STARTING_SECONDS, ShopBuildsKey, Tab, VERSION, resolve_dota};
use crate::http;
use crate::status::{Busy, Tone};
use crate::update::{self, News, Updater};
use crate::views;
use crate::worker::{Failure, GameState, Job, Mend, Reply, Worker};

const PREWARM_HEROES: usize = 30;

pub(super) const MOST_MENDS: u32 = 2;

const MOST_READS_AGAIN: u32 = 3;

const ASK_AGAIN: f64 = 10.0;

const LOOK_FOR_SETTINGS: f64 = 1.0;

const ASK_FOR_SETTINGS: f64 = 3.0;

impl App {
    pub(super) fn listen(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        self.look_for_settings(ctx, now);
        if self.settings.shop_builds {
            self.builds.wanted(ctx);
        }
        self.compatibility.poll();
        while let Some(reply) = self.worker.as_ref().and_then(Worker::poll) {
            match reply {
                Reply::Loaded(generation, _) if generation != self.load_gen => {}
                Reply::Loaded(generation, Ok(loaded)) => {
                    let rebuilt = self.cache_rebuild_gen.take() == Some(generation);
                    let prev_build = self.read_at.clone();
                    let prev_stamp = self.archive_stamp;
                    let archive_changed = self.archive.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &loaded.archive));
                    self.archive = Some(Arc::clone(&loaded.archive));
                    self.pending_load = false;
                    (self.texts, self.texts_coming) = (None, None);
                    self.clear_shop_builds_cache();
                    if archive_changed {
                        self.compatibility.load_placement_index(&loaded.archive, ctx);
                        self.pictures.use_archive(loaded.archive);
                    }
                    let new_build = loaded.build;
                    let new_stamp = loaded.archive_stamp;
                    self.archive_stamp = new_stamp;
                    (self.read_at, self.reading_again) = (Some(new_build.clone()), false);
                    self.load_failure = None;
                    self.take_catalog(loaded.catalog, prev_build.as_deref(), prev_stamp, &new_build, new_stamp);
                    self.ask_again_at = Some(now + ASK_AGAIN);
                    if self.game.as_ref().is_some_and(|game| self.mend_tries(game).1) {
                        self.read_again.1 = 0;
                    }
                    self.prewarm_hero_portraits();
                    if rebuilt && self.banner.is_none() {
                        self.banner = Some(Banner::new(Tone::Good, tr!(CacheRebuilt)));
                    }
                    self.mend_after_an_update();
                }
                Reply::Loaded(generation, Err(failure)) => {
                    if self.cache_rebuild_gen == Some(generation) {
                        self.cache_rebuild_gen = None;
                    }
                    self.pending_load = false;
                    self.reading_again = false;
                    if self.catalog.is_none() {
                        self.load_failure = Some(failure);
                    } else {
                        self.banner = Some(Banner::failure(failure));
                    }
                    self.ask_again_at = Some(now + ASK_AGAIN);
                    self.mend_after_an_update();
                }
                Reply::Game(game) => {
                    if self.game.is_none() && game.mods == ModState::On && game.package_is_current && (!game.applied.is_empty() || !game.shop_builds_tag.is_empty()) {
                        let mut previous = dme_core::loadout::Loadout::from_picks(game.applied.iter().cloned());
                        previous.set_effects_for(game.effects_for.clone());
                        self.history.found_in_the_game(previous, &game.build, !game.shop_builds_tag.is_empty());
                    }
                    if game.running || game.steam_busy {
                        self.starting_until = None;
                    }
                    self.game = Some(game);
                    self.game_rev = self.game_rev.wrapping_add(1);
                    self.mend_after_an_update();
                    self.read_again_after_an_update();
                }
                Reply::Tidied(done) => {
                    self.busy = None;
                    let text = if self.loadout.is_empty() { tr!(TidiedNoPicks) } else { tr!(Tidied) };
                    self.banner = Some(match done {
                        Ok(_) => Banner::new(Tone::Plain, text),
                        Err(failure) => Banner::failure(failure),
                    });
                }
                Reply::Mended(done) => {
                    self.busy = None;
                    match done {
                        Ok(Mend::Back) => {
                            self.history.success(&self.data_dir, false);
                            self.banner = Some(Banner::new(Tone::Good, tr!(Mended)));
                        }
                        Ok(Mend::Later) => {
                            self.history.cancel();
                            self.mends.1 = self.mends.1.saturating_sub(1);
                            self.ask_again_at = Some(now + ASK_AGAIN);
                        }
                        Ok(Mend::Normal(failure)) => {
                            self.history.cancel();
                            self.banner = Some(Banner::failure(failure));
                        }
                        Err(failure) => {
                            self.history.cancel();
                            self.banner = Some(Banner::failure(failure));
                            self.ask_again_at = Some(now + ASK_AGAIN);
                        }
                    }
                }
                Reply::Played(Ok(played)) => {
                    self.busy = None;
                    self.history.success(&self.data_dir, played.started);
                    if played.started {
                        self.starting_until = Some(now + STARTING_SECONDS);
                        if self.settings.minimize_on_play && self.options.screenshot.is_none() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    } else {
                        let text = match played.ready {
                            Ready::Normal(_) => tr!(AsValveShips),
                            Ready::Already | Ready::Applied(_) if self.loadout.is_empty() && self.settings.shop_builds => tr!(ShopBuildsInGame),
                            Ready::Already | Ready::Applied(_) => tr!(PicksAreIn),
                        };
                        self.banner = Some(Banner::new(Tone::Good, text));
                    }
                }
                Reply::Restored(Ok(restored)) => {
                    self.busy = None;
                    let had_shop_builds = self.settings.without_shop_builds();
                    if had_shop_builds {
                        self.clear_shop_builds_cache();
                    }
                    let had_picks = !self.loadout.is_empty();
                    if had_picks {
                        self.loadout.put_away();
                    }
                    let text = if !restored.notes.is_empty() {
                        restored.notes.iter().map(|note| crate::lang::words::note(*note)).collect::<Vec<_>>().join(" ")
                    } else if self.loadout.is_put_away() {
                        tr!(BackToNormalPutAway).to_string()
                    } else {
                        tr!(BackToNormalDone).to_string()
                    };
                    let tone = if restored.notes.is_empty() { Tone::Good } else { Tone::Warn };
                    self.banner = Some(Banner::new(tone, text));
                    if had_shop_builds {
                        self.save_settings();
                    }
                    if had_picks {
                        self.save_picks();
                    }
                }
                Reply::Played(Err(failure)) | Reply::Restored(Err(failure)) => {
                    self.busy = None;
                    self.history.cancel();
                    self.banner = Some(Banner::failure(failure));
                }
                Reply::Stopped { failure, spawn_failed } => {
                    self.busy = None;
                    self.history.cancel();
                    self.pending_load = false;
                    self.cache_rebuild_gen = None;
                    self.reading_again = false;
                    if self.catalog.is_none() {
                        self.load_failure = Some(failure.clone());
                    }
                    self.banner = Some(Banner::failure(failure));
                    if spawn_failed {
                        self.worker = None;
                    } else if let Some(engine) = &self.engine {
                        self.worker = Some(Worker::start(engine.clone(), ctx.clone()));
                    }
                }
            }
        }
        if self.ask_again_at.is_some_and(|at| now >= at) {
            self.ask_again_at = self.busy.is_some().then_some(now + ASK_AGAIN);
            self.mend_after_an_update();
            self.read_again_after_an_update();
        }
        if let Some(at) = self.ask_again_at {
            ctx.request_repaint_after(Duration::from_secs_f64(at - now));
        }
        if self.starting_until.is_some_and(|until| now >= until) {
            self.starting_until = None;
        }
        if self.starting_until.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        while let Some(news) = self.updater.as_mut().and_then(Updater::poll) {
            let under_way = self.updater.as_ref().is_some_and(|updater| updater.is_fetching() || updater.is_installed());
            match news {
                News::Offered(_) if !under_way && self.settings.auto_update => self.update(ctx),
                News::Offered(manifest) if !under_way && self.banner.as_ref().is_none_or(|banner| banner.update) => {
                    let notes = manifest.notes.as_deref().map(|notes| format!(" {}", notes.trim())).unwrap_or_default();
                    let text = format!("{}{notes}", tr!(VersionOut, version = manifest.version));
                    self.banner = Some(Banner { update: true, ..Banner::new(Tone::Plain, text) });
                }
                News::Offered(_) | News::Nothing(None) | News::Progress(..) => {}
                News::Nothing(Some(failure)) | News::Failed(failure) => self.banner = Some(Banner::failure(failure)),
                News::Installed => self.start_again = true,
            }
        }
        self.numbers.poll();
        let builds_was_fetching = self.builds.is_fetching();
        self.builds.poll();
        let mut shop_builds_settled = builds_was_fetching && !self.builds.is_fetching();
        if let Some(coming) = &self.texts_coming {
            match coming.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                read => {
                    self.texts = Some(Arc::new(read.unwrap_or_default()));
                    self.texts_coming = None;
                    self.clear_shop_builds_cache();
                    shop_builds_settled = true;
                }
            }
        }
        if let Some((key, coming)) = &self.shop_builds_coming {
            match coming.try_recv() {
                Ok(generated) => {
                    let key = *key;
                    if self.shop_builds_attempted == Some(key) {
                        self.shop_builds_cache = (!generated.files.is_empty()).then_some((key, Arc::new(generated)));
                    }
                    self.shop_builds_coming = None;
                    shop_builds_settled = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.shop_builds_coming = None;
                    shop_builds_settled = true;
                }
            }
        }
        if self.settings.shop_builds {
            self.read_texts(ctx);
            self.refresh_shop_builds_cache(ctx);
        } else {
            self.clear_shop_builds_cache();
        }
        if shop_builds_settled {
            self.mend_after_an_update();
        }
        if self.engine.is_some()
            && let (Some(catalog), Some(build)) = (self.catalog.as_ref(), self.read_at.as_deref())
        {
            self.compatibility
                .save_snapshot_if_dirty(&self.data_dir, catalog, &self.loadout, self.loadout_rev, build, self.archive_stamp);
        }
    }

    fn look_for_settings(&mut self, ctx: &egui::Context, now: f64) {
        let Some(waiting) = &mut self.no_settings else { return };
        if now >= waiting.look_at {
            waiting.look_at = now + LOOK_FOR_SETTINGS;
            match self.settings.read_again(&self.data_dir.join(SETTINGS_FILE)) {
                Ok(()) => {
                    self.no_settings = None;
                    self.begin(ctx);
                    return;
                }
                Err(error) => {
                    let held = matches!(&error, dme_core::Error::Io { source, .. } if fsutil::is_held(source));
                    if waiting.asked.is_none() && (!held || now >= ASK_FOR_SETTINGS) {
                        let (found, _) = resolve_dota(self.options.dota.as_deref(), &mut self.settings, DotaInstall::find);
                        self.folder_text = found.map_or_else(|_| String::new(), |dota| dota.root().display().to_string());
                        waiting.asked = Some(self.folder_text.clone());
                    }
                }
            }
        }
        ctx.request_repaint_after(Duration::from_secs_f64(waiting.look_at - now));
    }

    pub(super) fn mends_by_itself(&self) -> bool {
        self.settings.auto_mend && self.settings.unread.is_none()
    }

    fn prewarm_hero_portraits(&mut self) {
        if self.tab != Tab::Heroes || self.hero.is_some() {
            return;
        }
        let Some(catalog) = &self.catalog else { return };
        for hero in catalog.heroes.iter().take(PREWARM_HEROES) {
            if let Some(picture) = hero.picture.as_deref() {
                let _ = self.pictures.get(picture);
            }
        }
        self.pictures.end_frame();
    }

    pub(super) fn clear_shop_builds_cache(&mut self) {
        self.shop_builds_cache = None;
        self.shop_builds_attempted = None;
        self.shop_builds_coming = None;
    }

    fn refresh_shop_builds_cache(&mut self, ctx: &egui::Context) {
        let (Some(builds), Some(texts)) = (self.builds.get().cloned(), self.texts.clone()) else {
            self.clear_shop_builds_cache();
            return;
        };
        let wanted = ShopBuildsKey::of(self.settings.draft_rank, self.settings.draft_role, &builds);
        if self.shop_builds_attempted == Some(wanted) {
            return;
        }
        self.shop_builds_attempted = Some(wanted);
        self.shop_builds_cache = None;
        let (rank, role) = (self.settings.draft_rank, self.settings.draft_role);
        let (outbox, inbox) = mpsc::channel();
        self.shop_builds_coming = Some((wanted, inbox));
        let ctx = ctx.clone();
        if http::try_spawn("shop builds", move || {
            let generated = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shop_builds::generate(&builds, &texts, rank, role)
            }))
            .unwrap_or_else(|_| ShopBuilds { tag: String::new(), files: Vec::new() });
            let _ = outbox.send(generated);
            ctx.request_repaint();
        })
        .is_err()
        {
            self.shop_builds_coming = None;
            self.banner = Some(Banner::failure(Failure::went_wrong(
                "Could not start a background thread for in-game shop builds.".to_string(),
            )));
        }
    }

    pub(super) fn current_shop_builds(&self) -> Option<&Arc<ShopBuilds>> {
        active_shop_builds(
            self.settings.shop_builds,
            self.shop_builds_cache.as_ref(),
            self.builds.get().map(Arc::as_ref),
            self.settings.draft_rank,
            self.settings.draft_role,
        )
    }

    pub(super) fn shop_builds_in_game(&self) -> bool {
        self.current_shop_builds().zip(self.game.as_ref()).is_some_and(|(ours, game)| {
            game.mods == ModState::On && game.package_is_current && game.shop_builds_tag == ours.tag
        })
    }

    pub(super) fn shop_builds_loading(&self) -> bool {
        if !self.settings.shop_builds || self.current_shop_builds().is_some() {
            return false;
        }
        if self.builds.is_fetching() {
            return true;
        }
        let Some(builds) = self.builds.get() else {
            return false;
        };
        if self.pending_load || self.texts_coming.is_some() || self.shop_builds_coming.is_some() {
            return true;
        }
        if self.archive.is_some() && self.texts.is_none() {
            return true;
        }
        if self.texts.is_some() {
            let wanted = ShopBuildsKey::of(self.settings.draft_rank, self.settings.draft_role, builds);
            if self.shop_builds_attempted != Some(wanted) {
                return true;
            }
        }
        false
    }

    pub(super) fn read_texts(&mut self, ctx: &egui::Context) {
        if self.pending_load {
            return;
        }
        let Some(archive) = self.archive.clone().filter(|_| self.texts.is_none() && self.texts_coming.is_none()) else { return };
        let (outbox, inbox) = mpsc::channel();
        self.texts_coming = Some(inbox);
        let ctx = ctx.clone();
        let language = self.game_language().to_string();
        if http::try_spawn("game texts", move || {
            let texts = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| GameTexts::read_in(&archive, &language))).unwrap_or_default();
            let _ = outbox.send(texts);
            ctx.request_repaint();
        })
        .is_err()
        {
            self.texts_coming = None;
            self.texts = Some(Arc::new(GameTexts::default()));
            self.banner = Some(Banner::failure(Failure::went_wrong(
                "Could not start a background thread for game texts.".to_string(),
            )));
        }
    }

    pub(super) fn update(&mut self, ctx: &egui::Context) {
        if let Some(updater) = &mut self.updater {
            updater.update(ctx);
        }
        if self.banner.as_ref().is_some_and(|banner| banner.update) {
            self.banner = None;
        }
    }

    pub(super) fn start_the_new_version(&mut self, ctx: &egui::Context) {
        if !self.start_again || self.busy.is_some() {
            return;
        }
        self.start_again = false;
        let from = self.updater.as_ref().map_or(VERSION, Updater::version).to_string();
        let started = !self.options.no_restart && update::start_again(&self.options, &from).is_ok();
        if started {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.restart_failed = true;
            let version = self.updater.as_ref().and_then(Updater::offer).map(|manifest| manifest.version.clone()).unwrap_or_default();
            self.banner = Some(Banner { sticky: true, ..Banner::new(Tone::Good, tr!(VersionInPlace, version)) });
        }
    }

    fn take_catalog(
        &mut self,
        catalog: Arc<Catalog>,
        prev_build: Option<&str>,
        prev_stamp: crate::worker::FileStamp,
        new_build: &str,
        new_stamp: crate::worker::FileStamp,
    ) {
        let old_catalog = self.catalog.clone();
        let before = self.loadout.clone();
        let changes = self.compatibility.record_reconciliation(
            old_catalog.as_deref(),
            &catalog,
            &before,
            prev_build,
            prev_stamp,
            new_build,
            new_stamp,
        );
        self.loadout.settle(|pick| catalog.settled(pick));
        if self.loadout != before {
            match changes.as_slice() {
                [] => {}
                [one] => {
                    self.banner = Some(Banner {
                        compatibility: true,
                        ..Banner::new(Tone::Warn, tr!(CompatBannerUpdateOne, item = one.pick.summary()))
                    });
                }
                many => {
                    self.banner = Some(Banner {
                        compatibility: true,
                        ..Banner::new(Tone::Warn, tr!(CompatBannerUpdateMany, count = many.len()))
                    });
                }
            }
            self.save_picks();
        }
        if self.engine.is_some() {
            self.compatibility
                .save_snapshot_if_dirty(&self.data_dir, &catalog, &self.loadout, self.loadout_rev, new_build, new_stamp);
        }
        if let Some(target) = self.options.open.take() {
            self.open(&catalog, &target);
        }
        self.rarities_asked.clear();
        self.found = views::heroes::Found::default();
        self.catalog = Some(catalog);
    }

    pub(super) fn mend_after_an_update(&mut self) {
        if !self.mends_by_itself() {
            return;
        }
        let Some(game) = &self.game else { return };
        let half = game.mods.is_half_undone();
        if !half {
            self.tidy_tried = false;
        }
        if !half && !game.undone {
            return;
        }
        let running = game.running && !self.options.ignore_running;
        let may_write = self.options.screenshot.is_none() || self.options.dota.is_some();
        if running || game.steam_busy || self.busy.is_some() || !may_write {
            return;
        }
        let Some(worker) = &self.worker else { return };
        if self.shop_builds_loading() {
            return;
        }
        let (tries, catalog_is_new, given_up) = self.mend_tries(game);
        let shop_builds = self.current_shop_builds().cloned();
        let builds_unknown = self.settings.shop_builds && self.archive.is_none();
        let has_mods = !self.loadout.is_empty() || shop_builds.is_some() || builds_unknown;
        match after_an_update(has_mods, catalog_is_new, given_up, tries) {
            AfterAnUpdate::Wait => {}
            AfterAnUpdate::PutBack => {
                self.mends = (game.build.clone(), tries + 1);
                self.busy = Some(Busy::Playing);
                let effects_for = self.loadout.effects_for().clone();
                self.history.begin(self.loadout.clone(), None, game.build.clone(), shop_builds.is_some());
                worker.send(Job::Mend { picks: self.loadout.picks().to_vec(), effects_for, shop_builds });
            }
            AfterAnUpdate::Normal if half && !self.tidy_tried => {
                self.tidy_tried = true;
                self.busy = Some(Busy::Restoring);
                worker.send(Job::Tidy);
            }
            AfterAnUpdate::Normal => {}
        }
    }

    pub(super) fn mend_tries(&self, game: &GameState) -> (u32, bool, bool) {
        let tries = if self.mends.0 == game.build { self.mends.1 } else { 0 };
        let catalog_is_new = self.catalog.is_some() && !self.reading_again && self.archive_stamp == game.archive_stamp
            && self.read_at.as_deref() == Some(game.build.as_str());
        let read_again = self.read_again.0 == game.build && self.read_again.1 >= MOST_READS_AGAIN;
        let given_up = !self.reading_again && read_again && !catalog_is_new;
        (tries, catalog_is_new, given_up)
    }

    fn read_again_after_an_update(&mut self) {
        let Some(game) = &self.game else { return };
        if self.read_at.is_none() && self.pending_load {
            return;
        }
        let read_at = self.read_at.as_deref().unwrap_or_default();
        let tries = if self.read_again.0 == game.build { self.read_again.1 } else { 0 };
        let different_stamp = self.archive_stamp != game.archive_stamp;
        if self.reading_again || !reads_again(read_at, &game.build, different_stamp, game.steam_busy, tries) {
            return;
        }
        (self.reading_again, self.read_again) = (true, (game.build.clone(), tries + 1));
        self.send_load();
    }
}

pub(super) fn active_shop_builds<'a>(
    enabled: bool,
    cache: Option<&'a (ShopBuildsKey, Arc<ShopBuilds>)>,
    builds: Option<&Builds>,
    rank: Rank,
    role: Option<Role>,
) -> Option<&'a Arc<ShopBuilds>> {
    if !enabled {
        return None;
    }
    let (cached_key, cached) = cache?;
    let wanted = ShopBuildsKey::of(rank, role, builds?);
    (*cached_key == wanted).then_some(cached)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterAnUpdate {
    Wait,
    PutBack,
    Normal,
}

fn after_an_update(picks: bool, catalog_is_new: bool, given_up: bool, tries: u32) -> AfterAnUpdate {
    if !picks || tries >= MOST_MENDS || given_up {
        AfterAnUpdate::Normal
    } else if catalog_is_new {
        AfterAnUpdate::PutBack
    } else {
        AfterAnUpdate::Wait
    }
}

fn reads_again(read_at: &str, build: &str, different_stamp: bool, steam_busy: bool, tries: u32) -> bool {
    (different_stamp || read_at != build) && !steam_busy && tries < MOST_READS_AGAIN
}

#[cfg(test)]
mod tests {
    use dme_core::apply::Pick;
    use dme_core::catalog::{Effect, Hero};
    use dme_core::engine::UNDECLARED;
    use dme_core::loadout::Loadout;

    use std::path::Path;

    use super::*;
    use crate::settings::Settings;
    use crate::worker::Loaded;

    struct Trial {
        app: App,
        ctx: egui::Context,
        jobs: mpsc::Receiver<Job>,
        replies: mpsc::Sender<Reply>,
        dir: tempfile::TempDir,
    }

    impl Trial {
        fn new() -> Trial {
            Trial::with(|_| ())
        }

        fn with(prepare: impl FnOnce(&Path)) -> Trial {
            let dir = tempfile::tempdir().unwrap();
            let data = dir.path().join("data");
            std::fs::create_dir(&data).unwrap();
            prepare(&data);
            let ctx = egui::Context::default();
            let options = crate::Options {
                dota: Some(dir.path().join("no dota")),
                data_dir: Some(data.clone()),
                update_from: Some(String::new()),
                numbers_from: Some(dir.path().join("no numbers.json").display().to_string()),
                ..Default::default()
            };
            let creation = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut settings = Settings::load(&data.join(SETTINGS_FILE));
            settings.language.get_or_insert("en".to_string());
            let mut app = App::new(&creation, options, settings, false);
            assert!(app.engine.is_none() && app.worker.is_none() && app.updater.is_none());
            let (worker, jobs, replies) = Worker::for_a_test();
            app.worker = Some(worker);
            app.catalog = Some(catalog());
            app.read_at = Some("1".to_string());
            app.loadout = Loadout::from_picks([Pick::hero(AXE, dme_core::apply::HERO_EFFECT_SLOT, "1")]);
            Trial { app, ctx, jobs, replies, dir }
        }

        fn updated() -> Trial {
            let mut trial = Trial::new();
            assert!(matches!(trial.told(0.0, Reply::Game(game())), Some(Job::Load { generation: 1, .. })));
            trial
        }

        fn not_read_at_the_start(game: GameState) -> Trial {
            let mut trial = Trial::new();
            (trial.app.catalog, trial.app.read_at) = (None, None);
            trial.app.send_load();
            assert!(matches!(trial.at(0.0), Some(Job::Load { generation: 1, .. })));
            assert!(trial.told(1.0, Reply::Game(game)).is_none(), "they are being read already");
            let failed = trial.not_loaded();
            assert!(trial.told(2.0, failed).is_none(), "nothing is given up yet");
            assert!(trial.app.load_failure.is_some(), "the player can try again meanwhile");
            trial
        }

        fn at(&mut self, now: f64) -> Option<Job> {
            let input = egui::RawInput { time: Some(now), ..Default::default() };
            let mut output = self.ctx.run_ui(input, |ui| self.app.listen(ui.ctx()));
            output.textures_delta.clear();
            if let Some(at) = self.app.ask_again_at {
                assert!(at > now, "it would be asked over and over");
                assert!(output.viewport_output[&egui::ViewportId::ROOT].repaint_delay <= Duration::from_secs_f64(at - now));
            }
            let job = self.jobs.try_recv().ok();
            assert!(self.jobs.try_recv().is_err(), "one thing at a time");
            job
        }

        fn told(&mut self, now: f64, reply: Reply) -> Option<Job> {
            self.replies.send(reply).ok().unwrap();
            self.at(now)
        }

        fn loaded(&self, build: &str) -> Reply {
            let file = self.dir.path().join("pak01_dir.vpk");
            dme_core::vpk::write_package(&file, &[dme_core::vpk::PackFile { path: "a.txt", data: b"a" }]).unwrap();
            let archive = Arc::new(dme_core::vpk::Archive::open(&file).unwrap());
            Reply::Loaded(self.app.load_gen, Ok(Loaded { archive_stamp: None, catalog: catalog(), archive, build: build.to_string() }))
        }

        fn not_loaded(&self) -> Reply {
            Reply::Loaded(self.app.load_gen, Err(failed()))
        }
    }

    const AXE: &str = "npc_dota_hero_axe";

    fn catalog() -> Arc<Catalog> {
        let axe = Hero { id: AXE.to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let effect = Effect { id: 1, name: "Glow".to_string(), for_couriers: false, colorable: false, default_color: None };
        Arc::new(Catalog { plain_heroes: vec![axe], hero_effects: vec![effect].into(), ..Catalog::default() })
    }

    fn game() -> GameState {
        GameState {
            archive_stamp: None,
            running: false,
            mods: ModState::NeedsRepair(UNDECLARED.to_string()),
            applied: Vec::new(),
            effects_for: Default::default(),
            package_is_current: false,
            steam_busy: false,
            build: "2".to_string(),
            undone: true,
            shop_builds_tag: String::new(),
        }
    }

    fn failed() -> Failure {
        Failure::went_wrong("a test".to_string())
    }

    #[test]
    fn files_that_could_not_be_read_after_an_update_are_read_again_though_the_game_stays_as_it_is() {
        let mut trial = Trial::updated();
        let failed = trial.not_loaded();
        assert!(trial.told(5.0, failed).is_none());
        assert!(trial.at(14.9).is_none(), "after a while, and not at once");
        assert!(matches!(trial.at(15.0), Some(Job::Load { generation: 2, .. })));
        assert!(trial.at(60.0).is_none(), "not while they are being read");
        let read = trial.loaded("2");
        assert!(matches!(trial.told(61.0, read), Some(Job::Mend { .. })), "the picks go back in at once");
        assert_eq!(trial.app.read_again.1, 0);
    }

    #[test]
    fn files_that_cannot_be_read_are_given_up_on_after_three_tries_and_the_game_goes_back_to_normal() {
        for unknown_build in [false, true] {
            let mut trial = Trial::updated();
            let reply = |trial: &Trial| if unknown_build { trial.loaded("") } else { trial.not_loaded() };
            for tries in 1..MOST_READS_AGAIN {
                let now = f64::from(tries) * 20.0;
                let failed = reply(&trial);
                assert!(trial.told(now, failed).is_none());
                assert!(matches!(trial.at(now + ASK_AGAIN), Some(Job::Load { .. })));
            }
            let failed = reply(&trial);
            assert!(matches!(trial.told(100.0, failed), Some(Job::Tidy)));
            assert!(trial.told(101.0, Reply::Tidied(Err(self::failed()))).is_none());
            for now in 102..200 {
                assert!(trial.at(f64::from(now)).is_none(), "that was all");
            }
            assert_eq!(trial.app.ask_again_at, None, "and the window is left to sleep");
        }
    }

    #[test]
    fn picks_that_could_not_be_put_back_are_tried_once_more_though_the_game_stays_as_it_is() {
        let mut trial = Trial::updated();
        let read = trial.loaded("2");
        assert!(matches!(trial.told(5.0, read), Some(Job::Mend { .. })));
        assert!(trial.told(20.0, Reply::Mended(Err(failed()))).is_none());
        assert!(trial.at(29.9).is_none());
        assert!(matches!(trial.at(30.0), Some(Job::Mend { .. })));
        assert!(trial.told(40.0, Reply::Mended(Err(failed()))).is_none());
        assert!(matches!(trial.at(50.0), Some(Job::Tidy)), "then the game goes back to normal");
        assert!(trial.told(60.0, Reply::Tidied(Err(failed()))).is_none());
        for now in 61..200 {
            assert!(trial.at(f64::from(now)).is_none(), "once");
        }
        assert_eq!(trial.app.ask_again_at, None);
    }

    #[test]
    fn picks_that_were_put_off_do_not_count_as_tried() {
        let mut trial = Trial::updated();
        let read = trial.loaded("2");
        assert!(matches!(trial.told(5.0, read), Some(Job::Mend { .. })));
        for round in 1..=5 {
            let now = f64::from(round) * 20.0;
            assert!(trial.told(now, Reply::Mended(Ok(Mend::Later))).is_none(), "not at once");
            assert_eq!(trial.app.mends.1, 0);
            assert!(matches!(trial.at(now + ASK_AGAIN), Some(Job::Mend { .. })));
        }
        for held_up in [GameState { running: true, ..game() }, GameState { steam_busy: true, ..game() }] {
            trial.replies.send(Reply::Mended(Ok(Mend::Later))).ok().unwrap();
            assert!(trial.told(200.0, Reply::Game(held_up)).is_none());
            for now in 201..260 {
                assert!(trial.at(f64::from(now)).is_none());
            }
            assert_eq!(trial.app.ask_again_at, None);
            assert!(matches!(trial.told(260.0, Reply::Game(game())), Some(Job::Mend { .. })));
        }
        assert!(trial.told(300.0, Reply::Mended(Err(failed()))).is_none());
        assert!(matches!(trial.at(310.0), Some(Job::Mend { .. })));
    }

    #[test]
    fn what_is_put_off_waits_for_what_is_being_done() {
        let mut trial = Trial::updated();
        trial.app.busy = Some(Busy::Playing);
        let read = trial.loaded("2");
        assert!(trial.told(5.0, read).is_none());
        assert!(trial.at(15.0).is_none());
        assert!(trial.told(16.0, Reply::Played(Err(failed()))).is_none());
        assert!(matches!(trial.at(25.0), Some(Job::Mend { .. })));
    }

    #[test]
    fn files_that_could_not_be_read_at_the_start_are_read_again_before_the_picks_are_given_up_on() {
        let mut trial = Trial::not_read_at_the_start(game());
        assert!(trial.at(11.9).is_none());
        assert!(matches!(trial.at(12.0), Some(Job::Load { generation: 2, .. })));
        let read = trial.loaded("2");
        assert!(matches!(trial.told(13.0, read), Some(Job::Mend { .. })));
        assert!(trial.app.load_failure.is_none());
    }

    #[test]
    fn files_that_could_not_be_read_while_steam_was_busy_are_read_again_once_it_is_done() {
        for (undone, mods) in [(true, ModState::NeedsRepair(UNDECLARED.to_string())), (false, ModState::Off)] {
            let after = GameState { undone, mods, ..game() };
            let mut trial = Trial::not_read_at_the_start(GameState { steam_busy: true, ..after.clone() });
            for now in 3..600 {
                assert!(trial.at(f64::from(now)).is_none(), "not while Steam is busy");
            }
            assert_eq!(trial.app.ask_again_at, None);
            assert!(matches!(trial.told(600.0, Reply::Game(after)), Some(Job::Load { generation: 2, .. })));
            let read = trial.loaded("2");
            let job = trial.told(601.0, read);
            assert!(if undone { matches!(job, Some(Job::Mend { .. })) } else { job.is_none() });
        }
    }

    #[test]
    fn files_that_cannot_be_read_from_the_start_on_are_given_up_on_after_three_more_tries() {
        let mut trial = Trial::not_read_at_the_start(game());
        for tries in 1..=MOST_READS_AGAIN {
            let now = f64::from(tries) * 20.0;
            assert!(matches!(trial.at(now), Some(Job::Load { .. })));
            let failed = trial.not_loaded();
            let job = trial.told(now + 1.0, failed);
            assert!(if tries < MOST_READS_AGAIN { job.is_none() } else { matches!(job, Some(Job::Tidy)) }, "try {tries}");
        }
        assert!(trial.told(70.0, Reply::Tidied(Err(failed()))).is_none());
        for now in 71..200 {
            assert!(trial.at(f64::from(now)).is_none());
        }
        assert_eq!(trial.app.ask_again_at, None);
        assert!(trial.app.load_failure.is_some());
    }

    #[test]
    fn shop_builds_alone_are_not_given_up_on_because_the_first_reading_did_not_work() {
        let mut trial = Trial::not_read_at_the_start(GameState { steam_busy: true, ..game() });
        trial.app.loadout = Loadout::default();
        trial.app.settings.shop_builds = true;
        while { assert!(trial.at(12.0).is_none()); trial.app.builds.is_fetching() } {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(trial.told(13.0, Reply::Game(game())), Some(Job::Load { .. })), "read again, and not put back to normal");
        let read = trial.loaded("2");
        trial.told(14.0, read);
        assert!(trial.app.archive.is_some());
    }

    fn started(dir: &Path) -> (App, egui::Context) {
        let ctx = egui::Context::default();
        let options = crate::Options {
            dota: Some(dota(dir, "found")),
            data_dir: Some(dir.join("data")),
            update_from: Some(String::new()),
            numbers_from: Some(dir.join("no numbers.json").display().to_string()),
            ..Default::default()
        };
        let settings = Settings::load(&dir.join("data").join(SETTINGS_FILE));
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), options, settings, false);
        (app, ctx)
    }

    fn dota(dir: &Path, name: &str) -> std::path::PathBuf {
        let dota = dir.join(name);
        std::fs::create_dir_all(dota.join(r"game\bin\win64")).unwrap();
        std::fs::write(dota.join(r"game\bin\win64\dota2.exe"), b"").unwrap();
        dota
    }

    fn players_own(dir: &Path) -> Settings {
        let mut own = Settings {
            language: Some("en".to_string()),
            notice_accepted: true,
            tour_seen: true,
            seen_version: Some(VERSION.to_string()),
            dota_folder: Some(dota(dir, "own")),
            shop_builds: true,
            startup_tab: crate::settings::StartupTab::Draft,
            ..Settings::default()
        };
        own.save(&dir.join("data").join(SETTINGS_FILE)).unwrap();
        picks().save(&dir.join("data").join("picks.json")).unwrap();
        own
    }

    fn picks() -> Loadout {
        Loadout::from_picks([Pick::hero(AXE, dme_core::apply::HERO_EFFECT_SLOT, "1"), Pick::world("courier", "777")])
    }

    fn picks_on_disk(dir: &Path) -> Loadout {
        Loadout::load(&dir.join("data").join("picks.json")).unwrap()
    }

    #[cfg(windows)]
    fn hold(dir: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("data").join(SETTINGS_FILE)).unwrap()
    }

    fn window(app: &mut App, ctx: &egui::Context, now: f64) -> egui::FullOutput {
        crate::app::chrome::headless::frame(ctx, now, Vec::new(), |ui| {
            app.listen(ui.ctx());
            eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
        })
    }

    fn shows(output: &egui::FullOutput, text: &str) -> bool {
        crate::app::chrome::headless::drawn(output, text).is_some()
    }

    fn click(app: &mut App, ctx: &egui::Context, now: f64, text: &str) {
        let pos = crate::app::chrome::headless::drawn(&window(app, ctx, now), text).expect("it is there to click on");
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![egui::Event::PointerMoved(pos), button(true)], vec![button(false)]] {
            crate::app::chrome::headless::frame(ctx, now, events, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        }
    }

    fn root(app: &App) -> Option<&Path> {
        app.engine.as_ref().map(|engine| engine.dota.root())
    }

    #[cfg(windows)]
    #[test]
    fn nothing_is_begun_in_a_folder_found_by_itself_while_the_players_settings_are_held() {
        let dir = tempfile::tempdir().unwrap();
        let own = players_own(dir.path());
        let held = hold(dir.path());
        let (mut app, ctx) = started(dir.path());
        for now in [0.0, 1.0, 2.0] {
            let shown = window(&mut app, &ctx, now);
            assert!(app.engine.is_none() && app.worker.is_none(), "its items are not the player's, and nothing is to be written there");
            assert!(!shows(&shown, tr!(BeforeYouStart)) && !shows(&shown, tr!(UnreadableSettings)), "that is waited out");
        }
        app.options.dota = None;
        drop(held);
        window(&mut app, &ctx, 3.0);
        assert_eq!(root(&app), own.dota_folder.as_deref());
        assert_eq!(app.settings, own, "as at any other start");
        assert!(app.tab == Tab::Draft && app.banner.is_none());
        assert_eq!((app.loadout.len(), picks_on_disk(dir.path())), (2, picks()));
        assert_eq!(std::fs::read_dir(dir.path().join("data")).unwrap().filter(|file| file.as_ref().unwrap().file_name().to_string_lossy().contains("unread")).count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn shop_builds_go_back_in_with_the_picks_and_alone_though_the_settings_were_held_at_the_start() {
        for with_picks in [true, false] {
            let mut trial = Trial::new();
            let root = trial.dir.path().to_path_buf();
            let builds = r#"{"format":2,"made":1700000000,"source":"STRATZ","patch":"7.42","sampled":500,"items":["item_boots","item_a"],"skills":[],"heroes":{"npc_dota_hero_axe":[{"role":0,"pair":1,"matches":1000,"start":[[1,1,900,500]],"items":[[0,5,900,500]]}]}}"#;
            std::fs::write(root.join("builds.json"), builds).unwrap();
            let mut own = players_own(&root);
            own.draft_rank = Rank::Archon;
            own.save(&root.join("data").join(SETTINGS_FILE)).unwrap();
            let held = hold(&root);
            (trial.app, trial.ctx) = started(&root);
            window(&mut trial.app, &trial.ctx, 0.0);
            drop(held);
            window(&mut trial.app, &trial.ctx, 1.0);
            let (worker, jobs, replies) = Worker::for_a_test();
            assert!(trial.app.worker.replace(worker).is_some());
            (trial.jobs, trial.replies) = (jobs, replies);
            trial.app.loadout = if with_picks { Loadout::from_picks([picks().picks()[0].clone()]) } else { Loadout::default() };

            assert!(trial.told(1.1, Reply::Game(game())).is_none());
            let read = trial.loaded("2");
            let mut job = trial.told(1.2, read);
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while job.is_none() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
                job = trial.at(1.3);
            }
            let Some(Job::Mend { picks, shop_builds, .. }) = job else { panic!("picks: {with_picks}") };
            assert_eq!((picks.len(), shop_builds.is_some()), (usize::from(with_picks), true));
        }
    }

    #[test]
    fn a_damaged_settings_file_is_told_of_at_once_and_the_player_goes_on_in_a_folder_of_their_choice() {
        for own_folder in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            players_own(dir.path());
            let file = dir.path().join("data").join(SETTINGS_FILE);
            std::fs::write(&file, b"damaged").unwrap();
            std::fs::write(dir.path().join("data").join(crate::crash::FILE), b"what went wrong").unwrap();
            let (mut app, ctx) = started(dir.path());
            window(&mut app, &ctx, 0.0);
            let shown = window(&mut app, &ctx, 0.1);
            assert!(shows(&shown, tr!(UnreadableSettings)) && shows(&shown, tr!(GoOnWithDefaults)));
            assert_eq!(app.banner.as_ref().and_then(|banner| banner.details.as_deref()), Some("what went wrong"), "a crash is told of beside it");
            let found = dir.path().join("found");
            assert_eq!(app.folder_text, found.display().to_string(), "where it would go on is there to see");
            assert!(app.engine.is_none());
            assert_eq!(std::fs::read(&file).unwrap(), b"damaged");

            let chosen = if own_folder { dir.path().join("own") } else { found };
            if own_folder {
                app.options.dota = None;
                app.folder_text = "nowhere".to_string();
                app.begin_without_settings(&ctx);
                assert!(app.engine.is_none() && app.find_error.is_some() && file.exists(), "no such folder, and nothing done");
                app.folder_text = format!("\"{}\"", chosen.display());
            }
            app.begin_without_settings(&ctx);
            assert_eq!(root(&app), Some(chosen.as_path()));
            assert!(app.no_settings.is_none() && app.settings.unread.is_none());
            assert_eq!(app.settings.dota_folder, own_folder.then_some(chosen), "one that was found is not taken for a choice");
            assert_eq!(Settings::load(&file), app.settings, "what is changed from now on is saved");
            assert_eq!(picks_on_disk(dir.path()), picks());
            let aside = std::fs::read_dir(dir.path().join("data")).unwrap().map(|file| file.unwrap().path()).find(|file| file.to_string_lossy().contains("unread"));
            assert_eq!(std::fs::read(aside.unwrap()).unwrap(), b"damaged");
            window(&mut app, &ctx, 0.2);
            assert!(shows(&window(&mut app, &ctx, 0.3), tr!(BeforeYouStart)), "as at a first start");
        }
    }

    #[test]
    fn a_settings_file_mended_by_hand_is_gone_by_without_a_click() {
        let dir = tempfile::tempdir().unwrap();
        let own = players_own(dir.path());
        let file = dir.path().join("data").join(SETTINGS_FILE);
        let bytes = std::fs::read(&file).unwrap();
        for click in [false, true] {
            std::fs::write(&file, b"damaged").unwrap();
            let (mut app, ctx) = started(dir.path());
            window(&mut app, &ctx, 0.0);
            app.options.dota = None;
            std::fs::write(&file, &bytes).unwrap();
            if click {
                app.begin_without_settings(&ctx);
            } else {
                window(&mut app, &ctx, 1.0);
            }
            assert_eq!((root(&app), &app.settings), (own.dota_folder.as_deref(), &own));
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
        }
    }

    #[test]
    fn a_settings_file_moved_away_meanwhile_is_no_first_start_and_the_player_is_still_asked() {
        for asked in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            players_own(dir.path());
            let data = dir.path().join("data");
            std::fs::write(data.join(SETTINGS_FILE), b"damaged").unwrap();
            let (mut app, ctx) = started(dir.path());
            if asked {
                window(&mut app, &ctx, 0.0);
            }
            std::fs::rename(data.join(SETTINGS_FILE), dir.path().join("moved away.json")).unwrap();
            for now in [0.1, 1.2, 2.3] {
                window(&mut app, &ctx, now);
            }
            assert!(app.engine.is_none() && app.worker.is_none(), "nobody said that the folder found is the player's");
            assert_eq!(picks_on_disk(dir.path()), picks());

            let own = dir.path().join("own");
            app.options.dota = None;
            app.folder_text = own.display().to_string();
            window(&mut app, &ctx, 3.4);
            click(&mut app, &ctx, 3.5, tr!(GoOnWithDefaults));
            assert_eq!((root(&app), app.settings.dota_folder.as_deref()), (Some(own.as_path()), Some(own.as_path())));
            assert!(app.no_settings.is_none() && app.settings.unread.is_none() && app.banner.is_none());
            assert_eq!(Settings::load(&data.join(SETTINGS_FILE)), app.settings);
            assert_eq!(picks_on_disk(dir.path()), picks());
        }
    }

    #[test]
    fn a_first_start_has_no_settings_file_and_begins_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = started(dir.path());
        assert!(app.no_settings.is_none());
        assert_eq!(root(&app), Some(dir.path().join("found").as_path()));
        window(&mut app, &ctx, 0.0);
        assert!(shows(&window(&mut app, &ctx, 0.1), tr!(BeforeYouStart)));
        assert_eq!(Settings::load(&dir.path().join("data").join(SETTINGS_FILE)), app.settings);
    }

    #[cfg(windows)]
    #[test]
    fn a_settings_file_that_is_held_for_good_does_not_keep_the_player_out_nor_is_it_lost() {
        let dir = tempfile::tempdir().unwrap();
        let own = players_own(dir.path());
        let file = dir.path().join("data").join(SETTINGS_FILE);
        let held = hold(dir.path());
        let (mut app, ctx) = started(dir.path());
        window(&mut app, &ctx, 2.9);
        assert!(!shows(&window(&mut app, &ctx, 3.0), tr!(GoOnWithDefaults)), "looked at once a second");
        window(&mut app, &ctx, 3.9);
        assert!(shows(&window(&mut app, &ctx, 4.0), tr!(GoOnWithDefaults)));
        app.begin_without_settings(&ctx);
        assert_eq!(root(&app), Some(dir.path().join("found").as_path()));
        assert!(app.banner.as_ref().is_some_and(|banner| banner.tone == Tone::Warn), "the settings are not saved");
        assert!(!app.mends_by_itself(), "they may say that nothing is to be put back by itself");

        drop(held);
        let (worker, _jobs, replies) = Worker::for_a_test();
        app.worker = Some(worker);
        let restored = dme_core::engine::Restored { gameinfo_restored: true, signatures_restored: true, package_removed: true, notes: Vec::new() };
        replies.send(Reply::Restored(Ok(restored))).ok().unwrap();
        app.settings.notice_accepted = true;
        window(&mut app, &ctx, 5.0);
        assert_eq!(Settings::load(&file), Settings { shop_builds: false, ..own });
        assert_eq!(root(&app), Some(dir.path().join("found").as_path()), "the folder is not changed under the player");
    }

    #[test]
    fn the_picks_go_back_in_after_a_dota_update_once_the_new_builds_files_are_read() {
        use AfterAnUpdate::{Normal, PutBack, Wait};
        assert_eq!(after_an_update(true, false, false, 0), Wait, "what can be picked is read for the new build first");
        assert_eq!(after_an_update(true, true, false, 0), PutBack);
        assert_eq!(after_an_update(true, true, false, MOST_MENDS - 1), PutBack, "tried again where going back to normal did not work either");
        assert_eq!(after_an_update(true, true, false, MOST_MENDS), Normal, "and not for ever");
        assert_eq!(after_an_update(true, false, true, 0), Normal, "the new build's files could not be read");
        assert_eq!(after_an_update(false, true, false, 0), Normal, "no picks, or put away: back to normal, as before");
    }

    #[test]
    fn the_games_files_are_read_again_once_a_dota_update_is_in() {
        assert!(!reads_again("6983", "6983", false, false, 0), "the same build: what was read is what is there");
        assert!(reads_again("6983", "6983", true, false, 0), "same-build archive replacement");
        assert!(reads_again("6983", "6986", false, false, 0), "Dota was updated while the app was open");
        assert!(!reads_again("6983", "6986", false, true, 0), "not while Steam is still putting the update in place");
        assert!(reads_again("6983", "6986", false, false, MOST_READS_AGAIN - 1) && !reads_again("6983", "6986", false, false, MOST_READS_AGAIN));
        assert!(reads_again("", "6986", false, false, 0), "a build that could not be told when they were read");
    }

    #[test]
    fn stale_load_reply_is_ignored_and_live_update_reconciliation_names_removed_pick() {
        let mut trial = Trial::updated();
        let file = trial.dir.path().join("pak01_dir.vpk");
        dme_core::vpk::write_package(&file, &[dme_core::vpk::PackFile { path: "a.txt", data: b"a" }]).unwrap();
        let archive = Arc::new(dme_core::vpk::Archive::open(&file).unwrap());
        let axe = Hero { id: AXE.to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let empty_fx_catalog = Arc::new(Catalog { plain_heroes: vec![axe], ..Catalog::default() });

        let stale = Reply::Loaded(0, Ok(Loaded { archive_stamp: None, catalog: empty_fx_catalog.clone(), archive: archive.clone(), build: "2".to_string() }));
        assert!(trial.told(1.0, stale).is_none());
        assert_eq!(trial.app.loadout.len(), 1, "stale reload must leave picks untouched");
        assert!(trial.app.banner.is_none());

        let fresh = Reply::Loaded(trial.app.load_gen, Ok(Loaded { archive_stamp: None, catalog: empty_fx_catalog, archive, build: "2".to_string() }));
        let _ = trial.told(2.0, fresh);
        assert!(trial.app.loadout.is_empty(), "reconciliation still removes retired pick");
        let banner = trial.app.banner.as_ref().expect("reviewable update banner shown");
        assert!(banner.compatibility && banner.text.contains("Axe") && banner.text.contains("Glow"), "{}", banner.text);
        let report = trial.app.compatibility_report().unwrap();
        assert_eq!(report.unreviewed_update_count(), 1);
        assert_eq!(report.patch_changes[0].pick.item_name, "Glow");
        assert_eq!(report.patch_changes[0].pick.hero_name, "Axe");
    }
}
