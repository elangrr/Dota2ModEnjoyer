use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::Catalog;
use dme_core::draft::{Rank, Role};
use dme_core::engine::Ready;
use dme_core::shop_builds::{self, ShopBuilds};
use eframe::egui;

use super::{App, Banner, STARTING_SECONDS, ShopBuildsKey, Tab, VERSION};
use crate::http;
use crate::status::{Busy, Tone};
use crate::update::{self, News, Updater};
use crate::views;
use crate::worker::{Failure, GameState, Job, Mend, Reply, Worker};

const PREWARM_HEROES: usize = 30;

pub(super) const MOST_MENDS: u32 = 2;

const MOST_READS_AGAIN: u32 = 3;

impl App {
    pub(super) fn listen(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if self.settings.shop_builds {
            self.builds.wanted(ctx);
        }
        while let Some(reply) = self.worker.as_ref().and_then(Worker::poll) {
            match reply {
                Reply::Loaded(generation, outcome) if generation != self.load_gen => {
                    let _ = outcome;
                }
                Reply::Loaded(generation, Ok(loaded)) => {
                    let rebuilt = self.cache_rebuild_gen.take() == Some(generation);
                    let archive_changed = self.archive.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &loaded.archive));
                    self.archive = Some(Arc::clone(&loaded.archive));
                    self.pending_load = false;
                    (self.texts, self.texts_coming) = (None, None);
                    self.clear_shop_builds_cache();
                    if archive_changed {
                        self.pictures.use_archive(loaded.archive);
                    }
                    self.archive_stamp = loaded.archive_stamp;
                    (self.read_at, self.reading_again) = (Some(loaded.build), false);
                    self.read_again.1 = 0;
                    self.take_catalog(loaded.catalog);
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
                    self.mend_after_an_update();
                }
                Reply::Game(game) => {
                    if self.game.is_none() && self.history.last_applied.is_none() && self.history.tests.is_empty()
                        && game.mods == dme_core::engine::ModState::On && game.package_is_current && !game.applied.is_empty()
                    {
                        let mut previous = dme_core::loadout::Loadout::from_picks(game.applied.iter().cloned());
                        previous.set_effects_for(game.effects_for.clone());
                        self.history.last_applied = Some(previous);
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
                        Ok(Mend::Back) => self.banner = Some(Banner::new(Tone::Good, tr!(Mended))),
                        Ok(Mend::Later) => {}
                        Ok(Mend::Normal(failure)) | Err(failure) => self.banner = Some(Banner::failure(failure)),
                    }
                }
                Reply::Played(Ok(played)) => {
                    self.busy = None;
                    self.history.success(&self.data_dir);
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
                    let had_shop_builds = std::mem::replace(&mut self.settings.shop_builds, false);
                    if had_shop_builds {
                        self.clear_shop_builds_cache();
                    }
                    let had_picks = !self.loadout.is_empty();
                    if had_picks {
                        self.loadout.put_away();
                        self.saved = self.loadout.clone();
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
                Ok(texts) => {
                    self.texts = Some(Arc::new(texts));
                    self.texts_coming = None;
                    self.clear_shop_builds_cache();
                    shop_builds_settled = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.texts = Some(Arc::new(GameTexts::default()));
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
            self.builds.wanted(ctx);
            self.read_texts(ctx);
            self.refresh_shop_builds_cache(ctx);
        } else {
            self.clear_shop_builds_cache();
        }
        if shop_builds_settled {
            self.mend_after_an_update();
        }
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
        if !http::spawn("shop builds", move || {
            let generated = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shop_builds::generate(&builds, &texts, rank, role)
            }))
            .unwrap_or_else(|_| ShopBuilds { tag: String::new(), files: Vec::new() });
            let _ = outbox.send(generated);
            ctx.request_repaint();
        }) {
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
        if !http::spawn("game texts", move || {
            let texts = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| GameTexts::read_in(&archive, &language))).unwrap_or_default();
            let _ = outbox.send(texts);
            ctx.request_repaint();
        }) {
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

    fn take_catalog(&mut self, catalog: Arc<Catalog>) {
        let before = self.loadout.clone();
        let gone = self.loadout.picks().iter().filter(|pick| catalog.settled(pick).is_none()).count();
        self.loadout.settle(|pick| catalog.settled(pick));
        if self.loadout != before {
            self.saved = self.loadout.clone();
            match gone {
                0 => {}
                1 => self.banner = Some(Banner::new(Tone::Plain, tr!(PickGone))),
                many => self.banner = Some(Banner::new(Tone::Plain, tr!(PicksGone, count = many))),
            }
            self.save_picks();
        }
        if let Some(target) = self.options.open.take() {
            self.open(&catalog, &target);
        }
        self.rarities_asked.clear();
        self.found = views::heroes::Found::default();
        self.catalog = Some(catalog);
    }

    pub(super) fn mend_after_an_update(&mut self) {
        if !self.settings.auto_mend {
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
        let has_mods = !self.loadout.is_empty() || shop_builds.is_some();
        match after_an_update(has_mods, catalog_is_new, given_up, tries) {
            AfterAnUpdate::Wait => {}
            AfterAnUpdate::PutBack => {
                self.mends = (game.build.clone(), tries + 1);
                self.busy = Some(Busy::Playing);
                let effects_for = self.loadout.effects_for().clone();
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
        let given_up = !self.reading_again && (self.load_failure.is_some() || read_again) && !catalog_is_new;
        (tries, catalog_is_new, given_up)
    }

    fn read_again_after_an_update(&mut self) {
        let (Some(game), Some(read_at)) = (&self.game, &self.read_at) else { return };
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
    use super::*;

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
}
