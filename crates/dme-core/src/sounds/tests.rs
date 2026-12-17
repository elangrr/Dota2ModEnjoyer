use super::*;
use crate::kv3::tests::{compiled, object, text};

fn event(file: &str) -> Value {
    object(&[("type", text("dota_src1_3d")), ("vsnd_files", Value::Array(vec![text(file)]))])
}

fn sounds() -> Sounds {
    let axe = object(&[
        ("Hero_Axe.Attack", event("sounds/axe/attack.vsnd")),
        ("Hero_Axe.Attack.Jungle", event("sounds/axe/jungle.vsnd")),
        ("Hero_Axe.Call", event("sounds/axe/call.vsnd")),
        ("Hero_Axe.Call.Loud", event("sounds/axe/call_loud.vsnd")),
        ("Hero_Axe.Attack.Layered", object(&[("type", text("dota_src1_3d")), ("soundevent_layer2", text("Hero_Axe.Attack.Layer"))])),
        ("Hero_Axe.Attack.Layer", object(&[("soundevent_layer2", text("hero_axe.attack"))])),
        ("Hero_Axe.Attack.Counted", object(&[("limiter_event_name", text("Hero_Axe.Attack")), ("vsnd_files", Value::Array(vec![text("sounds/axe/counted.vsnd")]))])),
    ]);
    let juggernaut = object(&[("Hero_Juggernaut.Attack", event("sounds/jugg/attack.vsnd")), ("Hero_Juggernaut.Attack.Serra", event("sounds/jugg/serra.vsnd"))]);
    let file = |path: &str, values: &Value| {
        let bytes = compiled(values);
        let Value::Object(values) = Compiled::parse(&bytes).unwrap().values().unwrap() else { unreachable!() };
        SoundFile { path: format!("{FOLDER}{path}"), bytes, values }
    };
    Sounds::from_files(vec![file("game_sounds_axe.vsndevts_c", &axe), file("game_sounds_juggernaut.vsndevts_c", &juggernaut)])
}

fn swap(from: &str, to: &str) -> Swap {
    Swap { from: from.to_string(), to: to.to_string() }
}

fn values_of(file: &NewFile) -> Value {
    Compiled::parse(&file.1).unwrap().values().unwrap()
}

#[test]
fn the_heros_own_sound_becomes_a_copy_of_the_items() {
    let sounds = sounds();
    let made = sounds.files_for(&[swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")]).unwrap();
    assert_eq!(made.done, vec![swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")]);
    assert!(made.left.is_empty());
    assert_eq!(made.files.len(), 1);
    assert_eq!(made.files[0].0, "soundevents/game_sounds_heroes/game_sounds_axe.vsndevts_c");
    let values = values_of(&made.files[0]);
    assert_eq!(values.get("Hero_Axe.Attack"), Some(&event("sounds/axe/jungle.vsnd")));
    assert_eq!(values.get("Hero_Axe.Attack.Jungle"), Some(&event("sounds/axe/jungle.vsnd")), "the item's own stays");
    assert_eq!(values.get("Hero_Axe.Call"), Some(&event("sounds/axe/call.vsnd")));
    let Value::Object(members) = &values else { unreachable!() };
    assert_eq!(members.len(), 7, "nothing is added or taken away");
}

#[test]
fn several_swaps_in_one_file_make_one_file_and_each_file_is_written_once() {
    let swaps = [
        swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle"),
        swap("hero_axe.call", "Hero_Axe.Call.Loud"),
        swap("Hero_Juggernaut.Attack", "Hero_Juggernaut.Attack.Serra"),
    ];
    let made = sounds().files_for(&swaps).unwrap();
    assert_eq!(made.done.len(), 3);
    assert_eq!(made.files.len(), 2);
    let axe = values_of(&made.files[0]);
    assert_eq!(axe.get("Hero_Axe.Attack"), Some(&event("sounds/axe/jungle.vsnd")));
    assert_eq!(axe.get("Hero_Axe.Call"), Some(&event("sounds/axe/call_loud.vsnd")), "names are matched in any case");
    assert_eq!(values_of(&made.files[1]).get("Hero_Juggernaut.Attack"), Some(&event("sounds/jugg/serra.vsnd")));
}

#[test]
fn a_swap_copies_the_items_sound_as_the_game_has_it_not_as_another_swap_made_it() {
    let swaps = [swap("Hero_Axe.Call", "Hero_Axe.Attack"), swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")];
    let made = sounds().files_for(&swaps).unwrap();
    let axe = values_of(&made.files[0]);
    assert_eq!(axe.get("Hero_Axe.Call"), Some(&event("sounds/axe/attack.vsnd")));
    assert_eq!(axe.get("Hero_Axe.Attack"), Some(&event("sounds/axe/jungle.vsnd")));
}

#[test]
fn the_first_swap_of_a_sound_counts() {
    let swaps = [swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle"), swap("Hero_Axe.Attack", "Hero_Axe.Call.Loud")];
    let made = sounds().files_for(&swaps).unwrap();
    assert_eq!(made.done, vec![swaps[0].clone()]);
    assert_eq!(made.left.len(), 1);
    assert_eq!(values_of(&made.files[0]).get("Hero_Axe.Attack"), Some(&event("sounds/axe/jungle.vsnd")));
}

#[test]
fn sounds_in_another_heros_file_are_left_alone() {
    let made = sounds().files_for(&[swap("Hero_Axe.Attack", "Hero_Juggernaut.Attack.Serra")]).unwrap();
    assert!(made.files.is_empty());
    assert!(made.done.is_empty());
    assert_eq!(made.left.len(), 1);
}

#[test]
fn sounds_the_heroes_files_lack_are_left_alone() {
    let swaps = [swap("DOTA_Item.BlinkDagger.Activate", "Hero_Axe.Attack.Jungle"), swap("Hero_Axe.Attack", "Hero_Axe.Attack.Gone")];
    let made = sounds().files_for(&swaps).unwrap();
    assert!(made.files.is_empty());
    assert!(made.done.is_empty());
    assert_eq!(made.left.len(), 2);
}

#[test]
fn an_items_sound_that_plays_the_heros_own_along_with_it_is_left_alone() {
    let made = sounds().files_for(&[swap("Hero_Axe.Attack", "Hero_Axe.Attack.Layered")]).unwrap();
    assert!(made.files.is_empty(), "the hero's own would play itself");
    assert_eq!(made.left.len(), 1);
    let made = sounds().files_for(&[swap("Hero_Axe.Attack", "Hero_Axe.Attack.Counted")]).unwrap();
    assert_eq!(made.done.len(), 1, "naming it to count it plays nothing");
}

#[test]
fn without_swaps_there_are_no_files() {
    let made = sounds().files_for(&[]).unwrap();
    assert!(made.files.is_empty() && made.done.is_empty() && made.left.is_empty());
}

fn items_game(items: &str) -> String {
    format!("\"items_game\"\n{{\n\"items\"\n{{\n{items}\n}}\n}}\n")
}

fn default_item(id: &str, visuals: &str) -> String {
    format!(
        "\"{id}\"\n{{\n\"name\" \"Default {id}\"\n\"prefab\" \"default_item\"\n\"item_slot\" \"weapon\"\n\"used_by_heroes\"\n{{\n\"npc_dota_hero_axe\" \"1\"\n}}\n{visuals}\n}}\n"
    )
}

fn sound(asset: &str, modifier: &str, more: &str) -> String {
    format!("\"asset_modifier\"\n{{\n\"type\" \"sound\"\n\"asset\" \"{asset}\"\n\"modifier\" \"{modifier}\"\n{more}\n}}\n")
}

#[test]
fn the_swaps_are_those_the_rewrite_gave_default_items_of_heroes() {
    let before = items_game(&[default_item("1", ""), default_item("2", &format!("\"visuals\"\n{{\n{}\n}}", sound("Hero_Axe.Persona", "Hero_Axe.Persona.Own", "")))].concat());
    let visuals = [
        sound("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle", ""),
        sound("Hero_Axe.PreAttack", "Hero_Axe.PreAttack.Jungle", "\"style\" \"0\""),
        sound("Hero_Axe.Call", "Hero_Axe.Call.Gold", "\"style\" \"1\""),
        sound("Hero_Axe.Same", "hero_axe.same", ""),
        sound("Hero_Axe.Culling", "Hero_Axe.Culling.Jungle", "\"apply_when_equipped_in_ability_effects_slot\" \"4\""),
        "\"asset_modifier\"\n{\n\"type\" \"particle\"\n\"asset\" \"a.vpcf\"\n\"modifier\" \"b.vpcf\"\n}\n".to_string(),
    ]
    .concat();
    let wearable = "\"3\"\n{\n\"name\" \"Axe's own\"\n\"prefab\" \"wearable\"\n\"used_by_heroes\"\n{\n\"npc_dota_hero_axe\" \"1\"\n}\n\"visuals\"\n{\n".to_string() + &sound("Hero_Axe.Death", "Hero_Axe.Death.Own", "") + "}\n}\n";
    let after = items_game(&[default_item("1", &format!("\"visuals\"\n{{\n{visuals}\n}}")), default_item("2", &format!("\"visuals\"\n{{\n{}{}\n}}", sound("Hero_Axe.Persona", "Hero_Axe.Persona.Own", ""), sound("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle", ""))), wearable].concat());
    let (before, after) = (ItemsGame::parse(before.as_bytes()).unwrap(), ItemsGame::parse(after.as_bytes()).unwrap());
    assert_eq!(
        swaps(&before, &after),
        vec![
            swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle"),
            swap("Hero_Axe.PreAttack", "Hero_Axe.PreAttack.Jungle"),
            swap("Hero_Axe.Culling", "Hero_Axe.Culling.Jungle"),
        ],
        "not those of another style, of the same sound, a default item's own, or an item that is not a default item; and each once"
    );
    assert!(swaps(&before, &before).is_empty());
}

#[test]
fn into_files_for_produces_the_same_output_as_files_for() {
    let swaps = [
        swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle"),
        swap("DOTA_Item.BlinkDagger.Activate", "Hero_Axe.Call.Loud"),
    ];
    let borrowed = sounds().files_for(&swaps).unwrap();
    let owned = sounds().into_files_for(&swaps).unwrap();
    assert_eq!(owned.done, borrowed.done);
    assert_eq!(owned.left, borrowed.left);
    assert_eq!(owned.files, borrowed.files);
    assert_eq!(normalize_hero_token("ObsidianDestroyer"), normalize_hero_token("obsidian_destroyer"));
}

#[test]
fn swaps_in_blocks_matches_full_swaps_scan_identically() {
    let before = items_game(&[default_item("1", ""), default_item("2", &format!("\"visuals\"\n{{\n{}\n}}", sound("Hero_Axe.Persona", "Hero_Axe.Persona.Own", "")))].concat());
    let visuals = [
        sound("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle", ""),
        sound("Hero_Axe.PreAttack", "Hero_Axe.PreAttack.Jungle", "\"style\" \"0\""),
        sound("Hero_Axe.Call", "Hero_Axe.Call.Gold", "\"style\" \"1\""),
        sound("Hero_Axe.Same", "hero_axe.same", ""),
    ]
    .concat();
    let after = items_game(&[
        default_item("1", &format!("\"visuals\"\n{{\n{visuals}\n}}")),
        default_item("2", &format!("\"visuals\"\n{{\n{}{}\n}}", sound("Hero_Axe.Persona", "Hero_Axe.Persona.Own", ""), sound("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle", ""))),
    ].concat());
    let (before_game, after_game) = (ItemsGame::parse(before.as_bytes()).unwrap(), ItemsGame::parse(after.as_bytes()).unwrap());
    let edited: Vec<(&str, Block<'_>)> = ["1", "2"].into_iter().map(|id| (id, after_game.item(id).unwrap().block)).collect();
    assert_eq!(swaps_in_blocks(&before_game, &edited), swaps(&before_game, &after_game));
}

#[test]
fn multi_hop_cycles_in_the_post_swap_base_graph_are_prevented() {
    let hero = object(&[
        ("Hero_Axe.A", event("sounds/axe/a.vsnd")),
        ("Hero_Axe.B", event("sounds/axe/b.vsnd")),
        ("Hero_Axe.C", event("sounds/axe/c.vsnd")),
        ("Hero_Axe.A.Item", object(&[("base", text("Hero_Axe.B")), ("vsnd_files", Value::Array(vec![text("sounds/axe/ai.vsnd")]))])),
        ("Hero_Axe.B.Item", object(&[("base", text("hero_axe.a")), ("vsnd_files", Value::Array(vec![text("sounds/axe/bi.vsnd")]))])),
        ("Hero_Axe.B.ToC", object(&[("base", text("Hero_Axe.C"))])),
        ("Hero_Axe.C.ToA", object(&[("soundevent_layer2", text("Hero_Axe.A"))])),
    ]);
    let bytes = compiled(&hero);
    let Value::Object(values) = Compiled::parse(&bytes).unwrap().values().unwrap() else { unreachable!() };
    let sounds = Sounds::from_files(vec![SoundFile {
        path: format!("{FOLDER}game_sounds_axe.vsndevts_c"),
        bytes,
        values,
    }]);

    let two_hop = sounds
        .files_for(&[swap("Hero_Axe.A", "Hero_Axe.A.Item"), swap("Hero_Axe.B", "Hero_Axe.B.Item")])
        .unwrap();
    assert_eq!(two_hop.done, vec![swap("Hero_Axe.A", "Hero_Axe.A.Item")]);
    assert_eq!(two_hop.left.len(), 1);
    assert_eq!(two_hop.left[0].0, swap("Hero_Axe.B", "Hero_Axe.B.Item"));
    let out = values_of(&two_hop.files[0]);
    assert_eq!(out.get("Hero_Axe.A").and_then(|v| v.get("base")), Some(&text("Hero_Axe.B")));
    assert_eq!(out.get("Hero_Axe.B"), Some(&event("sounds/axe/b.vsnd")), "B stays vanilla so A -> B terminates");

    let three_hop = sounds
        .files_for(&[
            swap("Hero_Axe.A", "Hero_Axe.A.Item"),
            swap("Hero_Axe.B", "Hero_Axe.B.ToC"),
            swap("Hero_Axe.C", "Hero_Axe.C.ToA"),
        ])
        .unwrap();
    assert_eq!(three_hop.done.len(), 2);
    assert_eq!(three_hop.left.len(), 1);
    assert_eq!(three_hop.left[0].0, swap("Hero_Axe.C", "Hero_Axe.C.ToA"));
}

#[test]
fn read_for_swaps_loads_ability_and_mismatched_prefix_hero_sounds_via_picked_heroes() {
    use crate::vpk::{self, PackFile};

    let windrunner = compiled(&object(&[
        ("Ability.Focusfire", event("sounds/wr/focusfire.vsnd")),
        ("Ability.Focusfire.Arcana", event("sounds/wr/focusfire_arcana.vsnd")),
    ]));
    let cm = compiled(&object(&[
        ("Hero_Crystal.FreezingField", event("sounds/cm/ff.vsnd")),
        ("Hero_Crystal.FreezingField.Arcana", event("sounds/cm/ff_arcana.vsnd")),
    ]));
    let tiny = compiled(&object(&[
        ("Hero_Tiny_Tree.Attack", event("sounds/tiny/tree.vsnd")),
        ("Hero_Tiny_Tree.Attack.Prestige", event("sounds/tiny/tree_prestige.vsnd")),
    ]));
    let earthshaker = compiled(&object(&[
        ("Hero_Earthsaker.EchoSlam", event("sounds/es/echo.vsnd")),
        ("Hero_Earthsaker.EchoSlam.Arcana", event("sounds/es/echo_arcana.vsnd")),
    ]));
    let visage = compiled(&object(&[
        ("Visage_Familar.StoneForm", event("sounds/visage/stone.vsnd")),
        ("Visage_Familar.StoneForm.Immortal", event("sounds/visage/stone_immortal.vsnd")),
    ]));
    let unused = compiled(&object(&[("Hero_Axe.Attack", event("sounds/axe/attack.vsnd"))]));

    let files = [
        (format!("{FOLDER}game_sounds_windrunner.vsndevts_c"), windrunner),
        (format!("{FOLDER}game_sounds_crystalmaiden.vsndevts_c"), cm),
        (format!("{FOLDER}game_sounds_tiny.vsndevts_c"), tiny),
        (format!("{FOLDER}game_sounds_earthshaker.vsndevts_c"), earthshaker),
        (format!("{FOLDER}game_sounds_visage.vsndevts_c"), visage),
        (format!("{FOLDER}game_sounds_axe.vsndevts_c"), unused),
    ];
    let packed: Vec<PackFile<'_>> = files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
    let archive = Archive::from_bytes(std::path::PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();

    let swaps = [
        swap("Ability.Focusfire", "Ability.Focusfire.Arcana"),
        swap("Hero_Crystal.FreezingField", "Hero_Crystal.FreezingField.Arcana"),
        swap("Hero_Tiny_Tree.Attack", "Hero_Tiny_Tree.Attack.Prestige"),
        swap("Hero_Earthsaker.EchoSlam", "Hero_Earthsaker.EchoSlam.Arcana"),
        swap("Visage_Familar.StoneForm", "Visage_Familar.StoneForm.Immortal"),
    ];
    let heroes = [
        "npc_dota_hero_windrunner",
        "npc_dota_hero_crystal_maiden",
        "npc_dota_hero_tiny",
        "npc_dota_hero_earthshaker",
        "npc_dota_hero_visage",
    ];

    let targeted = Sounds::read_for_swaps(&archive, &swaps, heroes).unwrap();
    assert!(targeted.lookup_event("Hero_Axe.Attack").is_none(), "unpicked heroes' files are not loaded");
    let full = Sounds::read(&archive).unwrap();

    let targeted_made = targeted.files_for(&swaps).unwrap();
    let full_made = full.files_for(&swaps).unwrap();
    assert_eq!(targeted_made.done.len(), 5, "all five non-standard prefix swaps must be patched");
    assert!(targeted_made.left.is_empty(), "{:?}", targeted_made.left);
    assert_eq!(targeted_made.done, full_made.done);
    assert_eq!(targeted_made.files, full_made.files);
}

fn layer(on: &str, add: &str) -> Layer {
    Layer { on: on.to_string(), add: add.to_string() }
}

fn change(hero: &str, slot: &str, item_id: &str) -> Change {
    Change {
        hero: Some(hero.to_string()),
        slot: slot.to_string(),
        default_id: "1".to_string(),
        item_id: item_id.to_string(),
        item_name: item_id.to_string(),
        style: 0,
        model: None,
        files: Vec::new(),
    }
}

#[test]
fn layers_insert_double_one_flag_into_first_free_slot_and_round_trip() {
    let qop = object(&[
        ("Hero_QueenOfPain.SonicWave", object(&[
            ("type", text("dota_update_default")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/sonic.vsnd")])),
        ])),
        ("Hero_QueenOfPain.SonicWave.ArcanaLayer", object(&[
            ("type", text("dota_update_default")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/sonic_arcana.vsnd")])),
        ])),
        ("Hero_QueenOfPain.Busy", object(&[
            ("type", text("dota_src1_3d")),
            ("soundevent_layer2", text("Hero_QueenOfPain.Existing")),
            ("soundevent_layer2_on", Value::Plain(kv3::DOUBLE_ONE)),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/busy.vsnd")])),
        ])),
        ("Hero_QueenOfPain.Existing", event("sounds/qop/existing.vsnd")),
        ("Hero_QueenOfPain.Full", object(&[
            ("type", text("dota_src1_3d")),
            ("soundevent_layer2", text("Hero_QueenOfPain.Existing")),
            ("soundevent_layer3", text("Hero_QueenOfPain.Existing")),
            ("soundevent_layer4", text("Hero_QueenOfPain.Existing")),
        ])),
        ("Hero_QueenOfPain.NullEvent", object(&[("type", text("dota_null_start"))])),
    ]);
    let bytes = compiled(&qop);
    let Value::Object(values) = Compiled::parse(&bytes).unwrap().values().unwrap() else { unreachable!() };
    let sounds = Sounds::from_files(vec![SoundFile {
        path: format!("{FOLDER}game_sounds_queenofpain.vsndevts_c"),
        bytes,
        values,
    }]);

    let layers = [
        layer("hero_queenofpain.sonicwave", "hero_queenofpain.sonicwave.arcanalayer"),
        layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave.ArcanaLayer"),
        layer("Hero_QueenOfPain.Busy", "Hero_QueenOfPain.SonicWave.ArcanaLayer"),
        layer("Hero_QueenOfPain.Full", "Hero_QueenOfPain.SonicWave.ArcanaLayer"),
        layer("Hero_QueenOfPain.NullEvent", "Hero_QueenOfPain.SonicWave.ArcanaLayer"),
        layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave"),
    ];
    let borrowed = sounds.files_for_edits(&[], &layers).unwrap();
    let owned = sounds.into_files_for_edits(&[], &layers).unwrap();
    assert_eq!(borrowed.layers_done.len(), 2);
    assert_eq!(borrowed.layers_left.len(), 4);
    assert_eq!(owned.layers_done, borrowed.layers_done);
    assert_eq!(owned.layers_left, borrowed.layers_left);
    assert_eq!(owned.files, borrowed.files);

    let out = values_of(&borrowed.files[0]);
    let sonic = out.get("Hero_QueenOfPain.SonicWave").unwrap();
    assert_eq!(sonic.get("soundevent_layer2"), Some(&text("Hero_QueenOfPain.SonicWave.ArcanaLayer")));
    assert_eq!(sonic.get("soundevent_layer2_on"), Some(&Value::Plain(kv3::DOUBLE_ONE)));
    let busy = out.get("Hero_QueenOfPain.Busy").unwrap();
    assert_eq!(busy.get("soundevent_layer2"), Some(&text("Hero_QueenOfPain.Existing")));
    assert_eq!(busy.get("soundevent_layer3"), Some(&text("Hero_QueenOfPain.SonicWave.ArcanaLayer")));
    assert_eq!(busy.get("soundevent_layer3_on"), Some(&Value::Plain(kv3::DOUBLE_ONE)));

    let layer_target = out.get("Hero_QueenOfPain.SonicWave.ArcanaLayer").unwrap();
    assert_eq!(layer_target.get("block_duration"), Some(&Value::Double(LAYER_DEDUPE_DURATION)));
    assert_eq!(layer_target.get("block_distance"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));
    assert_eq!(layer_target.get("block_multiple_instances"), None);
    assert_eq!(layer_target.get("block_match_entity"), None);
    let Value::Object(target_members) = layer_target else { unreachable!() };
    assert_eq!(target_members.iter().filter(|(k, _)| k == "block_duration").count(), 1);
    assert_eq!(target_members.iter().filter(|(k, _)| k == "block_distance").count(), 1);
}

#[test]
fn layers_block_cross_file_and_multi_hop_cycles_and_combine_with_swaps() {
    let axe = object(&[
        ("Hero_Axe.Attack", event("sounds/axe/attack.vsnd")),
        ("Hero_Axe.Attack.Jungle", event("sounds/axe/jungle.vsnd")),
        ("Hero_Axe.Dunk", event("sounds/axe/dunk.vsnd")),
        ("Hero_Axe.LoopA", object(&[("type", text("dota_src1_3d")), ("soundevent_layer2", text("Hero_Axe.LoopB"))])),
        ("Hero_Axe.LoopB", object(&[("type", text("dota_src1_3d")), ("soundevent_layer2", text("Hero_Axe.Attack"))])),
    ]);
    let jugg = object(&[("Hero_Juggernaut.Dunk", event("sounds/jugg/dunk.vsnd"))]);
    let mk_file = |path: &str, v: &Value| {
        let bytes = compiled(v);
        let Value::Object(values) = Compiled::parse(&bytes).unwrap().values().unwrap() else { unreachable!() };
        SoundFile { path: format!("{FOLDER}{path}"), bytes, values }
    };
    let sounds = Sounds::from_files(vec![
        mk_file("game_sounds_axe.vsndevts_c", &axe),
        mk_file("game_sounds_juggernaut.vsndevts_c", &jugg),
    ]);

    let made = sounds
        .files_for_edits(
            &[swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")],
            &[
                layer("Hero_Axe.Attack", "Hero_Axe.Dunk"),
                layer("Hero_Axe.Attack", "Hero_Axe.LoopA"),
                layer("Hero_Axe.Attack", "Hero_Juggernaut.Dunk"),
            ],
        )
        .unwrap();
    assert_eq!(made.done.len(), 1);
    assert_eq!(made.layers_done, vec![layer("Hero_Axe.Attack", "Hero_Axe.Dunk")]);
    assert_eq!(made.layers_left.len(), 2);

    let out = values_of(&made.files[0]);
    let attack = out.get("Hero_Axe.Attack").unwrap();
    assert_eq!(attack.get("vsnd_files"), Some(&Value::Array(vec![text("sounds/axe/jungle.vsnd")])));
    assert_eq!(attack.get("soundevent_layer2"), Some(&text("Hero_Axe.Dunk")));
    assert_eq!(attack.get("soundevent_layer2_on"), Some(&Value::Plain(kv3::DOUBLE_ONE)));
    let dunk = out.get("Hero_Axe.Dunk").unwrap();
    assert_eq!(dunk.get("block_multiple_instances"), Some(&Value::Plain(kv3::DOUBLE_ONE)));
    assert_eq!(dunk.get("block_match_entity"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));
    assert_eq!(dunk.get("block_duration"), Some(&Value::Double(LAYER_DEDUPE_DURATION)));
    assert_eq!(dunk.get("block_distance"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));
}

#[test]
fn companion_edits_cover_qop_axe_monkey_king_and_magnus() {
    let qop_swaps = [swap("Hero_QueenOfPain.SonicWave.Precast", "Hero_QueenOfPain.SonicWave.Precast.Arcana")];
    let (extra, layers) = companion_edits(&qop_swaps, &[change("npc_dota_hero_queenofpain", "back", "12930")]);
    assert!(extra.is_empty(), "Hero_QueenOfPain.Attack must not be globally swapped to ArcanaAttack");
    assert_eq!(layers, vec![layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave.ArcanaLayer")]);

    let (extra_worn_only, layers_worn_only) = companion_edits(&[], &[change("npc_dota_hero_queenofpain", "back", "12930")]);
    assert!(extra_worn_only.is_empty());
    assert_eq!(layers_worn_only, vec![layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave.ArcanaLayer")]);
    let (_, layers_qop_overridden) = companion_edits(
        &qop_swaps,
        &[
            change("npc_dota_hero_queenofpain", "back", "12930"),
            change("npc_dota_hero_queenofpain", "ability_effects_4", "99999"),
        ],
    );
    assert!(layers_qop_overridden.is_empty(), "a different Sonic Wave ability effect overrides ArcanaLayer");

    let (extra_fx4, layers_fx4) = companion_edits(&qop_swaps, &[change("npc_dota_hero_queenofpain", "ability_effects_4", "12930")]);
    assert!(extra_fx4.is_empty());
    assert_eq!(layers_fx4, vec![layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave.ArcanaLayer")]);

    let (_, layers_fx4) = companion_edits(&[], &[change("npc_dota_hero_axe", "ability_effects_4", "12964")]);
    assert_eq!(layers_fx4, vec![layer("Hero_Axe.Culling_Blade_Success", "Hero_Axe.JungleWeapon.Dunk")]);
    let (_, layers_fx3) = companion_edits(&[], &[change("npc_dota_hero_axe", "ability_effects_3", "12964")]);
    assert!(layers_fx3.is_empty());
    let (_, layers_overridden) = companion_edits(
        &[swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")],
        &[
            change("npc_dota_hero_axe", "weapon", "12964"),
            change("npc_dota_hero_axe", "ability_effects_4", "99999"),
        ],
    );
    assert!(layers_overridden.is_empty(), "a different Culling Blade ability effect overrides Axe Unleashed dunk");

    let (mk_extra, mk_layers) = companion_edits(
        &[swap("Hero_MonkeyKing.Strike.Impact", "Hero_MonkeyKing.Strike.Impact.Immortal")],
        &[],
    );
    assert_eq!(mk_extra, vec![swap("Hero_MonkeyKing.Strike.Impact.EndPos", "Hero_MonkeyKing.Strike.Impact.EndPos.Immortal")]);
    assert!(mk_layers.is_empty());

    let (mag_extra, mag_layers) = companion_edits(
        &[swap("Hero_Magnataur.ShockWave.Particle", "Hero_Magnataur.ShockWave.Particle.Anvil")],
        &[],
    );
    assert_eq!(mag_extra, vec![swap("Hero_Magnataur.ShockWave.Cast", "Hero_Magnataur.ShockWave.Cast.Anvil")]);
    assert!(mag_layers.is_empty());
}

#[test]
fn layered_target_dedupe_preserves_existing_fields_and_skips_active_update_default_limiter() {
    let qop = object(&[
        ("Hero_QueenOfPain.ParentA", object(&[
            ("type", text("dota_update_default")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/a.vsnd")])),
        ])),
        ("Hero_QueenOfPain.ParentB", object(&[
            ("type", text("dota_update_default")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/b.vsnd")])),
        ])),
        ("Hero_QueenOfPain.ParentC", object(&[
            ("type", text("dota_update_default")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/c.vsnd")])),
        ])),
        ("Hero_QueenOfPain.NullParent", object(&[("type", text("dota_null_start"))])),
        ("Hero_QueenOfPain.PresetBlock", object(&[
            ("type", text("dota_update_default")),
            ("block_duration", Value::Double(1.0)),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/preset.vsnd")])),
        ])),
        ("Hero_QueenOfPain.ActiveLimiter", object(&[
            ("type", text("dota_update_default")),
            ("limiter_on", Value::Plain(kv3::DOUBLE_ONE)),
            ("limiter_event_name", text("Hero_QueenOfPain.ActiveLimiter")),
            ("limiter_max", Value::Plain(KV3_DOUBLE_ZERO)),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/limited.vsnd")])),
        ])),
        ("Hero_QueenOfPain.DisabledLimiter", object(&[
            ("type", text("dota_update_default")),
            ("limiter_on", Value::Plain(KV3_DOUBLE_ZERO)),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/unlim.vsnd")])),
        ])),
        ("Hero_QueenOfPain.UnusedTarget", object(&[
            ("type", text("dota_src1_3d")),
            ("vsnd_files", Value::Array(vec![text("sounds/qop/unused.vsnd")])),
        ])),
    ]);
    let bytes = compiled(&qop);
    let Value::Object(values) = Compiled::parse(&bytes).unwrap().values().unwrap() else { unreachable!() };
    let sounds = Sounds::from_files(vec![SoundFile {
        path: format!("{FOLDER}game_sounds_queenofpain.vsndevts_c"),
        bytes,
        values,
    }]);

    let made = sounds
        .files_for_edits(
            &[],
            &[
                layer("Hero_QueenOfPain.ParentA", "Hero_QueenOfPain.PresetBlock"),
                layer("Hero_QueenOfPain.ParentB", "Hero_QueenOfPain.ActiveLimiter"),
                layer("Hero_QueenOfPain.ParentC", "Hero_QueenOfPain.DisabledLimiter"),
                layer("Hero_QueenOfPain.NullParent", "Hero_QueenOfPain.UnusedTarget"),
            ],
        )
        .unwrap();
    assert_eq!(made.layers_done.len(), 3);
    assert_eq!(made.layers_left.len(), 1);

    let out = values_of(&made.files[0]);
    let preset = out.get("Hero_QueenOfPain.PresetBlock").unwrap();
    assert_eq!(preset.get("block_duration"), Some(&Value::Double(1.0)), "existing block_duration is preserved");
    assert_eq!(preset.get("block_distance"), Some(&Value::Plain(KV3_DOUBLE_ZERO)), "missing block_distance is added");

    let active = out.get("Hero_QueenOfPain.ActiveLimiter").unwrap();
    assert_eq!(active.get("block_duration"), None, "active dota_update_default limiter is not combined with block_duration");
    assert_eq!(active.get("block_distance"), None);

    let disabled = out.get("Hero_QueenOfPain.DisabledLimiter").unwrap();
    assert_eq!(disabled.get("block_duration"), Some(&Value::Double(LAYER_DEDUPE_DURATION)));
    assert_eq!(disabled.get("block_distance"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));

    let unused = out.get("Hero_QueenOfPain.UnusedTarget").unwrap();
    assert_eq!(unused.get("block_duration"), None, "rejected layers do not mutate their target");
}

#[test]
fn read_for_edits_loads_hero_files_when_only_layers_are_present() {
    use crate::vpk::{self, PackFile};

    let axe = compiled(&object(&[
        ("Hero_Axe.Culling_Blade_Success", event("sounds/axe/culling.vsnd")),
        ("Hero_Axe.JungleWeapon.Dunk", event("sounds/axe/dunk.vsnd")),
    ]));
    let path = format!("{FOLDER}game_sounds_axe.vsndevts_c");
    let archive = Archive::from_bytes(
        std::path::PathBuf::from("pak01_dir.vpk"),
        vpk::build(&[PackFile { path: &path, data: &axe }]).unwrap(),
    )
    .unwrap();

    let layers = [layer("Hero_Axe.Culling_Blade_Success", "Hero_Axe.JungleWeapon.Dunk")];
    let made = Sounds::read_for_edits(&archive, &[], &layers, ["npc_dota_hero_axe"])
        .unwrap()
        .into_files_for_edits(&[], &layers)
        .unwrap();
    assert_eq!(made.layers_done, layers);
    assert_eq!(made.files.len(), 1);
    let out = values_of(&made.files[0]);
    assert_eq!(
        out.get("Hero_Axe.Culling_Blade_Success").and_then(|v| v.get("soundevent_layer2")),
        Some(&text("Hero_Axe.JungleWeapon.Dunk"))
    );
    let dunk = out.get("Hero_Axe.JungleWeapon.Dunk").unwrap();
    assert_eq!(dunk.get("block_multiple_instances"), Some(&Value::Plain(kv3::DOUBLE_ONE)));
    assert_eq!(dunk.get("block_match_entity"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));
    assert_eq!(dunk.get("block_duration"), Some(&Value::Double(LAYER_DEDUPE_DURATION)));
    assert_eq!(dunk.get("block_distance"), Some(&Value::Plain(KV3_DOUBLE_ZERO)));
}
