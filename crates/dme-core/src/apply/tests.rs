use super::*;
use crate::effects::tests::{PACKS, emblems};
use crate::items::tests::{SAMPLE, effects_sample, gems_sample};

fn patch<'a>(game: &ItemsGame<'a>, vanilla: &'a [u8], picks: &[Pick]) -> Result<Patched> {
    patch_for(game, vanilla, picks, &|_, _| true, &EffectsFor::Every)
}

fn patch_items_game(vanilla: &[u8], picks: &[Pick]) -> Result<Patched> {
    patch(&ItemsGame::parse(vanilla)?, vanilla, picks)
}

const AXE: &str = "npc_dota_hero_axe";
const TROLL: &str = "npc_dota_hero_troll_warlord";
const TIDE: &str = "npc_dota_hero_tidehunter";
const ES: &str = "npc_dota_hero_earthshaker";
const RUBICK: &str = "npc_dota_hero_rubick";

const VANGUARD_EFFECT: &str = "\"modifier\"\t\t\"particles/econ/items/axe/vanguard/weapon.vpcf\"\r\n\t\t\t\t}\r\n";

fn game() -> ItemsGame<'static> {
    ItemsGame::parse(SAMPLE.as_bytes()).unwrap()
}

fn vanguard() -> Vec<Pick> {
    set_picks(&game(), AXE, "armor_of_the_vanguard", 0).unwrap().picks
}

fn patched(picks: &[Pick]) -> Patched {
    patch_items_game(SAMPLE.as_bytes(), picks).unwrap()
}

fn text_of<'a>(bytes: &'a [u8], game: &ItemsGame<'a>, id: &str) -> &'a str {
    let block = game.item(id).unwrap().block;
    std::str::from_utf8(&bytes[block.start()..block.end()]).unwrap()
}

#[test]
fn no_key_is_on_both_lists() {
    for key in LOOKS {
        assert!(!NOT_COPIED.contains(key), "{key} is both a look and not copied");
    }
}

#[test]
fn supplementary_visuals_share_existing_defaults_and_validate_their_owners() {
    let src = br#""items_game" {
        "player_loadout_slots" { "0" "courier" "1" "courier_effect" "2" "tormentor" "3" "roshan" }
        "prefabs" { "roshan" { "item_slot" "roshan" } }
        "items" {
            "1" { "name" "Axe" "prefab" "default_item" "item_slot" "weapon" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            "2" { "name" "Dance" "prefab" "taunt" "item_slot" "taunt" "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" { "asset_modifier" { "type" "activity" "asset" "ACT_DOTA_TAUNT" "modifier" "dance" } } }
            "3" { "name" "Default Courier" "baseitem" "1" "item_slot" "courier" }
            "4" { "name" "Ghost" "item_slot" "courier_effect" "visuals" {
                "asset_modifier" { "type" "diretide_effect" "asset" "courier_particles" "modifier" "particles/ghost.vpcf" } } }
            "5" { "name" "Roshan" "prefab" "roshan" "baseitem" "1" "item_slot" "weapon" }
            "6" { "name" "Eye" "item_slot" "tormentor" "visuals" {
                "asset_modifier" { "type" "entity_clientside_model" "asset" "npc_dota_miniboss" "modifier" "models/eye.vmdl" } } }
            "7" { "name" "Donkey" "item_slot" "courier" "visuals" {
                "asset_modifier" { "type" "courier" "modifier" "models/donkey.vmdl" } } }
        }
    }"#;
    let dance = Pick::hero(AXE, "taunt", "2");
    let ghost = Pick::world("courier_effect", "4");
    let picks = [dance.clone(), ghost.clone(), Pick::world("tormentor", "6"), Pick::world("courier", "7")];
    let result = patch_items_game(src, &picks).unwrap();
    assert_eq!(result.changes.len(), picks.len());
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert!(text_of(&result.bytes, &after, "1").contains("ACT_DOTA_TAUNT"));
    assert!(text_of(&result.bytes, &after, "5").contains("npc_dota_miniboss"));
    let courier = text_of(&result.bytes, &after, "3");
    assert!(courier.contains("models/donkey.vmdl") && courier.contains("particle_create") && courier.contains("particles/ghost.vpcf"));
    assert!(patch_items_game(src, &[dance.clone(), dance]).is_err());
    assert!(patch_items_game(src, &[ghost.styled(1)]).is_err());
    assert!(patch_items_game(src, &[Pick::world("tormentor", "4")]).is_err());
}

#[test]
fn picks_that_ride_on_one_default_item_are_each_said_to_name_their_own_files() {
    let src = br#""items_game" {
        "player_loadout_slots" { "0" "courier" "1" "courier_effect" "2" "tormentor" "3" "ancient" "4" "roshan" }
        "prefabs" { "roshan" { "item_slot" "roshan" } }
        "items" {
            "1" { "name" "Axe" "prefab" "default_item" "item_slot" "weapon" "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" { "asset_modifier" { "type" "particle_create" "modifier" "particles/axe_own.vpcf" } } }
            "2" { "name" "Dance" "prefab" "taunt" "item_slot" "taunt" "used_by_heroes" { "npc_dota_hero_axe" "1" }
                "visuals" { "asset_modifier" { "type" "activity" "asset" "ACT_DOTA_TAUNT" "modifier" "dance" } } }
            "3" { "name" "Default Courier" "baseitem" "1" "item_slot" "courier" }
            "4" { "name" "Ghost" "item_slot" "courier_effect" "visuals" {
                "asset_modifier" { "type" "diretide_effect" "asset" "courier_particles" "modifier" "particles/ghost.vpcf" } } }
            "5" { "name" "Roshan" "prefab" "roshan" "baseitem" "1" "item_slot" "weapon"
                "visuals" { "asset_modifier" { "type" "particle_create" "modifier" "particles/roshan_own.vpcf" } } }
            "6" { "name" "Eye" "item_slot" "tormentor" "visuals" {
                "asset_modifier" { "type" "particle_create" "modifier" "particles/eye.vpcf" } } }
            "7" { "name" "Tree" "item_slot" "ancient" "visuals" {
                "asset_modifier" { "type" "particle_create" "modifier" "particles/tree.vpcf" } } }
            "8" { "name" "Bird" "item_slot" "courier" "visuals" {
                "asset_modifier" { "type" "particle_create" "modifier" "particles/bird.vpcf" } } }
        }
    }"#;
    let before = ItemsGame::parse(src).unwrap();
    let picks = [
        Pick::hero(AXE, "taunt", "2"),
        Pick::world("courier_effect", "4"),
        Pick::world("tormentor", "6"),
        Pick::world("ancient", "7"),
        Pick::world("courier", "8"),
    ];
    let mut prepared = prepare_for(&before, src, &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
    let files: Vec<(&str, &str, Vec<&str>)> =
        prepared.changes.iter().map(|c| (c.item_id.as_str(), c.default_id.as_str(), c.files.iter().map(String::as_str).collect())).collect();
    assert_eq!(
        files,
        [
            ("2", "1", vec![]),
            ("4", "3", vec!["particles/ghost.vpcf"]),
            ("6", "5", vec!["particles/eye.vpcf"]),
            ("7", "5", vec!["particles/tree.vpcf"]),
            ("8", "3", vec!["particles/bird.vpcf", "particles/ghost.vpcf"]),
        ]
    );
}

#[test]
fn a_set_becomes_one_pick_per_piece_with_a_slot() {
    let set = set_picks(&game(), AXE, "armor_of_the_vanguard", 0).unwrap();
    assert_eq!(
        set.picks,
        [Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "head", "8910"), Pick::hero(AXE, "misc", "8907")]
    );
    assert_eq!(set.skipped.len(), 1);
    assert_eq!(set.skipped[0].item_name, "Cape of the Vanguard");
    assert!(set.skipped[0].reason.contains("back"));
}

#[test]
fn a_set_style_goes_only_to_the_pieces_that_have_it() {
    let set = set_picks(&game(), AXE, "crested_set", 1).unwrap();
    assert_eq!(set.picks, [Pick::hero(AXE, "head", "9500").styled(1), Pick::hero(AXE, "weapon", "9040")]);
}

#[test]
fn wrong_sets_are_refused() {
    let game = game();
    let try_set = |hero: &str, set: &str| set_picks(&game, hero, set, 0);
    assert!(matches!(try_set("npc_dota_hero_nobody", "armor_of_the_vanguard"), Err(Error::NotFound(_))));
    assert!(matches!(try_set(AXE, "no_such_set"), Err(Error::NotFound(_))));
    assert!(matches!(try_set("npc_dota_hero_bane", "armor_of_the_vanguard"), Err(Error::NotFound(_))));
    assert!(matches!(try_set(AXE, "broken_set"), Err(Error::NotFound(_))));
}

#[test]
fn reports_what_changed() {
    let result = patched(&vanguard());
    let summary: Vec<(&str, &str, &str)> = result
        .changes
        .iter()
        .map(|c| (c.slot.as_str(), c.default_id.as_str(), c.item_id.as_str()))
        .collect();
    assert_eq!(summary, [("weapon", "2", "9040"), ("head", "4", "8910"), ("misc", "8653", "8907")]);
    assert_eq!(result.changes[0].hero.as_deref(), Some(AXE));
    assert_eq!(result.changes[0].model.as_deref(), Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));
    assert_eq!(
        result.changes[0].files,
        ["models/items/axe/vanguard_weapon/vanguard_weapon.vmdl", "particles/econ/items/axe/vanguard/weapon.vpcf"]
    );
}

#[test]
fn default_item_keeps_its_identity_and_takes_the_looks() {
    let result = patched(&vanguard());
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let weapon = game.item("2").unwrap();
    assert_eq!(weapon.name, Some("Axe's Axe"));
    assert!(weapon.is_default());
    assert_eq!(weapon.heroes, [AXE]);
    assert_eq!(weapon.model, Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));
    assert_eq!(weapon.block.str("image_inventory").unwrap(), b"econ/items/axe/vanguard_weapon");
    assert_eq!(weapon.block.str("item_name").unwrap(), b"#DOTA_Item_Axe_of_the_Vanguard");
    let fov = weapon.block.block("portraits").unwrap().block("icon").unwrap().str("PortraitFOV").unwrap();
    assert_eq!(fov, b"50", "portrait settings come from the picked item");
    let effect = weapon.block.block("visuals").unwrap().block("asset_modifier0").unwrap();
    assert_eq!(effect.str("type").unwrap(), b"particle_create");
    for not_copied in ["creation_date", "item_rarity"] {
        assert!(weapon.block.get(not_copied).is_none(), "{not_copied} must not be copied");
    }
    let mut keys: Vec<Vec<u8>> = weapon.block.pairs().map(|p| p.key.to_ascii_lowercase()).collect();
    let count = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), count);
}

#[test]
fn looks_the_picked_item_lacks_are_removed_from_the_default() {
    let result = patched(&vanguard());
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let head = game.item("4").unwrap();
    assert_eq!(head.own_slot, Some("head"), "the default's own slot text is kept");
    assert_eq!(head.model, Some("models/items/axe/vanguard_head/vanguard_head.vmdl"));
    let head_vis = head.block.block("visuals").unwrap();
    assert_eq!(head_vis.pairs().count(), 1);
    assert_eq!(head_vis.str("skip_model_combine"), Some(b"1".as_slice()));
    assert!(head.block.get("price_info").is_none());

    let misc = game.item("8653").unwrap();
    assert_eq!(misc.model, Some("models/items/axe/vanguard_misc/vanguard_misc.vmdl"));
}

#[test]
fn everything_else_is_copied_byte_for_byte() {
    let result = patched(&vanguard());
    let before = game();
    let after = ItemsGame::parse(&result.bytes).unwrap();
    for id in ["30", "9040", "8910", "8907", "8999", "21096", "595", "10003"] {
        assert_eq!(text_of(&result.bytes, &after, id), text_of(SAMPLE.as_bytes(), &before, id), "item {id}");
    }

    let without = |bytes: &[u8], game: &ItemsGame| {
        let mut ranges: Vec<_> = ["2", "4", "8653"].iter().map(|id| game.item(id).unwrap().block).collect();
        ranges.sort_by_key(|b| b.start());
        let mut out = Vec::new();
        let mut at = 0;
        for block in ranges {
            out.extend_from_slice(&bytes[at..block.start()]);
            at = block.end();
        }
        out.extend_from_slice(&bytes[at..]);
        out
    };
    assert_eq!(without(&result.bytes, &after), without(SAMPLE.as_bytes(), &before));
}

#[test]
fn rewritten_block_is_laid_out_like_the_rest_of_the_file() {
    let result = patched(&vanguard());
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let misc = text_of(&result.bytes, &game, "8653");
    assert_eq!(
        misc,
        concat!(
            "\r\n\t\t\t\"name\"\t\t\"Axe's Miscellaneous\"\r\n\t\t\t\"prefab\"\t\t\"default_item\"\r\n\t\t\t\"item_slot\"\t\t\"misc\"",
            "\r\n\t\t\t\"used_by_heroes\"\r\n\t\t\t{\r\n\t\t\t\t\"npc_dota_hero_axe\"\t\t\"1\"\r\n\t\t\t}",
            "\r\n\t\t\t\"model_player\"\t\t\"models/items/axe/vanguard_misc/vanguard_misc.vmdl\"",
            "\r\n\t\t\t\"visuals\"\r\n\t\t\t{\r\n\t\t\t\t\"skip_model_combine\"\t\t\"1\"\r\n\t\t\t}\r\n\t\t",
        )
    );
    assert!(!String::from_utf8_lossy(&result.bytes).replace("\r\n", "").contains('\n'), "line breaks stay CRLF");
}

#[test]
fn pieces_of_different_sets_can_be_mixed_slot_by_slot() {
    let picks = [Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "head", "9500")];
    let result = patched(&picks);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("2").unwrap().model, Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));
    assert_eq!(game.item("4").unwrap().model, Some("models/items/axe/crested/crested.vmdl"));
    assert_eq!(game.item("8653").unwrap().model, None, "slots that were not picked stay as they were");
}

#[test]
fn the_default_style_is_baked_to_strip_unpicked_styles() {
    let result = patched(&[Pick::hero(AXE, "head", "9500")]);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let head = game.item("4").unwrap();
    assert!(head.styles().is_empty(), "style definitions are stripped once style 0 is baked");
    let visuals = head.block.block("visuals").unwrap();
    assert_eq!(visuals.str("skip_model_combine"), Some(b"1".as_slice()));
    assert_eq!(visuals.str("skin"), Some(b"0".as_slice()));
    assert!(visuals.block("asset_modifier0").is_some(), "style 0 effects stay");
    assert!(visuals.block("asset_modifier0").unwrap().get("style").is_none(), "style 0 marker is removed");
    assert!(visuals.block("asset_modifier1").is_none(), "style 1 effects are stripped");
    assert!(visuals.block("asset_modifier2").is_some(), "unstyled effects stay");
}

#[test]
fn another_style_is_worked_into_the_item() {
    let result = patched(&[Pick::hero(AXE, "head", "9500").styled(1)]);
    assert_eq!(result.changes[0].style, 1);
    assert_eq!(result.changes[0].model.as_deref(), Some("models/items/axe/crested/crested_gold.vmdl"));

    let game = ItemsGame::parse(&result.bytes).unwrap();
    let head = game.item("4").unwrap();
    assert_eq!(head.model, Some("models/items/axe/crested/crested_gold.vmdl"), "the style's model");
    assert_eq!(head.block.str("image_inventory").unwrap(), b"econ/items/axe/crested_gold", "the style's icon");
    assert!(head.styles().is_empty(), "a default item offers no styles");

    let visuals = head.block.block("visuals").unwrap();
    assert!(visuals.get("styles").is_none());
    assert_eq!(visuals.str("skin").unwrap(), b"1", "the style's skin replaces the item's");
    assert!(visuals.get("asset_modifier0").is_none(), "effects of other styles are gone");
    let gold = visuals.block("asset_modifier1").unwrap();
    assert_eq!(gold.str("modifier").unwrap(), b"particles/gold.vpcf");
    assert!(gold.get("style").is_none(), "the chosen style's effects now always apply");
    assert!(visuals.block("asset_modifier2").unwrap().get("style").is_none(), "effects for every style stay");
    assert!(visuals.get("alternate_icons").is_some());

    assert_eq!(
        text_of(&result.bytes, &game, "4"),
        concat!(
            "\r\n\t\t\t\"name\"\t\t\"Axe's Hair\"\r\n\t\t\t\"prefab\"\t\t\"default_item\"\r\n\t\t\t\"item_slot\"\t\t\"head\"",
            "\r\n\t\t\t\"used_by_heroes\"\r\n\t\t\t{\r\n\t\t\t\t\"npc_dota_hero_axe\"\t\t\"1\"\r\n\t\t\t}",
            "\r\n\t\t\t\"image_inventory\"\t\t\"econ/items/axe/crested_gold\"",
            "\r\n\t\t\t\"model_player\"\t\t\"models/items/axe/crested/crested_gold.vmdl\"",
            "\r\n\t\t\t\"visuals\"\r\n\t\t\t{",
            "\r\n\t\t\t\t\"skip_model_combine\"\t\t\"1\"",
            "\r\n\t\t\t\t\"skin\"\t\t\"1\"",
            "\r\n\t\t\t\t\"alternate_icons\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"1\"\r\n\t\t\t\t\t{\r\n\t\t\t\t\t\t\"icon_path\"\t\t\"econ/items/axe/crested_gold\"\r\n\t\t\t\t\t}\r\n\t\t\t\t}",
            "\r\n\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"particle_create\"\r\n\t\t\t\t\t\"modifier\"\t\t\"particles/gold.vpcf\"\r\n\t\t\t\t}",
            "\r\n\t\t\t\t\"asset_modifier2\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"activity\"\r\n\t\t\t\t\t\"modifier\"\t\t\"crested\"\r\n\t\t\t\t}",
            "\r\n\t\t\t}\r\n\t\t",
        )
    );
}

#[test]
fn a_style_the_item_does_not_have_is_refused() {
    let run = |pick: Pick| patch_items_game(SAMPLE.as_bytes(), &[pick]);
    assert!(matches!(run(Pick::hero(AXE, "head", "9500").styled(2)), Err(Error::NotFound(_))));
    assert!(matches!(run(Pick::hero(AXE, "weapon", "9040").styled(1)), Err(Error::NotFound(_))));
}

#[test]
fn world_slots_work_like_hero_slots() {
    let picks = [Pick::world("courier", "10003"), Pick::world("cursor_pack", "203"), Pick::world("weather", "556")];
    let result = patched(&picks);
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let courier = game.item("595").unwrap();
    assert_eq!(courier.name, Some("Default Courier"));
    assert_eq!(courier.prefab, Some("courier"));
    assert!(game.is_base(courier), "it is still the game's default courier");
    assert_eq!(game.default_item(None, "courier").unwrap().id, "595");
    let model = courier.block.block("visuals").unwrap().block("asset_modifier0").unwrap().str("modifier").unwrap();
    assert_eq!(model, b"models/courier/drodo/drodo.vmdl");
    assert_eq!(courier.block.str("particle_folder").unwrap(), b"particles/econ/courier/courier_drodo");
    assert!(courier.block.get("item_rarity").is_none());
    assert_eq!(
        result.changes[0].files,
        ["models/courier/drodo/drodo.vmdl", "particles/econ/courier/courier_drodo/ambient.vpcf"]
    );
    assert_eq!(result.changes[0].hero, None);
    assert_eq!(result.changes[0].model, None);

    let weather = game.item("555").unwrap();
    assert_eq!(weather.prefab, Some("weather"));
    assert!(weather.block.get("visuals").is_some());
}

#[test]
fn a_picked_courier_goes_where_the_games_own_are_on_the_ground_and_in_flight() {
    let ground = "\"modifier\"\t\t\"models/courier/drodo/drodo.vmdl\"\r\n\t\t\t\t\t\"asset\"\t\t\"radiant\"\r\n\t\t\t\t}\r\n";
    let others = [("courier", "dire", "drodo_dire"), ("courier_flying", "radiant", "drodo_fly"), ("courier_flying", "dire", "drodo_fly_dire")]
        .map(|(kind, side, model)| format!("\"asset_modifier\" {{ \"type\" \"{kind}\" \"asset\" \"{side}\" \"modifier\" \"models/courier/drodo/{model}.vmdl\" }}\r\n"));
    let text = SAMPLE.replacen(ground, &format!("{ground}{}", others.concat()), 1);
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::world("courier", "10003")], &|_, _| true, &EffectsFor::Every).unwrap();
    let bodies = prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
    assert_eq!(
        bodies,
        [
            placed_pair("models/props_gameplay/donkey.vmdl", "models/courier/drodo/drodo.vmdl"),
            placed_pair("models/props_gameplay/donkey_dire.vmdl", "models/courier/drodo/drodo_dire.vmdl"),
            placed_pair("models/props_gameplay/donkey_wings.vmdl", "models/courier/drodo/drodo_fly.vmdl"),
            placed_pair("models/props_gameplay/donkey_dire_wings.vmdl", "models/courier/drodo/drodo_fly_dire.vmdl"),
        ]
    );
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    assert_eq!(
        blocks(&ItemsGame::parse(&patched.bytes).unwrap(), "595"),
        [
            "courier radiant -> models/props_gameplay/donkey.vmdl",
            "courier dire -> models/props_gameplay/donkey_dire.vmdl",
            "courier_flying radiant -> models/props_gameplay/donkey_wings.vmdl",
            "courier_flying dire -> models/props_gameplay/donkey_dire_wings.vmdl",
            "create particles/econ/courier/courier_drodo/ambient.vpcf",
        ]
    );
}

#[test]
fn a_default_that_names_another_slot_is_made_to_name_its_own() {
    let result = patched(&[Pick::world("Cursor_Pack", "203")]);
    assert_eq!(result.changes[0].slot, "cursor_pack");
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("202").unwrap().own_slot, Some("cursor_pack"));
    assert_eq!(game.default_item(None, "cursor_pack").unwrap().id, "202");
    assert_eq!(
        text_of(&result.bytes, &game, "202"),
        concat!(
            "\r\n\t\t\t\"name\"\t\t\"Default Cursor Pack\"\r\n\t\t\t\"prefab\"\t\t\"cursor_pack\"\r\n\t\t\t\"baseitem\"\t\t\"1\"",
            "\r\n\t\t\t\"item_slot\"\t\t\"cursor_pack\"",
            "\r\n\t\t\t\"visuals\"\r\n\t\t\t{\r\n\t\t\t\t\"skip_model_combine\"\t\t\"1\"\r\n\t\t\t\t\"asset_modifier0\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"cursor_pack\"\r\n\t\t\t\t\t\"modifier\"\t\t\"blue\"\r\n\t\t\t\t}\r\n\t\t\t}\r\n\t\t",
        )
    );
}

#[test]
fn a_default_that_names_the_right_slot_or_none_is_left_as_written() {
    let result = patched(&[Pick::hero(AXE, "HEAD", "8910"), Pick::world("Courier", "10003")]);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("4").unwrap().own_slot, Some("head"));
    assert_eq!(game.item("595").unwrap().own_slot, None, "the prefab supplies the slot; none is added");
    let slots: Vec<&str> = result.changes.iter().map(|change| change.slot.as_str()).collect();
    assert_eq!(slots, ["head", "courier"]);
}

#[test]
fn unix_line_breaks_stay_unix() {
    let unix = SAMPLE.replace("\r\n", "\n");
    let picks = [Pick::hero(AXE, "head", "9500").styled(1), Pick::world("courier", "10003")];
    let result = patch_items_game(unix.as_bytes(), &picks).unwrap();
    assert!(!result.bytes.contains(&b'\r'));
    assert_eq!(result.changes.len(), 2);
}

#[test]
fn no_picks_means_no_changes() {
    let result = patched(&[]);
    assert_eq!(result.bytes, SAMPLE.as_bytes());
    assert!(result.changes.is_empty());
}

#[test]
fn wrong_picks_are_refused() {
    let run = |picks: &[Pick]| patch_items_game(SAMPLE.as_bytes(), picks);
    let not_found = |pick: Pick| matches!(run(&[pick]), Err(Error::NotFound(_)));
    assert!(not_found(Pick::hero("npc_dota_hero_nobody", "weapon", "9040")), "no such hero");
    assert!(not_found(Pick::hero(AXE, "back", "8999")), "the hero has no default in that slot");
    assert!(not_found(Pick::hero(AXE, "weapon", "1")), "no such item");
    assert!(not_found(Pick::hero(AXE, "weapon", "8910")), "the item goes in another slot");
    assert!(not_found(Pick::hero("npc_dota_hero_bane", "head", "8910")), "the item is another hero's");
    assert!(not_found(Pick::hero(AXE, "head", "4")), "a default item is not something to pick");
    assert!(not_found(Pick::world("courier", "9040")), "a hero's item in a world slot");
    assert!(not_found(Pick::world("courier", "700")), "another base item is not something to pick");
    assert!(not_found(Pick::world("terrain", "12000")), "a world slot without a default item");
    assert!(not_found(Pick::world("no_such_slot", "10003")));
    assert!(matches!(
        run(&[Pick::hero(AXE, "weapon", "9040"), Pick::hero("NPC_DOTA_HERO_AXE", "Weapon", "9040")]),
        Err(Error::Refused(_))
    ));
}

#[test]
fn a_default_item_that_heroes_share_takes_one_pick() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Everybody's Pet" "prefab" "default_item" "item_slot" "summon" "used_by_heroes" { "npc_dota_hero_axe" "1" "npc_dota_hero_sven" "1" } }
    "11" { "name" "Axe's Dog" "prefab" "wearable" "item_slot" "summon" "model_player" "models/dog.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "12" { "name" "Sven's Cat" "prefab" "wearable" "item_slot" "summon" "model_player" "models/cat.vmdl" "used_by_heroes" { "npc_dota_hero_sven" "1" } }
}
}
"##;
    let (dog, cat) = (Pick::hero(AXE, "summon", "11"), Pick::hero(SVEN, "summon", "12"));
    let one = patch_items_game(text.as_bytes(), std::slice::from_ref(&dog)).unwrap();
    let game = ItemsGame::parse(&one.bytes).unwrap();
    assert_eq!(game.item("1").unwrap().model, Some("models/dog.vmdl"));
    assert_eq!(game.default_item(Some(SVEN), "summon").unwrap().id, "1");
    let Err(Error::Refused(why)) = patch_items_game(text.as_bytes(), &[dog, cat]) else { panic!("two picks for one default item") };
    assert_eq!(why, "sven's summon slot and axe's have one default item between them, so only one of the two can have a pick");
}

#[test]
fn an_item_that_switches_styles_by_itself_is_copied_with_its_rules() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "10"
    {
        "name" "Rubick's Cape"
        "prefab" "default_item"
        "item_slot" "back"
        "model_player" "models/heroes/rubick/cape.vmdl"
        "used_by_heroes" { "npc_dota_hero_rubick" "1" }
    }
    "20"
    {
        "name" "The Cypher"
        "prefab" "wearable"
        "item_slot" "back"
        "model_player" "models/items/rubick/cypher.vmdl"
        "used_by_heroes" { "npc_dota_hero_rubick" "1" }
        "visuals"
        {
            "styles"
            {
                "0" { "auto_style_rule" "stolen < 11" }
                "1" { "auto_style_rule" "stolen == 11" "skin" "1" }
            }
            "asset_modifier" { "type" "particle_create" "modifier" "particles/cypher.vpcf" "style" "1" }
        }
    }
}
"item_sets"
{
    "cypher" { "items" { "The Cypher" "1" } }
}
}
"##;
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let cypher = game.item("20").unwrap();
    assert!(cypher.switches_styles_itself());
    assert_eq!(cypher.styles().len(), 2);
    assert!(cypher.styles_to_choose().is_empty(), "none of them is for a player to choose");
    assert!(!game.item("10").unwrap().switches_styles_itself());

    let plain = patch_items_game(text.as_bytes(), &[Pick::hero(RUBICK, "back", "20")]).unwrap();
    let styled = patch_items_game(text.as_bytes(), &[Pick::hero(RUBICK, "back", "20").styled(1)]).unwrap();
    assert_eq!(styled.bytes, plain.bytes);
    assert_eq!(styled.changes[0].style, 0);
    let after = ItemsGame::parse(&plain.bytes).unwrap();
    let cape = after.item("10").unwrap();
    assert_eq!(cape.model, Some("models/items/rubick/cypher.vmdl"));
    assert!(cape.switches_styles_itself(), "the game goes on switching them");
    assert_eq!(cape.styles().len(), 2);
    let marked = cape.block.block("visuals").unwrap().block("asset_modifier").unwrap();
    assert_eq!(marked.str("style"), Some(b"1".as_slice()));

    let set = set_picks(&game, RUBICK, "cypher", 1).unwrap();
    assert_eq!(set.picks, [Pick::hero(RUBICK, "back", "20")]);
}

const JUGG: &str = "npc_dota_hero_juggernaut";

fn modifiers(game: &ItemsGame<'_>, id: &str) -> Vec<String> {
    let visuals = game.item(id).unwrap().block.block("visuals");
    let named = |pair: Pair<'_>| pair.value.as_block()?.str("modifier").map(|text| String::from_utf8_lossy(text).into_owned());
    visuals.into_iter().flat_map(|visuals| visuals.pairs()).filter_map(named).collect()
}

#[test]
fn ability_effects_ride_on_the_default_item_of_the_slot_their_item_is_worn_in() {
    let text = effects_sample();
    let result = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_1", "200")]).unwrap();
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let sword = game.item("100").unwrap();
    assert_eq!(sword.name, Some("Juggernaut's Sword"));
    assert_eq!(sword.model, Some("models/heroes/juggernaut/sword.vmdl"));
    assert_eq!(game.default_item(Some(JUGG), "weapon").unwrap().id, "100");
    for not_taken in ["image_inventory", "item_rarity", "static_attributes"] {
        assert!(sword.block.get(not_taken).is_none(), "{not_taken} is not a part of the effects");
    }
    assert_eq!(modifiers(&game, "100"), ["particles/edge/fury.vpcf", "juggernaut/edge/blade_fury"]);
    assert_eq!(
        text_of(&result.bytes, &game, "100"),
        concat!(
            "\r\n\t\t\t\"name\"\t\t\"Juggernaut's Sword\"\r\n\t\t\t\"prefab\"\t\t\"default_item\"",
            "\r\n\t\t\t\"model_player\"\t\t\"models/heroes/juggernaut/sword.vmdl\"",
            "\r\n\t\t\t\"used_by_heroes\"\r\n\t\t\t{\r\n\t\t\t\t\"npc_dota_hero_juggernaut\"\t\t\"1\"\r\n\t\t\t}",
            "\r\n\t\t\t\"visuals\"\r\n\t\t\t{",
            "\r\n\t\t\t\t\"asset_modifier\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"particle\"\r\n\t\t\t\t\t\"asset\"\t\t\"particles/juggernaut/fury.vpcf\"",
            "\r\n\t\t\t\t\t\"modifier\"\t\t\"particles/edge/fury.vpcf\"\r\n\t\t\t\t\t\"style\"\t\t\"0\"",
            "\r\n\t\t\t\t\t\"apply_when_equipped_in_ability_effects_slot\"\t\t\"1\"\r\n\t\t\t\t}",
            "\r\n\t\t\t\t\"asset_modifier\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"ability_icon\"\r\n\t\t\t\t\t\"asset\"\t\t\"juggernaut_blade_fury\"",
            "\r\n\t\t\t\t\t\"modifier\"\t\t\"juggernaut/edge/blade_fury\"",
            "\r\n\t\t\t\t\t\"apply_when_equipped_in_ability_effects_slot\"\t\t\"1\"\r\n\t\t\t\t}",
            "\r\n\t\t\t}\r\n\t\t",
        )
    );

    assert_eq!(
        result.changes,
        [Change {
            hero: Some(JUGG.to_string()),
            slot: "ability_effects_1".to_string(),
            default_id: "100".to_string(),
            item_id: "200".to_string(),
            item_name: "Edge of the Lost".to_string(),
            style: 0,
            model: None,
            files: vec!["particles/edge/fury.vpcf".to_string(), "particles/juggernaut/fury.vpcf".to_string()],
        }]
    );

    for id in ["101", "102", "790", "200", "201", "300"] {
        assert_eq!(text_of(&result.bytes, &game, id), text_of(text.as_bytes(), &before, id), "item {id}");
    }
    assert_eq!(result.bytes.len(), text.len() + text_of(&result.bytes, &game, "100").len() - text_of(text.as_bytes(), &before, "100").len());
}

#[test]
fn ability_effects_take_the_place_of_what_the_item_worn_has_for_the_ability() {
    let text = effects_sample();
    let picks = [Pick::hero(JUGG, "weapon", "203"), Pick::hero(JUGG, "ability_effects_1", "200")];
    let result = patch_items_game(text.as_bytes(), &picks).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let sword = game.item("100").unwrap();
    assert_eq!(sword.model, Some("models/items/juggernaut/plain.vmdl"), "the look of the one");
    assert_eq!(modifiers(&game, "100"), ["particles/plain/ambient.vpcf", "particles/edge/fury.vpcf", "juggernaut/edge/blade_fury"]);

    let summary: Vec<(&str, &str, &str, Option<&str>)> =
        result.changes.iter().map(|c| (c.slot.as_str(), c.default_id.as_str(), c.item_id.as_str(), c.model.as_deref())).collect();
    assert_eq!(
        summary,
        [("weapon", "100", "203", Some("models/items/juggernaut/plain.vmdl")), ("ability_effects_1", "100", "200", None)],
        "one change for each pick, in the order of the picks"
    );
    assert!(result.changes[0].files.contains(&"particles/edge/fury.vpcf".to_string()), "every file the item names now");

    let turned = patch_items_game(text.as_bytes(), &[picks[1].clone(), picks[0].clone()]).unwrap();
    assert_eq!(turned.bytes, result.bytes);
    assert_eq!(turned.changes[0].slot, "ability_effects_1");

    let worn = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "weapon", "200")]).unwrap();
    let worn = ItemsGame::parse(&worn.bytes).unwrap();
    assert_eq!(modifiers(&worn, "100"), ["particles/edge/ambient.vpcf", "particles/edge/fury.vpcf", "juggernaut/edge/blade_fury"]);
}

#[test]
fn effects_for_several_abilities_can_ride_on_one_item() {
    let text = effects_sample();
    let run = |picks: &[Pick]| {
        let result = patch_items_game(text.as_bytes(), picks).unwrap();
        let files = result.changes.last().unwrap().files.clone();
        (modifiers(&ItemsGame::parse(&result.bytes).unwrap(), "100"), modifiers(&ItemsGame::parse(&result.bytes).unwrap(), "101"), files)
    };
    let fury = Pick::hero(JUGG, "ability_effects_1", "200");
    let slash = Pick::hero(JUGG, "ability_effects_4", "201");

    let (sword, mask, _) = run(&[slash.clone(), fury.clone()]);
    assert_eq!(sword, ["particles/edge/fury.vpcf", "juggernaut/edge/blade_fury", "particles/serra/slash.vpcf", "Hero_Juggernaut.Slash.Serra"]);
    assert!(mask.is_empty());

    let (sword, mask, files) = run(&[fury, Pick::hero(JUGG, "ability_effects_2", "202")]);
    assert_eq!(sword, ["particles/edge/fury.vpcf", "juggernaut/edge/blade_fury"]);
    assert_eq!(mask, ["particles/two_winds/ward.vpcf"]);
    assert_eq!(files, ["particles/juggernaut/ward.vpcf", "particles/two_winds/ward.vpcf"]);
    let both = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_2", "202"), Pick::hero(JUGG, "ability_effects_1", "202")]).unwrap();
    let game = ItemsGame::parse(&both.bytes).unwrap();
    assert_eq!(modifiers(&game, "101"), ["particles/two_winds/fury.vpcf", "particles/two_winds/ward.vpcf"]);
    assert_eq!(game.item("101").unwrap().block.block("visuals").unwrap().str("skin").unwrap(), b"0");

    let (sword, ..) = run(&[slash, Pick::hero(JUGG, "ability_effects_2", "207")]);
    assert_eq!(sword, ["particles/ward_blade/ward.vpcf", "particles/serra/slash.vpcf", "Hero_Juggernaut.Slash.Serra"]);
}

#[test]
fn ability_effects_come_in_the_style_that_is_picked() {
    let text = effects_sample();
    let result = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_4", "201").styled(1)]).unwrap();
    assert_eq!(result.changes[0].style, 1);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(modifiers(&game, "100"), ["particles/serra/slash_gold.vpcf", "Hero_Juggernaut.Slash.Serra"]);
    let gold = game.item("100").unwrap().effects_for(4)[0].value.as_block().unwrap();
    assert!(gold.get("style").is_none());
    assert!(game.item("100").unwrap().block.block("visuals").unwrap().get("styles").is_none(), "nothing but the effects is taken");

    let rust = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_4", "201").styled(2)]).unwrap();
    assert_eq!(modifiers(&ItemsGame::parse(&rust.bytes).unwrap(), "100"), ["Hero_Juggernaut.Slash.Serra"]);
    let none = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_4", "201").styled(3)]);
    assert!(matches!(none, Err(Error::NotFound(_))), "the item has no such style");

    let bud = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_4", "208")]);
    assert!(matches!(bud, Err(Error::NotFound(_))));
    let bloom = patch_items_game(text.as_bytes(), &[Pick::hero(JUGG, "ability_effects_4", "208").styled(1)]).unwrap();
    assert_eq!(modifiers(&ItemsGame::parse(&bloom.bytes).unwrap(), "101"), ["particles/bloomer/slash.vpcf"]);
}

const SWITCHING: &str = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Troll's Axes" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" } }
    "2" { "name" "Troll's Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" } }
    "3" { "name" "Troll's Shoulder" "prefab" "default_item" "item_slot" "shoulder" "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" } }
    "11"
    {
        "name" "Lineage"
        "prefab" "wearable"
        "model_player" "models/troll/lineage.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "1" }
        "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" }
        "visuals"
        {
            "styles"
            {
                "0" { "name" "#Ranged" "skin" "0" "auto_style_rule" "modifier_troll_warlord_melee == 0" }
                "1" { "name" "#Melee" "skin" "1" "auto_style_rule" "modifier_troll_warlord_melee > 0" "model_player" "models/troll/lineage_melee.vmdl" }
            }
            "asset_modifier" { "type" "particle" "asset" "particles/bash.vpcf" "modifier" "particles/troll/bash.vpcf" "apply_when_equipped_in_ability_effects_slot" "1" }
            "asset_modifier" { "type" "ability_icon" "asset" "troll_switch_stance" "modifier" "troll_rage" "style" "0" "apply_when_equipped_in_ability_effects_slot" "1" }
            "asset_modifier" { "type" "ability_icon" "asset" "troll_switch_stance" "modifier" "troll_rage_active" "style" "1" "apply_when_equipped_in_ability_effects_slot" "1" }
        }
    }
    "12"
    {
        "name" "Union"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/troll/union.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "2" }
        "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" }
        "visuals"
        {
            "styles"
            {
                "0" { "auto_style_rule" "modifier_troll_rage <= 0" "model_player" "models/troll/union.vmdl" }
                "1" { "auto_style_rule" "modifier_troll_rage > 0" "model_player" "models/troll/union_rage.vmdl" }
            }
            "asset_modifier" { "type" "particle" "asset" "particles/rage.vpcf" "modifier" "particles/troll/rage.vpcf" "style" "1" "apply_when_equipped_in_ability_effects_slot" "2" }
            "asset_modifier" { "type" "ability_icon" "asset" "troll_rage" "modifier" "troll_rage_union" "apply_when_equipped_in_ability_effects_slot" "2" }
            "asset_modifier" { "type" "particle_create" "modifier" "particles/troll/union_ambient.vpcf" "style" "0" }
        }
    }
    "13"
    {
        "name" "Spear"
        "prefab" "wearable"
        "item_slot" "shoulder"
        "model_player" "models/troll/spear.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "3" }
        "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" }
        "visuals"
        {
            "styles" { "0" { "auto_style_rule" "modifier_troll_sprint == 0" } "1" { "auto_style_rule" "modifier_troll_sprint > 0" } }
            "asset_modifier" { "type" "ability_icon" "asset" "troll_axes" "modifier" "troll_axes_spear" "style" "0" "apply_when_equipped_in_ability_effects_slot" "3" }
            "asset_modifier" { "type" "ability_icon" "asset" "troll_axes" "modifier" "troll_axes_spear" "style" "1" "apply_when_equipped_in_ability_effects_slot" "3" }
            "asset_modifier" { "type" "particle" "asset" "particles/axes.vpcf" "modifier" "particles/troll/axes.vpcf" "apply_when_equipped_in_ability_effects_slot" "3" }
        }
    }
    "14"
    {
        "name" "Two Looks"
        "prefab" "wearable"
        "model_player" "models/troll/two_looks.vmdl"
        "used_by_heroes" { "npc_dota_hero_troll_warlord" "1" }
        "visuals" { "styles" { "0" { "name" "#One" } "1" { "name" "#Two" "skin" "1" } } }
    }
}
}
"##;

fn state_marks(game: &ItemsGame<'_>, id: &str) -> Vec<Option<String>> {
    let visuals = game.item(id).unwrap().block.block("visuals");
    let marked = |pair: Pair<'_>| pair.value.as_block().filter(|block| block.get("type").is_some()).map(|block| block.str("style").map(|style| String::from_utf8_lossy(style).into_owned()));
    visuals.into_iter().flat_map(|visuals| visuals.pairs()).filter_map(marked).collect()
}

fn states_of(game: &ItemsGame<'_>, id: &str) -> Vec<Vec<String>> {
    let pair_text = |pair: Pair<'_>| format!("{} {}", String::from_utf8_lossy(pair.key), pair.value.as_str().map(String::from_utf8_lossy).unwrap_or_default());
    game.item(id).unwrap().styles().iter().map(|style| style.block.pairs().map(pair_text).collect()).collect()
}

#[test]
fn ability_effects_of_an_item_that_switches_its_styles_come_from_all_its_states() {
    let game = ItemsGame::parse(SWITCHING.as_bytes()).unwrap();
    for (id, number) in [("11", 1), ("12", 2), ("13", 3)] {
        assert!(game.item(id).unwrap().effects_styles(number).is_empty(), "the states of {id} are no styles to choose");
    }
    let run = |picks: &[Pick]| patch_items_game(SWITCHING.as_bytes(), picks).unwrap();

    let union = run(&[Pick::hero(TROLL, "ability_effects_2", "12")]);
    let after = ItemsGame::parse(&union.bytes).unwrap();
    assert_eq!(blocks(&after, "2"), ["particle particles/rage.vpcf -> particles/troll/rage.vpcf", "ability_icon troll_rage -> troll_rage_union"]);
    assert_eq!(state_marks(&after, "2"), [None, None]);
    assert!(after.item("2").unwrap().styles().is_empty() && after.item("2").unwrap().model.is_none(), "nothing of the item's own look");
    assert_eq!(run(&[Pick::hero(TROLL, "ability_effects_2", "12").styled(1)]).bytes, union.bytes);
    assert_eq!(union.changes[0].style, 0);

    let spear = run(&[Pick::hero(TROLL, "ability_effects_3", "13")]);
    let after = ItemsGame::parse(&spear.bytes).unwrap();
    assert_eq!(blocks(&after, "3"), ["ability_icon troll_axes -> troll_axes_spear", "particle particles/axes.vpcf -> particles/troll/axes.vpcf"]);
    assert_eq!(state_marks(&after, "3"), [None, None]);

    let lineage = run(&[Pick::hero(TROLL, "ability_effects_1", "11")]);
    let after = ItemsGame::parse(&lineage.bytes).unwrap();
    let axes = after.item("1").unwrap();
    assert!(axes.switches_styles_itself() && axes.model.is_none());
    assert_eq!(states_of(&after, "1"), [["auto_style_rule modifier_troll_warlord_melee == 0"], ["auto_style_rule modifier_troll_warlord_melee > 0"]]);
    assert_eq!(
        blocks(&after, "1"),
        ["particle particles/bash.vpcf -> particles/troll/bash.vpcf", "ability_icon troll_switch_stance -> troll_rage", "ability_icon troll_switch_stance -> troll_rage_active"]
    );
    assert_eq!(state_marks(&after, "1"), [None, Some("0".to_string()), Some("1".to_string())]);

    let looks = run(&[Pick::hero(TROLL, "weapon", "14"), Pick::hero(TROLL, "ability_effects_1", "11")]);
    let after = ItemsGame::parse(&looks.bytes).unwrap();
    assert_eq!(after.item("1").unwrap().model, Some("models/troll/two_looks.vmdl"));
    assert_eq!(states_of(&after, "1"), [["auto_style_rule modifier_troll_warlord_melee == 0"], ["auto_style_rule modifier_troll_warlord_melee > 0"]]);
    assert_eq!(
        blocks(&after, "1"),
        ["particle particles/bash.vpcf -> particles/troll/bash.vpcf", "ability_icon troll_switch_stance -> troll_rage", "ability_icon troll_switch_stance -> troll_rage_active"]
    );
    assert_eq!(state_marks(&after, "1"), [None, Some("0".to_string()), Some("1".to_string())]);

    let other_rules = SWITCHING.replace("\"name\" \"Two Looks\"", "\"name\" \"Other Rules\"").replace(
        "\"0\" { \"name\" \"#One\" } \"1\" { \"name\" \"#Two\" \"skin\" \"1\" }",
        "\"0\" { \"auto_style_rule\" \"modifier_other == 0\" } \"1\" { \"auto_style_rule\" \"modifier_other > 0\" \"skin\" \"1\" }",
    );
    let conflict = patch_items_game(other_rules.as_bytes(), &[Pick::hero(TROLL, "weapon", "14"), Pick::hero(TROLL, "ability_effects_1", "11")]).unwrap();
    let after = ItemsGame::parse(&conflict.bytes).unwrap();
    assert_eq!(states_of(&after, "1"), [vec!["auto_style_rule modifier_other == 0"], vec!["auto_style_rule modifier_other > 0", "skin 1"]]);
    assert_eq!(blocks(&after, "1"), ["particle particles/bash.vpcf -> particles/troll/bash.vpcf", "ability_icon troll_switch_stance -> troll_rage"]);
    assert_eq!(state_marks(&after, "1"), [None, None]);

    let both = run(&[Pick::hero(TROLL, "weapon", "11"), Pick::hero(TROLL, "ability_effects_1", "11")]);
    let after = ItemsGame::parse(&both.bytes).unwrap();
    assert_eq!(after.item("1").unwrap().model, Some("models/troll/lineage.vmdl"));
    assert_eq!(states_of(&after, "1")[1], ["name #Melee", "skin 1", "auto_style_rule modifier_troll_warlord_melee > 0", "model_player models/troll/lineage_melee.vmdl"]);
    assert_eq!(state_marks(&after, "1"), [None, Some("0".to_string()), Some("1".to_string())]);
}

#[test]
fn a_personas_ability_effects_ride_on_what_the_persona_wears() {
    let text = effects_sample();
    let picks = [Pick::hero(JUGG, "ability_effects_1_persona_1", "205"), Pick::hero(JUGG, "ability_effects_1", "200")];
    let result = patch_items_game(text.as_bytes(), &picks).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(modifiers(&game, "102"), ["particles/persona_edge/fury.vpcf"]);
    assert_eq!(modifiers(&game, "100"), ["particles/edge/fury.vpcf", "juggernaut/edge/blade_fury"]);
    assert_eq!(game.default_item(Some(JUGG), "weapon_persona_1").unwrap().id, "102");
}

#[test]
fn wrong_picks_of_ability_effects_are_refused() {
    let text = effects_sample();
    let run = |picks: &[Pick]| patch_items_game(text.as_bytes(), picks);
    let not_found = |slot: &str, item: &str| matches!(run(&[Pick::hero(JUGG, slot, item)]), Err(Error::NotFound(_)));
    assert!(not_found("ability_effects_4", "200"), "its effects are for another ability");
    assert!(not_found("ability_effects_1", "203"), "it cannot give its effects away");
    assert!(not_found("ability_effects_3", "204"), "it has none to give");
    assert!(not_found("ability_effects_1", "205"), "the persona's, for the hero's own slot");
    assert!(not_found("ability_effects_4", "206"), "nothing to carry them");
    assert!(not_found("ability_effects_1", "301"), "another hero's");
    assert!(not_found("ability_effects_1", "790"), "the game's default for the slot");
    assert!(not_found("ability_effects_1", "999"), "no such item");
    assert!(matches!(run(&[Pick::world("ability_effects_1", "200")]), Err(Error::NotFound(_))), "the world has no abilities");
    assert!(matches!(
        run(&[Pick::hero(JUGG, "ability_effects_1", "200"), Pick::hero(JUGG, "Ability_Effects_1", "202")]),
        Err(Error::Refused(_))
    ));

    let result = run(&[Pick::hero("npc_dota_hero_lina", "ability_effects_1", "301"), Pick::hero(JUGG, "ability_effects_1", "202")]).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(modifiers(&game, "300"), ["particles/fiery/slave.vpcf"]);
    assert_eq!(modifiers(&game, "101"), ["particles/two_winds/fury.vpcf"]);

    let unix = text.replace("\r\n", "\n");
    let result = patch_items_game(unix.as_bytes(), &[Pick::hero(JUGG, "ability_effects_1", "200")]).unwrap();
    assert!(!result.bytes.contains(&b'\r'), "line breaks stay as they are");
}

fn blocks(game: &ItemsGame<'_>, id: &str) -> Vec<String> {
    let visuals = game.item(id).unwrap().block.block("visuals");
    let told = |pair: Pair<'_>| {
        let block = pair.value.as_block()?;
        let text = |key: &str| block.str(key).map(|text| String::from_utf8_lossy(text).into_owned());
        let kind = text("type")?;
        Some(match (kind.as_str(), text("asset")) {
            ("particle_control_point", Some(asset)) => format!("point {} of {asset} = {}", text("control_point_number")?, text("cp_position")?),
            ("particle_create", _) => format!("create {}", text("modifier")?),
            (_, Some(asset)) => format!("{kind} {asset} -> {}", text("modifier")?),
            (_, None) => format!("{kind} {}", text("modifier")?),
        })
    };
    visuals.into_iter().flat_map(|visuals| visuals.pairs()).filter_map(told).collect()
}

fn gems(picks: &[Pick]) -> Patched {
    patch_items_game(PACKS.as_bytes(), picks).unwrap()
}

const FROSTBLOOM: &str = "particles/econ/events/fall_2021/frostbloom.vpcf";
const TRAIL_1: &str = "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf";
const DRODO: &str = "courier radiant -> models/courier/drodo/drodo.vmdl";

#[test]
fn a_piece_gets_the_same_color_as_a_whole_hero_and_the_hero_choice_wins_when_shared() {
    let piece = Pick::hero(AXE, "weapon", "20").with_effect(Some(15));
    let result = gems(std::slice::from_ref(&piece));
    let alias = trails::hero_fx_alias(15);
    assert_eq!(blocks(&ItemsGame::parse(&result.bytes).unwrap(), "1"), [
        format!("create {alias}"), format!("point 15 of {alias} = 255 120 50"), format!("point 16 of {alias} = 1 0 0")
    ]);
    let hero = Pick::hero(AXE, HERO_EFFECT_SLOT, "15").styled(3);
    assert_eq!(gems(&[piece.clone(), hero.clone()]).bytes, gems(&[piece.with_effect(None), hero]).bytes);
}

#[test]
fn baby_roshan_defaults_can_be_overridden_or_turned_off() {
    for (item, id) in [("10096", 47), ("10374", 163), ("10478", 206), ("10479", 205)] {
        let sample = PACKS.replace("\"30\"", &format!("\"{item}\"")).replace("\"21\"", &format!("\"{id}\""));
        let apply = |effect| {
            let result = patch_items_game(sample.as_bytes(), &[Pick::world("courier", item).with_effect(effect)]).unwrap();
            blocks(&ItemsGame::parse(&result.bytes).unwrap(), "4")
        };
        let auto = apply(None);
        assert_eq!(auto, apply(Some(id)));
        assert!(auto.contains(&format!("create particles/dme_fx/roshan_{id}.vpcf")));
        assert_eq!(apply(Some(0)), [DRODO.to_string(), format!("create {TRAIL_1}")]);
        assert_eq!(apply(Some(826)), [DRODO.to_string(), format!("create {TRAIL_1}"), format!("create {FROSTBLOOM}")]);
    }
}

#[test]
fn an_effect_is_put_on_an_item_the_way_an_item_names_one_it_comes_with() {
    let result = gems(&[Pick::hero(AXE, "weapon", "20").with_effect(Some(826))]);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("1").unwrap().model, Some("models/items/axe/red_axe.vmdl"));
    assert_eq!(blocks(&game, "1"), [format!("create {FROSTBLOOM}")]);
    assert_eq!(
        text_of(&result.bytes, &game, "1"),
        concat!(
            "\n\t\t\t\"name\"\t\t\"Axe's Axe\"\n\t\t\t\"prefab\"\t\t\"default_item\"",
            "\n\t\t\t\"used_by_heroes\"\n\t\t\t{\n\t\t\t\t\"npc_dota_hero_axe\"\t\t\"1\"\n\t\t\t}",
            "\n\t\t\t\"model_player\"\t\t\"models/items/axe/red_axe.vmdl\"",
            "\n\t\t\t\"visuals\"\n\t\t\t{",
            "\n\t\t\t\t\"skip_model_combine\"\t\t\"1\"",
            "\n\t\t\t\t\"asset_modifier\"\n\t\t\t\t{\n\t\t\t\t\t\"type\"\t\t\"particle_create\"",
            "\n\t\t\t\t\t\"modifier\"\t\t\"particles/econ/events/fall_2021/frostbloom.vpcf\"\n\t\t\t\t}",
            "\n\t\t\t}\n\t\t",
        )
    );
    assert_eq!(result.changes.len(), 1);
    assert_eq!(result.changes[0].files, ["models/items/axe/red_axe.vmdl", FROSTBLOOM], "the effect is one of the files the item names now");

    let game_of = |pick: Pick| gems(&[pick]).bytes;
    let glowing = game_of(Pick::hero(AXE, "weapon", "21").with_effect(Some(826)));
    let glowing = ItemsGame::parse(&glowing).unwrap();
    assert_eq!(blocks(&glowing, "1").last().unwrap(), &format!("create {FROSTBLOOM}"));
    assert_eq!(blocks(&glowing, "1").len(), 6);

    let drodo = game_of(Pick::world("courier", "30").with_effect(Some(15)));
    let alias = trails::hero_fx_alias(15);
    assert_eq!(blocks(&ItemsGame::parse(&drodo).unwrap(), "4"), [
        DRODO.to_string(), format!("create {alias}"), format!("point 15 of {alias} = 255 120 50"), format!("point 16 of {alias} = 1 0 0")
    ]);

    assert!(game_of(Pick::hero(AXE, "weapon", "20").with_effect(None)) == game_of(Pick::hero(AXE, "weapon", "20")));
}

#[test]
fn a_couriers_existing_particles_stay_when_adding_a_different_colored_gem() {
    let result = gems(&[Pick::world("courier", "30").with_effect(Some(21))]);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let alias = trails::hero_fx_alias(21);
    assert_eq!(blocks(&game, "4"), [
        DRODO.to_string(), format!("create {TRAIL_1}"), format!("create {alias}"),
        format!("point 15 of {alias} = 255 66 0"), format!("point 16 of {alias} = 1 0 0")
    ]);
}

#[test]
fn effects_the_game_does_not_have_are_refused() {
    let run = |pick: Pick| patch_items_game(PACKS.as_bytes(), &[pick]);
    let axe = || Pick::hero(AXE, "weapon", "20");
    assert!(matches!(run(axe().with_effect(Some(999))), Err(Error::NotFound(_))), "no such effect");
    assert!(matches!(run(axe().with_effect(Some(900))), Err(Error::NotFound(_))), "listed without a particle system");
    assert!(run(axe().with_effect(Some(15))).is_ok());
}

const LINA: &str = "npc_dota_hero_lina";
const TELEPORT_2: [&str; 2] = [
    "particle particles/items2_fx/teleport_start.vpcf -> particles/events/t19/teleport_start_lvl2.vpcf",
    "particle particles/items2_fx/teleport_end.vpcf -> particles/events/t19/teleport_end_lvl2.vpcf",
];
const BELT: [&str; 2] = ["particle particles/items_fx/Blink_Dagger_Start.vpcf -> particles/axe/belt_blink.vpcf", "create particles/axe/belt_glow.vpcf"];

#[test]
fn an_events_effect_goes_on_every_default_item_of_every_hero() {
    let result = gems(&[Pick::world("fx_teleport", "500").styled(1)]);
    let before = ItemsGame::parse(PACKS.as_bytes()).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();

    assert_eq!(blocks(&game, "1"), TELEPORT_2);
    assert_eq!(blocks(&game, "3"), TELEPORT_2);
    assert_eq!(blocks(&game, "2"), [BELT.as_slice(), TELEPORT_2.as_slice()].concat());
    assert_eq!(
        text_of(&result.bytes, &game, "3"),
        concat!(
            "\n\t\t\t\"name\"\t\t\"Lina's Hair\"\n\t\t\t\"prefab\"\t\t\"default_item\"\n\t\t\t\"item_slot\"\t\t\"head\"",
            "\n\t\t\t\"used_by_heroes\"\n\t\t\t{\n\t\t\t\t\"npc_dota_hero_lina\"\t\t\"1\"\n\t\t\t}",
            "\n\t\t\t\"visuals\"\n\t\t\t{",
            "\n\t\t\t\t\"asset_modifier\"\n\t\t\t\t{\n\t\t\t\t\t\"type\"\t\t\"particle\"\n\t\t\t\t\t\"asset\"\t\t\"particles/items2_fx/teleport_start.vpcf\"",
            "\n\t\t\t\t\t\"modifier\"\t\t\"particles/events/t19/teleport_start_lvl2.vpcf\"\n\t\t\t\t}",
            "\n\t\t\t\t\"asset_modifier\"\n\t\t\t\t{\n\t\t\t\t\t\"type\"\t\t\"particle\"\n\t\t\t\t\t\"asset\"\t\t\"particles/items2_fx/teleport_end.vpcf\"",
            "\n\t\t\t\t\t\"modifier\"\t\t\"particles/events/t19/teleport_end_lvl2.vpcf\"\n\t\t\t\t}",
            "\n\t\t\t}\n\t\t",
        )
    );
    assert_eq!(game.default_item(Some(AXE), "belt").unwrap().id, "2");
    assert_eq!(game.default_item(Some(LINA), "head").unwrap().id, "3");
    assert_eq!(game.item("1").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));

    for id in ["4", "20", "21", "30", "500", "501"] {
        assert_eq!(text_of(&result.bytes, &game, id), text_of(PACKS.as_bytes(), &before, id), "item {id}");
    }

    assert_eq!(
        result.changes,
        [Change {
            hero: None,
            slot: "fx_teleport".to_string(),
            default_id: String::new(),
            item_id: "500".to_string(),
            item_name: "The Tournament 2019 Effects".to_string(),
            style: 1,
            model: None,
            files: [
                "particles/events/t19/teleport_end_lvl2.vpcf",
                "particles/events/t19/teleport_start_lvl2.vpcf",
                "particles/items2_fx/teleport_end.vpcf",
                "particles/items2_fx/teleport_start.vpcf",
            ]
            .map(str::to_string)
            .to_vec(),
        }],
        "one change for the pick, whatever the number of items that carry it"
    );
}

#[test]
fn events_effects_go_with_each_other_and_with_what_is_picked_for_a_hero() {
    let teleport = Pick::world("FX_Teleport", "501");
    let blink = Pick::world("fx_blink", "500");
    let axe = Pick::hero(AXE, "weapon", "21").with_effect(Some(826));
    let result = gems(&[teleport.clone(), axe.clone(), blink.clone()]);
    let game = ItemsGame::parse(&result.bytes).unwrap();

    let team = ["particles/teams/team_teleport_start.vpcf", "particles/teams/team_teleport_end.vpcf"];
    let events = [
        "particle particles/items_fx/blink_dagger_start.vpcf -> particles/events/t19/blink_start.vpcf".to_string(),
        format!("particle particles/items2_fx/teleport_start.vpcf -> {}", team[0]),
        format!("particle particles/items2_fx/teleport_end.vpcf -> {}", team[1]),
    ];
    assert_eq!(blocks(&game, "3"), events);
    let weapon = blocks(&game, "1");
    assert_eq!(weapon.len(), 5 + 1 + 3);
    assert_eq!(weapon[5], format!("create {FROSTBLOOM}"));
    assert_eq!(weapon[6..], events);
    assert_eq!(game.item("1").unwrap().model, Some("models/items/axe/glowing_axe.vmdl"));
    assert_eq!(blocks(&game, "2"), [&[BELT[1].to_string()][..], &events[..]].concat());

    let summary: Vec<(&str, &str, u32)> = result.changes.iter().map(|change| (change.slot.as_str(), change.item_id.as_str(), change.style)).collect();
    assert_eq!(summary, [("fx_teleport", "501", 0), ("weapon", "21", 0), ("fx_blink", "500", 0)], "in the order of the picks");
    assert!(result.changes[1].files.contains(&team[0].to_string()), "every file the hero's item names now");

    assert!(gems(&[blink, axe, teleport]).bytes == result.bytes);

    let first = gems(&[Pick::world("fx_teleport", "500")]);
    let first = ItemsGame::parse(&first.bytes).unwrap();
    assert_eq!(
        blocks(&first, "3"),
        [
            "particle particles/items2_fx/teleport_start.vpcf -> particles/events/t19/teleport_start.vpcf",
            "particle particles/items2_fx/Teleport_End.vpcf -> particles/events/t19/teleport_end.vpcf",
        ]
    );
    assert!(first.item("3").unwrap().block.block("visuals").unwrap().pairs().all(|pair| pair.value.as_block().is_some_and(|block| block.get("criteria").is_none())));
    let deny = gems(&[Pick::world("fx_deny", "500")]);
    assert_eq!(blocks(&ItemsGame::parse(&deny.bytes).unwrap(), "3"), ["point 4 of particles/msg_fx/msg_deny.vpcf = 30 0 0"]);
}

#[test]
fn an_events_effect_takes_the_place_of_ability_effects_that_replace_the_same_thing() {
    const TINKER: &str = "npc_dota_hero_tinker";
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
    "tool" { "item_class" "tool" "item_slot" "none" }
}
"items"
{
    "1" { "name" "Tinker's Misc" "prefab" "default_item" "item_slot" "misc" "used_by_heroes" { "npc_dota_hero_tinker" "1" } }
    "2"
    {
        "name" "Boots of Travel"
        "prefab" "wearable"
        "item_slot" "misc"
        "model_player" "models/tinker/boots.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "5" }
        "used_by_heroes" { "npc_dota_hero_tinker" "1" }
        "visuals"
        {
            "asset_modifier0" { "type" "particle" "asset" "particles/items2_fx/teleport_start.vpcf" "modifier" "particles/tinker/boots_start.vpcf" "apply_when_equipped_in_ability_effects_slot" "5" }
            "asset_modifier1" { "type" "sound" "asset" "Portal.Loop_Appear" "modifier" "Tinker.Boots.Loop" "apply_when_equipped_in_ability_effects_slot" "5" }
        }
    }
    "500"
    {
        "name" "In-Game Effects Team"
        "prefab" "tool"
        "item_class" "dota_item_wearable"
        "visuals"
        {
            "asset_modifier0" { "type" "particle" "asset" "particles/items2_fx/teleport_start.vpcf" "modifier" "particles/teams/team_teleport_start.vpcf" }
        }
    }
}
}
"##;
    let (boots, teleport) = (Pick::hero(TINKER, "ability_effects_5", "2"), Pick::world("fx_teleport", "500"));
    let result = patch_items_game(text.as_bytes(), &[boots, teleport]).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(
        blocks(&game, "1"),
        ["sound Portal.Loop_Appear -> Tinker.Boots.Loop", "particle particles/items2_fx/teleport_start.vpcf -> particles/teams/team_teleport_start.vpcf"]
    );
}

#[test]
fn a_default_item_that_heroes_share_carries_an_events_effects_only_if_all_of_them_are_to_have_them() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
    "tool" { "item_class" "tool" "item_slot" "none" }
}
"items"
{
    "1" { "name" "Everybody's Pet" "prefab" "default_item" "item_slot" "summon" "used_by_heroes" { "npc_dota_hero_axe" "1" "npc_dota_hero_sven" "1" } }
    "2" { "name" "Axe's Axe" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "3" { "name" "Sven's Sword" "prefab" "default_item" "used_by_heroes" { "npc_dota_hero_sven" "1" } }
    "20" { "name" "Red Axe" "prefab" "wearable" "model_player" "models/red_axe.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "500"
    {
        "name" "In-Game Effects Team"
        "prefab" "tool"
        "item_class" "dota_item_wearable"
        "visuals"
        {
            "asset_modifier0" { "type" "particle" "asset" "particles/items2_fx/teleport_start.vpcf" "modifier" "particles/teams/team_teleport_start.vpcf" }
        }
    }
}
}
"##;
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let teleport = Pick::world("fx_teleport", "500");
    let carrying = |picks: &[Pick], effects_for: &EffectsFor| -> Vec<&str> {
        let result = patch_for(&game, text.as_bytes(), picks, &|_, _| true, effects_for).unwrap();
        let after = ItemsGame::parse(&result.bytes).unwrap();
        ["1", "2", "3"].into_iter().filter(|id| !modifiers(&after, id).is_empty()).collect()
    };
    assert_eq!(carrying(std::slice::from_ref(&teleport), &EffectsFor::Every), ["1", "2", "3"]);
    assert_eq!(carrying(std::slice::from_ref(&teleport), &EffectsFor::These(vec![AXE.to_string()])), ["2"]);
    assert_eq!(carrying(&[teleport.clone(), Pick::hero(AXE, "weapon", "20")], &EffectsFor::Picked), ["2"]);
    assert_eq!(carrying(std::slice::from_ref(&teleport), &EffectsFor::These(vec![SVEN.to_string(), AXE.to_string()])), ["1", "2", "3"]);
}

#[test]
fn wrong_picks_of_an_events_effects_are_refused() {
    let run = |picks: &[Pick]| patch_items_game(PACKS.as_bytes(), picks);
    let not_found = |pick: Pick| matches!(run(&[pick]), Err(Error::NotFound(_)));
    assert!(not_found(Pick::world("fx_teleport", "999")), "no such item");
    assert!(not_found(Pick::world("fx_teleport", "20")), "a hero's item is no event's");
    assert!(not_found(Pick::world("fx_teleport", "502")), "a tool that holds no effects");
    assert!(not_found(Pick::world("fx_blink", "501")), "the event changes nothing about this");
    assert!(not_found(Pick::world("fx_bottle", "500")), "the model it changes is no effect");
    assert!(not_found(Pick::world("fx_teleport", "500").styled(2)), "the event has no such level");
    assert!(not_found(Pick::world("fx_teleport", "501").styled(1)));
    assert!(not_found(Pick::world("fx_nothing", "500")), "no such kind of effect");
    assert!(not_found(Pick::hero(AXE, "fx_teleport", "500")), "these are no hero's slots");
    assert!(matches!(run(&[Pick::world("fx_teleport", "500"), Pick::world("FX_TELEPORT", "501")]), Err(Error::Refused(_))));

    let unix_to_windows = PACKS.replace('\n', "\r\n");
    let result = patch_items_game(unix_to_windows.as_bytes(), &[Pick::world("fx_teleport", "500"), Pick::world("courier", "30").with_effect(Some(21))]).unwrap();
    assert!(!String::from_utf8_lossy(&result.bytes).replace("\r\n", "").contains('\n'), "line breaks stay as they are");
}

const NECRO: &str = "npc_dota_hero_necrolyte";

fn attributes_of(bytes: &[u8], id: &str) -> Option<String> {
    let game = ItemsGame::parse(bytes).unwrap();
    let pair = game.item(id).unwrap().block.pairs().find(|pair| is(pair.key, "static_attributes"))?;
    Some(String::from_utf8_lossy(&bytes[pair.start..pair.end]).into_owned())
}

fn sockets_of(bytes: &[u8], id: &str) -> Vec<(String, Option<String>)> {
    let game = ItemsGame::parse(bytes).unwrap();
    let attributes = game.item(id).unwrap().block.block("static_attributes");
    let told = |pair: Pair<'_>| {
        let held = match pair.value {
            Value::Str(held) => Some(held),
            Value::Block(block) => block.str("value"),
        };
        let held = held.filter(|_| items::socket_number(pair.key).is_some());
        (String::from_utf8_lossy(pair.key).into_owned(), held.map(|held| String::from_utf8_lossy(held).into_owned()))
    };
    attributes.into_iter().flat_map(|attributes| attributes.pairs()).map(told).collect()
}

#[test]
fn what_sits_in_the_sockets_of_an_item_comes_with_its_looks() {
    let text = gems_sample();
    let run = |picks: &[Pick]| patch_items_game(text.as_bytes(), picks).unwrap().bytes;
    let in_socket = |number: u32, held: &str| (format!("static socket {number}"), Some(held.to_string()));
    let other = |name: &str| (name.to_string(), None);

    let ka = run(&[Pick::hero(NECRO, "weapon", "20")]);
    assert_eq!(
        attributes_of(&ka, "1").unwrap(),
        concat!(
            "\"static_attributes\"\n\t\t\t{",
            "\n\t\t\t\t\"static socket 1\"\n\t\t\t\t{\n\t\t\t\t\t\"attribute_class\"\t\t\"socket\"",
            "\n\t\t\t\t\t\"value\"\t\t\"socket { required_hero: 'npc_dota_hero_necrolyte' gem_def_index: 3005 } asset_modifier: 91\"\n\t\t\t\t}",
            "\n\t\t\t}",
        )
    );
    let game = ItemsGame::parse(&ka).unwrap();
    assert_eq!(game.item("1").unwrap().model, Some("models/items/necrolyte/ka_scythe.vmdl"));
    assert!(text_of(&ka, &game, "1").ends_with("asset_modifier: 91\"\n\t\t\t\t}\n\t\t\t}\n\t\t"), "after everything else the item has");
    let twin = run(&[Pick::hero(NECRO, "weapon", "21")]);
    let held: Vec<String> = sockets_of(&twin, "1").into_iter().map(|(name, _)| name).collect();
    assert_eq!(held, ["static socket 2", "static socket 1"]);

    let hood = run(&[Pick::hero(NECRO, "head", "22")]);
    assert_eq!(attributes_of(&hood, "2"), attributes_of(text.as_bytes(), "2"));
    assert_eq!(sockets_of(&hood, "2"), [other("is commodity")]);
    let plain = run(&[Pick::hero(NECRO, "back", "24")]);
    assert_eq!(
        attributes_of(&plain, "3").unwrap(),
        "\"static_attributes\"\n\t\t\t{\n\t\t\t\t\"cannot trade\"\n\t\t\t\t{\n\t\t\t\t\t\"attribute_class\"\t\t\"cannot_trade\"\n\t\t\t\t\t\"value\"\t\t\"1\"\n\t\t\t\t}\n\t\t\t}"
    );
    let five = run(&[Pick::hero(NECRO, "back", "23")]);
    let held: Vec<String> = sockets_of(&five, "3").into_iter().map(|(name, _)| name).collect();
    assert_eq!(held, ["cannot trade", "static socket 1", "static socket 2", "static socket 3", "static socket 4", "static socket 5"]);
    assert_eq!(sockets_of(&five, "3")[1], in_socket(1, "socket { gem_def_index: 3005 } asset_modifier: 1"), "the item's, not its own");

    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    for id in ["2", "3", "5", "20", "3001"] {
        assert_eq!(text_of(&ka, &game, id), text_of(text.as_bytes(), &before, id), "item {id}");
    }
}

const SVEN: &str = "npc_dota_hero_sven";
const SUNKEN: &str = "particles/events/t17/hero_effect.vpcf";

#[test]
fn an_emblem_goes_on_one_default_item_of_each_hero() {
    let text = emblems();
    let result = patch_items_game(text.as_bytes(), &[Pick::world("emblem", "638")]).unwrap();
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let glow = format!("create {SUNKEN}");

    assert_eq!(blocks(&game, "3"), ["create particles/axe/ambient.vpcf".to_string(), glow.clone()]);
    assert_eq!(blocks(&game, "6"), std::slice::from_ref(&glow));
    assert_eq!(blocks(&game, "8"), std::slice::from_ref(&glow));
    assert_eq!(
        text_of(&result.bytes, &game, "6"),
        concat!(
            "\n\t\t\t\"name\"\t\t\"Lina's Belt\"\n\t\t\t\"prefab\"\t\t\"default_item\"\n\t\t\t\"item_slot\"\t\t\"belt\"",
            "\n\t\t\t\"used_by_heroes\"\n\t\t\t{\n\t\t\t\t\"npc_dota_hero_lina\"\t\t\"1\"\n\t\t\t}",
            "\n\t\t\t\"visuals\"\n\t\t\t{",
            "\n\t\t\t\t\"asset_modifier\"\n\t\t\t\t{\n\t\t\t\t\t\"type\"\t\t\"particle_create\"",
            "\n\t\t\t\t\t\"modifier\"\t\t\"particles/events/t17/hero_effect.vpcf\"\n\t\t\t\t}",
            "\n\t\t\t}\n\t\t",
        )
    );
    for id in ["1", "2", "4", "5", "7", "9", "10", "11", "20", "24", "30", "500", "638", "663"] {
        assert_eq!(text_of(&result.bytes, &game, id), text_of(text.as_bytes(), &before, id), "item {id}");
    }
    assert_eq!(
        result.changes,
        [Change {
            hero: None,
            slot: "emblem".to_string(),
            default_id: String::new(),
            item_id: "638".to_string(),
            item_name: "Sunken Emblem".to_string(),
            style: 0,
            model: None,
            files: vec![SUNKEN.to_string()],
        }],
        "one change for the pick, whatever the number of items that carry it"
    );

    let crystal = patch_items_game(text.as_bytes(), &[Pick::world("Emblem", "663")]).unwrap();
    let game = ItemsGame::parse(&crystal.bytes).unwrap();
    let visuals = game.item("6").unwrap().block.block("visuals").unwrap();
    assert_eq!(visuals.pairs().count(), 1);
    let block = visuals.pairs().next().unwrap().value.as_block().unwrap();
    assert_eq!(block.str("modifier"), Some(b"particles/events/t18/hero_effect.vpcf".as_slice()));
    assert_eq!(block.str("spawn_in_loadout_only"), Some(b"2".as_slice()));
    assert_eq!(crystal.changes[0].files, ["particles/events/t18/hero_effect.vpcf"]);
}

#[test]
fn an_emblem_rides_on_the_item_a_hero_is_surest_to_wear() {
    let text = emblems();
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let emblem = Pick::world("emblem", "638");
    let glow = format!("create {SUNKEN}");
    let told = |picks: &[Pick], live: &dyn Fn(&str, &str) -> bool| -> Vec<(String, String, String, usize)> {
        let carriers = emblem_carriers(&game, picks, live);
        carriers.iter().map(|carrier| (items::hero_short_name(carrier.hero).to_string(), carrier.slot.to_string(), carrier.default.id.to_string(), carrier.others)).collect()
    };
    let carrier = |hero: &str, slot: &str, id: &str, others: usize| (hero.to_string(), slot.to_string(), id.to_string(), others);
    assert_eq!(
        told(&[], &|_, _| true),
        [carrier("axe", "ambient_effects", "3", 0), carrier("lina", "belt", "6", 0), carrier("sven", "head", "8", 1)],
        "Riki has nothing to carry one"
    );
    let carriers = emblem_carriers(&game, &[], &|_, _| true);
    assert!(carriers[0].always_worn() && carriers[1].always_worn() && !carriers[2].always_worn());

    let blade = Pick::hero(SVEN, "Weapon", "24");
    assert_eq!(told(std::slice::from_ref(&blade), &|_, _| true)[2], carrier("sven", "weapon", "7", 2));
    let result = patch_items_game(text.as_bytes(), &[emblem.clone(), blade.clone()]).unwrap();
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(after.item("7").unwrap().model, Some("models/items/sven/other_blade.vmdl"));
    assert_eq!(blocks(&after, "7"), std::slice::from_ref(&glow));
    assert!(blocks(&after, "8").is_empty());
    let summary: Vec<(&str, &str)> = result.changes.iter().map(|change| (change.slot.as_str(), change.item_id.as_str())).collect();
    assert_eq!(summary, [("emblem", "638"), ("weapon", "24")], "in the order of the picks");
    assert!(result.changes[1].files.contains(&SUNKEN.to_string()), "every file the hero's item names now");
    assert!(patch_items_game(text.as_bytes(), &[blade.clone(), emblem.clone()]).unwrap().bytes == result.bytes);
    assert_eq!(told(&[Pick::hero(AXE, "weapon", "20")], &|_, _| true), told(&[], &|_, _| true));

    let no_ambient = |hero: &str, slot: &str| !(hero == AXE && slot == "ambient_effects");
    assert_eq!(told(&[], &no_ambient)[0], carrier("axe", "head", "2", 0));
    let result = patch_for(&game, text.as_bytes(), std::slice::from_ref(&emblem), &no_ambient, &EffectsFor::Every).unwrap();
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(blocks(&after, "2"), std::slice::from_ref(&glow));
    assert_eq!(blocks(&after, "3"), ["create particles/axe/ambient.vpcf"]);
    let no_axe = |hero: &str, _: &str| hero != AXE;
    assert_eq!(told(&[], &no_axe), [carrier("lina", "belt", "6", 0), carrier("sven", "head", "8", 1)]);
}

#[test]
fn an_emblem_goes_with_the_effects_of_events() {
    let text = emblems();
    let picks = [Pick::world("fx_teleport", "500"), Pick::world("emblem", "638")];
    let result = patch_items_game(text.as_bytes(), &picks).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let teleport = "particle particles/items2_fx/teleport_start.vpcf -> particles/events/t19/teleport_start.vpcf".to_string();
    let glow = format!("create {SUNKEN}");
    assert_eq!(blocks(&game, "3"), ["create particles/axe/ambient.vpcf".to_string(), teleport.clone(), glow.clone()]);
    assert_eq!(blocks(&game, "6"), [teleport.clone(), glow.clone()]);
    assert_eq!(blocks(&game, "8"), [teleport.clone(), glow.clone()]);
    for id in ["1", "2", "4", "5", "7", "9", "10"] {
        assert_eq!(blocks(&game, id), std::slice::from_ref(&teleport), "item {id}");
    }
    let summary: Vec<(&str, &str)> = result.changes.iter().map(|change| (change.slot.as_str(), change.item_id.as_str())).collect();
    assert_eq!(summary, [("fx_teleport", "500"), ("emblem", "638")]);
    assert!(patch_items_game(text.as_bytes(), &[picks[1].clone(), picks[0].clone()]).unwrap().bytes == result.bytes);
}

#[test]
fn wrong_picks_of_an_emblem_are_refused() {
    let text = emblems();
    let run = |picks: &[Pick]| patch_items_game(text.as_bytes(), picks);
    let not_found = |pick: Pick| matches!(run(&[pick]), Err(Error::NotFound(_)));
    assert!(not_found(Pick::world("emblem", "664")), "nothing of it shows in a game");
    assert!(not_found(Pick::world("emblem", "665")), "a hero's item is no emblem");
    assert!(not_found(Pick::world("emblem", "30")), "a courier is no emblem");
    assert!(not_found(Pick::world("emblem", "999")), "no such item");
    assert!(not_found(Pick::hero(AXE, "emblem", "638")), "it is no hero's slot");
    assert!(not_found(Pick::world("courier", "638")), "and an emblem is no courier");
    assert!(matches!(run(&[Pick::world("emblem", "638"), Pick::world("EMBLEM", "663")]), Err(Error::Refused(_))));

    let windows = text.replace('\n', "\r\n");
    let result = patch_items_game(windows.as_bytes(), &[Pick::world("emblem", "638")]).unwrap();
    assert!(!String::from_utf8_lossy(&result.bytes).replace("\r\n", "").contains('\n'), "line breaks stay as they are");
}

#[test]
fn what_is_for_every_hero_goes_to_the_heroes_chosen_for_it() {
    let text = emblems();
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let carriers = |picks: &[Pick], effects_for: &EffectsFor| -> Vec<String> {
        let result = patch_for(&game, text.as_bytes(), picks, &|_, _| true, effects_for).unwrap();
        let after = ItemsGame::parse(&result.bytes).unwrap();
        let has_it = |id: &str| modifiers(&after, id).iter().any(|file| file.contains("t17/hero_effect"));
        game.hero_default_items().into_iter().filter(|(_, item)| has_it(item.id)).map(|(hero, _)| hero.to_string()).collect()
    };
    let emblem = Pick::world("emblem", "638");
    let every = carriers(std::slice::from_ref(&emblem), &EffectsFor::Every);
    assert!(every.len() > 1, "{every:?}");
    let first = every[0].clone();

    assert_eq!(carriers(std::slice::from_ref(&emblem), &EffectsFor::These(vec![first.to_uppercase()])), std::slice::from_ref(&first));
    assert!(carriers(std::slice::from_ref(&emblem), &EffectsFor::Picked).is_empty(), "nothing is picked for a hero");
    let with_a_pick: Vec<Pick> = vec![emblem.clone(), Pick::hero(&first, "weapon", "x")];
    let reach = EffectsFor::Picked;
    assert!(reach.reaches(&first, &with_a_pick) && !reach.reaches(&every[1], &with_a_pick));
    assert!(EffectsFor::Every.reaches("anyone", &[]) && !EffectsFor::These(Vec::new()).reaches(&first, &[]));
}

#[test]
fn effects_of_events_and_an_emblem_picked_with_nothing_for_a_hero_are_known_to_reach_nobody() {
    let emblem = Pick::world("emblem", "638");
    let teleport = Pick::world("fx_teleport", "1");
    let courier = Pick::world("courier", "3");
    let weapon = Pick::hero(AXE, "weapon", "5");
    assert!(is_for_heroes(&emblem) && is_for_heroes(&teleport));
    assert!(!is_for_heroes(&courier) && !is_for_heroes(&weapon), "they show whoever is chosen");
    assert!(!is_for_heroes(&Pick::hero(AXE, "fx_teleport", "1")), "no hero's slot");

    let world_only = [emblem.clone(), teleport.clone(), courier.clone()];
    assert!(reach_nobody(&world_only, &EffectsFor::Picked));
    assert!(!reach_nobody(&[teleport.clone(), weapon.clone()], &EffectsFor::Picked));
    assert!(!reach_nobody(&world_only, &EffectsFor::Every));
    assert!(reach_nobody(&world_only, &EffectsFor::These(Vec::new())), "a list that is empty");
    assert!(!reach_nobody(&world_only, &EffectsFor::These(vec![AXE.to_string()])));
    assert!(!reach_nobody(&[courier], &EffectsFor::Picked));
    assert!(!reach_nobody(&[], &EffectsFor::These(Vec::new())));
}

const PERSONA_TEXT: &str = r##"
"items_game"
{
"prefabs"
{
    "default_item"
    {
        "item_class"  "dota_item_wearable"
        "item_slot"  "weapon"
        "baseitem"  "1"
    }
    "wearable"
    {
        "item_class"  "dota_item_wearable"
        "item_slot"  "weapon"
    }
}
"items"
{
    "1"
    {
        "name"  "Pudge's Hook"
        "prefab"  "default_item"
        "model_player"  "models/pudge/hook.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "2"
    {
        "name"  "Pudge's Back"
        "prefab"  "default_item"
        "item_slot"  "back"
        "model_player"  "models/pudge/back.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "3"
    {
        "name"  "Pudge's Hair"
        "prefab"  "default_item"
        "item_slot"  "head"
        "model_player"  "models/pudge/hair.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "9"
    {
        "name"  "Pudge's Belt"
        "prefab"  "default_item"
        "item_slot"  "belt"
        "model_player"  "models/pudge/belt.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
        "visuals"
        {
            "asset_modifier"
            {
                "type"  "particle_create"
                "modifier"  "particles/pudge/belt.vpcf"
            }
        }
    }
    "4"
    {
        "name"  "Pudge's Base"
        "prefab"  "default_item"
        "item_slot"  "hero_base"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "5"
    {
        "name"  "Pudge's Persona"
        "prefab"  "default_item"
        "item_slot"  "persona_selector"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "6"
    {
        "name"  "Pudge Persona Weapon"
        "prefab"  "default_item"
        "item_slot"  "weapon_persona_1"
        "model_player"  "models/cute/hook.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "7"
    {
        "name"  "Pudge Persona Head"
        "prefab"  "default_item"
        "item_slot"  "head_persona_1"
        "model_player"  "models/cute/hair.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "8"
    {
        "name"  "Pudge Persona Costume"
        "prefab"  "default_item"
        "item_slot"  "armor_persona_1"
        "model_player"  "models/cute/costume.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "20"
    {
        "name"  "The Toy Butcher"
        "prefab"  "wearable"
        "item_slot"  "persona_selector"
        "image_inventory"  "econ/persona/toy_butcher"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
        "visuals"
        {
            "asset_modifier"
            {
                "type"  "persona"
                "persona"  "1"
            }
            "asset_modifier"
            {
                "type"  "entity_model"
                "asset"  "npc_dota_hero_pudge"
                "modifier"  "models/cute/pudge_cute.vmdl"
            }
            "asset_modifier"
            {
                "type"  "sound"
                "asset"  "Hero_Pudge.Attack"
                "modifier"  "Hero_Pudge.Cute.Attack"
            }
        }
    }
    "21"
    {
        "name"  "Fancy Toy Hair"
        "prefab"  "wearable"
        "item_slot"  "head_persona_1"
        "model_player"  "models/cute/fancy_hair.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
    "22"
    {
        "name"  "Toy Hook of Effects"
        "prefab"  "wearable"
        "item_slot"  "weapon_persona_1"
        "model_player"  "models/cute/toy_hook.vmdl"
        "static_attributes"
        {
            "can_equip_as_ability_effects"  "1"
        }
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
        "visuals"
        {
            "asset_modifier"
            {
                "type"  "particle"
                "asset"  "particles/pudge/hook.vpcf"
                "modifier"  "particles/cute/hook.vpcf"
                "apply_when_equipped_in_ability_effects_slot"  "1"
            }
        }
    }
    "23"
    {
        "name"  "A Rusty Hook"
        "prefab"  "wearable"
        "model_player"  "models/pudge/rusty.vmdl"
        "used_by_heroes"
        {
            "npc_dota_hero_pudge"  "1"
        }
    }
}
}
"##;

const PUDGE: &str = "npc_dota_hero_pudge";

#[test]
fn a_persona_is_put_on_the_heroes_own_default_items() {
    let text = crate::items::tests::laid_out(PERSONA_TEXT, "\n");
    let run = |picks: &[Pick]| patch_items_game(text.as_bytes(), picks);
    let persona = Pick::hero(PUDGE, "persona_selector", "20");
    let result = run(std::slice::from_ref(&persona)).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let model = |id: &str| game.item(id).unwrap().model;

    assert_eq!(modifiers(&game, "4"), ["models/cute/pudge_cute.vmdl", "Hero_Pudge.Cute.Attack"]);
    assert!(!text_of(&result.bytes, &game, "4").contains("\"persona\""));
    assert_eq!(model("1"), Some("models/cute/hook.vmdl"));
    assert_eq!(model("3"), Some("models/cute/hair.vmdl"));
    assert_eq!(model("2"), Some("models/cute/costume.vmdl"));
    assert_eq!(model("9"), None);
    let belt_vis = game.item("9").unwrap().block.block("visuals").unwrap();
    assert_eq!(belt_vis.pairs().count(), 1);
    assert_eq!(belt_vis.str("skip_model_combine"), Some(b"1".as_slice()));
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    for id in ["5", "6", "7", "8"] {
        assert_eq!(text_of(&result.bytes, &game, id), text_of(text.as_bytes(), &before, id), "item {id}");
    }
    assert_eq!(result.changes.len(), 1);
    assert_eq!((result.changes[0].slot.as_str(), result.changes[0].default_id.as_str()), ("hero_base", "4"));

    let hair = run(&[persona.clone(), Pick::hero(PUDGE, "head_persona_1", "21")]).unwrap();
    assert_eq!(ItemsGame::parse(&hair.bytes).unwrap().item("3").unwrap().model, Some("models/cute/fancy_hair.vmdl"));
    assert_eq!(hair.changes.len(), 2);
    let effects = run(&[persona.clone(), Pick::hero(PUDGE, "ability_effects_1_persona_1", "22")]).unwrap();
    let effects = ItemsGame::parse(&effects.bytes).unwrap();
    assert!(modifiers(&effects, "1").contains(&"particles/cute/hook.vpcf".to_string()), "on the hero's own hook");

    let baseless = text.replace("\"item_slot\"\t\t\"hero_base\"", "\"item_slot\"\t\t\"costume\"");
    let result = patch_items_game(baseless.as_bytes(), std::slice::from_ref(&persona)).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(modifiers(&game, "5"), ["models/cute/pudge_cute.vmdl", "Hero_Pudge.Cute.Attack"]);
    assert_eq!(game.default_item(Some(PUDGE), "persona_selector").unwrap().id, "5", "still the default of its slot");
    assert_eq!(result.changes[0].slot, "persona_selector");

    assert!(matches!(run(&[persona.clone(), Pick::hero(PUDGE, "weapon", "23")]), Err(Error::Refused(_))));
    assert!(persona_takes_the_place_of("weapon") && persona_takes_the_place_of("HERO_BASE") && persona_takes_the_place_of("ambient_effects"));
    assert!(!persona_takes_the_place_of("ability_effects_1") && !persona_takes_the_place_of("head_persona_1") && !persona_takes_the_place_of("persona_selector"));
}

#[test]
fn picks_are_saved_compactly() {
    let hero = serde_json::to_string(&Pick::hero(AXE, "head", "9500").styled(1)).unwrap();
    assert_eq!(hero, r#"{"hero":"npc_dota_hero_axe","slot":"head","item":"9500","style":1}"#);
    let world = serde_json::to_string(&Pick::world("courier", "10003")).unwrap();
    assert_eq!(world, r#"{"slot":"courier","item":"10003"}"#);
    assert_eq!(serde_json::from_str::<Pick>(&world).unwrap(), Pick::world("courier", "10003"));

    let gem = Pick::world("courier", "10003").with_effect(Some(15));
    let saved = serde_json::to_string(&gem).unwrap();
    assert_eq!(saved, r#"{"slot":"courier","item":"10003","effect":15}"#);
    assert_eq!(serde_json::from_str::<Pick>(&saved).unwrap(), gem);
    let older = r#"{"slot":"courier","item":"10003","effect":15,"color":"unusual_red"}"#;
    assert_eq!(serde_json::from_str::<Pick>(older).unwrap(), gem);
}

#[test]
fn places_read_naturally() {
    assert_eq!(Pick::hero(AXE, "weapon", "9040").place(), "axe's weapon slot");
    assert_eq!(Pick::world("courier", "10003").place(), "the courier slot");
}

fn play(text: &str, picks: &[Pick], exists: &dyn Fn(&str) -> bool) -> Patched {
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let mut prepared = prepare_for(&before, text.as_bytes(), picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, exists).unwrap();
    prepared.finish(&before, text.as_bytes(), false).unwrap().0
}

fn placed(picks: &[Pick]) -> Patched {
    play(SAMPLE, picks, &|_| true)
}

fn with_items(text: &str, items: &[(&str, String)]) -> String {
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    items.iter().fold(text.to_string(), |made, (id, written)| made.replacen(&format!("{{{}}}", text_of(text.as_bytes(), &before, id)), written, 1))
}

fn placed_pair(at: &str, model: &str) -> Placed {
    Placed { at: at.to_string(), model: model.to_string() }
}

#[test]
fn a_picked_model_goes_where_the_default_items_own_is() {
    let result = placed(&vanguard());
    assert_eq!(
        result.placed,
        [
            placed_pair("models/heroes/axe/axe_weapon.vmdl", "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"),
            placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/vanguard_head/vanguard_head.vmdl"),
        ]
    );
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let weapon = game.item("2").unwrap();
    assert_eq!(weapon.model, Some("models/heroes/axe/axe_weapon.vmdl"), "the default names its own model again");
    assert_eq!(weapon.block.str("item_name").unwrap(), b"#DOTA_Item_Axe_of_the_Vanguard", "and keeps the rest of the picked item's looks");
    assert!(weapon.block.block("visuals").unwrap().block("asset_modifier0").is_some());
    assert_eq!(game.item("4").unwrap().model, Some("models/heroes/axe/axe_ponytail.vmdl"));
    assert_eq!(game.item("8653").unwrap().model, Some("models/items/axe/vanguard_misc/vanguard_misc.vmdl"));
    assert_eq!(result.changes[0].model.as_deref(), Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));
}

#[test]
fn a_styles_own_model_is_the_one_put_in_place() {
    let result = placed(&[Pick::hero(AXE, "head", "9500").styled(1)]);
    assert_eq!(result.placed, [placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/crested/crested_gold.vmdl")]);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("4").unwrap().model, Some("models/heroes/axe/axe_ponytail.vmdl"));
}

#[test]
fn a_model_the_game_lacks_stays_named_as_it_was() {
    let result = play(SAMPLE, &vanguard(), &|model| !model.contains("vanguard_weapon"));
    assert_eq!(result.placed.len(), 1);
    let game = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(game.item("2").unwrap().model, Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));
}

#[test]
fn a_model_that_two_default_items_name_is_left_alone() {
    let text = SAMPLE.replace("models/heroes/bane/bane_head.vmdl", "models/heroes/axe/axe_ponytail.vmdl");
    let result = play(&text, &vanguard(), &|_| true);
    assert_eq!(result.placed, [placed_pair("models/heroes/axe/axe_weapon.vmdl", "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl")]);
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(after.item("4").unwrap().model, Some("models/items/axe/vanguard_head/vanguard_head.vmdl"));
}

#[test]
fn a_model_swap_for_the_default_does_not_block_a_picked_model_and_is_stripped() {
    let swap = "\"visuals\"\r\n\t\t\t{\r\n\t\t\t\t\"asset_modifier\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"model\"\r\n\t\t\t\t\t\"asset\"\t\t\"models/heroes/axe/axe_weapon.vmdl\"\r\n\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/helm_weapon.vmdl\"\r\n\t\t\t\t}\r\n\t\t\t}\r\n\t\t\t\"price_info\"";
    let text = SAMPLE.replacen("\"price_info\"", swap, 1);
    let result = play(&text, &vanguard(), &|_| true);
    assert_eq!(
        result.placed,
        [
            placed_pair("models/heroes/axe/axe_weapon.vmdl", "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"),
            placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/vanguard_head/vanguard_head.vmdl"),
        ]
    );
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(after.item("2").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));
    assert!(after.item("4").unwrap().visuals_of_type("model", true).is_empty());
}

#[test]
fn a_picked_model_that_another_pick_refits_places_the_refit_model_at_the_default_path() {
    let swap = "\"visuals\"\r\n\t\t\t{\r\n\t\t\t\t\"asset_modifier\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"model\"\r\n\t\t\t\t\t\"asset\"\t\t\"models/items/axe/vanguard_weapon/vanguard_weapon.vmdl\"\r\n\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/vanguard_weapon/refit.vmdl\"\r\n\t\t\t\t}\r\n\t\t\t}\r\n\t\t\t\"price_info\"";
    let text = SAMPLE.replacen("\"price_info\"", swap, 1);
    let result = play(&text, &vanguard(), &|_| true);
    assert_eq!(
        result.placed,
        [
            placed_pair("models/heroes/axe/axe_weapon.vmdl", "models/items/axe/vanguard_weapon/refit.vmdl"),
            placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/vanguard_head/vanguard_head.vmdl"),
        ]
    );
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(after.item("2").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));
    assert!(after.item("4").unwrap().visuals_of_type("model", true).is_empty());
}

#[test]
fn additional_wearable_is_placed_when_default_has_one_and_stripped_otherwise() {
    let text = SAMPLE
        .replace(
            "\"model_player\"\t\t\"models/heroes/axe/axe_weapon.vmdl\"",
            "\"model_player\"\t\t\"models/heroes/axe/axe_weapon.vmdl\"\r\n\t\t\t\"visuals\" { \"asset_modifier0\" { \"type\" \"additional_wearable\" \"asset\" \"models/heroes/axe/axe_weapon_fx.vmdl\" } }",
        )
        .replace(
            "\"model_player\"\t\t\"models/items/axe/vanguard_weapon/vanguard_weapon.vmdl\"",
            "\"model_player\"\t\t\"models/items/axe/vanguard_weapon/vanguard_weapon.vmdl\"\r\n\t\t\t\"visuals\" { \"asset_modifier0\" { \"type\" \"additional_wearable\" \"asset\" \"models/items/axe/vanguard_weapon/vanguard_fx.vmdl\" } }",
        )
        .replace(
            "\"model_player\"\t\t\"models/items/axe/vanguard_head/vanguard_head.vmdl\"",
            "\"model_player\"\t\t\"models/items/axe/vanguard_head/vanguard_head.vmdl\"\r\n\t\t\t\"visuals\" { \"asset_modifier0\" { \"type\" \"additional_wearable\" \"asset\" \"models/items/axe/vanguard_head/extra_error.vmdl\" } }",
        );
    let result = play(&text, &[Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "head", "8910")], &|_| true);
    assert!(result.placed.contains(&placed_pair("models/heroes/axe/axe_weapon_fx.vmdl", "models/items/axe/vanguard_weapon/vanguard_fx.vmdl")));
    let after = ItemsGame::parse(&result.bytes).unwrap();
    let weapon_aw = after.item("2").unwrap().visuals_of_type("additional_wearable", true);
    assert_eq!(weapon_aw.len(), 1);
    assert_eq!(weapon_aw[0].str("asset").unwrap(), b"models/heroes/axe/axe_weapon_fx.vmdl");
    assert!(after.item("4").unwrap().visuals_of_type("additional_wearable", true).is_empty());
}

#[test]
fn persona_auto_activates_from_persona_piece_and_hides_unused_hero_slots_with_empty_model() {
    let belt = r#""model_player"  "models/pudge/belt.vmdl""#;
    let text = crate::items::tests::laid_out(&PERSONA_TEXT.replace(belt, &format!("{belt}\n        \"model_player1\"  \"models/pudge/belt_big.vmdl\"")), "\n");
    let result = play(&text, &[Pick::hero(PUDGE, "head_persona_1", "21")], &|_| true);
    for at in ["models/pudge/belt.vmdl", "models/pudge/belt_big.vmdl"] {
        assert!(result.placed.contains(&placed_pair(at, EMPTY_MODEL)), "unused hero default slot must be hidden with EMPTY_MODEL: {:?}", result.placed);
    }
    let after = ItemsGame::parse(&result.bytes).unwrap();
    for item in after.items() {
        let mark = item.block.block("visuals").and_then(|visuals| visuals.str("skip_model_combine"));
        assert_eq!(mark, Some(b"1".as_slice()), "item {}", item.id);
    }
    assert!(
        result.placed.iter().any(|p| p.at == "models/pudge/hair.vmdl" && p.model == "models/cute/fancy_hair.vmdl"),
        "persona piece must be placed at hero default path: {:?}",
        result.placed
    );
}

#[test]
fn a_first_style_with_a_model_of_its_own_is_worked_in_and_put_in_place() {
    let text = SAMPLE.replace("\"name\"\t\t\"#Style_Plain\"", "\"name\"\t\t\"#Style_Plain\"\r\n\t\t\t\t\t\t\"model_player\"\t\t\"models/items/axe/crested/crested_plain.vmdl\"");
    let result = play(&text, &[Pick::hero(AXE, "head", "9500")], &|_| true);
    assert_eq!(result.changes[0].model.as_deref(), Some("models/items/axe/crested/crested_plain.vmdl"));
    assert_eq!(result.placed, [placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/crested/crested_plain.vmdl")]);
    let after = ItemsGame::parse(&result.bytes).unwrap();
    let head = after.item("4").unwrap();
    assert!(head.styles().is_empty(), "the styles are worked in, so the game does not load the style's model by its name");
    assert_eq!(head.model, Some("models/heroes/axe/axe_ponytail.vmdl"));
}

#[test]
fn non_persona_variant_models_do_not_place_empty_model_and_styles_filter_additional_wearables() {
    let text = SAMPLE
        .replace(
            "\"model_player\"\t\t\"models/heroes/axe/axe_weapon.vmdl\"",
            "\"model_player\"\t\t\"models/heroes/axe/axe_weapon.vmdl\"\r\n\t\t\t\"model_player1\"\t\t\"models/heroes/axe/axe_weapon_big.vmdl\"",
        )
        .replace(
            "\"model_player\"\t\t\"models/heroes/axe/axe_ponytail.vmdl\"",
            "\"model_player\"\t\t\"models/heroes/axe/axe_ponytail.vmdl\"\r\n\t\t\t\"visuals\" { \"asset_modifier0\" { \"type\" \"additional_wearable\" \"asset\" \"models/heroes/axe/axe_head_fx.vmdl\" } }",
        )
        .replace(
            "\"model_player\"\t\t\"models/items/axe/vanguard_head/vanguard_head.vmdl\"",
            "\"model_player\"\t\t\"models/items/axe/vanguard_head/vanguard_head.vmdl\"\r\n\t\t\t\"visuals\" { \"asset_modifier0\" { \"type\" \"additional_wearable\" \"asset\" \"models/items/axe/vanguard_head/style1_fx.vmdl\" \"style\" \"1\" } \"asset_modifier1\" { \"type\" \"additional_wearable\" \"asset\" \"models/items/axe/vanguard_head/style0_fx.vmdl\" \"style\" \"0\" } }",
        );
    let result = play(&text, &[Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "head", "8910")], &|_| true);
    assert!(
        !result.placed.iter().any(|p| p.at == "models/heroes/axe/axe_weapon_big.vmdl" && p.model == EMPTY_MODEL),
        "must not place EMPTY_MODEL on non-persona variant keys: {:?}",
        result.placed
    );
    assert!(
        result.placed.contains(&placed_pair("models/heroes/axe/axe_head_fx.vmdl", "models/items/axe/vanguard_head/style0_fx.vmdl")),
        "style-0 additional_wearable must not be stolen by style-1: {:?}",
        result.placed
    );
    let after = ItemsGame::parse(&result.bytes).unwrap();
    let aw = after.item("4").unwrap().visuals_of_type("additional_wearable", true);
    assert_eq!(aw.len(), 1);
    assert_eq!(aw[0].str("asset").unwrap(), b"models/heroes/axe/axe_head_fx.vmdl");

    let without = play(&text, &[Pick::hero(AXE, "head", "9500")], &|_| true);
    assert_eq!(
        without.placed,
        [
            placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/crested/crested.vmdl"),
            placed_pair("models/heroes/axe/axe_head_fx.vmdl", EMPTY_MODEL),
        ]
    );
}

#[test]
fn baseless_persona_mirroring_only_copies_valid_asset_modifiers() {
    let raw = PERSONA_TEXT
        .replace("\"item_slot\"  \"hero_base\"", "\"item_slot\"  \"costume\"")
        .replace(
            "\"asset_modifier\"\n            {\n                \"type\"  \"sound\"\n                \"asset\"  \"Hero_Pudge.Attack\"\n                \"modifier\"  \"Hero_Pudge.Cute.Attack\"\n            }",
            "\"styles\"\n            {\n                \"0\"\n                {\n                    \"name\"  \"#Style_0\"\n                }\n            }\n            \"alternate_icons\"\n            {\n                \"1\"\n                {\n                    \"icon_path\"  \"econ/items/pudge/cute\"\n                }\n            }\n            \"asset_modifier_model\"\n            {\n                \"type\"  \"model\"\n                \"asset\"  \"models/pudge/hook.vmdl\"\n                \"modifier\"  \"models/cute/other.vmdl\"\n            }\n            \"asset_modifier_aw\"\n            {\n                \"type\"  \"additional_wearable\"\n                \"asset\"  \"models/cute/aw.vmdl\"\n            }\n            \"asset_modifier_loadout\"\n            {\n                \"type\"  \"particle\"\n                \"modifier\"  \"particles/loadout.vpcf\"\n                \"spawn_in_loadout_only\"  \"1\"\n            }\n            \"asset_modifier_sound\"\n            {\n                \"type\"  \"sound\"\n                \"asset\"  \"Hero_Pudge.Attack\"\n                \"modifier\"  \"Hero_Pudge.Cute.Attack\"\n            }",
        );
    let text = crate::items::tests::laid_out(&raw, "\n");
    let result = patch_items_game(text.as_bytes(), &[Pick::hero(PUDGE, "persona_selector", "20")]).unwrap();
    let game = ItemsGame::parse(&result.bytes).unwrap();
    let visuals = game.item("1").unwrap().block.block("visuals").unwrap();
    assert!(visuals.block("styles").is_none());
    assert!(visuals.block("alternate_icons").is_none());
    assert!(game.item("1").unwrap().visuals_of_type("model", true).is_empty());
    assert!(game.item("1").unwrap().visuals_of_type("additional_wearable", true).is_empty());
    assert_eq!(game.item("1").unwrap().visuals_of_type("sound", true).len(), 1);
    assert!(game.item("1").unwrap().visuals_of_type("particle", true).is_empty());
}

#[test]
fn without_picks_nothing_is_put_in_place() {
    let result = placed(&[]);
    assert!(result.placed.is_empty());
    assert_eq!(result.bytes, SAMPLE.as_bytes());
}

#[test]
fn mixed_case_persona_slot_auto_activates_persona() {
    let text = crate::items::tests::laid_out(PERSONA_TEXT, "\n");
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let prepared = prepare_for(&game, text.as_bytes(), &[Pick::hero(PUDGE, "HEAD_PERSONA_1", "21")], &|_, _| true, &EffectsFor::Every).unwrap();
    assert!(prepared.bare.contains("9"), "unused hero slot is cleared when persona auto-activates");
    let (result, _) = prepared.finish(&game, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&result.bytes).unwrap();
    assert_eq!(after.item("3").unwrap().model, Some("models/cute/fancy_hair.vmdl"));
}

#[test]
fn duplicate_persona_slot_pick_is_refused() {
    let text = crate::items::tests::laid_out(PERSONA_TEXT, "\n");
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let err = patch(&game, text.as_bytes(), &[Pick::hero(PUDGE, "persona_selector", "20"), Pick::hero(PUDGE, "head_persona_1", "21"), Pick::hero(PUDGE, "HEAD_PERSONA_1", "21")]).unwrap_err();
    assert!(matches!(err, Error::Refused(ref msg) if msg.contains("is picked more than once")), "{err:?}");
}

#[test]
fn mismatched_persona_slot_is_refused() {
    let text = crate::items::tests::laid_out(PERSONA_TEXT, "\n");
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let err = patch(&game, text.as_bytes(), &[Pick::hero(PUDGE, "persona_selector", "20"), Pick::hero(PUDGE, "weapon_persona_2", "22")]).unwrap_err();
    assert!(matches!(err, Error::Refused(ref msg) if msg.contains("another persona")), "{err:?}");
}

#[test]
fn what_play_writes_with_models_a_body_and_a_sound_is_this_to_the_byte() {
    let sound_and_body = "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"sound\"\r\n\t\t\t\t\t\"asset\"\t\t\"Hero_Axe.Attack\"\r\n\t\t\t\t\t\"modifier\"\t\t\"Hero_Axe.Attack.Vanguard\"\r\n\t\t\t\t}\r\n\t\t\t\t\"asset_modifier2\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"entity_model\"\r\n\t\t\t\t\t\"asset\"\t\t\"npc_dota_hero_axe\"\r\n\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/bare/axe_bare.vmdl\"\r\n\t\t\t\t}\r\n";
    let text = SAMPLE.replacen(VANGUARD_EFFECT, &format!("{VANGUARD_EFFECT}{sound_and_body}"), 1);
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let hero_model = |hero: &str| (hero == AXE).then(|| "models/heroes/axe/axe.vmdl".to_string());

    let weapon = r##"
        {
            "name"  "Axe's Axe"
            "prefab"  "default_item"
            "used_by_heroes"
            {
                "npc_dota_hero_axe"  "1"
            }
            "image_inventory"  "econ/items/axe/vanguard_weapon"
            "item_name"  "#DOTA_Item_Axe_of_the_Vanguard"
            "model_player"  "models/heroes/axe/axe_weapon.vmdl"
            "portraits"
            {
                "icon"
                {
                    "PortraitFOV"  "50"
                }
            }
            "visuals"
            {
                "skip_model_combine"  "1"
                "asset_modifier0"
                {
                    "type"  "particle_create"
                    "modifier"  "particles/econ/items/axe/vanguard/weapon.vpcf"
                }
                "asset_modifier1"
                {
                    "type"  "sound"
                    "asset"  "Hero_Axe.Attack"
                    "modifier"  "Hero_Axe.Attack.Vanguard"
                }
                "asset_modifier2"
                {
                    "type"  "entity_model"
                    "asset"  "npc_dota_hero_axe"
                    "modifier"  "models/heroes/axe/axe.vmdl"
                }
            }
        }"##;
    let head = r#"
        {
            "name"  "Axe's Hair"
            "prefab"  "default_item"
            "item_slot"  "head"
            "used_by_heroes"
            {
                "npc_dota_hero_axe"  "1"
            }
            "model_player"  "models/heroes/axe/axe_ponytail.vmdl"
            "visuals"
            {
                "skip_model_combine"  "1"
            }
        }"#;
    let written = |item: &str| crate::items::tests::laid_out(item, "\r\n").trim_end().to_string();
    const SKIP: &str = "\t\t\t\t\"skip_model_combine\"\t\t\"1\"\r\n";
    const VISUALS: &str = "\t\t\t\"visuals\"\r\n\t\t\t{\r\n";
    let mut items = vec![("2", written(weapon)), ("4", written(head))];
    for id in ["8653", "9040", "8910", "8907", "8999", "9500"] {
        let own = text_of(text.as_bytes(), &before, id);
        items.push((id, match own.contains(VISUALS) {
            true => format!("{{{}}}", own.replacen(VISUALS, &format!("{VISUALS}{SKIP}"), 1)),
            false => format!("{{{}\r\n{VISUALS}{SKIP}\t\t\t}}\r\n\t\t}}", own.trim_end()),
        }));
    }

    let run = |picks: &[Pick]| {
        let mut prepared = prepare_for(&before, text.as_bytes(), picks, &|_, _| true, &EffectsFor::Every).unwrap();
        let bodies = prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();
        assert_eq!(bodies, [placed_pair("models/heroes/axe/axe.vmdl", "models/items/axe/bare/axe_bare.vmdl")]);
        assert!(!prepared.referenced_files().iter().any(|f| f.starts_with(PRELOAD_PARTICLE_PREFIX)));
        let preload = prepared.preload_particles.clone();
        let (patched, swaps) = prepared.finish(&before, text.as_bytes(), true).unwrap();
        assert_eq!(
            patched.placed,
            [
                placed_pair("models/heroes/axe/axe_weapon.vmdl", "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"),
                placed_pair("models/heroes/axe/axe_ponytail.vmdl", "models/items/axe/vanguard_head/vanguard_head.vmdl"),
            ]
        );
        assert_eq!(swaps, [crate::sounds::Swap { from: "Hero_Axe.Attack".to_string(), to: "Hero_Axe.Attack.Vanguard".to_string() }]);
        assert_eq!(swaps, crate::sounds::swaps(&before, &ItemsGame::parse(&patched.bytes).unwrap()), "the whole file says the same");
        (String::from_utf8(patched.bytes).unwrap(), preload)
    };
    assert_eq!(run(&[Pick::hero(AXE, "weapon", "9040"), Pick::hero(AXE, "head", "8910")]), (with_items(&text, &items), Vec::new()));

    let effect = "\t\t\t\t\"asset_modifier\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"particle_create\"\r\n\t\t\t\t\t\"modifier\"\t\t\"particles/dme_preload/axe.vpcf\"\r\n\t\t\t\t}\r\n";
    let end = "\t\t\t}\r\n\t\t}";
    items[0].1 = format!("{}{effect}{end}", items[0].1.strip_suffix(end).unwrap());
    let misc = "models/items/axe/vanguard_misc/vanguard_misc.vmdl";
    items[2].1 = items[2].1.replacen(VISUALS, &format!("\t\t\t\"model_player\"\t\t\"{misc}\"\r\n{VISUALS}"), 1);
    let preload = vec![(AXE.to_string(), "particles/dme_preload/axe.vpcf".to_string(), vec![misc.to_string()])];
    assert_eq!(run(&set_picks(&before, AXE, "armor_of_the_vanguard", 0).unwrap().picks), (with_items(&text, &items), preload));
}

#[test]
fn skip_model_combine_is_injected_on_rewritten_defaults_bare_slots_and_all_items_of_body_swapped_heroes() {
    let body_swap = concat!(
        "\t\t\t\t\"skip_model_combine\"\t\t\"0\"\r\n",
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"entity_model\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"npc_dota_hero_axe\"\r\n\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/bare/axe_bare.vmdl\"\r\n\t\t\t\t}\r\n",
    );
    let text = SAMPLE.replacen(VANGUARD_EFFECT, &format!("{VANGUARD_EFFECT}{body_swap}"), 1);
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let hero_model = |hero: &str| (hero == AXE).then(|| "models/heroes/axe/axe.vmdl".to_string());

    let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::hero(AXE, "weapon", "9040")], &|_, _| true, &EffectsFor::Every).unwrap();
    let bodies = prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();
    assert_eq!(bodies.len(), 1);
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();

    for axe_id in ["2", "4", "8653", "9040", "8910", "8907", "8999", "9500"] {
        let vis = after.item(axe_id).unwrap().block.block("visuals").unwrap_or_else(|| panic!("item {axe_id} missing visuals"));
        let skips: Vec<_> = vis.pairs().filter(|p| is(p.key, "skip_model_combine")).collect();
        assert_eq!(skips.len(), 1, "item {axe_id} must have exactly one skip_model_combine");
        assert_eq!(skips[0].value.as_str(), Some(b"1".as_slice()), "item {axe_id} must set skip_model_combine 1");
    }
    assert_eq!(text_of(&patched.bytes, &after, "30"), text_of(text.as_bytes(), &before, "30"), "unswapped hero Bane stays untouched");
    assert_eq!(text_of(&patched.bytes, &after, "595"), text_of(text.as_bytes(), &before, "595"), "world courier stays untouched");

    let already_one = SAMPLE.replacen(VANGUARD_EFFECT, &format!("{VANGUARD_EFFECT}\t\t\t\t\"skip_model_combine\"\t\t\"1\"\r\n"), 1);
    let once = patch_items_game(already_one.as_bytes(), &[Pick::hero(AXE, "weapon", "9040")]).unwrap();
    let after_once = ItemsGame::parse(&once.bytes).unwrap();
    let skips = after_once.item("2").unwrap().block.block("visuals").unwrap().pairs().filter(|p| is(p.key, "skip_model_combine")).count();
    assert_eq!(skips, 1);
}

#[test]
fn server_only_and_unprecached_modifiers_are_stripped_from_rewritten_defaults_and_ability_effects() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Hero Weapon" "prefab" "default_item" "model_player" "models/heroes/axe/axe_weapon.vmdl" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
    "2"
    {
        "name" "Arcana Weapon"
        "prefab" "wearable"
        "model_player" "models/items/axe/arcana.vmdl"
        "particle_snapshot" "particles/models/items/axe/arcana.vsnap"
        "static_attributes" { "can_equip_as_ability_effects" "2" }
        "used_by_heroes" { "npc_dota_hero_axe" "1" }
        "visuals"
        {
            "skip_model_combine" "0"
            "asset_modifier0" { "type" "portrait_background_model" "asset" "models/heroes/pedestal/arcana.vmdl" }
            "asset_modifier1" { "type" "pet" "asset" "models/pets/wolf/wolf.vmdl" }
            "asset_modifier2" { "type" "hex_model" "asset" "hex" "modifier" "models/items/hex/duck.vmdl" "apply_when_equipped_in_ability_effects_slot" "2" }
            "asset_modifier3" { "type" "model_skin_remap" "asset" "models/items/wr/arcana.vmdl" }
            "asset_modifier4" { "type" "buff_modifier" "modifier" "modifier_arcana_buff" }
            "asset_modifier5" { "type" "custom_kill_effect" "asset" "kill" "modifier" "modifier_kill_fx" "apply_when_equipped_in_ability_effects_slot" "2" }
            "asset_modifier6" { "type" "mvp_map_override" "modifier" "maps/scenes/mvp/mvp_qop.vmap" }
            "asset_modifier7" { "type" "rubick_arcana" "modifier" "1" }
            "asset_modifier8" { "type" "rubick_arcana_follower" "modifier" "1" }
            "asset_modifier9" { "type" "particle_snapshot" "asset" "particles/a.vsnap" "modifier" "particles/b.vsnap" }
            "asset_modifier10" { "type" "particle_create" "asset" "models/items/windrunner/wr_arcana_base.vmdl" "modifier" "particles/zinogre_refit.vpcf" }
            "asset_modifier11" { "type" "particle_create" "modifier" "particles/zinogre_ambient.vpcf" }
            "asset_modifier12" { "type" "ability_icon" "asset" "axe_call" "modifier" "axe/arcana/call" "apply_when_equipped_in_ability_effects_slot" "2" }
        }
    }
}
}
"##;
    let worn = patch_items_game(text.as_bytes(), &[Pick::hero(AXE, "weapon", "2")]).unwrap();
    let after = ItemsGame::parse(&worn.bytes).unwrap();
    let item = after.item("1").unwrap();
    assert!(item.block.get("particle_snapshot").is_none(), "top-level particle_snapshot must not be copied");
    assert_eq!(item.block.block("visuals").unwrap().str("skip_model_combine"), Some(b"1".as_slice()));
    assert_eq!(
        blocks(&after, "1"),
        [
            "buff_modifier modifier_arcana_buff",
            "create particles/zinogre_ambient.vpcf",
            "ability_icon axe_call -> axe/arcana/call",
        ]
    );

    let fx = patch_items_game(text.as_bytes(), &[Pick::hero(AXE, "ability_effects_2", "2")]).unwrap();
    let after_fx = ItemsGame::parse(&fx.bytes).unwrap();
    assert_eq!(blocks(&after_fx, "1"), ["ability_icon axe_call -> axe/arcana/call"]);
}

#[test]
fn buff_modifier_is_preserved_while_other_nine_stripped_types_are_removed() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Razor Weapon" "prefab" "default_item" "model_player" "models/heroes/razor/razor_weapon.vmdl" "used_by_heroes" { "npc_dota_hero_razor" "1" } }
    "23095"
    {
        "name" "Voidstorm Asylum"
        "prefab" "wearable"
        "model_player" "models/items/razor/razor_arcana/razor_arcana_weapon.vmdl"
        "used_by_heroes" { "npc_dota_hero_razor" "1" }
        "visuals"
        {
            "styles"
            {
                "0" { "name" "#Style0" }
                "1" { "name" "#Style1" }
            }
            "asset_modifier0" { "type" "buff_modifier" "modifier" "modifier_razor_arcana" }
            "asset_modifier1" { "type" "portrait_background_model" "asset" "models/heroes/pedestal/razor.vmdl" }
            "asset_modifier2" { "type" "pet" "asset" "models/pets/wolf/wolf.vmdl" }
            "asset_modifier3" { "type" "hex_model" "asset" "hex" "modifier" "models/items/hex/duck.vmdl" }
            "asset_modifier4" { "type" "model_skin_remap" "asset" "models/items/razor/arcana.vmdl" }
            "asset_modifier5" { "type" "custom_kill_effect" "modifier" "modifier_razor_arcana_kill_effect" }
            "asset_modifier6" { "type" "mvp_map_override" "modifier" "maps/scenes/mvp/mvp_razor.vmap" }
            "asset_modifier7" { "type" "rubick_arcana" "modifier" "1" }
            "asset_modifier8" { "type" "rubick_arcana_follower" "modifier" "1" }
            "asset_modifier9" { "type" "particle_snapshot" "asset" "particles/a.vsnap" "modifier" "particles/b.vsnap" }
            "asset_modifier10" { "type" "activity" "asset" "ALL" "modifier" "teal" "style" "1" }
        }
    }
}
}
"##;
    const RAZOR: &str = "npc_dota_hero_razor";
    let style0 = patch_items_game(text.as_bytes(), &[Pick::hero(RAZOR, "weapon", "23095")]).unwrap();
    let after0 = ItemsGame::parse(&style0.bytes).unwrap();
    assert_eq!(blocks(&after0, "1"), ["buff_modifier modifier_razor_arcana"]);

    let style1 = patch_items_game(text.as_bytes(), &[Pick::hero(RAZOR, "weapon", "23095").styled(1)]).unwrap();
    let after1 = ItemsGame::parse(&style1.bytes).unwrap();
    assert_eq!(blocks(&after1, "1"), ["buff_modifier modifier_razor_arcana", "activity ALL -> teal"]);
}

#[test]
fn activity_modifiers_on_all_preserve_distinct_modifiers_and_deduplicate_exact_matches() {
    let text = r##"
"items_game"
{
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" "item_slot" "weapon" }
}
"items"
{
    "1" { "name" "Pudge Hook" "prefab" "default_item" "model_player" "models/heroes/pudge/hook.vmdl" "used_by_heroes" { "npc_dota_hero_pudge" "1" } }
    "2"
    {
        "name" "Arcana Hook"
        "prefab" "wearable"
        "model_player" "models/items/pudge/arcana_hook.vmdl"
        "used_by_heroes" { "npc_dota_hero_pudge" "1" }
        "visuals"
        {
            "asset_modifier0" { "type" "activity" "asset" "ALL" "modifier" "arcana" }
            "asset_modifier1" { "type" "activity" "asset" "ALL" "modifier" "dualwield" }
        }
    }
    "3"
    {
        "name" "Whalehook"
        "prefab" "wearable"
        "model_player" "models/items/pudge/whalehook.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "1" }
        "used_by_heroes" { "npc_dota_hero_pudge" "1" }
        "visuals"
        {
            "asset_modifier0" { "type" "activity" "asset" "ALL" "modifier" "whalehook" "apply_when_equipped_in_ability_effects_slot" "1" }
            "asset_modifier1" { "type" "particle" "asset" "particles/pudge/hook.vpcf" "modifier" "particles/pudge/whalehook.vpcf" "apply_when_equipped_in_ability_effects_slot" "1" }
        }
    }
    "4"
    {
        "name" "Duplicate Activity Effects"
        "prefab" "wearable"
        "model_player" "models/items/pudge/dup_hook.vmdl"
        "static_attributes" { "can_equip_as_ability_effects" "2" }
        "used_by_heroes" { "npc_dota_hero_pudge" "1" }
        "visuals"
        {
            "asset_modifier0" { "type" "activity" "asset" "ALL" "modifier" "ARCANA" "apply_when_equipped_in_ability_effects_slot" "2" }
            "asset_modifier1" { "type" "activity" "asset" "ALL" "modifier" "ti9" "apply_when_equipped_in_ability_effects_slot" "2" }
        }
    }
}
}
"##;
    let distinct = patch_items_game(
        text.as_bytes(),
        &[Pick::hero(PUDGE, "weapon", "2"), Pick::hero(PUDGE, "ability_effects_1", "3")],
    )
    .unwrap();
    let after_distinct = ItemsGame::parse(&distinct.bytes).unwrap();
    assert_eq!(
        blocks(&after_distinct, "1"),
        [
            "activity ALL -> arcana",
            "activity ALL -> dualwield",
            "activity ALL -> whalehook",
            "particle particles/pudge/hook.vpcf -> particles/pudge/whalehook.vpcf",
        ]
    );

    let deduped = patch_items_game(
        text.as_bytes(),
        &[Pick::hero(PUDGE, "weapon", "2"), Pick::hero(PUDGE, "ability_effects_2", "4")],
    )
    .unwrap();
    let after_deduped = ItemsGame::parse(&deduped.bytes).unwrap();
    assert_eq!(
        blocks(&after_deduped, "1"),
        [
            "activity ALL -> dualwield",
            "activity ALL -> ARCANA",
            "activity ALL -> ti9",
        ]
    );
}

#[test]
fn auto_style_rule_unplaced_style_models_are_stripped_during_placement() {
    let before = ItemsGame::parse(SWITCHING.as_bytes()).unwrap();
    let mut prepared = prepare_for(&before, SWITCHING.as_bytes(), &[Pick::hero(TROLL, "head", "12")], &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
    let (patched, _) = prepared.finish(&before, SWITCHING.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    let head = after.item("2").unwrap();
    assert!(head.switches_styles_itself(), "auto_style_rule switching is preserved");
    assert_eq!(head.styles().len(), 2);
    for style in head.styles() {
        assert!(style.block.get("model_player").is_none(), "unplaced styles.{}.model_player must be stripped", style.index);
    }
}

#[test]
fn persona_preserves_ambient_effects_and_emblem_carrier_avoids_bare_slots() {
    let with_ambient = PERSONA_TEXT
        .replace(
            "\"prefabs\"\n{",
            "\"player_loadout_slots\" { \"0\" \"emblem\" }\n\"prefabs\"\n{",
        )
        .replace(
            "\"4\"\n    {",
            concat!(
                "\"10\"\n    {\n",
                "        \"name\"  \"Pudge's Ambient\"\n",
                "        \"prefab\"  \"default_item\"\n",
                "        \"item_slot\"  \"ambient_effects\"\n",
                "        \"used_by_heroes\" { \"npc_dota_hero_pudge\"  \"1\" }\n",
                "        \"visuals\" { \"asset_modifier\" { \"type\"  \"particle_create\"  \"modifier\"  \"particles/pudge/ambient.vpcf\" } }\n",
                "    }\n",
                "    \"500\"\n    {\n",
                "        \"name\"  \"Hero Emblem\"\n",
                "        \"prefab\"  \"wearable\"\n",
                "        \"item_slot\"  \"emblem\"\n",
                "        \"visuals\" { \"asset_modifier\" { \"type\"  \"particle_create\"  \"modifier\"  \"particles/emblem.vpcf\" } }\n",
                "    }\n",
                "    \"4\"\n    {",
            ),
        );
    let text = crate::items::tests::laid_out(&with_ambient, "\n");
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let picks = [Pick::hero(PUDGE, "persona_selector", "20"), Pick::world("emblem", "500")];
    let prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    let bare = prepared.bare.clone();
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert!(!bare.contains("10"), "ambient_effects must never be marked Plan::bare");
    assert_eq!(blocks(&after, "10"), ["create particles/pudge/ambient.vpcf", "create particles/emblem.vpcf"]);
    assert!(bare.contains("9"));
    assert!(blocks(&after, "9").is_empty());

    let no_ambient = with_ambient.replace("\"item_slot\"  \"ambient_effects\"", "\"item_slot\"  \"taunt\"");
    let text = crate::items::tests::laid_out(&no_ambient, "\n");
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let carriers = emblem_carriers(&before, &picks, &|_, _| true);
    let pudge = carriers.iter().find(|c| c.hero == PUDGE).unwrap();
    assert_ne!(pudge.default.id, "9", "emblem carrier must never land on a bare prop_null slot");
    let patched = patch(&before, text.as_bytes(), &picks).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert!(blocks(&after, "9").is_empty(), "bare slot 9 must not carry the emblem");
    assert!(blocks(&after, pudge.default.id).contains(&"create particles/emblem.vpcf".to_string()));
}

#[test]
fn prepared_rewrites_out_of_order_bodygroup_visibility_and_idle_expression_with_skip_combine() {
    const DK: &str = "npc_dota_hero_dragon_knight";
    let tide_vanilla = "models/heroes/tidehunter/tidehunter.vmdl";
    let tide_arcana = "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl";
    let dk_vanilla = "models/heroes/dragon_knight/dragon_knight_dragon.vmdl";
    let dk_persona = "models/heroes/dragon_knight_persona/dk_persona_dragon.vmdl";

    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "34"
    {{
        "name"      "Tidehunter's Bracer"
        "prefab"    "default_item"
        "item_slot" "arms"
        "model_player" "models/heroes/tidehunter/tidehunter_bracer.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0"
            {{
                "type"      "bodygroup_visibility"
                "asset"     "{tide_arcana}"
                "modifier"  "arm_l"
                "value"     "1"
            }}
        }}
    }}
    "35"
    {{
        "name"      "Tidehunter's Belt"
        "prefab"    "default_item"
        "item_slot" "belt"
        "model_player" "models/heroes/tidehunter/tidehunter_belt.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "skip_model_combine"    "1"
            "asset_modifier0"
            {{
                "type"      "bodygroup_visibility"
                "asset"     "{tide_arcana}"
                "modifier"  "belt"
                "value"     "1"
            }}
        }}
    }}
    "583"
    {{
        "name"      "Tidehunter's Back"
        "prefab"    "default_item"
        "item_slot" "back"
        "model_player" "models/heroes/tidehunter/tidehunter_back.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
    }}
    "748"
    {{
        "name"      "DK Default Dragon"
        "prefab"    "default_item"
        "item_slot" "shapeshift"
        "used_by_heroes" {{ "{DK}" "1" }}
    }}
    "904"
    {{
        "name"      "Tidehunter's Base"
        "prefab"    "default_item"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{TIDE}" "1" }}
    }}
    "2001"
    {{
        "name"      "Tidehunter Arcana Back"
        "prefab"    "wearable"
        "item_slot" "back"
        "model_player" "models/items/tidehunter/arcana_back.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0"
            {{
                "type"      "bodygroup_visibility"
                "asset"     "{tide_arcana}"
                "modifier"  "back"
                "value"     "1"
            }}
        }}
    }}
    "2002"
    {{
        "name"      "Tidehunter Arcana Base"
        "prefab"    "wearable"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0"
            {{
                "type"      "entity_model"
                "asset"     "{TIDE}"
                "modifier"  "{tide_arcana}"
            }}
        }}
    }}
    "2003"
    {{
        "name"      "DK Persona Dragon"
        "prefab"    "wearable"
        "item_slot" "shapeshift"
        "used_by_heroes" {{ "{DK}" "1" }}
        "visuals"
        {{
            "asset_modifier0"
            {{
                "type"      "default_idle_expression"
                "asset"     "{dk_persona}"
                "modifier"  "scenes/dragon_knight/dragon_knight_exp_idle_slyrak_01.vcd"
            }}
            "asset_modifier1"
            {{
                "type"      "default_idle_expression"
                "asset"     "scenes/dragon_knight/dragon_knight_exp_idle_01.vcd"
                "modifier"  "scenes/dragon_knight/dragon_knight_davion_exp_idle_01.vcd"
            }}
            "asset_modifier2"
            {{
                "type"      "hero_model_change"
                "asset"     "{dk_vanilla}"
                "modifier"  "{dk_persona}"
            }}
        }}
    }}
}}
}}
"##
    );

    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let picks = [
        Pick::hero(TIDE, "back", "2001"),
        Pick::hero(TIDE, "hero_base", "2002"),
        Pick::hero(DK, "shapeshift", "2003"),
    ];
    let hero_model = |hero: &str| (hero == TIDE).then(|| tide_vanilla.to_string());

    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    let bodies = prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    assert_eq!(bodies, [placed_pair(tide_vanilla, tide_arcana), placed_pair(dk_vanilla, dk_persona)]);
    assert_eq!(patched.placed, [placed_pair("models/heroes/tidehunter/tidehunter_back.vmdl", "models/items/tidehunter/arcana_back.vmdl")]);

    let after = ItemsGame::parse(&patched.bytes).unwrap();
    for id in ["34", "35", "583"] {
        let item = after.item(id).unwrap();
        let bgv = item.visuals_of_type("bodygroup_visibility", true);
        assert_eq!(bgv.len(), 1, "item {id} keeps its bodygroup_visibility");
        assert_eq!(bgv[0].str("asset").unwrap(), tide_vanilla.as_bytes(), "item {id} rewrites bodygroup_visibility.asset to vanilla body");
        let vis = item.block.block("visuals").unwrap();
        let skips: Vec<_> = vis.pairs().filter(|p| is(p.key, "skip_model_combine")).collect();
        assert_eq!(skips.len(), 1, "item {id} has exactly one skip_model_combine");
        assert_eq!(skips[0].value.as_str(), Some(b"1".as_slice()), "item {id} sets skip_model_combine 1");
    }

    let dk_die = after.item("748").unwrap().visuals_of_type("default_idle_expression", true);
    assert_eq!(dk_die.len(), 2);
    assert_eq!(dk_die[0].str("asset").unwrap(), dk_vanilla.as_bytes(), ".vmdl default_idle_expression rewritten");
    assert_eq!(dk_die[1].str("asset").unwrap(), b"scenes/dragon_knight/dragon_knight_exp_idle_01.vcd", ".vcd entry untouched");

    let other_bgv = after.item("2001").unwrap().visuals_of_type("bodygroup_visibility", true);
    assert_eq!(other_bgv.len(), 1);
    assert_eq!(other_bgv[0].str("asset").unwrap(), tide_vanilla.as_bytes());

    let skip = "            \"skip_model_combine\"\t\t\"1\"\n";
    let visuals = "        \"visuals\"\n        {\n";
    let marked = |id: &str| format!("{{{}}}", text_of(text.as_bytes(), &before, id).replacen(visuals, &format!("{visuals}{skip}"), 1));
    let arcana = format!("\"asset\"     \"{tide_arcana}\"");
    let vanilla = format!("\"asset\"\t\t\"{tide_vanilla}\"");
    let expected = with_items(
        &text,
        &[
            ("34", marked("34").replace(&arcana, &vanilla)),
            ("35", format!("{{{}}}", text_of(text.as_bytes(), &before, "35")).replace(&arcana, &vanilla)),
            (
                "583",
                format!(
                    r##"{{
        "name"      "Tidehunter's Back"
        "prefab"    "default_item"
        "item_slot" "back"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "model_player"		"models/heroes/tidehunter/tidehunter_back.vmdl"
        "visuals"
        {{
            "skip_model_combine"		"1"
            "asset_modifier0"
            {{
                "type"      "bodygroup_visibility"
                "asset"		"{tide_vanilla}"
                "modifier"  "back"
                "value"     "1"
            }}
        }}
    }}"##
                ),
            ),
            (
                "748",
                format!(
                    r##"{{
        "name"      "DK Default Dragon"
        "prefab"    "default_item"
        "item_slot" "shapeshift"
        "used_by_heroes" {{ "{DK}" "1" }}
        "visuals"
        {{
            "skip_model_combine"		"1"
            "asset_modifier0"
            {{
                "type"      "default_idle_expression"
                "asset"		"{dk_vanilla}"
                "modifier"  "scenes/dragon_knight/dragon_knight_exp_idle_slyrak_01.vcd"
            }}
            "asset_modifier1"
            {{
                "type"      "default_idle_expression"
                "asset"     "scenes/dragon_knight/dragon_knight_exp_idle_01.vcd"
                "modifier"  "scenes/dragon_knight/dragon_knight_davion_exp_idle_01.vcd"
            }}
            "asset_modifier2"
            {{
                "type"      "hero_model_change"
                "asset"     "{dk_vanilla}"
                "modifier"		"{dk_vanilla}"
            }}
        }}
    }}"##
                ),
            ),
            (
                "904",
                format!(
                    r##"{{
        "name"      "Tidehunter's Base"
        "prefab"    "default_item"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "skip_model_combine"		"1"
            "asset_modifier0"
            {{
                "type"      "entity_model"
                "asset"     "{TIDE}"
                "modifier"		"{tide_vanilla}"
            }}
        }}
    }}"##
                ),
            ),
            ("2001", marked("2001").replace(&arcana, &vanilla)),
            ("2002", marked("2002")),
            ("2003", marked("2003").replace(&format!("\"asset\"     \"{dk_persona}\""), &format!("\"asset\"\t\t\"{dk_vanilla}\""))),
        ],
    );
    assert_eq!(String::from_utf8(patched.bytes).unwrap(), expected);
}

#[test]
fn rewritten_default_omitting_model_player_hides_vanilla_model_while_keeping_variants_untouched() {
    const VOID: &str = "npc_dota_hero_faceless_void";
    const TINY: &str = "npc_dota_hero_tiny";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "90"
    {{
        "name" "Void Head"
        "prefab" "default_item"
        "item_slot" "head"
        "model_player" "models/heroes/faceless_void/faceless_void_head.vmdl"
        "used_by_heroes" {{ "{VOID}" "1" }}
    }}
    "91"
    {{
        "name" "Void Weapon"
        "prefab" "default_item"
        "item_slot" "weapon"
        "model_player" "models/heroes/faceless_void/faceless_void_weapon.vmdl"
        "used_by_heroes" {{ "{VOID}" "1" }}
    }}
    "18033"
    {{
        "name" "Void Arcana Head"
        "prefab" "wearable"
        "item_slot" "head"
        "used_by_heroes" {{ "{VOID}" "1" }}
        "visuals" {{ "asset_modifier" {{ "type" "particle_create" "modifier" "particles/void_arcana.vpcf" }} }}
    }}
    "18034"
    {{
        "name" "Void Effect Weapon"
        "prefab" "wearable"
        "item_slot" "weapon"
        "model_player" "models/items/void/weapon.vmdl"
        "static_attributes" {{ "can_equip_as_ability_effects" "1" }}
        "used_by_heroes" {{ "{VOID}" "1" }}
        "visuals" {{ "asset_modifier" {{ "type" "particle" "asset" "particles/a.vpcf" "modifier" "particles/b.vpcf" "apply_when_equipped_in_ability_effects_slot" "1" }} }}
    }}
    "400"
    {{
        "name" "Tiny Head"
        "prefab" "default_item"
        "item_slot" "head"
        "model_player" "models/heroes/tiny/tiny_01/tiny_01_head.vmdl"
        "model_player1" "models/heroes/tiny/tiny_02/tiny_02_head.vmdl"
        "used_by_heroes" {{ "{TINY}" "1" }}
    }}
    "401"
    {{
        "name" "Tiny Single-Model Head"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/items/tiny/custom_head.vmdl"
        "used_by_heroes" {{ "{TINY}" "1" }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let picks = [
        Pick::hero(VOID, "head", "18033"),
        Pick::hero(VOID, "ability_effects_1", "18034"),
        Pick::hero(TINY, "head", "401"),
    ];
    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();

    assert!(patched.placed.contains(&placed_pair("models/heroes/faceless_void/faceless_void_head.vmdl", EMPTY_MODEL)));
    assert!(!patched.placed.iter().any(|p| p.at.contains("faceless_void_weapon")));
    assert!(patched.placed.contains(&placed_pair("models/heroes/tiny/tiny_01/tiny_01_head.vmdl", "models/items/tiny/custom_head.vmdl")));
    assert!(!patched.placed.iter().any(|p| p.at.contains("tiny_02_head")));
}

#[test]
fn each_model_key_of_a_piece_goes_to_the_defaults_own_and_is_checked_there() {
    const TINY: &str = "npc_dota_hero_tiny";
    const KEYS: [&str; 4] = ["model_player", "model_player1", "model_player2", "model_player3"];
    let keys = |of: &str| -> String { KEYS.iter().enumerate().map(|(i, key)| format!("\"{key}\" \"models/{of}{i}.vmdl\" ")).collect() };
    let text = format!(
        r##""items_game"
{{
"prefabs" {{ "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }} "wearable" {{ "item_class" "dota_item_wearable" }} }}
"items"
{{
    "400" {{ "name" "Tiny Head" "prefab" "default_item" "item_slot" "head" {} "used_by_heroes" {{ "{TINY}" "1" }} }}
    "401" {{ "name" "Head" "prefab" "wearable" "item_slot" "head" {} "used_by_heroes" {{ "{TINY}" "1" }}
        "visuals" {{ "asset_modifier" {{ "type" "model" "asset" "models/arms.vmdl" "modifier" "models/refit.vmdl" }} }} }}
    "402" {{ "name" "Tiny Arms" "prefab" "default_item" "item_slot" "arms" "model_player" "models/arms.vmdl" "used_by_heroes" {{ "{TINY}" "1" }} }}
}}
}}"##,
        keys("own"),
        keys("picked")
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let ready = || {
        let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::hero(TINY, "head", "401")], &|_, _| true, &EffectsFor::Every).unwrap();
        prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
        prepared
    };
    let prepared = ready();
    let mut wanted: Vec<Placed> = (0..4).map(|i| placed_pair(&format!("models/own{i}.vmdl"), &format!("models/picked{i}.vmdl"))).collect();
    wanted.push(placed_pair("models/arms.vmdl", "models/refit.vmdl"));
    assert_eq!(prepared.placed, wanted);
    assert_eq!(prepared.places, KEYS.map(|key| ("400".to_string(), key)));
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    for (i, key) in KEYS.iter().enumerate() {
        assert_eq!(after.item("400").unwrap().block.str(key), Some(format!("models/own{i}.vmdl").as_bytes()));
        if i > 0 {
            let mut wrong = ready();
            let edit = wrong.edits.iter_mut().find(|edit| edit.id == "400").unwrap();
            edit.content = String::from_utf8(edit.content.clone()).unwrap().replace(&format!("own{i}"), &format!("picked{i}")).into_bytes();
            let error = wrong.finish(&before, text.as_bytes(), false).err().unwrap().to_string();
            assert!(error.contains("item 400 does not name its default model"), "{key}: {error}");
        }
    }
}

#[test]
fn a_piece_that_is_put_where_the_heros_body_is_keeps_the_place() {
    let body = "Models/Heroes/Axe/Axe.vmdl";
    let text = format!(
        r##""items_game"
{{
"prefabs" {{ "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }} "wearable" {{ "item_class" "dota_item_wearable" }} }}
"items"
{{
    "1" {{ "name" "Own" "prefab" "default_item" "item_slot" "weapon" "model_player" "{body}" "used_by_heroes" {{ "{AXE}" "1" }} }}
    "2" {{ "name" "Piece" "prefab" "wearable" "item_slot" "weapon" "model_player" "models/items/axe/piece.vmdl" "used_by_heroes" {{ "{AXE}" "1" }}
        "visuals" {{ "asset_modifier" {{ "type" "entity_model" "asset" "{AXE}" "modifier" "models/items/axe/bare.vmdl" }} }} }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::hero(AXE, "weapon", "2")], &|_, _| true, &EffectsFor::Every).unwrap();
    let hero_model = |_: &str| Some(body.to_ascii_lowercase());
    assert_eq!(prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap(), []);
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    assert_eq!(patched.placed, [placed_pair(body, "models/items/axe/piece.vmdl")]);
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert!(!text_of(&patched.bytes, &after, "1").contains("bare.vmdl"), "the body that is not there is not asked for");
}

#[test]
fn persona_preserves_non_effects_ability_slot_like_pugna_nether_ward() {
    const PUGNA: &str = "npc_dota_hero_pugna";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "1" {{ "name" "Pugna Weapon" "prefab" "default_item" "item_slot" "weapon" "model_player" "models/heroes/pugna/weapon.vmdl" "used_by_heroes" {{ "{PUGNA}" "1" }} }}
    "2" {{ "name" "Pugna Ward" "prefab" "default_item" "item_slot" "ability3" "used_by_heroes" {{ "{PUGNA}" "1" }} }}
    "3" {{ "name" "Pugna Persona Selector" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" {{ "{PUGNA}" "1" }} }}
    "4" {{ "name" "Automaton Pugna Weapon" "prefab" "default_item" "item_slot" "weapon_persona_1" "model_player" "models/items/pugna/auto_weapon.vmdl" "used_by_heroes" {{ "{PUGNA}" "1" }} }}
    "33973"
    {{
        "name" "Automaton Pugna Ward"
        "prefab" "default_item"
        "item_slot" "ability3_persona_1"
        "used_by_heroes" {{ "{PUGNA}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "entity_model" "asset" "npc_dota_pugna_nether_ward" "modifier" "models/items/pugna/pugna_carnival_ward.vmdl" }} }}
    }}
    "33977"
    {{
        "name" "Automaton Pugna"
        "prefab" "wearable"
        "item_slot" "persona_selector"
        "used_by_heroes" {{ "{PUGNA}" "1" }}
        "visuals" {{ "asset_modifier" {{ "type" "persona" "persona" "1" }} }}
    }}
    "33999"
    {{
        "name" "Custom Normal Ward"
        "prefab" "wearable"
        "item_slot" "ability3"
        "used_by_heroes" {{ "{PUGNA}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "entity_model" "asset" "npc_dota_pugna_nether_ward" "modifier" "models/items/pugna/other_ward.vmdl" }} }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let patched = patch(&before, text.as_bytes(), &[Pick::hero(PUGNA, "persona_selector", "33977")]).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    let ward_mods = after.item("2").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(ward_mods.len(), 1);
    assert_eq!(ward_mods[0].str("modifier").unwrap(), b"models/items/pugna/pugna_carnival_ward.vmdl");

    let patched_override = patch(
        &before,
        text.as_bytes(),
        &[Pick::hero(PUGNA, "persona_selector", "33977"), Pick::hero(PUGNA, "ability3", "33999")],
    )
    .unwrap();
    let after_override = ItemsGame::parse(&patched_override.bytes).unwrap();
    let ward_mods = after_override.item("2").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(ward_mods[0].str("modifier").unwrap(), b"models/items/pugna/other_ward.vmdl");
}

#[test]
fn top_level_styles_are_not_copied_malformed_visual_styles_are_sanitized_and_bake_preserves_body_groups_and_scale() {
    const DK: &str = "npc_dota_hero_dragon_knight";
    let text = format!(
        r##""items_game"
{{
"player_loadout_slots" {{ "0" "courier" }}
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
    "courier" {{ "item_slot" "courier" }}
}}
"items"
{{
    "1" {{ "name" "DK Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{DK}" "1" "stray_key" "1" }} }}
    "2" {{ "name" "DK Dragon" "prefab" "default_item" "item_slot" "shapeshift" "used_by_heroes" {{ "{DK}" "1" }} }}
    "3" {{ "name" "ES Arms" "prefab" "default_item" "item_slot" "arms" "used_by_heroes" {{ "{ES}" "1" }} }}
    "595" {{ "name" "Default Courier" "prefab" "courier" "baseitem" "1" }}
    "6742"
    {{
        "name" "Top-Level Styles Head"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/items/dk/head.vmdl"
        "styles" {{ "0" {{ "model_player" "models/bad/s0.vmdl" }} }}
        "used_by_heroes" {{ "{DK}" "1" }}
    }}
    "29655"
    {{
        "name" "Malformed Styles Helm"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/items/dk/helm.vmdl"
        "used_by_heroes" {{ "{DK}" "1" }}
        "visuals"
        {{
            "styles"
            {{
                "0" {{ "skin" "3" }}
                "q" {{ "skin" "4" }}
                "2" {{ "skin" "5" }}
            }}
            "asset_modifier0" {{ "type" "particle_create" "modifier" "particles/s0.vpcf" "style" "0" }}
            "asset_modifier1" {{ "type" "particle_create" "modifier" "particles/s1.vpcf" "style" "1" }}
            "asset_modifier2" {{ "type" "particle_create" "modifier" "particles/s2.vpcf" "style" "2" }}
        }}
    }}
    "31375"
    {{
        "name" "Rathalos Dragon Form"
        "prefab" "wearable"
        "item_slot" "shapeshift"
        "used_by_heroes" {{ "{DK}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "hero_model_change" "asset" "models/heroes/dragon_knight/dragon_knight_dragon.vmdl" "modifier" "models/items/dk/rathalos.vmdl" }}
            "styles" {{ "1" {{ "skin" "3" }} "2" {{ "skin" "1" }} "3" {{ "skin" "2" }} }}
        }}
    }}
    "14692"
    {{
        "name" "Nishai Pauldrons"
        "prefab" "wearable"
        "item_slot" "arms"
        "model_player" "models/items/es/arms.vmdl"
        "used_by_heroes" {{ "{ES}" "1" }}
        "visuals"
        {{
            "styles"
            {{
                "0" {{ "name" "#S0" "skin" "0" "body_groups" {{ "bracer" "1" }} }}
                "1" {{ "name" "#S1" "skin" "0" "body_groups" {{ "bracer" "0" }} }}
            }}
        }}
    }}
    "10450"
    {{
        "name" "Squawkins"
        "prefab" "courier"
        "visuals"
        {{
            "styles"
            {{
                "0" {{ "name" "#S0" "skin" "0" }}
                "1" {{ "name" "#S1" "skin" "1" "entity_scale_flying" "0.900000" }}
            }}
        }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();

    let p_top = patch(&before, text.as_bytes(), &[Pick::hero(DK, "head", "6742")]).unwrap();
    let g_top = ItemsGame::parse(&p_top.bytes).unwrap();
    assert!(g_top.item("1").unwrap().block.get("styles").is_none(), "top-level styles must not be copied");

    let p_mal = patch(
        &before,
        text.as_bytes(),
        &[
            Pick::hero(DK, "head", "29655"),
            Pick::hero(DK, "shapeshift", "31375"),
            Pick::hero(ES, "arms", "14692").styled(1),
            Pick::world("courier", "10450").styled(1),
        ],
    )
    .unwrap();
    let g_mal = ItemsGame::parse(&p_mal.bytes).unwrap();

    let helm_vis = g_mal.item("1").unwrap().block.block("visuals").unwrap();
    assert!(helm_vis.get("styles").is_none(), "malformed styles block must be stripped");
    assert_eq!(helm_vis.str("skin"), Some(b"3".as_slice()), "styles.0 skin must be applied");
    assert_eq!(blocks(&g_mal, "1"), ["create particles/s0.vpcf"], "only style-0 particle remains");

    let dragon_vis = g_mal.item("2").unwrap().block.block("visuals").unwrap();
    assert!(dragon_vis.block("styles").and_then(|s| s.block("3")).is_some(), "dragon-form styles must be kept");

    let es_vis = g_mal.item("3").unwrap().block.block("visuals").unwrap();
    assert!(es_vis.get("styles").is_none());
    assert_eq!(es_vis.block("body_groups").and_then(|bg| bg.str("bracer")), Some(b"0".as_slice()));

    let courier_vis = g_mal.item("595").unwrap().block.block("visuals").unwrap();
    assert!(courier_vis.get("styles").is_none());
    assert_eq!(courier_vis.str("entity_scale_flying"), Some(b"0.900000".as_slice()));
}

#[test]
fn place_models_and_bodies_refreshes_change_files_and_only_queries_touched_heroes() {
    use std::cell::RefCell;

    let refit = concat!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"model\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"models/items/axe/stale_refit_src.vmdl\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/stale_refit_dst.vmdl\"\r\n\t\t\t\t}\r\n",
    );
    let text = SAMPLE.replacen(VANGUARD_EFFECT, &format!("{VANGUARD_EFFECT}{refit}"), 1);
    let before = ItemsGame::parse(text.as_bytes()).unwrap();

    let queried: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::hero(AXE, "weapon", "9040")], &|_, _| true, &EffectsFor::Every).unwrap();
    assert!(prepared.changes[0].files.iter().any(|f| f.contains("stale_refit_dst")));
    prepared
        .place_models_and_bodies(
            &before,
            &|hero| {
                queried.borrow_mut().push(hero.to_string());
                None
            },
            &|_| None,
            &|_| true,
        )
        .unwrap();
    let queried = queried.into_inner();
    assert_eq!(queried, [AXE], "only touched heroes are queried, never untouched heroes or Tiny variants");
    assert!(
        !prepared.changes[0].files.iter().any(|f| f.contains("stale_refit")),
        "stripped refit paths must be removed from Change::files post-placement: {:?}",
        prepared.changes[0].files
    );
    assert!(prepared.changes[0].files.iter().any(|f| f.contains("vanguard_weapon.vmdl")));
    assert!(prepared.changes[0].files.iter().any(|f| f.contains("weapon.vpcf")));
}

#[test]
fn required_arcana_level_and_arcana_auto_style_body_groups_resolve_at_build_time() {
    const FV: &str = "npc_dota_hero_faceless_void";
    let text = format!(
        r##""items_game"
{{
	"prefabs"
	{{
		"default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
		"wearable" {{ "item_class" "dota_item_wearable" }}
	}}
	"items"
	{{
		"1" {{ "name" "ES Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{ES}" "1" }} }}
		"2" {{ "name" "ES Arms" "prefab" "default_item" "item_slot" "arms" "used_by_heroes" {{ "{ES}" "1" }} }}
		"3" {{ "name" "FV Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{FV}" "1" }} }}
		"4" {{ "name" "FV Shoulder" "prefab" "default_item" "item_slot" "shoulder" "used_by_heroes" {{ "{FV}" "1" }} }}
		"12692"
		{{
			"name" "Planetfall"
			"prefab" "wearable"
			"item_slot" "head"
			"used_by_heroes" {{ "{ES}" "1" }}
			"visuals"
			{{
				"styles"
				{{
					"0" {{ "name" "Celestial" }}
					"1" {{ "name" "Burning" }}
				}}
				"asset_modifier0" {{ "type" "arcana_level" "level" "1" "style" "0" }}
				"asset_modifier1" {{ "type" "arcana_level" "level" "2" "style" "1" }}
			}}
		}}
		"9735"
		{{
			"name" "Might of the Minotaur"
			"prefab" "wearable"
			"item_slot" "arms"
			"used_by_heroes" {{ "{ES}" "1" }}
			"visuals"
			{{
				"asset_modifier0" {{ "type" "particle_create" "modifier" "particles/es_arms_lvl0.vpcf" "required_arcana_level" "0" }}
				"asset_modifier1" {{ "type" "particle_create" "modifier" "particles/es_arms_right_only_lvl1.vpcf" "required_arcana_level" "1" }}
			}}
		}}
		"18249"
		{{
			"name" "Pallbringer"
			"prefab" "wearable"
			"item_slot" "arms"
			"used_by_heroes" {{ "{ES}" "1" }}
			"visuals"
			{{
				"styles"
				{{
					"0"
					{{
						"name" "Normal"
						"skin" "0"
						"auto_style_rule" "arcana_level == 0"
						"body_groups" {{ "bracer" "1" }}
					}}
					"1"
					{{
						"name" "Arcana"
						"skin" "0"
						"auto_style_rule" "arcana_level > 0"
						"body_groups" {{ "bracer" "0" }}
					}}
				}}
				"asset_modifier0" {{ "type" "particle_create" "modifier" "particles/es_pallbringer_ambient.vpcf" }}
			}}
		}}
		"18033"
		{{
			"name" "Claszian Apostasy"
			"prefab" "wearable"
			"item_slot" "head"
			"used_by_heroes" {{ "{FV}" "1" }}
			"visuals"
			{{
				"styles"
				{{
					"0" {{ "name" "Style 0" }}
					"1" {{ "name" "Style 1" }}
				}}
				"asset_modifier0" {{ "type" "arcana_level" "level" "1" "style" "0" }}
				"asset_modifier1" {{ "type" "arcana_level" "level" "2" "style" "1" }}
			}}
		}}
		"8268"
		{{
			"name" "Jewel of Aeons"
			"prefab" "wearable"
			"item_slot" "shoulder"
			"used_by_heroes" {{ "{FV}" "1" }}
			"visuals"
			{{
				"styles"
				{{
					"0" {{ "skin" "0" }}
					"1" {{ "skin" "1" }}
				}}
				"asset_modifier0" {{ "type" "particle_create" "modifier" "particles/fv_core.vpcf" }}
				"asset_modifier1" {{ "type" "particle_create" "modifier" "particles/fv_s0_lvl0.vpcf" "required_arcana_level" "0" "style" "0" }}
				"asset_modifier2" {{ "type" "particle_create" "modifier" "particles/fv_s0_lvl1.vpcf" "required_arcana_level" "1" "style" "0" }}
				"asset_modifier3" {{ "type" "particle_create" "modifier" "particles/fv_s0_lvl2.vpcf" "required_arcana_level" "2" "style" "0" }}
				"asset_modifier4" {{ "type" "particle_create" "modifier" "particles/fv_s1_lvl0.vpcf" "required_arcana_level" "0" "style" "1" }}
				"asset_modifier5" {{ "type" "particle_create" "modifier" "particles/fv_s1_lvl2.vpcf" "required_arcana_level" "2" "style" "1" }}
			}}
		}}
	}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();

    let p0 = patch(&before, text.as_bytes(), &[Pick::hero(ES, "arms", "9735"), Pick::hero(FV, "shoulder", "8268")]).unwrap();
    let g0 = ItemsGame::parse(&p0.bytes).unwrap();
    assert_eq!(blocks(&g0, "2"), ["create particles/es_arms_lvl0.vpcf"]);
    assert!(!String::from_utf8_lossy(&p0.bytes[g0.item("2").unwrap().block.start()..g0.item("2").unwrap().block.end()]).contains("required_arcana_level"));
    assert_eq!(blocks(&g0, "4"), ["create particles/fv_core.vpcf", "create particles/fv_s0_lvl0.vpcf"]);
    assert!(!String::from_utf8_lossy(&p0.bytes[g0.item("4").unwrap().block.start()..g0.item("4").unwrap().block.end()]).contains("required_arcana_level"));

    let p_bg0 = patch(&before, text.as_bytes(), &[Pick::hero(ES, "arms", "18249")]).unwrap();
    let g_bg0 = ItemsGame::parse(&p_bg0.bytes).unwrap();
    let bg0_vis = g_bg0.item("2").unwrap().block.block("visuals").unwrap();
    assert!(bg0_vis.get("styles").is_none());
    assert_eq!(bg0_vis.block("body_groups").and_then(|bg| bg.str("bracer")), Some(b"1".as_slice()));
    assert_eq!(blocks(&g_bg0, "2"), ["create particles/es_pallbringer_ambient.vpcf"]);

    let p_es2 = patch(&before, text.as_bytes(), &[Pick::hero(ES, "head", "12692").styled(1), Pick::hero(ES, "arms", "9735")]).unwrap();
    let g_es2 = ItemsGame::parse(&p_es2.bytes).unwrap();
    assert_eq!(blocks(&g_es2, "2"), ["create particles/es_arms_right_only_lvl1.vpcf"]);
    assert!(!String::from_utf8_lossy(&p_es2.bytes[g_es2.item("2").unwrap().block.start()..g_es2.item("2").unwrap().block.end()]).contains("required_arcana_level"));

    let p_bg1 = patch(&before, text.as_bytes(), &[Pick::hero(ES, "head", "12692").styled(0), Pick::hero(ES, "arms", "18249")]).unwrap();
    let g_bg1 = ItemsGame::parse(&p_bg1.bytes).unwrap();
    let bg1_vis = g_bg1.item("2").unwrap().block.block("visuals").unwrap();
    assert!(bg1_vis.get("styles").is_none());
    assert_eq!(bg1_vis.block("body_groups").and_then(|bg| bg.str("bracer")), Some(b"0".as_slice()));

    let p_fv1 = patch(&before, text.as_bytes(), &[Pick::hero(FV, "head", "18033").styled(0), Pick::hero(FV, "shoulder", "8268").styled(0)]).unwrap();
    let g_fv1 = ItemsGame::parse(&p_fv1.bytes).unwrap();
    assert_eq!(blocks(&g_fv1, "4"), ["create particles/fv_core.vpcf", "create particles/fv_s0_lvl1.vpcf"]);

    let p_fv_mixed = patch(&before, text.as_bytes(), &[Pick::hero(FV, "head", "18033").styled(0), Pick::hero(FV, "shoulder", "8268").styled(1)]).unwrap();
    assert_eq!(blocks(&ItemsGame::parse(&p_fv_mixed.bytes).unwrap(), "4"), ["create particles/fv_core.vpcf", "create particles/fv_s1_lvl0.vpcf"]);

    let p_fv2 = patch(&before, text.as_bytes(), &[Pick::hero(FV, "head", "18033").styled(1), Pick::hero(FV, "shoulder", "8268").styled(1)]).unwrap();
    let g_fv2 = ItemsGame::parse(&p_fv2.bytes).unwrap();
    assert_eq!(blocks(&g_fv2, "4"), ["create particles/fv_core.vpcf", "create particles/fv_s1_lvl2.vpcf"]);
}

#[test]
fn dead_reftononexistentsystem_and_missing_particle_modifiers_are_stripped() {
    let text = concat!(
        "\"items_game\"\n{\n",
        "\t\"prefabs\" { \"default_item\" { \"item_class\" \"dota_item_wearable\" \"baseitem\" \"1\" } \"wearable\" { \"item_class\" \"dota_item_wearable\" } }\n",
        "\t\"items\"\n\t{\n",
        "\t\t\"1\"\n\t\t{\n\t\t\t\"name\" \"Default Back\"\n\t\t\t\"prefab\" \"default_item\"\n\t\t\t\"item_slot\" \"back\"\n\t\t\t\"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" }\n",
        "\t\t\t\"visuals\"\n\t\t\t{\n\t\t\t\t\"asset_modifier0\" { \"type\" \"particle\" \"asset\" \"particles/vanilla_kept.vpcf\" \"modifier\" \"particles/vanilla_kept_mod.vpcf\" }\n\t\t\t}\n\t\t}\n",
        "\t\t\"5086\"\n\t\t{\n\t\t\t\"name\" \"Span of Black Nihility\"\n\t\t\t\"prefab\" \"wearable\"\n\t\t\t\"item_rarity\" \"immortal\"\n\t\t\t\"item_slot\" \"back\"\n\t\t\t\"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" }\n\t\t\t\"static_attributes\" { \"can_equip_as_ability_effects\" \"1\" }\n",
        "\t\t\t\"visuals\"\n\t\t\t{\n",
        "\t\t\t\t\"asset_modifier0\" { \"type\" \"particle\" \"asset\" \"particles/real_void.vpcf\" \"modifier\" \"particles/real_void_mod.vpcf\" \"apply_when_equipped_in_ability_effects_slot\" \"1\" }\n",
        "\t\t\t\t\"asset_modifier1\" { \"type\" \"particle\" \"asset\" \"particles/reftononexistentsystem/cannotfindremap/void_cast.vpcf\" \"modifier\" \"particles/reftononexistentsystem/cannotfindremap/nihility_void_cast.vpcf\" \"apply_when_equipped_in_ability_effects_slot\" \"1\" }\n",
        "\t\t\t\t\"asset_modifier2\" { \"type\" \"particle\" \"asset\" \"particles/shredder_chakram_hit.vpcf\" \"modifier\" \"particles/missing_tyrian_chakram_hit.vpcf\" }\n",
        "\t\t\t}\n\t\t}\n",
        "\t}\n}\n",
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();

    let patched = patch(&before, text.as_bytes(), &[Pick::hero(AXE, "back", "5086")]).unwrap();
    let after_patch = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(
        blocks(&after_patch, "1"),
        [
            "particle particles/real_void.vpcf -> particles/real_void_mod.vpcf",
            "particle particles/shredder_chakram_hit.vpcf -> particles/missing_tyrian_chakram_hit.vpcf",
        ]
    );

    let placed = play(text, &[Pick::hero(AXE, "back", "5086")], &|path| !path.contains("missing_tyrian"));
    let after_place = ItemsGame::parse(&placed.bytes).unwrap();
    assert_eq!(blocks(&after_place, "1"), ["particle particles/real_void.vpcf -> particles/real_void_mod.vpcf"]);

    let eff = play(text, &[Pick::hero(AXE, "ability_effects_1", "5086")], &|path| path.contains("real_void_mod"));
    let after_eff = ItemsGame::parse(&eff.bytes).unwrap();
    assert_eq!(
        blocks(&after_eff, "1"),
        [
            "particle particles/vanilla_kept.vpcf -> particles/vanilla_kept_mod.vpcf",
            "particle particles/real_void.vpcf -> particles/real_void_mod.vpcf",
        ]
    );
}

#[test]
fn mekanism_event_mirrors_to_subtle_and_ti10_teleport_lvl1_applies_cleanly() {
    let text = concat!(
        "\"items_game\"\n{\n",
        "\t\"prefabs\" { \"default_item\" { \"item_class\" \"dota_item_wearable\" \"item_slot\" \"weapon\" \"baseitem\" \"1\" } \"tool\" { \"item_class\" \"tool\" \"item_slot\" \"none\" } }\n",
        "\t\"items\"\n\t{\n",
        "\t\t\"1\" { \"name\" \"Axe's Axe\" \"prefab\" \"default_item\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"17534\"\n\t\t{\n\t\t\t\"name\" \"TI10 Effects\"\n\t\t\t\"prefab\" \"tool\"\n\t\t\t\"item_class\" \"dota_item_wearable\"\n",
        "\t\t\t\"visuals\"\n\t\t\t{\n",
        "\t\t\t\t\"asset_modifier0\" { \"type\" \"particle\" \"asset\" \"particles/items2_fx/teleport_start.vpcf\" \"modifier\" \"particles/econ/events/ti10/teleport/teleport_start_ti10.vpcf\" \"criteria\" \"isbetween( effects_mask, 1, 1, 3, 5 )\" }\n",
        "\t\t\t\t\"asset_modifier1\" { \"type\" \"particle\" \"asset\" \"particles/items2_fx/teleport_end.vpcf\" \"modifier\" \"particles/econ/events/ti10/teleport/teleport_end_ti10.vpcf\" \"criteria\" \"isbetween( effects_mask, 1, 1, 3, 5 )\" }\n",
        "\t\t\t\t\"asset_modifier2\" { \"type\" \"particle\" \"asset\" \"particles/items2_fx/mekanism.vpcf\" \"modifier\" \"particles/econ/events/ti10/mekanism_ti10.vpcf\" \"criteria\" \"isbetween( effects_mask, 1, 1, 8, 9 )\" }\n",
        "\t\t\t\t\"asset_modifier3\" { \"type\" \"particle\" \"asset\" \"particles/items2_fx/mekanism_recipient.vpcf\" \"modifier\" \"particles/econ/events/ti10/mekanism_recipient_ti10.vpcf\" \"criteria\" \"isbetween( effects_mask, 1, 1, 8, 9 )\" }\n",
        "\t\t\t}\n\t\t}\n",
        "\t}\n}\n",
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let picks = [Pick::world("fx_teleport", "17534"), Pick::world("fx_mekansm", "17534")];
    let patched = patch(&before, text.as_bytes(), &picks).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(
        blocks(&after, "1"),
        [
            "particle particles/items2_fx/mekanism.vpcf -> particles/econ/events/ti10/mekanism_ti10.vpcf",
            "particle particles/items2_fx/mekanism_recipient.vpcf -> particles/econ/events/ti10/mekanism_recipient_ti10.vpcf",
            "particle particles/items2_fx/mekanism_recipient_subtle.vpcf -> particles/econ/events/ti10/mekanism_recipient_ti10.vpcf",
            "particle particles/items2_fx/teleport_start.vpcf -> particles/econ/events/ti10/teleport/teleport_start_ti10_lvl1.vpcf",
            "particle particles/items2_fx/teleport_end.vpcf -> particles/econ/events/ti10/teleport/teleport_end_ti10.vpcf",
        ]
    );
    assert!(patched.changes[0].files.iter().any(|f| f.ends_with("teleport_start_ti10_lvl1.vpcf")));
    assert!(patched.changes[1].files.iter().any(|f| f.ends_with("mekanism_recipient_subtle.vpcf")));
}

#[test]
fn hero_effect_picks_binary_aware_carrier_respects_personas_and_deduplicates() {
    let text = concat!(
        "\"items_game\"\n{\n",
        "\t\"attribute_controlled_attached_particles\"\n\t{\n",
        "\t\t\"15\" { \"system\" \"particles/econ/courier/courier_trail_01/courier_trail_01.vpcf\" }\n",
        "\t\t\"826\" { \"system\" \"particles/econ/seasonal/frostbloom.vpcf\" }\n",
        "\t}\n",
        "\t\"prefabs\"\n\t{\n",
        "\t\t\"default_item\" { \"item_class\" \"dota_item_wearable\" \"item_slot\" \"weapon\" \"baseitem\" \"1\" }\n",
        "\t\t\"wearable\" { \"item_class\" \"dota_item_wearable\" \"item_slot\" \"weapon\" }\n",
        "\t}\n",
        "\t\"items\"\n\t{\n",
        "\t\t\"1\" { \"name\" \"Axe Ambient\" \"prefab\" \"default_item\" \"item_slot\" \"ambient_effects\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"2\" { \"name\" \"Axe Belt\" \"prefab\" \"default_item\" \"item_slot\" \"belt\" \"model_player\" \"models/heroes/axe/belt.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"3\" { \"name\" \"Axe Weapon\" \"prefab\" \"default_item\" \"item_slot\" \"weapon\" \"model_player\" \"models/heroes/axe/weapon.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"4\" { \"name\" \"Axe Head\" \"prefab\" \"default_item\" \"item_slot\" \"head\" \"model_player\" \"models/heroes/axe/head.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"20\" { \"name\" \"Fancy Head\" \"prefab\" \"wearable\" \"item_slot\" \"head\" \"model_player\" \"models/items/axe/fancy_head.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"10\" { \"name\" \"Wisp Ambient\" \"prefab\" \"default_item\" \"item_slot\" \"ambient_effects\" \"used_by_heroes\" { \"npc_dota_hero_wisp\" \"1\" } }\n",
        "\t\t\"30\" { \"name\" \"Pudge Weapon\" \"prefab\" \"default_item\" \"item_slot\" \"weapon\" \"model_player\" \"models/pudge/hook.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } }\n",
        "\t\t\"31\" { \"name\" \"Pudge Belt\" \"prefab\" \"default_item\" \"item_slot\" \"belt\" \"model_player\" \"models/pudge/belt.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } }\n",
        "\t\t\"32\" { \"name\" \"Pudge Ambient\" \"prefab\" \"default_item\" \"item_slot\" \"ambient_effects\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } }\n",
        "\t\t\"33\" { \"name\" \"Pudge Persona\" \"prefab\" \"default_item\" \"item_slot\" \"persona_selector\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } }\n",
        "\t\t\"34\" { \"name\" \"Pudge Persona Weapon\" \"prefab\" \"default_item\" \"item_slot\" \"weapon_persona_1\" \"model_player\" \"models/cute/hook.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } }\n",
        "\t\t\"35\" { \"name\" \"Toy Butcher\" \"prefab\" \"wearable\" \"item_slot\" \"persona_selector\" \"used_by_heroes\" { \"npc_dota_hero_pudge\" \"1\" } \"visuals\" { \"asset_modifier\" { \"type\" \"persona\" \"persona\" \"1\" } } }\n",
        "\t}\n}\n",
    );
    let game = ItemsGame::parse(text.as_bytes()).unwrap();

    let res = patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "826")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes.len(), 1);
    assert_eq!(res.changes[0].default_id, "3");
    assert_eq!(blocks(&after, "3"), ["create particles/econ/seasonal/frostbloom.vpcf"]);
    assert!(blocks(&after, "1").is_empty());
    assert_eq!(after.item("3").unwrap().model, Some("models/heroes/axe/weapon.vmdl"), "default model stays intact");

    let res = patch(&game, text.as_bytes(), &[Pick::hero(AXE, "head", "20"), Pick::hero(AXE, HERO_EFFECT_SLOT, "826")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes[1].default_id, "4");
    assert_eq!(blocks(&after, "4"), ["create particles/econ/seasonal/frostbloom.vpcf"]);
    assert!(blocks(&after, "3").is_empty());

    let res = patch(&game, text.as_bytes(), &[Pick::hero(AXE, "head", "20").with_effect(Some(826)), Pick::hero(AXE, HERO_EFFECT_SLOT, "826")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(blocks(&after, "4"), ["create particles/econ/seasonal/frostbloom.vpcf"]);

    let res = patch(&game, text.as_bytes(), &[Pick::hero(AXE, "head", "20"), Pick::hero(AXE, HERO_EFFECT_SLOT, "15")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes[1].default_id, "1");
    assert_eq!(res.changes[1].style, 0);
    assert_eq!(res.changes[1].files, ["particles/dme_fx/effect_15.vpcf"]);
    let ef_blocks = blocks(&after, "1");
    assert!(ef_blocks.contains(&"create particles/dme_fx/effect_15.vpcf".to_string()), "{ef_blocks:?}");
    let ef_cps = after.item("1").unwrap().visuals_of_type("particle_control_point", true);
    assert_eq!(ef_cps.len(), 2);
    assert_eq!(ef_cps[0].str("asset").unwrap(), b"particles/dme_fx/effect_15.vpcf");
    assert_eq!(ef_cps[0].str("cp_position").unwrap(), b"255 120 50");
    assert_eq!(ef_cps[1].str("cp_position").unwrap(), b"1 0 0");

    let res_styled = patch(
        &game,
        text.as_bytes(),
        &[Pick::hero(AXE, HERO_EFFECT_SLOT, "15").styled(13)],
    )
    .unwrap();
    assert_eq!(res_styled.changes[0].style, 13);
    assert_eq!(res_styled.changes[0].files, ["particles/dme_fx/effect_15.vpcf"]);
    let after_styled = ItemsGame::parse(&res_styled.bytes).unwrap();
    let styled_cps = after_styled.item("1").unwrap().visuals_of_type("particle_control_point", true);
    assert_eq!(styled_cps[0].str("cp_position").unwrap(), b"50 171 220");

    let res = patch(&game, text.as_bytes(), &[Pick::hero("npc_dota_hero_wisp", HERO_EFFECT_SLOT, "826")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes[0].default_id, "10");
    assert_eq!(blocks(&after, "10"), ["create particles/econ/seasonal/frostbloom.vpcf"]);

    let prepared = prepare_for(&game, text.as_bytes(), &[Pick::hero(PUDGE, PERSONA_SELECTOR, "35"), Pick::hero(PUDGE, HERO_EFFECT_SLOT, "826")], &|_, _| true, &EffectsFor::Every).unwrap();
    assert!(prepared.bare.contains("31"));
    let (res, _) = prepared.finish(&game, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes[1].default_id, "30");
    assert_eq!(blocks(&after, "30"), ["create particles/econ/seasonal/frostbloom.vpcf"]);
    assert!(blocks(&after, "31").is_empty());

    let res = patch(&game, text.as_bytes(), &[Pick::hero(PUDGE, PERSONA_SELECTOR, "35"), Pick::hero(PUDGE, HERO_EFFECT_SLOT, "15")]).unwrap();
    let after = ItemsGame::parse(&res.bytes).unwrap();
    assert_eq!(res.changes[1].default_id, "32");
    assert!(blocks(&after, "32").iter().any(|b| b == "create particles/dme_fx/effect_15.vpcf"));
    assert_eq!(after.item("32").unwrap().visuals_of_type("particle_control_point", true).len(), 2);

    assert!(matches!(
        patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "826"), Pick::hero(AXE, "HERO_EFFECT", "15")]),
        Err(Error::Refused(_))
    ));
    assert!(matches!(patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "999999")]), Err(Error::NotFound(_))));
    assert!(matches!(patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "nope")]), Err(Error::NotFound(_))));
    assert!(matches!(patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "15").styled(17)]), Err(Error::NotFound(_))));
    assert!(matches!(patch(&game, text.as_bytes(), &[Pick::hero(AXE, HERO_EFFECT_SLOT, "826").styled(1)]), Err(Error::NotFound(_))));
}

#[test]
fn troll_warlord_dead_slots_do_not_block_shared_model_placement() {
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" "item_slot" "weapon" }}
}}
"items"
{{
    "373" {{ "name" "Troll Weapon" "prefab" "default_item" "model_player" "models/heroes/troll_warlord/troll_warlord_weapons.vmdl" "used_by_heroes" {{ "{TROLL}" "1" }} }}
    "374" {{ "name" "Troll Offhand" "prefab" "default_item" "item_slot" "offhand_weapon" "model_player" "models/heroes/troll_warlord/troll_warlord_weapons.vmdl" "used_by_heroes" {{ "{TROLL}" "1" }} }}
    "379" {{ "name" "Troll Weapon2" "prefab" "default_item" "item_slot" "weapon2" "model_player" "models/heroes/troll_warlord/troll_warlord_weapons.vmdl" "used_by_heroes" {{ "{TROLL}" "1" }} }}
    "380" {{ "name" "Troll Offhand2" "prefab" "default_item" "item_slot" "offhand_weapon2" "model_player" "models/heroes/troll_warlord/troll_warlord_weapons.vmdl" "used_by_heroes" {{ "{TROLL}" "1" }} }}
    "7818"
    {{
        "name" "Bitter Lineage"
        "prefab" "wearable"
        "model_player" "models/items/troll_warlord/bitter_lineage/bitter_lineage.vmdl"
        "used_by_heroes" {{ "{TROLL}" "1" }}
        "visuals"
        {{
            "styles"
            {{
                "0" {{ "auto_style_rule" "modifier_troll_warlord_melee == 0" }}
                "1" {{ "auto_style_rule" "modifier_troll_warlord_melee > 0" }}
            }}
            "asset_modifier0" {{ "type" "model_skin" "skin" "0" "style" "0" }}
            "asset_modifier1" {{ "type" "model_skin" "skin" "1" "style" "1" }}
        }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let live = |hero: &str, slot: &str| !hero.eq_ignore_ascii_case(TROLL) || slot.eq_ignore_ascii_case("weapon");

    let mut prepared = prepare_for(&before, text.as_bytes(), &[Pick::hero(TROLL, "weapon", "7818")], &live, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();
    assert_eq!(
        prepared.placed,
        [placed_pair(
            "models/heroes/troll_warlord/troll_warlord_weapons.vmdl",
            "models/items/troll_warlord/bitter_lineage/bitter_lineage.vmdl",
        )]
    );
    assert!(prepared.preload_particles.is_empty());
    assert!(prepared.hero_skins.is_empty(), "auto_style_rule style 1 model_skin must not fire unconditionally");
    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(after.item("373").unwrap().model, Some("models/heroes/troll_warlord/troll_warlord_weapons.vmdl"));

    let all_live = play(&text, &[Pick::hero(TROLL, "weapon", "7818")], &|_| true);
    assert!(all_live.placed.is_empty());
}

#[test]
fn parts_of_a_persona_with_a_model_choose_first_and_ambient_effects_is_the_last_to_go() {
    let items: String = [
        ("1", "default_item", "weapon", "\"model_player\" \"models/axe.vmdl\""),
        ("2", "default_item", "head", "\"model_player\" \"models/hair.vmdl\""),
        ("3", "default_item", "ambient_effects", ""),
        ("4", "default_item", "persona_selector", ""),
        ("5", "default_item", "misc_persona_1", ""),
        ("6", "default_item", "back_persona_1", "\"model_player\" \"models/cute/back.vmdl\""),
        ("7", "wearable", "persona_selector", "\"visuals\" { \"asset_modifier\" { \"type\" \"persona\" \"persona\" \"1\" } }"),
    ]
    .iter()
    .map(|(id, prefab, slot, more)| format!("\"{id}\" {{ \"name\" \"{id}\" \"prefab\" \"{prefab}\" \"item_slot\" \"{slot}\" {more} \"used_by_heroes\" {{ \"{AXE}\" \"1\" }} }}\n"))
    .collect();
    let text = format!("\"items_game\" {{ \"items\" {{\n{items}}} }}");
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let found = personas(&game, &[Pick::hero(AXE, "persona_selector", "7")], &|_, _| true).unwrap();
    let places: Vec<(&str, Option<&str>)> = found[0].parts.iter().map(|part| (part.slot, part.worn.as_ref().map(|worn| worn.slot))).collect();
    assert_eq!(places, [("weapon", Some("back_persona_1")), ("head", Some("misc_persona_1")), ("ambient_effects", None)]);
}

#[test]
fn automaton_personas_route_model_bearing_parts_onto_mp_true_defaults_first() {
    const LS: &str = "npc_dota_hero_life_stealer";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "item_slot" "weapon" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "443" {{ "name" "LS Belt" "prefab" "default_item" "item_slot" "belt" "model_player" "models/heroes/life_stealer/life_stealer_loincloth.vmdl" "used_by_heroes" {{ "{LS}" "1" }} }}
    "444" {{ "name" "LS Arms" "prefab" "default_item" "item_slot" "arms" "model_player" "models/heroes/life_stealer/life_stealer_chains.vmdl" "used_by_heroes" {{ "{LS}" "1" }} }}
    "530" {{ "name" "LS Ambient" "prefab" "default_item" "item_slot" "ambient_effects" "used_by_heroes" {{ "{LS}" "1" }} }}
    "831" {{ "name" "LS Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" {{ "{LS}" "1" }} }}
    "839" {{ "name" "Auto LS Back" "prefab" "default_item" "item_slot" "back_persona_1" "model_player" "models/items/lifestealer/ls_carnival/ls_carnival_gears.vmdl" "used_by_heroes" {{ "{LS}" "1" }} }}
    "840"
    {{
        "name" "Auto LS Claws"
        "prefab" "default_item"
        "item_slot" "arms_persona_1"
        "model_player" "models/items/lifestealer/ls_carnival/ls_carnival_arms.vmdl"
        "used_by_heroes" {{ "{LS}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "bodygroup_visibility" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_body.vmdl" "modifier" "hand_r" "value" "0" }}
            "asset_modifier1" {{ "type" "bodygroup_visibility" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_body.vmdl" "modifier" "hand_l" "value" "1" }}
            "asset_modifier2" {{ "type" "bodygroup_visibility" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_body_alt.vmdl" "modifier" "hand_r" "value" "0" }}
            "asset_modifier3" {{ "type" "bodygroup_visibility" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_body_alt.vmdl" "modifier" "hand_l" "value" "2" }}
        }}
    }}
    "907" {{ "name" "Auto LS Head" "prefab" "default_item" "item_slot" "head_persona_1" "used_by_heroes" {{ "{LS}" "1" }} }}
    "8658" {{ "name" "LS Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{LS}" "1" }} }}
    "8659" {{ "name" "LS Back" "prefab" "default_item" "item_slot" "back" "used_by_heroes" {{ "{LS}" "1" }} }}
    "31136"
    {{
        "name" "Lifestealer Automaton Persona"
        "prefab" "wearable"
        "item_slot" "persona_selector"
        "used_by_heroes" {{ "{LS}" "1" }}
        "visuals"
        {{
            "styles" {{ "0" {{ "name" "S0" }} "1" {{ "name" "S1" }} }}
            "asset_modifier0" {{ "type" "persona" "persona" "1" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{LS}" "modifier" "models/items/lifestealer/ls_carnival/ls_carnival_body.vmdl" "style" "0" }}
            "asset_modifier2" {{ "type" "entity_model" "asset" "{LS}" "modifier" "models/items/lifestealer/ls_carnival/ls_carnival_body_alt.vmdl" "style" "1" }}
            "asset_modifier3" {{ "type" "model" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_gears.vmdl" "modifier" "models/items/lifestealer/ls_carnival/ls_carnival_gears_alt.vmdl" "style" "1" }}
            "asset_modifier4" {{ "type" "model" "asset" "models/items/lifestealer/ls_carnival/ls_carnival_arms.vmdl" "modifier" "models/items/lifestealer/ls_carnival/ls_carnival_arms_alt.vmdl" "style" "1" }}
        }}
    }}

    "34" {{ "name" "Tide Arms" "prefab" "default_item" "item_slot" "arms" "model_player" "models/heroes/tidehunter/tidehunter_bracer.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "35" {{ "name" "Tide Belt" "prefab" "default_item" "item_slot" "belt" "model_player" "models/heroes/tidehunter/tidehunter_belt.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "36" {{ "name" "Tide Weapon" "prefab" "default_item" "model_player" "models/heroes/tidehunter/tidehunter_anchor.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "37" {{ "name" "Tide Offhand" "prefab" "default_item" "item_slot" "offhand_weapon" "model_player" "models/heroes/tidehunter/tidehunter_fish.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "582" {{ "name" "Tide Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "583" {{ "name" "Tide Back" "prefab" "default_item" "item_slot" "back" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "832" {{ "name" "Tide Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "904" {{ "name" "Tide Base" "prefab" "default_item" "item_slot" "hero_base" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "836" {{ "name" "Auto Tide Back" "prefab" "default_item" "item_slot" "back_persona_1" "model_player" "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_back.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "837" {{ "name" "Auto Tide Weapon" "prefab" "default_item" "item_slot" "weapon_persona_1" "model_player" "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_weapon.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "881" {{ "name" "Auto Tide Arms" "prefab" "default_item" "item_slot" "arms_persona_1" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "894" {{ "name" "Auto Tide Head" "prefab" "default_item" "item_slot" "head_persona_1" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "31356"
    {{
        "name" "Tidehunter Automaton Persona"
        "prefab" "wearable"
        "item_slot" "persona_selector"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "persona" "persona" "1" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{TIDE}" "modifier" "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_head.vmdl" }}
        }}
    }}

    "16" {{ "name" "Sven Head" "prefab" "default_item" "item_slot" "head" "model_player" "models/heroes/sven/sven_mask.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "17" {{ "name" "Sven Weapon" "prefab" "default_item" "model_player" "models/heroes/sven/sven_sword.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "18" {{ "name" "Sven Belt" "prefab" "default_item" "item_slot" "belt" "model_player" "models/heroes/sven/sven_belt.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "19" {{ "name" "Sven Arms" "prefab" "default_item" "item_slot" "arms" "model_player" "models/heroes/sven/sven_gauntlet.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "20" {{ "name" "Sven Shoulder" "prefab" "default_item" "item_slot" "shoulder" "model_player" "models/heroes/sven/sven_shoulder.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "581" {{ "name" "Sven Back" "prefab" "default_item" "item_slot" "back" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "851" {{ "name" "Sven Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "865" {{ "name" "Auto Sven Back" "prefab" "default_item" "item_slot" "back_persona_1" "model_player" "models/items/sven/dark_carnival_sven/dark_carnival_sven_back_gears.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "866" {{ "name" "Auto Sven Weapon" "prefab" "default_item" "item_slot" "weapon_persona_1" "model_player" "models/items/sven/dark_carnival_sven/dark_carnival_sven_weapon.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "908" {{ "name" "Auto Sven Head" "prefab" "default_item" "item_slot" "head_persona_1" "model_player" "models/items/sven/dark_carnival_sven/dark_carnival_sven_head.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "909" {{ "name" "Auto Sven Belt" "prefab" "default_item" "item_slot" "belt_persona_1" "model_player" "models/items/sven/dark_carnival_sven/dark_carnival_sven_belt.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "910" {{ "name" "Auto Sven Shoulder" "prefab" "default_item" "item_slot" "shoulder_persona_1" "model_player" "models/items/sven/dark_carnival_sven/dark_carnival_sven_shoulders.vmdl" "used_by_heroes" {{ "{SVEN}" "1" }} }}
    "36258"
    {{
        "name" "Sven Automaton Persona"
        "prefab" "wearable"
        "item_slot" "persona_selector"
        "used_by_heroes" {{ "{SVEN}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "persona" "persona" "1" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{SVEN}" "modifier" "models/items/sven/dark_carnival_sven/dark_carnival_sven.vmdl" }}
        }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let hero_model = |hero: &str| match hero {
        h if h.eq_ignore_ascii_case(LS) => Some("models/heroes/life_stealer/life_stealer.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(TIDE) => Some("models/heroes/tidehunter/tidehunter.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(SVEN) => Some("models/heroes/sven/sven.vmdl".to_string()),
        _ => None,
    };

    let picks = [
        Pick::hero(LS, PERSONA_SELECTOR, "31136").styled(1),
        Pick::hero(TIDE, PERSONA_SELECTOR, "31356"),
        Pick::hero(SVEN, PERSONA_SELECTOR, "36258"),
    ];
    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();

    assert!(prepared.preload_particles.is_empty(), "every Automaton persona model must land on mp=True: {:?}", prepared.preload_particles);
    assert!(prepared.placed.contains(&placed_pair(
        "models/heroes/life_stealer/life_stealer_loincloth.vmdl",
        "models/items/lifestealer/ls_carnival/ls_carnival_gears_alt.vmdl",
    )));
    assert!(prepared.placed.contains(&placed_pair(
        "models/heroes/life_stealer/life_stealer_chains.vmdl",
        "models/items/lifestealer/ls_carnival/ls_carnival_arms_alt.vmdl",
    )));
    assert!(prepared.placed.contains(&placed_pair(
        "models/heroes/tidehunter/tidehunter_belt.vmdl",
        "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_back.vmdl",
    )));
    assert!(prepared.placed.contains(&placed_pair(
        "models/heroes/tidehunter/tidehunter_anchor.vmdl",
        "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_weapon.vmdl",
    )));
    assert!(prepared.placed.contains(&placed_pair(
        "models/heroes/sven/sven_gauntlet.vmdl",
        "models/items/sven/dark_carnival_sven/dark_carnival_sven_back_gears.vmdl",
    )));
    assert_eq!(
        prepared.bodygroups,
        vec![(LS.to_string(), vec![("hand_r".to_string(), 0), ("hand_l".to_string(), 2)])]
    );
    assert!(!prepared.bare.contains("530"), "LS ambient_effects stays non-bare");
    assert!(prepared.bare.contains("8659"), "LS mp=False back is bare");
    assert!(prepared.bare.contains("34") && prepared.bare.contains("37"), "unused Tide mp=True slots are bare");
    assert!(prepared.bare.contains("581"), "Sven mp=False back is bare");
    prepared.finish(&before, text.as_bytes(), false).unwrap();
}

#[test]
fn mp_false_refits_empty_hides_and_preload_particles_work_cleanly() {
    const NS: &str = "npc_dota_hero_night_stalker";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "512" {{ "name" "ES Ambient" "prefab" "default_item" "item_slot" "ambient_effects" "used_by_heroes" {{ "{ES}" "1" }} }}
    "8655" {{ "name" "ES Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{ES}" "1" }} }}
    "26" {{ "name" "ES Totem" "prefab" "default_item" "item_slot" "weapon" "model_player" "models/heroes/earthshaker/totem.vmdl" "used_by_heroes" {{ "{ES}" "1" }} }}
    "12692"
    {{
        "name" "Planetfall"
        "prefab" "wearable"
        "item_slot" "weapon"
        "model_player" "models/items/earthshaker/planetfall_totem.vmdl"
        "used_by_heroes" {{ "{ES}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "model" "asset" "models/items/earthshaker/head_base.vmdl" "modifier" "models/items/earthshaker/head_planetfall_refit.vmdl" }}
        }}
    }}
    "5709" {{ "name" "ES Custom Head" "prefab" "wearable" "item_slot" "head" "model_player" "models/items/earthshaker/head_base.vmdl" "used_by_heroes" {{ "{ES}" "1" }} }}

    "582" {{ "name" "Tide Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "904" {{ "name" "Tide Base" "prefab" "default_item" "item_slot" "hero_base" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "37143"
    {{
        "name" "Maw of the Megalodon"
        "prefab" "wearable"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "styles" {{ "0" {{ "name" "S0" }} "1" {{ "name" "S1" }} }}
            "asset_modifier0" {{ "type" "model" "asset" "models/items/tidehunter/skull.vmdl" "modifier" "{EMPTY_MODEL}" "style" "1" }}
        }}
    }}
    "4129" {{ "name" "Tide Skull" "prefab" "wearable" "item_slot" "head" "model_player" "models/items/tidehunter/skull.vmdl" "used_by_heroes" {{ "{TIDE}" "1" }} }}

    "8661" {{ "name" "NS Head" "prefab" "default_item" "item_slot" "head" "used_by_heroes" {{ "{NS}" "1" }} }}
    "9901"
    {{
        "name" "NS Day Night Helm"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "Models\\Items\\NightStalker/Helm_Day.vmdl"
        "model_player1" "models/items/nightstalker/helm_night.vmdl"
        "model_player2" "models/items/nightstalker/helm_day.vmdl"
        "used_by_heroes" {{ "{NS}" "1" }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let picks = [
        Pick::hero(ES, "weapon", "12692"),
        Pick::hero(ES, "head", "5709"),
        Pick::hero(TIDE, "hero_base", "37143").styled(1),
        Pick::hero(TIDE, "head", "4129"),
        Pick::hero(NS, "head", "9901"),
    ];
    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &|_| None, &|_| None, &|_| true).unwrap();

    assert_eq!(
        prepared.preload_particles,
        vec![
            (
                ES.to_string(),
                "particles/dme_preload/earthshaker.vpcf".to_string(),
                vec!["models/items/earthshaker/head_planetfall_refit.vmdl".to_string()],
            ),
            (
                NS.to_string(),
                "particles/dme_preload/night_stalker.vpcf".to_string(),
                vec![
                    "models/items/nightstalker/helm_day.vmdl".to_string(),
                    "models/items/nightstalker/helm_night.vmdl".to_string(),
                ],
            ),
        ]
    );
    assert!(!prepared.referenced_files().iter().any(|f| f.starts_with(PRELOAD_PARTICLE_PREFIX)));
    assert!(prepared.changes.iter().all(|c| !c.files.iter().any(|f| f.starts_with(PRELOAD_PARTICLE_PREFIX))));

    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(after.item("8655").unwrap().model, Some("models/items/earthshaker/head_planetfall_refit.vmdl"));
    assert_eq!(blocks(&after, "512"), ["create particles/dme_preload/earthshaker.vpcf"]);
    assert_eq!(after.item("582").unwrap().model, Some(EMPTY_MODEL));
    assert_eq!(blocks(&after, "8661"), ["create particles/dme_preload/night_stalker.vpcf"]);
}

#[test]
fn bodygroups_hero_skins_and_non_default_swapped_asset_refs_are_collected_and_rewritten() {
    const TECHIES: &str = "npc_dota_hero_techies";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "10" {{ "name" "Techies Head" "prefab" "default_item" "item_slot" "head" "model_player" "models/heroes/techies/head.vmdl" "used_by_heroes" {{ "{TECHIES}" "1" }} }}
    "11" {{ "name" "Techies Shoulder" "prefab" "default_item" "item_slot" "shoulder" "model_player" "models/heroes/techies/shoulder.vmdl" "used_by_heroes" {{ "{TECHIES}" "1" }} }}
    "34341"
    {{
        "name" "Palico Spleen"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/items/techies/palico_spleen.vmdl"
        "used_by_heroes" {{ "{TECHIES}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "bodygroup_visibility" "asset" "models/heroes/techies/techies.vmdl" "modifier" "spleen" "value" "1" }} }}
    }}
    "34342"
    {{
        "name" "Palico Squee"
        "prefab" "wearable"
        "item_slot" "shoulder"
        "model_player" "models/items/techies/palico_squee.vmdl"
        "used_by_heroes" {{ "{TECHIES}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "bodygroup_visibility" "asset" "models/heroes/techies/techies.vmdl" "modifier" "squee" "value" "1" }} }}
    }}

    "34"
    {{
        "name" "Tide Bracer"
        "prefab" "default_item"
        "item_slot" "arms"
        "model_player" "models/heroes/tidehunter/tidehunter_bracer.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "bodygroup_visibility" "asset" "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl" "modifier" "arm_l" "value" "1" }}
            "asset_modifier1" {{ "type" "bodygroup_visibility" "asset" "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana_style1.vmdl" "modifier" "arm_l" "value" "1" }}
        }}
    }}
    "904" {{ "name" "Tide Base" "prefab" "default_item" "item_slot" "hero_base" "used_by_heroes" {{ "{TIDE}" "1" }} }}
    "4092"
    {{
        "name" "Other Player Tide Arms"
        "prefab" "wearable"
        "item_slot" "arms"
        "model_player" "models/items/tidehunter/other_arms.vmdl"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "bodygroup_visibility" "asset" "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl" "modifier" "arm_l" "value" "1" }}
        }}
    }}
    "37143"
    {{
        "name" "Tide Arcana"
        "prefab" "wearable"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{TIDE}" "1" }}
        "visuals"
        {{
            "styles" {{ "0" {{ "name" "S0" }} "1" {{ "name" "S1" }} "2" {{ "name" "S2" }} }}
            "asset_modifier0" {{ "type" "entity_model" "asset" "{TIDE}" "modifier" "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl" "style" "0" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{TIDE}" "modifier" "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl" "style" "2" }}
            "asset_modifier2" {{ "type" "model_skin" "skin" "0" "style" "0" }}
            "asset_modifier3" {{ "type" "model_skin" "skin" "1" "style" "2" }}
        }}
    }}

    "810" {{ "name" "Pudge Base" "prefab" "default_item" "item_slot" "hero_base" "used_by_heroes" {{ "{PUDGE}" "1" }} }}
    "7756"
    {{
        "name" "Feast of Abscession"
        "prefab" "wearable"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{PUDGE}" "1" }}
        "visuals"
        {{
            "styles" {{ "0" {{ "name" "S0" }} "1" {{ "name" "S1" }} }}
            "asset_modifier0" {{ "type" "entity_model" "asset" "{PUDGE}" "modifier" "models/items/pudge/arcana/pudge_arcana_base.vmdl" }}
            "asset_modifier1" {{ "type" "model_skin" "style" "0" "skin" "1" }}
            "asset_modifier2" {{ "type" "model_skin" "style" "1" "skin" "2" }}
        }}
    }}

    "50" {{ "name" "Lina Head" "prefab" "default_item" "item_slot" "head" "model_player" "models/heroes/lina/lina_head.vmdl" "used_by_heroes" {{ "{LINA}" "1" }} }}
    "4794"
    {{
        "name" "Fiery Soul"
        "prefab" "wearable"
        "item_slot" "head"
        "model_player" "models/items/lina/flamehair.vmdl"
        "used_by_heroes" {{ "{LINA}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "model_skin" "skin" "1" }} }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let hero_model = |hero: &str| match hero {
        h if h.eq_ignore_ascii_case(TECHIES) => Some("models/heroes/techies/techies.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(TIDE) => Some("models/heroes/tidehunter/tidehunter.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(PUDGE) => Some("models/heroes/pudge/pudge.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(LINA) => Some("models/heroes/lina/lina.vmdl".to_string()),
        _ => None,
    };

    let picks = [
        Pick::hero(TECHIES, "head", "34341"),
        Pick::hero(TECHIES, "shoulder", "34342"),
        Pick::hero(TIDE, "hero_base", "37143").styled(2),
        Pick::hero(PUDGE, "hero_base", "7756").styled(1),
        Pick::hero(LINA, "head", "4794"),
    ];
    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    prepared.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();

    assert_eq!(
        prepared.bodygroups,
        vec![
            (TECHIES.to_string(), vec![("spleen".to_string(), 1), ("squee".to_string(), 1)]),
            (TIDE.to_string(), vec![("arm_l".to_string(), 1)]),
        ]
    );
    assert_eq!(
        prepared.hero_skins,
        vec![
            (LINA.to_string(), 1),
            (PUDGE.to_string(), 2),
            (TIDE.to_string(), 1),
        ]
    );

    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    let other_bgv = after.item("4092").unwrap().visuals_of_type("bodygroup_visibility", true);
    assert_eq!(other_bgv.len(), 1);
    assert_eq!(other_bgv[0].str("asset").unwrap(), b"models/heroes/tidehunter/tidehunter.vmdl");
    assert_eq!(after.item("4092").unwrap().block.block("visuals").unwrap().str("skip_model_combine"), Some(b"1".as_slice()));

    let mut prep_s0 = prepare_for(
        &before,
        text.as_bytes(),
        &[Pick::hero(TIDE, "hero_base", "37143"), Pick::hero(PUDGE, "hero_base", "7756")],
        &|_, _| true,
        &EffectsFor::Every,
    )
    .unwrap();
    prep_s0.place_models_and_bodies(&before, &hero_model, &|_| None, &|_| true).unwrap();
    assert_eq!(prep_s0.hero_skins, vec![(PUDGE.to_string(), 1)]);
}

#[test]
fn hero_base_priority_am_kirin_override_and_rubick_cross_hero_strip() {
    const WR: &str = "npc_dota_hero_windrunner";
    const AM: &str = "npc_dota_hero_antimage";
    const PHOENIX: &str = "npc_dota_hero_phoenix";
    let text = format!(
        r##""items_game"
{{
"prefabs"
{{
    "default_item" {{ "item_class" "dota_item_wearable" "baseitem" "1" }}
    "wearable" {{ "item_class" "dota_item_wearable" }}
}}
"items"
{{
    "23" {{ "name" "WR Shoulder" "prefab" "default_item" "item_slot" "shoulder" "model_player" "models/heroes/windrunner/wr_shoulder.vmdl" "used_by_heroes" {{ "{WR}" "1" }} }}
    "828" {{ "name" "WR Base" "prefab" "default_item" "item_slot" "hero_base" "used_by_heroes" {{ "{WR}" "1" }} }}
    "13806"
    {{
        "name" "Compass of the Rising Gale"
        "prefab" "wearable"
        "item_slot" "hero_base"
        "used_by_heroes" {{ "{WR}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "entity_model" "asset" "{WR}" "modifier" "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl" }} }}
    }}
    "33641"
    {{
        "name" "Zinogre Mail"
        "prefab" "wearable"
        "item_slot" "shoulder"
        "model_player" "models/items/windrunner/mh_windrunner_zinogre/mh_windrunner_zinogre_shoulder.vmdl"
        "used_by_heroes" {{ "{WR}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "entity_model" "asset" "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl" "modifier" "models/items/windrunner/windrunner_arcana/wr_arcana_zinogre_mail.vmdl" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{WR}" "modifier" "models/items/windrunner/mh_windrunner_zinogre/mh_windrunner_zinogre.vmdl" }}
        }}
    }}

    "216" {{ "name" "AM Armor" "prefab" "default_item" "item_slot" "armor" "model_player" "models/heroes/antimage/antimage_armor.vmdl" "used_by_heroes" {{ "{AM}" "1" }} }}
    "715" {{ "name" "Wei Armor" "prefab" "default_item" "item_slot" "armor_persona_1" "model_player" "models/heroes/antimage_female/wei_armor.vmdl" "used_by_heroes" {{ "{AM}" "1" }} }}
    "13784" {{ "name" "AM Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" {{ "{AM}" "1" }} }}
    "13783"
    {{
        "name" "The Disciple's Path"
        "prefab" "wearable"
        "item_slot" "persona_selector"
        "used_by_heroes" {{ "{AM}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "persona" "persona" "1" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "{AM}" "modifier" "models/heroes/antimage_female/antimage_female.vmdl" }}
        }}
    }}
    "35833"
    {{
        "name" "Icewrack Kirin Jacket"
        "prefab" "wearable"
        "item_slot" "armor_persona_1"
        "model_player" "models/items/antimage_female/mh_antimage_kirin/mh_antimage_kirin_armor.vmdl"
        "used_by_heroes" {{ "{AM}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "entity_model" "asset" "{AM}" "modifier" "models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin.vmdl" }}
            "asset_modifier1" {{ "type" "model_skin" "skin" "1" }}
        }}
    }}

    "226" {{ "name" "Rubick Back" "prefab" "default_item" "item_slot" "back" "model_player" "models/heroes/rubick/cape.vmdl" "used_by_heroes" {{ "{RUBICK}" "1" }} }}
    "12451"
    {{
        "name" "The Magus Cypher"
        "prefab" "wearable"
        "item_slot" "back"
        "model_player" "models/items/rubick/rubick_arcana/rubick_arcana_back.vmdl"
        "used_by_heroes" {{ "{RUBICK}" "1" }}
        "visuals"
        {{
            "asset_modifier0" {{ "type" "entity_model" "asset" "{RUBICK}" "modifier" "models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl" }}
            "asset_modifier1" {{ "type" "entity_model" "asset" "npc_dota_phoenix_sun" "modifier" "models/items/rubick/rubick_arcana/rubick_arcana_phoenix_egg.vmdl" }}
            "asset_modifier2" {{ "type" "hero_model_change" "asset" "models/heroes/lycan/lycan_wolf.vmdl" "modifier" "models/heroes/lycan/lycan_wolf_rubick.vmdl" }}
        }}
    }}
    "627" {{ "name" "Phoenix Egg" "prefab" "default_item" "item_slot" "ability4" "used_by_heroes" {{ "{PHOENIX}" "1" }} }}
    "22000"
    {{
        "name" "Custom Phoenix Egg"
        "prefab" "wearable"
        "item_slot" "ability4"
        "used_by_heroes" {{ "{PHOENIX}" "1" }}
        "visuals" {{ "asset_modifier0" {{ "type" "entity_model" "asset" "npc_dota_phoenix_sun" "modifier" "models/items/phoenix/custom_egg.vmdl" }} }}
    }}
}}
}}"##
    );
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let hero_model = |hero: &str| match hero {
        h if h.eq_ignore_ascii_case(WR) => Some("models/heroes/windrunner/windrunner.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(AM) => Some("models/heroes/antimage/antimage.vmdl".to_string()),
        h if h.eq_ignore_ascii_case(RUBICK) => Some("models/heroes/rubick/rubick.vmdl".to_string()),
        _ => None,
    };
    let unit_model = |unit: &str| (unit == "npc_dota_phoenix_sun").then(|| "models/heroes/phoenix/phoenix_egg.vmdl".to_string());

    let picks = [
        Pick::hero(WR, "shoulder", "33641"),
        Pick::hero(WR, "hero_base", "13806"),
        Pick::hero(AM, "armor_persona_1", "35833"),
        Pick::hero(RUBICK, "back", "12451"),
        Pick::hero(PHOENIX, "ability4", "22000"),
    ];
    let mut prepared = prepare_for(&before, text.as_bytes(), &picks, &|_, _| true, &EffectsFor::Every).unwrap();
    let bodies = prepared.place_models_and_bodies(&before, &hero_model, &unit_model, &|_| true).unwrap();

    let wr_body = bodies.iter().find(|p| p.at == "models/heroes/windrunner/windrunner.vmdl").unwrap();
    assert_eq!(wr_body.model, "models/items/windrunner/windrunner_arcana/wr_arcana_zinogre_mail.vmdl");

    let am_body = bodies.iter().find(|p| p.at == "models/heroes/antimage/antimage.vmdl").unwrap();
    assert_eq!(am_body.model, "models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin.vmdl");
    assert_eq!(prepared.hero_skins, vec![(AM.to_string(), 1)]);

    assert!(bodies.contains(&placed_pair("models/heroes/rubick/rubick.vmdl", "models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl")));
    assert!(bodies.contains(&placed_pair("models/heroes/phoenix/phoenix_egg.vmdl", "models/items/phoenix/custom_egg.vmdl")));
    assert!(!bodies.iter().any(|p| p.model.contains("lycan_wolf_rubick") || p.model.contains("rubick_arcana_phoenix_egg")));

    let (patched, _) = prepared.finish(&before, text.as_bytes(), false).unwrap();
    let after = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(after.item("226").unwrap().visuals_of_type("entity_model", true).len(), 1);
    assert!(after.item("226").unwrap().visuals_of_type("hero_model_change", true).is_empty());
}

#[test]
fn trail_blocks_replace_terrorblades_original_with_the_aliased_effect_and_its_control_points() {
    const TB_FEET: &str = "particles/units/heroes/hero_terrorblade/terrorblade_feet_effects.vpcf";
    const TB_ALIAS: &str = "particles/dme_trails/tb_footprints.vpcf";
    let item_empty = b"\n\t\t\t\"name\"\t\t\"Default\"\n\t\t";
    let empty_block = Block::document(item_empty);
    let layout = rewrite::Layout::of(item_empty, empty_block);

    let existing_vis = concat!(
        "\"visuals\"\n\t\t\t{\n",
        "\t\t\t\t\"asset_modifier0\"\n\t\t\t\t{\n\t\t\t\t\t\"type\"\t\t\"particle_create\"\n\t\t\t\t\t\"modifier\"\t\t\"PARTICLES/UNITS/HEROES/HERO_TERRORBLADE/TERRORBLADE_FEET_EFFECTS.VPCF\"\n\t\t\t\t}\n",
        "\t\t\t}",
    );
    let tb_parts = vec![(b"visuals".as_slice(), Cow::Borrowed(existing_vis.as_bytes()))];
    let mut tb_visuals = rewrite::Visuals::of(&tb_parts).unwrap();
    let incoming = rewrite::trail_blocks(&layout, &mut tb_visuals, TB_ALIAS, TB_FEET, Some([50, 171, 220]));
    assert_eq!(incoming.len(), 3, "emits aliased particle_create + CP15 + CP16 after removing original");
    for block in incoming {
        tb_visuals.add(block);
    }
    assert_eq!(tb_visuals.shown.len(), 3, "original TB particle_create removed; aliased create + CP15 + CP16 remain");
    let mut out_parts = tb_parts;
    tb_visuals.put_back(item_empty, empty_block, &mut out_parts);
    let tb_rendered = String::from_utf8(out_parts[0].1.to_vec()).unwrap();
    assert!(!tb_rendered.contains("TERRORBLADE_FEET_EFFECTS.VPCF"), "original unaliased particle_create removed");
    assert!(tb_rendered.contains(TB_ALIAS), "aliased particle_create written");
    assert!(tb_rendered.contains("50 171 220"), "new CP15 written");
    assert!(tb_rendered.contains("1 0 0"), "new CP16 written");
}

#[test]
fn walk_trail_applies_solo_stacks_with_effects_replaces_terrorblade_and_checks_reach() {
    const TB_ALIAS: &str = "particles/dme_trails/tb_footprints.vpcf";
    let raw = r##"
"items_game"
{
"attribute_controlled_attached_particles"
{
    "15"
    {
        "system"  "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf"
        "attach_type"  "absorigin_follow"
        "attach_entity"  "parent"
    }
}
"prefabs"
{
    "default_item" { "item_class" "dota_item_wearable" "baseitem" "1" }
    "wearable" { "item_class" "dota_item_wearable" }
    "emblem" { "item_slot" "emblem" }
    "tool" { "item_class" "dota_item_wearable" }
}
"player_loadout_slots"
{
    "0" "emblem"
}
"items"
{
    "2"
    {
        "name"  "Axe Weapon"
        "prefab"  "default_item"
        "item_slot"  "weapon"
        "model_player"  "models/heroes/axe/axe_weapon.vmdl"
        "used_by_heroes" { "npc_dota_hero_axe" "1" }
    }
    "3"
    {
        "name"  "Axe Ambient"
        "prefab"  "default_item"
        "item_slot"  "ambient_effects"
        "used_by_heroes" { "npc_dota_hero_axe" "1" }
    }
    "540"
    {
        "name"  "Terrorblade Ambient"
        "prefab"  "default_item"
        "item_slot"  "ambient_effects"
        "used_by_heroes" { "npc_dota_hero_terrorblade" "1" }
        "visuals"
        {
            "asset_modifier0"
            {
                "type"  "particle_create"
                "modifier"  "particles/units/heroes/hero_terrorblade/terrorblade_feet_effects.vpcf"
            }
        }
    }
    "9040"
    {
        "name"  "Vanguard Axe"
        "prefab"  "wearable"
        "item_slot"  "weapon"
        "model_player"  "models/items/axe/vanguard_weapon.vmdl"
        "used_by_heroes" { "npc_dota_hero_axe" "1" }
    }
    "12996"
    {
        "name"  "TI8 Emblem"
        "prefab"  "emblem"
        "visuals"
        {
            "asset_modifier0"
            {
                "type"  "particle_create"
                "modifier"  "particles/econ/events/ti8/ti8_hero_effect.vpcf"
            }
        }
    }
    "17482"
    {
        "name"  "TI10 Effects"
        "prefab"  "tool"
        "item_class"  "dota_item_wearable"
        "visuals"
        {
            "asset_modifier0"
            {
                "type"  "particle"
                "asset"  "particles/items2_fx/teleport_start.vpcf"
                "modifier"  "particles/econ/events/ti10/teleport/teleport_start_ti10_lvl1.vpcf"
            }
        }
    }
}
}
"##;
    let text = crate::items::tests::laid_out(raw, "\n");
    let before = ItemsGame::parse(text.as_bytes()).unwrap();
    let tb_pick = Pick::world(trails::SLOT, "tb_footprints").styled(13);

    assert!(is_for_heroes(&tb_pick));
    assert!(reach_nobody(std::slice::from_ref(&tb_pick), &EffectsFor::Picked));
    assert!(!reach_nobody(std::slice::from_ref(&tb_pick), &EffectsFor::Every));
    assert!(!reach_nobody(&[tb_pick.clone(), Pick::hero(AXE, "weapon", "9040")], &EffectsFor::Picked));

    let prepared_solo = prepare_for(&before, text.as_bytes(), std::slice::from_ref(&tb_pick), &|_, _| true, &EffectsFor::Every).unwrap();
    assert!(
        !prepared_solo.referenced_files().iter().any(|f| f.starts_with(trails::ALIAS_PREFIX)),
        "Prepared::referenced_files must skip generated trail alias paths"
    );
    let (solo, _) = prepared_solo.finish(&before, text.as_bytes(), false).unwrap();
    assert_eq!(solo.changes.len(), 1);
    let ch = &solo.changes[0];
    assert_eq!(ch.hero, None);
    assert_eq!(ch.slot, trails::SLOT);
    assert_eq!(ch.default_id, "");
    assert_eq!(ch.item_id, "tb_footprints");
    assert_eq!(ch.item_name, "Terrorblade Footprints");
    assert_eq!(ch.style, 13);
    assert_eq!(ch.model, None);
    assert_eq!(ch.files, vec![TB_ALIAS.to_string()]);

    let after_solo = ItemsGame::parse(&solo.bytes).unwrap();
    let axe_creates: Vec<_> = after_solo.item("3").unwrap().visuals_of_type("particle_create", true);
    assert_eq!(axe_creates.len(), 1);
    assert_eq!(axe_creates[0].str("modifier").unwrap(), TB_ALIAS.as_bytes());
    let axe_cps: Vec<_> = after_solo.item("3").unwrap().visuals_of_type("particle_control_point", true);
    assert_eq!(axe_cps.len(), 2);
    assert_eq!(axe_cps[0].str("cp_position").unwrap(), b"50 171 220");
    assert_eq!(axe_cps[1].str("cp_position").unwrap(), b"1 0 0");

    let tb_creates: Vec<_> = after_solo.item("540").unwrap().visuals_of_type("particle_create", true);
    assert_eq!(tb_creates.len(), 1, "Terrorblade 540 must replace original with aliased TB trail");
    assert_eq!(tb_creates[0].str("modifier").unwrap(), TB_ALIAS.as_bytes());
    let tb_cps: Vec<_> = after_solo.item("540").unwrap().visuals_of_type("particle_control_point", true);
    assert_eq!(tb_cps.len(), 2, "Terrorblade 540 gets CP15 and CP16 for aliased trail");

    let legacy = patch_for(&before, text.as_bytes(), &[Pick::world(trails::SLOT, "tb_cyan")], &|_, _| true, &EffectsFor::Every).unwrap();
    assert_eq!(legacy.changes[0].item_id, "tb_footprints");
    assert_eq!(legacy.changes[0].style, 13);

    let prepared_stack = prepare_for(
        &before,
        text.as_bytes(),
        &[
            Pick::hero(AXE, "weapon", "9040"),
            Pick::hero(AXE, HERO_EFFECT_SLOT, "15").styled(12),
            Pick::world(effects::EMBLEM_SLOT, "12996"),
            Pick::world("fx_teleport", "17482"),
            tb_pick.clone(),
        ],
        &|_, _| true,
        &EffectsFor::Picked,
    )
    .unwrap();
    let refs = prepared_stack.referenced_files();
    assert!(
        !refs.iter().any(|f| f.starts_with(trails::ALIAS_PREFIX) || f.starts_with(trails::HERO_FX_ALIAS_PREFIX)),
        "referenced_files must skip generated trail and hero_fx aliases: {refs:?}"
    );
    let (stacked, _) = prepared_stack.finish(&before, text.as_bytes(), false).unwrap();
    assert_eq!(stacked.changes.len(), 5);
    let after_stack = ItemsGame::parse(&stacked.bytes).unwrap();
    let axe_blocks = blocks(&after_stack, "3");
    assert!(axe_blocks.iter().any(|b| b.contains("particles/dme_fx/effect_15.vpcf")), "hero_effect alias present: {axe_blocks:?}");
    assert!(axe_blocks.iter().any(|b| b.contains("ti8_hero_effect.vpcf")), "emblem present: {axe_blocks:?}");
    assert!(axe_blocks.iter().any(|b| b.contains("teleport_start_ti10_lvl1.vpcf")), "fx_teleport present: {axe_blocks:?}");
    assert!(axe_blocks.iter().any(|b| b.contains(TB_ALIAS)), "trail alias present: {axe_blocks:?}");
    assert_eq!(after_stack.item("3").unwrap().visuals_of_type("particle_control_point", true).len(), 4, "2 CPs for hero_fx + 2 CPs for trail");
    assert_eq!(text_of(&stacked.bytes, &after_stack, "540"), text_of(text.as_bytes(), &before, "540"));

    assert!(matches!(
        patch_for(&before, text.as_bytes(), &[Pick::world(trails::SLOT, "no_such_trail")], &|_, _| true, &EffectsFor::Every),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        patch_for(&before, text.as_bytes(), &[Pick::world(trails::SLOT, "hellfire").styled(1)], &|_, _| true, &EffectsFor::Every),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        patch_for(&before, text.as_bytes(), &[Pick::world(trails::SLOT, "ethereal_flame").styled(17)], &|_, _| true, &EffectsFor::Every),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        patch_for(
            &before,
            text.as_bytes(),
            &[tb_pick, Pick::world(trails::SLOT, "hellfire")],
            &|_, _| true,
            &EffectsFor::Every
        ),
        Err(Error::Refused(_))
    ));
}

#[test]
fn emblem_carriers_prefer_model_bearing_defaults_on_ties_without_ambient_effects() {
    let text = concat!(
        "\"items_game\"\n{\n",
        "\t\"prefabs\"\n\t{\n",
        "\t\t\"default_item\" { \"item_class\" \"dota_item_wearable\" \"baseitem\" \"1\" }\n",
        "\t\t\"wearable\" { \"item_class\" \"dota_item_wearable\" }\n",
        "\t}\n",
        "\t\"items\"\n\t{\n",
        "\t\t\"1\" { \"name\" \"A Misc\" \"prefab\" \"default_item\" \"item_slot\" \"misc\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"2\" { \"name\" \"A Armor\" \"prefab\" \"default_item\" \"item_slot\" \"armor\" \"model_player\" \"models/axe/armor.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_axe\" \"1\" } }\n",
        "\t\t\"10\" { \"name\" \"B Shoulder\" \"prefab\" \"default_item\" \"item_slot\" \"shoulder\" \"used_by_heroes\" { \"npc_dota_hero_sven\" \"1\" } }\n",
        "\t\t\"11\" { \"name\" \"B Weapon\" \"prefab\" \"default_item\" \"item_slot\" \"weapon\" \"model_player\" \"models/sven/sword.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_sven\" \"1\" } }\n",
        "\t\t\"20\" { \"name\" \"Alt Shoulder\" \"prefab\" \"wearable\" \"item_slot\" \"shoulder\" \"used_by_heroes\" { \"npc_dota_hero_sven\" \"1\" } }\n",
        "\t\t\"21\" { \"name\" \"Alt Sword\" \"prefab\" \"wearable\" \"item_slot\" \"weapon\" \"used_by_heroes\" { \"npc_dota_hero_sven\" \"1\" } }\n",
        "\t\t\"30\" { \"name\" \"C Armor\" \"prefab\" \"default_item\" \"item_slot\" \"armor\" \"model_player\" \"models/lina/armor.vmdl\" \"used_by_heroes\" { \"npc_dota_hero_lina\" \"1\" } }\n",
        "\t\t\"31\" { \"name\" \"C Ambient\" \"prefab\" \"default_item\" \"item_slot\" \"ambient_effects\" \"used_by_heroes\" { \"npc_dota_hero_lina\" \"1\" } }\n",
        "\t}\n}\n",
    );
    let game = ItemsGame::parse(text.as_bytes()).unwrap();
    let carriers = emblem_carriers(&game, &[], &|_, _| true);
    let by_hero = |h: &str| carriers.iter().find(|c| c.hero == h).map(|c| (c.slot, c.default.id));
    assert_eq!(by_hero("npc_dota_hero_axe"), Some(("armor", "2")), "always_worn tie breaks toward model_player");
    assert_eq!(by_hero("npc_dota_hero_sven"), Some(("weapon", "11")), "fewest_others tie breaks toward model_player");
    assert_eq!(by_hero("npc_dota_hero_lina"), Some(("ambient_effects", "31")), "live ambient_effects still wins");

    let picked = emblem_carriers(
        &game,
        &[Pick::hero("npc_dota_hero_sven", "shoulder", "20"), Pick::hero("npc_dota_hero_sven", "weapon", "21")],
        &|_, _| true,
    );
    let sven_picked = picked.iter().find(|c| c.hero == "npc_dota_hero_sven").map(|c| (c.slot, c.default.id));
    assert_eq!(sven_picked, Some(("weapon", "11")), "picked_for tie breaks toward model_player");
}

#[test]
#[ignore = "requires a local Dota 2 installation"]
fn live_dota_verifies_apply_error_fixes() {
    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = crate::vpk::Archive::open(&dota.game_archive()).expect("open pak01_dir.vpk");
    let vanilla = archive.read(crate::engine::ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse_fast(&vanilla).unwrap();
    let heroes = crate::heroes::HeroFiles::read(&archive);
    let units = crate::heroes::UnitFiles::read(&archive);
    let live = |hero: &str, slot: &str| heroes.has_slot(hero, slot);
    let hero_model = |hero: &str| heroes.model(hero).map(str::to_string);
    let unit_model = |unit: &str| units.model(unit).map(str::to_string);
    let exists = |file: &str| archive.contains(&format!("{}_c", crate::resource::normal(file)));

    let run = |picks: &[Pick]| {
        let mut prepared = prepare_for(&game, &vanilla, picks, &live, &EffectsFor::Every).unwrap();
        let bodies = prepared.place_models_and_bodies(&game, &hero_model, &unit_model, &exists).unwrap();
        assert!(!prepared.referenced_files().iter().any(|f| f.starts_with(PRELOAD_PARTICLE_PREFIX)));
        let preload_particles = prepared.preload_particles.clone();
        let bodygroups = prepared.bodygroups.clone();
        let hero_skins = prepared.hero_skins.clone();
        let (patched, _) = prepared.finish(&game, &vanilla, false).unwrap();
        (patched, bodies, preload_particles, bodygroups, hero_skins)
    };

    for weapon in ["7818", "7873", "9597", "12561", "18492", "24174", "31062"] {
        let (patched, _, preload, _, hero_skins) = run(&[Pick::hero(TROLL, "weapon", weapon)]);
        assert!(
            patched.placed.iter().any(|p| p.at.eq_ignore_ascii_case("models/heroes/troll_warlord/troll_warlord_weapons.vmdl")),
            "Troll weapon {weapon} must place: {:?}",
            patched.placed
        );
        assert!(preload.is_empty(), "Troll weapon {weapon} must have 0 unplaced models: {preload:?}");
        if weapon == "7818" {
            assert!(hero_skins.is_empty(), "auto_style_rule 7818 style 1 skin must not fire unconditionally");
        }
    }

    const LS: &str = "npc_dota_hero_life_stealer";
    let (ls0, _, ls0_pre, ls0_bg, _) = run(&[Pick::hero(LS, PERSONA_SELECTOR, "31136")]);
    assert!(ls0_pre.is_empty(), "LS 31136 Style 0 unplaced: {ls0_pre:?}");
    assert!(ls0.placed.iter().any(|p| p.model.contains("ls_carnival_gears.vmdl")));
    assert_eq!(ls0_bg, vec![(LS.to_string(), vec![("hand_r".to_string(), 0), ("hand_l".to_string(), 1)])]);

    let (ls1, _, ls1_pre, ls1_bg, _) = run(&[Pick::hero(LS, PERSONA_SELECTOR, "31136").styled(1)]);
    assert!(ls1_pre.is_empty(), "LS 31136 Style 1 unplaced: {ls1_pre:?}");
    assert!(ls1.placed.iter().any(|p| p.model.contains("ls_carnival_gears_alt.vmdl")));
    assert_eq!(ls1_bg, vec![(LS.to_string(), vec![("hand_r".to_string(), 0), ("hand_l".to_string(), 1)])]);

    let (tide_p, _, tide_pre, _, _) = run(&[Pick::hero(TIDE, PERSONA_SELECTOR, "31356")]);
    assert!(tide_pre.is_empty(), "Tide 31356 unplaced: {tide_pre:?}");
    assert!(tide_p.placed.iter().any(|p| p.model.contains("tidehunter_carnival_back.vmdl")));

    let (sven_p, _, sven_pre, _, _) = run(&[Pick::hero(SVEN, PERSONA_SELECTOR, "36258")]);
    assert!(sven_pre.is_empty(), "Sven 36258 unplaced: {sven_pre:?}");
    assert!(sven_p.placed.iter().any(|p| p.model.contains("dark_carnival_sven_back_gears.vmdl")));

    let (t0, _, t0_pp, t0_bg, t0_sk) = run(&[Pick::hero(TIDE, "hero_base", "37143"), Pick::hero(TIDE, "head", "4129")]);
    assert_eq!(t0_bg, vec![(TIDE.to_string(), vec![("arm_l".to_string(), 1)])]);
    assert!(t0_sk.is_empty());
    assert_eq!(t0_pp.len(), 1);
    assert_eq!(t0_pp[0].1, "particles/dme_preload/tidehunter.vpcf");
    let t0_after = ItemsGame::parse_fast(&t0.bytes).unwrap();
    let bg_4092 = t0_after.item("4092").unwrap().visuals_of_type("bodygroup_visibility", true);
    assert!(bg_4092.iter().any(|b| b.str("asset").unwrap().eq_ignore_ascii_case(b"models/heroes/tidehunter/tidehunter.vmdl")));

    let (t1, _, t1_pp, _, _) = run(&[Pick::hero(TIDE, "hero_base", "37143").styled(1), Pick::hero(TIDE, "head", "4129")]);
    let t1_after = ItemsGame::parse_fast(&t1.bytes).unwrap();
    assert_eq!(t1_after.item("582").unwrap().model, Some(EMPTY_MODEL));
    assert!(t1_pp.is_empty(), "prop_null hide must not be preloaded: {t1_pp:?}");

    let (_, _, _, _, t2_sk) = run(&[Pick::hero(TIDE, "hero_base", "37143").styled(2)]);
    assert_eq!(t2_sk, vec![(TIDE.to_string(), 1)]);

    let es_head_id = game
        .items()
        .iter()
        .find(|item| {
            !item.is_default()
                && item.used_by(ES)
                && game.slot(item).as_deref() == Some("head")
                && item.model.is_some_and(|m| {
                    game.item("12692")
                        .unwrap()
                        .visuals_of_type("model", false)
                        .iter()
                        .any(|b| b.str("asset").and_then(as_text).is_some_and(|a| a.eq_ignore_ascii_case(m)))
                })
        })
        .unwrap()
        .id;
    let pf_slot = game.slot(game.item("12692").unwrap()).unwrap();
    let (es_p, _, es_pp, _, _) = run(&[Pick::hero(ES, &pf_slot, "12692"), Pick::hero(ES, "head", es_head_id)]);
    let es_head_def = game.default_item(Some(ES), "head").unwrap().id;
    let es_after = ItemsGame::parse_fast(&es_p.bytes).unwrap();
    assert_ne!(es_after.item(es_head_def).unwrap().model, game.item(es_head_id).unwrap().model, "ES mp=False head must be refitted");
    assert!(!es_pp[0].2.is_empty() && es_pp[0].1 == "particles/dme_preload/earthshaker.vpcf");

    const NS: &str = "npc_dota_hero_night_stalker";
    let ns_head_id = game
        .items()
        .iter()
        .find(|item| {
            !item.is_default()
                && item.used_by(NS)
                && game.slot(item).as_deref() == Some("head")
                && item.model.is_some()
                && item.block.str("model_player1").is_some()
        })
        .unwrap()
        .id;
    let (_, _, ns_pp, _, _) = run(&[Pick::hero(NS, "head", ns_head_id)]);
    assert_eq!(ns_pp[0].1, "particles/dme_preload/night_stalker.vpcf");
    assert!(ns_pp[0].2.len() >= 2, "NS head must preload both model_player and model_player1: {ns_pp:?}");

    const MORPH: &str = "npc_dota_hero_morphling";
    let (m_p, _, m_pp, _, _) = run(&[Pick::hero(MORPH, PERSONA_SELECTOR, "36193")]);
    assert!(!m_pp[0].2.is_empty() && m_pp[0].1 == "particles/dme_preload/morphling.vpcf", "Morphling Automaton preloads its mp=False neck_persona_1 model: {m_pp:?}");
    assert!(!m_p.changes.is_empty());

    const TECHIES: &str = "npc_dota_hero_techies";
    let (_, _, _, tech_bg, _) = run(&[Pick::hero(TECHIES, "head", "34341"), Pick::hero(TECHIES, "shoulder", "34342")]);
    assert_eq!(tech_bg, vec![(TECHIES.to_string(), vec![("spleen".to_string(), 1), ("squee".to_string(), 1)])]);

    let (_, _, _, _, p0_sk) = run(&[Pick::hero(PUDGE, "hero_base", "7756")]);
    assert_eq!(p0_sk, vec![(PUDGE.to_string(), 1)]);
    let (_, _, _, _, p1_sk) = run(&[Pick::hero(PUDGE, "hero_base", "7756").styled(1)]);
    assert_eq!(p1_sk, vec![(PUDGE.to_string(), 2)]);

    const AM: &str = "npc_dota_hero_antimage";
    let (_, am1_bodies, _, _, am1_sk) = run(&[Pick::hero(AM, "armor_persona_1", "35833")]);
    assert!(am1_bodies.iter().any(|p| p.model.contains("antimage_female_kirin.vmdl")), "AM Kirin 35833 body must win over Wei: {am1_bodies:?}");
    assert_eq!(am1_sk, vec![(AM.to_string(), 1)]);
    let (_, am3_bodies, _, _, am3_sk) = run(&[Pick::hero(AM, "armor_persona_1", "35843")]);
    assert!(am3_bodies.iter().any(|p| p.model.contains("antimage_female_kirin_rainbow.vmdl")));
    assert_eq!(am3_sk, vec![(AM.to_string(), 3)]);

    let (_, _, _, _, lina_sk) = run(&[Pick::hero(LINA, "head", "4794")]);
    assert_eq!(lina_sk, vec![(LINA.to_string(), 1)]);

    const WR: &str = "npc_dota_hero_windrunner";
    let (_, wr_bodies, _, _, _) = run(&[Pick::hero(WR, "shoulder", "33641"), Pick::hero(WR, "hero_base", "13806")]);
    let wr_body = wr_bodies.iter().find(|p| p.at.eq_ignore_ascii_case("models/heroes/windrunner/windrunner.vmdl")).unwrap();
    assert!(!wr_body.model.contains("mh_windrunner_zinogre.vmdl"), "WR Arcana base must win over non-Arcana Zinogre: {wr_body:?}");

    let (rub_p, rub_bodies, _, _, _) = run(&[Pick::hero(RUBICK, "back", "12451")]);
    assert_eq!(rub_bodies.len(), 1, "Rubick 12451 must place ONLY rubick body, no cross-hero summons: {rub_bodies:?}");
    assert!(rub_bodies[0].model.contains("rubick_arcana_base.vmdl"));
    let rub_back_def = rub_p.changes[0].default_id.as_str();
    let rub_after = ItemsGame::parse_fast(&rub_p.bytes).unwrap();
    assert_eq!(rub_after.item(rub_back_def).unwrap().visuals_of_type("entity_model", true).len(), 1);
    assert!(rub_after.item(rub_back_def).unwrap().visuals_of_type("hero_model_change", true).is_empty());
}
