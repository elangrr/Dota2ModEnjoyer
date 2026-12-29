use std::path::PathBuf;

use super::build::{brand_names, list_place, persona_base, plain, team_number, title};
use super::cache::{CATALOG_CACHE_VERSION, archive_stamp, decode_file, encode_file, schema_fingerprint};
use super::*;
use crate::effects::tests::PACKS;
use crate::engine::ITEMS_GAME;
use crate::error::Error;
use crate::heroes::tests::JUGGERNAUT_FILE;
use crate::items::tests::{SAMPLE, effects_sample};
use crate::resource::tests::{archive_with_unreadable, compiled_file};
use crate::vpk::{self, PackFile};

const AXE: &str = "npc_dota_hero_axe";
const MODELS: [&str; 6] = [
    "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl_c",
    "models/items/axe/vanguard_head/vanguard_head.vmdl_c",
    "models/items/axe/vanguard_misc/vanguard_misc.vmdl_c",
    "models/items/axe/crested/crested.vmdl_c",
    "models/items/axe/crested/crested_gold.vmdl_c",
    "models/courier/drodo/drodo.vmdl_c",
];
const PICTURES: [&str; 6] = [
    "panorama/images/heroes/npc_dota_hero_axe_png.vtex_c",
    "panorama/images/econ/heroes/axe/axe_weapon_png.vtex_c",
    "panorama/images/econ/items/axe/vanguard_weapon_png.vtex_c",
    "panorama/images/econ/items/axe/crested_gold_png.vtex_c",
    "panorama/images/econ/sets/v2/armor_of_the_vanguard_png.vtex_c",
    "panorama/images/econ/sets/v2/armor_of_the_vanguard_small_png.vtex_c",
];

fn archive(files: &[&str]) -> Archive {
    let files: Vec<PackFile> = files.iter().map(|&path| PackFile { path, data: b"x" }).collect();
    Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap()
}

fn names() -> Names {
    let tokens = [
        ("npc_dota_hero_axe:n", "Axe"),
        ("LoadoutSlot_weapon", "Weapon"),
        ("LoadoutSlot_courier", "#|m|#Courier"),
        ("DOTA_Item_Axe_of_the_Vanguard", "Vanguard Axe"),
        ("DOTA_Item_Axes_Axe", "Axe's Own Axe"),
        ("DOTA_Set_Armor_of_the_Vanguard", "Armor of the Vanguard"),
        ("Style_Gold", "Gold"),
        ("Rarity_Mythical", "Mythical"),
        ("Rarity_Legendary", "#|f|#Legendary"),
    ];
    let lines: String = tokens.iter().map(|(token, name)| format!("\"{token}\" \"{name}\"\n")).collect();
    Names::parse(format!("\"lang\" {{ \"Tokens\" {{ {lines} }} }}").as_bytes())
}

fn catalog(files: &[&str]) -> Catalog {
    let game = ItemsGame::parse(SAMPLE.as_bytes()).unwrap();
    Catalog::build(&game, &names(), &archive(files))
}

fn everything() -> Vec<&'static str> {
    [MODELS.as_slice(), PICTURES.as_slice()].concat()
}

fn ids(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.id.as_str()).collect()
}

#[test]
fn lists_heroes_with_their_slots_and_sets() {
    let catalog = catalog(&everything());
    assert_eq!(catalog.heroes.len(), 1);
    let plain: Vec<&str> = catalog.plain_heroes.iter().map(|hero| hero.name.as_str()).collect();
    assert_eq!(plain, ["Bane"]);
    assert!(catalog.hero("npc_dota_hero_bane").is_none() && catalog.any_hero("NPC_DOTA_HERO_BANE").is_some() && catalog.any_hero(AXE).is_some());
    assert_eq!(catalog.all_heroes().iter().map(|hero| hero.name.as_str()).collect::<Vec<_>>(), ["Axe", "Bane"]);
    let every: Vec<(&str, &str)> = catalog.all_heroes().iter().map(|hero| (hero.id.as_str(), hero.name.as_str())).collect();
    assert_eq!(every, [(AXE, "Axe"), ("npc_dota_hero_bane", "Bane")]);
    let axe = &catalog.heroes[0];
    assert_eq!((axe.id.as_str(), axe.name.as_str()), (AXE, "Axe"));
    assert_eq!(axe.picture.as_deref(), Some(PICTURES[0]));

    let slots: Vec<(&str, &str)> = axe.slots.iter().map(|slot| (slot.id.as_str(), slot.name.as_str())).collect();
    assert_eq!(slots, [("weapon", "Weapon"), ("head", "Head"), ("misc", "Misc")]);

    let weapon = &axe.slots[0];
    assert_eq!(weapon.default.name, "Axe's Own Axe");
    assert_eq!(weapon.default.picture.as_deref(), Some(PICTURES[1]));
    assert_eq!(ids(&weapon.items), ["9040"]);
    assert_eq!(weapon.items[0].name, "Vanguard Axe", "the name the game shows");
    assert_eq!(weapon.items[0].picture.as_deref(), Some(PICTURES[2]));

    let head = &axe.slots[1];
    assert_eq!(ids(&head.items), ["9500", "8910"]);
    assert_eq!(head.items[1].name, "Helm of the \"Vanguard\"");
    assert_eq!(head.items[1].picture, None);

    let sets: Vec<(&str, &str, usize)> =
        axe.sets.iter().map(|set| (set.key.as_str(), set.name.as_str(), set.pieces.len())).collect();
    assert_eq!(sets, [("armor_of_the_vanguard", "Armor of the Vanguard", 3), ("crested_set", "Crested Set", 2)]);
    assert_eq!(axe.sets[0].picture.as_deref(), Some(PICTURES[5]), "the small picture is preferred");
    assert_eq!(axe.sets[1].picture, None, "no picture of its own, and none for its first piece");
    assert_eq!(axe.sets[0].pieces[0], Pick::hero(AXE, "weapon", "9040"));
}

#[test]
fn lists_styles_with_their_names_and_pictures() {
    let catalog = catalog(&everything());
    let crested = catalog.entry(&Pick::hero(AXE, "head", "9500")).unwrap();
    let styles: Vec<(u32, &str, Option<&str>)> =
        crested.styles.iter().map(|style| (style.index, style.name.as_str(), style.picture.as_deref())).collect();
    assert_eq!(styles, [(0, "Style 1", None), (1, "Gold", Some(PICTURES[3]))]);
    assert!(crested.has_style(0) && crested.has_style(1) && !crested.has_style(2));
    assert_eq!(crested.in_style(1), (Some("Gold"), Some(PICTURES[3])));
    assert_eq!(crested.in_style(0), (Some("Style 1"), None));

    let plain = catalog.entry(&Pick::hero(AXE, "weapon", "9040")).unwrap();
    assert!(plain.styles.is_empty());
    assert_eq!(plain.in_style(0), (None, Some(PICTURES[2])));
    assert!(plain.has_style(0) && !plain.has_style(1));
}

#[test]
fn lists_the_world_slots_that_have_something_to_pick() {
    let catalog = catalog(&everything());
    let world: Vec<(&str, &str, &str, Vec<&str>)> = catalog
        .world
        .iter()
        .map(|slot| (slot.id.as_str(), slot.name.as_str(), slot.default.name.as_str(), ids(&slot.items)))
        .collect();
    assert_eq!(
        world,
        [
            ("courier", "Courier", "Default Courier", vec!["10003"]),
            ("cursor_pack", "Cursor Pack", "Default Cursor Pack", vec!["203"]),
            ("weather", "Weather", "Default Weather", vec!["556"]),
        ],
        "terrain has no default item, so it is not listed"
    );
    assert_eq!(catalog.slots(None).len(), 3);
    assert!(catalog.slot(None, "COURIER").is_some());
    assert!(catalog.slot(Some(AXE), "courier").is_none());
    assert!(catalog.slots(Some("npc_dota_hero_nobody")).is_empty());
}

#[test]
fn what_the_game_cannot_show_is_left_out() {
    let without_gold: Vec<&str> = everything().into_iter().filter(|file| !file.contains("crested_gold.vmdl")).collect();
    let catalog_a = catalog(&without_gold);
    assert!(catalog_a.entry(&Pick::hero(AXE, "head", "9500")).unwrap().styles.is_empty());

    let without_misc: Vec<&str> = everything().into_iter().filter(|file| !file.contains("vanguard_misc")).collect();
    let catalog_b = catalog(&without_misc);
    let axe = catalog_b.hero(AXE).unwrap();
    assert!(axe.slots.iter().all(|slot| slot.id != "misc"));
    assert_eq!(axe.sets.iter().find(|set| set.key == "armor_of_the_vanguard").unwrap().pieces.len(), 2);

    let bare = catalog(&[]);
    assert!(bare.heroes.is_empty());
    assert!(bare.slot(None, "courier").is_none());
    assert_eq!(bare.world.len(), 2);
}

#[test]
fn picks_are_settled_to_what_there_is() {
    let catalog = catalog(&everything());
    let settled = |pick: Pick| catalog.settled(&pick);
    let same = |pick: Pick| settled(pick.clone()) == Some(pick);
    assert!(same(Pick::hero(AXE, "weapon", "9040")));
    assert!(same(Pick::hero(AXE, "head", "9500").styled(1)));
    assert!(same(Pick::world("courier", "10003")));
    assert_eq!(settled(Pick::hero(AXE, "head", "9500").styled(5)), Some(Pick::hero(AXE, "head", "9500")));
    assert_eq!(settled(Pick::hero(AXE, "weapon", "8910")), None);
    assert_eq!(settled(Pick::world("courier", "1")), None);
    assert_eq!(settled(Pick::world("terrain", "12000")), None);
    let gem = Pick::world("courier", "10003").with_effect(Some(15));
    assert_eq!(settled(gem), Some(Pick::world("courier", "10003")));
}

const GEM_FILES: [&str; 17] = [
    "models/items/axe/red_axe.vmdl_c",
    "models/items/axe/glowing_axe.vmdl_c",
    "models/courier/drodo/drodo.vmdl_c",
    "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf_c",
    "particles/econ/courier/courier_trail_03/courier_trail_03.vpcf_c",
    "particles/econ/events/fall_2021/frostbloom.vpcf_c",
    "particles/events/t19/teleport_start.vpcf_c",
    "particles/events/t19/teleport_end.vpcf_c",
    "particles/events/t19/teleport_start_lvl2.vpcf_c",
    "particles/events/t19/teleport_end_lvl2.vpcf_c",
    "particles/events/t19/blink_start.vpcf_c",
    "particles/teams/team_teleport_start.vpcf_c",
    "particles/teams/team_teleport_end.vpcf_c",
    "particles/championship/teleport_start.vpcf_c",
    "panorama/images/items/tpscroll_png.vtex_c",
    "panorama/images/econ/tools/championship_tp_png.vtex_c",
    "panorama/images/econ/testitem_slot_empty_png.vtex_c",
];

fn gem_catalog(without: &[&str], tokens: &[(&str, &str)]) -> Catalog {
    let game = ItemsGame::parse(PACKS.as_bytes()).unwrap();
    let files: Vec<&str> = GEM_FILES.into_iter().filter(|file| !without.iter().any(|part| file.contains(part))).collect();
    let lines: String = tokens.iter().map(|(token, name)| format!("\"{token}\" \"{name}\"\n")).collect();
    Catalog::build(&game, &Names::parse(format!("\"lang\" {{ \"Tokens\" {{ {lines} }} }}").as_bytes()), &archive(&files))
}

const GEM_NAMES: [(&str, &str); 6] = [
    ("Attrib_Particle15", "Ethereal Flame"),
    ("Attrib_Particle21", "Burning Animus"),
    ("Attrib_Particle826", "#|n|#Frostbloom"),
    ("UnusualRed", "Red"),
    ("DOTA_Item_Tournament_2019_Effects", "The Tournament 2019"),
    ("LoadoutSlot_courier", "Courier"),
];

#[test]
fn settling_keeps_an_explicit_opt_out_only_for_couriers_with_a_matching_gem() {
    let mut catalog = gem_catalog(&[], &GEM_NAMES);
    let slot = catalog.world.iter_mut().find(|slot| slot.id == "courier").unwrap();
    slot.items[0].id = "10096".into();
    let auto = Pick::world("courier", "10096");
    assert_eq!(catalog.settled(&auto).unwrap().effective_effect(), Some(47));
    let off = auto.with_effect(Some(0));
    assert_eq!(catalog.settled(&off), Some(off));
    let weapon = Pick::hero(AXE, "weapon", "20");
    assert_eq!(catalog.settled(&weapon.clone().with_effect(Some(0))), Some(weapon));
}

#[test]
fn lists_the_effects_that_gems_give() {
    let catalog = gem_catalog(&[], &GEM_NAMES);
    let effect = |id: u32, name: &str, for_couriers: bool, colorable: bool, default_color: Option<[u8; 3]>| Effect {
        id,
        name: name.to_string(),
        for_couriers,
        colorable,
        default_color,
    };
    let (animus, flame, bloom) = (
        effect(21, "Burning Animus", true, true, Some([255, 66, 0])),
        effect(15, "Ethereal Flame", true, true, Some([255, 120, 50])),
        effect(826, "Frostbloom", false, false, None),
    );

    let courier = catalog.slot(None, "courier").unwrap();
    assert_eq!(*courier.effects, [animus.clone(), flame.clone(), bloom.clone()]);
    let weapon = catalog.slot(Some(AXE), "weapon").unwrap();
    assert_eq!(*weapon.effects, [bloom.clone(), animus.clone(), flame.clone()]);
    assert_eq!(courier.effect(21), Some(&animus));
    assert_eq!(weapon.effect(21), Some(&animus));

    let settled = |pick: Pick| catalog.settled(&pick).unwrap();
    let drodo = || Pick::world("courier", "30");
    assert_eq!(settled(drodo().with_effect(Some(21))), drodo().with_effect(Some(21)));
    assert_eq!(settled(drodo().with_effect(Some(999))), drodo(), "no such effect");
    let glowing = || Pick::hero(AXE, "weapon", "21");
    assert_eq!(settled(glowing().with_effect(Some(15))), glowing().with_effect(Some(15)), "an effect for couriers, as an experiment");
    assert_eq!(settled(glowing().with_effect(Some(826))), glowing().with_effect(Some(826)));

    let without_file = gem_catalog(&["courier_trail_03"], &GEM_NAMES);
    assert_eq!(*without_file.slot(None, "courier").unwrap().effects, [flame.clone(), bloom.clone()]);
    let without_name = gem_catalog(&[], &GEM_NAMES[1..]);
    assert_eq!(*without_name.slot(None, "courier").unwrap().effects, [animus, bloom]);
    assert!(catalog.world.iter().filter(|slot| slot.id != "courier").all(|slot| slot.effects.is_empty()));
}

#[test]
fn lists_a_slot_for_each_kind_of_effect_that_an_event_has_one_for() {
    const SCROLL: &str = "panorama/images/items/tpscroll_png.vtex_c";
    let catalog = gem_catalog(&[], &GEM_NAMES);
    let world: Vec<(&str, &str, Vec<&str>)> = catalog.world.iter().map(|slot| (slot.id.as_str(), slot.name.as_str(), ids(&slot.items))).collect();
    assert_eq!(
        world,
        [
            ("trail", "Walk trail", vec!["felicity_blessing"]),
            ("courier", "Courier", vec!["30"]),
            ("fx_teleport", "Teleport", vec!["503", "501", "500"]),
            ("fx_blink", "Blink Dagger", vec!["500"]),
            ("fx_deny", "Deny", vec!["500"]),
        ],
        "a kind that no event has an effect for is left out"
    );
    let teleport = catalog.slot(None, "FX_Teleport").unwrap();
    assert!(teleport.is_for_an_event() && !teleport.is_for_effects());
    assert_eq!(teleport.group(), Group::Events);
    assert_eq!(catalog.slot(None, "courier").unwrap().group(), Group::Worn);
    assert!(!catalog.slot(None, "courier").unwrap().is_for_an_event());
    assert_eq!((teleport.default.name.as_str(), teleport.default.picture.as_deref()), ("Teleport", Some(SCROLL)));
    let deny = catalog.slot(None, "fx_deny").unwrap();
    assert_eq!((deny.default.name.as_str(), deny.default.picture.as_deref()), ("Deny", None));

    let tournament = teleport.entry("500").unwrap();
    assert_eq!((tournament.name.as_str(), tournament.picture.as_deref(), tournament.rarity), ("The Tournament 2019", Some(SCROLL), None));
    let levels = |entry: &Entry| -> Vec<(u32, String)> { entry.styles.iter().map(|style| (style.index, style.name.clone())).collect() };
    assert_eq!(levels(tournament), [(0, "Level 1".to_string()), (1, "Level 2".to_string())]);
    let team = teleport.entry("501").unwrap();
    assert_eq!(team.name, "In-Game Effects Team");
    assert!(team.styles.is_empty(), "one effect for everybody");
    let championship = teleport.entry("503").unwrap();
    assert_eq!(championship.picture.as_deref(), Some("panorama/images/econ/tools/championship_tp_png.vtex_c"));
    assert!(catalog.slot(None, "teleport_effect").is_none(), "the game's slot has no default item to take the place of");
    assert!(catalog.slot(None, "fx_blink").unwrap().entry("500").unwrap().styles.is_empty());
    let second = Pick::world("fx_teleport", "500").styled(1);
    assert_eq!(catalog.settled(&second), Some(second.clone()));
    assert_eq!(catalog.settled(&Pick::world("fx_teleport", "500").styled(2)), Some(Pick::world("fx_teleport", "500")));
    assert_eq!(catalog.settled(&Pick::world("fx_blink", "501")), None, "the event has nothing for it");
    assert_eq!(catalog.settled(&Pick::hero(AXE, "fx_teleport", "500")), None);

    let first_only = gem_catalog(&["teleport_end_lvl2"], &GEM_NAMES);
    let tournament = first_only.slot(None, "fx_teleport").unwrap().entry("500").unwrap();
    assert!(tournament.styles.is_empty());
    assert_eq!(first_only.settled(&second), Some(Pick::world("fx_teleport", "500")));
    let second_only = gem_catalog(&["t19/teleport_start.vpcf"], &GEM_NAMES);
    let tournament = second_only.slot(None, "fx_teleport").unwrap().entry("500").unwrap();
    assert_eq!(levels(tournament), [(1, "Level 2".to_string())]);
    assert_eq!(tournament.first_style(), 1);
    assert_eq!(second_only.settled(&Pick::world("fx_teleport", "500")), Some(second));
    let neither = gem_catalog(&["t19/teleport_start", "team_teleport_end", "championship/"], &GEM_NAMES);
    assert!(neither.slot(None, "fx_teleport").is_none());
    assert!(neither.slot(None, "fx_blink").is_some());
}

#[test]
fn an_event_shows_a_picture_of_its_own_where_the_game_has_one_for_it() {
    const SCROLL: &str = "panorama/images/items/tpscroll_png.vtex_c";
    let pack = |id: u32, name: &str, rest: &str, effect: &str| {
        format!(
            r#""{id}" {{ "name" "{name}" "prefab" "tool" "item_class" "dota_item_wearable" {rest}
                "visuals" {{ "asset_modifier" {{ "type" "particle" "asset" "particles/items2_fx/teleport_start.vpcf" "modifier" "particles/{effect}.vpcf" }} }} }}"#
        )
    };
    let other = |id: u32, name: &str, prefab: &str, event: &str, image: &str, rest: &str| {
        format!(r#""{id}" {{ "name" "{name}" "prefab" "{prefab}" "event_id" "{event}" "image_inventory" "econ/tools/{image}" {rest} }}"#)
    };
    let items = [
        pack(100, "The Big Event Effects", r#""event_id" "EVENT_ID_BIG" "image_inventory" "econ/testitem_slot_empty""#, "big/teleport"),
        other(101, "The Big Event Battle Pass - Level 50", "tool", "EVENT_ID_BIG", "big_pass_50", r#""tool" { "type" "compendium" }"#),
        other(102, "The Big Event Battle Pass", "tool", "EVENT_ID_BIG", "big_pass", r#""tool" { "type" "Compendium" }"#),
        other(103, "Big Points", "tool", "Event_Id_Big", "big_points", r#""tool" { "type" "event_points" }"#),
        other(104, "Big Treasure", "treasure_chest", "EVENT_ID_BIG", "big_treasure", ""),
        pack(110, "In-Game Effects Team", "", "ti9_teleport_teams/teleport_start_ti9_team39"),
        pack(111, "In-Game Effects Other Team", "", "ti9_teleport_teams/teleport_start_ti9_team7777"),
        pack(112, "In-Game Effects Escape Gaming", "", "ti6_teams/teleport_start_ti6_lvl3_escape_gaming"),
        other(119, "Small Treasure I", "treasure_chest", "event_id_small", "small_treasure_1", ""),
        pack(120, "The Small Event Effects", r#""event_id" "EVENT_ID_SMALL""#, "small/teleport"),
        other(121, "Small Bundle", "bundle", "EVENT_ID_SMALL", "small_bundle", ""),
        other(122, "Small Emblem", "emblem", "EVENT_ID_SMALL", "small_emblem", ""),
        other(123, "Small Treasure II", "treasure_chest", "EVENT_ID_SMALL", "small_treasure_2", ""),
        pack(130, "The Late Effects", r#""event_id" "EVENT_ID_BIG" "image_inventory" "econ/tools/late_effects""#, "late/teleport"),
        pack(140, "The Lone Effects", r#""event_id" "EVENT_ID_LONE""#, "lone/teleport_lvl2_radiant"),
    ];
    let items = format!(
        r#""items_game" {{ "prefabs" {{ "tool" {{ "item_class" "tool" "item_slot" "none" }} "bundle" {{ "item_slot" "none" }} "treasure_chest" {{ "item_slot" "none" }} "emblem" {{ "item_slot" "none" }} }}
            "items" {{ {} }} }}"#,
        items.join("\n")
    );
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let effects = [
        "big/teleport",
        "ti9_teleport_teams/teleport_start_ti9_team39",
        "ti9_teleport_teams/teleport_start_ti9_team7777",
        "ti6_teams/teleport_start_ti6_lvl3_escape_gaming",
        "small/teleport",
        "late/teleport",
        "lone/teleport_lvl2_radiant",
    ];
    let pictures = ["items/tpscroll", "econ/testitem_slot_empty", "econ/tools/big_pass_50", "econ/tools/big_pass", "econ/tools/big_points", "econ/tools/big_treasure"];
    let more = ["teams/39", "econ/tools/small_treasure_1", "econ/tools/small_treasure_2", "econ/tools/small_bundle", "econ/tools/late_effects", "econ/brands/brand_escape", "econ/brands/brand_radiant"];
    let files = |without: &str| -> Vec<String> {
        let effects = effects.iter().map(|effect| format!("particles/{effect}.vpcf_c"));
        let pictures = pictures.iter().chain(&more).map(|picture| format!("panorama/images/{picture}_png.vtex_c"));
        effects.chain(pictures).filter(|file| !file.contains(without)).collect()
    };
    let shown = |without: &str| -> Vec<(String, Option<String>)> {
        let catalog = Catalog::build(&game, &Names::default(), &crate::trees::tests::archive_with(&files(without)));
        let teleport = catalog.slot(None, "fx_teleport").unwrap();
        assert_eq!(teleport.default.picture.as_deref(), Some(SCROLL), "the slot itself shows the Dota item");
        let mut told: Vec<(String, Option<String>)> = teleport.items.iter().map(|entry| (entry.id.clone(), entry.picture.clone())).collect();
        told.sort();
        told
    };
    let picture = |id: &str, image: &str| (id.to_string(), Some(format!("panorama/images/{image}_png.vtex_c")));
    assert_eq!(
        shown("nothing is left out"),
        [
            picture("100", "econ/tools/big_pass"),
            picture("110", "teams/39"),
            picture("111", "items/tpscroll"),
            picture("112", "econ/brands/brand_escape"),
            picture("120", "econ/tools/small_treasure_1"),
            picture("130", "econ/tools/late_effects"),
            picture("140", "items/tpscroll"),
        ]
    );
    assert_eq!(shown("big_pass_png")[0], picture("100", "econ/tools/big_pass_50"));
    assert_eq!(shown("big_pass")[0], picture("100", "econ/tools/big_treasure"));
    assert_eq!(shown("small_treasure_1")[4], picture("120", "econ/tools/small_treasure_2"));
    assert_eq!(shown("small_treasure")[4], picture("120", "econ/tools/small_bundle"));
    assert_eq!(shown("late_effects")[5], picture("130", "econ/tools/big_pass"), "then it shows what its event had");
    assert_eq!(shown("brand_escape")[3], picture("112", "items/tpscroll"));

    assert_eq!(brand_names("particles/events/ti6_teams/teleport_start_ti6_lvl3_escape_gaming.vpcf"), ["escape_gaming", "escapegaming", "escape", "escape"]);
    assert_eq!(brand_names("teleport_start_ti6_lvl3_MVP_Phoenix.vpcf")[..2], ["mvp_phoenix", "mvpphoenix"]);
    assert!(brand_names("teleport_start_ti6_lvl3_ig.vpcf").is_empty(), "a letter or two is no name");
    for other in ["particles/teleport_start_ti9_team39.vpcf", "particles/teams/team_teleport_start.vpcf", "teleport_lvl2.vpcf", ""] {
        assert!(brand_names(other).is_empty(), "{other}");
    }

    assert_eq!(team_number("particles/econ/events/ti9/ti9_teleport_teams/teleport_start_ti9_team39.vpcf"), Some(39));
    assert_eq!(team_number("particles/TEAM2163/x.vpcf"), Some(2163));
    for other in ["particles/teams/team_teleport_start.vpcf", "particles/steam/steam.vpcf", "team", ""] {
        assert_eq!(team_number(other), None, "{other}");
    }
}

#[test]
fn lists_the_emblems_the_game_has_the_effect_of() {
    let text = crate::effects::tests::emblems();
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let files = [
        "particles/events/t17/hero_effect.vpcf_c",
        "particles/events/t18/hero_effect.vpcf_c",
        "particles/events/t19/teleport_start.vpcf_c",
        "particles/courier/glow.vpcf_c",
        "panorama/images/econ/tools/sunken_emblem_png.vtex_c",
    ];
    let build = |without: &[&str]| {
        let files: Vec<&str> = files.into_iter().filter(|file| !without.iter().any(|part| file.contains(part))).collect();
        Catalog::build(&game, &names(), &archive(&files))
    };
    let catalog = build(&[]);
    let world: Vec<(&str, &str, Vec<&str>)> = catalog.world.iter().map(|slot| (slot.id.as_str(), slot.name.as_str(), ids(&slot.items))).collect();
    assert_eq!(
        world,
        [
            ("emblem", "Emblem", vec!["663", "638"]),
            ("courier", "Courier", vec!["30"]),
            ("fx_teleport", "Teleport", vec!["500"]),
        ]
    );
    let slot = catalog.slot(None, "Emblem").unwrap();
    assert!(slot.is_for_an_emblem() && !slot.is_for_an_event() && !slot.is_for_effects() && !slot.is_for_trees());
    assert_eq!(slot.group(), Group::HeroOverlays);
    assert!(slot.effects.is_empty() && slot.shared_with.is_empty());
    assert_eq!((slot.default.id.as_str(), slot.default.name.as_str(), slot.default.picture.as_deref()), ("", "No emblem", None));
    let sunken = slot.entry("638").unwrap();
    assert_eq!(sunken.name, "Sunken Emblem");
    assert_eq!(sunken.picture.as_deref(), Some("panorama/images/econ/tools/sunken_emblem_png.vtex_c"));
    assert!(sunken.styles.is_empty() && sunken.gaps.is_empty());
    assert_eq!(slot.entry("663").unwrap().picture, None);

    let pick = Pick::world("emblem", "638");
    assert_eq!(catalog.settled(&pick), Some(pick.clone()));
    assert_eq!(catalog.settled(&pick.clone().styled(2).with_effect(Some(15))), Some(pick), "an emblem has no styles and takes no effect");
    assert_eq!(catalog.settled(&Pick::world("emblem", "664")), None);
    assert_eq!(catalog.settled(&Pick::hero(AXE, "emblem", "638")), None);

    assert_eq!(ids(&build(&["t18"]).slot(None, "emblem").unwrap().items), ["638"]);
    assert!(build(&["hero_effect"]).slot(None, "emblem").is_none());
    assert!(self::catalog(&everything()).slot(None, "emblem").is_none(), "a game without emblems");
}

#[test]
fn lists_the_looks_the_game_has_for_the_whole_map() {
    use crate::map_effect::tests::{GRAPHIC, MAP_EFFECTS, OWN_FILE};
    let game = ItemsGame::parse(MAP_EFFECTS.as_bytes()).unwrap();
    let picture = "panorama/images/econ/tools/graphic_shader_png.vtex_c";
    let catalog = Catalog::build(&game, &names(), &archive(&[GRAPHIC, OWN_FILE, picture]));
    let world: Vec<(&str, &str, Vec<&str>)> = catalog.world.iter().map(|slot| (slot.id.as_str(), slot.name.as_str(), ids(&slot.items))).collect();
    assert_eq!(world, [("courier", "Courier", vec!["600"]), ("map_effect", "Map Effect", vec!["18380"])]);
    let slot = catalog.slot(None, "map_effect").unwrap();
    assert!(slot.is_for_the_map() && !slot.is_for_trees() && !slot.is_for_an_event() && !slot.is_for_an_emblem());
    assert_eq!(slot.group(), Group::Experiments);
    assert_eq!((slot.default.id.as_str(), slot.default.name.as_str()), ("", "The map as it is"));
    let graphic = slot.entry("18380").unwrap();
    assert_eq!((graphic.name.as_str(), graphic.picture.as_deref()), ("Graphic Shader Effect", Some(picture)));
    let pick = Pick::world("map_effect", "18380");
    assert_eq!(catalog.settled(&pick), Some(pick));
    assert_eq!(catalog.settled(&Pick::world("map_effect", "18381")), None);

    for only in [GRAPHIC, OWN_FILE] {
        assert!(Catalog::build(&game, &names(), &archive(&[only])).slot(None, "map_effect").is_none(), "{only} alone");
    }
    assert!(self::catalog(&everything()).slot(None, "map_effect").is_none(), "a game without map effects");
}

#[test]
fn lists_the_trees_the_game_has_to_show_on_the_normal_map() {
    use crate::trees::tests::{archive_with, trees_of};
    let (autumn, spring) = (trees::kind("autumn").unwrap(), trees::kind("spring").unwrap());
    let mut files = [trees_of(autumn), trees_of(spring)].concat();
    files.sort();
    files.dedup();
    files.push("panorama/images/econ/terrain/autumn_terrain_png.vtex_c".to_string());
    let game = ItemsGame::parse(SAMPLE.as_bytes()).unwrap();
    let catalog = Catalog::build(&game, &names(), &archive_with(&files));

    let slot = catalog.world.last().unwrap();
    assert_eq!((slot.id.as_str(), slot.name.as_str()), ("trees", "Trees"));
    assert!(slot.is_for_trees() && !slot.is_for_an_event() && !slot.is_for_effects());
    assert_eq!(slot.group(), Group::Experiments);
    assert!(slot.effects.is_empty() && slot.shared_with.is_empty());
    let listed: Vec<(&str, &str, Option<&str>)> = slot.items.iter().map(|entry| (entry.id.as_str(), entry.name.as_str(), entry.picture.as_deref())).collect();
    assert_eq!(
        listed,
        [("autumn", "Autumn trees", Some("panorama/images/econ/terrain/autumn_terrain_png.vtex_c")), ("spring", "Spring trees", None)],
        "the game lacks the winter trees"
    );
    assert_eq!(slot.default.name, "The map's own trees");

    let autumn = Pick::world("trees", "autumn");
    assert_eq!(catalog.settled(&autumn), Some(autumn));
    assert_eq!(catalog.settled(&Pick::world("trees", "winter")), None);
    assert_eq!(catalog.settled(&Pick::hero(AXE, "trees", "autumn")), None);
    assert!(self::catalog(&everything()).slot(None, "trees").is_none());
}

#[test]
fn lists_the_walk_trails_first_before_emblem_under_hero_overlays_with_prismatic_styles() {
    use crate::trails::tests::files_of;
    use crate::trees::tests::archive_with;

    let text = crate::effects::tests::emblems();
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let ef = trails::kind("ethereal_flame").unwrap();
    let tb = trails::kind("tb_footprints").unwrap();
    let lava = trails::kind("molten_lava").unwrap();
    let mut files = vec![
        "particles/events/t17/hero_effect.vpcf_c".to_string(),
        "particles/events/t19/teleport_start.vpcf_c".to_string(),
        "particles/courier/glow.vpcf_c".to_string(),
        format!("panorama/images/{}_png.vtex_c", trails::DEFAULT_PICTURE),
        format!("panorama/images/{}_png.vtex_c", tb.picture),
    ];
    files.extend(files_of(ef));
    files.extend(files_of(tb));
    files.extend(files_of(lava));
    files.sort();
    files.dedup();

    let catalog = Catalog::build(&game, &names(), &archive_with(&files));
    let world_ids: Vec<&str> = catalog.world.iter().map(|slot| slot.id.as_str()).collect();
    assert_eq!(world_ids, ["trail", "emblem", "courier", "fx_teleport"]);

    let slot = catalog.slot(None, "Trail").unwrap();
    assert!(slot.is_for_trails() && !slot.is_for_an_emblem() && !slot.is_for_an_event() && !slot.is_for_trees());
    assert_eq!(slot.group(), Group::HeroOverlays);
    assert_eq!(catalog.world[1].group(), Group::HeroOverlays);
    assert_eq!(slot.name, "Walk trail");
    assert_eq!(slot.default.id, "");
    assert_eq!(slot.default.name, "No walk trail");
    assert_eq!(slot.default.picture.as_deref(), Some("panorama/images/econ/sockets/gem_effect_png.vtex_c"));

    let listed: Vec<(&str, &str, Option<&str>, usize)> = slot
        .items
        .iter()
        .map(|e| (e.id.as_str(), e.name.as_str(), e.picture.as_deref(), e.styles.len()))
        .collect();
    assert_eq!(
        listed,
        [
            ("ethereal_flame", "Ethereal Flame", None, 17),
            ("tb_footprints", "Terrorblade Footprints", Some("panorama/images/econ/heroes/terrorblade/arcana_terrorblade_png.vtex_c"), 17),
            ("molten_lava", "Molten Lava Trail", None, 0),
        ]
    );
    let tb_entry = slot.entry("tb_footprints").unwrap();
    assert_eq!(tb_entry.styles[0], StyleEntry { index: 0, name: "Default".to_string(), picture: None, color: Some([255, 60, 40]) });
    assert_eq!(tb_entry.styles[13], StyleEntry { index: 13, name: "Glacial Flow".to_string(), picture: None, color: Some([50, 171, 220]) });

    let pick = Pick::world("trail", "tb_footprints").styled(13);
    assert_eq!(catalog.settled(&pick), Some(pick.clone()));
    assert_eq!(catalog.settled(&pick.clone().with_effect(Some(15))), Some(pick.clone()));
    assert_eq!(catalog.settled(&Pick::world("trail", "tb_footprints").styled(99)), Some(Pick::world("trail", "tb_footprints")));
    assert_eq!(catalog.settled(&Pick::world("trail", "molten_lava").styled(2)), Some(Pick::world("trail", "molten_lava")));
    assert_eq!(catalog.settled(&Pick::world("trail", "tb_crimson")), Some(Pick::world("trail", "tb_footprints")));
    assert_eq!(catalog.settled(&Pick::world("trail", "tb_cyan")), Some(pick));
    assert_eq!(catalog.settled(&Pick::world("trail", "tb_cyan").styled(5)), Some(Pick::world("trail", "tb_footprints").styled(5)));
    assert_eq!(catalog.settled(&Pick::world("trail", "hellfire")), None);
    assert_eq!(catalog.settled(&Pick::hero(AXE, "trail", "tb_footprints")), None);

    let without_child: Vec<String> = files.iter().filter(|p| !p.contains("terrorblade_feet_effects_b")).cloned().collect();
    let partial = Catalog::build(&game, &names(), &archive_with(&without_child));
    assert_eq!(ids(&partial.slot(None, "trail").unwrap().items), ["ethereal_flame", "molten_lava"]);

    struct MockRu;
    impl Words for MockRu {
        fn trails(&self) -> String {
            "След при ходьбе".to_string()
        }
        fn no_trail(&self) -> String {
            "Без следа".to_string()
        }
        fn trail_kind(&self, trail: &trails::Trail) -> String {
            if trail.id == "molten_lava" { "Расплавленная лава".to_string() } else { trail.name.to_string() }
        }
        fn trail_default_color(&self) -> String {
            "По умолчанию".to_string()
        }
        fn prismatic_color(&self, color: &trails::PrismaticColor) -> String {
            if color.index == 13 { "Ледяной поток".to_string() } else { color.name.to_string() }
        }
    }
    let ru = Catalog::build_in(&game, &names(), Some(&names()), &archive_with(&without_child), &MockRu);
    let ru_slot = ru.slot(None, "trail").unwrap();
    assert_eq!((ru_slot.name.as_str(), ru_slot.default.name.as_str()), ("След при ходьбе", "Без следа"));
    assert_eq!(ru_slot.entry("molten_lava").unwrap().name, "Расплавленная лава");
    assert_eq!(ru_slot.entry("ethereal_flame").unwrap().styles[0].name, "По умолчанию");
    assert_eq!(ru_slot.entry("ethereal_flame").unwrap().styles[13].name, "Ледяной поток");
    assert_eq!(ru.english.get("molten_lava").map(String::as_str), Some("Molten Lava Trail"));

    assert!(self::catalog(&everything()).slot(None, "trail").is_none());
}

#[test]
fn items_and_sets_say_how_rare_they_are() {
    let catalog = catalog(&everything());
    let rarities: Vec<(&str, &str, [u8; 3])> =
        catalog.rarities.iter().map(|rarity| (rarity.id.as_str(), rarity.name.as_str(), rarity.color)).collect();
    assert_eq!(
        rarities,
        [
            ("common", "Common", [0xb0, 0xc3, 0xd9]),
            ("mythical", "Mythical", [0x88, 0x47, 0xff]),
            ("legendary", "Legendary", NO_COLOR),
            ("immortal", "Immortal", [0xe4, 0xae, 0x39]),
        ],
        "the commonest first, by the game's names where it has them"
    );

    let name_of = |place: Option<usize>| place.map(|place| catalog.rarities[place].id.as_str());
    let rarity = |pick: Pick| name_of(catalog.entry(&pick).unwrap().rarity);
    assert_eq!(rarity(Pick::hero(AXE, "weapon", "9040")), Some("mythical"));
    assert_eq!(rarity(Pick::hero(AXE, "head", "8910")), Some("common"), "from the kind of item it is");
    assert_eq!(rarity(Pick::world("courier", "10003")), Some("immortal"));
    assert_eq!(rarity(Pick::world("weather", "556")), None, "the game does not say");

    let axe = catalog.hero(AXE).unwrap();
    let set = |key: &str| name_of(axe.sets.iter().find(|set| set.key == key).unwrap().rarity);
    assert_eq!(set("armor_of_the_vanguard"), Some("legendary"), "as rare as the bundle it is sold as");
    assert_eq!(set("crested_set"), Some("mythical"), "no bundle: as rare as its rarest piece");
    assert_eq!(axe.slots[0].default.rarity, None, "a default is not a thing to own");
}

#[test]
fn lists_a_slot_for_the_effects_of_each_ability_that_has_items() {
    const JUGG: &str = "npc_dota_hero_juggernaut";
    let text = effects_sample();
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let present = [
        "models/items/juggernaut/serra.vmdl_c",
        "models/items/juggernaut/two_winds.vmdl_c",
        "models/items/juggernaut/plain.vmdl_c",
        "models/items/juggernaut/ward_blade.vmdl_c",
        "particles/persona_edge/fury.vpcf_c",
        "particles/bloomer/slash.vpcf_c",
        "panorama/images/spellicons/juggernaut_blade_fury_png.vtex_c",
        "panorama/images/econ/items/juggernaut/edge_png.vtex_c",
        "panorama/images/econ/items/juggernaut/serra_gold_png.vtex_c",
    ];
    let mut files: Vec<PackFile> = present.iter().map(|&path| PackFile { path, data: b"x" }).collect();
    files.push(PackFile { path: "scripts/npc/heroes/npc_dota_hero_juggernaut.txt", data: JUGGERNAUT_FILE.as_bytes() });
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap();
    let tokens = [
        ("DOTA_Tooltip_ability_juggernaut_blade_fury", "Blade Fury"),
        ("DOTA_Tooltip_ability_juggernaut_omni_slash", "#|m|#Omnislash"),
        ("LoadoutSlot_weapon", "Weapon"),
        ("Style_Gold", "Gold"),
    ];
    let lines: String = tokens.iter().map(|(token, name)| format!("\"{token}\" \"{name}\"\n")).collect();
    let names = Names::parse(format!("\"lang\" {{ \"Tokens\" {{ {lines} }} }}").as_bytes());
    let catalog = Catalog::build(&game, &names, &archive);

    let jugg = catalog.hero(JUGG).unwrap();
    let slots: Vec<(&str, &str, Vec<&str>)> = jugg.slots.iter().map(|slot| (slot.id.as_str(), slot.name.as_str(), ids(&slot.items))).collect();
    assert_eq!(
        slots,
        [
            ("weapon", "Weapon", vec!["203", "201", "207"]),
            ("head", "Head", vec!["204", "208", "202"]),
            ("ability_effects_1", "Blade Fury effects", vec!["200", "202"]),
            ("ability_effects_4", "Omnislash effects", vec!["208", "201"]),
            ("ability_effects_2", "Healing Ward effects", vec!["202", "207"]),
            ("weapon_persona_1", "Persona Weapon", vec!["205"]),
            ("ability_effects_1_persona_1", "Persona Blade Fury effects", vec!["205"]),
        ]
    );
    let slot = |id: &str| catalog.slot(Some(JUGG), id).unwrap();
    assert!(slot("ability_effects_1").is_for_effects() && !slot("weapon").is_for_effects());

    let fury = slot("ability_effects_1");
    assert_eq!(fury.default.name, "Blade Fury");
    assert_eq!(fury.default.picture.as_deref(), Some("panorama/images/spellicons/juggernaut_blade_fury_png.vtex_c"));
    assert_eq!(slot("ability_effects_2").default.name, "Healing Ward", "the game has no name for it here");
    assert_eq!(slot("ability_effects_2").default.picture, None);

    let edge = fury.entry("200").unwrap();
    assert_eq!(edge.name, "Edge of the Lost");
    assert_eq!(edge.picture.as_deref(), Some("panorama/images/econ/items/juggernaut/edge_png.vtex_c"));
    assert_eq!(edge.worn_in.as_deref(), Some("Weapon"));
    assert!(edge.styles.is_empty());
    assert_eq!(fury.entry("202").unwrap().worn_in.as_deref(), Some("Head"));
    assert_eq!(slot("ability_effects_1_persona_1").entry("205").unwrap().worn_in.as_deref(), Some("Persona Weapon"));
    assert_eq!(slot("weapon").entry("201").unwrap().worn_in, None, "said of effects only");

    let serra = slot("ability_effects_4").entry("201").unwrap();
    let styles: Vec<(u32, &str, Option<&str>)> = serra.styles.iter().map(|style| (style.index, style.name.as_str(), style.picture.as_deref())).collect();
    assert_eq!(styles, [(0, "Style 1", None), (1, "Gold", Some("panorama/images/econ/items/juggernaut/serra_gold_png.vtex_c"))]);
    assert_eq!(serra.first_style(), 0);
    assert_eq!(slot("weapon").entry("201").unwrap().styles.len(), 3, "worn, it has all three");

    let bloomer = slot("ability_effects_4").entry("208").unwrap();
    let styles: Vec<(u32, &str)> = bloomer.styles.iter().map(|style| (style.index, style.name.as_str())).collect();
    assert_eq!(styles, [(1, "Style 2")]);
    assert_eq!(bloomer.first_style(), 1);
    assert!(bloomer.has_style(1) && !bloomer.has_style(0));

    let picks = [
        Pick::hero(JUGG, "ability_effects_4", "201").styled(1),
        Pick::hero(JUGG, "ability_effects_4", "201").styled(2),
        Pick::hero(JUGG, "ability_effects_4", "200"),
        Pick::hero(JUGG, "ability_effects_3", "204"),
        Pick::hero(JUGG, "ability_effects_4", "208"),
        Pick::hero(JUGG, "ability_effects_4", "208").styled(1),
    ];
    let settled: Vec<Option<Pick>> = picks.iter().map(|pick| catalog.settled(pick)).collect();
    assert_eq!(
        settled,
        [
            Some(picks[0].clone()),
            Some(Pick::hero(JUGG, "ability_effects_4", "201")),
            None,
            None,
            Some(picks[5].clone()),
            Some(picks[5].clone()),
        ],
        "a style the effects do not differ by gives way to the first that they have"
    );

    let bare = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&[PackFile { path: "x", data: b"x" }]).unwrap()).unwrap();
    let without = Catalog::build(&game, &names, &bare);
    assert!(without.hero(JUGG).unwrap().slots.iter().all(|slot| !slot.is_for_effects()));
}

const TINY: &str = "npc_dota_hero_tiny";
const TINY_ITEMS: &str = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Tiny's Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" { "npc_dota_hero_tiny" "1" } }
    "2" { "name" "Tiny's Tiny Form" "prefab" "default_item" "item_slot" "shoulder" "used_by_heroes" { "npc_dota_hero_tiny" "1" } }
    "3" { "name" "Tiny's Tree" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_tiny" "1" } }
    "11" { "name" "Old Head" "prefab" "wearable" "item_slot" "head" "used_by_heroes" { "npc_dota_hero_tiny" "1" } }
    "12" { "name" "Icy Tiny" "prefab" "wearable" "item_slot" "shoulder" "used_by_heroes" { "npc_dota_hero_tiny" "1" } }
    "13" { "name" "Icy Tree" "prefab" "wearable" "used_by_heroes" { "npc_dota_hero_tiny" "1" }
        "visuals" { "styles" { "0" { "name" "#Style_Frost" } "1" { "name" "#Style_Thaw" } } } }
    "14" { "name" "Tree of Moods" "prefab" "wearable" "used_by_heroes" { "npc_dota_hero_tiny" "1" }
        "visuals" { "styles" { "0" { "auto_style_rule" "modifier_tiny_grow == 0" } "1" { "auto_style_rule" "modifier_tiny_grow > 0" "skin" "1" } } } }
}
"item_sets"
{
    "icy" { "name" "#Set_Icy" "items" { "Old Head" "1" "Icy Tiny" "1" "Icy Tree" "1" } }
    "old" { "name" "#Set_Old" "items" { "Old Head" "1" } }
}
}
"##;
const TINY_FILE: &str = r##"
"DOTAHeroes"
{
"npc_dota_hero_tiny"
{
    "NameAliases" "Stone Giant"
    "ItemSlots"
    {
        "0" { "SlotName" "weapon" "SlotText" "#LoadoutSlot_Weapon" }
        "1" { "SlotName" "shoulder" "SlotText" "#LoadoutSlot_Tiny_Body_0" }
        "2" { "SlotName" "taunt" "SlotText" "#LoadoutSlot_Taunt" }
    }
}
}
"##;

fn catalog_of(items: &str, hero_file: Option<&str>, tokens: &[(&str, &str)]) -> Catalog {
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let mut files = vec![PackFile { path: "x", data: b"x" }];
    files.extend(hero_file.map(|file| PackFile { path: "scripts/npc/heroes/a_hero.txt", data: file.as_bytes() }));
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap();
    let lines: String = tokens.iter().map(|(token, name)| format!("\"{token}\" \"{name}\"\n")).collect();
    Catalog::build(&game, &Names::parse(format!("\"lang\" {{ \"Tokens\" {{ {lines} }} }}").as_bytes()), &archive)
}

fn tiny_catalog(with_his_file: bool) -> Catalog {
    let tokens = [("npc_dota_hero_tiny:n", "Tiny"), ("LoadoutSlot_Weapon", "Weapon"), ("LoadoutSlot_Tiny_Body_0", "Tiny"), ("LoadoutSlot_Shoulder", "Shoulder")];
    catalog_of(TINY_ITEMS, with_his_file.then_some(TINY_FILE), &tokens)
}

#[test]
fn slots_that_the_game_gives_one_name_are_told_apart() {
    const ALCHEMIST: &str = "npc_dota_hero_alchemist";
    let default = |id: u32, slot: &str| format!(r#""{id}" {{ "name" "Default {slot}" "prefab" "default_item" "item_slot" "{slot}" "used_by_heroes" {{ "{ALCHEMIST}" "1" }} }}"#);
    let wearable = |id: u32, slot: &str| format!(r#""{id}" {{ "name" "A {slot}" "prefab" "wearable" "item_slot" "{slot}" "used_by_heroes" {{ "{ALCHEMIST}" "1" }} }}"#);
    let slots = ["weapon", "body_head", "head", "weapon_persona_1", "shapeshift_persona_1"];
    let items: String = slots.iter().enumerate().map(|(place, slot)| default(place as u32 + 1, slot) + &wearable(place as u32 + 11, slot)).collect();
    let items = format!(
        r#""items_game" {{ "prefabs" {{ "default_item" {{ "item_slot" "weapon" "baseitem" "1" }} "wearable" {{ "item_slot" "weapon" }} }} "items" {{ {items} }} }}"#
    );
    let texts = ["#LoadoutSlot_Weapon", "#LoadoutSlot_Head", "#LoadoutSlot_Head", "#LoadoutSlot_Weapon", "#LoadoutSlot_Persona_Elder_Dragon"];
    let listed: String = slots.iter().zip(texts).map(|(slot, text)| format!(r#""{slot}" {{ "SlotName" "{slot}" "SlotText" "{text}" }}"#)).collect();
    let file = format!(r#""DOTAHeroes" {{ "{ALCHEMIST}" {{ "ItemSlots" {{ {listed} }} }} }}"#);
    let tokens = [
        ("LoadoutSlot_Weapon", "Weapon"),
        ("LoadoutSlot_Head", "Head"),
        ("LoadoutSlot_body_head", "Body - Head"),
        ("LoadoutSlot_Persona_Elder_Dragon", "Persona Dragon"),
    ];

    let catalog = catalog_of(&items, Some(&file), &tokens);
    let names: Vec<&str> = catalog.hero(ALCHEMIST).unwrap().slots.iter().map(|slot| slot.name.as_str()).collect();
    assert_eq!(names, ["Weapon", "Body - Head", "Head", "Persona Weapon", "Persona Dragon"]);

    let bare = catalog_of(&items, None, &tokens);
    let names: Vec<&str> = bare.hero(ALCHEMIST).unwrap().slots.iter().map(|slot| slot.name.as_str()).collect();
    assert_eq!(names, ["Weapon", "Body - Head", "Head", "Persona Weapon", "Persona Shapeshift"]);
}

#[test]
fn a_hero_has_the_slots_its_own_file_lists_by_the_names_it_gives_them() {
    let catalog = tiny_catalog(true);
    let tiny = catalog.hero(TINY).unwrap();
    let slots: Vec<(&str, &str)> = tiny.slots.iter().map(|slot| (slot.id.as_str(), slot.name.as_str())).collect();
    assert_eq!(slots, [("weapon", "Weapon"), ("shoulder", "Tiny")]);
    assert_eq!(tiny.aliases, ["Stone Giant"]);

    let sets: Vec<(&str, Vec<&str>)> = tiny.sets.iter().map(|set| (set.key.as_str(), set.pieces.iter().map(|piece| piece.slot.as_str()).collect())).collect();
    assert_eq!(sets, [("icy", vec!["shoulder", "weapon"])]);
    assert_eq!(catalog.settled(&Pick::hero(TINY, "head", "11")), None);

    let bare = tiny_catalog(false);
    let tiny = bare.hero(TINY).unwrap();
    let slots: Vec<(&str, &str)> = tiny.slots.iter().map(|slot| (slot.id.as_str(), slot.name.as_str())).collect();
    assert_eq!(slots, [("head", "Head"), ("shoulder", "Shoulder"), ("weapon", "Weapon")]);
    assert_eq!(tiny.sets.len(), 2);
    assert!(tiny.aliases.is_empty());
}

#[test]
fn a_slot_says_which_heroes_share_its_default_item() {
    const SVEN: &str = "npc_dota_hero_sven";
    let items = r#""items_game" { "prefabs" { "default_item" { "item_slot" "weapon" "baseitem" "1" } "wearable" { "item_slot" "weapon" } } "items" {
        "1" { "name" "Everybody's Pet" "prefab" "default_item" "item_slot" "summon" "used_by_heroes" { "npc_dota_hero_axe" "1" "npc_dota_hero_sven" "1" "npc_dota_hero_riki" "1" } }
        "2" { "name" "Axe's Axe" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
        "11" { "name" "Axe's Dog" "prefab" "wearable" "item_slot" "summon" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
        "12" { "name" "Sven's Cat" "prefab" "wearable" "item_slot" "summon" "used_by_heroes" { "npc_dota_hero_sven" "1" } }
        "13" { "name" "A Red Axe" "prefab" "wearable" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    } }"#;
    let catalog = catalog_of(items, None, &[("npc_dota_hero_sven:n", "Sven"), ("npc_dota_hero_riki:n", "Riki")]);
    let sharers = |hero: &str, slot: &str| -> Vec<(String, String)> {
        catalog.slot(Some(hero), slot).unwrap().shared_with.iter().map(|other| (other.id.clone(), other.name.clone())).collect()
    };
    let named = |id: &str, name: &str| (id.to_string(), name.to_string());
    assert_eq!(sharers(AXE, "summon"), [named("npc_dota_hero_riki", "Riki"), named(SVEN, "Sven")]);
    assert_eq!(sharers(SVEN, "summon"), [named(AXE, "Axe"), named("npc_dota_hero_riki", "Riki")]);
    assert!(sharers(AXE, "weapon").is_empty(), "a default item of his alone");
}

#[test]
fn styles_the_game_switches_by_itself_are_not_listed() {
    let catalog = tiny_catalog(true);
    let weapon = catalog.slot(Some(TINY), "weapon").unwrap();
    assert_eq!(weapon.entry("13").unwrap().styles.len(), 2, "styles to choose between");
    assert!(weapon.entry("14").unwrap().styles.is_empty(), "states the game goes through by itself");

    let moody = Pick::hero(TINY, "weapon", "14");
    assert_eq!(catalog.settled(&moody.clone().styled(1)), Some(moody.clone()));
    assert_eq!(catalog.settled(&moody), Some(moody));
    let thawed = Pick::hero(TINY, "weapon", "13").styled(1);
    assert_eq!(catalog.settled(&thawed), Some(thawed.clone()));
    assert_eq!(catalog.settled(&thawed.clone().styled(7)), Some(thawed.styled(0)));
    assert_eq!(catalog.settled(&Pick::hero(TINY, "weapon", "99")), None);
    assert_eq!(catalog.settled(&Pick::hero(TINY, "head", "11")), None, "a slot he has no more");
}

#[test]
fn states_the_game_switches_by_itself_are_no_styles_for_ability_effects_either() {
    const LIFESTEALER: &str = "npc_dota_hero_life_stealer";
    let items = r#""items_game" { "prefabs" { "default_item" { "item_slot" "back" "baseitem" "1" } "wearable" { "item_slot" "back" } } "items" {
        "1" { "name" "Lifestealer's Back" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_life_stealer" "1" } }
        "11" { "name" "Profane Union" "prefab" "wearable" "used_by_heroes" { "npc_dota_hero_life_stealer" "1" }
            "static_attributes" { "can_equip_as_ability_effects" "1" }
            "visuals" {
                "styles" { "0" { "auto_style_rule" "modifier_life_stealer_rage <= 0" } "1" { "auto_style_rule" "modifier_life_stealer_rage > 0" } }
                "asset_modifier" { "type" "ability_icon" "asset" "life_stealer_rage" "modifier" "life_stealer_rage_immortal" "apply_when_equipped_in_ability_effects_slot" "1" }
                "asset_modifier" { "type" "particle" "asset" "particles/rage.vpcf" "modifier" "particles/rage_immortal.vpcf" "style" "1" "apply_when_equipped_in_ability_effects_slot" "1" }
            } }
    } }"#;
    let file = r##""DOTAHeroes" { "npc_dota_hero_life_stealer" { "ItemSlots" {
        "0" { "SlotName" "back" "SlotText" "#LoadoutSlot_Back" } "1" { "SlotName" "ability_effects_1" "SlotText" "life_stealer_rage" } } } }"##;
    let catalog = catalog_of(items, Some(file), &[]);
    assert!(catalog.slot(Some(LIFESTEALER), "back").unwrap().entry("11").unwrap().styles.is_empty(), "worn, the item has states");
    let rage = catalog.slot(Some(LIFESTEALER), "ability_effects_1").unwrap().entry("11").unwrap();
    assert!(rage.styles.is_empty(), "its effects for Rage are one choice: those of all its states");
    assert_eq!(rage.first_style(), 0);
    assert_eq!(rage.gaps, [Gap::Files], "the effect of its second state is looked for too, and the game here has none");
}

#[test]
fn every_file_that_is_gone_is_listed_not_only_the_first_of_an_item() {
    let items = r#""items_game" { "prefabs" { "default_item" { "item_slot" "weapon" "baseitem" "1" } "wearable" { "item_slot" "weapon" } } "items" {
        "1" { "name" "Axe's Axe" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
        "11" { "name" "Two Lost Glows" "prefab" "wearable" "model_player" "models/items/axe/two_glows.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } "visuals" {
            "asset_modifier" { "type" "particle_create" "modifier" "particles/lost/one.vpcf" }
            "asset_modifier" { "type" "particle_create" "modifier" "particles/lost/two.vpcf" }
        } }
    } }"#;
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let catalog = Catalog::build(&game, &Names::default(), &archive(&["models/items/axe/two_glows.vmdl_c"]));
    assert_eq!(catalog.slot(Some(AXE), "weapon").unwrap().entry("11").unwrap().gaps, [Gap::Files]);
    assert_eq!(catalog.lost_files, ["particles/lost/one.vpcf", "particles/lost/two.vpcf"]);
}

#[test]
fn a_hero_is_found_by_its_name_and_by_its_other_names() {
    let hero = |name: &str, aliases: &[&str]| Hero {
        id: String::new(),
        name: name.to_string(),
        aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
        attribute: None,
        picture: None,
        sets: Vec::new(),
        slots: Vec::new(),
    };
    let anti_mage = hero("Anti-Mage", &["am", "wei", "antimage"]);
    let shaman = hero("Shadow Shaman", &["ss", "Rhasta"]);
    let prophet = hero("Nature's Prophet", &["np", "furion"]);

    assert_eq!(anti_mage.fits(""), Some(0), "nothing typed fits every hero");
    assert_eq!(anti_mage.fits("am"), Some(0));
    assert_eq!(anti_mage.fits("anti"), Some(0));
    assert_eq!(shaman.fits("rhasta"), Some(0), "whatever the case");
    assert_eq!(anti_mage.fits("mage"), Some(1));
    assert_eq!(shaman.fits("sham"), Some(1));
    assert_eq!(prophet.fits("prop"), Some(1));
    assert_eq!(prophet.fits("fur"), Some(1));
    assert_eq!(shaman.fits("am"), Some(2));
    assert_eq!(prophet.fits("urio"), Some(2));
    assert_eq!(shaman.fits("axe"), None);
}

#[test]
fn what_belongs_to_a_persona_is_told_apart_and_listed_last() {
    assert_eq!(persona_base("weapon_persona_1"), Some("weapon"));
    assert_eq!(persona_base("offhand_weapon_persona_1"), Some("offhand_weapon"));
    assert_eq!(persona_base("head_persona_12"), Some("head"));
    for other in ["weapon", "persona_selector", "_persona_1", "weapon_persona_", "weapon_persona_x"] {
        assert_eq!(persona_base(other), None, "{other}");
    }

    let mut slots = [
        "weapon",
        "ability_effects_2_persona_1",
        "weapon_persona_1",
        "ability_effects_2",
        "persona_selector",
        "head",
        "head_persona_1",
        "ability_effects_1",
        "costume",
    ];
    slots.sort_by_key(|slot| list_place(slot));
    assert_eq!(
        slots,
        [
            "weapon",
            "head",
            "costume",
            "ability_effects_2",
            "ability_effects_1",
            "persona_selector",
            "weapon_persona_1",
            "head_persona_1",
            "ability_effects_2_persona_1"
        ]
    );
}

#[test]
fn personas_say_which_of_the_heros_they_are_whatever_their_place_in_the_list() {
    let items = r#""items_game" { "items" {
        "1" { "name" "Default Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
        "2" { "name" "Zealot" "prefab" "wearable" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_axe" "1" }
            "visuals" { "asset_modifier" { "type" "persona" "persona" "1" } } }
        "3" { "name" "Acolyte" "prefab" "wearable" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_axe" "1" }
            "visuals" { "asset_modifier" { "type" "persona" "persona" "2" } } }
    } }"#;
    let built = catalog_of(items, None, &[]);
    let stamp = (1, 2, 3);
    let kept = decode_file(&encode_file("7049", "english", stamp, &built).unwrap(), "7049", "english", stamp).unwrap();
    for catalog in [built, kept] {
        let slot = catalog.slot(Some(AXE), PERSONA_SELECTOR).unwrap();
        let personas: Vec<(&str, Option<u32>)> = slot.items.iter().map(|entry| (entry.name.as_str(), entry.persona)).collect();
        assert_eq!(personas, [("Acolyte", Some(2)), ("Zealot", Some(1))]);
        assert_eq!(slot.default.persona, None);
        assert!(slot.items.iter().all(|entry| entry.worn_in.is_none()), "that is a name to show, and of effects only");
    }
}

#[test]
fn names_are_tidied() {
    assert_eq!(plain("#|f|#Crystal Maiden"), "Crystal Maiden");
    assert_eq!(plain("Axe"), "Axe");
    assert_eq!(plain("#1 Fan"), "#1 Fan");
    assert_eq!(title("crystal_maiden"), "Crystal Maiden");
    assert_eq!(title("weapon"), "Weapon");
    assert_eq!(title("offhand_weapon_persona_1"), "Offhand Weapon Persona 1");
}

#[test]
fn load_cached_writes_reuses_and_invalidates_catalog_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("cache");
    let (dota, archive) = sample_dota(dir.path(), 7001);
    let first = Catalog::load_cached(&dota, &archive, "english", &English, &cache_dir).unwrap();
    let cache_file = cache_dir.join(format!("catalog_7001_english_v{CATALOG_CACHE_VERSION}.bin"));
    assert!(cache_file.exists(), "cache file should be written on miss");
    assert!(first.any_hero(AXE).is_some());
    assert!(!first.all_heroes().is_empty());

    let second = Catalog::load_cached(&dota, &archive, "english", &English, &cache_dir).unwrap();
    assert_eq!(second.heroes.len(), first.heroes.len());
    assert_eq!(second.any_hero(AXE).map(|h| h.name.as_str()), first.any_hero(AXE).map(|h| h.name.as_str()));
    assert_eq!(second.all_heroes().len(), first.all_heroes().len());

    std::fs::write(dota.root().join("game/dota/steam.inf"), "ClientVersion=7002\n").unwrap();
    let third = Catalog::load_cached(&dota, &archive, "english", &English, &cache_dir).unwrap();
    assert!(cache_dir.join(format!("catalog_7002_english_v{CATALOG_CACHE_VERSION}.bin")).exists());
    assert!(!cache_file.exists(), "older build cache file should be swept");
    assert_eq!(third.heroes.len(), first.heroes.len());
}

fn small_dota(dir: &Path, build: u32) -> DotaInstall {
    let root = dir.join("dota");
    std::fs::create_dir_all(root.join("game/dota")).unwrap();
    std::fs::create_dir_all(root.join("game/bin/win64")).unwrap();
    std::fs::write(root.join("game/bin/win64/dota2.exe"), b"").unwrap();
    std::fs::write(root.join("game/dota/steam.inf"), format!("ClientVersion={build}\n")).unwrap();
    DotaInstall::at(root).unwrap()
}

fn sample_dota(dir: &Path, build: u32) -> (DotaInstall, Archive) {
    let dota = small_dota(dir, build);
    let mut files = vec![(ITEMS_GAME, SAMPLE.as_bytes())];
    files.extend(MODELS.iter().map(|&path| (path, b"model".as_slice())));
    vpk::write_package(&dota.game_archive(), &packed(&files)).unwrap();
    let archive = Archive::open(&dota.game_archive()).unwrap();
    (dota, archive)
}

fn packed<'a>(files: &[(&'a str, &'a [u8])]) -> Vec<PackFile<'a>> {
    files.iter().map(|&(path, data)| PackFile { path, data }).collect()
}

fn load_as_it_is(dir: &Path, dota: &DotaInstall, language: &str) -> Result<Catalog> {
    let archive = Archive::open(&dota.game_archive()).unwrap();
    Catalog::load_cached(dota, &archive, language, &English, &dir.join("cache"))
}

fn load_small_dota(dir: &Path, files: &[(&str, &[u8])], unreadable: &[&str], language: &str) -> Result<Catalog> {
    let dota = small_dota(dir, 7049);
    std::fs::write(dota.game_archive(), archive_with_unreadable(&packed(files), unreadable)).unwrap();
    load_as_it_is(dir, &dota, language)
}

fn is_cached(dir: &Path) -> bool {
    std::fs::read_dir(dir.join("cache")).is_ok_and(|mut files| files.next().is_some())
}

fn names_text(tokens: &[(&str, &str)]) -> String {
    let lines: String = tokens.iter().map(|(token, name)| format!("\"{token}\" \"{name}\"\n")).collect();
    format!("\"lang\" {{ \"Tokens\" {{ {lines} }} }}")
}

const JUGG: &str = "npc_dota_hero_juggernaut";
const JUGG_FILE: &str = "scripts/npc/heroes/npc_dota_hero_juggernaut.txt";
const FURY: &str = "particles/persona_edge/fury.vpcf_c";

#[test]
fn a_catalog_without_all_of_its_text_is_an_error_and_is_not_kept() {
    let (items, names) = (effects_sample(), names_text(&[("LoadoutSlot_weapon", "Weapon")]));
    let [items_names, dota_names, abilities_names] = NAME_FILES.map(|file| names_file(file, "english"));
    let files: Vec<(&str, &[u8])> = vec![
        (ITEMS_GAME, items.as_bytes()),
        (JUGG_FILE, JUGGERNAUT_FILE.as_bytes()),
        (&items_names, names.as_bytes()),
        (&dota_names, names.as_bytes()),
        (&abilities_names, names.as_bytes()),
    ];
    let pick = Pick::hero(JUGG, "ability_effects_1", "200");
    for file in [ITEMS_GAME, JUGG_FILE, &items_names, &dota_names, &abilities_names] {
        let dir = tempfile::tempdir().unwrap();
        let failed = load_small_dota(dir.path(), &files, &[file], "english");
        assert!(matches!(failed, Err(Error::Io { .. })), "{file}: {:?}", failed.err());
        assert!(!is_cached(dir.path()), "{file}");
        let healthy = load_small_dota(dir.path(), &files, &[], "english").unwrap();
        assert_eq!(healthy.settled(&pick), Some(pick.clone()), "{file}");
        assert!(is_cached(dir.path()), "{file}");

        let without: Vec<(&str, &[u8])> = files.iter().copied().filter(|(path, _)| *path != file).collect();
        assert_eq!(load_small_dota(dir.path(), &without, &[], "english").is_ok(), file != ITEMS_GAME, "{file}");
    }
}

#[test]
fn text_that_is_damaged_and_can_still_be_understood_is_an_error_until_it_is_repaired() {
    let (names, dota_names) = (names_text(&GEM_NAMES), names_file("dota", "english"));
    let mut files: Vec<(&str, &[u8])> = GEM_FILES.iter().map(|&path| (path, b"x".as_slice())).collect();
    files.extend([(ITEMS_GAME, PACKS.as_bytes()), (JUGG_FILE, JUGGERNAUT_FILE.as_bytes()), (&dota_names, names.as_bytes())]);
    let dir = tempfile::tempdir().unwrap();
    let dota = small_dota(dir.path(), 7049);
    vpk::write_package(&dota.game_archive(), &packed(&files)).unwrap();
    let picks = [Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15").styled(3), Pick::hero(AXE, "weapon", "20").with_effect(Some(826))];

    let list = archive_stamp(&dota.game_archive());
    let data_file = dota.game_archive().with_file_name("pak01_000.vpk");
    let whole = std::fs::read(&data_file).unwrap();
    let red_axe = &PACKS[PACKS.find("\"20\"\n\t\t{\n\t\t\t\"name\"\t\t\"Red Axe\"").unwrap()..];
    let red_axe = &red_axe[..red_axe.find("\n\t\t}").unwrap() + 4];
    let damages: [(&str, &str, u8); 4] = [
        ("a file of names full of zeros", &names, 0),
        ("the name of an effect", "Attrib_Particle15", b'9'),
        ("an item of zeros", red_axe, 0),
        ("a hero's file full of zeros", JUGGERNAUT_FILE, 0),
    ];
    for (what, part, byte) in damages {
        let at = whole.windows(part.len()).position(|bytes| bytes == part.as_bytes()).unwrap();
        let mut damaged = whole.clone();
        damaged[at..at + part.len()].fill(byte);
        std::fs::write(&data_file, &damaged).unwrap();
        for (path, text) in &files {
            let read = Archive::open(&dota.game_archive()).unwrap().read(path).unwrap().unwrap();
            assert!(!path.ends_with(".txt") || read.len() == text.len() && crate::kv::validate(&read, path).is_ok(), "{what}: {path} can still be understood");
        }
        let failed = load_as_it_is(dir.path(), &dota, "english");
        assert!(matches!(failed, Err(Error::Format { .. })), "{what}: {:?}", failed.err());
        assert!(!is_cached(dir.path()), "{what}");

        std::fs::write(&data_file, &whole).unwrap();
        let repaired = load_as_it_is(dir.path(), &dota, "english").unwrap();
        for pick in &picks {
            assert_eq!(repaired.settled(pick).as_ref(), Some(pick), "{what}");
        }
        assert!(is_cached(dir.path()) && archive_stamp(&dota.game_archive()) == list, "{what}");
        clear_cache(&dir.path().join("cache"));
    }
}

fn all_of(catalog: &Catalog) -> Vec<u8> {
    encode_file("", "", (0, 0, 0), catalog).unwrap()
}

fn juggernauts_picks() -> [Pick; 3] {
    [Pick::hero(JUGG, "ability_effects_1", "200"), Pick::hero(JUGG, "ability_effects_4", "201").styled(1), Pick::hero(JUGG, "ability_effects_1_persona_1", "205")]
}

#[test]
fn an_effect_that_cannot_be_read_takes_nothing_from_the_catalog_which_is_not_kept() {
    let (items, fury) = (effects_sample(), compiled_file(&[]));
    let files: [(&str, &[u8]); 3] = [(ITEMS_GAME, items.as_bytes()), (JUGG_FILE, JUGGERNAUT_FILE.as_bytes()), (FURY, &fury)];
    let dir = tempfile::tempdir().unwrap();
    let unread = load_small_dota(dir.path(), &files, &[FURY], "english").unwrap();
    assert!(unread.unread.as_deref().is_some_and(|why| why.contains("pak01_007.vpk")), "{:?}", unread.unread);
    assert!(!is_cached(dir.path()));

    let healthy = load_small_dota(dir.path(), &files, &[], "english").unwrap();
    assert!(healthy.unread.is_none() && is_cached(dir.path()));
    assert_eq!(all_of(&unread), all_of(&healthy));
    let gaps = |slot: &str, item: &str| unread.entry(&Pick::hero(JUGG, slot, item)).unwrap().gaps.clone();
    assert_eq!((gaps("ability_effects_1_persona_1", "205"), gaps("ability_effects_2", "202")), (vec![], vec![Gap::Files]));
    assert!(!unread.lost_files.is_empty() && unread.lost_files.iter().all(|lost| !FURY.starts_with(lost.as_str())));
    for pick in juggernauts_picks() {
        assert_eq!(unread.settled(&pick), Some(pick));
    }
}

#[test]
fn a_damaged_archive_of_the_core_takes_nothing_from_the_catalog_which_is_not_kept() {
    let (items, fury) = (effects_sample(), compiled_file(&[]));
    let files: [(&str, &[u8]); 2] = [(ITEMS_GAME, items.as_bytes()), (JUGG_FILE, JUGGERNAUT_FILE.as_bytes())];
    let dir = tempfile::tempdir().unwrap();
    let core = dir.path().join("dota/game/core/pak01_dir.vpk");
    std::fs::create_dir_all(core.parent().unwrap()).unwrap();
    std::fs::write(&core, b"half an archive").unwrap();
    let damaged = load_small_dota(dir.path(), &files, &[], "english").unwrap();
    assert!(damaged.unread.is_some() && !is_cached(dir.path()));
    let entries = |catalog: &Catalog| catalog.heroes.iter().flat_map(|hero| &hero.slots).flat_map(|slot| &slot.items).cloned().collect::<Vec<Entry>>();
    assert!(damaged.lost_files.is_empty() && entries(&damaged).iter().all(|entry| entry.gaps.is_empty()));

    std::fs::write(&core, vpk::build(&packed(&[(FURY, &fury)])).unwrap()).unwrap();
    let healthy = load_small_dota(dir.path(), &files, &[], "english").unwrap();
    assert!(healthy.unread.is_none() && is_cached(dir.path()));
    assert!(healthy.lost_files.iter().all(|lost| !FURY.starts_with(lost.as_str())) && entries(&healthy).iter().any(|entry| !entry.gaps.is_empty()));
    assert_eq!(entries(&damaged).iter().map(|entry| &entry.id).collect::<Vec<_>>(), entries(&healthy).iter().map(|entry| &entry.id).collect::<Vec<_>>());
    for pick in juggernauts_picks() {
        assert_eq!((damaged.settled(&pick), healthy.settled(&pick)), (Some(pick.clone()), Some(pick)));
    }
}

#[test]
fn names_of_a_language_that_are_not_there_are_the_english_ones_and_unreadable_ones_are_an_error() {
    let (english, russian) = (names_text(&GEM_NAMES), names_text(&[("Attrib_Particle15", "Пламя")]));
    let (english_file, russian_file) = (names_file("dota", "english"), names_file("dota", "russian"));
    let mut files: Vec<(&str, &[u8])> = GEM_FILES.iter().map(|&path| (path, b"x".as_slice())).collect();
    files.extend([(ITEMS_GAME, PACKS.as_bytes()), (&english_file, english.as_bytes())]);
    let by_hand = Pick::world("courier", "10096").with_effect(Some(21));
    let on_a_hero = Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15").styled(3);
    let settles = |mut catalog: Catalog| {
        catalog.world.iter_mut().find(|slot| slot.id == "courier").unwrap().items[0].id = "10096".into();
        assert_eq!(catalog.settled(&by_hand), Some(by_hand.clone()), "not the default one in its place");
        assert_eq!(catalog.settled(&on_a_hero), Some(on_a_hero.clone()));
        catalog.hero_effects.iter().find(|effect| effect.id == 15).unwrap().name.clone()
    };

    let dir = tempfile::tempdir().unwrap();
    assert_eq!(settles(load_small_dota(dir.path(), &files, &[], "russian").unwrap()), "Ethereal Flame");
    assert!(is_cached(dir.path()));
    clear_cache(&dir.path().join("cache"));

    files.push((&russian_file, russian.as_bytes()));
    for file in [&russian_file, &english_file] {
        let failed = load_small_dota(dir.path(), &files, &[file], "russian");
        assert!(matches!(failed, Err(Error::Io { .. })), "{file}: {:?}", failed.err());
        assert!(!is_cached(dir.path()), "{file}");
    }
    assert_eq!(settles(load_small_dota(dir.path(), &files, &[], "russian").unwrap()), "Пламя");
    clear_cache(&dir.path().join("cache"));
    assert_eq!(settles(load_small_dota(dir.path(), &files, &[&russian_file], "english").unwrap()), "Ethereal Flame");
}

#[test]
fn a_cache_of_the_versions_that_kept_catalogs_read_by_half_is_made_anew() {
    let dir = tempfile::tempdir().unwrap();
    let files: [(&str, &[u8]); 1] = [(ITEMS_GAME, SAMPLE.as_bytes())];
    load_small_dota(dir.path(), &files, &[], "english").unwrap();
    let kept = dir.path().join(format!("cache/catalog_7049_english_v{CATALOG_CACHE_VERSION}.bin"));
    let stamp = archive_stamp(&dir.path().join("dota/game/dota/pak01_dir.vpk")).unwrap();
    let mut bytes = std::fs::read(&kept).unwrap();
    assert!(decode_file(&bytes, "7049", "english", stamp).is_some());
    for seed in [0x444D_4509, 0x444D_450C] {
        bytes[8..12].copy_from_slice(&schema_fingerprint(seed, env!("CARGO_PKG_VERSION")).to_le_bytes());
        assert!(decode_file(&bytes, "7049", "english", stamp).is_none(), "{seed:#x}");
    }
}

#[test]
fn shared_effects_pools_avoid_per_slot_cloning_and_survive_binary_cache_roundtrip() {
    let catalog = gem_catalog(&[], &GEM_NAMES);
    let axe = catalog.hero(AXE).unwrap();
    assert!(!axe.slots[0].effects.is_empty());
    let courier = catalog.slot(None, "courier").unwrap();
    assert!(!courier.effects.is_empty());
    assert!(!courier.effects.ptr_eq(&axe.slots[0].effects), "courier pool has distinct sort order");

    let stamp = (123_456, 1_700_000_000, 42);
    let encoded = encode_file("7035", "english", stamp, &catalog).unwrap();
    let decoded = decode_file(&encoded, "7035", "english", stamp).unwrap();
    assert_eq!(decoded.heroes.len(), catalog.heroes.len());
    assert_eq!(decoded.world.len(), catalog.world.len());
    assert_eq!(decoded.rarities, catalog.rarities);
    assert_eq!(decoded.lost_files, catalog.lost_files);
    assert_eq!(decoded.moved_files, catalog.moved_files);
    let decoded_axe = decoded.hero(AXE).unwrap();
    assert_eq!(decoded_axe.slots[0].effects, axe.slots[0].effects);
    assert_eq!(decoded.slot(None, "courier").unwrap().effects, courier.effects);
}

#[test]
fn binary_cache_cleans_stale_v1_json_and_recovers_from_corruption_truncation_or_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("cache");
    std::fs::create_dir_all(&cache_dir).unwrap();
    let (dota, archive) = sample_dota(dir.path(), 7035);

    let stale_v1 = cache_dir.join("catalog_7035_english_v1.json");
    let stale_v2 = cache_dir.join("catalog_7035_english_v2.bin");
    let stale_old_build = cache_dir.join(format!("catalog_7030_english_v{CATALOG_CACHE_VERSION}.bin"));
    let unrelated = cache_dir.join("picks.json");
    std::fs::write(&stale_v1, b"{\"legacy\":true}").unwrap();
    std::fs::write(&stale_v2, b"DMEColdv2").unwrap();
    std::fs::write(&stale_old_build, b"DMEColdbuild").unwrap();
    std::fs::write(&unrelated, b"{}").unwrap();

    let built = Catalog::load_cached(&dota, &archive, "english", &English, &cache_dir).unwrap();
    let cache_file = cache_dir.join(format!("catalog_7035_english_v{CATALOG_CACHE_VERSION}.bin"));
    assert!(cache_file.exists());
    assert!(!stale_v1.exists(), "stale v1.json cache should be cleaned up");
    assert!(!stale_v2.exists(), "stale v2.bin cache should be cleaned up");
    assert!(!stale_old_build.exists(), "stale old-build bin cache should be cleaned up");
    assert!(unrelated.exists(), "unrelated files in cache_dir must not be deleted");

    let valid_bytes = std::fs::read(&cache_file).unwrap();
    let stamp = archive_stamp(&dota.game_archive()).unwrap();

    let mut bad_magic = valid_bytes.clone();
    bad_magic[0] = b'X';
    assert!(decode_file(&bad_magic, "7035", "english", stamp).is_none());

    let mut bad_ver = valid_bytes.clone();
    bad_ver[4..8].copy_from_slice(&99u32.to_le_bytes());
    assert!(decode_file(&bad_ver, "7035", "english", stamp).is_none());

    let mut bad_schema = valid_bytes.clone();
    bad_schema[8..12].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    assert!(decode_file(&bad_schema, "7035", "english", stamp).is_none());

    let mut bad_crc = valid_bytes.clone();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 0x01;
    assert!(decode_file(&bad_crc, "7035", "english", stamp).is_none());

    assert!(decode_file(&valid_bytes[..valid_bytes.len() / 2], "7035", "english", stamp).is_none());
    assert!(decode_file(&valid_bytes[..10], "7035", "english", stamp).is_none());

    assert!(decode_file(&valid_bytes, "7036", "english", stamp).is_none());
    assert!(decode_file(&valid_bytes, "7035", "russian", stamp).is_none());
    assert!(decode_file(&valid_bytes, "7035", "english", (stamp.0 + 1, stamp.1, stamp.2)).is_none());

    std::fs::write(&cache_file, &bad_crc).unwrap();
    let recovered = Catalog::load_cached(&dota, &archive, "english", &English, &cache_dir).unwrap();
    assert_eq!(recovered.heroes.len(), built.heroes.len());
    assert_eq!(recovered.any_hero(AXE).map(|h| h.name.as_str()), built.any_hero(AXE).map(|h| h.name.as_str()));
    assert_eq!(std::fs::read(&cache_file).unwrap(), valid_bytes, "rebuilt valid cache replaces corrupt file");
}

#[test]
fn v3_binary_cache_preserves_set_hero_tags_and_optional_entry_fields() {
    let custom_effects = Effects::from(vec![
        Effect { id: 900, name: "Custom Glow".to_string(), for_couriers: false, colorable: false, default_color: None },
        Effect { id: 15, name: "Ethereal Flame".to_string(), for_couriers: true, colorable: true, default_color: Some([255, 120, 50]) },
    ]);
    let catalog = Catalog {
        heroes: vec![Hero {
            id: AXE.to_string(),
            name: "Axe".to_string(),
            aliases: vec!["mogul".to_string()],
            attribute: Some(crate::heroes::Attribute::Strength),
            picture: Some("heroes/npc_dota_hero_axe".to_string()),
            sets: vec![Set {
                key: "mixed_set".to_string(),
                name: "Mixed Set".to_string(),
                picture: Some("sets/mixed".to_string()),
                pieces: vec![
                    Pick::hero(AXE, "weapon", "9040").styled(2).with_effect(Some(15)),
                    Pick::hero("npc_dota_hero_sven", "head", "8910"),
                    Pick::world("courier", "10003"),
                ],
                rarity: Some(0),
            }],
            slots: vec![Slot {
                id: "weapon".to_string(),
                name: "Weapon".to_string(),
                default: Entry {
                    id: "2".to_string(),
                    name: "Axe's Axe".to_string(),
                    picture: None,
                    styles: Vec::new(),
                    rarity: None,
                    worn_in: None,
                    persona: None,
                    gaps: Vec::new(),
                },
                items: vec![
                    Entry {
                        id: "9040".to_string(),
                        name: "Full Entry".to_string(),
                        picture: Some("items/9040".to_string()),
                        styles: vec![
                            StyleEntry { index: 1, name: "Gold".to_string(), picture: Some("items/9040_gold".to_string()), color: None },
                            StyleEntry { index: 13, name: "Glacial Flow".to_string(), picture: None, color: Some([50, 171, 220]) },
                        ],
                        rarity: Some(0),
                        worn_in: Some("Weapon".to_string()),
                        persona: Some(2),
                        gaps: vec![Gap::Files, Gap::Checkered],
                    },
                    Entry {
                        id: "9041".to_string(),
                        name: "Sparse Entry".to_string(),
                        picture: None,
                        styles: Vec::new(),
                        rarity: None,
                        worn_in: None,
                        persona: None,
                        gaps: Vec::new(),
                    },
                ],
                effects: custom_effects,
                shared_with: vec![Sharer { id: "npc_dota_hero_sven".to_string(), name: "Sven".to_string() }],
            }],
        }],
        plain_heroes: Vec::new(),
        world: Vec::new(),
        rarities: vec![Rarity { id: "mythical".to_string(), name: "Mythical".to_string(), color: [0x88, 0x47, 0xff] }],
        hero_effects: Effects::default(),
        lost_files: vec!["particles/missing.vpcf".to_string()],
        moved_files: vec![("a.vpcf_c".to_string(), "b.vpcf_c".to_string())],
        unread: None,
        english: HashMap::from([("9040".to_string(), "Full Entry".to_string())]),
        hero_index: HashMap::new(),
        all_hero_order: Vec::new(),
    };

    let stamp = (42_000, 1_700_000_123, 999);
    let encoded = encode_file("7035", "russian", stamp, &catalog).unwrap();
    assert_eq!(u32::from_le_bytes(encoded[4..8].try_into().unwrap()), 3);

    let decoded = decode_file(&encoded, "7035", "russian", stamp).unwrap();
    let hero = decoded.hero(AXE).unwrap();
    assert_eq!(hero.sets[0].pieces, catalog.heroes[0].sets[0].pieces);
    let slot = &hero.slots[0];
    assert_eq!(slot.effects, catalog.heroes[0].slots[0].effects);
    assert_eq!(slot.items[0].id, "9040");
    assert_eq!(slot.items[0].picture.as_deref(), Some("items/9040"));
    assert_eq!(slot.items[0].styles.len(), 2);
    assert_eq!(slot.items[0].styles[0].index, 1);
    assert_eq!(slot.items[0].styles[0].picture.as_deref(), Some("items/9040_gold"));
    assert_eq!(slot.items[0].styles[0].color, None);
    assert_eq!(slot.items[0].styles[1].index, 13);
    assert_eq!(slot.items[0].styles[1].color, Some([50, 171, 220]));
    assert_eq!(slot.items[0].rarity, Some(0));
    assert_eq!(slot.items[0].worn_in.as_deref(), Some("Weapon"));
    assert_eq!(slot.items[0].gaps, [Gap::Files, Gap::Checkered]);
    assert_eq!(slot.items[1].id, "9041");
    assert_eq!(slot.items[1].picture, None);
    assert!(slot.items[1].styles.is_empty());
    assert_eq!(slot.items[1].rarity, None);
    assert_eq!(slot.items[1].worn_in, None);
    assert_eq!((slot.items[0].persona, slot.items[1].persona), (Some(2), None));
    assert!(slot.items[1].gaps.is_empty());
    assert_eq!(decoded.english.get("9040").map(String::as_str), Some("Full Entry"));
}

#[test]
fn dead_reborn_reftononexistentsystem_and_arcana_level_blocks_do_not_mark_gaps() {
    let items = r#""items_game" {
        "prefabs" {
            "default_item" { "item_slot" "back" "baseitem" "1" }
            "wearable" { "item_slot" "back" }
        }
        "items" {
            "1" { "name" "Default Back" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "5086" {
                "name" "Span of Black Nihility" "prefab" "wearable"
                "model_player" "models/items/axe/nihility.vmdl"
                "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" {
                    "asset_modifier0" {
                        "type" "particle"
                        "asset" "particles/reftononexistentsystem/cannotfindremap/nightstalker_void_cast.vpcf"
                        "modifier" "particles/reftononexistentsystem/cannotfindremap/nightstalker_black_nihility_void_cast.vpcf"
                    }
                    "asset_modifier1" {
                        "type" "particle_create"
                        "modifier" "particles/axe/ambient_ok.vpcf"
                    }
                }
            }
            "6400" {
                "name" "Arms of Deep Magma" "prefab" "wearable"
                "model_player" "models/items/axe/magma.vmdl"
                "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" {
                    "asset_modifier0" {
                        "type" "particle_create"
                        "modifier" "particles/axe/ambient_ok.vpcf"
                        "required_arcana_level" "1"
                    }
                }
            }
        }
    }"#;
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let files: Vec<(String, Vec<u8>)> = vec![
        ("models/items/axe/nihility.vmdl_c".into(), crate::resource::tests::compiled_file(&[])),
        ("models/items/axe/magma.vmdl_c".into(), crate::resource::tests::compiled_file(&[])),
        ("particles/axe/ambient_ok.vpcf_c".into(), crate::resource::tests::compiled_file(&[])),
    ];
    let packed: Vec<PackFile<'_>> = files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
    let catalog = Catalog::build(&game, &Names::default(), &archive);

    let back = catalog.slot(Some(AXE), "back").unwrap();
    assert!(back.entry("5086").unwrap().gaps.is_empty(), "reftononexistentsystem sentinel must be skipped");
    assert!(back.entry("6400").unwrap().gaps.is_empty(), "required_arcana_level is no gap");
    assert!(catalog.lost_files.is_empty());
}

#[test]
fn skin_on_item_visuals_checks_only_that_material_group_in_catalog() {
    let items = r#""items_game" {
        "player_loadout_slots" { "0" "courier" }
        "prefabs" { "courier" { "item_slot" "courier" } }
        "items" {
            "595" { "name" "Default Courier" "prefab" "courier" "baseitem" "1" }
            "13475" {
                "name" "Baby Roshan 2017" "prefab" "courier"
                "visuals" {
                    "skin" "1"
                    "asset_modifier0" { "type" "courier" "asset" "radiant" "modifier" "models/courier/baby_rosh/babyroshan_alt.vmdl" }
                }
            }
            "13481" {
                "name" "Baby Roshan 2018" "prefab" "courier"
                "visuals" {
                    "skin" "2"
                    "asset_modifier0" { "type" "courier" "asset" "radiant" "modifier" "models/courier/baby_rosh/babyroshan_alt.vmdl" }
                }
            }
            "13499" {
                "name" "Broken Skin 3 Roshan" "prefab" "courier"
                "visuals" {
                    "skin" "3"
                    "asset_modifier0" { "type" "courier" "asset" "radiant" "modifier" "models/courier/baby_rosh/babyroshan_alt.vmdl" }
                }
            }
        }
    }"#;
    let vmdl = crate::resource::tests::vmdl_with_skins(
        4,
        &[
            &["materials/rosh/default.vmat"],
            &["materials/rosh/gold.vmat"],
            &["materials/rosh/silver.vmat"],
            &["materials/rosh/missing_ti2023.vmat"],
        ],
        &[],
    );
    let files: Vec<(String, Vec<u8>)> = vec![
        ("models/courier/baby_rosh/babyroshan_alt.vmdl_c".into(), vmdl),
        ("materials/rosh/default.vmat_c".into(), crate::resource::tests::compiled_file(&[])),
        ("materials/rosh/gold.vmat_c".into(), crate::resource::tests::compiled_file(&[])),
        ("materials/rosh/silver.vmat_c".into(), crate::resource::tests::compiled_file(&[])),
    ];
    let packed: Vec<PackFile<'_>> = files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let catalog = Catalog::build(&game, &Names::default(), &archive);

    let couriers = catalog.slot(None, "courier").unwrap();
    assert!(couriers.entry("13475").unwrap().gaps.is_empty(), "skin 1 is intact");
    assert!(couriers.entry("13481").unwrap().gaps.is_empty(), "skin 2 is intact");
    assert_eq!(couriers.entry("13499").unwrap().gaps, [Gap::Files], "skin 3 is genuinely missing");
    assert_eq!(catalog.lost_files, ["materials/rosh/missing_ti2023.vmat"]);
}

#[test]
fn dead_versus_screens_loading_screens_empty_couriers_and_broken_modelless_hero_items_are_hidden() {
    let items = r#""items_game" {
        "player_loadout_slots" {
            "0" "courier"
            "1" "versus_screen"
            "2" "loading_screen"
        }
        "prefabs" {
            "courier" { "item_slot" "courier" }
            "misc" { "item_slot" "none" }
            "versus_screen" { "item_slot" "versus_screen" }
            "loading_screen" { "item_slot" "loading_screen" }
            "default_item" { "item_slot" "weapon" "baseitem" "1" }
            "wearable" { "item_slot" "weapon" }
        }
        "items" {
            "595" { "name" "Default Courier" "prefab" "courier" "baseitem" "1" }
            "12148" { "name" "TI 2017 Golden Mystery Courier" "prefab" "misc" "item_slot" "courier" }
            "10003" {
                "name" "Valid Courier" "prefab" "courier"
                "visuals" { "asset_modifier0" { "type" "courier" "modifier" "models/courier/ok.vmdl" } }
            }

            "12970" { "name" "Default Versus Screen" "prefab" "versus_screen" "baseitem" "1" }
            "12535" {
                "name" "Winter Versus Screen" "prefab" "versus_screen"
                "visuals" { "asset_modifier0" { "type" "versus_screen" "modifier" "file://{resources}/layout/hud/versus/dota_hud_versus_scene_winter.xml" } }
            }
            "13791" {
                "name" "Battle Pass 2022 Versus Screen II" "prefab" "versus_screen"
                "visuals" { "asset_modifier0" { "type" "versus_screen" "modifier" "file://{resources}/layout/hud/versus/dota_hud_versus_scene_drow.xml" } }
            }

            "10000" { "name" "Default Loading Screen" "prefab" "loading_screen" "baseitem" "1" }
            "10001" {
                "name" "Valid Vtex Loading Screen" "prefab" "loading_screen"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "loadingscreens//newbloom/loadingscreen.vtex" } }
            }
            "10002" {
                "name" "Valid Tga Loading Screen" "prefab" "loading_screen"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "loadingscreens/carnival/bex" } }
            }
            "10004" {
                "name" "Valid Png Loading Screen" "prefab" "loading_screen"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "teamfancontent/season_13/123/wallpaper0.png" } }
            }
            "11468" {
                "name" "Scourge Dominion" "prefab" "loading_screen"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "loadingscreens/plague_lord/loadingscreen.vtex" } }
            }
            "10913" {
                "name" "The Fiend Cleaver" "prefab" "loading_screen"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "loadingscreens/fiend_cleaver_alt_screen/loadingscreen" } }
            }

            "1" { "name" "Default Ambient" "prefab" "default_item" "item_slot" "ambient_effects" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "19007" {
                "name" "Arc Warden BP 2021 Ambient FX" "prefab" "wearable" "item_slot" "ambient_effects"
                "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" {
                    "asset_modifier" {
                        "type" "particle"
                        "asset" "particles/units/heroes/hero_arc_warden/arc_warden_ambient.vpcf"
                        "modifier" "particles/econ/items/arc_warden/arc_warden_bp_2021/arc_warden_bp_2021_ambient.vpcf"
                    }
                }
            }
            "2" { "name" "Default Weapon" "prefab" "default_item" "item_slot" "weapon" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "19008" {
                "name" "Working Modelless Effect" "prefab" "wearable" "item_slot" "weapon"
                "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" {
                    "asset_modifier" { "type" "particle" "asset" "particles/a.vpcf" "modifier" "particles/ok_fx.vpcf" }
                }
            }
            "19009" {
                "name" "Icon Only Item" "prefab" "wearable" "item_slot" "weapon"
                "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" {
                    "asset_modifier0" { "type" "ability_icon" "asset" "axe_berserkers_call" "modifier" "axe_custom_call" }
                    "asset_modifier1" { "type" "particle" "asset" "particles/a.vpcf" "modifier" "particles/missing_bonus.vpcf" }
                }
            }
        }
    }"#;
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let files: Vec<(String, Vec<u8>)> = vec![
        ("models/courier/ok.vmdl_c".into(), crate::resource::tests::compiled_file(&[])),
        ("panorama/layout/hud/versus/dota_hud_versus_scene_winter.vxml_c".into(), b"xml".to_vec()),
        ("panorama/images/loadingscreens/newbloom/loadingscreen.vtex_c".into(), b"tex".to_vec()),
        ("panorama/images/loadingscreens/carnival/bex_tga.vtex_c".into(), b"tex".to_vec()),
        ("panorama/images/teamfancontent/season_13/123/wallpaper0_png.vtex_c".into(), b"tex".to_vec()),
        ("particles/ok_fx.vpcf_c".into(), crate::resource::tests::compiled_file(&[])),
    ];
    let packed: Vec<PackFile<'_>> = files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
    let catalog = Catalog::build(&game, &Names::default(), &archive);

    assert_eq!(ids(&catalog.slot(None, "courier").unwrap().items), ["10003"], "empty placeholder courier 12148 hidden");
    assert_eq!(ids(&catalog.slot(None, "versus_screen").unwrap().items), ["12535"], "missing versus screen 13791 hidden");
    assert_eq!(
        ids(&catalog.slot(None, "loading_screen").unwrap().items),
        ["10004", "10002", "10001"],
        "dead loading screens 11468 and 10913 hidden while valid vtex/tga/png/double-slash stay"
    );
    assert!(catalog.slot(Some(AXE), "ambient_effects").is_none(), "broken modelless ambient 19007 and its slot hidden");
    assert_eq!(
        ids(&catalog.slot(Some(AXE), "weapon").unwrap().items),
        ["19009", "19008"],
        "modelless hero items with existing particle or non-file modifier stay listed"
    );
    assert_eq!(catalog.lost_files, ["particles/missing_bonus.vpcf"]);
}

#[test]
fn hero_effects_pool_settles_hero_effect_picks_and_round_trips_cache() {
    let catalog = gem_catalog(&[], &GEM_NAMES);
    let ids: Vec<u32> = catalog.hero_effects.iter().map(|e| e.id).collect();
    assert_eq!(ids, [826, 21, 15]);
    assert!(catalog.hero_effects.ptr_eq(&catalog.slot(Some(AXE), "weapon").unwrap().effects));

    let ok = Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "826").styled(2).with_effect(Some(15));
    assert_eq!(catalog.settled(&ok), Some(Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "826")));
    let styled_ef = Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15").styled(13).with_effect(Some(21));
    assert_eq!(catalog.settled(&styled_ef), Some(Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15").styled(13)));
    let bad_style_ef = Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15").styled(99);
    assert_eq!(catalog.settled(&bad_style_ef), Some(Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "15")));
    let plain = Pick::hero("npc_dota_hero_lina", crate::apply::HERO_EFFECT_SLOT, "15").styled(5);
    assert_eq!(catalog.settled(&plain), Some(plain));
    assert_eq!(catalog.settled(&Pick::hero(AXE, crate::apply::HERO_EFFECT_SLOT, "999")), None);
    assert_eq!(catalog.settled(&Pick::hero("npc_dota_hero_nobody", crate::apply::HERO_EFFECT_SLOT, "826")), None);

    let stamp = (999, 1_700_000_000, 1);
    let encoded = encode_file("7035", "english", stamp, &catalog).unwrap();
    let decoded = decode_file(&encoded, "7035", "english", stamp).unwrap();
    assert_eq!(decoded.hero_effects, catalog.hero_effects);
    assert!(decoded.hero_effects.ptr_eq(&decoded.slot(Some(AXE), "weapon").unwrap().effects));
}

#[test]
fn clear_cache_removes_only_catalog_cache_files() {
    let dir = tempfile::tempdir().unwrap();
    let bin1 = dir.path().join("catalog_7035_english_v3.bin");
    let json1 = dir.path().join("catalog_7030_russian_v1.json");
    let keep = dir.path().join("picks.json");
    std::fs::write(&bin1, b"bin").unwrap();
    std::fs::write(&json1, b"json").unwrap();
    std::fs::write(&keep, b"{}").unwrap();

    clear_cache(dir.path());
    assert!(!bin1.exists() && !json1.exists());
    assert!(keep.exists());
}

#[test]
fn thumbnail_fallbacks_reject_empty_slot_and_fix_typos_sets_loading_persona_siege_and_events() {
    let items = r#""items_game" {
        "player_loadout_slots" {
            "0" "loading_screen"
            "1" "radiant_siege_creeps"
        }
        "prefabs" {
            "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
            "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
            "bundle" { "item_class" "bundle" }
            "key" { "item_class" "tool" }
            "tool" { "item_class" "tool" "item_slot" "none" }
            "loading_screen" { "item_slot" "loading_screen" }
            "radiantsiegecreeps" { "item_slot" "radiant_siege_creeps" }
        }
        "items" {
            "1" { "name" "Default Weapon" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "2" { "name" "Default Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "848" { "name" "Default Persona" "prefab" "default_item" "item_slot" "persona_selector" "image_inventory" "econ/testitem_slot_empty" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "849" { "name" "Some Persona" "prefab" "wearable" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "8507" { "name" "Style1 Typo" "prefab" "wearable" "item_slot" "head" "model_player" "models/a.vmdl" "image_inventory" "econ/items/doom/herald_khorne_head/herald_khorne_head1" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "13758" { "name" "Stem Typo" "prefab" "wearable" "item_slot" "weapon" "model_player" "models/a.vmdl" "image_inventory" "econ/items/rattletrap/watchcog1" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "22275" {
                "name" "Aghs BP Avatar of the Impossible Realm" "prefab" "bundle"
                "image_inventory" "econ/testitem_slot_empty"
                "bundle" { "Style1 Typo" "1" "Stem Typo" "1" }
            }
            "10000" { "name" "Default LS" "prefab" "loading_screen" "baseitem" "1" }
            "22558" {
                "name" "BP 2022 LS" "prefab" "loading_screen"
                "image_inventory" "econ/testitem_slot_empty"
                "visuals" { "asset_modifier0" { "type" "loading_screen" "modifier" "loadingscreens/compendium2021_5_ls/loadingscreen.vtex" } }
            }
            "34462" { "name" "Default Radiant Siege" "prefab" "radiantsiegecreeps" "baseitem" "1" "image_inventory" "econ/tools/default_radiant_siege_creeps" }
            "34464" { "name" "Custom Radiant Siege" "prefab" "radiantsiegecreeps" }

            "26215" { "name" "SF Set" "prefab" "bundle" "event_id" "EVENT_ID_WINTER_2025" "image_inventory" "econ/sets/dota_item_sf_dark_lord" "bundle" { "Style1 Typo" "1" } }
            "36173" {
                "name" "Winter 2025 Effects" "prefab" "tool" "item_class" "dota_item_wearable" "event_id" "EVENT_ID_WINTER_2025" "image_inventory" "econ/testitem_slot_empty"
                "visuals" { "asset_modifier0" { "type" "particle" "asset" "particles/msg_fx/msg_deny.vpcf" "modifier" "particles/ok.vpcf" } }
            }
            "34405" { "name" "Generic Key" "prefab" "key" "event_id" "EVENT_ID_SPRING_2026" "image_inventory" "econ/tools/quartero_gold" }
            "34406" { "name" "Spring Key" "prefab" "key" "event_id" "EVENT_ID_SPRING_2026" "image_inventory" "events/seasonal/artwork/quartero_antique_spring" }
            "34395" {
                "name" "Spring 2026 Effects" "prefab" "tool" "item_class" "dota_item_wearable" "event_id" "EVENT_ID_SPRING_2026" "image_inventory" "econ/testitem_slot_empty"
                "visuals" { "asset_modifier0" { "type" "particle" "asset" "particles/msg_fx/msg_deny.vpcf" "modifier" "particles/ok.vpcf" } }
            }
            "30238" {
                "name" "TI 2024 Effects" "prefab" "tool" "item_class" "dota_item_wearable" "image_inventory" "econ/tools/ti2023_effects"
                "visuals" { "asset_modifier0" { "type" "particle" "asset" "particles/msg_fx/msg_deny.vpcf" "modifier" "particles/ok.vpcf" } }
            }
            "17528" {
                "name" "Frostivus Effects" "prefab" "tool" "item_class" "dota_item_wearable" "image_inventory" "econ/testitem_slot_empty"
                "visuals" { "asset_modifier0" { "type" "particle" "asset" "particles/msg_fx/msg_deny.vpcf" "modifier" "particles/ok.vpcf" } }
            }
        }
    }"#;
    let game = ItemsGame::parse(items.as_bytes()).unwrap();
    let files = [
        "models/a.vmdl_c",
        "particles/ok.vpcf_c",
        "panorama/images/econ/testitem_slot_empty_png.vtex_c",
        "panorama/images/heroes/npc_dota_hero_axe_png.vtex_c",
        "panorama/images/econ/items/doom/herald_khorne_head/herald_khorne_head_style1_png.vtex_c",
        "panorama/images/econ/items/rattletrap/watchcog_png.vtex_c",
        "panorama/images/econ/sets/v2/avatar_of_the_impossible_realm_small_png.vtex_c",
        "panorama/images/loadingscreens/compendium2021_5_ls/loadingscreen.vtex_c",
        "panorama/images/spellicons/creep_siege_png.vtex_c",
        "panorama/images/econ/sets/dota_item_sf_dark_lord_png.vtex_c",
        "panorama/images/events/seasonal/artwork/quartero_antique_winter_png.vtex_c",
        "panorama/images/econ/tools/quartero_gold_png.vtex_c",
        "panorama/images/events/seasonal/artwork/quartero_antique_spring_png.vtex_c",
        "panorama/images/econ/tools/ti2023_effects_png.vtex_c",
        "panorama/images/econ/tools/ti2024_collectors_aegis_png.vtex_c",
        "panorama/images/econ/tools/frostivus_2023_key_png.vtex_c",
    ];
    let catalog = Catalog::build(&game, &Names::default(), &archive(&files));
    let axe = catalog.hero(AXE).unwrap();

    assert_eq!(
        catalog.slot(Some(AXE), "head").unwrap().entry("8507").unwrap().picture.as_deref(),
        Some("panorama/images/econ/items/doom/herald_khorne_head/herald_khorne_head_style1_png.vtex_c")
    );
    assert_eq!(
        catalog.slot(Some(AXE), "weapon").unwrap().entry("13758").unwrap().picture.as_deref(),
        Some("panorama/images/econ/items/rattletrap/watchcog_png.vtex_c")
    );
    assert_eq!(
        axe.sets.iter().find(|s| s.key == "Aghs BP Avatar of the Impossible Realm").unwrap().picture.as_deref(),
        Some("panorama/images/econ/sets/v2/avatar_of_the_impossible_realm_small_png.vtex_c")
    );
    assert_eq!(
        catalog.slot(Some(AXE), "persona_selector").unwrap().default.picture.as_deref(),
        Some("panorama/images/heroes/npc_dota_hero_axe_png.vtex_c")
    );
    assert_eq!(
        catalog.slot(None, "loading_screen").unwrap().entry("22558").unwrap().picture.as_deref(),
        Some("panorama/images/loadingscreens/compendium2021_5_ls/loadingscreen.vtex_c")
    );
    assert_eq!(
        catalog.slot(None, "radiant_siege_creeps").unwrap().default.picture.as_deref(),
        Some("panorama/images/spellicons/creep_siege_png.vtex_c")
    );

    let deny = catalog.slot(None, "fx_deny").unwrap();
    assert_eq!(
        deny.entry("36173").unwrap().picture.as_deref(),
        Some("panorama/images/events/seasonal/artwork/quartero_antique_winter_png.vtex_c")
    );
    assert_eq!(
        deny.entry("34395").unwrap().picture.as_deref(),
        Some("panorama/images/events/seasonal/artwork/quartero_antique_spring_png.vtex_c")
    );
    assert_eq!(
        deny.entry("30238").unwrap().picture.as_deref(),
        Some("panorama/images/econ/tools/ti2024_collectors_aegis_png.vtex_c")
    );
    assert_eq!(
        deny.entry("17528").unwrap().picture.as_deref(),
        Some("panorama/images/econ/tools/frostivus_2023_key_png.vtex_c")
    );
}
