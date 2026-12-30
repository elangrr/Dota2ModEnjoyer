mod actions;
mod compatibility;
mod history;
mod chrome;
mod sheets;
mod setup;
mod sync;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use dme_core::apply::{self, Pick};
use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::{Catalog, Hero};
use dme_core::dota::DotaInstall;
use dme_core::draft::{Numbers, Rank, Role, Style};
use dme_core::engine::{self, Engine, ModState};
use dme_core::items;
use dme_core::loadout::Loadout;
use dme_core::share;
use dme_core::shop_builds::ShopBuilds;
use eframe::egui::{self, Align, Layout, Sense, Ui, vec2};

use crate::Options;
use crate::changelog;
use crate::crash;
use crate::glass;
use crate::lang;
use crate::numbers::{self, Fetcher};
use crate::pictures::Pictures;
use crate::presets::Presets;
use crate::report;
use crate::script::Script;
use crate::settings::{Settings, StartupTab};
use crate::status::{Busy, Facts, Tone};
use crate::support;
use crate::theme;
use crate::update::{self, Updater};
use crate::views::loadout::{Page, Row};
use crate::views::{self, dim, title_bar};
use crate::worker::{Failure, GameState, Job, Worker};

pub(crate) use actions::settled_picks;
use chrome::primary;
use sync::{MOST_MENDS, active_shop_builds};

pub const TITLE: &str = "Dota 2 Mod Enjoyer";

pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const SETTINGS_FILE: &str = "settings.json";
pub(super) const PRESETS_FILE: &str = "presets.json";
pub(super) const STARTING_SECONDS: f64 = 90.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Heroes,
    World,
    Picks,
    Draft,
    Builds,
}

impl From<StartupTab> for Tab {
    fn from(startup: StartupTab) -> Tab {
        match startup {
            StartupTab::Heroes => Tab::Heroes,
            StartupTab::Draft => Tab::Draft,
            StartupTab::Builds => Tab::Builds,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SettingsSection {
    General,
    Heroes,
    Play,
    Maintenance,
}

pub(super) enum Sheet {
    Setup(Box<setup::Panel>),
    Compatibility(compatibility::SheetState),
    Help,
    Settings {
        pool: views::settings::PoolState,
        section: SettingsSection,
        confirm_reset: bool,
    },
    Support,
    Share(ShareState),
}

impl Sheet {
    pub(super) fn settings(section: SettingsSection) -> Sheet {
        Sheet::Settings { pool: Default::default(), section, confirm_reset: false }
    }

    pub(super) fn share() -> Sheet {
        Sheet::Share(ShareState { text: String::new(), name: String::new(), just_opened: true, cached: None })
    }
}

pub(super) struct ShareState {
    pub text: String,
    pub name: String,
    pub just_opened: bool,
    pub cached: Option<ShareCached>,
}

pub(super) struct ShareCached {
    pub text: String,
    pub result: Result<ShareTaken, share::NotACode>,
}

#[derive(Clone)]
pub(super) struct ShareTaken {
    pub name: Option<String>,
    pub picks: Vec<Pick>,
    pub left_out: usize,
}

pub(super) struct Banner {
    pub tone: Tone,
    pub text: String,
    pub details: Option<String>,
    pub title: Option<String>,
    pub undo: Option<Loadout>,
    pub update: bool,
    pub compatibility: bool,
    pub sticky: bool,
    pub since: Option<f64>,
}

impl Banner {
    pub(super) fn new(tone: Tone, text: impl Into<String>) -> Banner {
        Banner { tone, text: text.into(), details: None, title: None, undo: None, update: false, compatibility: false, sticky: false, since: None }
    }

    pub(super) fn stays(&self) -> Option<f64> {
        if self.sticky || self.tone == Tone::Warn || self.details.is_some() || self.update {
            None
        } else if self.undo.is_some() {
            Some(12.0)
        } else {
            Some(7.0)
        }
    }

    pub(super) fn failure(failure: Failure) -> Banner {
        Banner { details: Some(failure.details), title: Some(failure.english), ..Banner::new(Tone::Warn, failure.sentence) }
    }

    pub(super) fn with_undo(text: String, before: Loadout) -> Banner {
        Banner { undo: Some(before), ..Banner::new(Tone::Plain, text) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShopBuildsKey {
    pub rank: Rank,
    pub role: Option<Role>,
    pub made: u64,
    pub patch_hash: u64,
}

impl ShopBuildsKey {
    pub(super) fn of(rank: Rank, role: Option<Role>, builds: &Builds) -> ShopBuildsKey {
        let mut patch_hash = views::FNV_OFFSET;
        views::fnv1a_bytes(&mut patch_hash, builds.patch.as_bytes());
        ShopBuildsKey { rank, role, made: builds.made, patch_hash }
    }
}

#[derive(Default)]
pub(super) struct FactsCache {
    key: Option<(u64, u64, String)>,
    in_game: bool,
    reach_nobody: bool,
}

impl FactsCache {
    pub(super) fn get(&mut self, loadout_rev: u64, game_rev: u64, shop_tag: &str, game: Option<&GameState>, loadout: &Loadout) -> (bool, bool) {
        if let Some((cached_loadout, cached_game, cached_tag)) = &self.key
            && *cached_loadout == loadout_rev
            && *cached_game == game_rev
            && cached_tag == shop_tag
        {
            return (self.in_game, self.reach_nobody);
        }
        let in_game = game.is_some_and(|game| game.shows(loadout.picks(), loadout.effects_for(), shop_tag));
        let reach_nobody = apply::reach_nobody(loadout.picks(), loadout.effects_for());
        self.key = Some((loadout_rev, game_rev, shop_tag.to_string()));
        self.in_game = in_game;
        self.reach_nobody = reach_nobody;
        (in_game, reach_nobody)
    }
}

fn finish_startup_frame(frames_drawn: &mut u8, data_dir: &Path, request_repaint: impl FnOnce(), clear_making_window: impl FnOnce()) {
    match *frames_drawn {
        0 => request_repaint(),
        1 => {
            let _ = std::fs::remove_file(data_dir.join(crate::TRYING_GLASS_FILE));
            clear_making_window();
        }
        _ => return,
    }
    *frames_drawn += 1;
}

struct Recovery {
    path: PathBuf,
    presets: bool,
    backup: bool,
    damaged: bool,
    error: String,
}

impl Recovery {
    fn new<T: serde::de::DeserializeOwned>(path: PathBuf, presets: bool, error: dme_core::Error) -> Self {
        let damaged = matches!(error, dme_core::Error::Format { .. });
        let backup = damaged && dme_core::fsutil::read_saved::<T>(&path.with_extension("previous.json")).is_ok_and(|v| v.is_some());
        Self { path, presets, backup, damaged, error: error.to_string() }
    }
}

struct NoSettings {
    look_at: f64,
    asked: Option<String>,
}

pub struct App {
    recovery: Option<Recovery>,
    no_settings: Option<NoSettings>,
    pub(super) options: Options,
    pub(super) data_dir: PathBuf,
    pub(super) settings: Settings,

    pub(super) engine: Option<Engine>,
    pub(super) worker: Option<Worker>,
    find_error: Option<String>,
    folder_text: String,

    pub(super) catalog: Option<Arc<Catalog>>,
    pub(super) load_failure: Option<Failure>,
    pub(super) load_gen: u64,
    pub(super) pending_load: bool,
    pub(super) cache_rebuild_gen: Option<u64>,
    pub(super) loadout: Loadout,
    pub(super) saved: Loadout,
    pub(super) loadout_rev: u64,
    pub(super) picks_changed: bool,
    pub(super) game: Option<GameState>,
    pub(super) game_rev: u64,
    pub(super) facts_cache: FactsCache,
    pub(super) busy: Option<Busy>,
    pub(super) starting_until: Option<f64>,
    pub(super) banner: Option<Banner>,
    close_when_done: bool,
    pub(super) tidy_tried: bool,
    pub(super) mends: (String, u32),
    pub(super) read_at: Option<String>,
    pub(super) archive_stamp: crate::worker::FileStamp,
    pub(super) reading_again: bool,
    pub(super) read_again: (String, u32),
    pub(super) ask_again_at: Option<f64>,

    pub(super) tab: Tab,
    pub(super) hero: Option<String>,
    hero_search: String,
    pub(super) found: views::heroes::Found,
    pub(super) presets: Presets,
    pub(super) preset_bar: views::picks::PresetBar,
    hero_row: Row,
    world_row: Row,
    pub(super) item_search: String,
    draft: views::draft::Draft,
    pub(super) numbers: Fetcher<Numbers>,
    lanes_asked: bool,
    build: views::builds::Chosen,
    pub(super) builds: Fetcher<Builds>,
    pub(super) texts: Option<Arc<GameTexts>>,
    pub(super) texts_coming: Option<Receiver<GameTexts>>,
    pub(super) shop_builds_cache: Option<(ShopBuildsKey, Arc<ShopBuilds>)>,
    pub(super) shop_builds_attempted: Option<ShopBuildsKey>,
    pub(super) shop_builds_coming: Option<(ShopBuildsKey, Receiver<ShopBuilds>)>,
    pub(super) archive: Option<Arc<dme_core::vpk::Archive>>,
    han_in: bool,
    pub(super) rarities_asked: BTreeSet<usize>,
    pub(super) sheet: Option<Sheet>,
    compatibility: compatibility::State,
    history: history::History,
    pub(super) whats_new: Option<Vec<changelog::Version>>,
    look: (theme::Theme, Option<egui::Theme>),
    backdrop: theme::Backdrop,
    frames_drawn: u8,
    pub(super) footer_top: f32,

    pub(super) updater: Option<Updater>,
    pub(super) start_again: bool,
    pub(super) restart_failed: bool,

    pub(super) pictures: Pictures,
    script: Option<Script>,
}

impl App {
    pub fn new(creation: &eframe::CreationContext<'_>, options: Options, settings: Settings, glass: bool) -> App {
        let ctx = &creation.egui_ctx;
        let data_dir = options.data_dir.clone().unwrap_or_else(engine::default_data_dir);
        let language = lang::current();
        let han = language.letters == lang::Letters::Han || options.game_language.as_deref().is_some_and(|game| game.contains("chinese"));
        let han_in = theme::install_fonts(ctx, han);
        theme::apply(ctx, settings.theme);
        let look = (settings.theme, ctx.system_theme());
        let backdrop = match options.screenshot.is_some() {
            true => theme::Backdrop::StandIn,
            false if glass && glass::frost(creation, !theme::is_day()) => theme::Backdrop::SeeThrough,
            false => {
                glass::set_dark_titlebar(creation, !theme::is_day());
                theme::Backdrop::Own
            }
        };
        let script = options.screenshot.clone().map(|shot| Script::new(options.steps.clone(), shot));
        update::clean_up();
        let updater = Updater::start(&options, ctx);
        let numbers = numbers::draft_numbers(&options, &data_dir);
        let builds = numbers::hero_builds(&options, &data_dir);
        let banner = crash::left_from_last_time(&data_dir)
            .map(|details| Banner::failure(Failure { sentence: tr!(ClosedLastTime).to_string(), english: tr_en!(ClosedLastTime).to_string(), details }));
        let no_settings = settings.unread.is_some().then_some(NoSettings { look_at: 0.0, asked: None });
        let mut app = App {
            options,
            data_dir,
            settings,
            engine: None,
            worker: None,
            find_error: None,
            folder_text: String::new(),
            catalog: None,
            load_failure: None,
            load_gen: 0,
            pending_load: false,
            cache_rebuild_gen: None,
            loadout: Loadout::default(),
            saved: Loadout::default(),
            loadout_rev: 0,
            picks_changed: false,
            game: None,
            game_rev: 0,
            facts_cache: FactsCache::default(),
            busy: None,
            starting_until: None,
            banner,
            close_when_done: false,
            tidy_tried: false,
            mends: (String::new(), 0),
            read_at: None,
            archive_stamp: None,
            reading_again: false,
            read_again: (String::new(), 0),
            ask_again_at: None,
            tab: Tab::Heroes,
            hero: None,
            hero_search: String::new(),
            found: views::heroes::Found::default(),
            presets: Presets::default(),
            recovery: None,
            no_settings,
            preset_bar: Default::default(),
            hero_row: Row::Sets,
            world_row: Row::Sets,
            item_search: String::new(),
            draft: views::draft::Draft::default(),
            numbers,
            lanes_asked: false,
            build: views::builds::Chosen::default(),
            builds,
            texts: None,
            texts_coming: None,
            shop_builds_cache: None,
            shop_builds_attempted: None,
            shop_builds_coming: None,
            archive: None,
            han_in,
            rarities_asked: BTreeSet::new(),
            sheet: None,
            compatibility: compatibility::State::default(),
            history: history::History::default(),
            whats_new: None,
            look,
            backdrop,
            frames_drawn: 0,
            footer_top: 0.0,
            updater,
            start_again: false,
            restart_failed: false,
            pictures: Pictures::new(ctx),
            script,
        };
        if app.no_settings.is_none() {
            app.begin(ctx);
        }
        app
    }

    fn begin(&mut self, ctx: &egui::Context) {
        let language = lang::initial(self.settings.language.as_deref(), theme::han_font().is_some());
        lang::choose(language.code);
        if language.letters == lang::Letters::Han && !self.han_in {
            self.han_in = theme::install_fonts(ctx, true);
        }
        let first_start = self.settings.language.replace(language.code.to_string()).is_none();
        let picture_only = self.options.screenshot.is_some();
        let before = version_before(self.options.updated_from.as_deref(), &self.settings, picture_only);
        self.whats_new = before.map(|before| changelog::since(&before, VERSION)).filter(|news| !news.is_empty());
        let updated = self.options.updated_from.as_deref().is_some_and(|before| before != VERSION);
        if updated && self.whats_new.is_none() && self.banner.is_none() {
            self.banner = Some(Banner::new(Tone::Good, tr!(AppUpdated, version = VERSION)));
        }
        if !picture_only {
            self.tab = Tab::from(self.settings.startup_tab);
        }
        let (found, last_found_changed) = resolve_dota(self.options.dota.as_deref(), &mut self.settings, DotaInstall::find);
        let mut persist_settings = last_found_changed && !picture_only;
        if self.whats_new.is_none() && !picture_only && (self.settings.seen_version.as_deref() != Some(VERSION) || first_start) {
            self.settings.seen_version = Some(VERSION.to_string());
            persist_settings = true;
        }
        if persist_settings {
            self.settings.save_at_the_start(&self.data_dir.join(SETTINGS_FILE));
        }
        match found {
            Ok(dota) => self.connect(dota, ctx),
            Err(error) => self.find_error = Some(crate::lang::words::error(&error, Path::new(""))),
        }
    }

    fn begin_without_settings(&mut self, ctx: &egui::Context) {
        if self.settings.read_again(&self.data_dir.join(SETTINGS_FILE)).is_err() {
            let shown = self.no_settings.as_ref().and_then(|waiting| waiting.asked.as_deref()).unwrap_or_default();
            if self.folder_text != shown {
                let folder = PathBuf::from(self.folder_text.trim().trim_matches('"'));
                if let Err(error) = DotaInstall::at(&folder) {
                    self.find_error = Some(crate::lang::words::error(&error, &folder));
                    return;
                }
                self.settings.dota_folder = Some(folder);
            }
            self.save_settings();
        }
        self.no_settings = None;
        self.begin(ctx);
        self.settings.changes_start_here();
    }

    fn connect(&mut self, dota: DotaInstall, ctx: &egui::Context) {
        let engine = Engine { dota, data_dir: self.data_dir.clone(), refuse_while_running: !self.options.ignore_running };
        self.engine = Some(engine.clone());
        self.recovery = None;
        self.loadout = match engine.loadout() {
            Ok(value) => value,
            Err(error) => {
                self.recovery = Some(Recovery::new::<Loadout>(engine.loadout_file(), false, error));
                return;
            }
        };
        let path = self.data_dir.join(PRESETS_FILE);
        self.presets = match Presets::load(&path) {
            Ok(value) => value,
            Err(error) => {
                self.recovery = Some(Recovery::new::<Presets>(path, true, error));
                return;
            }
        };
        self.history = history::History::open(&self.data_dir, &self.loadout);
        self.compatibility.open(&self.data_dir);
        self.saved = self.loadout.clone();
        self.loadout_rev = self.loadout_rev.wrapping_add(1);
        let never_saved = self.loadout != Loadout::default() && !engine.loadout_file().exists();
        let worker = Worker::start(engine.clone(), ctx.clone());
        self.worker = Some(worker);
        self.send_load();
        self.find_error = None;
        if never_saved {
            self.save_picks();
        }
    }

    pub(super) fn send_load(&mut self) {
        self.send_load_with(false);
    }

    pub(super) fn send_load_fresh(&mut self) {
        self.send_load_with(true);
    }

    fn send_load_with(&mut self, force_fresh: bool) {
        let Some(worker) = &self.worker else { return };
        self.load_gen = self.load_gen.wrapping_add(1);
        self.pending_load = true;
        worker.send(Job::Load {
            ui_language: lang::current(),
            game_language: self.game_language().to_string(),
            generation: self.load_gen,
            force_fresh,
        });
    }

    pub(super) fn game_language(&self) -> &str {
        self.options.game_language.as_deref().unwrap_or(lang::current().game)
    }

    pub(crate) fn offered_languages(&self) -> Vec<&'static lang::Language> {
        let han = self.han_in || theme::han_font().is_some();
        lang::LANGUAGES.iter().copied().filter(|language| language.letters != lang::Letters::Han || han).collect()
    }

    pub(crate) fn use_language(&mut self, ctx: &egui::Context, code: &str) {
        let Some(language) = lang::by_code(code) else { return };
        lang::choose(language.code);
        self.settings.language = Some(language.code.to_string());
        self.save_settings();
        if language.letters == lang::Letters::Han && !self.han_in {
            self.han_in = theme::install_fonts(ctx, true);
        }
        self.numbers.refresh_language();
        self.builds.refresh_language();
        (self.texts, self.texts_coming) = (None, None);
        self.clear_shop_builds_cache();
        self.send_load();
    }

    fn go(&mut self, open: views::Open) {
        match open.hero {
            Some(hero) => {
                self.tab = Tab::Heroes;
                self.hero = Some(hero);
                self.hero_row = open.row;
            }
            None => {
                self.tab = Tab::World;
                self.world_row = open.row;
            }
        }
        self.hero_search.clear();
        self.item_search = open.search;
    }

    pub(super) fn open(&mut self, catalog: &Catalog, target: &str) {
        let mut parts = target.split(':');
        let row = |slot: Option<&str>| match slot {
            None | Some("sets") => Row::Sets,
            Some(slot) => Row::Slot(slot.to_string()),
        };
        match parts.next() {
            Some("world") => {
                self.tab = Tab::World;
                self.world_row = row(parts.next());
            }
            Some("hero") => {
                self.tab = Tab::Heroes;
                let id = parts.next().map(items::hero_id).filter(|id| catalog.hero(id).is_some());
                self.hero_row = row(parts.next());
                self.hero = id;
            }
            Some("picks") => self.tab = Tab::Picks,
            Some("draft") => self.tab = Tab::Draft,
            Some("builds") => {
                self.tab = Tab::Builds;
                let hero = parts.next().map(items::hero_id).filter(|id| catalog.any_hero(id).is_some());
                let role = parts.next().and_then(|wanted| Role::ALL.into_iter().find(|role| role.name().to_lowercase().starts_with(&wanted.to_lowercase())));
                if let Some(hero) = hero {
                    self.build.set(&hero, role);
                }
            }
            Some("setup") => self.open_setup(false),
            Some("compatibility") => self.open_compatibility(None),
            Some("history") => self.open_setup(true),
            Some("help") => self.sheet = Some(Sheet::Help),
            Some("settings") => self.sheet = Some(Sheet::settings(SettingsSection::General)),
            Some("support") => self.sheet = Some(Sheet::Support),
            Some("share") => self.sheet = Some(Sheet::share()),
            _ => {}
        }
    }

    pub(super) fn facts(&mut self, ctx: &egui::Context) -> Facts {
        let now = ctx.input(|input| input.time);
        let shop_tag = active_shop_builds(
            self.settings.shop_builds,
            self.shop_builds_cache.as_ref(),
            self.builds.get().map(Arc::as_ref),
            self.settings.draft_rank,
            self.settings.draft_role,
        )
        .map_or("", |sb| sb.tag.as_str());
        let (in_game, reach_nobody) = self.facts_cache.get(
            self.loadout_rev,
            self.game_rev,
            shop_tag,
            self.game.as_ref(),
            &self.loadout,
        );
        let has_shop_builds = !shop_tag.is_empty();
        let shop_builds_loading = self.shop_builds_loading();
        let (running, mods) = match &self.game {
            Some(game) => (game.running && !self.options.ignore_running, game.mods.clone()),
            None => (false, ModState::Off),
        };
        let half_undone = mods.is_half_undone();
        let may_write = self.options.screenshot.is_none() || self.options.dota.is_some();
        let undone = self.mends_by_itself()
            && self.game.as_ref().is_some_and(|game| {
                let (tries, _, given_up) = self.mend_tries(game);
                (half_undone || game.undone) && tries < MOST_MENDS && !given_up && may_write
            });
        Facts {
            loaded: self.catalog.is_some(),
            load_failed: self.load_failure.is_some(),
            busy: self.busy,
            starting: !running && self.starting_until.is_some_and(|until| now < until),
            running,
            mods,
            picks: self.loadout.len(),
            away: self.loadout.is_put_away(),
            in_game,
            reach_nobody,
            half_undone,
            undone,
            steam_busy: self.game.as_ref().is_some_and(|game| game.steam_busy),
            shop_builds: has_shop_builds,
            shop_builds_loading,
        }
    }

    fn close_politely(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested()) && self.busy.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_when_done = true;
        }
        if self.close_when_done && self.busy.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn modal_open(&self) -> bool {
        !self.settings.notice_accepted || !self.settings.tour_seen || self.whats_new.is_some() || self.sheet.is_some()
    }

    fn type_to_search(&mut self, ctx: &egui::Context) {
        if self.catalog.is_none() || self.modal_open() {
            return;
        }
        let search = match self.tab {
            Tab::Picks => {
                if !self.loadout.is_empty() {
                    self.preset_bar.type_to_search(ctx);
                }
                return;
            }
            Tab::Heroes if self.hero.is_none() => &mut self.hero_search,
            Tab::Draft => &mut self.draft.search,
            Tab::Builds => &mut self.build.search,
            _ => &mut self.item_search,
        };
        views::type_to_search(ctx, search);
    }

    fn run_script(&mut self, ctx: &egui::Context) {
        let loaded = self.engine.is_none() || self.catalog.is_some() || self.load_failure.is_some() || self.recovery.is_some();
        let asking = self.updater.as_ref().is_some_and(|updater| updater.is_working() && !updater.is_fetching());
        let updating = asking || self.start_again;
        let settled = loaded
            && !matches!(&self.sheet, Some(Sheet::Setup(panel)) if panel.waiting())
            && self.busy.is_none()
            && self.pictures.loading() == 0
            && !updating
            && !self.numbers.is_fetching()
            && !self.builds.is_fetching()
            && self.texts_coming.is_none()
            && self.shop_builds_coming.is_none();
        if let Some(script) = &mut self.script {
            script.advance(ctx, settled);
        }
    }

    pub(super) fn copy(&self, ctx: &egui::Context, text: &str) {
        match self.options.screenshot {
            Some(_) => {
                let _ = std::fs::write(self.data_dir.join("copied.txt"), text);
            }
            None => ctx.copy_text(text.to_string()),
        }
    }

    pub(super) fn open_page(&self, address: &str) -> bool {
        match self.options.screenshot {
            Some(_) => std::fs::write(self.data_dir.join("opened.txt"), address).is_ok(),
            None => support::open(address),
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        let Some(catalog) = self.catalog.clone() else {
            return self.loading(ui);
        };
        match self.tab {
            Tab::World => self.world_page(ui, &catalog),
            Tab::Draft => self.draft_page(ui, &catalog),
            Tab::Builds => self.builds_page(ui, &catalog),
            Tab::Picks => {
                let can_apply = self.facts(ui.ctx()).can_play();
                let answer = views::picks::show(ui, &catalog, &mut self.loadout, &mut self.pictures, &self.presets, &mut self.preset_bar, self.game.as_ref(), can_apply);
                if answer.history {
                    self.open_setup(true);
                } else if answer.apply {
                    self.play(false);
                }
                self.picks_changed |= answer.changed;
                if answer.save {
                    self.save_preset(None);
                } else if let Some(place) = answer.replace_preset {
                    self.save_preset(Some(place));
                } else if let Some((place, name)) = answer.rename_preset {
                    self.rename_preset(place, &name);
                } else if let Some(preset) = answer.item_preset {
                    self.use_item_preset(&catalog, preset);
                } else if let Some(place) = answer.use_preset {
                    self.use_preset(&catalog, place);
                } else if let Some(place) = answer.forget_preset {
                    self.forget_preset(place);
                } else if answer.share {
                    let picks = self.loadout.picks().to_vec();
                    self.share(ui.ctx(), None, &picks, tr!(SharedMine, count = picks.len()));
                } else if let Some(preset) = answer.share_preset.and_then(|place| self.presets.all().get(place)).cloned() {
                    self.share(ui.ctx(), Some(&preset.name), &preset.picks, tr!(SharedPreset, name = preset.name));
                } else if answer.take_code {
                    self.sheet = Some(Sheet::share());
                }
                if let Some(open) = answer.open {
                    self.go(open);
                } else if answer.browse_heroes {
                    self.tab = Tab::Heroes;
                    self.hero = None;
                    self.hero_search.clear();
                    self.item_search.clear();
                }
            }
            Tab::Heroes => match self.hero.as_deref().and_then(|id| catalog.hero(id)) {
                Some(hero) => self.hero_page(ui, &catalog, hero),
                None => {
                    let mut compact = self.settings.compact_heroes;
                    let clicked = views::heroes::show(ui, &catalog, &self.loadout, &mut self.pictures, &mut self.hero_search, &mut self.found, &mut compact);
                    if compact != self.settings.compact_heroes {
                        self.settings.compact_heroes = compact;
                        self.save_settings();
                    }
                    if let Some(open) = clicked && !self.modal_open() {
                        self.go(open);
                    }
                }
            },
        }
    }

    fn recover_choices(&mut self, ui: &mut Ui) {
        let Some(problem) = self.recovery.as_ref() else { return };
        let mut action = None;
        let mut retry = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.23).max(0.0));
            ui.set_max_width(510.0);
            ui.label(theme::title(if problem.presets { tr!(UnreadablePresets) } else { tr!(UnreadablePicks) }, 22.0));
            ui.add_space(10.0);
            if problem.damaged {
                ui.label(tr!(KeepDamaged));
                ui.add_space(16.0);
                if problem.backup && ui.add(primary(tr!(UsePrevious))).clicked() {
                    action = Some(true);
                }
                if ui.button(tr!(StartEmpty)).clicked() {
                    action = Some(false);
                }
            }
            ui.add_space(8.0);
            retry = ui.button(tr!(TryAgain)).clicked();
            if ui.button(tr!(OpenDataFolder)).clicked() {
                self.open_folder(&self.data_dir);
            }
            if !problem.damaged {
                ui.label(dim(report::without_the_profile(&problem.error)).small());
            }
        });
        if let Some(previous) = action {
            let result = if problem.presets {
                dme_core::fsutil::recover_saved::<Presets>(&problem.path, previous)
            } else {
                dme_core::fsutil::recover_saved::<Loadout>(&problem.path, previous)
            };
            if let Err(error) = result {
                self.banner = Some(Banner::new(Tone::Warn, crate::lang::words::error(&error, Path::new(""))));
                return;
            }
            retry = true;
        }
        if retry && let Some(engine) = &self.engine {
            self.connect(engine.dota.clone(), ui.ctx());
        }
    }

    fn without_settings(&mut self, ui: &mut Ui) {
        let asked = self.no_settings.as_ref().is_some_and(|waiting| waiting.asked.is_some());
        let mut go_on = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.23).max(0.0));
            if !asked {
                ui.spinner();
                return;
            }
            ui.set_max_width(560.0);
            ui.label(theme::title(tr!(UnreadableSettings), 22.0));
            ui.add_space(10.0);
            ui.label(tr!(UnreadableSettingsHow));
            ui.add_space(10.0);
            ui.add(egui::TextEdit::singleline(&mut self.folder_text).desired_width(560.0));
            if let Some(error) = &self.find_error {
                ui.label(dim(error));
            }
            ui.add_space(16.0);
            go_on = ui.add(primary(tr!(GoOnWithDefaults))).clicked();
            ui.add_space(8.0);
            if ui.button(tr!(OpenDataFolder)).clicked() {
                self.open_folder(&self.data_dir);
            }
            if let Some(why) = &self.settings.unread {
                ui.label(dim(report::without_the_profile(why)).small());
            }
        });
        if go_on {
            self.begin_without_settings(ui.ctx());
        }
    }

    fn loading(&mut self, ui: &mut Ui) {
        let (mut copy_details, mut report) = (false, false);
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.3).max(0.0));
            let Some(failure) = &self.load_failure else {
                ui.spinner();
                ui.label(dim(tr!(ReadingFiles)));
                return;
            };
            ui.label(theme::title(tr!(NotReadTitle), 20.0));
            ui.add_space(4.0);
            ui.label(tr!(NotReadWhy));
            ui.add_space(10.0);
            let again = ui.add(primary(tr!(TryAgain))).clicked();
            ui.add_space(16.0);
            ui.label(dim(&failure.sentence).small());
            copy_details = ui.button(tr!(CopyDetails)).on_hover_text(tr!(CopyHint)).clicked();
            report = ui.button(tr!(ReportThis)).on_hover_text(tr!(ReportHint)).clicked();
            if again {
                self.load_failure = None;
                if self.worker.is_none()
                    && let Some(engine) = &self.engine
                {
                    self.worker = Some(Worker::start(engine.clone(), ui.ctx().clone()));
                }
                self.send_load();
            }
        });
        let Some(details) = self.load_failure.as_ref().map(|failure| failure.details.clone()).filter(|_| copy_details || report) else { return };
        if copy_details {
            self.copy(ui.ctx(), &report::without_the_profile(&details));
        }
        if report {
            self.open_page(&report::address("The game's files could not be read", Some(&details)));
        }
    }

    fn hero_page(&mut self, ui: &mut Ui, catalog: &Catalog, hero: &Hero) {
        let hero_id = Some(hero.id.as_str());
        let mut share_hero = false;
        ui.horizontal(|ui| {
            if ui.button(tr!(AllHeroes)).clicked() {
                self.hero = None;
                self.item_search.clear();
            }
            ui.add_space(6.0);
            let (portrait, _) = ui.allocate_exact_size(vec2(78.0, 44.0), Sense::hover());
            views::tiles::fill_with(ui.painter(), &mut self.pictures, hero.picture.as_deref(), portrait, 9, 1.0);
            ui.add_space(4.0);
            let body_font = egui::FontId::proportional(theme::BODY);
            let btn_pad = ui.spacing().button_padding.x * 2.0 + 6.0;
            let reset_w = ui.painter().layout_no_wrap(tr!(ResetHero).to_string(), body_font.clone(), theme::text()).size().x + btn_pad;
            let share_w = ui.painter().layout_no_wrap(tr!(Share).to_string(), body_font, theme::text()).size().x + btn_pad;
            let right_reserve = reset_w + share_w + ui.spacing().item_spacing.x * 2.0 + 8.0;
            let text_room = (ui.available_width() - right_reserve).max(60.0);
            let name_galley = views::widgets::ellipsized_galley(ui.painter(), hero.name.as_str(), theme::heavy(22.0), theme::text(), text_room, 1);
            let attr_galley = hero
                .attribute
                .map(|attr| views::widgets::ellipsized_galley(ui.painter(), crate::lang::words::attribute(attr), egui::FontId::proportional(theme::SMALL), theme::text_dim(), text_room, 1));
            let name_h = name_galley.size().y;
            let text_h = name_h + attr_galley.as_ref().map_or(0.0, |g| g.size().y + 1.0);
            let (text_rect, text_resp) = ui.allocate_exact_size(vec2(text_room, 44.0), Sense::hover());
            let top = text_rect.center().y - text_h / 2.0;
            let cut = name_galley.elided;
            ui.painter().galley(egui::pos2(text_rect.left(), top), name_galley, theme::text());
            if let Some(attr) = attr_galley {
                ui.painter().galley(egui::pos2(text_rect.left(), top + name_h + 1.0), attr, theme::text_dim());
            }
            if cut {
                text_resp.on_hover_text(&hero.name);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let any = self.loadout.of(hero_id).next().is_some();
                let reset = ui.add_enabled(any, egui::Button::new(tr!(ResetHero)));
                if reset.on_hover_text(tr!(ResetHeroHint)).clicked() {
                    self.loadout.clear_owner(hero_id);
                    self.picks_changed = true;
                }
                let share = ui.add_enabled(any, egui::Button::new(tr!(Share)));
                share_hero = share.on_hover_text(tr!(ShareHint)).on_disabled_hover_text(tr!(ShareHeroFirst)).clicked();
            });
        });
        if share_hero {
            let picks: Vec<Pick> = self.loadout.of(hero_id).cloned().collect();
            let said = tr!(SharedHero, hero = hero.name, count = picks.len());
            self.share(ui.ctx(), Some(&hero.name), &picks, said);
        }
        ui.add_space(8.0);
        let global_trail = catalog.slot(None, dme_core::trails::SLOT).map(|trail_slot| {
            let picked = self
                .loadout
                .get(None, dme_core::trails::SLOT)
                .and_then(|pick| Some((pick, trail_slot.entry(&pick.item)?)));
            views::loadout::GlobalTrail {
                name: picked.map(|(pick, entry)| views::loadout::in_words(trail_slot, pick, entry).0),
                color: picked.and_then(|(pick, entry)| views::loadout::trail_color(entry, pick.style)),
            }
        });
        let page = Page {
            hero: Some(hero),
            slots: &hero.slots,
            loadout: &mut self.loadout,
            pictures: &mut self.pictures,
            row: &mut self.hero_row,
            search: &mut self.item_search,
            rarities: &catalog.rarities,
            asked: &mut self.rarities_asked,
            english: &catalog.english,
            global_trail,
        };
        let answer = views::loadout::show(ui, page);
        self.picks_changed |= answer.changed;
        if let Some(open) = answer.open {
            self.go(open);
        }
    }

    fn world_page(&mut self, ui: &mut Ui, catalog: &Catalog) {
        let any = self.loadout.of(None).next().is_some();
        let mut reset = false;
        title_bar(ui, tr!(TheWorld), None, None, |ui| {
            let button = ui.add_enabled(any, egui::Button::new(tr!(ResetWorld)));
            reset = button.on_hover_text(tr!(ResetWorldHint)).clicked();
            let current = self.loadout.effects_for();
            let heroes = catalog.all_heroes();
            let (total, count) = (heroes.len(), heroes.iter().filter(|hero| current.reaches(&hero.id, self.loadout.picks())).count());
            let scope = ui.button(tr!(WorldScope, count, total));
            let mut choice = None;
            let mut popup = egui::Popup::from_toggle_button_response(&scope).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            let (ctx, id) = (ui.ctx().clone(), popup.get_id());
            let list_open = id.with("list open");
            if ctx.data_mut(|data| data.remove_temp::<bool>(list_open)).is_some() && ctx.read_response(id).is_some() {
                popup = popup.open(true);
            }
            let shown = popup.show(|ui| {
                ui.set_width(330.0);
                ui.label(views::dim(tr!(ScopeNote)).small());
                ui.separator();
                egui::ScrollArea::vertical().max_height(290.0).min_scrolled_height(290.0).show(ui, |ui| {
                    choice = views::settings::effects_for(ui, Some(catalog), current);
                });
            });
            if shown.is_some_and(|shown| choice.is_some() || !shown.response.should_close()) {
                if !egui::Popup::is_any_open(&ctx) {
                    egui::Popup::open_id(&ctx, id);
                } else if !egui::Popup::is_id_open(&ctx, id) {
                    ctx.data_mut(|data| data.insert_temp(list_open, true));
                }
            }
            if let Some(scope) = choice {
                self.loadout.set_effects_for(scope);
                self.picks_changed = true;
            }
        });
        if reset {
            self.loadout.clear_owner(None);
            self.picks_changed = true;
        }
        ui.add_space(4.0);
        let page = Page {
            hero: None,
            slots: &catalog.world,
            loadout: &mut self.loadout,
            pictures: &mut self.pictures,
            row: &mut self.world_row,
            search: &mut self.item_search,
            rarities: &catalog.rarities,
            asked: &mut self.rarities_asked,
            english: &catalog.english,
            global_trail: None,
        };
        let answer = views::loadout::show(ui, page);
        self.picks_changed |= answer.changed;
        if let Some(open) = answer.open {
            self.go(open);
        }
    }

    fn draft_page(&mut self, ui: &mut Ui, catalog: &Catalog) {
        self.numbers.wanted(ui.ctx());
        let numbers = self.numbers.get().cloned();
        let lanes_missing = numbers.as_ref().is_some_and(|numbers| !numbers.has_lanes());
        if self.settings.draft_style == Style::Lane && lanes_missing && !self.numbers.is_fetching() && !std::mem::replace(&mut self.lanes_asked, true) {
            self.numbers.fetch(ui.ctx());
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let view = views::draft::View {
            catalog,
            pictures: &mut self.pictures,
            draft: &mut self.draft,
            numbers: numbers.as_deref(),
            fetching: self.numbers.is_fetching(),
            failure: self.numbers.failure(),
            rank: self.settings.draft_rank,
            role: self.settings.draft_role,
            style: self.settings.draft_style,
            mode: self.settings.draft_mode,
            mine: &self.settings.draft_heroes,
            all_heroes: self.settings.draft_all_heroes,
            now,
        };
        let answer = views::draft::show(ui, view);
        if answer.rank.is_some() || answer.role.is_some() || answer.style.is_some() || answer.mode.is_some() || answer.all_heroes.is_some() {
            self.settings.draft_rank = answer.rank.unwrap_or(self.settings.draft_rank);
            self.settings.draft_role = answer.role.unwrap_or(self.settings.draft_role);
            self.settings.draft_style = answer.style.unwrap_or(self.settings.draft_style);
            self.settings.draft_mode = answer.mode.unwrap_or(self.settings.draft_mode);
            self.settings.draft_all_heroes = answer.all_heroes.unwrap_or(self.settings.draft_all_heroes);
            self.save_settings();
        }
        if let Some(line) = answer.suggest {
            self.copy(ui.ctx(), &line);
            self.banner = Some(Banner::new(Tone::Good, tr!(CopiedForTeam, line)));
        }
        if answer.open_pool {
            self.sheet = Some(Sheet::settings(SettingsSection::Heroes));
        }
        if answer.try_again || self.draft.take_refresh() {
            self.numbers.refresh(ui.ctx());
        }
        if answer.copy_details
            && let Some(failure) = self.numbers.failure()
        {
            self.copy(ui.ctx(), &report::without_the_profile(&failure.details));
        }
        if answer.open_source {
            self.open_source();
        }
        if let Some((hero, role, for_enemy)) = answer.to_build {
            self.build.set_from_draft(&hero, Some(role), for_enemy);
            self.tab = Tab::Builds;
        }
    }

    fn open_source(&mut self) {
        if !self.open_page(views::widgets::SOURCE_PAGE) {
            self.banner = Some(Banner::new(Tone::Plain, tr!(PageNotOpened, address = views::widgets::SOURCE_PAGE)));
        }
    }

    fn builds_page(&mut self, ui: &mut Ui, catalog: &Catalog) {
        self.builds.wanted(ui.ctx());
        self.read_texts(ui.ctx());
        if self.build.hero.is_none()
            && let Some((hero, role)) = self.draft.own_hero(self.settings.draft_role)
        {
            let hero = hero.to_string();
            self.build.set_from_draft(&hero, Some(role), false);
        }
        let (builds, texts) = (self.builds.get().cloned(), self.texts.clone());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let (enemies, lane_partner, lane_opponents) = match self.build.hero.as_deref() {
            Some(hero) => {
                let active_role = builds
                    .as_deref()
                    .and_then(|b| self.build.role_of(&b.roles(hero, self.settings.draft_rank)))
                    .or(self.build.role)
                    .or(self.settings.draft_role)
                    .unwrap_or(Role::Carry);
                self.draft.matchup_context(hero, active_role, self.build.for_enemy)
            }
            None => (Vec::new(), None, Vec::new()),
        };
        if (!enemies.is_empty() || lane_partner.is_some() || !lane_opponents.is_empty()) && self.numbers.get().is_none() {
            self.numbers.wanted(ui.ctx());
        }
        let numbers = self.numbers.get().cloned();
        let shop_builds_synced = self.shop_builds_in_game();
        let drafted_heroes = if self.build.hero.is_none() { self.draft.picked() } else { Vec::new() };
        let view = views::builds::View {
            catalog,
            pictures: &mut self.pictures,
            chosen: &mut self.build,
            builds: builds.as_deref(),
            fetching: self.builds.is_fetching(),
            failure: self.builds.failure(),
            texts: texts.as_deref(),
            numbers: numbers.as_deref(),
            rank: self.settings.draft_rank,
            enemies: &enemies,
            lane_partner: lane_partner.as_deref(),
            lane_opponents: &lane_opponents,
            shop_builds: self.settings.shop_builds,
            shop_builds_synced,
            shop_builds_role: self.settings.draft_role,
            drafted_heroes: &drafted_heroes,
            pool_heroes: &self.settings.draft_heroes,
            now,
        };
        let answer = views::builds::show(ui, view);
        if answer.rank.is_some() || answer.shop_builds.is_some() {
            self.settings.draft_rank = answer.rank.unwrap_or(self.settings.draft_rank);
            self.settings.shop_builds = answer.shop_builds.unwrap_or(self.settings.shop_builds);
            self.save_settings();
        }
        if answer.try_again || self.build.take_refresh() {
            self.builds.refresh(ui.ctx());
        }
        if answer.copy_details
            && let Some(failure) = self.builds.failure()
        {
            self.copy(ui.ctx(), &report::without_the_profile(&failure.details));
        }
        if answer.open_source {
            self.open_source();
        }
        if answer.back_to_draft {
            self.tab = Tab::Draft;
        }
        if let Some(summary) = answer.copy_build {
            self.copy(ui.ctx(), &summary);
            self.banner = Some(Banner::new(Tone::Good, tr!(BuildCopied)));
        }
    }

    fn find_dota(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::new().inner_margin(egui::Margin::same(24));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.25).max(0.0));
                ui.label(theme::title(tr!(NotFoundTitle), 24.0));
                ui.add_space(6.0);
                ui.label(dim(tr!(NotFoundHow)));
                ui.add_space(10.0);
                let hint = r"C:\Program Files (x86)\Steam\steamapps\common\dota 2 beta";
                let typed = ui.add(egui::TextEdit::singleline(&mut self.folder_text).hint_text(hint).desired_width(560.0));
                let entered = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.add_space(6.0);
                if entered || ui.add(primary(tr!(UseFolder))).clicked() {
                    let folder = PathBuf::from(self.folder_text.trim().trim_matches('"'));
                    match DotaInstall::at(&folder) {
                        Ok(dota) => {
                            self.settings.dota_folder = Some(folder);
                            self.save_settings();
                            self.connect(dota, ui.ctx());
                        }
                        Err(error) => self.find_error = Some(crate::lang::words::error(&error, &folder)),
                    }
                }
                if let Some(error) = &self.find_error {
                    ui.add_space(8.0);
                    ui.label(dim(error));
                }
            });
        });
    }
    pub(super) fn apply_theme(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.look = (self.settings.theme, ctx.system_theme());
        theme::apply(ctx, self.settings.theme);
        match self.backdrop {
            theme::Backdrop::SeeThrough => {
                glass::frost(frame, !theme::is_day());
            }
            theme::Backdrop::Own => glass::set_dark_titlebar(frame, !theme::is_day()),
            theme::Backdrop::StandIn => {}
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(script) = &mut self.script {
            script.feed(raw_input);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        match self.backdrop {
            theme::Backdrop::SeeThrough => [0.0; 4],
            _ => theme::background().to_normalized_gamma_f32(),
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let look = (self.settings.theme, ctx.system_theme());
        if look != self.look {
            self.apply_theme(ctx, frame);
        }
        self.listen(ctx);
        self.start_the_new_version(ctx);
        self.close_politely(ctx);
        self.run_script(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.pictures.begin_frame();
        theme::paint_backdrop(&ui.ctx().layer_painter(egui::LayerId::background()), ui.ctx().content_rect(), self.backdrop);
        if self.no_settings.is_some() {
            egui::CentralPanel::default().show(ui, |ui| self.without_settings(ui));
            self.footer_top = ui.ctx().content_rect().bottom();
            self.message(ui.ctx());
        } else if self.recovery.is_some() {
            egui::CentralPanel::default().show(ui, |ui| self.recover_choices(ui));
            self.footer_top = ui.ctx().content_rect().bottom();
            self.message(ui.ctx());
        } else if self.engine.is_none() {
            self.find_dota(ui);
            self.footer_top = ui.ctx().content_rect().bottom();
            self.message(ui.ctx());
        } else {
            self.type_to_search(ui.ctx());
            self.nav(ui, frame);
            self.footer(ui);
            let pad = if ui.available_width() >= 900.0 { 20 } else { 12 };
            let panel_frame = egui::Frame::new().inner_margin(egui::Margin { left: pad, right: pad, top: pad, bottom: 6 });
            egui::CentralPanel::default().frame(panel_frame).show(ui, |ui| self.content(ui));
            if std::mem::take(&mut self.picks_changed) {
                self.picks_were_changed();
            }
            self.message(ui.ctx());
            if !self.settings.notice_accepted {
                self.notice(ui.ctx());
            } else if !self.settings.tour_seen {
                self.tour(ui.ctx());
            } else if self.whats_new.is_some() {
                self.whats_new_sheet(ui.ctx());
            } else if self.sheet.is_some() {
                self.show_sheet(ui.ctx());
            }
        }
        self.pictures.end_frame();
        finish_startup_frame(
            &mut self.frames_drawn,
            &self.data_dir,
            || ui.ctx().request_repaint(),
            || crash::making_window(false),
        );
    }
}

fn resolve_dota(
    cli_dota: Option<&Path>,
    settings: &mut Settings,
    find: impl FnOnce() -> dme_core::Result<DotaInstall>,
) -> (dme_core::Result<DotaInstall>, bool) {
    if let Some(folder) = cli_dota {
        return (DotaInstall::at(folder), false);
    }
    if let Some(folder) = &settings.dota_folder
        && let Ok(install) = DotaInstall::at(folder)
    {
        return (Ok(install), false);
    }
    if let Some(cached) = &settings.last_found_dota
        && let Ok(install) = DotaInstall::at(cached)
    {
        return (Ok(install), false);
    }
    match find() {
        Ok(install) => {
            let changed = settings.last_found_dota.as_deref() != Some(install.root());
            if changed {
                settings.last_found_dota = Some(install.root().to_path_buf());
            }
            (Ok(install), changed)
        }
        Err(error) => (Err(error), false),
    }
}

fn version_before(updated_from: Option<&str>, settings: &Settings, picture_only: bool) -> Option<String> {
    if let Some(before) = updated_from {
        return Some(before.to_string());
    }
    if picture_only || !settings.notice_accepted {
        return None;
    }
    Some(settings.seen_version.clone().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use dme_core::apply::EffectsFor;
    use dme_core::shop_builds::ShopBuilds;

    use super::*;

    fn fake_dota(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join(r"game\bin\win64")).unwrap();
        std::fs::write(dir.join(r"game\bin\win64\dota2.exe"), b"").unwrap();
        dir
    }

    fn game_showing(picks: Vec<Pick>, effects_for: EffectsFor, shop_builds_tag: &str) -> GameState {
        GameState {
            running: false,
            mods: ModState::On,
            applied: picks,
            effects_for,
            package_is_current: true,
            steam_busy: false,
            build: "7035".to_string(),
            archive_stamp: None,
            undone: false,
            shop_builds_tag: shop_builds_tag.to_string(),
        }
    }

    #[test]
    fn what_is_new_is_said_since_the_version_the_player_had_before() {
        let used = Settings { notice_accepted: true, tour_seen: true, ..Settings::default() };
        assert_eq!(version_before(Some("0.2.2"), &used, false).as_deref(), Some("0.2.2"));
        assert_eq!(version_before(Some("0.2.2"), &used, true).as_deref(), Some("0.2.2"), "a picture of it can be taken");
        let seen = Settings { seen_version: Some("0.2.3".to_string()), ..used.clone() };
        assert_eq!(version_before(None, &seen, false).as_deref(), Some("0.2.3"));
        assert_eq!(version_before(None, &used, false).as_deref(), Some(""));
        assert_eq!(version_before(None, &Settings::default(), false), None);
        assert_eq!(version_before(None, &used, true), None);
    }

    #[test]
    fn startup_frame_gate_keeps_glass_recovery_armed_on_frame_1_and_clears_on_frame_2() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join(crate::TRYING_GLASS_FILE);
        std::fs::write(&marker, b"1").unwrap();

        let (mut frames_drawn, mut repaints, mut cleared) = (0u8, 0u32, 0u32);
        finish_startup_frame(&mut frames_drawn, dir.path(), || repaints += 1, || cleared += 1);
        assert_eq!((frames_drawn, repaints, cleared), (1, 1, 0));
        assert!(marker.exists(), "marker must stay on disk until Frame 1 paints and swaps");

        finish_startup_frame(&mut frames_drawn, dir.path(), || repaints += 1, || cleared += 1);
        assert_eq!((frames_drawn, repaints, cleared), (2, 1, 1));
        assert!(!marker.exists(), "marker is removed once Frame 2 is reached");

        finish_startup_frame(&mut frames_drawn, dir.path(), || repaints += 1, || cleared += 1);
        assert_eq!((frames_drawn, repaints, cleared), (2, 1, 1));
    }

    #[test]
    fn cached_last_found_dota_skips_slow_scan_and_never_overrides_player_folder() {
        let dir = tempfile::tempdir().unwrap();
        let auto_dir = fake_dota(dir.path(), "auto_dota");
        let chosen_dir = fake_dota(dir.path(), "chosen_dota");
        let moved_dir = fake_dota(dir.path(), "moved_dota");

        let mut settings = Settings::default();
        let mut scans = 0;
        let (found, changed) = resolve_dota(None, &mut settings, || {
            scans += 1;
            DotaInstall::at(&auto_dir)
        });
        assert_eq!(found.unwrap().root(), auto_dir.as_path());
        assert!(changed);
        assert_eq!(scans, 1);
        assert_eq!(settings.last_found_dota.as_deref(), Some(auto_dir.as_path()));
        assert!(settings.dota_folder.is_none());

        let (found, changed) = resolve_dota(None, &mut settings, || {
            scans += 1;
            panic!("warm boot should not run the slow Registry/VDF scan");
        });
        assert_eq!(found.unwrap().root(), auto_dir.as_path());
        assert!(!changed);
        assert_eq!(scans, 1);

        settings.dota_folder = Some(chosen_dir.clone());
        let (found, changed) = resolve_dota(None, &mut settings, || {
            panic!("valid player folder should not run the slow scan");
        });
        assert_eq!(found.unwrap().root(), chosen_dir.as_path());
        assert!(!changed);
        assert_eq!(settings.dota_folder.as_deref(), Some(chosen_dir.as_path()));

        settings.dota_folder = None;
        settings.last_found_dota = Some(dir.path().join("removed_dota"));
        let (found, changed) = resolve_dota(None, &mut settings, || {
            scans += 1;
            DotaInstall::at(&moved_dir)
        });
        assert_eq!(found.unwrap().root(), moved_dir.as_path());
        assert!(changed);
        assert_eq!(scans, 2);
        assert_eq!(settings.last_found_dota.as_deref(), Some(moved_dir.as_path()));

        let (found, changed) = resolve_dota(Some(&chosen_dir), &mut settings, || {
            panic!("explicit --dota should not run find()");
        });
        assert_eq!(found.unwrap().root(), chosen_dir.as_path());
        assert!(!changed);
        assert_eq!(settings.last_found_dota.as_deref(), Some(moved_dir.as_path()));
    }

    #[test]
    fn facts_cache_reuses_result_until_loadout_game_or_shop_tag_changes() {
        let axe_pick = Pick::hero("npc_dota_hero_axe", "weapon", "1");
        let loadout = Loadout::from_picks([axe_pick.clone()]);
        let matching_game = game_showing(vec![axe_pick], EffectsFor::default(), "v1:100:7.42:3:9");
        let mut cache = FactsCache::default();

        assert_eq!(cache.get(1, 1, "v1:100:7.42:3:9", Some(&matching_game), &loadout), (true, false));

        let empty = Loadout::default();
        assert_eq!(cache.get(1, 1, "v1:100:7.42:3:9", Some(&matching_game), &empty), (true, false));

        assert_eq!(cache.get(2, 1, "v1:100:7.42:3:9", Some(&matching_game), &empty), (false, false));

        let mut off_game = matching_game.clone();
        off_game.mods = ModState::Off;
        assert_eq!(cache.get(2, 2, "v1:100:7.42:3:9", Some(&off_game), &loadout), (false, false));
        assert_eq!(cache.get(2, 3, "v1:100:7.42:3:9", Some(&matching_game), &loadout), (true, false));

        assert_eq!(cache.get(2, 3, "v1:200:7.42:4:9", Some(&matching_game), &loadout), (false, false));

        let mut effect_only = Loadout::from_picks([Pick::world("fx_teleport", "99")]);
        effect_only.set_effects_for(EffectsFor::These(vec![]));
        assert_eq!(cache.get(3, 3, "", Some(&matching_game), &effect_only), (false, true));
    }

    #[test]
    fn shop_builds_key_and_active_cache_detect_rank_role_and_builds_changes() {
        let parse_builds = |made: u64, patch: &str| {
            let json = format!(r#"{{"format":2,"made":{made},"patch":"{patch}","items":[],"skills":[],"heroes":{{}}}}"#);
            Builds::parse(json.as_bytes()).unwrap()
        };
        let b1 = parse_builds(1000, "7.42");
        let b2 = parse_builds(2000, "7.42");
        let b3 = parse_builds(1000, "7.43");

        let k1 = ShopBuildsKey::of(Rank::Legend, None, &b1);
        assert_eq!(k1, ShopBuildsKey::of(Rank::Legend, None, &b1));
        assert_ne!(k1, ShopBuildsKey::of(Rank::Immortal, None, &b1));
        assert_ne!(k1, ShopBuildsKey::of(Rank::Legend, Some(Role::Mid), &b1));
        assert_ne!(k1, ShopBuildsKey::of(Rank::Legend, None, &b2));
        assert_ne!(k1, ShopBuildsKey::of(Rank::Legend, None, &b3));

        let cached = (k1, Arc::new(ShopBuilds { tag: "v1:1000:7.42:3:9".to_string(), files: vec![] }));
        assert!(active_shop_builds(true, Some(&cached), Some(&b1), Rank::Legend, None).is_some());
        assert!(active_shop_builds(false, Some(&cached), Some(&b1), Rank::Legend, None).is_none());
        assert!(active_shop_builds(true, Some(&cached), Some(&b1), Rank::Immortal, None).is_none());
        assert!(active_shop_builds(true, Some(&cached), Some(&b2), Rank::Legend, None).is_none());
    }

    #[test]
    fn sticky_banners_stay_until_closed_while_normal_good_banners_fade() {
        let normal = Banner::new(Tone::Good, "Updated");
        assert_eq!(normal.stays(), Some(7.0));
        let sticky = Banner { sticky: true, ..Banner::new(Tone::Good, "Version 1.0.0 is in place.") };
        assert_eq!(sticky.stays(), None);
    }

    #[test]
    fn startup_tab_maps_to_matching_app_tab() {
        assert_eq!(Tab::from(StartupTab::Heroes), Tab::Heroes);
        assert_eq!(Tab::from(StartupTab::Draft), Tab::Draft);
        assert_eq!(Tab::from(StartupTab::Builds), Tab::Builds);
    }

    struct WorldPage {
        ctx: egui::Context,
        app: App,
        catalog: Catalog,
        time: f64,
        _dir: tempfile::TempDir,
    }

    impl WorldPage {
        fn new() -> WorldPage {
            let hero = |id: &str, name: &str| dme_core::catalog::Hero {
                id: format!("npc_dota_hero_{id}"),
                name: name.to_string(),
                aliases: Vec::new(),
                attribute: None,
                picture: None,
                sets: Vec::new(),
                slots: Vec::new(),
            };
            let mut catalog = Catalog { heroes: vec![hero("axe", "Axe"), hero("zuus", "Zeus")], plain_heroes: vec![hero("bane", "Bane"), hero("kez", "Kez")], ..Catalog::default() };
            catalog.rebuild_indexes();
            let (ctx, dir) = (egui::Context::default(), tempfile::tempdir().unwrap());
            let mut app = chrome::headless::app(&ctx, dir.path(), Settings::default());
            app.loadout.set_effects_for(EffectsFor::These(vec!["npc_dota_hero_bane".to_string()]));
            app.item_search = "ward".to_string();
            WorldPage { ctx, app, catalog, time: 0.0, _dir: dir }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.5;
            chrome::headless::frame(&self.ctx, self.time, events, |ui| {
                views::type_to_search(ui.ctx(), &mut self.app.item_search);
                self.app.world_page(ui, &self.catalog);
            })
        }

        fn place(&mut self, text: &str) -> Option<egui::Pos2> {
            self.frame(Vec::new());
            chrome::headless::drawn(&self.frame(Vec::new()), text)
        }

        fn click_at(&mut self, pos: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for event in [egui::Event::PointerMoved(pos), button(true), button(false)] {
                self.frame(vec![event]);
            }
        }

        fn click(&mut self, text: &str) {
            let place = self.place(text).unwrap_or_else(|| panic!("{text:?} is not there"));
            self.click_at(place);
        }

        fn click_scope(&mut self, count: usize) {
            self.click(&tr!(WorldScope, count, total = 4));
        }

        fn open(&mut self) -> (bool, bool) {
            (self.place(tr!(OnlyChosen)).is_some(), self.place("Zeus").is_some())
        }

        fn chosen(&self) -> Vec<&str> {
            match self.app.loadout.effects_for() {
                EffectsFor::These(heroes) => heroes.iter().map(|hero| hero.trim_start_matches("npc_dota_hero_")).collect(),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn heroes_are_added_and_taken_off_one_after_another_in_the_choice_on_the_world_page() {
        let mut page = WorldPage::new();
        page.click_scope(1);
        assert_eq!(page.open(), (true, false));
        page.click(tr!(AddHero));
        assert_eq!(page.open(), (true, true), "the list opens, and the choice it is in stays");
        page.click("Kez");
        assert_eq!(page.chosen(), ["bane", "kez"]);
        assert!(std::mem::take(&mut page.app.picks_changed));
        assert_eq!(page.open(), (true, false));
        page.click(tr!(AddHero));
        page.click("Axe");
        assert_eq!(page.chosen(), ["bane", "kez", "axe"]);
        page.click("Bane  ×");
        assert_eq!(page.chosen(), ["kez", "axe"]);
        page.click(tr!(EveryHero));
        assert!(page.app.loadout.effects_for().is_every());
        page.click(tr!(OnlyChosen));
        page.click(tr!(AddHero));
        page.click("Zeus");
        assert_eq!(page.chosen(), ["zuus"]);
        assert_eq!(page.open(), (true, false));
        page.click_scope(1);
        assert_eq!(page.open(), (false, false));
    }

    #[test]
    fn the_choice_of_heroes_on_the_world_page_closes_by_escape_its_button_and_a_click_beside_it() {
        for with_list in [false, true] {
            for way in ["Escape", "its button", "a click beside it", "another page"] {
                let mut page = WorldPage::new();
                page.click_scope(1);
                if with_list {
                    page.click(tr!(AddHero));
                }
                assert_eq!(page.open(), (true, with_list), "{way}");
                match way {
                    "Escape" => {
                        let key = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
                        page.frame(vec![key]);
                    }
                    "its button" => page.click_scope(1),
                    "a click beside it" => page.click_at(egui::pos2(640.0, 1300.0)),
                    _ => {
                        let ctx = page.ctx.clone();
                        for _ in 0..3 {
                            chrome::headless::frame(&ctx, page.time, Vec::new(), |ui| egui::Popup::open_id(ui.ctx(), egui::Id::unique("another")));
                        }
                    }
                }
                assert_eq!(page.open(), (false, false), "{way}, with the list: {with_list}");
                assert!(!egui::Popup::is_any_open(&page.ctx), "{way}, with the list: {with_list}");
                assert_eq!((page.chosen(), page.app.item_search.as_str()), (vec!["bane"], "ward"), "{way}, with the list: {with_list}");

                page.click_scope(1);
                page.click(tr!(AddHero));
                page.click("Zeus");
                assert_eq!(page.chosen(), ["bane", "zuus"], "{way}, with the list: {with_list}");
            }
        }
    }
}
