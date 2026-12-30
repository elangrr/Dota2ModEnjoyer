use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use dme_core::draft::{Mode, Rank, Role, Style};
use dme_core::fsutil;
use dme_core::launch::{GraphicsApi, LaunchOptions};
use serde::{Deserialize, Serialize};

const HELD_FOR: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    before: Option<Box<Settings>>,
    reset: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupTab {
    #[default]
    Heroes,
    Draft,
    Builds,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub notice_accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dota_folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_found_dota: Option<PathBuf>,
    #[serde(skip_serializing_if = "is_default")]
    pub low_end: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub launch_map_dota: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub launch_novid: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub launch_high: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub launch_console: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub launch_nojoy: bool,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "GraphicsApi::is_default")]
    pub graphics_api: GraphicsApi,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub custom_launch: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub startup_tab: StartupTab,
    #[serde(skip_serializing_if = "is_default")]
    pub minimize_on_play: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub auto_mend: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub shop_builds: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub auto_update: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub tour_seen: bool,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "crate::theme::Theme::is_night")]
    pub theme: crate::theme::Theme,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_version: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub no_glass: bool,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub compact_heroes: bool,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Rank::is_default")]
    pub draft_rank: Rank,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Option::is_none")]
    pub draft_role: Option<Role>,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Style::is_default")]
    pub draft_style: Style,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Mode::is_default")]
    pub draft_mode: Mode,
    #[serde(deserialize_with = "pool", skip_serializing_if = "Vec::is_empty")]
    pub draft_heroes: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub draft_all_heroes: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip)]
    pub unread: Option<String>,
    #[serde(skip)]
    pub since_unread: Unread,
}

fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn pool<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut seen = BTreeSet::new();
    let list: Vec<String> = or_default(deserializer)?;
    Ok(list.into_iter().filter(|hero| seen.insert(hero.clone())).collect())
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            notice_accepted: false,
            dota_folder: None,
            last_found_dota: None,
            low_end: false,
            launch_map_dota: false,
            launch_novid: false,
            launch_high: false,
            launch_console: false,
            launch_nojoy: false,
            graphics_api: GraphicsApi::Default,
            custom_launch: String::new(),
            startup_tab: StartupTab::Heroes,
            minimize_on_play: false,
            auto_mend: true,
            shop_builds: false,
            auto_update: false,
            tour_seen: false,
            theme: crate::theme::Theme::default(),
            seen_version: None,
            no_glass: false,
            compact_heroes: false,
            draft_rank: Rank::default(),
            draft_role: None,
            draft_style: Style::default(),
            draft_mode: Mode::default(),
            draft_heroes: Vec::new(),
            draft_all_heroes: false,
            language: None,
            unread: None,
            since_unread: Unread::default(),
        }
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_true(value: &bool) -> bool {
    *value
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        let until = Instant::now() + HELD_FOR;
        loop {
            match read(path) {
                Ok(settings) => return settings.unwrap_or_default(),
                Err(dme_core::Error::Io { source, .. }) if fsutil::is_held(&source) && Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => return Settings { unread: Some(error.to_string()), ..Settings::default() },
            }
        }
    }

    pub fn save_at_the_start(&mut self, path: &Path) {
        if self.unread.is_none() {
            let _ = self.save(path);
        }
    }

    pub fn changes_start_here(&mut self) {
        if self.unread.is_some() {
            let now = Settings { dota_folder: None, since_unread: Unread::default(), ..self.clone() };
            self.since_unread.before = Some(Box::new(now));
        }
    }

    pub fn read_again(&mut self, path: &Path) -> dme_core::Result<()> {
        *self = read(path)?.ok_or_else(|| dme_core::Error::io("read", path, std::io::ErrorKind::NotFound.into()))?;
        Ok(())
    }

    pub fn save(&mut self, path: &Path) -> dme_core::Result<()> {
        if let Some(folder) = path.parent() {
            fsutil::create_dir_all(folder)?;
        }
        let refused = |error: serde_json::Error| dme_core::Error::Refused(error.to_string());
        if self.unread.is_some() {
            match read(path) {
                Ok(Some(mut there)) => {
                    if self.since_unread.reset {
                        there.reset_to_defaults();
                    }
                    let before = self.since_unread.before.as_deref().cloned().unwrap_or_default();
                    let merged = with_changes(&there, &before, self).map_err(refused)?;
                    fsutil::write_atomic(path, &serde_json::to_vec_pretty(&merged).map_err(refused)?)?;
                    let now = Settings { since_unread: Unread::default(), ..self.clone() };
                    self.since_unread = Unread { before: Some(Box::new(now)), reset: false };
                    return Ok(());
                }
                Err(dme_core::Error::Io { action, path, source }) if matches!(source.raw_os_error(), Some(32 | 33)) => {
                    return Err(dme_core::Error::Io { action, path, source });
                }
                Ok(None) | Err(_) => {}
            }
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(refused)?;
        let aside = if self.unread.is_some() { set_aside(path)? } else { None };
        if let Err(error) = fsutil::write_atomic(path, &bytes) {
            if let Some(aside) = aside {
                let _ = std::fs::rename(aside, path);
            }
            return Err(error);
        }
        (self.unread, self.since_unread) = (None, Unread::default());
        Ok(())
    }

    pub fn without_shop_builds(&mut self) -> bool {
        if let Some(before) = &mut self.since_unread.before {
            before.shop_builds = true;
        }
        std::mem::replace(&mut self.shop_builds, false) || self.unread.is_some()
    }

    pub fn launch_options(&self) -> LaunchOptions {
        LaunchOptions {
            low_end: self.low_end,
            map_dota: self.launch_map_dota,
            novid: self.launch_novid,
            high: self.launch_high,
            graphics_api: self.graphics_api,
            console: self.launch_console,
            nojoy: self.launch_nojoy,
            custom: self.custom_launch.clone(),
        }
    }

    pub fn reset_to_defaults(&mut self) {
        *self = Settings {
            notice_accepted: self.notice_accepted,
            tour_seen: self.tour_seen,
            seen_version: self.seen_version.clone(),
            dota_folder: self.dota_folder.clone(),
            last_found_dota: self.last_found_dota.clone(),
            language: self.language.clone(),
            since_unread: Unread { reset: self.unread.is_some(), before: self.since_unread.before.take() },
            unread: self.unread.take(),
            ..Settings::default()
        };
    }
}

fn read(path: &Path) -> dme_core::Result<Option<Settings>> {
    match fsutil::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| dme_core::Error::format(path.display().to_string(), error.to_string())),
        Err(dme_core::Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn with_changes(settings: &Settings, before: &Settings, now: &Settings) -> serde_json::Result<Settings> {
    type Fields = serde_json::Map<String, serde_json::Value>;
    let fields = |settings: &Settings| serde_json::to_value(settings).and_then(serde_json::from_value::<Fields>);
    let (mut all, before, now) = (fields(settings)?, fields(before)?, fields(now)?);
    for name in before.keys().chain(now.keys()).filter(|name| before.get(*name) != now.get(*name)) {
        match now.get(name) {
            Some(value) => all.insert(name.clone(), value.clone()),
            None => all.remove(name),
        };
    }
    serde_json::from_value(all.into())
}

fn set_aside(path: &Path) -> dme_core::Result<Option<PathBuf>> {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let aside = path.with_extension(format!("unread-{time}.json"));
    match std::fs::rename(path, &aside) {
        Ok(()) => Ok(Some(aside)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(dme_core::Error::io("keep", path, error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving_and_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep").join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let mut settings = Settings {
            notice_accepted: true,
            dota_folder: Some(PathBuf::from(r"D:\Games\dota 2 beta")),
            last_found_dota: Some(PathBuf::from(r"C:\Steam\steamapps\common\dota 2 beta")),
            low_end: true,
            launch_map_dota: true,
            launch_novid: true,
            launch_high: true,
            launch_console: true,
            launch_nojoy: true,
            graphics_api: GraphicsApi::Vulkan,
            custom_launch: "-noborder +fps_max 144".to_string(),
            startup_tab: StartupTab::Draft,
            minimize_on_play: true,
            auto_mend: false,
            shop_builds: true,
            auto_update: true,
            tour_seen: true,
            theme: crate::theme::Theme::Day,
            seen_version: Some("0.2.3".to_string()),
            no_glass: true,
            compact_heroes: true,
            draft_rank: Rank::Immortal,
            draft_role: Some(Role::Mid),
            draft_style: Style::Lane,
            draft_mode: Mode::CaptainsMode,
            draft_heroes: vec!["npc_dota_hero_lina".to_string(), "npc_dota_hero_axe".to_string()],
            draft_all_heroes: true,
            language: Some("ru".to_string()),
            unread: None,
            since_unread: Unread::default(),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert!(!Settings::default().auto_update, "the app updates by itself only if it is told to");
        assert!(Settings::default().auto_mend, "auto-mend defaults to on");

        let opts = settings.launch_options();
        assert_eq!(
            opts,
            LaunchOptions {
                low_end: true,
                map_dota: true,
                novid: true,
                high: true,
                graphics_api: GraphicsApi::Vulkan,
                console: true,
                nojoy: true,
                custom: "-noborder +fps_max 144".to_string(),
            }
        );

        std::fs::write(&path, b"{}").unwrap();
        assert_eq!(Settings::load(&path), Settings::default(), "missing fields take their defaults");
        let default_json = String::from_utf8(serde_json::to_vec(&Settings::default()).unwrap()).unwrap();
        for omitted in ["launch_console", "launch_nojoy", "graphics_api", "custom_launch", "startup_tab", "minimize_on_play", "auto_mend"] {
            assert!(!default_json.contains(omitted), "default field {omitted} should be omitted: {default_json}");
        }
    }

    #[test]
    fn unknown_graphics_api_and_startup_tab_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            br#"{"notice_accepted":true,"graphics_api":"metal","startup_tab":"arcade","auto_mend":false,"minimize_on_play":true}"#,
        )
        .unwrap();
        let loaded = Settings::load(&path);
        assert!(loaded.notice_accepted);
        assert_eq!(loaded.graphics_api, GraphicsApi::Default);
        assert_eq!(loaded.startup_tab, StartupTab::Heroes);
        assert!(!loaded.auto_mend);
        assert!(loaded.minimize_on_play);

        std::fs::write(&path, br#"{"graphics_api":"dx11","startup_tab":"builds"}"#).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.graphics_api, GraphicsApi::Dx11);
        assert_eq!(loaded.startup_tab, StartupTab::Builds);
    }

    #[test]
    fn reset_to_defaults_preserves_onboarding_dota_paths_and_language() {
        let mut settings = Settings {
            notice_accepted: true,
            tour_seen: true,
            seen_version: Some("1.0.0".to_string()),
            dota_folder: Some(PathBuf::from(r"D:\Games\dota 2 beta")),
            last_found_dota: Some(PathBuf::from(r"C:\Steam\steamapps\common\dota 2 beta")),
            language: Some("ru".to_string()),
            low_end: true,
            launch_map_dota: true,
            launch_novid: true,
            launch_high: true,
            launch_console: true,
            launch_nojoy: true,
            graphics_api: GraphicsApi::Dx11,
            custom_launch: "-threads 4".to_string(),
            startup_tab: StartupTab::Builds,
            minimize_on_play: true,
            auto_mend: false,
            shop_builds: true,
            auto_update: true,
            theme: crate::theme::Theme::Day,
            no_glass: true,
            compact_heroes: true,
            draft_rank: Rank::Immortal,
            draft_role: Some(Role::Carry),
            draft_style: Style::Lane,
            draft_mode: Mode::CaptainsMode,
            draft_heroes: vec!["npc_dota_hero_axe".to_string()],
            draft_all_heroes: true,
            unread: Some("damaged".to_string()),
            since_unread: Unread::default(),
        };
        settings.reset_to_defaults();
        assert_eq!(settings.unread.take().as_deref(), Some("damaged"), "the file is still to be kept");
        assert!(std::mem::take(&mut settings.since_unread).reset);
        assert_eq!(
            settings,
            Settings {
                notice_accepted: true,
                tour_seen: true,
                seen_version: Some("1.0.0".to_string()),
                dota_folder: Some(PathBuf::from(r"D:\Games\dota 2 beta")),
                last_found_dota: Some(PathBuf::from(r"C:\Steam\steamapps\common\dota 2 beta")),
                language: Some("ru".to_string()),
                ..Settings::default()
            }
        );
    }

    #[test]
    fn a_pool_of_more_than_three_heroes_loads_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let five = ["npc_dota_hero_axe", "npc_dota_hero_invoker", "npc_dota_hero_lina", "npc_dota_hero_puck", "npc_dota_hero_zuus"];
        std::fs::write(&path, format!(r#"{{"notice_accepted":true,"draft_heroes":{}}}"#, serde_json::to_string(&five).unwrap())).unwrap();
        let mut settings = Settings::load(&path);
        assert_eq!(settings.draft_heroes, five);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).draft_heroes, five, "and is written back whole");
    }

    #[test]
    fn a_setting_in_words_this_version_does_not_know_leaves_the_others_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"notice_accepted":true,"tour_seen":true,"draft_rank":"legend_ancient","draft_role":"jungler","draft_style":"jungle","theme":"dusk"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.theme, crate::theme::Theme::default());
        assert!(settings.notice_accepted && settings.tour_seen, "what was read before is not lost");
        assert_eq!((settings.draft_rank, settings.draft_role, settings.draft_style), (Rank::default(), None, Style::Team));
        std::fs::write(&path, br#"{"notice_accepted":true,"draft_rank":"divine","draft_role":"offlane"}"#).unwrap();
        assert_eq!((Settings::load(&path).draft_rank, Settings::load(&path).draft_role), (Rank::Divine, Some(Role::Offlane)));
    }

    #[test]
    fn a_file_from_a_version_without_the_draft_page_is_read_with_the_draft_settings_unchosen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"notice_accepted":true,"tour_seen":true,"seen_version":"0.2.3","no_glass":true}"#).unwrap();
        let settings = Settings::load(&path);
        assert!(settings.notice_accepted && settings.tour_seen && settings.no_glass);
        assert_eq!(settings.seen_version.as_deref(), Some("0.2.3"));
        assert_eq!((settings.draft_rank, settings.draft_role), (Rank::default(), None));
        assert!(settings.draft_heroes.is_empty() && !settings.draft_all_heroes, "a version without \"My heroes\" has none");
    }

    #[test]
    fn the_hero_pool_is_kept_as_a_list_in_its_order_and_one_that_is_not_a_list_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"notice_accepted":true,"draft_heroes":["npc_dota_hero_lina","npc_dota_hero_axe","npc_dota_hero_lina"]}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.draft_heroes, ["npc_dota_hero_lina", "npc_dota_hero_axe"], "in the order chosen, each once");
        std::fs::write(&path, br#"{"notice_accepted":true,"draft_heroes":"lina"}"#).unwrap();
        let settings = Settings::load(&path);
        assert!(settings.notice_accepted && settings.draft_heroes.is_empty());
        assert!(!String::from_utf8(serde_json::to_vec(&Settings::default()).unwrap()).unwrap().contains("draft_heroes"), "none is not written");
        assert!(!String::from_utf8(serde_json::to_vec(&Settings::default()).unwrap()).unwrap().contains("last_found_dota"), "empty cached path is omitted");
    }

    #[cfg(windows)]
    #[test]
    fn saving_settings_with_non_utf8_path_returns_an_error_instead_of_panicking() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let bad = PathBuf::from(OsString::from_wide(&[0xD800]));
        let mut settings = Settings { dota_folder: Some(bad), ..Settings::default() };
        assert!(matches!(settings.save(&path), Err(dme_core::Error::Refused(_))));
    }

    fn kept(folder: &Path) -> Vec<Vec<u8>> {
        let files = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
        files.filter(|file| file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("settings.unread-"))).map(|file| std::fs::read(file).unwrap()).collect()
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_kept_and_later_settings_are_saved() {
        for damaged in [&br#"{"language":"ru",}"#[..], br#"{"language":"ru","shop_builds":"yes"}"#, br#"{"notice_accepted":tr"#, b""] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            std::fs::write(&path, damaged).unwrap();
            let mut settings = Settings::load(&path);
            assert!(settings.unread.as_deref().is_some_and(|why| why.contains("settings.json")), "{:?}", settings.unread);
            assert_eq!(Settings { unread: None, ..settings.clone() }, Settings::default(), "the app opens all the same");

            settings.save_at_the_start(&path);
            assert_eq!(std::fs::read(&path).unwrap(), damaged, "not written over by the app itself");
            assert!(kept(dir.path()).is_empty());

            settings.auto_update = true;
            settings.save(&path).unwrap();
            assert_eq!(kept(dir.path()), [damaged]);
            assert_eq!(Settings::load(&path), settings);
            settings.low_end = true;
            settings.save(&path).unwrap();
            settings.no_glass = true;
            settings.save_at_the_start(&path);
            assert_eq!(kept(dir.path()), [damaged]);
            assert_eq!(Settings::load(&path), settings);
        }
    }

    #[test]
    fn settings_that_can_never_be_read_do_not_keep_later_ones_from_being_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::create_dir(&path).unwrap();
        let mut settings = Settings::load(&path);
        assert!(settings.unread.is_some());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "it is still there, under another name");
    }

    #[cfg(windows)]
    #[test]
    fn a_settings_file_that_another_program_holds_is_waited_for_and_never_lost() {
        use std::os::windows::fs::OpenOptionsExt;
        let hold = |path: &Path| std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut own = Settings { language: Some("ru".to_string()), low_end: true, ..Settings::default() };
        own.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();

        let held = hold(&path);
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(HELD_FOR / 5);
            drop(held);
        });
        assert_eq!(Settings::load(&path), own);
        letting_go.join().unwrap();

        let held = hold(&path);
        let started = Instant::now();
        let mut settings = Settings::load(&path);
        assert!(started.elapsed() < HELD_FOR * 3, "{:?}", started.elapsed());
        settings.save_at_the_start(&path);
        assert!(settings.save(&path).is_err() && settings.read_again(&path).is_err() && settings.unread.is_some());
        drop(held);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        settings.read_again(&path).unwrap();
        assert_eq!(settings, own);
        assert!(kept(dir.path()).is_empty(), "there was nothing wrong with it");
    }

    #[test]
    fn what_is_changed_without_the_settings_goes_on_top_of_them_once_they_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let own = Settings {
            notice_accepted: true,
            language: Some("ru".to_string()),
            dota_folder: Some(PathBuf::from(r"D:\Games\dota 2 beta")),
            seen_version: Some("1.0.0".to_string()),
            theme: crate::theme::Theme::Day,
            shop_builds: true,
            draft_heroes: vec!["npc_dota_hero_axe".to_string()],
            ..Settings::default()
        };
        let went_on = |chosen: Option<PathBuf>| {
            own.clone().save(&path).unwrap();
            let mut settings = Settings { unread: Some("held".to_string()), dota_folder: chosen, ..Settings::default() };
            settings.language = Some("en".to_string());
            settings.seen_version = Some("1.4.0".to_string());
            settings.changes_start_here();
            settings
        };

        let mut settings = went_on(None);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), own, "nothing was changed");
        settings.auto_update = true;
        settings.draft_heroes = vec!["npc_dota_hero_lina".to_string()];
        settings.save(&path).unwrap();
        let changed = Settings { auto_update: true, draft_heroes: vec!["npc_dota_hero_lina".to_string()], ..own.clone() };
        assert_eq!(Settings::load(&path), changed);
        assert!(!settings.shop_builds && settings.unread.is_some(), "this run goes on as it was begun");
        settings.auto_update = false;
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), Settings { auto_update: false, ..changed });

        let folder = PathBuf::from(r"E:\dota 2 beta");
        let mut settings = went_on(Some(folder.clone()));
        settings.reset_to_defaults();
        settings.low_end = true;
        settings.save(&path).unwrap();
        let mut reset = own.clone();
        reset.reset_to_defaults();
        assert_eq!(Settings::load(&path), Settings { dota_folder: Some(folder), low_end: true, ..reset });

        let mut settings = went_on(None);
        assert!(settings.without_shop_builds());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), Settings { shop_builds: false, ..own.clone() });
        assert!(kept(dir.path()).is_empty());

        let mut settings = went_on(None);
        std::fs::remove_file(&path).unwrap();
        settings.save(&path).unwrap();
        assert!(settings.unread.is_none());
        assert_eq!(Settings::load(&path), settings);
    }
}
