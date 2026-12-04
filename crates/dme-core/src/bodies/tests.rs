use super::*;

fn items_game(items: &str) -> String {
    format!("\"items_game\"\n{{\n\"items\"\n{{\n{items}\n}}\n}}\n")
}

fn default_item(id: &str, hero: &str, visuals: &str) -> String {
    format!(
        "\"{id}\"\n{{\n\"name\" \"Default {id}\"\n\"prefab\" \"default_item\"\n\"item_slot\" \"weapon\"\n\"used_by_heroes\"\n{{\n\"{hero}\" \"1\"\n}}\n\"visuals\"\n{{\n{visuals}\n}}\n}}\n"
    )
}

fn block(kind: &str, asset: &str, modifier: &str, more: &str) -> String {
    format!("\"asset_modifier\"\n{{\n\"type\" \"{kind}\"\n\"asset\" \"{asset}\"\n\"modifier\" \"{modifier}\"\n{more}\n}}\n")
}

fn swap(from: &str, model: &str) -> Swap {
    Swap { from: from.to_string(), model: model.to_string() }
}

#[test]
fn the_swaps_are_the_bodies_and_forms_the_rewrite_gave_default_items_of_heroes() {
    let wolf = "models/heroes/lycan/lycan_wolf.vmdl";
    let before = items_game(&[default_item("1", "npc_dota_hero_axe", ""), default_item("2", "npc_dota_hero_lycan", &block("hero_model_change", wolf, wolf, ""))].concat());
    let axe = [
        block("entity_model", "npc_dota_hero_axe", "models/items/axe/bare.vmdl", ""),
        block("entity_model", "npc_dota_hero_axe", "models/items/axe/bare_gold.vmdl", "\"style\" \"1\""),
        block("entity_model", "npc_dota_observer_wards", "models/items/wards/eye.vmdl", ""),
        block("model", "models/heroes/axe/axe_weapon.vmdl", "models/items/axe/fists.vmdl", ""),
        block("sound", "Hero_Axe.Attack", "Hero_Axe.Attack.Jungle", ""),
    ]
    .concat();
    let lycan = [block("hero_model_change", wolf, wolf, ""), block("hero_model_change", wolf, "models/items/lycan/grey_wolf.vmdl", "\"style\" \"0\"")].concat();
    let after = items_game(&[default_item("1", "npc_dota_hero_axe", &axe), default_item("2", "npc_dota_hero_lycan", &lycan)].concat());
    let (before, after) = (ItemsGame::parse(before.as_bytes()).unwrap(), ItemsGame::parse(after.as_bytes()).unwrap());
    assert_eq!(
        swaps(&before, &after),
        vec![swap("npc_dota_hero_axe", "models/items/axe/bare.vmdl"), swap(wolf, "models/items/lycan/grey_wolf.vmdl")],
        "not another style's, not a ward's, not a piece's model, and not what the default item swapped already"
    );
    assert!(swaps(&before, &before).is_empty());
}

fn hero_model(hero: &str) -> Option<String> {
    (hero == "npc_dota_hero_axe").then(|| "models/heroes/axe/axe.vmdl".to_string())
}

#[test]
fn a_body_goes_where_the_heros_own_or_the_forms_is() {
    let swaps = [swap("npc_dota_hero_axe", "models/items/axe/bare.vmdl"), swap("models/heroes/lycan/lycan_wolf.vmdl", "models/items/lycan/grey_wolf.vmdl")];
    let (placed, left) = placements(&swaps, &hero_model, &|_| true, &[]);
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        placed,
        vec![
            Placed { at: "models/heroes/axe/axe.vmdl".to_string(), model: "models/items/axe/bare.vmdl".to_string() },
            Placed { at: "models/heroes/lycan/lycan_wolf.vmdl".to_string(), model: "models/items/lycan/grey_wolf.vmdl".to_string() },
        ]
    );
}

#[test]
fn bodies_that_cannot_be_put_in_place_are_left_with_why() {
    let swaps = [
        swap("npc_dota_hero_lion", "models/items/lion/body.vmdl"),
        swap("models/props_gameplay/frog.vmdl", "models/items/hex/fish.vmdl"),
        swap("models/heroes/lycan/lycan_wolf.vmdl", "models/heroes/lycan/lycan_wolf.vmdl"),
        swap("models/heroes/lycan/lycan_wolf.vmdl", "models/items/lycan/gone.vmdl"),
        swap("npc_dota_hero_axe", "models/items/axe/bare.vmdl"),
        swap("npc_dota_hero_axe", "models/items/axe/other.vmdl"),
    ];
    let taken = [Placed { at: "Models/Heroes/Axe/Axe.vmdl".to_string(), model: "models/items/axe/piece.vmdl".to_string() }];
    let (placed, left) = placements(&swaps, &hero_model, &|model| !model.contains("gone"), &[]);
    assert_eq!(placed.len(), 1);
    let whys: Vec<&str> = left.iter().map(|(_, why)| *why).collect();
    assert_eq!(
        whys,
        [
            "the hero's own file names no body",
            "what it swaps is not a hero's own model",
            "it swaps the model for itself",
            "the game does not have the item's model",
            "another pick puts a model there already",
        ]
    );
    let (placed, left) = placements(&swaps[4..5], &hero_model, &|_| true, &taken);
    assert!(placed.is_empty(), "a model put in place for a piece keeps its place");
    assert_eq!(left.len(), 1);
}

#[test]
fn place_all_rewrites_hero_summon_and_ward_modifiers_back_to_default_paths() {
    let before = format!(
        "\"items_game\"\n{{\n\"player_loadout_slots\" {{ \"0\" \"ward\" }}\n\"prefabs\" {{ \"ward\" {{ \"item_slot\" \"ward\" \"baseitem\" \"1\" }} }}\n\"items\"\n{{\n{}{}{}\n}}\n}}\n",
        default_item("1", "npc_dota_hero_axe", ""),
        default_item("2", "npc_dota_hero_phoenix", ""),
        "\"596\"\n{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\"\n{\n\"asset_modifier0\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_observer_wards\" \"modifier\" \"models/props_gameplay/default_ward.vmdl\" }\n\"asset_modifier1\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_sentry_wards\" \"modifier\" \"models/props_gameplay/default_ward.vmdl\" }\n}\n}\n",
    );
    let after = format!(
        "\"items_game\"\n{{\n\"player_loadout_slots\" {{ \"0\" \"ward\" }}\n\"prefabs\" {{ \"ward\" {{ \"item_slot\" \"ward\" \"baseitem\" \"1\" }} }}\n\"items\"\n{{\n{}{}{}\n}}\n}}\n",
        default_item("1", "npc_dota_hero_axe", &block("entity_model", "npc_dota_hero_axe", "models/items/axe/bare.vmdl", "")),
        default_item("2", "npc_dota_hero_phoenix", &block("entity_model", "npc_dota_phoenix_sun", "models/items/phoenix/sun.vmdl", "")),
        "\"596\"\n{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\"\n{\n\"asset_modifier0\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_observer_wards\" \"modifier\" \"models/items/wards/eye.vmdl\" }\n\"asset_modifier1\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_sentry_wards\" \"modifier\" \"models/items/wards/eye.vmdl\" }\n}\n}\n",
    );
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new(), bare: Default::default() };
    let unit_model = |unit: &str| match unit {
        "npc_dota_phoenix_sun" => Some("models/heroes/phoenix/phoenix_egg.vmdl".to_string()),
        "npc_dota_observer_wards" | "npc_dota_sentry_wards" => Some("models/props_gameplay/default_ward.vmdl".to_string()),
        _ => None,
    };
    let placed = place_all(&before_game, &mut patched, &hero_model, &unit_model, &|_| true).unwrap();
    assert_eq!(
        placed,
        vec![
            Placed { at: "models/heroes/axe/axe.vmdl".to_string(), model: "models/items/axe/bare.vmdl".to_string() },
            Placed { at: "models/heroes/phoenix/phoenix_egg.vmdl".to_string(), model: "models/items/phoenix/sun.vmdl".to_string() },
            Placed { at: "models/props_gameplay/default_ward.vmdl".to_string(), model: "models/items/wards/eye.vmdl".to_string() },
        ]
    );
    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(rewritten.item("1").unwrap().visuals_of_type("entity_model", true)[0].str("modifier").unwrap(), b"models/heroes/axe/axe.vmdl");
    assert_eq!(rewritten.item("2").unwrap().visuals_of_type("entity_model", true)[0].str("modifier").unwrap(), b"models/heroes/phoenix/phoenix_egg.vmdl");
    let ward_mods = rewritten.item("596").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(ward_mods.len(), 2);
    assert_eq!(ward_mods[0].str("modifier").unwrap(), b"models/props_gameplay/default_ward.vmdl");
    assert_eq!(ward_mods[1].str("modifier").unwrap(), b"models/props_gameplay/default_ward.vmdl");
}

#[test]
fn place_all_handles_distinct_ward_models_world_creeps_and_strips_unplaceable() {
    let before = format!(
        "\"items_game\"\n{{\n\"player_loadout_slots\" {{ \"0\" \"ward\" \"1\" \"radiant_creeps\" }}\n\"prefabs\" {{ \"ward\" {{ \"item_slot\" \"ward\" \"baseitem\" \"1\" }} \"creeps\" {{ \"item_slot\" \"radiant_creeps\" \"baseitem\" \"1\" }} }}\n\"items\"\n{{\n{}\n\"596\"\n{{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\" {{}}\n}}\n\"597\"\n{{\n\"name\" \"Default Creeps\"\n\"prefab\" \"creeps\"\n\"visuals\" {{}}\n}}\n}}\n}}\n",
        default_item("1", "npc_dota_hero_axe", ""),
    );
    let after = format!(
        "\"items_game\"\n{{\n\"player_loadout_slots\" {{ \"0\" \"ward\" \"1\" \"radiant_creeps\" }}\n\"prefabs\" {{ \"ward\" {{ \"item_slot\" \"ward\" \"baseitem\" \"1\" }} \"creeps\" {{ \"item_slot\" \"radiant_creeps\" \"baseitem\" \"1\" }} }}\n\"items\"\n{{\n{}\n\"596\"\n{{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\"\n{{\n\"asset_modifier0\" {{ \"type\" \"entity_model\" \"asset\" \"npc_dota_observer_wards\" \"modifier\" \"models/items/wards/obs_a.vmdl\" }}\n\"asset_modifier1\" {{ \"type\" \"entity_model\" \"asset\" \"npc_dota_sentry_wards\" \"modifier\" \"models/items/wards/sentry_b.vmdl\" }}\n\"asset_modifier2\" {{ \"type\" \"additional_wearable\" \"asset\" \"models/items/wards/extra.vmdl\" }}\n}}\n}}\n\"597\"\n{{\n\"name\" \"Default Creeps\"\n\"prefab\" \"creeps\"\n\"visuals\"\n{{\n\"asset_modifier0\" {{ \"type\" \"entity_model\" \"asset\" \"npc_dota_creep_goodguys_melee\" \"modifier\" \"models/items/creeps/fancy_melee.vmdl\" }}\n\"asset_modifier1\" {{ \"type\" \"entity_model\" \"asset\" \"npc_dota_unknown_unit\" \"modifier\" \"models/items/creeps/unprecached.vmdl\" }}\n}}\n}}\n}}\n}}\n",
        default_item("1", "NPC_DOTA_HERO_AXE", &block("entity_model", "NPC_DOTA_HERO_AXE", "models/items/axe/bare.vmdl", "")),
    );
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new(), bare: Default::default() };
    let unit_model = |unit: &str| match unit.to_ascii_lowercase().as_str() {
        "npc_dota_observer_wards" | "npc_dota_sentry_wards" => Some("models/props_gameplay/default_ward.vmdl".to_string()),
        "npc_dota_creep_goodguys_melee" => Some("models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl".to_string()),
        _ => None,
    };
    let placed = place_all(&before_game, &mut patched, &hero_model, &unit_model, &|_| true).unwrap();
    assert!(placed.contains(&Placed { at: "models/heroes/axe/axe.vmdl".to_string(), model: "models/items/axe/bare.vmdl".to_string() }));
    assert!(placed.contains(&Placed { at: "models/props_gameplay/default_ward.vmdl".to_string(), model: "models/items/wards/obs_a.vmdl".to_string() }));
    assert!(placed.contains(&Placed {
        at: "models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl".to_string(),
        model: "models/items/creeps/fancy_melee.vmdl".to_string()
    }));
    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let ward_mods = rewritten.item("596").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(ward_mods.len(), 2);
    assert_eq!(ward_mods[0].str("modifier").unwrap(), b"models/props_gameplay/default_ward.vmdl");
    assert_eq!(ward_mods[1].str("modifier").unwrap(), b"models/props_gameplay/default_ward.vmdl");
    assert!(rewritten.item("596").unwrap().visuals_of_type("additional_wearable", true).is_empty());
    let creep_mods = rewritten.item("597").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(creep_mods.len(), 1);
    assert_eq!(creep_mods[0].str("modifier").unwrap(), b"models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl");
}

fn fake_vmdl(refs: &[&str], data: &[u8]) -> Vec<u8> {
    let mut rerl = Vec::new();
    rerl.extend_from_slice(&8u32.to_le_bytes());
    rerl.extend_from_slice(&(refs.len() as u32).to_le_bytes());
    let str_base = 8 + 16 * refs.len();
    let mut strings = Vec::new();
    for (idx, path) in refs.iter().enumerate() {
        let rid = resource::murmur64b(path.as_bytes(), 0xEDAB_CDEF);
        let entry_at = 8 + 16 * idx;
        let soff = (str_base + strings.len() - (entry_at + 8)) as u32;
        rerl.extend_from_slice(&rid.to_le_bytes());
        rerl.extend_from_slice(&soff.to_le_bytes());
        rerl.extend_from_slice(&0u32.to_le_bytes());
        strings.extend_from_slice(path.as_bytes());
        strings.push(0);
    }
    rerl.extend_from_slice(&strings);

    let rerl_start = 40usize;
    let data_start = rerl_start + rerl.len();
    let total = data_start + data.len();
    let mut file = Vec::with_capacity(total);
    file.extend_from_slice(&(total as u32).to_le_bytes());
    file.extend_from_slice(&12u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&8u32.to_le_bytes());
    file.extend_from_slice(&2u32.to_le_bytes());
    file.extend_from_slice(b"RERL");
    file.extend_from_slice(&((rerl_start - 20) as u32).to_le_bytes());
    file.extend_from_slice(&(rerl.len() as u32).to_le_bytes());
    file.extend_from_slice(b"DATA");
    file.extend_from_slice(&((data_start - 32) as u32).to_le_bytes());
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(&rerl);
    file.extend_from_slice(data);
    file
}

#[test]
fn murmur64b_matches_valves_source2_resource_id() {
    assert_eq!(
        resource::murmur64b(b"models/heroes/tiny/tiny_01/tiny_01.vmdl", 0xEDAB_CDEF),
        0xf75a_10f9_80b5_a4b1
    );
}

#[test]
fn alias_path_keeps_exact_byte_length() {
    for path in [
        "models/heroes/tiny/tiny_01/tiny_01.vmdl",
        "models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl",
        "models/creeps/roshan/roshan.vmdl",
        "models/props_gameplay/default_ward.vmdl",
        "models/props_structures/tower_good.vmdl",
        "particles/models/heroes/tidehunter/tidehunter_chain_model.vmdl",
    ] {
        let alias = alias_path(path).unwrap();
        assert_eq!(alias.len(), path.len());
        assert_ne!(alias, path);
    }
}

#[test]
fn break_reference_cycles_redirects_direct_and_indirect_kv3_v5_and_v3_models() {
    use crate::kv3::{self, Value, earlier};

    let tiny_target = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let creep_target = "models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl";
    let flag_target = "models/creeps/lane_creeps/creep_radiant_melee/radiant_flagbearer.vmdl";

    let mut template = vec![5, b'3', b'V', b'K'];
    template.resize(20 + 25 * 4, 0);
    let tiny_data = kv3::write(
        &Value::Object(vec![("m_refAnimIncludeModels".to_string(), Value::String(Some(tiny_target.to_string())))]),
        &template,
    )
    .unwrap();
    let tiny_vmdl = fake_vmdl(&[tiny_target], &tiny_data);

    let creep_doc = earlier::Document::made(
        3,
        1,
        Value::Object(vec![("m_refAnimIncludeModels".to_string(), Value::String(Some(creep_target.to_string())))]),
    );
    let creep_data = creep_doc.write().unwrap();
    let creep_vmdl = fake_vmdl(&[creep_target], &creep_data);

    let mut placed_files = vec![
        (format!("{tiny_target}_c"), tiny_vmdl),
        (format!("{creep_target}_c"), creep_vmdl.clone()),
        (format!("{flag_target}_c"), creep_vmdl),
    ];
    let vanilla_tiny = b"VANILLA_TINY_BYTES".to_vec();
    let vanilla_creep = b"VANILLA_CREEP_BYTES".to_vec();
    let redirected = break_reference_cycles(&mut placed_files, &mut |path| {
        if path == format!("{tiny_target}_c") {
            Ok(Some(vanilla_tiny.clone()))
        } else if path == format!("{creep_target}_c") {
            Ok(Some(vanilla_creep.clone()))
        } else {
            Ok(None)
        }
    })
    .unwrap();

    assert_eq!(redirected, 3);
    let tiny_alias = alias_path(tiny_target).unwrap();
    let creep_alias = alias_path(creep_target).unwrap();

    assert!(placed_files.iter().any(|(p, d)| p == &format!("{tiny_alias}_c") && d == &vanilla_tiny));
    assert!(placed_files.iter().any(|(p, d)| p == &format!("{creep_alias}_c") && d == &vanilla_creep));

    let tiny_out = &placed_files[0].1;
    assert_eq!(resource::references(tiny_out).unwrap(), vec![tiny_alias.clone()]);
    let tiny_val = kv3::Compiled::parse(tiny_out).unwrap().values().unwrap();
    assert_eq!(tiny_val.get("m_refAnimIncludeModels"), Some(&Value::String(Some(tiny_alias))));

    for idx in [1, 2] {
        let out = &placed_files[idx].1;
        assert_eq!(resource::references(out).unwrap(), vec![creep_alias.clone()]);
        let doc = earlier::read(kv3::Compiled::parse(out).unwrap().data()).unwrap();
        assert_eq!(doc.root.get("m_refAnimIncludeModels"), Some(&Value::String(Some(creep_alias.clone()))));
    }
}

#[test]
fn break_reference_cycles_breaks_two_hop_indirect_cycle_through_vanilla_copy() {
    use crate::kv3::{self, Value};

    let target_a = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let target_b = "models/heroes/tiny/tiny_02/tiny_02.vmdl";
    let mut template = vec![5, b'3', b'V', b'K'];
    template.resize(20 + 25 * 4, 0);

    let vmdl_pointing_to = |ref_path: &str| {
        let data = kv3::write(
            &Value::Object(vec![("m_refAnimIncludeModels".to_string(), Value::String(Some(ref_path.to_string())))]),
            &template,
        )
        .unwrap();
        fake_vmdl(&[ref_path], &data)
    };

    let cosmetic_a = vmdl_pointing_to(target_b);
    let cosmetic_b = fake_vmdl(&[], &template);
    let vanilla_a = fake_vmdl(&[], &template);
    let vanilla_b = vmdl_pointing_to(target_a);

    let mut placed_files = vec![(format!("{target_a}_c"), cosmetic_a), (format!("{target_b}_c"), cosmetic_b)];
    let redirected = break_reference_cycles(&mut placed_files, &mut |path| {
        if path == format!("{target_a}_c") {
            Ok(Some(vanilla_a.clone()))
        } else if path == format!("{target_b}_c") {
            Ok(Some(vanilla_b.clone()))
        } else {
            Ok(None)
        }
    })
    .unwrap();

    assert_eq!(redirected, 2, "both cosmetic A and vanilla copy B must be redirected");
    let alias_a = alias_path(target_a).unwrap();
    let alias_b = alias_path(target_b).unwrap();

    assert_eq!(resource::references(&placed_files[0].1).unwrap(), vec![alias_b.clone()]);
    let copy_b = placed_files.iter().find(|(p, _)| p == &format!("{alias_b}_c")).map(|(_, d)| d).unwrap();
    assert_eq!(resource::references(copy_b).unwrap(), vec![alias_a.clone()]);
    let copy_b_val = kv3::Compiled::parse(copy_b).unwrap().values().unwrap();
    assert_eq!(copy_b_val.get("m_refAnimIncludeModels"), Some(&Value::String(Some(alias_a.clone()))));
    assert!(placed_files.iter().any(|(p, _)| p == &format!("{alias_a}_c")));
}

#[test]
fn place_all_strips_missing_modifier_even_when_target_already_claimed() {
    let before = "\"items_game\"\n{\n\"player_loadout_slots\" { \"0\" \"ward\" }\n\"prefabs\" { \"ward\" { \"item_slot\" \"ward\" \"baseitem\" \"1\" } }\n\"items\"\n{\n\"596\"\n{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\" {}\n}\n}\n}\n";
    let after = "\"items_game\"\n{\n\"player_loadout_slots\" { \"0\" \"ward\" }\n\"prefabs\" { \"ward\" { \"item_slot\" \"ward\" \"baseitem\" \"1\" } }\n\"items\"\n{\n\"596\"\n{\n\"name\" \"Default Ward\"\n\"prefab\" \"ward\"\n\"visuals\"\n{\n\"asset_modifier0\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_observer_wards\" \"modifier\" \"models/items/wards/obs_a.vmdl\" }\n\"asset_modifier1\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_sentry_wards\" \"modifier\" \"models/items/wards/missing_sentry.vmdl\" }\n}\n}\n}\n}\n";
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.as_bytes().to_vec(), changes: Vec::new(), placed: Vec::new(), bare: Default::default() };
    let unit_model = |unit: &str| match unit {
        "npc_dota_observer_wards" | "npc_dota_sentry_wards" => Some("models/props_gameplay/default_ward.vmdl".to_string()),
        _ => None,
    };
    let placed = place_all(&before_game, &mut patched, &hero_model, &unit_model, &|m| !m.contains("missing")).unwrap();
    assert_eq!(placed.len(), 1);
    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let ward_mods = rewritten.item("596").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(ward_mods.len(), 1, "missing modifier must be stripped instead of masked by claimed target");
    assert_eq!(ward_mods[0].str("asset").unwrap(), b"npc_dota_observer_wards");
}
