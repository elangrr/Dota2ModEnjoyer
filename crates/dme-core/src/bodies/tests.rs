use super::*;
use crate::apply::Patched;
use crate::items::ItemsGame;
use crate::kv3::{self, Value, earlier, kind, tests::{object, text}};
use crate::trees::tests::archive_of;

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

fn place_all(
    before: &ItemsGame<'_>,
    patched: &mut Patched,
    hero_model: &dyn Fn(&str) -> Option<String>,
    unit_model: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<Vec<Placed>> {
    let mut items: Vec<&Item<'_>> = before.items().iter().filter(|item| item.is_default() || before.is_base(item)).collect();
    items.sort_by_key(|item| match before.slot(item).as_deref() {
        Some("hero_base") => 0,
        Some(apply::PERSONA_SELECTOR) => 2,
        _ => 1,
    });
    let mut placed = Vec::new();
    let mut claimed: FxHashMap<String, String> = patched.placed.iter().map(|entry| (resource::normal(&entry.at), resource::normal(&entry.model))).collect();
    let mut ctx = RewriteCtx { claimed: &mut claimed, placed: &mut placed, hero_model, unit_model, exists };
    rewrite_each(&items, &mut patched.bytes, |src, own, pair, visuals| rewrite_visuals(src, own, pair, visuals, false, &mut ctx))?;
    let by_source = build_by_source(&claimed, &placed);
    rewrite_each(&items, &mut patched.bytes, |src, _, pair, visuals| rewrite_asset_refs(src, pair, visuals, &by_source))?;
    Ok(placed)
}

fn rewrite_each(
    items: &[&Item<'_>],
    bytes: &mut Vec<u8>,
    mut rewrite: impl FnMut(&[u8], &Item<'_>, &Pair<'_>, Block<'_>) -> Option<Vec<u8>>,
) -> Result<()> {
    let after = ItemsGame::parse(bytes)?;
    let mut edits = Vec::new();
    for own in items {
        let block = after.item(own.id).unwrap().block;
        if let Some(pair) = block.pairs().find(|pair| pair.key == b"visuals")
            && let Some(written) = rewrite(bytes, own, &pair, pair.value.as_block().unwrap())
        {
            edits.push((pair.start..pair.end, written));
        }
    }
    *bytes = apply::splice(bytes, edits)?;
    Ok(())
}

#[test]
fn the_bodies_and_forms_put_in_place_are_those_the_rewrite_gave_default_items_of_heroes() {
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
    let game = ItemsGame::parse(before.as_bytes()).unwrap();
    let unit_model = |unit: &str| (unit == "npc_dota_observer_wards").then(|| "models/props_gameplay/default_ward.vmdl".to_string());
    let place = |bytes: &str| {
        let mut patched = Patched { bytes: bytes.as_bytes().to_vec(), changes: Vec::new(), placed: Vec::new() };
        (place_all(&game, &mut patched, &hero_model, &unit_model, &|_| true).unwrap(), patched.bytes)
    };
    let (placed, bytes) = place(&after);
    assert_eq!(
        placed,
        vec![
            Placed { at: "models/heroes/axe/axe.vmdl".to_string(), model: "models/items/axe/bare.vmdl".to_string() },
            Placed { at: wolf.to_string(), model: "models/items/lycan/grey_wolf.vmdl".to_string() },
        ],
        "not another style's, not a ward's, not a piece's model, and not what the default item swapped already"
    );
    let rewritten = ItemsGame::parse(&bytes).unwrap();
    let modifiers = |id: &str, kind: &str| -> Vec<String> {
        let blocks = rewritten.item(id).unwrap().visuals_of_type(kind, true);
        blocks.iter().map(|block| String::from_utf8_lossy(block.str("modifier").unwrap()).into_owned()).collect()
    };
    assert_eq!(modifiers("1", "entity_model"), ["models/heroes/axe/axe.vmdl"], "the other style's body and the ward are taken out");
    assert_eq!(modifiers("1", "model"), ["models/items/axe/fists.vmdl"]);
    assert_eq!(modifiers("1", "sound"), ["Hero_Axe.Attack.Jungle"]);
    assert_eq!(modifiers("2", "hero_model_change"), [wolf, wolf]);
    assert_eq!(place(&before), (Vec::new(), before.clone().into_bytes()), "items as they were place nothing and stay as they are");
}

fn hero_model(hero: &str) -> Option<String> {
    (hero == "npc_dota_hero_axe").then(|| "models/heroes/axe/axe.vmdl".to_string())
}

#[test]
fn a_body_goes_where_the_heros_own_or_the_forms_is() {
    let swaps = [swap("npc_dota_hero_axe", "models/items/axe/bare.vmdl"), swap("models/heroes/lycan/lycan_wolf.vmdl", "models/items/lycan/grey_wolf.vmdl")];
    let (placed, left) = placements(&swaps, &hero_model, &|_| true);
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
    let (placed, left) = placements(&swaps, &hero_model, &|model| !model.contains("gone"));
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
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new() };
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
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new() };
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

pub(crate) fn fake_vmdl(refs: &[&str], data: &[u8]) -> Vec<u8> {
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

fn empty_kv3() -> Vec<u8> {
    let mut block = vec![5, b'3', b'V', b'K'];
    block.resize(20 + 25 * 4, 0);
    block
}

fn vmdl_pointing_to(path: &str) -> Vec<u8> {
    fake_vmdl(&[path], &kv3::write(&object(&[("m_refAnimIncludeModels", text(path))]), &empty_kv3()).unwrap())
}

fn vmdl_with_refs(paths: &[&str]) -> Vec<u8> {
    let list = Value::Array(paths.iter().map(|path| text(path)).collect());
    fake_vmdl(paths, &kv3::write(&object(&[("m_refAnimIncludeModels", list)]), &empty_kv3()).unwrap())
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
    let tiny_target = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let creep_target = "models/creeps/lane_creeps/creep_radiant_melee/radiant_melee.vmdl";
    let flag_target = "models/creeps/lane_creeps/creep_radiant_melee/radiant_flagbearer.vmdl";

    let tiny_vmdl = vmdl_pointing_to(tiny_target);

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
    let archive = archive_of(&[(format!("{tiny_target}_c"), &vanilla_tiny), (format!("{creep_target}_c"), &vanilla_creep)]);
    let redirected = break_reference_cycles_in_archive(&mut placed_files, &archive, &OpenFiles::default()).unwrap();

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
    let target_a = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let target_b = "models/heroes/tiny/tiny_02/tiny_02.vmdl";

    let cosmetic_a = vmdl_pointing_to(target_b);
    let cosmetic_b = fake_vmdl(&[], &empty_kv3());
    let vanilla_a = fake_vmdl(&[], &empty_kv3());
    let vanilla_b = vmdl_pointing_to(target_a);

    let mut placed_files = vec![(format!("{target_a}_c"), cosmetic_a), (format!("{target_b}_c"), cosmetic_b)];
    let archive = archive_of(&[(format!("{target_a}_c"), vanilla_a), (format!("{target_b}_c"), vanilla_b)]);
    let redirected = break_reference_cycles_in_archive(&mut placed_files, &archive, &OpenFiles::default()).unwrap();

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
    let mut patched = Patched { bytes: after.as_bytes().to_vec(), changes: Vec::new(), placed: Vec::new() };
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

#[test]
fn a_body_does_not_take_the_place_of_a_piece_that_is_there_already() {
    let game = items_game(&default_item("1", "npc_dota_hero_axe", ""));
    let game = ItemsGame::parse(game.as_bytes()).unwrap();
    let after = items_game(&default_item("1", "npc_dota_hero_axe", &block("entity_model", "npc_dota_hero_axe", "models/items/axe/bare.vmdl", "")));
    let piece = Placed { at: "Models/Heroes/Axe/Axe.vmdl".to_string(), model: "models/items/axe/piece.vmdl".to_string() };
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: vec![piece.clone()] };
    assert_eq!(place_all(&game, &mut patched, &hero_model, &|_| None, &|_| true).unwrap(), []);
    assert_eq!(patched.placed, [piece]);
    assert!(!String::from_utf8(patched.bytes).unwrap().contains("bare.vmdl"), "the body that is not there is not asked for");
}

#[test]
fn multibyte_utf8_crossing_byte_14_does_not_panic_in_placements_or_place_all() {
    let asset = "abcdefghijklm\u{4E2D}rest";
    assert!(!asset.is_char_boundary(14));

    let (placed, left) = placements(&[swap(asset, "models/items/axe/bare.vmdl")], &hero_model, &|_| true);
    assert!(placed.is_empty());
    assert_eq!(left.len(), 1);

    let before = items_game(&default_item("1", "npc_dota_hero_axe", ""));
    let after = items_game(&default_item("1", "npc_dota_hero_axe", &block("entity_model", asset, "models/items/axe/bare.vmdl", "")));
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new() };
    let placed = place_all(&before_game, &mut patched, &hero_model, &|_| None, &|_| true).unwrap();
    assert!(placed.is_empty());
}

#[test]
fn break_reference_cycles_in_archive_redirects_other_stock_tiny_sets_for_non_self_ref_cosmetic() {
    use crate::vpk::{self, Archive, OpenFiles, PackFile};
    use std::path::PathBuf;

    let tiny_01 = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let tiny_02 = "models/heroes/tiny/tiny_02/tiny_02.vmdl";

    let vanilla_01 = fake_vmdl(&[], &empty_kv3());
    let vanilla_02 = fake_vmdl(&[], &empty_kv3());
    let glacial_01 = vmdl_with_refs(&[tiny_01]);
    let glacial_02 = vmdl_with_refs(&[tiny_02]);
    let scarlet_01 = vmdl_with_refs(&[tiny_01]);
    let unrelated_axe = fake_vmdl(&[], &empty_kv3());
    let majesty_01 = fake_vmdl(&[], &empty_kv3());
    let majesty_02 = fake_vmdl(&[], &empty_kv3());

    let archive_entries = [
        (format!("{tiny_01}_c"), vanilla_01.as_slice()),
        (format!("{tiny_02}_c"), vanilla_02.as_slice()),
        ("models/items/tiny/glacial/glacial_tiny01.vmdl_c".to_string(), glacial_01.as_slice()),
        ("models/items/tiny/glacial/glacial_tiny02.vmdl_c".to_string(), glacial_02.as_slice()),
        ("models/items/tiny/scarlet_quarry/scarlet_quarry01.vmdl_c".to_string(), scarlet_01.as_slice()),
        ("models/items/axe/unrelated.vmdl_c".to_string(), unrelated_axe.as_slice()),
    ];
    let pack_files: Vec<PackFile<'_>> = archive_entries.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&pack_files).unwrap()).unwrap();
    let open = OpenFiles::default();

    let mut placed_files = vec![(format!("{tiny_01}_c"), majesty_01), (format!("{tiny_02}_c"), majesty_02)];
    let redirected = break_reference_cycles_in_archive(&mut placed_files, &archive, &open).unwrap();
    assert_eq!(redirected, 3, "all 3 stock Tiny set models referencing tiny_01..02 must be redirected");

    let alias_01 = alias_path(tiny_01).unwrap();
    let alias_02 = alias_path(tiny_02).unwrap();
    assert!(placed_files.iter().any(|(p, d)| p == &format!("{alias_01}_c") && d == &vanilla_01));
    assert!(placed_files.iter().any(|(p, d)| p == &format!("{alias_02}_c") && d == &vanilla_02));

    for (stock_path, expected_alias) in [
        ("models/items/tiny/glacial/glacial_tiny01.vmdl_c", &alias_01),
        ("models/items/tiny/glacial/glacial_tiny02.vmdl_c", &alias_02),
        ("models/items/tiny/scarlet_quarry/scarlet_quarry01.vmdl_c", &alias_01),
    ] {
        let bytes = placed_files.iter().find(|(p, _)| p == stock_path).map(|(_, d)| d).expect(stock_path);
        assert_eq!(resource::references(bytes).unwrap(), vec![expected_alias.clone()]);
        let val = kv3::Compiled::parse(bytes).unwrap().values().unwrap();
        assert_eq!(
            val.get("m_refAnimIncludeModels"),
            Some(&Value::Array(vec![Value::String(Some(expected_alias.clone()))]))
        );
    }
    assert!(!placed_files.iter().any(|(p, _)| p.contains("unrelated")));
}

#[test]
fn break_reference_cycles_in_archive_redirects_lane_creeps_and_roshan_halloween_in_one_pass() {
    use crate::vpk::{self, Archive, OpenFiles, PackFile};
    use std::path::PathBuf;

    let melee = "models/creeps/lane_creeps/creep_bad_melee/creep_bad_melee.vmdl";
    let flag = "models/creeps/lane_creeps/creep_bad_melee/creep_bad_flagbearer.vmdl";
    let roshan = "models/creeps/roshan/roshan.vmdl";

    let vanilla_melee = fake_vmdl(&[], &empty_kv3());
    let vanilla_flag = vmdl_with_refs(&[melee]);
    let vanilla_roshan = fake_vmdl(&[], &empty_kv3());
    let stock_creep_multi = vmdl_with_refs(&[flag, melee]);
    let stock_greeviled = vmdl_with_refs(&[roshan]);
    let custom_cosmetic = fake_vmdl(&[], &empty_kv3());

    let archive_entries = [
        (format!("{melee}_c"), vanilla_melee.as_slice()),
        (format!("{flag}_c"), vanilla_flag.as_slice()),
        (format!("{roshan}_c"), vanilla_roshan.as_slice()),
        ("models/creeps/lane_creeps/creep_2021_dire/creep_2021_dire_flagbearer_melee.vmdl_c".to_string(), stock_creep_multi.as_slice()),
        ("models/creeps/roshan_halloween/roshan_greeviled.vmdl_c".to_string(), stock_greeviled.as_slice()),
    ];
    let pack_files: Vec<PackFile<'_>> = archive_entries.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&pack_files).unwrap()).unwrap();
    let open = OpenFiles::default();

    let mut placed_files = vec![
        (format!("{melee}_c"), custom_cosmetic.clone()),
        (format!("{flag}_c"), custom_cosmetic.clone()),
        (format!("{roshan}_c"), custom_cosmetic),
    ];
    let redirected = break_reference_cycles_in_archive(&mut placed_files, &archive, &open).unwrap();
    assert_eq!(redirected, 3);

    let alias_melee = alias_path(melee).unwrap();
    let alias_flag = alias_path(flag).unwrap();
    let alias_roshan = alias_path(roshan).unwrap();

    let out_creep = placed_files
        .iter()
        .find(|(p, _)| p == "models/creeps/lane_creeps/creep_2021_dire/creep_2021_dire_flagbearer_melee.vmdl_c")
        .map(|(_, d)| d)
        .unwrap();
    assert_eq!(resource::references(out_creep).unwrap(), vec![alias_flag.clone(), alias_melee.clone()]);

    let out_flag_alias = placed_files
        .iter()
        .find(|(p, _)| p == &format!("{alias_flag}_c"))
        .map(|(_, d)| d)
        .unwrap();
    assert_eq!(resource::references(out_flag_alias).unwrap(), vec![alias_melee.clone()]);

    let out_rosh = placed_files
        .iter()
        .find(|(p, _)| p == "models/creeps/roshan_halloween/roshan_greeviled.vmdl_c")
        .map(|(_, d)| d)
        .unwrap();
    assert_eq!(resource::references(out_rosh).unwrap(), vec![alias_roshan]);
}

#[test]
fn place_all_rewrites_bodygroup_visibility_and_default_idle_expression_assets() {
    let tide_vanilla = "models/heroes/tidehunter/tidehunter.vmdl";
    let tide_arcana = "models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl";
    let dk_vanilla = "models/heroes/dragon_knight/dragon_knight_dragon.vmdl";
    let dk_persona = "models/heroes/dragon_knight_persona/dk_persona_dragon.vmdl";

    let tide_bgv = block("bodygroup_visibility", tide_arcana, "arm_l", "\"value\" \"1\"");
    let before = items_game(&[
        default_item("34", "npc_dota_hero_tidehunter", &tide_bgv),
        default_item("583", "npc_dota_hero_tidehunter", ""),
        default_item("748", "npc_dota_hero_dragon_knight", ""),
        default_item("904", "npc_dota_hero_tidehunter", ""),
    ].concat());

    let dk_visuals = [
        block("default_idle_expression", dk_persona, "scenes/dragon_knight/dragon_knight_exp_idle_slyrak_01.vcd", ""),
        block("default_idle_expression", "scenes/dragon_knight/dragon_knight_exp_idle_01.vcd", "scenes/dragon_knight/dragon_knight_davion_exp_idle_01.vcd", ""),
        block("hero_model_change", dk_vanilla, dk_persona, ""),
    ]
    .concat();
    let after = items_game(&[
        default_item("34", "npc_dota_hero_tidehunter", &tide_bgv),
        default_item("583", "npc_dota_hero_tidehunter", &tide_bgv),
        default_item("748", "npc_dota_hero_dragon_knight", &dk_visuals),
        default_item("904", "npc_dota_hero_tidehunter", &block("entity_model", "npc_dota_hero_tidehunter", tide_arcana, "")),
    ].concat());

    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched {
        bytes: after.into_bytes(),
        changes: Vec::new(),
        placed: vec![Placed {
            at: "models/heroes/antimage/antimage_arms.vmdl".to_string(),
            model: apply::EMPTY_MODEL.to_string(),
        }],
    };
    let hero_models = |hero: &str| match hero {
        "npc_dota_hero_tidehunter" => Some(tide_vanilla.to_string()),
        _ => None,
    };

    let placed = place_all(&before_game, &mut patched, &hero_models, &|_| None, &|_| true).unwrap();
    assert_eq!(placed.len(), 2);

    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    assert_eq!(rewritten.item("34").unwrap().visuals_of_type("bodygroup_visibility", true)[0].str("asset").unwrap(), tide_vanilla.as_bytes());
    assert_eq!(rewritten.item("583").unwrap().visuals_of_type("bodygroup_visibility", true)[0].str("asset").unwrap(), tide_vanilla.as_bytes());

    let dk_die = rewritten.item("748").unwrap().visuals_of_type("default_idle_expression", true);
    assert_eq!(dk_die.len(), 2);
    assert_eq!(dk_die[0].str("asset").unwrap(), dk_vanilla.as_bytes());
    assert_eq!(dk_die[1].str("asset").unwrap(), b"scenes/dragon_knight/dragon_knight_exp_idle_01.vcd");
}

#[test]
fn ancient_events_keep_only_declared_and_available_client_models() {
    let before = br#""items_game" {
        "player_loadout_slots" { "0" "roshan" }
        "items" { "1" { "name" "Default Roshan" "baseitem" "1" "item_slot" "roshan" } }
    }"#;
    let after = br#""items_game" {
        "player_loadout_slots" { "0" "roshan" }
        "items" { "1" { "name" "Default Roshan" "baseitem" "1" "item_slot" "roshan" "visuals" {
            "asset_modifier" { "type" "gameevent_ancient_animation" "random_clientside_model_assets" { "bird" "1" "missing" "1" } }
            "asset_modifier" { "type" "entity_clientside_model" "asset" "bird" "modifier" "models/mh_monsters/bird.vmdl" }
            "asset_modifier" { "type" "entity_clientside_model" "asset" "other" "modifier" "models/mh_monsters/other.vmdl" }
            "asset_modifier" { "type" "entity_clientside_model" "asset" "missing" "modifier" "models/mh_monsters/missing.vmdl" }
        } } }
    }"#;
    let game = ItemsGame::parse(before).unwrap();
    let mut patched = Patched { bytes: after.to_vec(), changes: Vec::new(), placed: Vec::new() };
    place_all(&game, &mut patched, &|_| None, &|_| None, &|path| !path.contains("missing")).unwrap();
    let result = std::str::from_utf8(&patched.bytes).unwrap();
    assert!(result.contains("bird.vmdl"));
    assert!(!result.contains("missing.vmdl") && !result.contains("other.vmdl"));
}

#[test]
fn place_all_handles_empty_modifier_and_strips_replace_animations_on_rewritten_clientside_models() {
    let before = "\"items_game\"\n{\n\"player_loadout_slots\" { \"0\" \"direcreeps\" \"1\" \"pet_effigy\" }\n\"prefabs\" { \"direcreeps\" { \"item_slot\" \"direcreeps\" \"baseitem\" \"1\" } \"pet\" { \"item_slot\" \"pet_effigy\" \"baseitem\" \"1\" } }\n\"items\"\n{\n\"597\"\n{\n\"name\" \"Default Dire Creeps\"\n\"prefab\" \"direcreeps\"\n\"visuals\" {}\n}\n\"598\"\n{\n\"name\" \"Default Pet\"\n\"prefab\" \"pet\"\n\"visuals\" {}\n}\n}\n}\n";
    let after = "\"items_game\"\n{\n\"player_loadout_slots\" { \"0\" \"direcreeps\" \"1\" \"pet_effigy\" }\n\"prefabs\" { \"direcreeps\" { \"item_slot\" \"direcreeps\" \"baseitem\" \"1\" } \"pet\" { \"item_slot\" \"pet_effigy\" \"baseitem\" \"1\" } }\n\"items\"\n{\n\"597\"\n{\n\"name\" \"Default Dire Creeps\"\n\"prefab\" \"direcreeps\"\n\"visuals\"\n{\n\"asset_modifier0\"\n{\n\"type\" \"entity_clientside_model\"\n\"asset\" \"npc_dota_creep_badguys_melee\"\n\"modifier\" \"models/creeps/lane_creeps/creep_dc_dire/creep_dc_dire_melee.vmdl\"\n\"replace_animations\" \"1\"\n\"portrait_activity\" \"ACT_DOTA_IDLE\"\n}\n}\n}\n\"598\"\n{\n\"name\" \"Default Pet\"\n\"prefab\" \"pet\"\n\"visuals\"\n{\n\"asset_modifier0\" { \"type\" \"entity_model\" \"asset\" \"models/pets/poogie/poogie.vmdl\" }\n\"asset_modifier1\" { \"type\" \"entity_model\" \"asset\" \"npc_dota_neutral_kobold\" \"modifier\" \"\" }\n}\n}\n}\n}\n";
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.as_bytes().to_vec(), changes: Vec::new(), placed: Vec::new() };
    let unit_model = |unit: &str| match unit {
        "npc_dota_creep_badguys_melee" => Some("models/creeps/lane_creeps/creep_bad_melee/creep_bad_melee.vmdl".to_string()),
        _ => None,
    };

    let placed = place_all(&before_game, &mut patched, &hero_model, &unit_model, &|_| true).unwrap();
    assert_eq!(
        placed,
        vec![Placed {
            at: "models/creeps/lane_creeps/creep_bad_melee/creep_bad_melee.vmdl".to_string(),
            model: "models/creeps/lane_creeps/creep_dc_dire/creep_dc_dire_melee.vmdl".to_string(),
        }],
        "empty modifier must never be treated as a model path"
    );

    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let ecm = rewritten.item("597").unwrap().visuals_of_type("entity_clientside_model", true);
    assert_eq!(ecm.len(), 1);
    assert_eq!(ecm[0].str("modifier").unwrap(), b"models/creeps/lane_creeps/creep_bad_melee/creep_bad_melee.vmdl");
    assert!(ecm[0].get("replace_animations").is_none(), "replace_animations is removed when modifier is rewritten to the unit's own default model");
    assert_eq!(ecm[0].str("portrait_activity").unwrap(), b"ACT_DOTA_IDLE", "other keys on the block are preserved");

    let pet_mods = rewritten.item("598").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(pet_mods.len(), 1, "unprecached empty-modifier .vmdl asset (Poogie) is stripped while non-.vmdl entry is kept");
    assert_eq!(pet_mods[0].str("asset").unwrap(), b"npc_dota_neutral_kobold");
}

#[test]
fn break_reference_cycles_in_archive_parallel_scan_and_redirect_is_deterministic() {
    use crate::vpk::{self, Archive, OpenFiles, PackFile};
    use std::path::PathBuf;

    let tiny_01 = "models/heroes/tiny/tiny_01/tiny_01.vmdl";

    let vanilla_tiny = fake_vmdl(&[], &empty_kv3());
    let picked_tiny = fake_vmdl(&[], &empty_kv3());
    let mut archive_files: Vec<(String, Vec<u8>)> = vec![(format!("{tiny_01}_c"), vanilla_tiny.clone())];
    for i in 0..6 {
        archive_files.push((format!("models/items/tiny/set_{i:02}/body.vmdl_c"), vmdl_pointing_to(tiny_01)));
    }
    for i in 6..10 {
        archive_files.push((format!("models/items/tiny/set_{i:02}/other.vmdl_c"), fake_vmdl(&[], &empty_kv3())));
    }
    let packed: Vec<PackFile<'_>> = archive_files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
    let open = OpenFiles::default();

    let mut placed_files = vec![(format!("{tiny_01}_c"), picked_tiny)];
    let redirected = break_reference_cycles_in_archive(&mut placed_files, &archive, &open).unwrap();
    assert_eq!(redirected, 6);
    let mut repeated = vec![placed_files[0].clone()];
    assert_eq!(break_reference_cycles_in_archive(&mut repeated, &archive, &open).unwrap(), redirected);
    assert_eq!(repeated, placed_files);
    let alias = alias_path(tiny_01).unwrap();
    let extra_paths: Vec<&str> = placed_files[1..7].iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        extra_paths,
        [
            "models/items/tiny/set_00/body.vmdl_c",
            "models/items/tiny/set_01/body.vmdl_c",
            "models/items/tiny/set_02/body.vmdl_c",
            "models/items/tiny/set_03/body.vmdl_c",
            "models/items/tiny/set_04/body.vmdl_c",
            "models/items/tiny/set_05/body.vmdl_c",
        ],
        "parallel results must merge in deterministic sorted path order"
    );
    for (_, bytes) in &placed_files[1..7] {
        assert_eq!(resource::references(bytes).unwrap(), vec![alias.clone()]);
    }
    assert!(placed_files.iter().any(|(p, d)| p == &format!("{alias}_c") && d == &vanilla_tiny));
}

#[test]
fn work_in_chunks_keeps_the_order_and_gives_back_the_first_thing_that_went_wrong() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let items: Vec<usize> = (0..40).collect();
    let open = OpenFiles::default();
    let callers = std::ptr::from_ref(&open).addr();
    let (parts, with_callers) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let run = |enough: usize, wrong: usize, panics: usize| {
        for count in [&parts, &with_callers] {
            count.store(0, Ordering::SeqCst);
        }
        in_chunks(&items, enough, &open, ("a model", "it panicked"), |slice, open| {
            parts.fetch_add(1, Ordering::SeqCst);
            with_callers.fetch_add(usize::from(std::ptr::from_ref(open).addr() == callers), Ordering::SeqCst);
            assert!(!slice.contains(&panics));
            if slice.contains(&wrong) {
                return Err(Error::format("a model", "it is broken"));
            }
            std::thread::sleep(std::time::Duration::from_millis(if slice[0] == 0 { 40 } else { 0 }));
            Ok(slice.iter().map(|item| item * 2).collect())
        })
    };
    let counts = || [&parts, &with_callers].map(|count| count.load(Ordering::SeqCst));
    let doubled: Vec<usize> = items.iter().map(|item| item * 2).collect();
    assert_eq!(run(41, 99, 99).unwrap(), doubled);
    assert_eq!(counts(), [1, 1], "too few for threads: in one go, with the files the caller has open");
    assert_eq!(run(40, 99, 99).unwrap(), doubled);
    let healthy = counts();
    assert!(healthy[0] > 1 && healthy[1] == 0, "a thread never shares the caller's open files");
    for (wrong, panics, says) in [(0, 39, "it is broken"), (39, 0, "it panicked")] {
        let error = run(40, wrong, panics).unwrap_err().to_string();
        assert!(error.contains("a model") && error.contains(says), "{error}");
        assert_eq!(counts(), healthy, "the other chunks are not left out");
    }
}

#[test]
fn tier_4_tower_assets_without_npc_prefix_resolve_and_place_for_radiant_and_dire() {
    let before = concat!(
        "\"items_game\"\n{\n",
        "\"player_loadout_slots\" { \"0\" \"radiant_towers\" \"1\" \"dire_towers\" }\n",
        "\"prefabs\" { \"radiant_towers\" { \"item_slot\" \"radiant_towers\" \"baseitem\" \"1\" } \"dire_towers\" { \"item_slot\" \"dire_towers\" \"baseitem\" \"1\" } }\n",
        "\"items\"\n{\n",
        "\"1001\" { \"name\" \"Default Radiant Towers\" \"prefab\" \"radiant_towers\" \"visuals\" {} }\n",
        "\"1002\" { \"name\" \"Default Dire Towers\" \"prefab\" \"dire_towers\" \"visuals\" {} }\n",
        "}\n}\n",
    );
    let after = concat!(
        "\"items_game\"\n{\n",
        "\"player_loadout_slots\" { \"0\" \"radiant_towers\" \"1\" \"dire_towers\" }\n",
        "\"prefabs\" { \"radiant_towers\" { \"item_slot\" \"radiant_towers\" \"baseitem\" \"1\" } \"dire_towers\" { \"item_slot\" \"dire_towers\" \"baseitem\" \"1\" } }\n",
        "\"items\"\n{\n",
        "\"1001\"\n{\n\"name\" \"Default Radiant Towers\"\n\"prefab\" \"radiant_towers\"\n\"visuals\"\n{\n",
        "\"asset_modifier0\" { \"type\" \"entity_clientside_model\" \"asset\" \"dota_goodguys_tower4_top\" \"modifier\" \"models/items/world/towers/radiant_tower_2021/radiant_tower_2021.vmdl\" }\n",
        "\"asset_modifier1\" { \"type\" \"entity_clientside_model\" \"asset\" \"dota_goodguys_tower4_bot\" \"modifier\" \"models/items/world/towers/radiant_tower_2021/radiant_tower_2021_right.vmdl\" }\n",
        "}\n}\n",
        "\"1002\"\n{\n\"name\" \"Default Dire Towers\"\n\"prefab\" \"dire_towers\"\n\"visuals\"\n{\n",
        "\"asset_modifier0\" { \"type\" \"entity_clientside_model\" \"asset\" \"dota_badguys_tower4_top\" \"modifier\" \"models/items/world/towers/dire_tower_2021/dire_tower_2021_right.vmdl\" }\n",
        "\"asset_modifier1\" { \"type\" \"entity_clientside_model\" \"asset\" \"dota_badguys_tower4_bot\" \"modifier\" \"models/items/world/towers/dire_tower_2021/dire_tower_2021.vmdl\" }\n",
        "}\n}\n",
        "}\n}\n",
    );
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after.as_bytes().to_vec(), changes: Vec::new(), placed: Vec::new() };
    let mut units = crate::heroes::UnitFiles::default();
    units.add(
        br#""DOTAUnits" {
            "npc_dota_goodguys_tower4" { "Model" "models/props_structures/tower_good.vmdl" }
            "npc_dota_badguys_tower4" { "Model" "models/props_structures/dire_tower002.vmdl" }
        }"#,
    );
    let unit_model = |unit: &str| units.model(unit).map(str::to_string);
    let placed = place_all(&before_game, &mut patched, &hero_model, &unit_model, &|_| true).unwrap();
    assert_eq!(
        placed,
        vec![
            Placed {
                at: "models/props_structures/tower_good.vmdl".to_string(),
                model: "models/items/world/towers/radiant_tower_2021/radiant_tower_2021.vmdl".to_string(),
            },
            Placed {
                at: "models/props_structures/dire_tower002.vmdl".to_string(),
                model: "models/items/world/towers/dire_tower_2021/dire_tower_2021_right.vmdl".to_string(),
            },
        ]
    );
    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let rad = rewritten.item("1001").unwrap().visuals_of_type("entity_clientside_model", true);
    assert_eq!(rad.len(), 2, "both Radiant Tier-4 tower blocks are kept, not stripped");
    for block in rad {
        assert_eq!(block.str("modifier").unwrap(), b"models/props_structures/tower_good.vmdl");
    }
    let dire = rewritten.item("1002").unwrap().visuals_of_type("entity_clientside_model", true);
    assert_eq!(dire.len(), 2, "both Dire Tier-4 tower blocks are kept, not stripped");
    for block in dire {
        assert_eq!(block.str("modifier").unwrap(), b"models/props_structures/dire_tower002.vmdl");
    }
}

fn fake_vmdl_blocks(blocks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let aligned: Vec<_> = blocks.iter().map(|&(tag, payload)| (tag, 16, payload)).collect();
    crate::resource::tests::build_multi_block_file(&aligned)
}

#[test]
fn patch_vmdl_data_bakes_modeldoc_and_bare_bodygroups_across_v5_and_v4() {
    let guid = [0x7C; 16];
    let root = Value::Object(vec![
        (
            "m_meshGroups".to_string(),
            Value::Typed(
                kind::SHORT_ARRAY,
                kind::STRING,
                vec![
                    text("hand_l_@0_#&0"),
                    text("hand_l_@1_#&1"),
                    text("hand_l_@2_#&2"),
                    text("hand_r_@0_#&0"),
                    text("hand_r_@1_#&1"),
                    text("autodefault"),
                ],
            ),
        ),
        ("m_nDefaultMeshGroupMask".to_string(), Value::Int(kind::UINT32, 41)),
    ]);

    for (ver, data_blk) in [
        (5u8, kv3::encode_block_uncompressed(guid, &root).unwrap()),
        (4u8, earlier::Document::made(4, 1, root.clone()).write().unwrap()),
    ] {
        let vmdl = fake_vmdl_blocks(&[(b"DATA", &data_blk)]);
        let same = [("hand_l".to_string(), 0u32), ("HAND_R".to_string(), 0u32)];
        assert!(patch_vmdl_data(&vmdl, &same, None).unwrap().is_none(), "v{ver} unchanged must return None");

        let rules = [("HAND_L".to_string(), 2u32), ("hand_r".to_string(), 1u32), ("unknown_group".to_string(), 1u32)];
        let patched = patch_vmdl_data(&vmdl, &rules, None).unwrap().expect("must patch bodygroups");
        let decoded = kv3::decode_block(resource::block(&patched, b"DATA").unwrap().unwrap()).unwrap();
        assert_eq!(decoded.version(), ver);
        assert_eq!(decoded.value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64), Some(4 | 16 | 32));
        assert!(patch_vmdl_data(&patched, &rules, None).unwrap().is_none());
    }

    let bare_root = Value::Object(vec![
        ("m_meshGroups".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::STRING, vec![text("cape"), text("helmet")])),
        ("m_nDefaultMeshGroupMask".to_string(), Value::Plain(kind::UINT64_ONE)),
    ]);
    let bare_vmdl = fake_vmdl_blocks(&[(b"DATA", &kv3::encode_block_uncompressed(guid, &bare_root).unwrap())]);
    let patched = patch_vmdl_data(&bare_vmdl, &[("cape".to_string(), 0), ("helmet".to_string(), 1)], None)
        .unwrap()
        .expect("must patch bare groups");
    let decoded = kv3::decode_block(resource::block(&patched, b"DATA").unwrap().unwrap()).unwrap();
    assert_eq!(decoded.value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64), Some(2));
}

#[test]
fn patch_vmdl_data_bakes_skin_in_data_and_all_embedded_mdat_blocks() {
    let guid = [0x7C; 16];

    let m0_a = "materials/models/heroes/lina/lina_base.vmat";
    let m0_b = "materials/models/heroes/lina/lina_trim.vmat";
    let m1_a = "materials/models/heroes/lina/lina_base_flamehair_color.vmat";
    let m1_b = "materials/models/heroes/lina/lina_trim_flamehair.vmat";
    let m2_a = "materials/models/heroes/lina/lina_base_flamehair_calavera_color.vmat";
    let m2_b = "materials/models/heroes/lina/lina_trim_calavera.vmat";

    let make_data = |arr_kind: u8| {
        object(&[
            (
                "m_materialGroups",
                Value::Typed(
                    arr_kind,
                    kind::OBJECT,
                    vec![
                        object(&[("m_name", text("default")), ("m_materials", Value::TypedMarked(arr_kind, kind::STRING, 1, vec![text(m0_a), text(m0_b)]))]),
                        object(&[("m_name", text("1")), ("m_materials", Value::TypedMarked(arr_kind, kind::STRING, 1, vec![text(m1_a), text(m1_b)]))]),
                        object(&[("m_name", text("2")), ("m_materials", Value::TypedMarked(arr_kind, kind::STRING, 1, vec![text(m2_a), text(m2_b)]))]),
                    ],
                ),
            ),
            ("m_nDefaultMeshGroupMask", Value::Int(kind::UINT64, -1)),
        ])
    };
    let make_mdat = |mat: &str| object(&[("m_material", Value::Marked(1, Box::new(text(mat)))), ("m_nDrawCall", Value::Int(kind::INT32, 7))]);

    for ver in [5u8, 4u8] {
        let (data_blk, mdat0, mdat1) = if ver == 5 {
            (
                kv3::encode_block_uncompressed(guid, &make_data(kind::SHORT_ARRAY)).unwrap(),
                kv3::encode_block_uncompressed(guid, &make_mdat(m0_a)).unwrap(),
                kv3::encode_block_uncompressed(guid, &make_mdat(m0_b)).unwrap(),
            )
        } else {
            (
                earlier::Document::made(4, 1, make_data(kind::SHORT_ARRAY)).write().unwrap(),
                earlier::Document::made(4, 1, make_mdat(m0_a)).write().unwrap(),
                earlier::Document::made(4, 1, make_mdat(m0_b)).write().unwrap(),
            )
        };
        let aseq_sentinel = b"ASEQ_UNTOUCHED_PAYLOAD";
        let vmdl = fake_vmdl_blocks(&[(b"MDAT", &mdat0), (b"MDAT", &mdat1), (b"ASEQ", aseq_sentinel), (b"DATA", &data_blk)]);

        assert!(patch_vmdl_data(&vmdl, &[], Some(0)).unwrap().is_none());
        assert!(patch_vmdl_data(&vmdl, &[], Some(99)).unwrap().is_none());

        let patched = patch_vmdl_data(&vmdl, &[], Some(2)).unwrap().expect("must bake skin 2");
        assert_eq!(resource::block(&patched, b"ASEQ").unwrap(), Some(aseq_sentinel.as_slice()));

        let decoded_data = kv3::decode_block(resource::block(&patched, b"DATA").unwrap().unwrap()).unwrap();
        let groups = decoded_data.value.get("m_materialGroups").and_then(Value::as_array).unwrap();
        assert_eq!(groups[0].get("m_name").and_then(Value::as_str), Some("default"));
        assert_eq!(
            groups[0].get("m_materials"),
            Some(&Value::TypedMarked(kind::SHORT_ARRAY, kind::STRING, 1, vec![text(m2_a), text(m2_b)]))
        );
        assert_eq!(groups[2].get("m_materials"), groups[0].get("m_materials"));

        let blocks = resource::block_table(&patched, "test").unwrap();
        let mdats: Vec<&[u8]> = blocks
            .iter()
            .filter(|b| &b.name == b"MDAT")
            .map(|b| &patched[b.start..b.start + b.len])
            .collect();
        assert_eq!(mdats.len(), 2);
        assert_eq!(
            kv3::decode_block(mdats[0]).unwrap().value.get("m_material"),
            Some(&Value::Marked(1, Box::new(text(m2_a))))
        );
        assert_eq!(
            kv3::decode_block(mdats[1]).unwrap().value.get("m_material"),
            Some(&Value::Marked(1, Box::new(text(m2_b))))
        );

        assert!(patch_vmdl_data(&patched, &[], Some(2)).unwrap().is_none());
    }
}

#[test]
fn build_preload_vpcf_names_its_models_and_round_trips() {
    use crate::kv3::Compiled;

    let expected = vec![
        "models/items/earthshaker/head_a/head_a.vmdl".to_string(),
        "models/items/nightstalker/night_form.vmdl".to_string(),
    ];
    let vpcf = build_preload_vpcf(&expected).unwrap();

    let blocks = resource::block_table(&vpcf, "preload").unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(&blocks[0].name, b"RERL");
    assert_eq!(&blocks[1].name, b"DATA");
    assert_eq!(blocks[0].start % 16, 0);
    assert_eq!(blocks[1].start % 16, 0);

    let refs = resource::references(&vpcf).unwrap();
    assert_eq!(refs, expected);

    let rerl = &vpcf[blocks[0].start..blocks[0].start + blocks[0].len];
    let entries_off = u32::from_le_bytes(rerl[0..4].try_into().unwrap()) as usize;
    for (idx, path) in expected.iter().enumerate() {
        let entry = entries_off + idx * 16;
        let rid = u64::from_le_bytes(rerl[entry..entry + 8].try_into().unwrap());
        assert_eq!(rid, resource::murmur64b(path.as_bytes(), 0xEDAB_CDEF));
    }

    let compiled = Compiled::parse(&vpcf).unwrap();
    let root = compiled.values().unwrap();
    assert_eq!(root.get("_class").and_then(Value::as_str), Some("CParticleSystemDefinition"));
    assert_eq!(root.get("m_nMaxParticles").and_then(Value::as_u64), Some(0));
    let cp_cfgs = root.get("m_controlPointConfigurations").and_then(Value::as_array).unwrap();
    let drivers = cp_cfgs[0].get("m_drivers").and_then(Value::as_array).unwrap();
    assert_eq!(drivers[0].get("m_entityName").and_then(Value::as_str), Some("parent"));
    let renderers = root.get("m_Renderers").and_then(Value::as_array).unwrap();
    assert_eq!(renderers[0].get("_class").and_then(Value::as_str), Some("C_OP_RenderModels"));
    assert_eq!(renderers[0].get("m_bDisableOperator"), Some(&Value::Plain(kv3::kind::TRUE)));
    let model_list = renderers[0].get("m_ModelList").and_then(Value::as_array).unwrap();
    assert_eq!(model_list.len(), 2);
    assert_eq!(
        model_list[0].get("m_model"),
        Some(&Value::Marked(1, Box::new(Value::String(Some(expected[0].clone())))))
    );
}

#[test]
fn rubick_arcana_keeps_rubick_body_and_strips_cross_hero_summons() {
    let rubick_arcana_vis = [
        block("entity_model", "npc_dota_hero_rubick", "models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl", ""),
        block("entity_model", "npc_dota_phoenix_sun", "models/items/rubick/rubick_arcana/rubick_arcana_phoenix_egg.vmdl", ""),
        block("hero_model_change", "models/heroes/lycan/lycan_wolf.vmdl", "models/heroes/lycan/lycan_wolf_rubick.vmdl", ""),
        block("hero_model_change", "models/heroes/ringmaster/ringmaster_box.vmdl", "models/heroes/ringmaster/ringmaster_box.vmdl", "\"skin\" \"1\""),
    ]
    .concat();
    let phoenix_vis = block("entity_model", "npc_dota_phoenix_sun", "models/items/phoenix/custom_egg.vmdl", "");

    let before = items_game(&[
        default_item("226", "npc_dota_hero_rubick", ""),
        default_item("627", "npc_dota_hero_phoenix", ""),
    ].concat());
    let after = items_game(&[
        default_item("226", "npc_dota_hero_rubick", &rubick_arcana_vis),
        default_item("627", "npc_dota_hero_phoenix", &phoenix_vis),
    ].concat());

    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();

    let mut patched = Patched { bytes: after.into_bytes(), changes: Vec::new(), placed: Vec::new() };
    let hero_models = |hero: &str| match hero {
        "npc_dota_hero_rubick" => Some("models/heroes/rubick/rubick.vmdl".to_string()),
        _ => None,
    };
    let unit_models = |unit: &str| match unit {
        "npc_dota_phoenix_sun" => Some("models/heroes/phoenix/phoenix_egg.vmdl".to_string()),
        _ => None,
    };
    let placed = place_all(&before_game, &mut patched, &hero_models, &unit_models, &|_| true).unwrap();
    assert_eq!(
        placed,
        vec![
            Placed {
                at: "models/heroes/rubick/rubick.vmdl".to_string(),
                model: "models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl".to_string(),
            },
            Placed {
                at: "models/heroes/phoenix/phoenix_egg.vmdl".to_string(),
                model: "models/items/phoenix/custom_egg.vmdl".to_string(),
            },
        ],
        "Rubick must not hijack Phoenix's egg or Lycan's wolf"
    );

    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let rubick = rewritten.item("226").unwrap();
    assert_eq!(rubick.visuals_of_type("entity_model", true).len(), 1);
    assert_eq!(rubick.visuals_of_type("entity_model", true)[0].str("asset").unwrap(), b"npc_dota_hero_rubick");
    assert_eq!(rubick.visuals_of_type("entity_model", true)[0].str("modifier").unwrap(), b"models/heroes/rubick/rubick.vmdl");
    assert!(rubick.visuals_of_type("hero_model_change", true).is_empty(), "all cross-hero transforms stripped");
}

#[test]
fn wr_arcana_and_zinogre_mail_upgrades_placed_body_and_handles_standalone_zinogre() {
    let default_slot = |id: &str, hero: &str, slot: &str, visuals: &str| {
        format!(
            "\"{id}\"\n{{\n\"name\" \"Default {id}\"\n\"prefab\" \"default_item\"\n\"item_slot\" \"{slot}\"\n\"used_by_heroes\"\n{{\n\"{hero}\" \"1\"\n}}\n\"visuals\"\n{{\n{visuals}\n}}\n}}\n"
        )
    };
    let wr_vanilla = "models/heroes/windrunner/windrunner.vmdl";
    let wr_arcana = "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl";
    let wr_arcana_zinogre = "models/items/windrunner/windrunner_arcana/wr_arcana_zinogre_mail.vmdl";
    let wr_plain_zinogre = "models/items/windrunner/mh_windrunner_zinogre/mh_windrunner_zinogre.vmdl";

    let zinogre_vis = [
        block("entity_model", wr_arcana, wr_arcana_zinogre, ""),
        block("entity_model", "npc_dota_hero_windrunner", wr_plain_zinogre, ""),
    ]
    .concat();
    let arcana_vis = block("entity_model", "npc_dota_hero_windrunner", wr_arcana, "");

    let wr_hero = |hero: &str| (hero == "npc_dota_hero_windrunner").then(|| wr_vanilla.to_string());

    let before = items_game(&[
        default_slot("23", "npc_dota_hero_windrunner", "shoulder", ""),
        default_slot("828", "npc_dota_hero_windrunner", "hero_base", ""),
    ].concat());
    let after_both = items_game(&[
        default_slot("23", "npc_dota_hero_windrunner", "shoulder", &zinogre_vis),
        default_slot("828", "npc_dota_hero_windrunner", "hero_base", &arcana_vis),
    ].concat());
    let before_game = ItemsGame::parse(before.as_bytes()).unwrap();
    let mut patched = Patched { bytes: after_both.into_bytes(), changes: Vec::new(), placed: Vec::new() };
    let placed = place_all(&before_game, &mut patched, &wr_hero, &|_| None, &|_| true).unwrap();
    assert_eq!(
        placed,
        vec![Placed { at: wr_vanilla.to_string(), model: wr_arcana_zinogre.to_string() }],
        "Zinogre Mail must upgrade WR Arcana's placed body to wr_arcana_zinogre_mail.vmdl"
    );
    let rewritten = ItemsGame::parse(&patched.bytes).unwrap();
    let s23 = rewritten.item("23").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(s23.len(), 1);
    assert_eq!(s23[0].str("modifier").unwrap(), wr_vanilla.as_bytes());
    let b828 = rewritten.item("828").unwrap().visuals_of_type("entity_model", true);
    assert_eq!(b828.len(), 1);
    assert_eq!(b828[0].str("modifier").unwrap(), wr_vanilla.as_bytes());

    let after_alone = items_game(&[
        default_slot("23", "npc_dota_hero_windrunner", "shoulder", &zinogre_vis),
        default_slot("828", "npc_dota_hero_windrunner", "hero_base", ""),
    ].concat());
    let mut patched_alone = Patched { bytes: after_alone.into_bytes(), changes: Vec::new(), placed: Vec::new() };
    let placed_alone = place_all(&before_game, &mut patched_alone, &wr_hero, &|_| None, &|_| true).unwrap();
    assert_eq!(
        placed_alone,
        vec![Placed { at: wr_vanilla.to_string(), model: wr_plain_zinogre.to_string() }],
        "Zinogre Mail alone must place mh_windrunner_zinogre.vmdl"
    );
}

#[test]
#[ignore]
fn live_dota_7037_vmdl_corpus_and_patch_vmdl_data() {
    use crate::aseq;
    use crate::vpk::{Archive, OpenFiles};

    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let open = OpenFiles::default();

    let mut total_v2_v5 = 0usize;
    let mut total_v1 = 0usize;
    let mut failures: Vec<(String, String)> = Vec::new();
    for entry in archive.entries() {
        let (dir, _, ext) = archive.entry_parts(entry);
        if !ext.eq_ignore_ascii_case(b"vmdl_c") {
            continue;
        }
        let is_hero_or_item = dir_has_prefix(dir, b"models/heroes")
            || dir_has_prefix(dir, b"models/items")
            || dir_has_prefix(dir, b"particles/models/heroes");
        if !is_hero_or_item {
            continue;
        }
        let path = archive.path_of(entry);
        let bytes = archive.read_entry_range_keeping_open(entry, &open, 0..entry.size()).unwrap();
        let Some(data) = resource::block(&bytes, b"DATA").unwrap() else { continue };
        if data.len() >= 4 && data[0] == 1 && &data[1..4] == b"3VK" {
            total_v1 += 1;
            continue;
        }
        total_v2_v5 += 1;
        match kv3::decode_block(data) {
            Ok(decoded) => match decoded.encode_uncompressed() {
                Ok(reencoded) => match kv3::decode_block(&reencoded) {
                    Ok(round_tripped) => {
                        if round_tripped.value != decoded.value {
                            failures.push((path, "value mismatch after uncompressed round-trip".to_string()));
                        }
                    }
                    Err(e) => failures.push((path, format!("re-decode failed: {e}"))),
                },
                Err(e) => failures.push((path, format!("re-encode failed: {e}"))),
            },
            Err(e) => failures.push((path, format!("decode failed: {e}"))),
        }
    }
    assert!(total_v2_v5 > 14_000, "expected >14k hero/item v2-v5 models, got {total_v2_v5}");
    assert!(
        failures.is_empty(),
        "KV3 .vmdl_c DATA corpus failures ({} / {}): {:?}",
        failures.len(),
        total_v2_v5,
        &failures[..failures.len().min(10)]
    );
    eprintln!("LIVE CORPUS PASS: {total_v2_v5} hero/item v2-v5 .vmdl_c round-tripped cleanly (0 failed; {total_v1} v1 skipped)");

    let read_model = |p: &str| archive.read_keeping_open(p, &open).unwrap().unwrap_or_else(|| panic!("missing {p}"));

    let tide = read_model("models/items/tidehunter/tidehunter_arcana/tidehunter_arcana.vmdl_c");
    let tide_patched = patch_vmdl_data(&tide, &[("arm_l".to_string(), 1), ("spine".to_string(), 1)], Some(1))
        .unwrap()
        .expect("tide must patch");
    let tide_data = kv3::decode_block(resource::block(&tide_patched, b"DATA").unwrap().unwrap()).unwrap();
    assert_eq!(tide_data.value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64), Some(1625));
    let tide_g0 = tide_data.value.get("m_materialGroups").and_then(Value::as_array).unwrap()[0]
        .get("m_materials").and_then(Value::as_array).unwrap()[0].as_str().unwrap();
    assert!(tide_g0.contains("style2"), "tide skin 1 -> {tide_g0}");

    let ls = read_model("models/items/lifestealer/ls_carnival/ls_carnival_body.vmdl_c");
    let ls_patched = patch_vmdl_data(&ls, &[("hand_l".to_string(), 2), ("hand_r".to_string(), 1), ("feet".to_string(), 1)], None)
        .unwrap()
        .expect("ls automaton must patch");
    let ls_mask = kv3::decode_block(resource::block(&ls_patched, b"DATA").unwrap().unwrap()).unwrap()
        .value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64).unwrap();
    assert_eq!(ls_mask, 212);

    let pugna = read_model("models/items/pugna/pugna_carnival/pugna_carnival_base.vmdl_c");
    let pugna_patched = patch_vmdl_data(&pugna, &[("hands".to_string(), 1)], None).unwrap().expect("pugna must patch");
    let pugna_mask = kv3::decode_block(resource::block(&pugna_patched, b"DATA").unwrap().unwrap()).unwrap()
        .value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64).unwrap();
    assert_eq!(pugna_mask, 2);

    let wr_path = "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl_c";
    let wr = read_model(wr_path);
    let wr_patched = patch_vmdl_data(&wr, &[("torso".to_string(), 1), ("legs".to_string(), 1)], Some(1))
        .unwrap()
        .expect("wr arcana must patch");
    let wr_aligned = aseq::align_model_for_online(wr_path, &wr_patched).unwrap().expect("wr aseq must align after patch_vmdl_data");
    let wr_data = kv3::decode_block(resource::block(&wr_aligned, b"DATA").unwrap().unwrap()).unwrap();
    assert_eq!(wr_data.value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64), Some(105));
    let wr_g0 = wr_data.value.get("m_materialGroups").and_then(Value::as_array).unwrap()[0]
        .get("m_materials").and_then(Value::as_array).unwrap()[0].as_str().unwrap();
    assert!(wr_g0.contains("style1"), "wr skin 1 -> {wr_g0}");

    for (p, bgs, skin) in [
        ("models/items/drow/drow_arcana/drow_arcana.vmdl_c", vec![("chest".to_string(), 1)], Some(1)),
        ("models/items/queenofpain/queenofpain_arcana/queenofpain_arcana.vmdl_c", vec![("upper_body".to_string(), 1)], Some(1)),
        ("models/items/ogre_magi/ogre_arcana/ogre_magi_arcana.vmdl_c", vec![("mount".to_string(), 1), ("heads".to_string(), 1)], Some(1)),
        ("models/heroes/techies/techies.vmdl_c", vec![("spleen".to_string(), 1), ("squee".to_string(), 1)], None),
    ] {
        let raw = read_model(p);
        let patched = patch_vmdl_data(&raw, &bgs, skin).unwrap().unwrap_or_else(|| panic!("{p} must patch"));
        assert!(patch_vmdl_data(&patched, &bgs, skin).unwrap().is_none(), "{p} must be idempotent");
    }

    let pudge = read_model("models/items/pudge/arcana/pudge_arcana_base.vmdl_c");
    for (skin, expected_substr) in [(1u32, "edge_glow_style1"), (2u32, "pudge_arcana_base.vmat")] {
        let patched = patch_vmdl_data(&pudge, &[], Some(skin)).unwrap().expect("pudge must patch");
        let blocks = resource::block_table(&patched, "pudge").unwrap();
        let has_mdat_match = blocks
            .iter()
            .filter(|b| &b.name == b"MDAT")
            .any(|b| {
                let slice = &patched[b.start..b.start + b.len];
                let needle = expected_substr.as_bytes();
                slice.windows(needle.len()).any(|w| w == needle)
            });
        assert!(has_mdat_match, "pudge skin {skin} must update MDAT draw calls with {expected_substr}");
    }

    for (p, bgs, skin, expect_vmat) in [
        ("models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin.vmdl_c", vec![], Some(1), "oroshi_kirin"),
        ("models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin_rainbow.vmdl_c", vec![], Some(3), "rainbow_kirin"),
        ("models/heroes/lina/lina.vmdl_c", vec![("upper_body".to_string(), 1)], Some(1), "flamehair_color"),
        ("models/heroes/legion_commander/legion_commander.vmdl_c", vec![("upper_body".to_string(), 1)], Some(1), "voth_color"),
        ("models/heroes/crystal_maiden/crystal_maiden_arcana.vmdl_c", vec![], Some(1), "cm_screeauk_arcana"),
        ("models/heroes/antimage/antimage.vmdl_c", vec![], Some(1), "antimage_calavera"),
    ] {
        let raw = read_model(p);
        let patched = patch_vmdl_data(&raw, &bgs, skin).unwrap().unwrap_or_else(|| panic!("{p} must patch"));
        let decoded = kv3::decode_block(resource::block(&patched, b"DATA").unwrap().unwrap()).unwrap();
        let g0_mats = decoded.value.get("m_materialGroups").and_then(Value::as_array).unwrap()[0]
            .get("m_materials").and_then(Value::as_array).unwrap();
        assert!(
            g0_mats.iter().any(|m| m.as_str().is_some_and(|s| s.contains(expect_vmat))),
            "{p} skin {skin:?} did not contain {expect_vmat}"
        );
        let blocks = resource::block_table(&patched, p).unwrap();
        let needle = expect_vmat.as_bytes();
        let mdat_hit = blocks
            .iter()
            .filter(|b| &b.name == b"MDAT")
            .any(|b| patched[b.start..b.start + b.len].windows(needle.len()).any(|w| w == needle));
        assert!(mdat_hit, "{p} MDAT did not contain {expect_vmat}");
    }

    let tiny_target = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
    let glacial_tiny = read_model("models/items/tiny/glacial/glacial_tiny01.vmdl_c");
    let mut placed = vec![(format!("{tiny_target}_c"), glacial_tiny)];
    let redirected = break_reference_cycles_in_archive(&mut placed, &archive, &open).unwrap();
    assert!(redirected >= 1);
    assert!(kv3::decode_block(resource::block(&placed[0].1, b"DATA").unwrap().unwrap()).is_ok());
}
