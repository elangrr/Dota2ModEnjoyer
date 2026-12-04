use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use dme_core::apply::{self, Pick};
use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::{Catalog, Hero};
use dme_core::dota::DotaInstall;
use dme_core::draft::{Numbers, Role, Style};
use dme_core::engine::{self, Engine, ModState, Ready};
use dme_core::items;
use dme_core::loadout::Loadout;
use dme_core::share;
use dme_core::shop_builds::{self, ShopBuilds};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, Sense, Ui, pos2, vec2};

use crate::Options;
use crate::changelog;
use crate::crash;
use crate::glass;
use crate::http;
use crate::lang;
use crate::numbers::{self, Fetcher};
use crate::pictures::Pictures;
use crate::presets::Presets;
use crate::report;
use crate::script::Script;
use crate::settings::Settings;
use crate::status::{Busy, Facts, Tone};
use crate::support;
use crate::theme;
use crate::update::{self, News, Updater};
use crate::views::icons::Icon;
use crate::views::loadout::{Page, Row};
use crate::views::{self, dim, title_bar};
use crate::worker::{Failure, GameState, Job, Mend, Reply, Worker};

mod sheets;

pub const TITLE: &str = "Dota 2 Mod Enjoyer";

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const SETTINGS_FILE: &str = "settings.json";
const PRESETS_FILE: &str = "presets.json";
const STARTING_SECONDS: f64 = 90.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Heroes,
    World,
    Picks,
    Draft,
    Builds,
}

pub(super) enum Sheet {
    Help,
    Settings {
        pool: views::settings::PoolState,
        to_pool: bool,
    },
    Support,
    Share(ShareState),
}

impl Sheet {
    fn settings(to_pool: bool) -> Sheet {
        Sheet::Settings { pool: Default::default(), to_pool }
    }

    fn share() -> Sheet {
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

struct Banner {
    tone: Tone,
    text: String,
    details: Option<String>,
    title: Option<String>,
    undo: Option<Loadout>,
    update: bool,
    since: Option<f64>,
}

impl Banner {
    fn new(tone: Tone, text: impl Into<String>) -> Banner {
        Banner { tone, text: text.into(), details: None, title: None, undo: None, update: false, since: None }
    }

    fn stays(&self) -> Option<f64> {
        if self.tone == Tone::Warn || self.details.is_some() || self.update {
            None
        } else if self.undo.is_some() {
            Some(12.0)
        } else {
            Some(7.0)
        }
    }

    fn failure(failure: Failure) -> Banner {
        Banner { details: Some(failure.details), title: Some(failure.english), ..Banner::new(Tone::Warn, failure.sentence) }
    }

    fn with_undo(text: String, before: Loadout) -> Banner {
        Banner { undo: Some(before), ..Banner::new(Tone::Plain, text) }
    }
}

pub struct App {
    options: Options,
    data_dir: PathBuf,
    settings: Settings,

    engine: Option<Engine>,
    worker: Option<Worker>,
    find_error: Option<String>,
    folder_text: String,

    catalog: Option<Arc<Catalog>>,
    load_failure: Option<Failure>,
    load_gen: u64,
    loadout: Loadout,
    saved: Loadout,
    picks_changed: bool,
    game: Option<GameState>,
    busy: Option<Busy>,
    starting_until: Option<f64>,
    banner: Option<Banner>,
    close_when_done: bool,
    tidy_tried: bool,
    mends: (String, u32),
    read_at: Option<String>,
    reading_again: bool,
    read_again: (String, u32),

    tab: Tab,
    hero: Option<String>,
    hero_search: String,
    found: views::heroes::Found,
    presets: Presets,
    preset_name: String,
    hero_filter: views::heroes::Filter,
    hero_row: Row,
    world_row: Row,
    item_search: String,
    draft: views::draft::Draft,
    numbers: Fetcher<Numbers>,
    lanes_asked: bool,
    build: views::builds::Chosen,
    builds: Fetcher<Builds>,
    texts: Option<Arc<GameTexts>>,
    texts_coming: Option<Receiver<GameTexts>>,
    shop_builds_cache: Option<ShopBuilds>,
    shop_builds_attempted_tag: String,
    shop_builds_coming: Option<(String, Receiver<ShopBuilds>)>,
    archive: Option<Arc<dme_core::vpk::Archive>>,
    han_in: bool,
    rarities_asked: BTreeSet<usize>,
    sheet: Option<Sheet>,
    whats_new: Option<Vec<changelog::Version>>,
    look: (theme::Theme, Option<egui::Theme>),
    backdrop: theme::Backdrop,
    cleared_glass_marker: bool,
    footer_top: f32,

    updater: Option<Updater>,
    start_again: bool,

    pictures: Pictures,
    script: Option<Script>,
}

impl App {
    pub fn new(creation: &eframe::CreationContext<'_>, options: Options, glass: bool) -> App {
        let ctx = &creation.egui_ctx;
        let data_dir = options.data_dir.clone().unwrap_or_else(engine::default_data_dir);
        let mut settings = Settings::load(&data_dir.join(SETTINGS_FILE));
        let han_font = theme::han_font().is_some();
        let offered = |language: &lang::Language| language.letters != lang::Letters::Han || han_font;
        let chosen = settings.language.as_deref().and_then(lang::by_code).filter(|language| offered(language));
        let language = chosen.unwrap_or_else(|| lang::for_windows(&lang::windows_languages(), offered));
        lang::choose(language.code);
        let first_start = settings.language.is_none();
        settings.language = Some(language.code.to_string());
        let han = language.letters == lang::Letters::Han || options.game_language.as_deref().is_some_and(|game| game.contains("chinese"));
        let han_in = theme::install_fonts(ctx, han);
        theme::apply(ctx, settings.theme);
        let look = (settings.theme, ctx.system_theme());
        let backdrop = match options.screenshot.is_some() {
            true => theme::Backdrop::StandIn,
            false if glass && glass::frost(creation, !theme::is_day()) => theme::Backdrop::SeeThrough,
            false => theme::Backdrop::Own,
        };
        let presets = Presets::load(&data_dir.join(PRESETS_FILE));
        let script = options.screenshot.clone().map(|shot| Script::new(options.steps.clone(), shot));
        update::clean_up();
        let updater = Updater::start(&options, ctx);
        let numbers = numbers::draft_numbers(&options, &data_dir);
        let builds = numbers::hero_builds(&options, &data_dir);
        let before = version_before(options.updated_from.as_deref(), &settings, options.screenshot.is_some());
        let whats_new = before.map(|before| changelog::since(&before, VERSION)).filter(|news| !news.is_empty());
        let updated = options.updated_from.as_deref().is_some_and(|before| before != VERSION);
        let mut banner = (updated && whats_new.is_none()).then(|| Banner::new(Tone::Good, tr!(AppUpdated, version = VERSION)));
        if let Some(details) = crash::left_from_last_time(&data_dir) {
            banner = Some(Banner::failure(Failure { sentence: tr!(ClosedLastTime).to_string(), english: tr_en!(ClosedLastTime).to_string(), details }));
        }
        if whats_new.is_none() && options.screenshot.is_none() && (settings.seen_version.as_deref() != Some(VERSION) || first_start) {
            settings.seen_version = Some(VERSION.to_string());
            let _ = settings.save(&data_dir.join(SETTINGS_FILE));
        }

        let found = match (&options.dota, &settings.dota_folder) {
            (Some(folder), _) => DotaInstall::at(folder),
            (None, Some(folder)) => DotaInstall::at(folder).or_else(|_| DotaInstall::find()),
            (None, None) => DotaInstall::find(),
        };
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
            loadout: Loadout::default(),
            saved: Loadout::default(),
            picks_changed: false,
            game: None,
            busy: None,
            starting_until: None,
            banner,
            close_when_done: false,
            tidy_tried: false,
            mends: (String::new(), 0),
            read_at: None,
            reading_again: false,
            read_again: (String::new(), 0),
            tab: Tab::Heroes,
            hero: None,
            hero_search: String::new(),
            found: views::heroes::Found::default(),
            presets,
            preset_name: String::new(),
            hero_filter: views::heroes::Filter::default(),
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
            shop_builds_attempted_tag: String::new(),
            shop_builds_coming: None,
            archive: None,
            han_in,
            rarities_asked: BTreeSet::new(),
            sheet: None,
            whats_new,
            look,
            backdrop,
            cleared_glass_marker: false,
            footer_top: 0.0,
            updater,
            start_again: false,
            pictures: Pictures::new(ctx),
            script,
        };
        match found {
            Ok(dota) => app.connect(dota, ctx),
            Err(error) => app.find_error = Some(crate::lang::words::error(&error, std::path::Path::new(""))),
        }
        app
    }

    fn connect(&mut self, dota: DotaInstall, ctx: &egui::Context) {
        let engine = Engine { dota, data_dir: self.data_dir.clone(), refuse_while_running: !self.options.ignore_running };
        self.loadout = engine.loadout();
        self.saved = self.loadout.clone();
        let never_saved = self.loadout != Loadout::default() && !engine.loadout_file().exists();
        let worker = Worker::start(engine.clone(), ctx.clone());
        self.engine = Some(engine);
        self.worker = Some(worker);
        self.send_load();
        self.find_error = None;
        if never_saved {
            self.save_picks();
        }
    }

    fn send_load(&mut self) {
        let Some(worker) = &self.worker else { return };
        self.load_gen = self.load_gen.wrapping_add(1);
        worker.send(Job::Load {
            ui_language: lang::current(),
            game_language: self.game_language().to_string(),
            generation: self.load_gen,
        });
    }

    fn listen(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        while let Some(reply) = self.worker.as_ref().and_then(Worker::poll) {
            match reply {
                Reply::Loaded(generation, outcome) if generation != self.load_gen => {
                    let _ = outcome;
                }
                Reply::Loaded(_, Ok(loaded)) => {
                    self.archive = Some(Arc::clone(&loaded.archive));
                    (self.texts, self.texts_coming) = (None, None);
                    self.clear_shop_builds_cache();
                    self.pictures.use_archive(loaded.archive);
                    (self.read_at, self.reading_again) = (Some(loaded.build), false);
                    self.take_catalog(loaded.catalog);
                    self.mend_after_an_update();
                }
                Reply::Loaded(_, Err(failure)) => {
                    self.reading_again = false;
                    if self.catalog.is_none() {
                        self.load_failure = Some(failure);
                    } else {
                        self.banner = Some(Banner::failure(failure));
                    }
                    self.mend_after_an_update();
                }
                Reply::Game(game) => {
                    if game.running {
                        self.starting_until = None;
                    }
                    self.game = Some(game);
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
                    if played.started {
                        self.starting_until = Some(now + STARTING_SECONDS);
                    } else {
                        let text = match played.ready {
                            Ready::Normal(_) => tr!(AsValveShips),
                            Ready::Already | Ready::Applied(_) => tr!(PicksAreIn),
                        };
                        self.banner = Some(Banner::new(Tone::Good, text));
                    }
                }
                Reply::Restored(Ok(restored)) => {
                    self.busy = None;
                    let text = if !restored.notes.is_empty() {
                        restored.notes.iter().map(|note| crate::lang::words::note(*note)).collect::<Vec<_>>().join(" ")
                    } else if self.loadout.is_put_away() {
                        tr!(BackToNormalPutAway).to_string()
                    } else {
                        tr!(BackToNormalDone).to_string()
                    };
                    let tone = if restored.notes.is_empty() { Tone::Good } else { Tone::Warn };
                    self.banner = Some(Banner::new(tone, text));
                }
                Reply::Played(Err(failure)) | Reply::Restored(Err(failure)) => {
                    self.busy = None;
                    self.banner = Some(Banner::failure(failure));
                }
                Reply::Stopped(failure) => {
                    self.busy = None;
                    self.reading_again = false;
                    if self.catalog.is_none() {
                        self.load_failure = Some(failure.clone());
                    }
                    self.banner = Some(Banner::failure(failure));
                    if let Some(engine) = &self.engine {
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
        self.builds.poll();
        if let Some(coming) = &self.texts_coming {
            match coming.try_recv() {
                Ok(texts) => {
                    self.texts = Some(Arc::new(texts));
                    self.texts_coming = None;
                    self.clear_shop_builds_cache();
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.texts = Some(Arc::new(GameTexts::default()));
                    self.texts_coming = None;
                    self.clear_shop_builds_cache();
                }
            }
        }
        if let Some((tag, coming)) = &self.shop_builds_coming {
            match coming.try_recv() {
                Ok(generated) => {
                    if *tag == self.shop_builds_attempted_tag {
                        self.shop_builds_cache = (!generated.files.is_empty()).then_some(generated);
                    }
                    self.shop_builds_coming = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.shop_builds_coming = None;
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
    }

    fn clear_shop_builds_cache(&mut self) {
        self.shop_builds_cache = None;
        self.shop_builds_attempted_tag.clear();
        self.shop_builds_coming = None;
    }

    fn wanted_shop_builds_tag(&self, builds: &Builds) -> String {
        format!(
            "v1:{}:{}:{}:{}",
            builds.made,
            builds.patch,
            self.settings.draft_rank.place(),
            self.settings.draft_role.map_or(9, Role::place),
        )
    }

    fn refresh_shop_builds_cache(&mut self, ctx: &egui::Context) {
        let (Some(builds), Some(texts)) = (self.builds.get().cloned(), self.texts.clone()) else {
            self.clear_shop_builds_cache();
            return;
        };
        let wanted = self.wanted_shop_builds_tag(&builds);
        if self.shop_builds_attempted_tag == wanted {
            return;
        }
        self.shop_builds_attempted_tag = wanted.clone();
        self.shop_builds_cache = None;
        let (rank, role) = (self.settings.draft_rank, self.settings.draft_role);
        let (outbox, inbox) = mpsc::channel();
        self.shop_builds_coming = Some((wanted, inbox));
        let ctx = ctx.clone();
        http::spawn("shop builds", move || {
            let generated = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shop_builds::generate(&builds, &texts, rank, role)
            }))
            .unwrap_or_else(|_| ShopBuilds { tag: String::new(), files: Vec::new() });
            let _ = outbox.send(generated);
            ctx.request_repaint();
        });
    }

    fn ensure_shop_builds_ready(&mut self) {
        if !self.settings.shop_builds {
            return;
        }
        let (Some(builds), Some(texts)) = (self.builds.get(), &self.texts) else { return };
        let wanted = self.wanted_shop_builds_tag(builds);
        if self.shop_builds_cache.as_ref().is_some_and(|cached| cached.tag == wanted) {
            return;
        }
        let generated = shop_builds::generate(builds, texts, self.settings.draft_rank, self.settings.draft_role);
        self.shop_builds_attempted_tag = wanted;
        self.shop_builds_coming = None;
        self.shop_builds_cache = (!generated.files.is_empty()).then_some(generated);
    }

    fn current_shop_builds(&self) -> Option<ShopBuilds> {
        self.settings.shop_builds.then(|| self.shop_builds_cache.clone()).flatten()
    }

    fn read_texts(&mut self, ctx: &egui::Context) {
        let Some(archive) = self.archive.clone().filter(|_| self.texts.is_none() && self.texts_coming.is_none()) else { return };
        let (outbox, inbox) = mpsc::channel();
        self.texts_coming = Some(inbox);
        let ctx = ctx.clone();
        let language = self.game_language().to_string();
        http::spawn("game texts", move || {
            let texts = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| GameTexts::read_in(&archive, &language))).unwrap_or_default();
            let _ = outbox.send(texts);
            ctx.request_repaint();
        });
    }

    fn game_language(&self) -> &str {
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
        self.archive = None;
        (self.texts, self.texts_coming) = (None, None);
        self.clear_shop_builds_cache();
        self.send_load();
    }

    fn update(&mut self, ctx: &egui::Context) {
        if let Some(updater) = &mut self.updater {
            updater.update(ctx);
        }
        if self.banner.as_ref().is_some_and(|banner| banner.update) {
            self.banner = None;
        }
    }

    fn start_the_new_version(&mut self, ctx: &egui::Context) {
        if !self.start_again || self.busy.is_some() {
            return;
        }
        self.start_again = false;
        let from = self.updater.as_ref().map_or(VERSION, Updater::version).to_string();
        let started = !self.options.no_restart && update::start_again(&self.options, &from).is_ok();
        if started {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            let version = self.updater.as_ref().and_then(Updater::offer).map(|manifest| manifest.version.clone()).unwrap_or_default();
            self.banner = Some(Banner::new(Tone::Good, tr!(VersionInPlace, version)));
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

    fn open(&mut self, catalog: &Catalog, target: &str) {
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
            Some("help") => self.sheet = Some(Sheet::Help),
            Some("settings") => self.sheet = Some(Sheet::settings(false)),
            Some("support") => self.sheet = Some(Sheet::Support),
            Some("share") => self.sheet = Some(Sheet::share()),
            _ => {}
        }
    }

    fn facts(&self, ctx: &egui::Context) -> Facts {
        let now = ctx.input(|input| input.time);
        let shop_tag = self.shop_builds_cache.as_ref().filter(|_| self.settings.shop_builds).map_or("", |sb| sb.tag.as_str());
        let (running, mods, in_game) = match &self.game {
            Some(game) => (game.running && !self.options.ignore_running, game.mods.clone(), game.shows(self.loadout.picks(), self.loadout.effects_for(), shop_tag)),
            None => (false, ModState::Off, false),
        };
        let half_undone = mods.is_half_undone();
        let may_write = self.options.screenshot.is_none() || self.options.dota.is_some();
        let undone = self.game.as_ref().is_some_and(|game| {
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
            reach_nobody: apply::reach_nobody(self.loadout.picks(), self.loadout.effects_for()),
            half_undone,
            undone,
            steam_busy: self.game.as_ref().is_some_and(|game| game.steam_busy),
            shop_builds: !shop_tag.is_empty(),
        }
    }

    fn mend_after_an_update(&mut self) {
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
        let (tries, catalog_is_new, given_up) = self.mend_tries(game);
        let shop_builds = self.current_shop_builds();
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

    fn mend_tries(&self, game: &GameState) -> (u32, bool, bool) {
        let tries = if self.mends.0 == game.build { self.mends.1 } else { 0 };
        let catalog_is_new = self.catalog.is_some() && !self.reading_again && self.read_at.as_deref() == Some(game.build.as_str());
        let read_again = self.read_again.0 == game.build && self.read_again.1 >= MOST_READS_AGAIN;
        let given_up = !self.reading_again && (self.load_failure.is_some() || read_again) && !catalog_is_new;
        (tries, catalog_is_new, given_up)
    }

    fn read_again_after_an_update(&mut self) {
        let (Some(game), Some(read_at)) = (&self.game, &self.read_at) else { return };
        let tries = if self.read_again.0 == game.build { self.read_again.1 } else { 0 };
        if self.reading_again || !reads_again(read_at, &game.build, game.steam_busy, tries) {
            return;
        }
        (self.reading_again, self.read_again) = (true, (game.build.clone(), tries + 1));
        self.send_load();
    }

    fn play(&mut self) {
        self.ensure_shop_builds_ready();
        let Some(worker) = &self.worker else { return };
        self.busy = Some(Busy::Playing);
        self.banner = None;
        let effects_for = self.loadout.effects_for().clone();
        worker.send(Job::Play {
            picks: self.loadout.picks().to_vec(),
            effects_for,
            start: !self.options.no_start,
            launch: self.settings.launch_options(),
            shop_builds: self.current_shop_builds(),
        });
    }

    fn back_to_normal(&mut self) {
        let Some(worker) = &self.worker else { return };
        self.busy = Some(Busy::Restoring);
        self.banner = None;
        worker.send(Job::Restore);
        if self.settings.shop_builds {
            self.settings.shop_builds = false;
            self.clear_shop_builds_cache();
            self.save_settings();
        }
        self.loadout.put_away();
        self.saved = self.loadout.clone();
        self.save_picks();
    }

    fn bring_back(&mut self) {
        self.banner = None;
        self.loadout.bring_back();
        self.saved = self.loadout.clone();
        self.save_picks();
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(&self.data_dir.join(SETTINGS_FILE)) {
            self.banner = Some(Banner::new(Tone::Warn, error.to_string()));
        }
    }

    fn save_picks(&mut self) -> bool {
        let Some(engine) = &self.engine else { return false };
        match self.loadout.save(&engine.loadout_file()) {
            Ok(()) => true,
            Err(error) => {
                self.banner = Some(Banner::new(Tone::Warn, tr!(PicksNotSaved, error)));
                false
            }
        }
    }

    fn save_presets(&mut self) {
        if let Err(error) = self.presets.save(&self.data_dir.join(PRESETS_FILE)) {
            self.banner = Some(Banner::new(Tone::Warn, tr!(PresetsNotSaved, error)));
        }
    }

    fn save_preset(&mut self) {
        let Some(name) = self.presets.keep(&self.preset_name, self.loadout.picks()) else { return };
        self.preset_name.clear();
        self.banner = Some(Banner::new(Tone::Good, tr!(PresetSaved, name)));
        self.save_presets();
    }

    fn use_preset(&mut self, catalog: &Catalog, place: usize) {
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
            if let Some(slot) = catalog.slot(settled.hero.as_deref(), &settled.slot) {
                views::loadout::make_way(&mut picked, slot);
            }
            if let Some(hero_id) = settled.hero.as_deref()
                && let Some(hero) = catalog.hero(hero_id)
            {
                views::loadout::equip_persona_for(&mut picked, hero_id, &settled.slot, &hero.slots);
            }
            picked.set(settled);
        }
        if !preset.picks.is_empty() && picked.is_empty() {
            self.banner = Some(Banner::new(Tone::Warn, tr!(CodeNothingInGame)));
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

    fn share(&mut self, ctx: &egui::Context, name: Option<&str>, picks: &[Pick], said: String) {
        self.copy(ctx, &share::code(name, picks));
        self.banner = Some(Banner::new(Tone::Good, said));
    }

    fn take_in(&mut self, catalog: &Catalog, picks: &[Pick], left_out: usize) {
        let before = self.loadout.clone();
        for pick in picks {
            if let Some(slot) = catalog.slot(pick.hero.as_deref(), &pick.slot) {
                views::loadout::make_way(&mut self.loadout, slot);
            }
            if let Some(hero_id) = pick.hero.as_deref()
                && let Some(hero) = catalog.hero(hero_id)
            {
                views::loadout::equip_persona_for(&mut self.loadout, hero_id, &pick.slot, &hero.slots);
            }
            self.loadout.set(pick.clone());
        }
        self.saved = self.loadout.clone();
        let text = taken_in_words(picks.len(), left_out, before.kept_away().len());
        if self.save_picks() {
            self.banner = Some(Banner::with_undo(text, before));
        }
    }

    fn keep_code(&mut self, name: &str, picks: &[Pick]) {
        let Some(name) = self.presets.keep(name, picks) else { return };
        self.banner = Some(Banner::new(Tone::Good, tr!(CodeKept, name)));
        self.save_presets();
    }

    fn forget_preset(&mut self, place: usize) {
        if let Some(preset) = self.presets.forget(place) {
            self.banner = Some(Banner::new(Tone::Plain, tr!(PresetForgotten, name = preset.name)));
            self.save_presets();
        }
    }

    fn picks_were_changed(&mut self) {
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
        if self.catalog.is_none() || self.modal_open() || self.tab == Tab::Picks {
            return;
        }
        let (typed, erased, escaped) = ctx.input(|input| {
            let typed = input.events.iter().any(|event| matches!(event, egui::Event::Text(text) if !text.trim().is_empty()));
            (typed, input.key_pressed(egui::Key::Backspace), input.key_pressed(egui::Key::Escape))
        });
        let search = match self.tab {
            Tab::Heroes if self.hero.is_none() => &mut self.hero_search,
            Tab::Draft => &mut self.draft.search,
            Tab::Builds => &mut self.build.search,
            _ => &mut self.item_search,
        };
        if escaped && !egui::Popup::is_any_open(ctx) {
            search.clear();
        }
        let for_the_box = typed || (erased && !search.is_empty());
        if for_the_box && !ctx.memory(|memory| memory.has_focus(views::search_id())) {
            ctx.memory_mut(|memory| memory.request_focus(views::search_id()));
        }
    }

    fn run_script(&mut self, ctx: &egui::Context) {
        let loaded = self.engine.is_none() || self.catalog.is_some() || self.load_failure.is_some();
        let asking = self.updater.as_ref().is_some_and(|updater| updater.is_working() && !updater.is_fetching());
        let updating = asking || self.start_again;
        let settled = loaded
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
            self.look = look;
            theme::apply(ctx, self.settings.theme);
            if self.backdrop == theme::Backdrop::SeeThrough {
                glass::frost(frame, !theme::is_day());
            }
        }
        self.listen(ctx);
        self.start_the_new_version(ctx);
        self.close_politely(ctx);
        self.run_script(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.pictures.begin_frame();
        theme::paint_backdrop(&ui.ctx().layer_painter(egui::LayerId::background()), ui.ctx().content_rect(), self.backdrop);
        if self.engine.is_none() {
            self.find_dota(ui);
            self.footer_top = ui.ctx().content_rect().bottom();
            self.message(ui.ctx());
        } else {
            self.type_to_search(ui.ctx());
            self.nav(ui);
            self.footer(ui);
            let frame = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 16, top: 16, bottom: 6 });
            egui::CentralPanel::default().frame(frame).show(ui, |ui| self.content(ui));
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
        if !self.cleared_glass_marker {
            self.cleared_glass_marker = true;
            let _ = std::fs::remove_file(self.data_dir.join(crate::TRYING_GLASS_FILE));
        }
        if std::mem::take(&mut self.picks_changed) {
            self.picks_were_changed();
        }
    }
}

impl App {
    fn nav(&mut self, ui: &mut Ui) {
        const WIDTH: f32 = 72.0;
        let mut update = false;
        let mut look = None;
        let frame = egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 0, top: 8, bottom: 8 });
        egui::Panel::left("nav").exact_size(WIDTH).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            theme::paint_glass(ui.painter(), ui.max_rect(), theme::GLASS_ROUND);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                let (mark, _) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::hover());
                crate::logo::paint(ui.painter(), mark);
                ui.add_space(10.0);
                let picks = self.loadout.len();
                for (tab, icon, name, count) in [(Tab::Heroes, Icon::Heroes, tr!(NavHeroes), 0), (Tab::World, Icon::World, tr!(NavWorld), 0), (Tab::Picks, Icon::Picks, tr!(NavPicks), picks), (Tab::Draft, Icon::Draft, tr!(NavDraft), 0), (Tab::Builds, Icon::Builds, tr!(NavBuilds), 0)] {
                    if nav_button(ui, icon, name, self.tab == tab, count).clicked() && self.tab != tab {
                        self.tab = tab;
                        self.item_search.clear();
                    }
                }
            });
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(10.0);
                look = views::theme_switch(ui);
                ui.add_space(8.0);
                if nav_button(ui, Icon::Help, tr!(NavHelp), matches!(self.sheet, Some(Sheet::Help)), 0).clicked() {
                    self.sheet = Some(Sheet::Help);
                }
                if nav_button(ui, Icon::Settings, tr!(NavSettings), matches!(self.sheet, Some(Sheet::Settings { .. })), 0).clicked() {
                    self.sheet = Some(Sheet::settings(false));
                }
                if nav_button(ui, Icon::Support, tr!(NavSupport), matches!(self.sheet, Some(Sheet::Support)), 0).on_hover_text(tr!(NavSupportHint)).clicked() {
                    self.sheet = Some(Sheet::Support);
                }
                if let Some(updater) = &self.updater
                    && let Some(offer) = updater.offer()
                {
                    let coming = updater.is_fetching() || updater.is_installed();
                    let come = updater.progress();
                    let label = match (updater.is_installed(), coming, come) {
                        (true, _, _) => tr!(NavUpdated).to_string(),
                        (false, true, Some(come)) => format!("{}%", (come * 100.0).floor() as u32),
                        (false, true, None) => tr!(NavUpdating).to_string(),
                        (false, false, _) => tr!(NavUpdate).to_string(),
                    };
                    let button = if coming {
                        let time = ui.input(|input| input.time);
                        nav_button_drawn(ui, &label, true, 0, |painter, room, color| views::icons::paint_coming(painter, room, come, color, time))
                    } else {
                        nav_button(ui, Icon::Update, &label, true, 0)
                    };
                    let hint = match coming {
                        true => tr!(UpdateComingHint, version = offer.version),
                        false => tr!(UpdateOutHint, version = offer.version),
                    };
                    update = button.on_hover_text(hint).clicked() && !coming;
                }
            });
        });
        if update {
            self.update(ui.ctx());
        }
        if let Some(look) = look {
            self.settings.theme = look;
            self.save_settings();
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        let facts = self.facts(ui.ctx());
        let frame = egui::Frame::new().outer_margin(egui::Margin { left: 12, right: 12, top: 4, bottom: 10 }).inner_margin(egui::Margin::symmetric(14, 10));
        let bar = egui::Panel::bottom("footer").show_separator_line(false).frame(frame).show(ui, |ui| {
            theme::paint_glass(ui.painter(), ui.max_rect().expand2(vec2(14.0, 10.0)), theme::GLASS_ROUND);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if play_button(ui, facts.play_label(), facts.can_play()).clicked() {
                    self.play();
                }
                let switch = egui::Button::new(facts.switch_label()).min_size(vec2(0.0, 40.0));
                let hint = match facts.brings_back() {
                    true => tr!(BringBackHint),
                    false => tr!(BackToNormalHint),
                };
                let switch = ui.add_enabled(facts.can_switch(), switch).on_hover_text(hint).on_disabled_hover_text(facts.why_no_switch());
                if switch.clicked() {
                    match facts.brings_back() {
                        true => self.bring_back(),
                        false => self.back_to_normal(),
                    }
                }
                ui.add_space(8.0);
                said(ui, &facts);
            });
        });
        self.footer_top = bar.response.rect.top();
    }

    fn message(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if self.updater.as_ref().is_some_and(|u| u.is_fetching() && u.progress().is_none()) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        let Some(banner) = &mut self.banner else { return self.coming(ctx) };
        let since = *banner.since.get_or_insert(now);
        let (mut close, mut undo, mut update, mut reported) = (false, false, false, false);
        let (mut copied, mut report_at) = (None, None);
        if let Some(stays) = banner.stays() {
            let elapsed = (now - since).max(0.0);
            if elapsed >= stays {
                close = true;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(stays - elapsed));
            }
        }
        let banner = &*banner;
        let room = ctx.content_rect();
        let width = (room.width() - 140.0).clamp(240.0, 460.0);
        let above_the_bar = -(room.bottom() - self.footer_top + 10.0);
        egui::Area::new(egui::Id::unique("message")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, above_the_bar)).order(egui::Order::Foreground).show(ctx, |ui| {
            message_frame().show(ui, |ui| {
                ui.set_width(width);
                let color = match banner.tone {
                    Tone::Plain => theme::text(),
                    tone => tone_color(tone),
                };
                let mut job = LayoutJob::simple(banner.text.clone(), FontId::proportional(theme::BODY), color, width);
                job.wrap.max_rows = 6;
                job.wrap.overflow_character = Some('…');
                let text = ui.painter().layout_job(job);
                let (rect, _) = ui.allocate_exact_size(vec2(width, text.size().y), Sense::hover());
                ui.painter().galley(rect.min, text, color);
                ui.add_space(2.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= ui.button(if banner.update { tr!(Later) } else { tr!(Close) }).clicked();
                    update = banner.update && ui.button(tr!(Update)).on_hover_text(tr!(UpdateHint)).clicked();
                    undo = banner.undo.is_some() && ui.button(tr!(Undo)).on_hover_text(tr!(UndoHint)).clicked();
                    if let Some(details) = &banner.details {
                        if ui.button(tr!(CopyDetails)).on_hover_text(tr!(CopyHint)).clicked() {
                            copied = Some(report::without_the_profile(details));
                        }
                        if ui.button(tr!(Report)).on_hover_text(tr!(ReportHint)).clicked() {
                            report_at = Some(report::address(&report::title_of(banner.title.as_deref().unwrap_or(&banner.text)), Some(details)));
                        }
                    }
                });
            });
        });
        if let Some(text) = copied {
            self.copy(ctx, &text);
        }
        if let Some(address) = report_at {
            reported = self.open_page(&address);
        }
        if reported {
            self.banner = None;
        } else if undo {
            if let Some(before) = self.banner.take().and_then(|banner| banner.undo) {
                self.loadout = before;
                self.saved = self.loadout.clone();
                self.save_picks();
            }
        } else if update {
            self.update(ctx);
        } else if close {
            self.banner = None;
        }
    }

    fn coming(&self, ctx: &egui::Context) {
        let Some(updater) = self.updater.as_ref().filter(|updater| updater.is_fetching() || updater.is_installed()) else { return };
        let version = updater.offer().map(|offer| offer.version.as_str()).unwrap_or_default();
        let come = updater.progress();
        let what = match (updater.is_installed(), come) {
            (true, _) => tr!(StartingVersion, version),
            (false, Some(come)) if come >= 1.0 => tr!(PuttingVersionInPlace, version),
            (false, _) => tr!(DownloadingVersion, version),
        };
        let now = ctx.input(|input| input.time);
        if come.is_none() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        let room = ctx.content_rect();
        let width = (room.width() - 140.0).clamp(240.0, 400.0);
        let above_the_bar = -(room.bottom() - self.footer_top + 10.0);
        egui::Area::new(egui::Id::unique("coming")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, above_the_bar)).order(egui::Order::Foreground).show(ctx, |ui| {
            message_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let (ring, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                    views::icons::paint_coming(ui.painter(), ring, come, theme::accent_text(), now);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(what).strong());
                        ui.label(dim(tr!(ComingNote)).small());
                    });
                });
            });
        });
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
                let answer = views::picks::show(ui, &catalog, &mut self.loadout, &mut self.pictures, self.presets.all(), &mut self.preset_name);
                self.picks_changed |= answer.changed;
                if answer.save {
                    self.save_preset();
                } else if let Some(place) = answer.use_preset {
                    self.use_preset(&catalog, place);
                } else if let Some(place) = answer.forget_preset {
                    self.forget_preset(place);
                } else if answer.share {
                    let picks = self.loadout.picks().to_vec();
                    self.share(ui.ctx(), None, &picks, tr!(SharedMine, count = picks.len()));
                } else if let Some(preset) = answer.share_preset.and_then(|place| self.presets.get(place)).cloned() {
                    self.share(ui.ctx(), Some(&preset.name), &preset.picks, tr!(SharedPreset, name = preset.name));
                } else if answer.take_code {
                    self.sheet = Some(Sheet::share());
                }
                if let Some(open) = answer.open {
                    self.go(open);
                }
            }
            Tab::Heroes => match self.hero.as_deref().and_then(|id| catalog.hero(id)) {
                Some(hero) => self.hero_page(ui, &catalog, hero),
                None => {
                    let clicked = views::heroes::show(ui, &catalog, &self.loadout, &mut self.pictures, &mut self.hero_search, &mut self.found, &mut self.hero_filter);
                    if let Some(open) = clicked && !self.modal_open() {
                        self.go(open);
                    }
                }
            },
        }
    }

    fn loading(&mut self, ui: &mut Ui) {
        let (mut copy_details, mut report) = (false, false);
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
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

    fn copy(&self, ctx: &egui::Context, text: &str) {
        match self.options.screenshot {
            Some(_) => {
                let _ = std::fs::write(self.data_dir.join("copied.txt"), text);
            }
            None => ctx.copy_text(text.to_string()),
        }
    }

    fn open_page(&self, address: &str) -> bool {
        match self.options.screenshot {
            Some(_) => std::fs::write(self.data_dir.join("opened.txt"), address).is_ok(),
            None => support::open(address),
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
            ui.label(theme::title(&hero.name, 24.0));
            if let Some(attribute) = hero.attribute {
                ui.label(dim(crate::lang::words::attribute(attribute)).small());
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
        };
        self.picks_changed |= views::loadout::show(ui, page);
    }

    fn world_page(&mut self, ui: &mut Ui, catalog: &Catalog) {
        let any = self.loadout.of(None).next().is_some();
        let mut reset = false;
        title_bar(ui, tr!(TheWorld), None, None, |ui| {
            let button = ui.add_enabled(any, egui::Button::new(tr!(ResetWorld)));
            reset = button.on_hover_text(tr!(ResetWorldHint)).clicked();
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
        };
        self.picks_changed |= views::loadout::show(ui, page);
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
            self.sheet = Some(Sheet::settings(true));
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
        if let Some((hero, role)) = answer.to_build {
            self.build.set(&hero, Some(role));
            self.tab = Tab::Builds;
        }
    }

    fn open_source(&mut self) {
        if !self.open_page(views::draft::SOURCE_PAGE) {
            self.banner = Some(Banner::new(Tone::Plain, tr!(PageNotOpened, address = views::draft::SOURCE_PAGE)));
        }
    }

    fn builds_page(&mut self, ui: &mut Ui, catalog: &Catalog) {
        self.builds.wanted(ui.ctx());
        self.read_texts(ui.ctx());
        if self.build.hero.is_none()
            && let Some((hero, role)) = self.draft.own_hero(self.settings.draft_role)
        {
            let hero = hero.to_string();
            self.build.set(&hero, Some(role));
        }
        let (builds, texts) = (self.builds.get().cloned(), self.texts.clone());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let enemies = self.build.hero.as_deref().map(|hero| self.draft.against(hero)).unwrap_or_default();
        let view = views::builds::View {
            catalog,
            pictures: &mut self.pictures,
            chosen: &mut self.build,
            builds: builds.as_deref(),
            fetching: self.builds.is_fetching(),
            failure: self.builds.failure(),
            texts: texts.as_deref(),
            rank: self.settings.draft_rank,
            enemies: &enemies,
            shop_builds: self.settings.shop_builds,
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
    }

    fn find_dota(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::new().inner_margin(egui::Margin::same(24));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.25);
                ui.label(theme::title(tr!(NotFoundTitle), 24.0));
                ui.add_space(6.0);
                ui.label(dim(tr!(NotFoundHow)));
                ui.add_space(10.0);
                let hint = r"C:\Program Files (x86)\Steam\steamapps\common\dota 2 beta";
                ui.add(egui::TextEdit::singleline(&mut self.folder_text).hint_text(hint).desired_width(560.0));
                ui.add_space(6.0);
                if ui.add(primary(tr!(UseFolder))).clicked() {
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
}

fn said(ui: &mut Ui, facts: &Facts) {
    let (tone, sentence) = facts.sentence();
    let width = ui.available_width();
    let badge = facts.badge().filter(|_| width > 520.0).map(|(tone, words)| {
        let color = tone_color(tone);
        (ui.painter().layout_no_wrap(words.to_string(), FontId::proportional(theme::SMALL + 0.5), color), color)
    });
    let before = badge.as_ref().map_or(24.0, |(words, _)| words.size().x + 32.0);
    let lay_out = |text: &str, size: f32, color: Color32, rows: usize| {
        let mut job = LayoutJob::simple(text.to_string(), FontId::proportional(size), color, (width - before).max(80.0));
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('…');
        ui.painter().layout_job(job)
    };
    let sentence = lay_out(&sentence, 16.0, theme::text(), 3);
    let tip = facts.tip().map(|tip| lay_out(tip, theme::SMALL, theme::text_dim(), 2));
    let first_line = sentence.rows.first().map_or(sentence.size().y, |placed| placed.row.height());
    let height = sentence.size().y + tip.as_ref().map_or(0.0, |tip| tip.size().y + 2.0);

    let (rect, _) = ui.allocate_exact_size(vec2(width, height.max(46.0)), Sense::hover());
    let top = rect.center().y - height / 2.0;
    let mark = Rect::from_center_size(pos2(rect.left() + 8.0, top + first_line / 2.0), vec2(16.0, 16.0));
    if facts.working() {
        ui.put(mark, egui::Spinner::new().size(14.0));
    } else if let Some((words, color)) = badge {
        let plate = Rect::from_min_size(pos2(rect.left(), rect.center().y - 13.0), vec2(words.size().x + 20.0, 26.0));
        let round = CornerRadius::same(13);
        ui.painter().rect_filled(plate, round, color.gamma_multiply(0.16));
        ui.painter().rect_stroke(plate, round, egui::Stroke::new(1.0, color.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        ui.painter().galley(plate.center() - words.size() / 2.0, words, color);
    } else {
        ui.painter().circle_filled(mark.center(), 4.0, tone_color(tone));
    }
    let painter = ui.painter();
    let tip_top = top + sentence.size().y + 2.0;
    painter.galley(pos2(rect.left() + before, top), sentence, theme::text());
    if let Some(tip) = tip {
        painter.galley(pos2(rect.left() + before, tip_top), tip, theme::text_dim());
    }
}

fn message_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(egui::Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::GLASS_ROUND - 2))
        .shadow(egui::Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(if theme::is_day() { 40 } else { 110 }) })
        .inner_margin(egui::Margin::symmetric(14, 12))
}

fn primary(text: &str) -> egui::Button<'static> {
    let label = theme::title(text.to_string(), 16.0).color(Color32::WHITE);
    egui::Button::new(label).fill(theme::calm()).min_size(vec2(150.0, 38.0))
}

fn nav_button(ui: &mut Ui, icon: Icon, name: &str, open: bool, count: usize) -> egui::Response {
    nav_button_drawn(ui, name, open, count, |painter, room, color| views::icons::paint(painter, icon, room, color))
}

fn nav_button_drawn(ui: &mut Ui, name: &str, open: bool, count: usize, draw: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(56.0, 46.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered() || open, 0.12);
        let enabled = ui.is_enabled();
        let color = match (open && enabled, enabled) {
            (true, _) => theme::text(),
            (false, true) => theme::text_dim().lerp_to_gamma(theme::text(), lit),
            (false, false) => theme::text_dim().gamma_multiply(0.6),
        };
        let painter = ui.painter();
        let plate = rect.shrink2(vec2(1.0, 1.0));
        if open && enabled {
            painter.rect_filled(plate, CornerRadius::same(10), theme::text().gamma_multiply(if theme::is_day() { 0.07 } else { 0.09 }));
            let mark = Rect::from_center_size(pos2(rect.left() - 3.0, rect.center().y), vec2(3.0, 16.0));
            painter.rect_filled(mark, CornerRadius::same(2), theme::calm());
        } else if lit > 0.0 {
            painter.rect_filled(plate, CornerRadius::same(10), theme::text().gamma_multiply(0.05 * lit));
        }
        let drawing = Rect::from_center_size(pos2(rect.center().x, rect.top() + 17.0), vec2(18.0, 18.0));
        draw(painter, drawing, color);
        painter.text(pos2(rect.center().x, rect.bottom() - 10.0), egui::Align2::CENTER_CENTER, name, FontId::proportional(10.0), color);
        if count > 0 {
            let number = painter.layout_no_wrap(count.to_string(), theme::heavy(9.0), Color32::WHITE);
            let plate = Rect::from_center_size(pos2(drawing.right() + 4.0, drawing.top() + 1.0), vec2((number.size().x + 8.0).max(15.0), 15.0));
            painter.rect_filled(plate, CornerRadius::same(8), theme::calm());
            painter.galley(plate.center() - number.size() / 2.0, number, Color32::WHITE);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn play_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(160.0, 42.0), sense);
    if ui.is_rect_visible(rect) {
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), enabled && response.hovered(), 0.12);
        let painter = ui.painter();
        let round = CornerRadius::same(12);
        let strength = if enabled { 1.0 } else { 0.45 };
        if enabled {
            for step in 1..=3_u8 {
                let grown = rect.expand(f32::from(step) * 1.5).translate(vec2(0.0, 2.0));
                painter.rect_filled(grown, CornerRadius::same(12 + step), Color32::from_black_alpha(if theme::is_day() { 10 } else { 22 } / step));
            }
        }
        painter.rect_filled(rect, round, theme::calm().gamma_multiply(strength));
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.center().y));
        painter.rect_filled(top, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, Color32::from_white_alpha((16.0 + 14.0 * lit) as u8).gamma_multiply(strength));
        painter.rect_stroke(rect, round, egui::Stroke::new(1.0, Color32::from_white_alpha(40).gamma_multiply(strength)), egui::StrokeKind::Inside);
        let ink = Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.7 });
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::heavy(16.5), ink);
    }
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Plain => theme::text_dim(),
        Tone::Good => theme::good(),
        Tone::Warn => theme::warn(),
    }
}

const MOST_MENDS: u32 = 2;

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

const MOST_READS_AGAIN: u32 = 3;

fn reads_again(read_at: &str, build: &str, steam_busy: bool, tries: u32) -> bool {
    read_at != build && !steam_busy && tries < MOST_READS_AGAIN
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

fn version_before(updated_from: Option<&str>, settings: &Settings, picture_only: bool) -> Option<String> {
    if let Some(before) = updated_from {
        return Some(before.to_string());
    }
    if picture_only || !settings.notice_accepted {
        return None;
    }
    Some(settings.seen_version.clone().unwrap_or_default())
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
        assert!(!reads_again("6983", "6983", false, 0), "the same build: what was read is what is there");
        assert!(reads_again("6983", "6986", false, 0), "Dota was updated while the app was open");
        assert!(!reads_again("6983", "6986", true, 0), "not while Steam is still putting the update in place");
        assert!(reads_again("6983", "6986", false, MOST_READS_AGAIN - 1) && !reads_again("6983", "6986", false, MOST_READS_AGAIN));
        assert!(reads_again("", "6986", false, 0), "a build that could not be told when they were read");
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
}
