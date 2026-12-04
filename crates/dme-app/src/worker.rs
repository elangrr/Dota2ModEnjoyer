use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

use dme_core::apply::{EffectsFor, Pick};
use dme_core::catalog::{self, Catalog};
use dme_core::engine::{ApplyOptions, Engine, Mended, ModState, Ready, Restored, Status};
use dme_core::launch::{self, LaunchOptions};
use dme_core::loadout::same_picks;
use dme_core::shop_builds::ShopBuilds;
use dme_core::vpk::Archive;
use dme_core::{effects, process, trees};
use eframe::egui;

use crate::crash;
use crate::lang::{self, Language, T};

const WATCH: Duration = Duration::from_millis(1500);
const LOOK_AGAIN: u32 = 6;

pub enum Job {
    Load { ui_language: &'static Language, game_language: String, generation: u64 },
    Play {
        picks: Vec<Pick>,
        effects_for: EffectsFor,
        start: bool,
        launch: LaunchOptions,
        shop_builds: Option<ShopBuilds>,
    },
    Restore,
    Tidy,
    Mend {
        picks: Vec<Pick>,
        effects_for: EffectsFor,
        shop_builds: Option<ShopBuilds>,
    },
}

pub enum Reply {
    Loaded(u64, Result<Loaded, Failure>),
    Game(GameState),
    Played(Result<Played, Failure>),
    Restored(Result<Restored, Failure>),
    Tidied(Result<Restored, Failure>),
    Mended(Result<Mend, Failure>),
    Stopped(Failure),
}

pub enum Mend {
    Back,
    Later,
    Normal(Failure),
}

pub struct Loaded {
    pub catalog: Arc<Catalog>,
    pub archive: Arc<Archive>,
    pub build: String,
}

#[derive(Clone, Debug)]
pub struct GameState {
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
    told_gone: Cell<bool>,
}

impl Worker {
    pub fn start(engine: Engine, ctx: egui::Context) -> Worker {
        let (jobs, job_inbox) = mpsc::channel();
        let (reply_outbox, replies) = mpsc::channel();
        std::thread::Builder::new()
            .name("game files".to_string())
            .spawn(move || run(&engine, &job_inbox, &reply_outbox, &ctx))
            .expect("a thread can be started");
        Worker { jobs, replies, told_gone: Cell::new(false) }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    pub fn poll(&self) -> Option<Reply> {
        match self.replies.try_recv() {
            Ok(reply) => Some(reply),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) if !self.told_gone.replace(true) => {
                let details = format!("While working on the game's files, the thread for it stopped.\n{}", crash::last().unwrap_or_default());
                Some(Reply::Stopped(Failure::went_wrong(details)))
            }
            Err(TryRecvError::Disconnected) => None,
        }
    }
}

fn run(engine: &Engine, jobs: &Receiver<Job>, replies: &Sender<Reply>, ctx: &egui::Context) {
    let mut running = None;
    let mut loaded_archive: Option<(String, Arc<Archive>)> = None;
    let mut quiet: u32 = 0;
    let tell_state = |running: &mut Option<bool>| {
        if let Ok(Ok(status)) = catch_unwind(AssertUnwindSafe(|| engine.status())) {
            *running = Some(status.running);
            let _ = replies.send(Reply::Game(status.into()));
        }
    };
    tell_state(&mut running);
    ctx.request_repaint();

    loop {
        match jobs.recv_timeout(WATCH) {
            Ok(Job::Load { ui_language, game_language, generation }) => {
                let outcome = guarded(engine, "reading the game's files", || load(engine, ui_language, &game_language));
                if let Ok(loaded) = &outcome {
                    loaded_archive = (!loaded.build.is_empty()).then(|| (loaded.build.clone(), Arc::clone(&loaded.archive)));
                }
                let _ = replies.send(Reply::Loaded(generation, outcome));
            }
            Ok(Job::Play { picks, effects_for, start, launch, shop_builds }) => {
                let archive = cached_archive(engine, &loaded_archive);
                let played = guarded(engine, "putting the picks in the game", || play(engine, &picks, &effects_for, start, &launch, shop_builds.as_ref(), archive));
                let _ = replies.send(Reply::Played(played));
                tell_state(&mut running);
            }
            Ok(Job::Restore) => {
                let restored = guarded(engine, "going back to normal Dota", || engine.restore());
                let _ = replies.send(Reply::Restored(restored));
                tell_state(&mut running);
            }
            Ok(Job::Tidy) => {
                let tidied = guarded(engine, "putting a game that an update left half undone back to normal", || engine.restore());
                let _ = replies.send(Reply::Tidied(tidied));
                tell_state(&mut running);
            }
            Ok(Job::Mend { picks, effects_for, shop_builds }) => {
                let doing = "putting the picks back in after a Dota update";
                let archive = cached_archive(engine, &loaded_archive);
                let options = ApplyOptions { effects_for, archive, shop_builds: shop_builds.as_ref() };
                let mended = guarded(engine, doing, || engine.mend_with(&picks, &options)).map(|mended| match mended {
                    Mended::Back(_) => Mend::Back,
                    Mended::Later => Mend::Later,
                    Mended::Normal { why, .. } => {
                        let Failure { english, details, .. } = failure(engine, doing, &why);
                        Mend::Normal(Failure { sentence: tr!(MendFailed).to_string(), english: tr_en!(MendFailed).to_string(), details: format!("{english}\n{details}") })
                    }
                });
                let _ = replies.send(Reply::Mended(mended));
                tell_state(&mut running);
            }
            Err(RecvTimeoutError::Timeout) => {
                quiet = quiet.wrapping_add(1);
                let look_again = quiet.is_multiple_of(LOOK_AGAIN);
                if catch_unwind(process::is_dota_running).ok() == running && !look_again {
                    continue;
                }
                tell_state(&mut running);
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

struct CatalogWords(&'static Language);

impl catalog::Words for CatalogWords {
    fn persona(&self, slot: &str) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::PersonaSlot), &[("slot", &slot)])
    }

    fn effects_of(&self, ability: &str, persona: bool) -> String {
        let key = if persona { T::PersonaAbilityEffectsOf } else { T::AbilityEffectsOf };
        lang::fill_in(self.0, lang::text_in(self.0, key), &[("ability", &ability)])
    }

    fn level(&self, number: u32) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::LevelNumber), &[("number", &number)])
    }

    fn style(&self, number: u32) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::StyleNumber), &[("number", &number)])
    }

    fn no_emblem(&self) -> String {
        lang::text_in(self.0, T::NoEmblem).to_string()
    }

    fn trees(&self) -> String {
        lang::text_in(self.0, T::TreesSlot).to_string()
    }

    fn own_trees(&self) -> String {
        lang::text_in(self.0, T::OwnTrees).to_string()
    }

    fn map_as_it_is(&self) -> String {
        lang::text_in(self.0, T::MapAsItIs).to_string()
    }

    fn event_kind(&self, kind: &effects::Kind, game_name: Option<&str>) -> String {
        let own = match kind.id {
            "teleport" => Some(T::KindTeleport),
            "attack" => Some(T::KindAttack),
            "level_up" => Some(T::KindLevelUp),
            "fountain" => Some(T::KindFountain),
            "last_hit" => Some(T::KindLastHit),
            "deny" => Some(T::KindDeny),
            _ => None,
        };
        match (own, game_name) {
            (Some(key), _) => lang::text_in(self.0, key).to_string(),
            (None, Some(game)) if self.0.code != "en" => game.to_string(),
            (None, _) => kind.name.to_string(),
        }
    }

    fn tree_kind(&self, kind: &trees::Kind) -> String {
        match kind.id {
            "autumn" => lang::text_in(self.0, T::AutumnTrees).to_string(),
            "winter" => lang::text_in(self.0, T::WinterTrees).to_string(),
            "spring" => lang::text_in(self.0, T::SpringTrees).to_string(),
            _ => kind.name.to_string(),
        }
    }
}

fn load(engine: &Engine, ui_language: &'static Language, game_language: &str) -> dme_core::Result<Loaded> {
    let build = engine.dota.version().map(|version| version.build).unwrap_or_default();
    let archive = Arc::new(Archive::open(&engine.dota.game_archive())?);
    let catalog = Arc::new(Catalog::load_cached(&engine.dota, &archive, game_language, &CatalogWords(ui_language), &engine.data_dir)?);
    Ok(Loaded { catalog, archive, build })
}

fn cached_archive<'a>(engine: &Engine, cache: &'a Option<(String, Arc<Archive>)>) -> Option<&'a Archive> {
    let (build, archive) = cache.as_ref()?;
    let now = engine.dota.version().ok()?.build;
    (now == *build).then_some(archive.as_ref())
}

fn play(
    engine: &Engine,
    picks: &[Pick],
    effects_for: &EffectsFor,
    start: bool,
    launch: &LaunchOptions,
    shop_builds: Option<&ShopBuilds>,
    archive: Option<&Archive>,
) -> dme_core::Result<Played> {
    let options = ApplyOptions { effects_for: effects_for.clone(), archive, shop_builds };
    let ready = engine.make_ready_with(picks, &options)?;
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
        let worker = Worker { jobs, replies, told_gone: Cell::new(false) };
        assert!(matches!(worker.poll(), Some(Reply::Stopped(failure)) if failure.sentence == tr!(WentWrong)));
        assert!(worker.poll().is_none());
    }
}
