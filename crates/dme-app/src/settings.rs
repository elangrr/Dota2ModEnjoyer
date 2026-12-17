use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use dme_core::draft::{Mode, Rank, Role, Style};
use dme_core::fsutil;
use dme_core::launch::{GraphicsApi, LaunchOptions};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupTab {
    #[default]
    Heroes,
    Draft,
    Builds,
}

impl StartupTab {
    pub fn is_default(&self) -> bool {
        *self == StartupTab::Heroes
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub notice_accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dota_folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_found_dota: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub low_end: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub launch_map_dota: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub launch_novid: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub launch_high: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub launch_console: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub launch_nojoy: bool,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "GraphicsApi::is_default")]
    pub graphics_api: GraphicsApi,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_launch: String,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "StartupTab::is_default")]
    pub startup_tab: StartupTab,
    #[serde(default, skip_serializing_if = "is_false")]
    pub minimize_on_play: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub auto_mend: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub shop_builds: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_update: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tour_seen: bool,
    #[serde(default, skip_serializing_if = "crate::theme::Theme::is_night")]
    pub theme: crate::theme::Theme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_version: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_glass: bool,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Rank::is_default")]
    pub draft_rank: Rank,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Option::is_none")]
    pub draft_role: Option<Role>,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Style::is_default")]
    pub draft_style: Style,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Mode::is_default")]
    pub draft_mode: Mode,
    #[serde(default, deserialize_with = "pool", skip_serializing_if = "Vec::is_empty")]
    pub draft_heroes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub draft_all_heroes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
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
            draft_rank: Rank::default(),
            draft_role: None,
            draft_style: Style::default(),
            draft_mode: Mode::default(),
            draft_heroes: Vec::new(),
            draft_all_heroes: false,
            language: None,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

fn default_true() -> bool {
    true
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> dme_core::Result<()> {
        if let Some(folder) = path.parent() {
            fsutil::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| dme_core::Error::Refused(error.to_string()))?;
        fsutil::write_atomic(path, &bytes)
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
            ..Settings::default()
        };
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

        let settings = Settings {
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
            draft_rank: Rank::Immortal,
            draft_role: Some(Role::Mid),
            draft_style: Style::Lane,
            draft_mode: Mode::CaptainsMode,
            draft_heroes: vec!["npc_dota_hero_lina".to_string(), "npc_dota_hero_axe".to_string()],
            draft_all_heroes: true,
            language: Some("ru".to_string()),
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
        std::fs::write(&path, b"nonsense").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());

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
            draft_rank: Rank::Immortal,
            draft_role: Some(Role::Carry),
            draft_style: Style::Lane,
            draft_mode: Mode::CaptainsMode,
            draft_heroes: vec!["npc_dota_hero_axe".to_string()],
            draft_all_heroes: true,
        };
        settings.reset_to_defaults();
        assert!(settings.notice_accepted);
        assert!(settings.tour_seen);
        assert_eq!(settings.seen_version.as_deref(), Some("1.0.0"));
        assert_eq!(settings.dota_folder.as_deref(), Some(Path::new(r"D:\Games\dota 2 beta")));
        assert_eq!(settings.last_found_dota.as_deref(), Some(Path::new(r"C:\Steam\steamapps\common\dota 2 beta")));
        assert_eq!(settings.language.as_deref(), Some("ru"));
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
        let settings = Settings::load(&path);
        assert_eq!(settings.draft_heroes, five);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).draft_heroes, five, "and is written back whole");
    }

    #[test]
    fn a_setting_in_words_this_version_does_not_know_leaves_the_others_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"notice_accepted":true,"tour_seen":true,"draft_rank":"legend_ancient","draft_role":"jungler","draft_style":"jungle"}"#).unwrap();
        let settings = Settings::load(&path);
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
        let settings = Settings { dota_folder: Some(bad), ..Settings::default() };
        assert!(matches!(settings.save(&path), Err(dme_core::Error::Refused(_))));
    }
}
