use serde_json::json;

use super::texts::plain_amount;
use super::*;
use crate::names::Names;

const PA: &str = "npc_dota_hero_phantom_assassin";

fn file() -> serde_json::Value {
    let carry = json!({
        "role": 0, "pair": 1, "matches": 1000,
        "start": [[0, 2, 900, 500], [1, 1, 400, 210]],
        "items": [[7, 3, 300, 150], [2, 9, 950, 520], [3, 11, 900, 500], [4, 16, 880, 495], [5, 30, 300, 180], [6, 38, 150, 100], [8, 33, 100, 60]],
        "talents": [[2, 600, 330], [3, 350, 160]],
    });
    let mid = json!({ "role": 1, "pair": 1, "matches": 300, "items": [[9, 2, 24, 12], [5, 20, 150, 70]] });
    let low = json!({ "role": 0, "pair": 0, "matches": 4000 });
    json!({
        "format": 2, "made": 1_000_000, "source": "STRATZ", "patch": "7.41f", "sampled": 900,
        "items": ["item_branches", "item_tango", "item_power_treads", "item_pers", "item_bfury", "item_basher", "item_abyssal_blade", "item_boots", "item_monkey_king_bar", "item_bottle"],
        "skills": ["phantom_assassin_stifling_dagger", "phantom_assassin_phantom_strike", "special_bonus_unique_phantom_assassin_5", "special_bonus_hp_250"],
        "heroes": { PA: [carry, mid, low] },
        "orders": { PA: [[0, 600, [0, 1, 0, 0, 2]], [1, 300, [1, 0]]] },
        "against": { "npc_dota_hero_windrunner": [[8, 300], [5, 150]], "npc_dota_hero_axe": [[5, 200]] },
        "pros": { "source": "OpenDota", "matches": 1227, "heroes": { PA: [[1, 40, [[9, 38, 2], [7, 40, 5], [2, 36, 9], [5, 30, 18], [8, 12, 25]]], [0, 20, [[9, 12, 3], [7, 20, 4]]]] } },
    })
}

fn read(file: &serde_json::Value) -> Result<Builds> {
    Builds::parse(file.to_string().as_bytes())
}

#[test]
fn a_hero_has_a_build_for_each_role_it_is_played_in_by_rank() {
    let builds = read(&file()).unwrap();
    assert_eq!((builds.source.as_str(), builds.patch.as_str()), ("STRATZ", "7.41f"));
    assert_eq!(builds.age_in_days(1_000_000 + 2 * 24 * 3600 + 9), 2);

    assert_eq!(builds.roles(PA, Rank::Archon), [Role::Carry, Role::Mid], "the most played first");
    assert_eq!(builds.roles(PA, Rank::Crusader), [Role::Carry, Role::Mid]);
    assert_eq!(builds.roles(PA, Rank::Herald), [Role::Carry]);
    assert!(builds.roles(PA, Rank::Immortal).is_empty());
    assert!(builds.roles("npc_dota_hero_axe", Rank::Archon).is_empty());

    let build = builds.of(PA, Rank::Archon, Role::Carry).unwrap();
    assert_eq!(build.matches, 1000);
    assert_eq!(build.start[0], Bought { item: "item_branches".to_string(), copies: 2, minute: 0, matches: 900, wins: 500 });
    assert_eq!(build.items[1], Bought { item: "item_power_treads".to_string(), copies: 1, minute: 9, matches: 950, wins: 520 });
    assert_eq!(build.items.iter().map(|item| (item.item.as_str(), item.minute)).collect::<Vec<_>>()[2..5], [("item_pers", 11), ("item_bfury", 16), ("item_basher", 30)]);
    assert_eq!(build.talent("special_bonus_unique_phantom_assassin_5").map(|taken| (taken.matches, taken.wins)), Some((600, 330)));
    assert!(build.talent("special_bonus_never_taken").is_none());
    assert_eq!((build.share(900), build.share(0), build.share(5000)), (90.0, 0.0, 100.0));
    assert_eq!((win_rate(600, 330), win_rate(0, 0)), (Some(55.0), None));

    assert!(builds.of(PA, Rank::Archon, Role::Offlane).is_none());
    assert_eq!(builds.all().map(|(hero, of_hero)| (hero, of_hero.len())).collect::<Vec<_>>(), [(PA, 3)]);
    assert!(builds.of("NPC_DOTA_HERO_PHANTOM_ASSASSIN", Rank::Guardian, Role::Carry).is_some(), "a hero is found whatever its letters are");
}

#[test]
fn a_file_of_another_shape_is_refused() {
    let refused = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut file = file();
        change(&mut file);
        read(&file).unwrap_err().to_string()
    };
    assert!(refused(&|file| file["format"] = json!(1)).contains("this version of the app does not read"));
    assert!(refused(&|file| file["heroes"][PA][0]["role"] = json!(5)).contains("a role there is none of"));
    assert!(refused(&|file| file["heroes"][PA][0]["pair"] = json!(4)).contains("a pair of ranks there is none of"));
    assert!(refused(&|file| file["heroes"][PA][0]["items"][0][0] = json!(99)).contains("its lists do not have"));
    assert!(refused(&|file| file["heroes"][PA][0]["talents"][0][0] = json!(4)).contains("its lists do not have"));
    assert!(refused(&|file| file["heroes"][PA][0]["items"][0] = json!([2, 9, 950])).contains("its lists do not have"));
    assert!(refused(&|file| file["heroes"][PA][0]["start"][0] = json!([0, 1, 950, 7, 7])).contains("its lists do not have"));
    assert!(refused(&|file| file["orders"][PA][0][2][1] = json!(4)).contains("its lists do not have"));
    assert!(refused(&|file| file["orders"][PA][0][0] = json!(7)).contains("a role there is none of"));
    assert!(refused(&|file| file["against"]["npc_dota_hero_axe"][0][0] = json!(10)).contains("its lists do not have"));
    assert!(refused(&|file| file["pros"]["heroes"][PA][0][2][0][0] = json!(10)).contains("its lists do not have"));
    assert!(refused(&|file| file["pros"]["heroes"][PA][0][0] = json!(7)).contains("a role there is none of"));
    let mut without = file();
    without.as_object_mut().unwrap().remove("pros");
    let builds = read(&without).unwrap();
    assert!(builds.pro_build(PA, Role::Mid).is_none() && builds.pro_source.is_empty() && builds.pro_matches == 0);
    assert!(Builds::parse(b"nonsense").is_err());
    assert!(Builds::parse(b"{}").is_err());
}

const NAMES: &str = r##""lang" { "Language" "English" "Tokens" {
    "DOTA_Tooltip_Ability_item_blink" "Blink Dagger"
    "DOTA_Tooltip_ability_phantom_assassin_stifling_dagger" "Stifling Dagger"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin_5" "+{s:bonus_attack_factor}%% Stifling Dagger Damage"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin_7" "-{s:bonus_AbilityCooldown}s Stifling Dagger Cooldown"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin_4" "+{s:bonus_duration}s Phantom Strike Duration"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin" "Triple Strike Stifling Dagger"
    "DOTA_Tooltip_ability_special_bonus_hp_250" "+{s:value} Health"
    "DOTA_Tooltip_ability_special_bonus_attack_damage_20" "+{s:value} Damage"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin_8" "+{s:value} Range and {s:nothing_known} Daggers"
    "DOTA_Tooltip_ability_special_bonus_unique_phantom_assassin_9" "{s:charges} Phantom Strike Charges"
} }"##;

const HERO: &str = r##""DOTAHeroes" { "npc_dota_hero_phantom_assassin" {
    "Ability1" "phantom_assassin_stifling_dagger"
    "Ability10" "special_bonus_unique_phantom_assassin_4"
    "Ability11" "special_bonus_unique_phantom_assassin_7"
    "Ability12" "special_bonus_hp_250"
    "Ability13" "special_bonus_unique_phantom_assassin_5"
    "Ability14" "special_bonus_attack_damage_20"
    "Ability15" "special_bonus_unique_phantom_assassin_8"
    "Ability16" "special_bonus_unique_phantom_assassin_9"
    "Ability17" "special_bonus_unique_phantom_assassin"
    "AbilityDefinitions" {
        "phantom_assassin_stifling_dagger" { "AbilityValues" {
            "AbilityCooldown" { "value" "6" "special_bonus_unique_phantom_assassin_7" "-2.0" }
            "attack_factor" { "value" "-70 -55 -40 -25" "special_bonus_unique_phantom_assassin_5" "+15" }
            "attack_factor_tooltip" { "value" "30 45 60 75" "special_bonus_unique_phantom_assassin_5" "+15" }
            "extra_daggers" { "special_bonus_unique_phantom_assassin" "2" }
        } }
        "phantom_assassin_phantom_strike" { "AbilityValues" {
            "duration" { "value" "3.0" "special_bonus_unique_phantom_assassin_4" "+0.8" }
        } }
        "special_bonus_unique_phantom_assassin_8" { "AbilityValues" { "value" "600" "vision" "800" } }
        "special_bonus_unique_phantom_assassin_9" { "AbilityValues" { "charges" { "value" "2 3" } } }
    }
} }"##;

const SKILLS: &str = r##""DOTAAbilities" { "Version" "1"
    "special_bonus_hp_250" { "AbilityType" "DOTA_ABILITY_TYPE_ATTRIBUTES" "AbilityValues" { "value" "250" } }
}"##;

const ITEMS: &str = r##""DOTAAbilities" {
    "item_pers" { "ID" "69" }
    "item_recipe_bfury" { "ItemRecipe" "1" "ItemResult" "item_bfury" "ItemRequirements" { "01" "item_broadsword;item_claymore;item_pers;item_quelling_blade*" } }
    "item_recipe_pers" { "ItemRecipe" "1" "ItemResult" "item_pers" "ItemRequirements" { "01" "item_ring_of_health;item_void_stone" "02" "item_other" } }
    "item_recipe_abyssal_blade" { "ItemRecipe" "1" "ItemResult" "item_abyssal_blade" "ItemRequirements" { "01" "item_basher;item_vanguard" } }
    "item_recipe_power_treads" { "ItemRecipe" "1" "ItemResult" "item_power_treads" "ItemRequirements" { "01" "item_boots;item_gloves;item_belt_of_strength" } }
}"##;

fn texts() -> GameTexts {
    GameTexts::from_files(Names::parse(NAMES.as_bytes()), &[HERO.as_bytes().to_vec()], ITEMS.as_bytes(), SKILLS.as_bytes())
}

#[test]
fn items_and_skills_go_by_the_games_own_names_and_pictures() {
    let texts = texts();
    assert_eq!(texts.item_name("item_blink"), "Blink Dagger");
    assert_eq!(texts.skill_name("phantom_assassin_stifling_dagger"), "Stifling Dagger");
    assert_eq!(texts.item_name("item_power_treads"), "Power Treads");
    assert!(texts.names("item_blink") && !texts.names("item_power_treads"));
    assert_eq!(texts.skill_name("phantom_assassin_phantom_strike"), "Phantom Assassin Phantom Strike");
    assert_eq!(item_picture("item_blink"), "panorama/images/items/blink_png.vtex_c");
    assert_eq!(skill_picture("phantom_assassin_blur"), "panorama/images/spellicons/phantom_assassin_blur_png.vtex_c");
}

#[test]
fn a_talent_says_what_it_does_with_the_amounts_of_the_games_files() {
    let texts = texts();
    let said: Vec<&str> = texts.talents(PA).iter().map(|talent| talent.text.as_str()).collect();
    assert_eq!(
        said,
        [
            "+0.8s Phantom Strike Duration",
            "-2s Stifling Dagger Cooldown",
            "+250 Health",
            "+15% Stifling Dagger Damage",
            "+20 Damage",
            "+600 Range and ? Daggers",
            "2 Phantom Strike Charges",
            "Triple Strike Stifling Dagger",
        ]
    );
    assert_eq!(texts.talents(PA)[3].id, "special_bonus_unique_phantom_assassin_5");
    assert_eq!(texts.talents("NPC_DOTA_HERO_PHANTOM_ASSASSIN").len(), 8);

    let invoker = br#""DOTAHeroes" { "npc_dota_hero_invoker" {
        "Ability1" "invoker_quas" "Ability16" "invoker_deafening_blast" "AbilityTalentStart" "17"
        "Ability18" "special_bonus_hp_250" "Ability17" "special_bonus_attack_damage_20" "Ability2" "invoker_wex"
    } }"#;
    let texts = GameTexts::from_files(Names::parse(NAMES.as_bytes()), &[invoker.to_vec()], b"", b"");
    assert_eq!(texts.talents("npc_dota_hero_invoker").iter().map(|talent| talent.text.as_str()).collect::<Vec<_>>(), ["+20 Damage", "+250 Health"]);
    assert!(texts.talents("npc_dota_hero_axe").is_empty());

    assert_eq!((plain_amount("+15"), plain_amount("-2.0"), plain_amount("=0"), plain_amount("0.8"), plain_amount("10 20 30"), plain_amount("x")), ("15".into(), "2".into(), "0".into(), "0.8".into(), "10".into(), "x".into()));
    let none = GameTexts::from_files(Names::default(), &[HERO.as_bytes().to_vec()], b"", b"");
    assert_eq!(none.talents(PA)[2].text, "Special Bonus Hp 250");
}

#[test]
fn an_item_that_is_only_a_part_of_another_is_not_an_item_of_its_own() {
    let texts = texts();
    assert!(texts.is_part_of_lower("item_pers", "item_bfury"));
    assert!(texts.is_part_of_lower("item_quelling_blade", "item_bfury"), "a part that is named with a star");
    assert!(texts.is_part_of_lower("item_void_stone", "item_bfury"), "a part of a part");
    assert!(texts.is_part_of_lower("item_basher", "item_abyssal_blade"));
    assert!(!texts.is_part_of_lower("item_bfury", "item_pers") && !texts.is_part_of_lower("item_basher", "item_bfury") && !texts.is_part_of_lower("item_other", "item_pers"));

    let builds = read(&file()).unwrap();
    let build = builds.of(PA, Rank::Archon, Role::Carry).unwrap();
    let whole: Vec<&str> = build.whole_items(&texts).into_iter().map(|item| item.item.as_str()).collect();
    assert_eq!(whole, ["item_power_treads", "item_bfury", "item_basher", "item_abyssal_blade", "item_monkey_king_bar"]);
    assert_eq!(build.whole_items(&GameTexts::default()).len(), 7);
}

#[test]
fn the_start_is_what_one_player_can_buy_with_the_gold_a_hero_starts_with() {
    let prices = br#""DOTAAbilities" {
        "item_tango" { "ItemCost" "90" } "item_blood_grenade" { "ItemCost" "50" } "item_branches" { "ItemCost" "55" }
        "item_magic_stick" { "ItemCost" "200" } "item_boots" { "ItemCost" "500" } "item_wind_lace" { "ItemCost" "225" }
        "item_ward_observer" { "ItemCost" "0" } "item_circlet" { "ItemCost" " 155 " }
        "item_famango" { "ItemCost" "0" "ItemPurchasable" "0" } "item_great_famango" { "ItemPurchasable" "0" } "item_bfury" { "ItemPurchasable" "1" }
        "item_javelin" { "ItemCost" "900" "IsObsolete" "1" }
    }"#;
    let texts = GameTexts::from_files(Names::default(), &[], prices, b"");
    assert_eq!((texts.item_cost("ITEM_TANGO"), texts.item_cost("item_circlet"), texts.item_cost("item_other")), (Some(90), Some(155), None));
    let one = |item: &str, copies: u32, matches: u64| Bought { item: item.to_string(), copies, minute: 0, matches, wins: matches / 2 };
    let mut build = read(&file()).unwrap().of(PA, Rank::Archon, Role::Carry).unwrap().clone();
    build.start = vec![one("item_tango", 1, 820), one("item_blood_grenade", 1, 710), one("item_branches", 3, 510), one("item_ward_observer", 2, 450), one("item_magic_stick", 1, 320), one("item_wind_lace", 1, 290), one("item_boots", 1, 160), one("item_circlet", 1, 150), one("item_other", 1, 150)];
    let start = build.starting(&texts);
    let said: Vec<(&str, u32)> = start.iter().map(|bought| (bought.item.as_str(), bought.copies)).collect();
    assert_eq!(said, [("item_tango", 1), ("item_blood_grenade", 1), ("item_branches", 3), ("item_ward_observer", 2), ("item_magic_stick", 1), ("item_other", 1)]);
    assert_eq!(Build::starting_cost(&start, &texts), 505);
    build.start = vec![one("item_boots", 1, 900), one("item_branches", 3, 800), one("item_tango", 1, 700)];
    let said: Vec<(String, u32)> = build.starting(&texts).into_iter().map(|bought| (bought.item, bought.copies)).collect();
    assert_eq!(said, [("item_boots".to_string(), 1), ("item_branches".to_string(), 1)]);
    build.start = vec![one("item_wind_lace", 1, 900), one("item_magic_stick", 1, 800), one("item_tango", 1, 700), one("item_branches", 2, 600)];
    assert_eq!(Build::starting_cost(&build.starting(&texts), &texts), 225 + 200 + 90 + 55);
    assert_eq!(build.starting(&GameTexts::default()), build.start);

    assert!(!texts.can_be_bought("ITEM_FAMANGO") && texts.can_be_bought("item_bfury") && texts.can_be_bought("item_tango"));
    assert!(!texts.can_be_bought("item_javelin"));
    build.start = vec![one("item_famango", 1, 900), one("item_tango", 1, 700)];
    assert_eq!(build.starting(&texts).len(), 1);
    build.items = vec![Bought { minute: 25, ..one("item_great_famango", 1, 300) }, Bought { minute: 16, ..one("item_bfury", 1, 800) }];
    assert_eq!(build.whole_items(&texts).iter().map(|item| item.item.as_str()).collect::<Vec<_>>(), ["item_bfury"]);
    assert_eq!(build.whole_items(&GameTexts::default()).len(), 2);
}

#[test]
fn a_build_has_a_core_and_other_items_that_go_by_the_enemy() {
    let texts = texts();
    let builds = read(&file()).unwrap();
    let build = builds.of(PA, Rank::Archon, Role::Carry).unwrap();
    assert_eq!(build.core(&texts).iter().map(|item| item.item.as_str()).collect::<Vec<_>>(), ["item_power_treads", "item_bfury"]);

    let said = |enemies: &[&str]| -> Vec<(String, f32, usize)> { builds.others(PA, build, &texts, enemies).iter().map(|other| (other.item.item.clone(), (other.share * 10.0).round() / 10.0, other.against.len())).collect() };
    assert_eq!(said(&[]), [("item_basher".to_string(), 30.0, 0), ("item_abyssal_blade".to_string(), 15.0, 0), ("item_monkey_king_bar".to_string(), 10.0, 0)]);
    assert_eq!(said(&["npc_dota_hero_windrunner", "npc_dota_hero_lina"]), [("item_basher".to_string(), 39.1, 1), ("item_monkey_king_bar".to_string(), 25.0, 1), ("item_abyssal_blade".to_string(), 15.0, 0)]);
    let both = builds.others(PA, build, &texts, &["npc_dota_hero_windrunner", "NPC_DOTA_HERO_AXE"]);
    assert_eq!((both[0].item.item.as_str(), both[0].share.round()), ("item_basher", 56.0));
    assert_eq!(both[0].against, [("NPC_DOTA_HERO_AXE".to_string(), 2.0), ("npc_dota_hero_windrunner".to_string(), 1.5)]);
    let mut sure = build.clone();
    sure.items[6].matches = 340;
    let nearly_all = HashMap::from([("item_monkey_king_bar".to_string(), 900.0)]);
    let lopsided = Builds { against: HashMap::from([("x".to_string(), nearly_all)]), ..read(&file()).unwrap() };
    assert_eq!(lopsided.others(PA, &sure, &texts, &["x"])[0].share, 99.0);
    assert_eq!(builds.all_against().count(), 3);
    assert_eq!(builds.bought_against("item_basher"), [("npc_dota_hero_axe", 2.0), ("npc_dota_hero_windrunner", 1.5)]);
    assert!(builds.bought_against("item_bfury").is_empty());
}

#[test]
fn a_build_has_what_most_pros_buy_in_the_role_in_its_core() {
    let texts = texts();
    let builds = read(&file()).unwrap();
    assert_eq!((builds.pro_source.as_str(), builds.pro_matches), ("OpenDota", 1227));
    let mid = builds.pro_build(PA, Role::Mid).unwrap();
    assert_eq!((mid.role, mid.players, mid.items.len()), (Role::Mid, 40, 5));
    assert_eq!(mid.items[0], ProItem { item: "item_bottle".to_string(), share: 95.0, minute: 2 });
    assert_eq!(builds.all_pro_builds().count(), 2);

    let build = builds.of(PA, Rank::Archon, Role::Mid).unwrap();
    let pros: Vec<&str> = builds.pro_core(PA, build, &texts).iter().map(|pro| pro.item.as_str()).collect();
    assert_eq!(pros, ["item_bottle", "item_power_treads"]);
    assert_eq!(build.core(&texts).iter().map(|item| item.item.as_str()).collect::<Vec<_>>(), ["item_basher"]);
    assert_eq!(build.whole_items(&texts).len(), 2);
    assert!(builds.others(PA, build, &texts, &[]).is_empty());

    let carry = builds.of(PA, Rank::Archon, Role::Carry).unwrap();
    assert_eq!(builds.pro_core(PA, carry, &texts).iter().map(|pro| (pro.item.as_str(), pro.share)).collect::<Vec<_>>(), [("item_bottle", 60.0)]);
    assert!(builds.pro_core("npc_dota_hero_axe", build, &texts).is_empty());
    assert_eq!(builds.pro_core(PA, build, &GameTexts::default()).len(), 3);
}

#[test]
fn the_order_of_skills_is_point_by_point_and_the_same_for_every_rank() {
    let builds = read(&file()).unwrap();
    let order = builds.order(PA, Role::Carry).unwrap();
    assert_eq!((order.matches, order.skills.len(), builds.sampled), (600, 5, 900));
    assert_eq!(order.skills[..2], ["phantom_assassin_stifling_dagger".to_string(), "phantom_assassin_phantom_strike".to_string()]);
    assert_eq!(order.skills[4], "special_bonus_unique_phantom_assassin_5");
    assert_eq!(builds.order("NPC_DOTA_HERO_PHANTOM_ASSASSIN", Role::Mid).map(|order| order.skills.len()), Some(2));
    assert!(builds.order(PA, Role::Offlane).is_none() && builds.order("npc_dota_hero_axe", Role::Carry).is_none());
    assert_eq!(builds.all_orders().count(), 2);
    assert_eq!((POINT_LEVELS[0], POINT_LEVELS[15], POINT_LEVELS[16], POINT_LEVELS[17], POINT_LEVELS[18]), (1, 16, 18, 20, 25));
}

#[test]
fn files_that_cannot_be_read_add_nothing() {
    assert!(neutral_tiers(b"").is_empty() && neutral_tiers(b"{{{").is_empty() && neutral_tiers(b"\"neutral_items\" { }").is_empty());
    let texts = GameTexts::from_files(Names::default(), &[b"\"DOTAHeroes\" { \"broken".to_vec(), Vec::new()], b"{{{", b"nonsense {");
    assert!(texts.talents(PA).is_empty());
    assert!(!texts.is_part_of_lower("item_pers", "item_bfury"));
    assert_eq!(texts.item_name("item_blink"), "Blink");
}

const NEUTRALS: &str = r##""neutral_items" { "madstone_limits" { "madstone_no_limit_time" "65:00" } "neutral_tiers" {
    "1" { "start_time" "0:00" "item_pools" { "pool_a" { "options" "1" "items" { "item_pogo_stick" "1" "item_chipped_vest" "1" } } }
        "enhancements" { "global" { "item_enhancement_quickened" "1" } "agility" { "item_enhancement_alert" "1" } "universal" { "item_enhancement_alert" "1" } } }
    "2" { "start_time" "15:00" "item_pools" { "pool_a" { "items" { "item_brick" "1" } } "pool_b" { "items" { "item_Defiant_Shell" "1" } } }
        "enhancements" { "global" { "item_enhancement_quickened" "2" } } }
} }"##;

fn with_neutrals() -> serde_json::Value {
    let mut file = file();
    file["neutrals"] = json!({
        "source": "OpenDota", "patch": "7.42", "matches": 40,
        "names": ["item_pogo_stick", "item_enhancement_alert", "item_old_trinket", "item_brick", "item_defiant_shell"],
        "heroes": { PA: [
            [0, 10, [[1, 10, 0, [[0, 7], [2, 2]], [[1, 9]]], [2, 8, 2, [[3, 4], [4, 2]], []], [3, 5, 0, [[0, 5]], []]]],
            [5, 13, [[1, 13, 0, [[0, 10]], [[1, 13]]]]],
        ] },
    });
    file
}

#[test]
fn the_neutral_items_pros_take_are_those_the_game_has_in_each_tier() {
    let tiers = neutral_tiers(NEUTRALS.as_bytes());
    assert_eq!(tiers.iter().map(|tier| (tier.tier, tier.minute)).collect::<Vec<_>>(), [(1, 0), (2, 15)]);
    assert_eq!(tiers[0].trinkets, ["item_chipped_vest", "item_pogo_stick"]);
    assert_eq!(tiers[0].enhancements, ["item_enhancement_alert", "item_enhancement_quickened"], "of every attribute, each once");
    assert_eq!(tiers[1].trinkets, ["item_brick", "item_defiant_shell"], "of every pool");

    let builds = read(&with_neutrals()).unwrap();
    assert_eq!((builds.neutral_source.as_str(), builds.neutral_patch.as_str(), builds.neutral_matches), ("OpenDota", "7.42", 40));
    assert_eq!(builds.neutral_build(PA, Role::Carry).map(|neutral| (neutral.role, neutral.players)), Some((Some(Role::Carry), 10)));
    assert_eq!(builds.neutral_build("NPC_DOTA_HERO_PHANTOM_ASSASSIN", Role::Mid).map(|neutral| (neutral.role, neutral.players)), Some((None, 13)));
    assert!(builds.neutral_build("npc_dota_hero_axe", Role::Carry).is_none());
    assert_eq!(builds.all_neutral_builds().count(), 2);

    let mut texts = texts();
    texts.neutral_tiers = tiers;
    let (neutral, shown) = builds.neutral_tiers(PA, Role::Carry, &texts).unwrap();
    assert_eq!(neutral.tiers.len(), 3);
    assert_eq!(
        shown,
        [
            NeutralTier { tier: 1, minute: 0, minute_from_pros: false, reached: 10, kept: 0, trinkets: vec![("item_pogo_stick", 70.0)], enhancements: vec![("item_enhancement_alert", 90.0)] },
            NeutralTier { tier: 2, minute: 15, minute_from_pros: false, reached: 8, kept: 2, trinkets: vec![("item_brick", 50.0), ("item_defiant_shell", 25.0)], enhancements: vec![] },
        ]
    );
    let mut timed = with_neutrals();
    timed["neutrals"]["minutes"] = json!([9, 18, 33, 53]);
    let timed_builds = read(&timed).unwrap();
    let (_, timed_shown) = timed_builds.neutral_tiers(PA, Role::Carry, &texts).unwrap();
    assert_eq!((timed_shown[0].minute, timed_shown[0].minute_from_pros), (9, true));
    assert_eq!((timed_shown[1].minute, timed_shown[1].minute_from_pros), (18, true));
    assert!(builds.neutral_tiers(PA, Role::Carry, &self::texts()).is_none());
    assert!(read(&file()).unwrap().neutral_build(PA, Role::Carry).is_none());
}

#[test]
fn neutral_items_that_are_not_what_this_version_reads_leave_the_rest_of_the_file_whole() {
    for broken in [json!("nonsense"), json!({ "names": [], "heroes": { PA: [[0, 10, [[1, 10, 0, [[0, 7]], []]]]] } }), json!({ "names": ["item_x"], "heroes": { PA: [[7, 10, []]] } })] {
        let mut file = with_neutrals();
        file["neutrals"] = broken;
        let builds = read(&file).unwrap();
        assert!(builds.neutral_build(PA, Role::Carry).is_none() && builds.neutral_matches == 0);
        assert!(builds.of(PA, Rank::Archon, Role::Carry).is_some());
    }
}

#[test]
fn an_item_whose_name_the_game_keeps_under_n_has_it() {
    let names = r##""lang" { "Tokens" { "dota_tooltip_ability_item_pogo_stick:n" "Tumbler's Toy" "DOTA_Tooltip_Ability_item_blink" "Blink Dagger" } }"##;
    let texts = GameTexts::from_files(Names::parse(names.as_bytes()), &[], b"", b"");
    assert_eq!((texts.item_name("item_pogo_stick"), texts.item_name("item_blink")), ("Tumbler's Toy".to_string(), "Blink Dagger".to_string()));
    assert!(texts.names("item_pogo_stick"));
}

#[test]
fn an_items_name_is_without_the_note_on_grammar_russian_ones_start_with() {
    let names = r##""lang" { "Tokens" { "DOTA_Tooltip_Ability_item_chipped_vest:n" "#|n|#Chipped Vest" } }"##;
    let texts = GameTexts::from_files(Names::parse(names.as_bytes()), &[], b"", b"");
    assert_eq!(texts.item_name("item_chipped_vest"), "Chipped Vest");
}

#[test]
fn a_talent_the_numbers_do_not_count_is_new_where_they_count_talents_the_hero_no_longer_has() {
    let own = |ids: &[&str]| ids.iter().map(|id| Talent { id: id.to_string(), text: String::new() }).collect::<Vec<_>>();
    let taken = |talent: &str, matches: u64| Taken { talent: talent.to_string(), matches, wins: matches / 2 };
    let mut build = read(&file()).unwrap().of(PA, Rank::Archon, Role::Carry).unwrap().clone();
    build.talents = vec![taken("special_bonus_a", 600), taken("special_bonus_old", 400), taken("special_bonus_none", 0)];
    let now = own(&["special_bonus_a", "special_bonus_new", "special_bonus_none"]);
    assert!(build.is_new_talent(&now, "special_bonus_new") && build.is_new_talent(&now, "SPECIAL_BONUS_NONE"));
    assert!(!build.is_new_talent(&now, "special_bonus_a"));
    let before = own(&["special_bonus_a", "special_bonus_old", "special_bonus_none", "special_bonus_new"]);
    assert!(!build.is_new_talent(&before, "special_bonus_new") && !build.is_new_talent(&before, "special_bonus_none"));
}

#[test]
fn parallel_hero_parsing_matches_sequential_order_and_single_pass_items_keeps_first_key() {
    let mut heroes: Vec<Vec<u8>> = (0..20)
        .map(|i| {
            format!(
                r#""DOTAHeroes" {{ "npc_dota_hero_test_{i}" {{ "Ability10" "special_bonus_hp_250" }} }}"#
            )
            .into_bytes()
        })
        .collect();
    heroes.push(br#""DOTAHeroes" { "npc_dota_hero_test_0" { "Ability10" "special_bonus_attack_damage_20" } }"#.to_vec());
    let dup_items = br#""DOTAAbilities" {
        "item_test" { "ItemCost" "100" "ItemCost" "999" "ItemPurchasable" "1" "ItemPurchasable" "0" }
        "item_recipe_test" { "ItemResult" "item_test" "ItemResult" "item_other" "ItemRequirements" { "01" "item_part" } }
    }"#;
    let texts = GameTexts::from_files(Names::parse(NAMES.as_bytes()), &heroes, dup_items, SKILLS.as_bytes());
    assert_eq!(texts.talents("npc_dota_hero_test_0")[0].id, "special_bonus_attack_damage_20");
    assert_eq!(texts.talents("npc_dota_hero_test_19")[0].text, "+250 Health");
    assert_eq!(texts.item_cost("ITEM_TEST"), Some(100));
    assert!(texts.can_be_bought("ITEM_TEST"));
    assert!(texts.is_part_of_lower("item_part", "item_test"));
    assert!(!texts.is_part_of_lower("item_part", "item_other"));
}

#[test]
fn reading_game_texts_from_an_archive_reads_many_hero_files_in_parallel() {
    use crate::vpk::{Archive, PackFile, build};

    let mut owned: Vec<(String, Vec<u8>)> = (0..12)
        .map(|i| {
            (
                format!("scripts/npc/heroes/npc_dota_hero_h{i:02}.txt"),
                format!(r#""DOTAHeroes" {{ "npc_dota_hero_h{i:02}" {{ "Ability10" "special_bonus_hp_250" }} }}"#).into_bytes(),
            )
        })
        .collect();
    owned.push(("resource/localization/abilities_english.txt".to_string(), NAMES.as_bytes().to_vec()));
    owned.push(("scripts/npc/items.txt".to_string(), ITEMS.as_bytes().to_vec()));
    owned.push(("scripts/npc/npc_abilities.txt".to_string(), SKILLS.as_bytes().to_vec()));
    owned.push(("scripts/npc/neutral_items.txt".to_string(), NEUTRALS.as_bytes().to_vec()));

    let pack: Vec<PackFile<'_>> = owned.iter().map(|(path, data)| PackFile { path: path.as_str(), data: data.as_slice() }).collect();
    let vpk = build(&pack).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pak01_dir.vpk");
    std::fs::write(&path, &vpk).unwrap();
    let archive = Archive::open(&path).unwrap();

    let texts = GameTexts::read(&archive);
    assert_eq!(texts.item_name("item_blink"), "Blink Dagger");
    assert_eq!(texts.neutral_tiers().len(), 2);
    assert!(texts.is_part_of_lower("item_pers", "item_bfury"));
    for i in 0..12 {
        let hero = format!("npc_dota_hero_h{i:02}");
        assert_eq!(texts.talents(&hero).len(), 1, "{hero}");
        assert_eq!(texts.talents(&hero)[0].text, "+250 Health");
    }
}

#[test]
fn others_with_guards_zero_share_with_overflowing_multipliers_and_starting_cost_saturates() {
    let mut build = read(&file()).unwrap().of(PA, Rank::Archon, Role::Carry).unwrap().clone();
    build.items = vec![
        Bought { item: "item_zero".to_string(), copies: 1, minute: 20, matches: 0, wins: 0 },
        Bought { item: "item_some".to_string(), copies: 1, minute: 20, matches: 100, wins: 50 },
    ];
    let mut against = HashMap::new();
    let enemies = ["enemy_1", "enemy_2", "enemy_3", "enemy_4", "enemy_5"];
    for enemy in enemies {
        against.insert(
            enemy.to_string(),
            HashMap::from([("item_zero".to_string(), 1.0e10_f32), ("item_some".to_string(), 1.0e10_f32)]),
        );
    }
    let builds = Builds { against, ..read(&file()).unwrap() };
    let non_core: Vec<&Bought> = build.items.iter().collect();
    let others = builds.others_with(&build, &non_core, &[], &enemies);
    let zero = others.iter().find(|o| o.item.item == "item_zero").unwrap();
    let some = others.iter().find(|o| o.item.item == "item_some").unwrap();
    assert_eq!(zero.share, 0.0, "0.0 usual share times +inf must stay 0.0, never NaN or 99.0");
    assert_eq!(some.share, MOST_SHARE, "positive share with overflowing multiplier caps cleanly at MOST_SHARE");

    let huge_items = format!(r#""DOTAAbilities" {{ "item_huge" {{ "ItemCost" "{}" }} }}"#, u32::MAX);
    let texts = GameTexts::from_files(Names::default(), &[], huge_items.as_bytes(), b"");
    let bought = [
        Bought { item: "item_huge".to_string(), copies: 3, minute: 0, matches: 1, wins: 1 },
        Bought { item: "item_huge".to_string(), copies: 2, minute: 0, matches: 1, wins: 1 },
    ];
    assert_eq!(Build::starting_cost(&bought, &texts), u32::MAX);
}

#[test]
fn order_or_fallback_returns_exact_role_or_most_sampled_role_in_rank() {
    let mut raw = file();
    raw["heroes"][PA].as_array_mut().unwrap().push(json!({
        "role": 3, "pair": 3, "matches": 500, "start": [], "items": [], "talents": []
    }));
    raw["orders"] = json!({
        PA: [
            [0, 50, [0, 1]],
            [3, 200, [1, 0]],
        ]
    });
    let builds = read(&raw).unwrap();

    let (exact, fb) = builds.order_or_fallback(PA, Rank::Archon, Role::Carry).unwrap();
    assert_eq!((exact.role, fb), (Role::Carry, None));

    let (archon_fb, fb_role) = builds.order_or_fallback(PA, Rank::Archon, Role::Mid).unwrap();
    assert_eq!((archon_fb.role, fb_role), (Role::Carry, Some(Role::Carry)));

    let (immortal_fb, fb_role) = builds.order_or_fallback(PA, Rank::Immortal, Role::Mid).unwrap();
    assert_eq!((immortal_fb.role, fb_role), (Role::SoftSupport, Some(Role::SoftSupport)));

    assert!(builds.order_or_fallback("npc_dota_hero_bex", Rank::Archon, Role::Carry).is_none());
}
