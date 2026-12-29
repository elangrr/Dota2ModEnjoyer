use std::path::Path;
use std::process::Command;

use dme_core::apply::{EffectsFor, Pick};
use dme_core::dota::DotaInstall;
use dme_core::engine::{ApplyOptions, Engine, ITEMS_GAME, ModState};
use dme_core::shop_builds::ShopBuilds;
use dme_core::signatures;
use dme_core::vpk::{self, PackFile};

const BRANCH: &str = "\"GameInfo\"\r\n{\r\n\tgame \"Dota 2\"\r\n\tFileSystem\r\n\t{\r\n\t\tSteamAppId\t570\r\n\t}\r\n}\r\n";
const GAMEINFO: &str = "\"GameInfo\"\r\n{\r\n\tFileSystem\r\n\t{\r\n\t\tSearchPaths\r\n\t\t{\r\n\t\t\tGame\tdota\r\n\t\t\tGame\tcore\r\n\t\t\tMod\tdota\r\n\t\t\tWrite\tdota\r\n\t\t}\r\n\t}\r\n}\r\n";
const GUIDE: &[u8] = b"\"itembuilds\"\r\n{\r\n}\r\n";

const AXES: &str = r#""items_game" { "items" {
    "1" { "name" "Axe's Axe" "prefab" "default_item" "item_slot" "weapon" "model_player" "models/own.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "2" { "name" "Red Axe" "prefab" "wearable" "item_slot" "weapon" "model_player" "models/red.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "3" { "name" "Blue Axe" "prefab" "wearable" "item_slot" "weapon" "model_player" "models/blue.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
} }"#;

struct Game {
    dir: tempfile::TempDir,
    engine: Engine,
}

impl Game {
    fn new(items_game: &str, others: &[(&str, &[u8])]) -> Game {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("dota").join("game");
        std::fs::create_dir_all(game.join("bin").join("win64")).unwrap();
        std::fs::create_dir_all(game.join("dota")).unwrap();
        std::fs::write(game.join("bin").join("win64").join("dota2.exe"), b"").unwrap();
        let mut files = vec![PackFile { path: ITEMS_GAME, data: items_game.as_bytes() }];
        files.extend(others.iter().map(|&(path, data)| PackFile { path, data }));
        std::fs::write(game.join("dota").join("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap();
        let engine = Engine {
            dota: DotaInstall::at(dir.path().join("dota")).unwrap(),
            data_dir: dir.path().join("data"),
            refuse_while_running: false,
        };
        std::fs::write(engine.dota.gameinfo(), GAMEINFO).unwrap();
        let game = Game { dir, engine };
        game.update_to("7000");
        game.branch_as_shipped();
        game
    }

    fn with_axes() -> Game {
        Game::new(AXES, &[("models/own.vmdl_c", b"own"), ("models/red.vmdl_c", b"red"), ("models/blue.vmdl_c", b"blue")])
    }

    fn update_to(&self, build: &str) {
        std::fs::write(self.engine.dota.steam_inf(), format!("ClientVersion={build}\r\nVersionDate=Dec 27 2026\r\n")).unwrap();
        let line = signatures::make_line("...\\..\\..\\dota\\gameinfo_branchspecific.gi", BRANCH.as_bytes());
        std::fs::write(self.engine.dota.signatures(), format!("{line}\r\nDIGEST:0123456789ABCDEF\r\n")).unwrap();
    }

    fn branch_as_shipped(&self) {
        std::fs::write(self.engine.dota.gameinfo_branch(), BRANCH).unwrap();
    }

    fn app_plays(&self, picks: &[Pick]) {
        let guides = ShopBuilds { tag: "v1:100:7.42:3:9".to_string(), files: vec![("itembuilds/default_axe.txt".to_string(), GUIDE.to_vec())] };
        self.engine.make_ready_with(picks, &ApplyOptions { effects_for: EffectsFor::Picked, archive: None, shop_builds: Some(&guides) }).unwrap();
    }

    fn guide(&self) -> std::path::PathBuf {
        self.engine.dota.mod_itembuilds_dir().join("default_axe.txt")
    }

    fn dme(&self, args: &[&str]) -> String {
        let folder = |path: &Path| path.to_str().unwrap().to_string();
        let out = Command::new(env!("CARGO_BIN_EXE_dme"))
            .args(["--ignore-running", "--dota", &folder(&self.dir.path().join("dota")), "--data-dir", &folder(&self.engine.data_dir)])
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "dme {args:?}: {said}{}", String::from_utf8_lossy(&out.stderr));
        said
    }
}

fn axe(item: &str) -> Pick {
    Pick::hero("npc_dota_hero_axe", "weapon", item)
}

#[test]
fn apply_and_play_keep_the_shop_builds_the_app_put_in() {
    let game = Game::with_axes();
    game.app_plays(&[axe("2")]);

    let said = game.dme(&["apply", "axe.weapon=3"]);
    assert!(said.contains("The in-game shop builds stay in the game."), "{said}");
    let status = game.engine.status().unwrap();
    assert_eq!((status.picks, status.shop_builds_tag.as_str()), (vec![axe("3")], "v1:100:7.42:3:9"));
    assert_eq!(std::fs::read(game.guide()).unwrap(), GUIDE);

    let said = game.dme(&["play", "--no-start"]);
    assert!(said.contains("Your 1 picks are in the game already."), "{said}");
    assert_eq!(std::fs::read(game.guide()).unwrap(), GUIDE);
}

#[test]
fn play_without_picks_leaves_a_game_with_shop_builds_alone() {
    let game = Game::with_axes();
    game.app_plays(&[]);
    let said = game.dme(&["play", "--no-start"]);
    assert!(said.contains("You have no picks.") && !said.contains("as Valve ships it"), "{said}");
    assert_eq!(game.engine.status().unwrap().state, ModState::On);
    assert_eq!(std::fs::read(game.guide()).unwrap(), GUIDE);
}

#[test]
fn shop_builds_from_before_an_update_are_taken_out_and_said_to_be() {
    let game = Game::with_axes();
    game.app_plays(&[axe("2")]);
    game.update_to("7001");
    let said = game.dme(&["apply", "axe.weapon=3"]);
    assert!(said.contains("note: the in-game shop builds were taken out"), "{said}");
    assert!(!game.guide().exists());
    assert_eq!(game.engine.status().unwrap().shop_builds_tag, "");
    assert!(!game.dme(&["play", "--no-start"]).contains("shop builds"));

    let game = Game::with_axes();
    game.app_plays(&[]);
    game.update_to("7001");
    let said = game.dme(&["play", "--no-start"]);
    assert!(said.contains("as Valve ships it") && said.contains("note: the in-game shop builds were taken out"), "{said}");
    assert_eq!(game.engine.status().unwrap().state, ModState::Off);
}

#[test]
fn apply_and_play_say_nothing_of_shop_builds_where_there_are_none() {
    let game = Game::with_axes();
    assert!(!game.dme(&["apply", "axe.weapon=2"]).contains("shop builds"));
    assert!(!game.dme(&["play", "--no-start"]).contains("shop builds"));
    assert!(!game.engine.dota.mod_itembuilds_dir().exists());
}

#[test]
fn restore_says_what_it_left_alone_even_with_damaged_picks() {
    let game = Game::with_axes();
    game.dme(&["apply", "axe.weapon=2"]);
    let branch = game.engine.dota.gameinfo_branch();
    let changed = std::fs::read_to_string(&branch).unwrap() + "// another program was here\r\n";
    std::fs::write(&branch, changed).unwrap();
    std::fs::write(game.engine.loadout_file(), b"{\"picks\": [").unwrap();

    let said = game.dme(&["restore"]);
    assert_eq!(said.matches("Note: gameinfo_branchspecific.gi still differs").count(), 1, "{said}");
    assert_eq!(std::fs::read(game.engine.loadout_file()).unwrap(), b"{\"picks\": [", "the damaged file is left alone");
}

#[test]
fn status_after_an_update_knows_of_shop_builds_without_picks() {
    for wholly in [false, true] {
        let game = Game::with_axes();
        game.app_plays(&[]);
        game.update_to("7001");
        if wholly {
            game.branch_as_shipped();
        }
        let said = game.dme(&["status"]);
        assert!(said.contains("in-game shop builds were in. The app, while it is open, may put them back"), "{said}");
        assert!(!said.contains("nothing loads the package") && !said.contains("puts the game back to normal by itself"), "{said}");
    }
}

#[test]
fn the_effects_survey_counts_every_icon_and_only_styles_to_choose() {
    let item = |id: u32, styles: &str| {
        format!(
            r#""{id}" {{ "name" "Item {id}" "prefab" "wearable" "item_slot" "weapon" "used_by_heroes" {{ "npc_dota_hero_axe" "1" }}
                "static_attributes" {{ "can_equip_as_ability_effects" "1" }}
                "visuals" {{ {styles} "asset_modifier" {{ "type" "ability_icon" "asset" "axe_other" "apply_when_equipped_in_ability_effects_slot" "1" }} }} }}"#
        )
    };
    let chosen = r#""styles" { "0" { "name" "a" } "1" { "name" "b" } }"#;
    let switched = r#""styles" { "0" { "name" "a" } "1" { "name" "b" "auto_style_rule" "modifier_x > 0" } }"#;
    let mut items: String = (10..18).map(|id| item(id, "")).collect();
    items += &item(18, chosen);
    items += &item(19, switched);
    let hero = br#""DOTAHeroes" { "npc_dota_hero_axe" { "ItemSlots" { "0" { "SlotName" "ability_effects_1" "SlotText" "axe_call" } } } }"#;
    let game = Game::new(&format!(r#""items_game" {{ "items" {{ {items} }} }}"#), &[("scripts/npc/heroes/npc_dota_hero_axe.txt", hero)]);

    let said = game.dme(&["dev", "effects"]);
    assert!(said.contains("the ability the slot names: 0; for another: 10"), "{said}");
    assert_eq!(said.matches("the item's icons are for").count(), 8, "a few of them are shown: {said}");
    assert!(said.contains("with styles to choose from: 1\n"), "{said}");
}

#[test]
fn the_catalog_check_warns_where_a_file_could_not_be_read_and_only_there() {
    let game = Game::with_axes();
    let healthy = game.dme(&["dev", "catalog"]);
    assert!(healthy.contains("0 files they name are gone from the game:") && !healthy.contains("WARNING"), "{healthy}");

    let core = game.dir.path().join("dota/game/core");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(core.join("pak01_dir.vpk"), b"half an archive").unwrap();
    let said = game.dme(&["dev", "catalog"]);
    let warnings: Vec<&str> = said.lines().filter(|line| line.contains("WARNING")).collect();
    assert!(matches!(warnings[..], [line] if line.contains("not complete") && line.contains("pak01_dir.vpk")), "{said}");
    let others = |said: &str| said.lines().filter(|line| !line.contains("WARNING") && !line.contains(" read in ")).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(others(&said), others(&healthy));
}
