use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, SystemTime};

use dme_core::apply::{EffectsFor, Pick};
use dme_core::builds::{Builds, GameTexts};
use dme_core::catalog::Catalog;
use dme_core::draft::{Rank, Role};
use dme_core::engine::{ApplyOptions, Engine, Mended, ModState, Ready, Restored, Status};
use dme_core::launch::{self, LaunchOptions};
use dme_core::loadout::same_picks;
use dme_core::process;
use dme_core::shop_builds::{self, ShopBuilds};
use dme_core::vpk::Archive;
use eframe::egui;

use crate::crash;
use crate::lang::Language;
use crate::lang::words::CatalogWords;

const WATCH: Duration = Duration::from_millis(1500);
const LOOK_AGAIN: u32 = 6;

#[allow(dead_code, reason = "adopted by app-shell to move shop_builds generation off the UI thread")]
pub(crate) struct ShopBuildsInput {
    pub builds: Arc<Builds>,
    pub texts: Arc<GameTexts>,
    pub rank: Rank,
    pub role: Option<Role>,
}

pub enum Job {
    Load { ui_language: &'static Language, game_language: String, generation: u64, force_fresh: bool },
    Inspect {
        selected: dme_core::loadout::Loadout,
        reply: Sender<Option<(dme_core::engine::SetupCheck, bool)>>,
    },
    Play {
        picks: Vec<Pick>,
        effects_for: EffectsFor,
        start: bool,
        force: bool,
        launch: LaunchOptions,
        shop_builds: Option<Arc<ShopBuilds>>,
        shop_input: Option<ShopBuildsInput>,
    },
    Restore,
    Tidy,
    Mend {
        picks: Vec<Pick>,
        effects_for: EffectsFor,
        shop_builds: Option<Arc<ShopBuilds>>,
    },
}

pub enum Reply {
    Loaded(u64, Result<Loaded, Failure>),
    Game(GameState),
    Played(Result<Played, Failure>),
    Restored(Result<Restored, Failure>),
    Tidied(Result<Restored, Failure>),
    Mended(Result<Mend, Failure>),
    Stopped { failure: Failure, spawn_failed: bool },
}

pub enum Mend {
    Back,
    Later,
    Normal(Failure),
}

pub struct Loaded {
    pub archive_stamp: FileStamp,
    pub catalog: Arc<Catalog>,
    pub archive: Arc<Archive>,
    pub build: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameState {
    pub archive_stamp: FileStamp,
    pub running: bool,
    pub mods: ModState,
    pub applied: Vec<Pick>,
    pub effects_for: EffectsFor,
    pub package_is_current: bool,
    pub steam_busy: bool,
    pub build: String,
    pub undone: bool,
    pub shop_builds_tag: String,
}

impl GameState {
    pub fn shows(&self, picks: &[Pick], effects_for: &EffectsFor, shop_tag: &str) -> bool {
        self.mods == ModState::On
            && self.package_is_current
            && same_picks(&self.applied, picks)
            && self.effects_for == *effects_for
            && self.shop_builds_tag == shop_tag
    }
}

impl From<Status> for GameState {
    fn from(status: Status) -> GameState {
        GameState {
            archive_stamp: None,
            undone: status.undone_by_an_update(),
            running: status.running,
            mods: status.state,
            applied: status.picks,
            effects_for: status.effects_for,
            package_is_current: status.package_is_current,
            steam_busy: status.steam_busy,
            build: status.version.build,
            shop_builds_tag: status.shop_builds_tag,
        }
    }
}

pub struct Played {
    pub ready: Ready,
    pub started: bool,
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub sentence: String,
    pub english: String,
    pub details: String,
}

impl Failure {
    pub fn went_wrong(details: String) -> Failure {
        Failure { sentence: tr!(WentWrong).to_string(), english: tr_en!(WentWrong).to_string(), details }
    }
}

pub struct Worker {
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    latest_load_gen: Arc<AtomicU64>,
    has_load_gen: Arc<AtomicBool>,
    spawn_error: Option<String>,
    told_gone: Cell<bool>,
}

impl Worker {
    pub fn start(engine: Engine, ctx: egui::Context) -> Worker {
        let (jobs, job_inbox) = mpsc::channel();
        let (reply_outbox, replies) = mpsc::channel();
        let latest_load_gen = Arc::new(AtomicU64::new(0));
        let has_load_gen = Arc::new(AtomicBool::new(false));
        let (gen_for_thread, has_gen_for_thread) = (Arc::clone(&latest_load_gen), Arc::clone(&has_load_gen));
        let spawn_error = std::thread::Builder::new()
            .name("game files".to_string())
            .spawn(move || run(&engine, &job_inbox, &reply_outbox, &ctx, &gen_for_thread, &has_gen_for_thread))
            .err()
            .map(|error| error.to_string());
        Worker { jobs, replies, latest_load_gen, has_load_gen, spawn_error, told_gone: Cell::new(false) }
    }

    pub fn send(&self, job: Job) {
        if let Job::Load { generation, .. } = &job {
            self.latest_load_gen.store(*generation, Ordering::Release);
            self.has_load_gen.store(true, Ordering::Release);
        }
        let _ = self.jobs.send(job);
    }

    pub fn poll(&self) -> Option<Reply> {
        match self.replies.try_recv() {
            Ok(reply) => Some(reply),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) if !self.told_gone.replace(true) => {
                let (spawn_failed, details) = match &self.spawn_error {
                    Some(error) => (true, format!("Could not start the background thread for the game's files: {error}")),
                    None => (false, format!("While working on the game's files, the thread for it stopped.\n{}", crash::last().unwrap_or_default())),
                };
                Some(Reply::Stopped { failure: Failure::went_wrong(details), spawn_failed })
            }
            Err(TryRecvError::Disconnected) => None,
        }
    }
}

pub(crate) type FileStamp = Option<(u64, Option<SystemTime>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusFilesStamp {
    signatures: FileStamp,
    gameinfo_branch: FileStamp,
    steam_inf: FileStamp,
    app_manifest: FileStamp,
    game_archive: FileStamp,
    mod_package: FileStamp,
    mod_chunks: Vec<(String, FileStamp)>,
    state_file: FileStamp,
}

fn file_stamp(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

fn mod_chunks_stamp(mod_dir: &Path) -> Vec<(String, FileStamp)> {
    let Ok(entries) = std::fs::read_dir(mod_dir) else {
        return Vec::new();
    };
    let mut chunks = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("pak01_") && name.ends_with(".vpk") && name != "pak01_dir.vpk" {
            chunks.push((name, file_stamp(&entry.path())));
        }
    }
    chunks.sort_by(|a, b| a.0.cmp(&b.0));
    chunks
}

fn status_files_stamp(engine: &Engine) -> StatusFilesStamp {
    StatusFilesStamp {
        signatures: file_stamp(&engine.dota.signatures()),
        gameinfo_branch: file_stamp(&engine.dota.gameinfo_branch()),
        steam_inf: file_stamp(&engine.dota.steam_inf()),
        app_manifest: engine.dota.app_manifest().as_deref().and_then(file_stamp),
        game_archive: file_stamp(&engine.dota.game_archive()),
        mod_package: file_stamp(&engine.dota.mod_package()),
        mod_chunks: mod_chunks_stamp(&engine.dota.mod_dir()),
        state_file: file_stamp(&engine.data_dir.join("state.json")),
    }
}

fn is_stale_load(latest_load_gen: &AtomicU64, has_load_gen: &AtomicBool, generation: u64) -> bool {
    has_load_gen.load(Ordering::Acquire) && latest_load_gen.load(Ordering::Acquire) != generation
}

fn tell_state(
    engine: &Engine,
    replies: &Sender<Reply>,
    last_state: &mut Option<GameState>,
    last_stamp: &mut Option<StatusFilesStamp>,
) -> bool {
    let stamp = status_files_stamp(engine);
    if let Ok(Ok(status)) = catch_unwind(AssertUnwindSafe(|| engine.status())) {
        let mut state: GameState = status.into();
        state.archive_stamp = stamp.game_archive;
        *last_stamp = Some(stamp);
        if last_state.as_ref() != Some(&state) {
            *last_state = Some(state.clone());
            let _ = replies.send(Reply::Game(state));
            return true;
        }
    }
    false
}

type CachedArchive = (String, FileStamp, Arc<Archive>);

fn run(
    engine: &Engine,
    jobs: &Receiver<Job>,
    replies: &Sender<Reply>,
    ctx: &egui::Context,
    latest_load_gen: &AtomicU64,
    has_load_gen: &AtomicBool,
) {
    let mut last_state: Option<GameState> = None;
    let mut last_stamp: Option<StatusFilesStamp> = None;
    let mut loaded_archive: Option<CachedArchive> = None;
    let mut quiet: u32 = 0;

    let mut pending_job: Option<Job> = None;
    let mut disconnected = false;
    let mut initial_status: Option<(StatusFilesStamp, GameState)> = None;
    std::thread::scope(|scope| {
        let status_task = scope.spawn(|| {
            let stamp = status_files_stamp(engine);
            let status = catch_unwind(AssertUnwindSafe(|| engine.status())).ok()?.ok()?;
            let mut state: GameState = status.into();
            state.archive_stamp = stamp.game_archive;
            let _ = replies.send(Reply::Game(state.clone()));
            ctx.request_repaint();
            Some((stamp, state))
        });
        match jobs.recv_timeout(Duration::from_millis(200)) {
            Ok(Job::Load { ui_language, game_language, generation, force_fresh }) => {
                if !is_stale_load(latest_load_gen, has_load_gen, generation) {
                    let outcome = guarded(engine, "reading the game's files", || load(engine, ui_language, &game_language, &loaded_archive, force_fresh));
                    if let Ok(loaded) = &outcome {
                        cache_loaded_archive(loaded, &mut loaded_archive);
                    }
                    let _ = replies.send(Reply::Loaded(generation, outcome));
                    ctx.request_repaint();
                }
            }
            Ok(other) => pending_job = Some(other),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => disconnected = true,
        }
        initial_status = status_task.join().ok().flatten();
    });
    if disconnected {
        return;
    }
    if let Some((stamp, state)) = initial_status {
        last_stamp = Some(stamp);
        last_state = Some(state);
    }

    loop {
        let next = match pending_job.take() {
            Some(job) => Ok(job),
            None => jobs.recv_timeout(WATCH),
        };
        match next {
            Ok(Job::Load { ui_language, game_language, generation, force_fresh }) => {
                if is_stale_load(latest_load_gen, has_load_gen, generation) {
                    continue;
                }
                let outcome = guarded(engine, "reading the game's files", || load(engine, ui_language, &game_language, &loaded_archive, force_fresh));
                if let Ok(loaded) = &outcome {
                    cache_loaded_archive(loaded, &mut loaded_archive);
                }
                let _ = replies.send(Reply::Loaded(generation, outcome));
            }
            Ok(Job::Inspect { selected, reply }) => {
                let checked = catch_unwind(AssertUnwindSafe(|| {
                    let check = engine.check_setup(&selected);
                    let presets = crate::presets::Presets::load(&engine.data_dir.join(crate::app::PRESETS_FILE)).is_ok();
                    (check, presets)
                }));
                let _ = reply.send(checked.ok());
            }
            Ok(Job::Play { picks, effects_for, start, force, launch, shop_builds, shop_input }) => {
                let archive = cached_archive(engine, &loaded_archive);
                let played = guarded(engine, "putting the picks in the game", || {
                    let mut generated = None;
                    let shop = resolve_shop_builds(shop_builds.as_deref(), shop_input.as_ref(), &mut generated);
                    let options = ApplyOptions { effects_for, archive, shop_builds: shop };
                    play(engine, &picks, start, &launch, &options, force)
                });
                let _ = replies.send(Reply::Played(played));
                tell_state(engine, replies, &mut last_state, &mut last_stamp);
            }
            Ok(Job::Restore) => {
                let restored = guarded(engine, "going back to normal Dota", || engine.restore());
                let _ = replies.send(Reply::Restored(restored));
                tell_state(engine, replies, &mut last_state, &mut last_stamp);
            }
            Ok(Job::Tidy) => {
                let tidied = guarded(engine, "putting a game that an update left half undone back to normal", || engine.restore());
                let _ = replies.send(Reply::Tidied(tidied));
                tell_state(engine, replies, &mut last_state, &mut last_stamp);
            }
            Ok(Job::Mend { picks, effects_for, shop_builds }) => {
                let doing = "putting the picks back in after a Dota update";
                let archive = cached_archive(engine, &loaded_archive);
                let options = ApplyOptions { effects_for, archive, shop_builds: shop_builds.as_deref() };
                let mended = guarded(engine, doing, || engine.mend_with(&picks, &options)).map(|mended| match mended {
                    Mended::Back(_) => Mend::Back,
                    Mended::Later => Mend::Later,
                    Mended::Normal { why, .. } => {
                        let Failure { english, details, .. } = failure(engine, doing, &why);
                        Mend::Normal(Failure { sentence: tr!(MendFailed).to_string(), english: tr_en!(MendFailed).to_string(), details: format!("{english}\n{details}") })
                    }
                });
                let _ = replies.send(Reply::Mended(mended));
                tell_state(engine, replies, &mut last_state, &mut last_stamp);
            }
            Err(RecvTimeoutError::Timeout) => {
                quiet = quiet.wrapping_add(1);
                let look_again = quiet.is_multiple_of(LOOK_AGAIN);
                let files_changed = look_again && last_stamp.as_ref() != Some(&status_files_stamp(engine));
                if !files_changed {
                    let running = last_state.as_ref().map(|state| state.running);
                    if catch_unwind(process::is_dota_running).ok() == running {
                        continue;
                    }
                }
                if !tell_state(engine, replies, &mut last_state, &mut last_stamp) {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        ctx.request_repaint();
    }
}

fn guarded<T>(engine: &Engine, doing: &str, work: impl FnOnce() -> dme_core::Result<T>) -> Result<T, Failure> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => done.map_err(|error| failure(engine, doing, &error)),
        Err(_) => Err(Failure::went_wrong(format!("While {doing}:\n{}", crash::last().unwrap_or_default()))),
    }
}

fn cache_loaded_archive(loaded: &Loaded, slot: &mut Option<CachedArchive>) {
    if !loaded.build.is_empty() {
        *slot = Some((loaded.build.clone(), loaded.archive_stamp, Arc::clone(&loaded.archive)));
    }
}

fn load(
    engine: &Engine,
    ui_language: &'static Language,
    game_language: &str,
    cached: &Option<CachedArchive>,
    force_fresh: bool,
) -> dme_core::Result<Loaded> {
    if force_fresh {
        dme_core::catalog::clear_cache(&engine.data_dir);
    }
    let build = engine.dota.version().map(|version| version.build).unwrap_or_default();
    let archive_path = engine.dota.game_archive();
    let current_stamp = file_stamp(&archive_path);
    let archive = match cached {
        Some((cached_build, cached_stamp, archive))
            if !force_fresh && !build.is_empty() && *cached_build == build && *cached_stamp == current_stamp =>
        {
            Arc::clone(archive)
        }
        _ => Arc::new(Archive::open(&archive_path)?),
    };
    let catalog = Arc::new(Catalog::load_cached(&engine.dota, &archive, game_language, &CatalogWords(ui_language), &engine.data_dir)?);
    Ok(Loaded { catalog, archive, build, archive_stamp: current_stamp })
}

fn cached_archive<'a>(engine: &Engine, cache: &'a Option<CachedArchive>) -> Option<&'a Archive> {
    let (build, stamp, archive) = cache.as_ref()?;
    let now = engine.dota.version().ok()?.build;
    (now == *build && file_stamp(&engine.dota.game_archive()) == *stamp).then_some(archive.as_ref())
}

fn resolve_shop_builds<'a>(ready: Option<&'a ShopBuilds>, input: Option<&ShopBuildsInput>, slot: &'a mut Option<ShopBuilds>) -> Option<&'a ShopBuilds> {
    if let Some(ready) = ready {
        return Some(ready);
    }
    let input = input?;
    let generated = shop_builds::generate(&input.builds, &input.texts, input.rank, input.role);
    if generated.files.is_empty() {
        return None;
    }
    Some(slot.insert(generated))
}

fn play(
    engine: &Engine, picks: &[Pick], start: bool, launch: &LaunchOptions, options: &ApplyOptions<'_>, force: bool,
) -> dme_core::Result<Played> {
    let ready = if force && (!picks.is_empty() || options.shop_builds.is_some()) {
        Ready::Applied(engine.apply_with(picks, options)?)
    } else {
        engine.make_ready_with(picks, options)?
    };
    let started = start && !process::is_dota_running();
    if started {
        launch::start_dota_with(launch)?;
    }
    Ok(Played { ready, started })
}

fn failure(engine: &Engine, doing: &str, error: &dme_core::Error) -> Failure {
    let build = engine.dota.version().map_or_else(|_| "unknown".to_string(), |version| version.build);
    Failure {
        sentence: crate::lang::words::error(error, engine.dota.root()),
        english: error.plain(engine.dota.root()),
        details: format!(
            "Dota 2 Mod Enjoyer {}\nWhile {doing}: {error}\n{error:?}\nDota 2 build {build} in {}\nData in {}",
            env!("CARGO_PKG_VERSION"),
            engine.dota.root().display(),
            engine.data_dir.display(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::dota::DotaInstall;

    fn engine(root: &std::path::Path) -> Engine {
        let dota = root.join("dota 2 beta");
        std::fs::create_dir_all(dota.join(r"game\bin\win64")).unwrap();
        std::fs::write(dota.join(r"game\bin\win64\dota2.exe"), b"").unwrap();
        Engine { dota: DotaInstall::at(&dota).unwrap(), data_dir: root.join("data"), refuse_while_running: true }
    }

    fn minimal_dota_files(engine: &Engine, build: &str) {
        std::fs::create_dir_all(engine.dota.root().join(r"game\dota")).unwrap();
        std::fs::write(engine.dota.steam_inf(), format!("ClientVersion={build}\nVersionDate=Dec 1 2026\n")).unwrap();
        let branch = b"\"GameInfo\"\n{\n\tFileSystem\n\t{\n\t\tSearchPaths\n\t\t{\n\t\t\tGame\tdota\n\t\t}\n\t}\n}\n";
        std::fs::write(engine.dota.gameinfo_branch(), branch).unwrap();
        let line = dme_core::signatures::make_line(r"..\..\..\game\dota\gameinfo_branchspecific.gi", branch);
        let sigs = format!("{line}\nDIGEST:00\n");
        std::fs::write(engine.dota.signatures(), sigs).unwrap();
    }

    #[test]
    fn work_that_goes_wrong_inside_the_app_ends_in_a_failure_and_not_in_silence() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        crash::watch(dir.path());
        let failure = std::thread::scope(|scope| {
            let worked = scope.spawn(|| guarded(&engine, "putting the picks in the game", || -> dme_core::Result<()> { panic!("a test of what happens") }));
            worked.join().expect("the thread goes on").unwrap_err()
        });
        assert_eq!(failure.sentence, tr!(WentWrong));
        assert!(failure.details.starts_with("While putting the picks in the game:\n"), "{}", failure.details);
        assert!(failure.details.contains("a test of what happens"), "{}", failure.details);
        assert!(!dir.path().join(crash::FILE).exists(), "the app goes on: that is no crash");

        let held = dme_core::Error::io("write", &engine.dota.signatures(), std::io::Error::from_raw_os_error(32));
        let failure = guarded(&engine, "putting the picks in the game", || Err::<(), _>(held)).unwrap_err();
        assert!(failure.sentence.contains("antivirus") && !failure.sentence.contains("os error"), "{}", failure.sentence);
        assert!(failure.details.contains("os error 32"), "{}", failure.details);
    }

    #[test]
    fn a_thread_that_is_gone_is_told_of_once() {
        let (jobs, _) = mpsc::channel();
        let (outbox, replies) = mpsc::channel::<Reply>();
        drop(outbox);
        let worker = Worker {
            jobs,
            replies,
            latest_load_gen: Arc::new(AtomicU64::new(0)),
            has_load_gen: Arc::new(AtomicBool::new(false)),
            spawn_error: None,
            told_gone: Cell::new(false),
        };
        assert!(matches!(worker.poll(), Some(Reply::Stopped { failure, spawn_failed: false }) if failure.sentence == tr!(WentWrong)));
        assert!(worker.poll().is_none());

        let (jobs2, _) = mpsc::channel();
        let (outbox2, replies2) = mpsc::channel::<Reply>();
        drop(outbox2);
        let failed_spawn = Worker {
            jobs: jobs2,
            replies: replies2,
            latest_load_gen: Arc::new(AtomicU64::new(0)),
            has_load_gen: Arc::new(AtomicBool::new(false)),
            spawn_error: Some("resource exhausted".to_string()),
            told_gone: Cell::new(false),
        };
        assert!(matches!(failed_spawn.poll(), Some(Reply::Stopped { spawn_failed: true, .. })));
        assert!(failed_spawn.poll().is_none());
    }

    #[test]
    fn tell_state_sends_only_when_game_state_changes_and_stamps_detect_disk_edits() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        minimal_dota_files(&engine, "7035");
        let (tx, rx) = mpsc::channel();
        let (mut last_state, mut last_stamp) = (None, None);

        assert!(tell_state(&engine, &tx, &mut last_state, &mut last_stamp), "first call sends state");
        let first = match rx.try_recv().unwrap() {
            Reply::Game(state) => state,
            _ => panic!("expected Reply::Game"),
        };
        assert_eq!(first.build, "7035");

        assert!(!tell_state(&engine, &tx, &mut last_state, &mut last_stamp));
        assert!(rx.try_recv().is_err());
        let stamp_before = status_files_stamp(&engine);
        assert_eq!(last_stamp.as_ref(), Some(&stamp_before));

        std::fs::write(engine.dota.game_archive(), b"changed directory").unwrap();
        assert!(tell_state(&engine, &tx, &mut last_state, &mut last_stamp));
        let Reply::Game(hotfix) = rx.try_recv().unwrap() else { panic!("expected hotfix") };
        assert_eq!(hotfix.build, first.build);
        assert_ne!(hotfix.archive_stamp, first.archive_stamp);

        std::fs::write(engine.dota.steam_inf(), "ClientVersion=7036\nVersionDate=Dec 2 2026\n").unwrap();
        assert_ne!(status_files_stamp(&engine), stamp_before);
        assert!(tell_state(&engine, &tx, &mut last_state, &mut last_stamp));
        let second = match rx.try_recv().unwrap() {
            Reply::Game(state) => state,
            _ => panic!("expected Reply::Game"),
        };
        assert_eq!(second.build, "7036");
        assert_ne!(first, second);

        let mod_dir = engine.dota.mod_dir();
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(mod_dir.join("pak01_000.vpk"), b"chunk0").unwrap();
        let with_chunk0 = status_files_stamp(&engine);
        std::fs::write(mod_dir.join("pak01_001.vpk"), b"chunk1").unwrap();
        let with_chunk1 = status_files_stamp(&engine);
        assert_ne!(with_chunk0, with_chunk1, "adding pak01_001.vpk must change stamp");
        std::fs::write(mod_dir.join("pak01_001.vpk"), b"chunk1-longer").unwrap();
        let edited_chunk1 = status_files_stamp(&engine);
        assert_ne!(with_chunk1, edited_chunk1, "resizing pak01_001.vpk must change stamp");
        std::fs::remove_file(mod_dir.join("pak01_001.vpk")).unwrap();
        assert_eq!(status_files_stamp(&engine), with_chunk0, "removing pak01_001.vpk restores previous stamp");
    }

    #[test]
    fn obsolete_queued_load_generations_are_skipped() {
        let latest = AtomicU64::new(0);
        let has = AtomicBool::new(false);
        assert!(!is_stale_load(&latest, &has, 1));
        latest.store(2, Ordering::Release);
        has.store(true, Ordering::Release);
        assert!(is_stale_load(&latest, &has, 1));
        assert!(!is_stale_load(&latest, &has, 2));
    }
}
