use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::dota;
use crate::error::{Error, Result};

pub const DOTA_APP_ID: &str = "570";

pub type Setting = (&'static str, &'static str);

pub const LOW_END: &[Setting] = &[
    ("cl_globallight_shadow_mode", "0"),
    ("dota_cheap_water", "1"),
    ("r_deferred_simple_light", "1"),
    ("r_deferred_additive_pass", "0"),
    ("r_deferred_specular", "0"),
    ("r_deferred_specular_bloom", "0"),
    ("r_deferred_height_fog", "0"),
    ("r_ssao", "0"),
    ("r_dota_fxaa", "0"),
    ("r_dota_normal_maps", "0"),
    ("r_dota_allow_parallax_mapping", "0"),
    ("r_grass_quality", "0"),
    ("r_dota_allow_wind_on_trees", "0"),
    ("dota_ambient_creatures", "0"),
    ("dota_ambient_cloth", "0"),
    ("dota_portrait_animate", "0"),
    ("r_dashboard_render_quality", "0"),
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsApi {
    #[default]
    Default,
    Dx11,
    Vulkan,
}

impl GraphicsApi {
    pub fn is_default(&self) -> bool {
        *self == GraphicsApi::Default
    }

    pub fn flag(self) -> Option<&'static str> {
        match self {
            GraphicsApi::Default => None,
            GraphicsApi::Dx11 => Some("-dx11"),
            GraphicsApi::Vulkan => Some("-vulkan"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub low_end: bool,
    pub map_dota: bool,
    pub novid: bool,
    pub high: bool,
    pub graphics_api: GraphicsApi,
    pub console: bool,
    pub nojoy: bool,
    pub custom: String,
}

const MAX_CUSTOM_TOKENS: usize = 24;
const MAX_CUSTOM_TOKEN_LEN: usize = 64;

const BLOCKED_CUSTOM_FLAGS: &[&str] = &[
    "-applaunch",
    "-login",
    "-shutdown",
    "-exit",
    "-silent",
    "-clearbeta",
    "-cef-enable-debugging",
    "-bigpicture",
    "-gamepadui",
    "-tenfoot",
    "-vr",
    "-noverifyfiles",
    "-validate",
    "-noreactlogin",
    "-insecure",
    "-override_vpk",
    "-enable_addons",
    "-game",
    "-language",
    "-exec",
    "+exec",
    "-sv_cheats",
    "+sv_cheats",
    "-map",
    "+map",
    "-tools",
    "-dev",
    "-usercon",
    "+rcon_password",
    "-condebug",
    "-conlogfile",
    "-consolelog",
    "-allowdebug",
];

fn is_valid_flag_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.len() < 2 || bytes.len() > MAX_CUSTOM_TOKEN_LEN {
        return false;
    }
    if !matches!(bytes[0], b'-' | b'+') || !bytes[1].is_ascii_alphabetic() {
        return false;
    }
    bytes[2..].iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn is_valid_value_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CUSTOM_TOKEN_LEN || token.contains("..") {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_blocked_flag(lower: &str) -> bool {
    BLOCKED_CUSTOM_FLAGS.contains(&lower)
}

pub fn validate_custom_args(raw: &str) -> (Vec<String>, Vec<String>) {
    let mut accepted: Vec<String> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();
    let mut seen_flags: Vec<String> = Vec::new();
    let mut can_take_value = false;

    for (index, token) in raw.split_whitespace().enumerate() {
        if index >= MAX_CUSTOM_TOKENS || !token.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
            rejected.push(token.to_string());
            can_take_value = false;
            continue;
        }
        if token.starts_with(['-', '+']) {
            can_take_value = false;
            if !is_valid_flag_token(token) {
                rejected.push(token.to_string());
                continue;
            }
            let lower = token.to_ascii_lowercase();
            if is_blocked_flag(&lower) {
                rejected.push(token.to_string());
                continue;
            }
            let conflicts_api = (lower == "-dx11" && seen_flags.iter().any(|s| s == "-vulkan"))
                || (lower == "-vulkan" && seen_flags.iter().any(|s| s == "-dx11"));
            if conflicts_api || seen_flags.iter().any(|s| s == &lower) {
                rejected.push(token.to_string());
                continue;
            }
            seen_flags.push(lower);
            accepted.push(token.to_string());
            can_take_value = true;
        } else if can_take_value && is_valid_value_token(token) {
            accepted.push(token.to_string());
            can_take_value = false;
        } else {
            rejected.push(token.to_string());
            can_take_value = false;
        }
    }
    (accepted, rejected)
}

pub fn settings(low_end: bool) -> &'static [Setting] {
    if low_end { LOW_END } else { &[] }
}

pub fn start_dota(settings: &[Setting]) -> Result<()> {
    spawn_steam(launch_arguments(settings))
}

pub fn start_dota_with(options: &LaunchOptions) -> Result<()> {
    spawn_steam(launch_arguments_for(options))
}

fn spawn_steam(arguments: Vec<String>) -> Result<()> {
    let steam = find_steam(&dota::steam_folders()).ok_or(Error::NoSteam)?;
    Command::new(&steam)
        .args(arguments)
        .spawn()
        .map(drop)
        .map_err(|error| Error::Launch(format!("{} did not start ({error}).", steam.display())))
}

fn find_steam(folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().map(|folder| folder.join("steam.exe")).find(|program| program.is_file())
}

fn launch_arguments(settings: &[Setting]) -> Vec<String> {
    let mut arguments = vec!["-applaunch".to_string(), DOTA_APP_ID.to_string()];
    for (name, value) in settings {
        arguments.extend([format!("+{name}"), value.to_string()]);
    }
    arguments
}

pub fn launch_arguments_for(options: &LaunchOptions) -> Vec<String> {
    let mut arguments = vec!["-applaunch".to_string(), DOTA_APP_ID.to_string()];
    if options.map_dota {
        arguments.extend(["-map".to_string(), "dota".to_string()]);
    }
    if options.novid {
        arguments.push("-novid".to_string());
    }
    if options.high {
        arguments.push("-high".to_string());
    }
    if options.console {
        arguments.push("-console".to_string());
    }
    if options.nojoy {
        arguments.push("-nojoy".to_string());
    }
    if let Some(api_flag) = options.graphics_api.flag() {
        arguments.push(api_flag.to_string());
    }
    let (custom, _) = validate_custom_args(&options.custom);
    let mut skip_next_value = false;
    for token in custom {
        if token.starts_with(['-', '+']) {
            let duplicate_structured = (options.novid && token.eq_ignore_ascii_case("-novid"))
                || (options.high && token.eq_ignore_ascii_case("-high"))
                || (options.console && token.eq_ignore_ascii_case("-console"))
                || (options.nojoy && token.eq_ignore_ascii_case("-nojoy"))
                || (!options.graphics_api.is_default()
                    && (token.eq_ignore_ascii_case("-dx11") || token.eq_ignore_ascii_case("-vulkan")));
            skip_next_value = duplicate_structured;
            if !duplicate_structured {
                arguments.push(token);
            }
        } else if !skip_next_value {
            arguments.push(token);
        } else {
            skip_next_value = false;
        }
    }
    for (name, value) in settings(options.low_end) {
        arguments.extend([format!("+{name}"), value.to_string()]);
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_is_found_in_the_first_folder_that_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let (empty, real, other) = (dir.path().join("empty"), dir.path().join("real"), dir.path().join("other"));
        for folder in [&empty, &real, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        assert_eq!(find_steam(&[empty.clone(), real.clone()]), None);

        std::fs::write(real.join("steam.exe"), b"").unwrap();
        std::fs::write(other.join("steam.exe"), b"").unwrap();
        assert_eq!(find_steam(&[empty, real.clone(), other]), Some(real.join("steam.exe")));
        assert_eq!(find_steam(&[]), None);
    }

    #[test]
    fn steam_is_asked_to_start_dota() {
        assert_eq!(launch_arguments(&[]), ["-applaunch", "570"]);
        assert_eq!(launch_arguments(settings(false)), ["-applaunch", "570"]);
    }

    #[test]
    fn settings_for_the_game_follow_its_number() {
        let arguments = launch_arguments(&[("dota_cheap_water", "1"), ("r_ssao", "0")]);
        assert_eq!(arguments, ["-applaunch", "570", "+dota_cheap_water", "1", "+r_ssao", "0"]);
        assert_eq!(launch_arguments(settings(true)).len(), 2 + 2 * LOW_END.len());
    }

    #[test]
    fn launch_options_pass_boosters_before_low_end_settings() {
        assert_eq!(launch_arguments_for(&LaunchOptions::default()), ["-applaunch", "570"]);
        let all = LaunchOptions { low_end: true, map_dota: true, novid: true, high: true, ..LaunchOptions::default() };
        let args = launch_arguments_for(&all);
        assert_eq!(&args[..6], ["-applaunch", "570", "-map", "dota", "-novid", "-high"]);
        assert_eq!(args.len(), 6 + 2 * LOW_END.len());

        let only_map = LaunchOptions { map_dota: true, ..LaunchOptions::default() };
        assert_eq!(launch_arguments_for(&only_map), ["-applaunch", "570", "-map", "dota"]);
    }

    #[test]
    fn graphics_api_and_custom_args_validate_sanitize_and_deduplicate() {
        assert!(GraphicsApi::Default.is_default() && GraphicsApi::Default.flag().is_none());
        assert_eq!(GraphicsApi::Dx11.flag(), Some("-dx11"));
        assert_eq!(GraphicsApi::Vulkan.flag(), Some("-vulkan"));
        assert_eq!(serde_json::to_string(&GraphicsApi::Dx11).unwrap(), "\"dx11\"");
        assert_eq!(serde_json::from_str::<GraphicsApi>("\"vulkan\"").unwrap(), GraphicsApi::Vulkan);

        let (ok, bad) = validate_custom_args(
            "-prewarm -threads 4 +fps_max 144 -insecure -override_vpk -enable_addons -game foo -language russian -exec auto.cfg +exec a +sv_cheats 1 -map dota +map dota -applaunch 730 \"quoted\" a/b c\\d ;whoami -bad|flag",
        );
        assert_eq!(ok, ["-prewarm", "-threads", "4", "+fps_max", "144"]);
        assert!(bad.contains(&"-insecure".to_string()));
        assert!(bad.contains(&"-override_vpk".to_string()));
        assert!(bad.contains(&"-enable_addons".to_string()));
        assert!(bad.contains(&"-game".to_string()));
        assert!(bad.contains(&"foo".to_string()));
        assert!(bad.contains(&"-language".to_string()));
        assert!(bad.contains(&"-exec".to_string()));
        assert!(bad.contains(&"+exec".to_string()));
        assert!(bad.contains(&"+sv_cheats".to_string()));
        assert!(bad.contains(&"-map".to_string()));
        assert!(bad.contains(&"+map".to_string()));
        assert!(bad.contains(&"-applaunch".to_string()));

        let (ok, bad) = validate_custom_args("-dx11 -vulkan -dx11 -w 1920 extra -foo ../bar -prewarm привет");
        assert_eq!(ok, ["-dx11", "-w", "1920", "-foo", "-prewarm"]);
        assert_eq!(bad, ["-vulkan", "-dx11", "extra", "../bar", "привет"]);

        let opts = LaunchOptions {
            low_end: true,
            map_dota: true,
            novid: true,
            high: true,
            console: true,
            nojoy: true,
            graphics_api: GraphicsApi::Vulkan,
            custom: "-novid -high -console -nojoy -dx11 -vulkan -threads 4 +fps_max 144 -insecure".to_string(),
        };
        let args = launch_arguments_for(&opts);
        assert_eq!(
            &args[..13],
            ["-applaunch", "570", "-map", "dota", "-novid", "-high", "-console", "-nojoy", "-vulkan", "-threads", "4", "+fps_max", "144"]
        );
        assert_eq!(args.len(), 13 + 2 * LOW_END.len());
    }

    #[test]
    fn the_settings_for_a_low_end_computer_are_plain_and_given_once() {
        for (place, (name, value)) in LOW_END.iter().enumerate() {
            assert!(LOW_END[..place].iter().all(|(earlier, _)| earlier != name), "{name} is given twice");
            assert!(!name.is_empty() && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_'), "{name}");
            assert!(matches!(*value, "0" | "1"), "{name} {value}");
        }
    }
}
