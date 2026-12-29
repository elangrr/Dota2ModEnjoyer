use super::*;
use crate::gameinfo::tests::{BRANCH_TEXT, GAMEINFO_TEXT};
use crate::items::ItemsGame;
use crate::items::tests::SAMPLE;

const AXE: &str = "npc_dota_hero_axe";
const FILES: [&str; 4] = [
    "models/items/axe/vanguard_weapon/vanguard_weapon.vmdl_c",
    "models/items/axe/vanguard_head/vanguard_head.vmdl_c",
    "models/items/axe/vanguard_misc/vanguard_misc.vmdl_c",
    "particles/econ/items/axe/vanguard/weapon.vpcf_c",
];

struct Fake {
    _dir: tempfile::TempDir,
    engine: Engine,
    signatures: String,
}

fn fake_install(game_files: &[&str]) -> Fake {
    let files: Vec<(&str, &[u8])> = game_files.iter().map(|&path| (path, b"compiled".as_slice())).collect();
    fake_install_of(SAMPLE, &files)
}

fn fake_install_of(items_game: &str, game_files: &[(&str, &[u8])]) -> Fake {
    fake_install_in("", items_game, game_files)
}

fn fake_install_in(library: &str, items_game: &str, game_files: &[(&str, &[u8])]) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(library).join("dota 2 beta");
    let game = root.join("game");
    let (bin, dota) = (game.join("bin").join("win64"), game.join("dota"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&dota).unwrap();
    std::fs::write(bin.join("dota2.exe"), b"").unwrap();
    std::fs::write(dota.join("gameinfo.gi"), GAMEINFO_TEXT).unwrap();
    std::fs::write(dota.join(BRANCH_FILE), BRANCH_TEXT).unwrap();
    std::fs::write(dota.join("steam.inf"), "ClientVersion=6973\r\nVersionDate=Nov 09 2026\r\n").unwrap();

    let signatures = format!(
        "{}\r\n{}\r\nDIGEST:0123456789ABCDEF\r\n",
        signatures::make_line("...\\..\\..\\dota\\gameinfo.gi", GAMEINFO_TEXT.as_bytes()),
        signatures::make_line("...\\..\\..\\dota\\gameinfo_branchspecific.gi", BRANCH_TEXT.as_bytes()),
    );
    std::fs::write(bin.join("dota.signatures"), &signatures).unwrap();

    let mut files = vec![PackFile { path: ITEMS_GAME, data: items_game.as_bytes() }];
    files.extend(game_files.iter().map(|&(path, data)| PackFile { path, data }));
    std::fs::write(dota.join("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap();

    let engine = Engine {
        dota: DotaInstall::at(root).unwrap(),
        data_dir: dir.path().join("data"),
        refuse_while_running: false,
    };
    Fake { _dir: dir, engine, signatures }
}

fn sample_with(extra: &str) -> String {
    let marker = "\"modifier\"\t\t\"particles/econ/items/axe/vanguard/weapon.vpcf\"\r\n\t\t\t\t}\r\n";
    assert_eq!(SAMPLE.matches(marker).count(), 1);
    SAMPLE.replacen(marker, &format!("{marker}{extra}"), 1)
}

fn picks() -> Vec<Pick> {
    let game = ItemsGame::parse(SAMPLE.as_bytes()).unwrap();
    apply::set_picks(&game, AXE, "armor_of_the_vanguard", 0).unwrap().picks
}

fn with_shop(shop: &ShopBuilds) -> ApplyOptions<'_> {
    ApplyOptions { effects_for: EffectsFor::Every, shop_builds: Some(shop), ..ApplyOptions::default() }
}

fn read(path: PathBuf) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

fn state(fake: &Fake) -> ModState {
    fake.engine.status().unwrap().state
}

#[test]
fn a_fresh_install_is_off() {
    let fake = fake_install(&FILES);
    let status = fake.engine.status().unwrap();
    assert_eq!(status.state, ModState::Off);
    assert_eq!(status.version.build, "6973");
    assert!(status.picks.is_empty());
}

#[test]
fn a_missing_optional_gem_does_not_block_the_courier_and_off_survives_sharing() {
    let sample = crate::effects::tests::PACKS.replace("\"30\"", "\"10096\"").replace("\"21\"", "\"47\"");
    let fake = fake_install_of(&sample, &[
        ("models/courier/drodo/drodo.vmdl_c", b"model"),
        ("particles/econ/courier/courier_trail_01/courier_trail_01.vpcf_c", b"effect"),
    ]);
    let courier = Pick::world("courier", "10096");
    fake.engine.apply(std::slice::from_ref(&courier)).unwrap();
    let off = courier.with_effect(Some(0));
    let code = crate::share::code(None, std::slice::from_ref(&off));
    assert_eq!(crate::share::read(&code).unwrap().picks, [off]);
}

#[test]
fn a_couriers_models_carry_its_own_effect_and_its_gem_in_the_package() {
    use crate::bodies::courier::tests::{model, particle};
    let (courier, effect) = (model(None), particle("preview"));
    let fake = fake_install_of(crate::effects::tests::PACKS, &[
        ("models/courier/drodo/drodo.vmdl_c", &courier),
        ("models/props_gameplay/donkey.vmdl_c", &courier),
        ("models/props_gameplay/donkey_dire.vmdl_c", &courier),
        ("models/props_gameplay/donkey_wings.vmdl_c", &courier),
        ("models/props_gameplay/donkey_dire_wings.vmdl_c", &courier),
        ("particles/econ/courier/courier_trail_01/courier_trail_01.vpcf_c", &effect),
        ("particles/econ/courier/courier_trail_03/courier_trail_03.vpcf_c", &effect),
    ]);
    fake.engine.apply(&[Pick::world("courier", "30").with_effect(Some(21))]).unwrap();
    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let walking = package.read("models/props_gameplay/donkey.vmdl_c").unwrap().unwrap();
    let effects: Vec<String> = resource::references(&walking).unwrap().into_iter().filter(|path| path.ends_with(".vpcf")).collect();
    assert_eq!(effects.len(), 2, "{effects:?}");
    assert!(effects.iter().all(|path| package.contains(&format!("{path}_c"))));
    let items = package.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&items).unwrap();
    let default = game.default_item(None, "courier").unwrap();
    assert!(default.visuals_of_type("particle_create", true).is_empty(), "the item does not create them again");
}

#[test]
#[ignore = "requires a local Dota 2 installation"]
fn every_selectable_courier_effect_is_attached_to_all_four_baby_roshan_models() {
    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let catalog = crate::catalog::Catalog::load(&archive).unwrap();
    let data = tempfile::tempdir().unwrap();
    let engine = Engine { dota, data_dir: data.path().to_path_buf(), refuse_while_running: true };
    let effects = &catalog.slot(None, "courier").unwrap().effects;
    assert!(!effects.is_empty());
    for effect in effects.iter() {
        let picks = [Pick::world("courier", "10091").with_effect(Some(effect.id))];
        let built = engine.contents(&archive, &picks, &mut picks.clone(), &EffectsFor::Picked).unwrap();
        let file = |path: &str| built.own_files.iter().find(|(known, _)| known == path).map(|(_, bytes)| bytes);
        let alias = "particles/dme_fx/courier_0.vpcf";
        let particle = file(&format!("{alias}_c")).unwrap_or_else(|| panic!("missing effect {}", effect.id));
        let decode = |file: &[u8]| crate::kv3::decode_block(resource::block(file, b"DATA").unwrap().unwrap()).unwrap().value;
        let particle = decode(particle);
        let configs = particle.get("m_controlPointConfigurations").unwrap().as_array().unwrap();
        if matches!(effect.id, 47 | 163 | 205 | 206) {
            let mut attachments = Vec::new();
            particle.for_each_string(&mut |key, value| {
                if key == Some("m_attachmentName") {
                    attachments.push(value);
                }
            });
            for eye in ["attach_eye_l", "attach_eye_m", "attach_eye_r"] {
                assert!(attachments.contains(&eye), "effect {} lost {eye}", effect.id);
            }
        }
        for at in ["donkey", "donkey_dire", "donkey_wings", "donkey_dire_wings"] {
            let model = file(&format!("models/props_gameplay/{at}.vmdl_c")).unwrap();
            assert!(resource::references(model).unwrap().iter().any(|path| path == alias), "{} on {at}", effect.id);
            let model = decode(model);
            let keys = model.get("m_modelInfo").unwrap().get("m_keyValueText").unwrap().as_str().unwrap();
            assert_eq!(keys.matches(alias).count(), 1, "{} on {at}", effect.id);
            assert!(configs.iter().any(|config| {
                let Some(name) = config.get("m_name").and_then(|name| name.as_str()) else { return false };
                keys.contains(&format!("config = \"{name}\""))
            }), "no matching configuration for {} on {at}", effect.id);
        }
    }
    println!("{} courier effects checked on four models each", effects.len());
}

#[test]
#[ignore = "requires a local Dota 2 installation"]
fn baby_roshans_of_the_game_carry_their_gems_beside_a_hero_with_the_same_one() {
    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let data = tempfile::tempdir().unwrap();
    let engine = Engine { dota, data_dir: data.path().to_path_buf(), refuse_while_running: true };
    for (item, gem) in [("10096", "47"), ("10374", "163"), ("10478", "206"), ("10479", "205"), ("25614", "15"), ("13775", "15"), ("ghost", "15")] {
        let courier = if item == "ghost" { Pick::world("courier_effect", "18372") } else { Pick::world("courier", item).with_effect((gem == "15").then_some(15)) };
        let picks = [courier, Pick::hero("npc_dota_hero_axe", crate::apply::HERO_EFFECT_SLOT, gem)];
        let built = engine.contents(&archive, &picks, &mut picks.clone(), &EffectsFor::Picked).unwrap();
        let file = |path: &str| built.own_files.iter().find(|(known, _)| known == path).map(|(_, bytes)| bytes);
        assert!(file(&format!("particles/dme_fx/effect_{gem}.vpcf_c")).is_some(), "the hero's own is there too");
        for at in ["donkey", "donkey_dire", "donkey_wings", "donkey_dire_wings"] {
            let model = file(&format!("models/props_gameplay/{at}.vmdl_c")).unwrap();
            let effects: Vec<String> = resource::references(model).unwrap().into_iter().filter(|path| path.starts_with("particles/dme_fx/courier_")).collect();
            assert!(!effects.is_empty(), "{item} has no effect on {at}");
            for path in effects {
                assert!(file(&format!("{path}_c")).is_some(), "{path} is not in the package");
            }
        }
        assert!(built.missing_others.is_empty(), "{:?}", built.missing_others);
    }
}

#[test]
#[ignore = "requires a local Dota 2 installation"]
fn razor_and_zeus_of_the_game_run_as_the_server_asks_and_only_their_own_body_is_replaced() {
    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let data = tempfile::tempdir().unwrap();
    let engine = Engine { dota, data_dir: data.path().to_path_buf(), refuse_while_running: true };
    let set = |hero: &str, picks: &[(&str, &str)]| -> Vec<Pick> { picks.iter().map(|(slot, item)| Pick::hero(hero, slot, item)).collect() };
    let (razor, zeus) = ("npc_dota_hero_razor", "npc_dota_hero_zuus");
    let mut arcana = set(razor, &[("belt", "23099"), ("arms", "23098"), ("armor", "23097"), ("head", "23096"), ("weapon", "23095")]);
    arcana[4].style = 1;
    for (picks, own, body) in [
        (arcana, "models/heroes/razor/razor.vmdl_c", Some("models/items/razor/razor_arcana/razor_arcana.vmdl_c")),
        (set(zeus, &[("head", "6914"), ("arms", "8692"), ("back", "8693")]), "models/heroes/zeus/zeus.vmdl_c", Some("models/heroes/zeus/zeus_arcana.vmdl_c")),
        (set(razor, &[("head", "9353"), ("armor", "9354"), ("belt", "9355"), ("arms", "9356"), ("weapon", "9357")]), "models/heroes/razor/razor.vmdl_c", None),
        (set(zeus, &[("arms", "8692"), ("back", "8693")]), "models/heroes/zeus/zeus.vmdl_c", None),
    ] {
        let built = engine.contents(&archive, &picks, &mut picks.clone(), &EffectsFor::Picked).unwrap();
        let file = |path: &str| built.own_files.iter().find(|(known, _)| known == path).map(|(_, bytes)| bytes);
        let Some(body) = body else {
            assert!(file(own).is_none(), "{own}");
            continue;
        };
        let vanilla = archive.read(own).unwrap().unwrap();
        assert_eq!(aseq::wrong_loops(&vanilla, file(own).unwrap()).unwrap(), Vec::<String>::new(), "{own}");
        assert!(file(body).is_none(), "{body}");
    }
}

#[test]
#[ignore = "requires a local Dota 2 installation"]
fn every_checked_body_of_the_game_goes_in_the_package_with_its_runs_and_idles_in_order() {
    let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let items = archive.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&items).unwrap();
    let data = tempfile::tempdir().unwrap();
    let engine = Engine { dota, data_dir: data.path().to_path_buf(), refuse_while_running: true };
    let heroes = HeroFiles::read(&archive);
    let compiled = |path: &str| format!("{}_c", resource::normal(path));
    let mut rounds: Vec<Vec<(Pick, &str, String)>> = Vec::new();
    for (body, checked_at) in aseq::CHECKED_LOOPS {
        let names = |block: &crate::kv::Block<'_>| block.str("modifier").is_some_and(|model| resource::normal(&String::from_utf8_lossy(model)) == *body);
        let (item, block) = game
            .items()
            .iter()
            .find_map(|item| ["entity_model", "hero_model_change"].iter().flat_map(|kind| item.visuals_of_type(kind, true)).find(names).map(|block| (item, block)))
            .unwrap_or_else(|| panic!("no item gives {body}"));
        let from = String::from_utf8_lossy(block.str("asset").unwrap()).to_string();
        let at = if from.ends_with(".vmdl") { from } else { heroes.model(&from).unwrap().to_string() };
        assert_eq!(resource::normal(&at), *checked_at, "{body}");
        let style = block.str("style").and_then(|style| std::str::from_utf8(style).ok()?.parse().ok()).unwrap_or(0);
        let pick = Pick::hero(item.heroes[0], &game.slot(item).unwrap(), item.id).styled(style);
        match rounds.iter_mut().find(|round| round.iter().all(|(other, ..)| other.hero != pick.hero)) {
            Some(round) => round.push((pick, body, at)),
            None => rounds.push(vec![(pick, body, at)]),
        }
    }
    for round in &rounds {
        let picks: Vec<Pick> = round.iter().map(|(pick, ..)| pick.clone()).collect();
        let built = engine.contents(&archive, &picks, &mut picks.clone(), &EffectsFor::Picked).unwrap();
        let file = |path: &str| built.own_files.iter().find(|(known, _)| *known == compiled(path)).map(|(_, bytes)| bytes);
        for (_, body, at) in round {
            let own = archive.read(&compiled(at)).unwrap().unwrap();
            let theirs = archive.read(&compiled(body)).unwrap().unwrap();
            let packed = file(at).unwrap_or_else(|| panic!("{body} is not at {at}"));
            let attacks = aseq::align_model_for_online(body, &theirs).unwrap().unwrap_or(theirs);
            let expected = aseq::align_loops(body, at, &own, &attacks).unwrap().unwrap();
            for activity in ["ACT_DOTA_RUN", "ACT_DOTA_IDLE", "ACT_DOTA_ATTACK", "ACT_DOTA_DIE", "ACT_DOTA_CAST_ABILITY_1", "ACT_DOTA_CAST_ABILITY_2"] {
                assert_eq!(aseq::activity_variants(packed, activity).unwrap(), aseq::activity_variants(&expected, activity).unwrap(), "{body} {activity}");
            }
            assert!(aseq::wrong_loops(&own, packed).unwrap().len() < aseq::wrong_loops(&own, &attacks).unwrap().len(), "{body}");
            assert!(file(body).is_none(), "{body}: its owner is shown the game's");
        }
    }
    println!("{} bodies in {} packages", aseq::CHECKED_LOOPS.len(), rounds.len());
}

#[test]
fn missing_ambient_particles_use_a_small_effect_only_when_its_texture_exists_and_the_original_does_not() {
    let texture = "materials/particle/particle_glow_01.vtex";
    for path in [
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_back_ambient.vpcf",
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_bow_ambient.vpcf",
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_helmet_ambient.vpcf",
        "particles/econ/items/meepo/crystal_scavenger/crystal_scavenger.vpcf",
    ] {
        let sample = SAMPLE.replace("particles/econ/items/axe/vanguard/weapon.vpcf", path);
        let run = |extra: &[&str]| {
            let files: Vec<_> = FILES[..3].iter().chain(extra).map(|&file| (file, b"compiled".as_slice())).collect();
            let fake = fake_install_of(&sample, &files);
            let result = fake.engine.apply(&picks()).unwrap();
            let archive = Archive::open(&fake.engine.dota.mod_package()).unwrap();
            (result.missing_files.is_empty(), archive.read(&format!("{path}_c")).unwrap())
        };
        let (complete, particle) = run(&[&format!("{texture}_c")]);
        assert!(complete, "{path}");
        let bytes = particle.unwrap();
        assert_eq!(resource::references(&bytes).unwrap(), [texture]);
        let file = crate::kv3::Compiled::parse(&bytes).unwrap();
        let root = crate::kv3::decode_block(file.data()).unwrap().value;
        assert_eq!(root.get("_class").unwrap().as_str(), Some("CParticleSystemDefinition"));
        for key in ["m_Emitters", "m_Initializers", "m_Renderers", "m_Operators"] {
            assert!(!root.get(key).unwrap().as_array().unwrap().is_empty());
        }
        assert_eq!(run(&[]), (false, None));
        assert_eq!(run(&[&format!("{path}_c"), &format!("{texture}_c")]), (true, None));
    }
}

#[test]
fn apply_writes_the_package_and_sets_the_game_up() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let applied = fake.engine.apply(&picks()).unwrap();
    assert_eq!(applied.changes.len(), 3);
    assert!(applied.missing_files.is_empty());

    let package = Archive::open(&dota.mod_package()).unwrap();
    assert_eq!(package.len(), 4);
    assert!(package.contains("particles/dme_preload/axe.vpcf_c"));
    assert!(package.verify_checksums().unwrap().all_ok());
    for entry in package.entries() {
        assert!(!entry.is_embedded() && entry.archive_index() == 0 && entry.offset() % 16 == 0);
    }
    let inside = package.read(ITEMS_GAME).unwrap().unwrap();
    let data_file = dota.mod_dir().join("pak01_000.vpk");
    assert_eq!(
        applied.package_len,
        (std::fs::metadata(dota.mod_package()).unwrap().len() + std::fs::metadata(&data_file).unwrap().len()) as usize
    );
    let game = ItemsGame::parse(&inside).unwrap();
    assert_eq!(game.item("2").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));

    let branch = read(dota.gameinfo_branch());
    assert!(branch.contains("Game\tmod_enjoyer"));
    let signatures = read(dota.signatures());
    assert!(signatures.starts_with(&fake.signatures));
    let parsed = Signatures::parse(signatures.as_bytes()).unwrap();
    let ours: Vec<_> = parsed.extra_lines().collect();
    assert_eq!(ours.len(), 1);
    assert_eq!(ours[0].path, "...\\..\\..\\dota\\gameinfo_branchspecific.gi");
    assert!(signatures::matches(&ours[0], branch.as_bytes()));

    let status = fake.engine.status().unwrap();
    assert_eq!(status.state, ModState::On);
    assert_eq!(status.picks, picks());

    for folder in [dota.signatures(), dota.gameinfo_branch(), dota.mod_package()] {
        let leftovers = std::fs::read_dir(folder.parent().unwrap())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".dme-tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }
}

#[test]
fn other_trees_go_in_the_package_as_files_of_their_own() {
    let materials = crate::trees::tests::trees_of(trees::kind("autumn").unwrap());
    let mut files = FILES.to_vec();
    files.extend(materials.iter().map(String::as_str));
    let fake = fake_install(&files);
    let dota = &fake.engine.dota;
    let autumn = Pick::world("trees", "autumn");
    let mut both = picks();
    both.insert(1, autumn.clone());

    let applied = fake.engine.apply(&both).unwrap();
    let told: Vec<(&str, &str)> = applied.changes.iter().map(|change| (change.slot.as_str(), change.item_name.as_str())).collect();
    assert_eq!(told, [("weapon", "Axe of the Vanguard"), ("trees", "Autumn trees"), ("head", "Helm of the \\\"Vanguard\\\""), ("misc", "Bracers of the Vanguard")]);

    let package = Archive::open(&dota.mod_package()).unwrap();
    assert_eq!(package.len(), 12, "with the two picked models where the default items' own are and Axe's preload particle");
    assert!(package.contains("particles/dme_preload/axe.vpcf_c"));
    assert!(package.verify_checksums().unwrap().all_ok());
    for own in ["tree_oak_leaves_00", "tree_oak_leaves_05", "tree_pine_frond_00", "tree_bamboo_leaves_01", "dire_tree007c"] {
        assert!(package.contains(&format!("materials/models/props_tree/{own}.vmat_c")), "{own}");
    }
    assert!(!package.contains("materials/models/props_tree/tree_oak_autumn_leaves_00.vmat_c"));
    let inside = package.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&inside).unwrap();
    assert_eq!(game.item("2").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));

    assert_eq!(fake.engine.status().unwrap().picks, both);
    assert!(matches!(fake.engine.make_ready(&both, &EffectsFor::Every).unwrap(), Ready::Already));
    assert!(matches!(fake.engine.make_ready(std::slice::from_ref(&autumn), &EffectsFor::Every).unwrap(), Ready::Applied(applied) if applied.changes.len() == 1));
    let package = Archive::open(&dota.mod_package()).unwrap();
    assert_eq!(package.len(), 8);
    assert!(!package.contains(ITEMS_GAME));
    package.verify_package().unwrap();
    assert!(fake.engine.restore().unwrap().package_removed);
    assert!(!dota.mod_dir().exists());

    assert!(matches!(fake.engine.apply(&[Pick::world("trees", "winter")]), Err(Error::NotFound(_))));
    assert!(matches!(fake.engine.apply(&[Pick::world("trees", "palms")]), Err(Error::NotFound(_))));
    assert!(matches!(fake.engine.apply(&[autumn.clone(), autumn]), Err(Error::Refused(_))));
    assert_eq!(state(&fake), ModState::Off);
}

#[test]
fn another_look_for_the_map_goes_in_the_package_as_a_file_of_its_own() {
    use crate::map_effect::tests::{GRAPHIC, MAP_EFFECTS, OWN_FILE};
    let fake = fake_install_of(MAP_EFFECTS, &[(GRAPHIC, b"the graphic look"), (OWN_FILE, b"the game's own look")]);
    let dota = &fake.engine.dota;
    let graphic = Pick::world("map_effect", "18380");
    let picks = [graphic.clone(), Pick::world("courier", "600")];

    let applied = fake.engine.apply(&picks).unwrap();
    let told: Vec<(&str, &str)> = applied.changes.iter().map(|change| (change.slot.as_str(), change.item_name.as_str())).collect();
    assert_eq!(told, [("map_effect", "Graphic Shader Effect"), ("courier", "A Courier")], "one change for each pick, in their order");

    let package = Archive::open(&dota.mod_package()).unwrap();
    assert_eq!(package.len(), 2);
    assert_eq!(package.read(OWN_FILE).unwrap().unwrap(), b"the graphic look");
    assert!(!package.contains(GRAPHIC));
    assert_eq!(fake.engine.status().unwrap().picks, picks);
    assert!(matches!(fake.engine.make_ready(&picks, &EffectsFor::Every).unwrap(), Ready::Already));

    fake.engine.apply(std::slice::from_ref(&graphic)).unwrap();
    let package = Archive::open(&dota.mod_package()).unwrap();
    assert!(!package.contains(ITEMS_GAME));
    assert_eq!(package.read(OWN_FILE).unwrap().unwrap(), b"the graphic look");
    package.verify_package().unwrap();
    assert!(fake.engine.restore().unwrap().package_removed);

    for wrong in ["18381", "600", "99999"] {
        assert!(matches!(fake.engine.apply(&[Pick::world("map_effect", wrong)]), Err(Error::NotFound(_))), "{wrong}");
    }
    assert!(matches!(fake.engine.apply(&[graphic.clone(), graphic]), Err(Error::Refused(_))));
    assert_eq!(state(&fake), ModState::Off);
}

#[test]
fn an_emblem_rides_on_a_slot_that_the_heros_own_file_lists() {
    let items = crate::effects::tests::emblems();
    let axe = br##""DOTAHeroes" { "npc_dota_hero_axe" { "ItemSlots" {
        "0" { "SlotName" "weapon" "SlotText" "#LoadoutSlot_Weapon" }
        "1" { "SlotName" "head" "SlotText" "#LoadoutSlot_Head" }
    } } }"##;
    let effect = ("particles/events/t17/hero_effect.vpcf_c", b"compiled".as_slice());
    let carriers = |fake: &Fake| -> Vec<String> {
        let inside = Archive::open(&fake.engine.dota.mod_package()).unwrap().read(ITEMS_GAME).unwrap().unwrap();
        let game = ItemsGame::parse(&inside).unwrap();
        let has_it = |item: &&crate::items::Item<'_>| String::from_utf8_lossy(&inside[item.block.start()..item.block.end()]).contains("t17/hero_effect.vpcf");
        game.items().iter().filter(|item| item.is_default()).filter(has_it).map(|item| item.id.to_string()).collect()
    };
    let emblem = [Pick::world("emblem", "638")];

    let with_his_file = fake_install_of(&items, &[effect, ("scripts/npc/heroes/npc_dota_hero_axe.txt", axe.as_slice())]);
    let applied = with_his_file.engine.apply(&emblem).unwrap();
    assert_eq!(applied.changes.len(), 1);
    assert!(applied.missing_files.is_empty());
    assert_eq!(carriers(&with_his_file), ["2", "6", "8"], "his hair, which he always wears; the other heroes as the item database has them");

    let without = fake_install_of(&items, &[effect]);
    without.engine.apply(&emblem).unwrap();
    assert_eq!(carriers(&without), ["3", "6", "8"]);
}

#[test]
fn an_emblems_effect_goes_in_the_package_held_by_the_hero() {
    use crate::effects::tests::{drivers_of, emblem_file};
    use crate::kv3::tests::text;
    let items = crate::effects::tests::emblems();
    let path = "particles/events/t17/hero_effect.vpcf_c";
    let emblem = [Pick::world("emblem", "638")];
    let package_of = |file: &[u8]| {
        let fake = fake_install_of(&items, &[(path, file)]);
        fake.engine.apply(&emblem).unwrap();
        let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
        (fake, package)
    };

    let (_fake, package) = package_of(&emblem_file("self", Some("PATTACH_WORLDORIGIN")));
    let written = package.read(path).unwrap().expect("the emblem's effect is in the package");
    assert_eq!(drivers_of(&written)[0], [("m_entityName".to_string(), text("parent"))]);
    assert_eq!(package.len(), 2);

    assert!(!package_of(&emblem_file("parent", None)).1.contains(path));
    assert!(!package_of(b"compiled").1.contains(path));
}

#[test]
fn restore_gives_back_the_original_bytes() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    fake.engine.apply(&picks()).unwrap();

    let restored = fake.engine.restore().unwrap();
    assert_eq!(
        restored,
        Restored { gameinfo_restored: true, signatures_restored: true, package_removed: true, notes: vec![] }
    );
    assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert!(!dota.mod_dir().exists());
    let status = fake.engine.status().unwrap();
    assert_eq!(status.state, ModState::Off);
    assert!(status.picks.is_empty());

    assert_eq!(fake.engine.restore().unwrap(), Restored::default());
}

#[test]
fn originals_are_backed_up_once_and_never_overwritten() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();
    fake.engine.apply(&picks()).unwrap();
    let backup = fake.engine.data_dir.join("backup").join("6973");
    assert_eq!(read(backup.join("dota.signatures")), fake.signatures);
    assert_eq!(read(backup.join(BRANCH_FILE)), BRANCH_TEXT);
}

#[test]
fn applying_again_does_not_stack_lines() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();
    let first = (read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch()));
    fake.engine.apply(&picks()).unwrap();
    let second = (read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch()));
    assert_eq!(first, second);
    assert_eq!(state(&fake), ModState::On);
}

#[test]
fn a_dota_update_is_noticed_and_repaired_by_applying_again() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();

    std::fs::write(fake.engine.dota.signatures(), &fake.signatures).unwrap();
    assert!(state(&fake).is_half_undone());
    fake.engine.apply(&picks()).unwrap();
    assert_eq!(state(&fake), ModState::On);

    let (signatures, ours) = (read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch()));
    std::fs::write(fake.engine.dota.gameinfo_branch(), BRANCH_TEXT).unwrap();
    assert!(state(&fake).is_half_undone());
    fake.engine.apply(&picks()).unwrap();
    assert_eq!(state(&fake), ModState::On);

    std::fs::remove_file(fake.engine.dota.mod_dir().join("pak01_000.vpk")).unwrap();
    assert!(matches!(state(&fake), ModState::NeedsRepair(_)) && !state(&fake).is_half_undone());
    fake.engine.apply(&picks()).unwrap();
    assert_eq!(state(&fake), ModState::On);

    std::fs::remove_file(fake.engine.dota.mod_package()).unwrap();
    assert!(matches!(state(&fake), ModState::NeedsRepair(_)) && !state(&fake).is_half_undone());
    assert!(!ModState::On.is_half_undone() && !ModState::Off.is_half_undone());

    fake.engine.apply(&picks()).unwrap();
    std::fs::write(fake.engine.dota.signatures(), &fake.signatures).unwrap();
    fake.engine.restore().unwrap();
    assert_eq!(state(&fake), ModState::Off);
    assert_eq!((read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch())), (fake.signatures.clone(), BRANCH_TEXT.to_string()));
    fake.engine.apply(&picks()).unwrap();
    assert_eq!((read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch())), (signatures, ours));
    std::fs::write(fake.engine.dota.gameinfo_branch(), BRANCH_TEXT).unwrap();
    fake.engine.restore().unwrap();
    assert_eq!(state(&fake), ModState::Off);
    assert_eq!((read(fake.engine.dota.signatures()), read(fake.engine.dota.gameinfo_branch())), (fake.signatures.clone(), BRANCH_TEXT.to_string()));
}

fn update_to(fake: &Fake, build: &str, game_files: &[&str]) {
    let dota = &fake.engine.dota;
    std::fs::write(dota.steam_inf(), format!("ClientVersion={build}
VersionDate=Nov 20 2026
")).unwrap();
    std::fs::write(dota.signatures(), &fake.signatures).unwrap();
    let mut files = vec![PackFile { path: ITEMS_GAME, data: SAMPLE.as_bytes() }];
    files.extend(game_files.iter().map(|&path| PackFile { path, data: b"compiled of the new build" }));
    std::fs::write(dota.game_archive(), vpk::build(&files).unwrap()).unwrap();
}

#[test]
fn the_picks_are_put_back_in_a_game_that_a_dota_update_left_half_undone() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    fake.engine.apply(&picks()).unwrap();
    let edited = (read(dota.signatures()), read(dota.gameinfo_branch()));
    assert!(!fake.engine.status().unwrap().undone_by_an_update(), "the picks are in the game as Play put them");
    assert!(matches!(fake.engine.mend(&picks(), &EffectsFor::Every).unwrap(), Mended::Later), "nothing to put back");

    update_to(&fake, "6974", &FILES);
    let status = fake.engine.status().unwrap();
    assert!(status.state.is_half_undone() && status.undone_by_an_update());
    let Mended::Back(applied) = fake.engine.mend(&picks(), &EffectsFor::Every).unwrap() else { panic!("the picks are put back") };
    assert_eq!(applied.changes.len(), 3);
    let status = fake.engine.status().unwrap();
    assert_eq!(status.state, ModState::On);
    assert!(status.package_is_current && status.applied_build == "6974" && !status.undone_by_an_update());
    assert_eq!((read(dota.signatures()), read(dota.gameinfo_branch())), edited, "both files edited again, as Play edits them");
    let package = Archive::open(&dota.mod_package()).unwrap();
    let models = package.entries().iter().filter(|entry| package.path_of(entry).ends_with(".vmdl_c")).map(|entry| package.read_entry(entry).unwrap()).collect::<Vec<_>>();
    assert!(!models.is_empty() && models.iter().all(|data| data == b"compiled of the new build"));

    let backup = fake.engine.data_dir.join("backup").join("6974");
    assert_eq!(read(backup.join("dota.signatures")), fake.signatures);
    assert_eq!(read(backup.join(BRANCH_FILE)), BRANCH_TEXT);
    fake.engine.restore().unwrap();
    assert_eq!((read(dota.signatures()), read(dota.gameinfo_branch())), (fake.signatures.clone(), BRANCH_TEXT.to_string()));
}

#[test]
fn the_picks_are_put_back_where_an_update_changed_both_files_but_not_where_steam_verified_them() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    fake.engine.apply(&picks()).unwrap();

    std::fs::write(dota.signatures(), &fake.signatures).unwrap();
    std::fs::write(dota.gameinfo_branch(), BRANCH_TEXT).unwrap();
    assert!(matches!(state(&fake), ModState::NeedsRepair(_)) && !state(&fake).is_half_undone());
    assert!(!fake.engine.status().unwrap().undone_by_an_update());
    assert!(matches!(fake.engine.mend(&picks(), &EffectsFor::Every).unwrap(), Mended::Later));

    update_to(&fake, "6974", &FILES);
    assert!(fake.engine.status().unwrap().undone_by_an_update());
    assert!(matches!(fake.engine.mend(&picks(), &EffectsFor::Every).unwrap(), Mended::Back(_)));
    assert_eq!(state(&fake), ModState::On);

    fake.engine.restore().unwrap();
    update_to(&fake, "6975", &FILES);
    assert!(!fake.engine.status().unwrap().undone_by_an_update());
}

#[test]
fn a_game_that_the_picks_cannot_be_put_back_in_is_put_back_to_normal() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    fake.engine.apply(&picks()).unwrap();
    update_to(&fake, "6974", &[]);
    assert!(state(&fake).is_half_undone());
    let Mended::Normal { why, restored } = fake.engine.mend(&picks(), &EffectsFor::Every).unwrap() else { panic!("put back to normal") };
    assert!(why.to_string().contains("models"), "{why}");
    assert!(restored.gameinfo_restored && restored.package_removed);
    assert_eq!(state(&fake), ModState::Off, "never left half undone");
    assert_eq!((read(dota.signatures()), read(dota.gameinfo_branch())), (fake.signatures.clone(), BRANCH_TEXT.to_string()));
    assert!(!fake.engine.status().unwrap().undone_by_an_update(), "and not tried again");
    assert!(fake.engine.mend(&[], &EffectsFor::Every).is_err(), "with no picks, going back to normal is what is wanted");
}

#[test]
fn a_file_changed_by_something_else_is_not_touched() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let foreign = BRANCH_TEXT.replace("570", "571");
    std::fs::write(dota.gameinfo_branch(), &foreign).unwrap();

    assert!(matches!(state(&fake), ModState::ChangedByOther(_)));
    assert!(matches!(fake.engine.apply(&picks()), Err(Error::NotValves)));
    assert_eq!(read(dota.gameinfo_branch()), foreign);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert!(!dota.mod_dir().exists());
    assert!(!fake.engine.data_dir.exists());

    let restored = fake.engine.restore().unwrap();
    assert!(!restored.gameinfo_restored && !restored.signatures_restored);
    assert_eq!(restored.notes.len(), 1);
    assert_eq!(read(dota.gameinfo_branch()), foreign);
}

#[test]
fn another_tools_signature_line_is_left_alone() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let foreign_branch = BRANCH_TEXT.replace("570", "571");
    let foreign_signatures = format!(
        "{}{}\r\n",
        fake.signatures,
        signatures::make_line("...\\..\\..\\dota\\gameinfo_branchspecific.gi", foreign_branch.as_bytes())
    );
    std::fs::write(dota.gameinfo_branch(), &foreign_branch).unwrap();
    std::fs::write(dota.signatures(), &foreign_signatures).unwrap();

    let restored = fake.engine.restore().unwrap();
    assert!(!restored.signatures_restored);
    assert_eq!(restored.notes.len(), 2);
    assert_eq!(read(dota.signatures()), foreign_signatures);
}

#[test]
fn an_item_whose_model_the_game_lacks_is_refused_before_anything_is_written() {
    let fake = fake_install(&FILES[..2]);
    let dota = &fake.engine.dota;
    let error = fake.engine.apply(&picks()).unwrap_err();
    assert!(matches!(&error, Error::MissingModels(models) if models.iter().any(|model| model.contains("vanguard_misc.vmdl"))), "{error}");
    assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert!(!dota.mod_dir().exists());
    assert_eq!(state(&fake), ModState::Off);
}

#[test]
fn the_picked_models_go_in_the_package_where_the_default_items_own_are() {
    let files: Vec<(&str, &[u8])> =
        vec![(FILES[0], b"the vanguard axe"), (FILES[1], b"the vanguard helm"), (FILES[2], b"the vanguard bracers"), (FILES[3], b"the effect")];
    let fake = fake_install_of(SAMPLE, &files);
    let applied = fake.engine.apply(&picks()).unwrap();
    assert_eq!(applied.changes[0].model.as_deref(), Some("models/items/axe/vanguard_weapon/vanguard_weapon.vmdl"));

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    assert_eq!(package.read("models/heroes/axe/axe_weapon.vmdl_c").unwrap().unwrap(), b"the vanguard axe");
    assert_eq!(package.read("models/heroes/axe/axe_ponytail.vmdl_c").unwrap().unwrap(), b"the vanguard helm");
    assert!(package.contains("particles/dme_preload/axe.vpcf_c"));
    assert_eq!(package.len(), 4);
    let inside = package.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&inside).unwrap();
    assert_eq!(game.item("2").unwrap().model, Some("models/heroes/axe/axe_weapon.vmdl"));
    assert_eq!(game.item("4").unwrap().model, Some("models/heroes/axe/axe_ponytail.vmdl"));
    assert_eq!(game.item("8653").unwrap().model, Some("models/items/axe/vanguard_misc/vanguard_misc.vmdl"));
}

#[test]
fn the_picked_items_sounds_go_in_the_package_in_the_place_of_the_heros_own() {
    use crate::kv3::Value;
    use crate::kv3::tests::{compiled, object, text};
    let event = |file: &str| object(&[("type", text("dota_src1_3d")), ("vsnd_files", Value::Array(vec![text(file)]))]);
    let axe_sounds = compiled(&object(&[
        ("Hero_Axe.Attack", event("sounds/axe/attack.vsnd")),
        ("Hero_Axe.Attack.Vanguard", event("sounds/axe/vanguard.vsnd")),
    ]));
    let path = "soundevents/game_sounds_heroes/game_sounds_axe.vsndevts_c";
    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push((path, &axe_sounds));
    let swap = "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"sound\"\r\n\t\t\t\t\t\"asset\"\t\t\"Hero_Axe.Attack\"\r\n\t\t\t\t\t\"modifier\"\t\t\"Hero_Axe.Attack.Vanguard\"\r\n\t\t\t\t}\r\n";
    let items_game = sample_with(swap);
    let fake = fake_install_of(&items_game, &files);
    fake.engine.apply(&picks()).unwrap();

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let written = package.read(path).unwrap().expect("Axe's sounds are in the package");
    let values = crate::kv3::Compiled::parse(&written).unwrap().values().unwrap();
    assert_eq!(values.get("Hero_Axe.Attack"), Some(&event("sounds/axe/vanguard.vsnd")));
    assert_eq!(values.get("Hero_Axe.Attack.Vanguard"), Some(&event("sounds/axe/vanguard.vsnd")));

    let fake = fake_install_of(SAMPLE, &files);
    fake.engine.apply(&picks()).unwrap();
    assert!(!Archive::open(&fake.engine.dota.mod_package()).unwrap().contains(path));
}

#[test]
fn the_body_a_picked_item_gives_the_hero_goes_in_the_package_where_the_heros_own_is() {
    let hero_file = "\"DOTAHeroes\"\n{\n\"npc_dota_hero_axe\"\n{\n\"Model\" \"models/heroes/axe/axe.vmdl\"\n\"ItemSlots\"\n{\n\"0\"\n{\n\"SlotName\" \"weapon\"\n}\n}\n}\n}\n";
    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push(("scripts/npc/heroes/npc_dota_hero_axe.txt", hero_file.as_bytes()));
    files.push(("models/items/axe/bare/axe_bare.vmdl_c", b"the bare body"));
    let swap = "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"entity_model\"\r\n\t\t\t\t\t\"asset\"\t\t\"npc_dota_hero_axe\"\r\n\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/bare/axe_bare.vmdl\"\r\n\t\t\t\t}\r\n";
    let items_game = sample_with(swap);
    let fake = fake_install_of(&items_game, &files);
    fake.engine.apply(&picks()).unwrap();

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    assert_eq!(package.read("models/heroes/axe/axe.vmdl_c").unwrap().unwrap(), b"the bare body");

    let fake = fake_install_of(SAMPLE, &files);
    fake.engine.apply(&picks()).unwrap();
    assert!(!Archive::open(&fake.engine.dota.mod_package()).unwrap().contains("models/heroes/axe/axe.vmdl_c"));
}

#[test]
fn a_missing_effect_is_reported_and_does_not_stop_the_apply() {
    let fake = fake_install(&FILES[..3]);
    let applied = fake.engine.apply(&picks()).unwrap();
    assert_eq!(applied.missing_files, ["particles/econ/items/axe/vanguard/weapon.vpcf"]);
    assert_eq!(state(&fake), ModState::On);
}

#[test]
fn an_effect_the_game_has_one_folder_away_goes_in_the_package_under_its_name() {
    let mut files: Vec<(&str, &[u8])> = FILES[..3].iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push(("particles/_2econ/items/axe/vanguard/weapon.vpcf_c", b"the effect"));
    let fake = fake_install_of(SAMPLE, &files);
    let applied = fake.engine.apply(&picks()).unwrap();
    assert!(applied.missing_files.is_empty(), "{:?}", applied.missing_files);

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    assert_eq!(package.len(), 5, "the item database, the effect, two picked models, and Axe's preload particle");
    assert!(package.contains("particles/dme_preload/axe.vpcf_c"));
    assert_eq!(package.read("particles/econ/items/axe/vanguard/weapon.vpcf_c").unwrap().unwrap(), b"the effect");
}

#[test]
fn world_picks_and_styles_are_applied_and_remembered() {
    let mut files = FILES.to_vec();
    files.extend([
        "models/items/axe/crested/crested_gold.vmdl_c",
        "particles/gold.vpcf_c",
        "models/courier/drodo/drodo.vmdl_c",
        "particles/econ/courier/courier_drodo/ambient.vpcf_c",
    ]);
    let fake = fake_install(&files);
    let picks = vec![
        Pick::hero(AXE, "weapon", "9040"),
        Pick::hero(AXE, "head", "9500").styled(1),
        Pick::world("courier", "10003"),
    ];
    let applied = fake.engine.apply(&picks).unwrap();
    assert_eq!(applied.changes.len(), 3);
    assert!(applied.missing_files.is_empty(), "{:?}", applied.missing_files);

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    assert!(package.contains("models/heroes/axe/axe_ponytail.vmdl_c"));
    let inside = package.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&inside).unwrap();
    assert_eq!(game.item("4").unwrap().model, Some("models/heroes/axe/axe_ponytail.vmdl"));
    assert_eq!(game.item("595").unwrap().block.str("particle_folder").unwrap(), b"particles/econ/courier/courier_drodo");

    let later = Engine {
        dota: fake.engine.dota.clone(),
        data_dir: fake.engine.data_dir.clone(),
        refuse_while_running: false,
    };
    assert_eq!(later.status().unwrap().picks, picks);
}

#[test]
fn maps_are_looked_for_in_the_maps_folder() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let archive = Archive::open(&dota.game_archive()).unwrap();
    assert!(game_has_file(dota, &archive, "models/items/axe/vanguard_head/vanguard_head.vmdl"));
    assert!(game_has_file(dota, &archive, "Models\\Items\\Axe\\vanguard_head\\vanguard_head.vmdl"));
    assert!(!game_has_file(dota, &archive, "models/items/axe/other.vmdl"));

    let scene = "maps/scenes/mvp/mvp_pudge_arcana.vmap";
    assert!(!game_has_file(dota, &archive, "maps/dota_desert.vmap"));
    assert!(!game_has_file(dota, &archive, scene));
    for map in ["maps/dota_desert.vmap", scene] {
        let package = dota.map_package(map).unwrap();
        std::fs::create_dir_all(package.parent().unwrap()).unwrap();
        std::fs::write(package, b"").unwrap();
    }
    assert!(game_has_file(dota, &archive, "maps/dota_desert.vmap"));
    assert!(game_has_file(dota, &archive, scene));
    assert!(!game_has_file(dota, &archive, "maps/dota_winter.vmap"));
    assert!(!game_has_file(dota, &archive, "maps/mvp_pudge_arcana.vmap"), "the folder matters");
}

#[test]
fn a_wrong_pick_changes_nothing() {
    let fake = fake_install(&FILES);
    let wrong = vec![Pick::hero(AXE, "weapon", "1")];
    assert!(matches!(fake.engine.apply(&wrong), Err(Error::NotFound(_))));
    assert_eq!(state(&fake), ModState::Off);
    assert!(!fake.engine.dota.mod_dir().exists());
}

#[test]
fn getting_ready_writes_only_when_something_has_to_change() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let package_time = || std::fs::metadata(dota.mod_package()).unwrap().modified().unwrap();

    assert!(matches!(fake.engine.make_ready(&[], &EffectsFor::Every).unwrap(), Ready::Normal(done) if done == Restored::default()));
    assert!(!dota.mod_dir().exists());

    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    let written = package_time();

    let mut reversed = picks();
    reversed.reverse();
    assert!(matches!(fake.engine.make_ready(&reversed, &EffectsFor::Every).unwrap(), Ready::Already));
    assert_eq!(package_time(), written);

    let fewer = &picks()[..2];
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Already));

    std::fs::write(dota.steam_inf(), "ClientVersion=6974\r\n").unwrap();
    assert!(!fake.engine.status().unwrap().package_is_current);
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Already));

    std::fs::write(dota.signatures(), &fake.signatures).unwrap();
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert_eq!(state(&fake), ModState::On);

    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Picked).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Picked).unwrap(), Ready::Already));
    assert_eq!(fake.engine.status().unwrap().effects_for, EffectsFor::Picked);

    assert!(matches!(fake.engine.make_ready(&[], &EffectsFor::Every).unwrap(), Ready::Normal(done) if done.package_removed));
    assert_eq!(state(&fake), ModState::Off);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT);
}

#[test]
fn play_repairs_a_changed_byte_and_rejects_a_different_valid_package() {
    let fake = fake_install(&FILES);
    let engine = &fake.engine;
    engine.apply(&picks()).unwrap();
    let chunk = engine.dota.mod_dir().join("pak01_000.vpk");
    let original = std::fs::read(&chunk).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    std::fs::write(&chunk, changed).unwrap();
    assert!(matches!(engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert_eq!(std::fs::read(&chunk).unwrap(), original);
    vpk::write_package(&engine.dota.mod_package(), &[PackFile { path: "test/a.txt", data: b"wrong" }]).unwrap();
    assert!(matches!(engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert_eq!(std::fs::read(&chunk).unwrap(), original);
}

#[test]
fn restore_keeps_an_edit_outside_our_markers() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();
    let path = fake.engine.dota.gameinfo_branch();
    let extra = "// added by someone else\r\n";
    std::fs::write(&path, format!("{}{extra}", read(path.clone()))).unwrap();
    let done = fake.engine.restore().unwrap();
    assert!(done.notes.contains(&Note::BranchNotValves));
    assert_eq!(read(path), format!("{BRANCH_TEXT}{extra}"));
}

#[test]
fn a_second_writer_cannot_change_the_same_install() {
    let fake = fake_install(&FILES);
    let guard = fake.engine.begin_write().unwrap();
    let mut other = fake.engine.clone();
    other.data_dir = other.data_dir.join("elsewhere");
    assert!(matches!(other.restore(), Err(Error::Refused(_))));
    drop(guard);
    other.restore().unwrap();
}

#[test]
fn play_recovers_a_directory_swap_interrupted_before_or_after_state_commit() {
    let fake = fake_install(&FILES);
    let engine = &fake.engine;
    engine.apply(&picks()).unwrap();
    let live = engine.dota.mod_dir();
    let work = live.with_file_name("mod_enjoyer.dme-work");
    let old = work.join("previous");
    for step in 0..3 {
        std::fs::create_dir_all(&work).unwrap();
        if step == 2 {
            std::fs::write(work.join("generation"), engine.load().generation).unwrap();
            std::fs::create_dir_all(&old).unwrap();
        } else {
            std::fs::write(work.join("generation"), "uncommitted").unwrap();
            std::fs::rename(&live, &old).unwrap();
            std::fs::create_dir_all(if step == 1 { live.clone() } else { work.join("next") }).unwrap();
        }
        assert!(matches!(engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Already));
        assert!(!work.exists());
    }
}

fn work_folder(fake: &Fake) -> PathBuf {
    fake.engine.dota.mod_dir().with_file_name("mod_enjoyer.dme-work")
}

fn goes_on_after_an_interrupted_write(fake: &Fake, restore: bool, case: &str) {
    let dota = &fake.engine.dota;
    if restore {
        fake.engine.restore().unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_eq!(read(dota.signatures()), fake.signatures, "{case}");
        assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT, "{case}");
        assert!(!dota.mod_dir().exists(), "{case}");
    } else {
        let ready = fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert!(matches!(ready, Ready::Already), "{case}: the working package was lost");
    }
}

#[test]
fn a_write_interrupted_at_any_point_blocks_neither_play_nor_restore() {
    const HALF: &str = "generation.4321.7.dme-tmp";
    let cases: [(&str, &[&str], &str); 8] = [
        ("before the marker", &[], "live"),
        ("while the marker is written", &[HALF], "live"),
        ("twice while the marker is written", &[HALF, "generation.99.0.dme-tmp"], "live"),
        ("while the package is prepared", &["generation", "next"], "live"),
        ("between the renames", &["generation", "next"], "previous"),
        ("before the commit", &["generation"], "both"),
        ("between the renames, the marker lost", &[HALF, "next"], "previous"),
        ("before the commit, the marker lost", &[HALF], "both"),
    ];
    for (case, left, package) in cases {
        for restore in [false, true] {
            let fake = fake_install(&FILES);
            fake.engine.apply(&picks()).unwrap();
            let live = fake.engine.dota.mod_dir();
            let work = work_folder(&fake);
            std::fs::create_dir(&work).unwrap();
            for name in left {
                if *name == "next" {
                    std::fs::create_dir(work.join(name)).unwrap();
                    std::fs::write(work.join(name).join("pak01_dir.vpk"), "half").unwrap();
                } else {
                    std::fs::write(work.join(name), "uncommitted").unwrap();
                }
            }
            if package != "live" {
                std::fs::rename(&live, work.join("previous")).unwrap();
            }
            if package == "both" {
                std::fs::create_dir(&live).unwrap();
                std::fs::write(live.join("pak01_dir.vpk"), "never committed").unwrap();
            }
            goes_on_after_an_interrupted_write(&fake, restore, case);
            assert!(!work.exists(), "{case}");
        }
    }
}

#[test]
fn a_committed_package_is_kept_where_the_marker_was_lost() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();
    let work = work_folder(&fake);
    std::fs::create_dir_all(work.join("previous")).unwrap();
    std::fs::write(work.join("previous").join("pak01_dir.vpk"), "older").unwrap();
    goes_on_after_an_interrupted_write(&fake, false, "marker lost");
    assert!(!work.exists());
}

#[test]
fn files_that_are_not_ours_stay_in_the_work_folder_and_block_nothing() {
    for restore in [false, true] {
        let fake = fake_install(&FILES);
        fake.engine.apply(&picks()).unwrap();
        let work = work_folder(&fake);
        let theirs = [
            "notes.txt", "generation.old.dme-tmp", "generation.1.2.dme-tmp.bak", "generation.1.2x.dme-tmp",
            "generation.dme-tmp", "generation..dme-tmp", "generation.1.dme-tmp", "generation.1.2.3.dme-tmp",
            "generation..2.dme-tmp", "generation.1..dme-tmp", "generation.1..2.dme-tmp",
        ];
        let folder = work.join("generation.1.2.dme-tmp");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("inside.txt"), "theirs").unwrap();
        for name in theirs {
            std::fs::write(work.join(name), "theirs").unwrap();
        }
        std::fs::write(work.join("generation.4321.7.dme-tmp"), "half").unwrap();
        goes_on_after_an_interrupted_write(&fake, restore, "files of others");
        fake.engine.apply(&picks()[..2]).unwrap();
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), theirs.len() + 1, "only our own leftovers go");
        assert!(theirs.iter().all(|name| read(work.join(name)) == "theirs"));
        assert_eq!(read(folder.join("inside.txt")), "theirs");
    }
}

#[cfg(windows)]
fn link(at: &Path, to: &Path) {
    let done = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

#[cfg(windows)]
#[test]
fn a_previous_folder_that_is_a_link_is_refused_and_never_becomes_the_live_one() {
    for marker in [None, Some("generation"), Some("generation.4321.7.dme-tmp")] {
        for (live_left, leads_somewhere) in [(false, true), (true, true), (false, false)] {
            for restore in [false, true] {
                let case = format!("{marker:?}, live {live_left}, target {leads_somewhere}, restore {restore}");
                let fake = fake_install(&FILES);
                fake.engine.apply(&picks()).unwrap();
                let live = fake.engine.dota.mod_dir();
                let work = work_folder(&fake);
                let previous = work.join("previous");
                std::fs::create_dir(&work).unwrap();
                if let Some(name) = marker {
                    std::fs::write(work.join(name), "uncommitted").unwrap();
                }
                let elsewhere = fake._dir.path().join("elsewhere");
                std::fs::rename(&live, &elsewhere).unwrap();
                link(&previous, &elsewhere);
                let package = std::fs::read(elsewhere.join("pak01_dir.vpk")).unwrap();
                if !leads_somewhere {
                    std::fs::rename(&elsewhere, fake._dir.path().join("gone")).unwrap();
                }
                if live_left {
                    std::fs::create_dir(&live).unwrap();
                    std::fs::write(live.join("pak01_dir.vpk"), "never committed").unwrap();
                }
                let done = if restore { fake.engine.restore().map(|_| ()) } else { fake.engine.apply(&picks()).map(|_| ()) };
                assert!(matches!(done, Err(Error::Refused(_))), "{case}: {done:?}");
                assert!(previous.is_symlink(), "{case}: the link was moved or taken away");
                assert!(marker.is_none_or(|name| read(work.join(name)) == "uncommitted"), "{case}");
                if live_left {
                    assert_eq!(read(live.join("pak01_dir.vpk")), "never committed", "{case}");
                } else {
                    assert!(!live.is_symlink() && !live.exists(), "{case}");
                }
                std::fs::remove_dir(&previous).unwrap();
                if restore { fake.engine.restore().map(|_| ()) } else { fake.engine.apply(&picks()).map(|_| ()) }
                    .unwrap_or_else(|e| panic!("{case}: {e:?}"));
                assert!(!work.exists() && !live.is_symlink(), "{case}");
                if leads_somewhere {
                    assert_eq!(std::fs::read(elsewhere.join("pak01_dir.vpk")).unwrap(), package, "{case}");
                }
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_costs_neither_package() {
    use std::os::windows::fs::OpenOptionsExt;
    for (held, marker) in [("state.json", true), ("generation", true), ("state.json", false), ("pak01_dir.vpk", false), ("pak01_000.vpk", false)] {
        for restore in [false, true] {
            let case = format!("{held}, marker {marker}, restore {restore}");
            let fake = fake_install(&FILES);
            fake.engine.apply(&picks()).unwrap();
            let live = fake.engine.dota.mod_dir();
            let work = work_folder(&fake);
            let older = work.join("previous").join("pak01_dir.vpk");
            std::fs::create_dir_all(work.join("previous")).unwrap();
            std::fs::write(&older, "older").unwrap();
            if marker {
                std::fs::write(work.join("generation"), fake.engine.load().generation).unwrap();
            }
            let package = std::fs::read(live.join("pak01_dir.vpk")).unwrap();
            let path = match held {
                "state.json" => fake.engine.state_file(),
                "generation" => work.join(held),
                _ => live.join(held),
            };
            let nobody_else = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            let done = if restore { fake.engine.restore().map(|_| ()) } else { fake.engine.make_ready(&picks(), &EffectsFor::Every).map(|_| ()) };
            drop(nobody_else);
            assert!(matches!(done, Err(Error::Io { action: "read", .. })), "{case}: {done:?}");
            assert_eq!(std::fs::read(live.join("pak01_dir.vpk")).unwrap(), package, "{case}");
            assert_eq!(read(older), "older", "{case}");
            goes_on_after_an_interrupted_write(&fake, restore, &case);
            assert!(!work.exists(), "{case}");
        }
    }
}

#[cfg(windows)]
#[test]
fn cleaning_up_never_reaches_through_a_link() {
    for name in ["", "next", "previous"] {
        for restore in [false, true] {
            let fake = fake_install(&FILES);
            fake.engine.apply(&picks()).unwrap();
            let work = work_folder(&fake);
            let elsewhere = fake._dir.path().join("elsewhere");
            std::fs::create_dir_all(elsewhere.join("next")).unwrap();
            let files = ["generation", "generation.4321.7.dme-tmp", "next/file.txt"];
            for file in files {
                std::fs::write(elsewhere.join(file), "theirs").unwrap();
            }
            if name.is_empty() {
                link(&work, &elsewhere);
            } else {
                std::fs::create_dir(&work).unwrap();
                std::fs::write(work.join("generation"), fake.engine.load().generation).unwrap();
                link(&work.join(name), &elsewhere);
            }
            goes_on_after_an_interrupted_write(&fake, restore, name);
            assert!(!work.is_symlink() && !work.exists(), "{name}");
            assert!(files.iter().all(|file| read(elsewhere.join(file)) == "theirs"), "{name}");
        }
    }
}

#[cfg(windows)]
#[test]
fn play_and_restore_wait_out_a_work_folder_that_is_briefly_held() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    for marker in [None, Some("generation"), Some("generation.4321.7.dme-tmp")] {
        for restore in [false, true] {
            let fake = fake_install(&FILES);
            fake.engine.apply(&picks()).unwrap();
            let work = work_folder(&fake);
            std::fs::create_dir(&work).unwrap();
            if let Some(name) = marker {
                std::fs::write(work.join(name), "uncommitted").unwrap();
            }
            let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(&work).unwrap();
            assert!(std::fs::remove_dir(&work).is_err());
            let let_go = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(400));
                drop(held);
            });
            goes_on_after_an_interrupted_write(&fake, restore, "held");
            let_go.join().unwrap();
            assert!(!work.exists());
        }
    }
}

#[test]
fn a_failed_apply_preserves_the_previous_package_and_state() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let package = || std::fs::read(dota.mod_package()).unwrap();
    let fewer = &picks()[..2];
    fake.engine.apply(fewer).unwrap();
    let of_fewer = package();

    let failed = {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            let _held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(dota.signatures())
                .unwrap();
            fake.engine.apply(&picks())
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let bin_dir = dota.signatures().parent().unwrap().to_path_buf();
            let orig_perms = std::fs::metadata(&bin_dir).unwrap().permissions();
            let mut ro_dir = orig_perms.clone();
            ro_dir.set_mode(0o555);
            std::fs::set_permissions(&bin_dir, ro_dir).unwrap();
            let result = fake.engine.apply(&picks());
            std::fs::set_permissions(&bin_dir, orig_perms).unwrap();
            result
        }
    };
    assert!(matches!(failed, Err(Error::Io { .. })), "{failed:?}");
    assert_eq!(fake.engine.status().unwrap().picks, fewer);
    assert_eq!(package(), of_fewer);
    assert!(matches!(fake.engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Already));
    assert_eq!(package(), of_fewer);
}

#[test]
fn an_item_database_that_is_damaged_and_still_understood_never_gets_in_the_package() {
    use crate::catalog::{Catalog, English};
    let materials = crate::trees::tests::trees_of(trees::kind("autumn").unwrap());
    let files: Vec<&str> = FILES.into_iter().chain(materials.iter().map(String::as_str)).collect();
    let fake = fake_install(&files);
    let (engine, dota) = (&fake.engine, &fake.engine.dota);
    let mut packed = vec![PackFile { path: ITEMS_GAME, data: SAMPLE.as_bytes() }];
    packed.extend(files.iter().map(|&path| PackFile { path, data: b"compiled" }));
    vpk::write_package(&dota.game_archive(), &packed).unwrap();
    let data_file = dota.game_archive().with_file_name("pak01_000.vpk");
    let whole = std::fs::read(&data_file).unwrap();
    let load = |archive: &Archive| Catalog::load_cached(dota, archive, "english", &English, &engine.data_dir);
    load(&Archive::open(&dota.game_archive()).unwrap()).unwrap();

    let (wanted, autumn) = (picks(), Pick::world("trees", "autumn"));
    let fewer = &wanted[..2];
    engine.apply(fewer).unwrap();
    let in_the_game = || {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dota.mod_dir()).unwrap().map(|file| file.unwrap().path()).collect();
        paths.sort();
        paths.extend([engine.state_file(), dota.gameinfo_branch(), dota.signatures()]);
        paths.into_iter().map(|path| (std::fs::read(&path).unwrap(), path)).collect::<Vec<_>>()
    };
    let before = in_the_game();

    let snow = &SAMPLE[SAMPLE.find("\t\t\"556\"\r\n\t\t{").unwrap()..];
    let snow = &snow[..snow.find("\r\n\t\t}").unwrap() + "\r\n\t\t}".len()];
    let at = whole.windows(snow.len()).position(|part| part == snow.as_bytes()).unwrap();
    let mut damaged = whole.clone();
    damaged[at..at + snow.len()].fill(0);
    std::fs::write(&data_file, damaged).unwrap();
    let archive = Archive::open(&dota.game_archive()).unwrap();
    let read = archive.read(ITEMS_GAME).unwrap().unwrap();
    let game = ItemsGame::parse(&read).unwrap();
    assert!(game.item("556").is_none() && wanted.iter().all(|pick| game.item(&pick.item).is_some()), "understood, with every item that is picked");
    assert!(load(&archive).is_ok(), "the catalog is the cached one");

    let refused = |picks: &[Pick], archive: Option<&Archive>| {
        let options = ApplyOptions { archive, ..ApplyOptions::default() };
        for done in [engine.make_ready_with(picks, &options).map(|_| ()), engine.apply_with(picks, &options).map(|_| ())] {
            assert!(matches!(&done, Err(Error::Format { what, .. }) if what == ITEMS_GAME), "{done:?}");
        }
        assert!(!work_folder(&fake).exists());
    };
    for archive in [None, Some(&archive)] {
        refused(&wanted, archive);
        assert_eq!(in_the_game(), before, "the package before it is as it was");
    }
    assert!(matches!(engine.make_ready(fewer, &EffectsFor::Every).unwrap(), Ready::Already));

    assert!(matches!(engine.make_ready(std::slice::from_ref(&autumn), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(!Archive::open(&dota.mod_package()).unwrap().contains(ITEMS_GAME));

    engine.restore().unwrap();
    refused(&wanted, None);
    assert!(state(&fake) == ModState::Off && !dota.mod_dir().exists());

    std::fs::write(&data_file, &whole).unwrap();
    assert!(matches!(engine.make_ready(&wanted, &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    let inside = Archive::open(&dota.mod_package()).unwrap().read(ITEMS_GAME).unwrap().unwrap();
    assert!(ItemsGame::parse(&inside).unwrap().item("556").is_some());
}

#[test]
fn picks_never_saved_are_the_ones_in_the_game() {
    let fake = fake_install(&FILES);
    assert!(fake.engine.loadout().unwrap().is_empty(), "nothing saved, nothing in the game");

    fake.engine.apply(&picks()).unwrap();
    assert!(same_picks(fake.engine.loadout().unwrap().picks(), &picks()));

    let saved = Loadout::from_picks([Pick::world("courier", "10003")]);
    saved.save(&fake.engine.loadout_file()).unwrap();
    assert_eq!(fake.engine.loadout().unwrap(), saved);
    Loadout::default().save(&fake.engine.loadout_file()).unwrap();
    assert!(fake.engine.loadout().unwrap().is_empty());

    saved.save(&fake.engine.loadout_file()).unwrap();
    fake.engine.restore().unwrap();
    assert_eq!(fake.engine.loadout().unwrap(), saved);
    std::fs::remove_file(fake.engine.loadout_file()).unwrap();
    assert!(fake.engine.loadout().unwrap().is_empty());
}

#[test]
fn a_package_made_by_older_rules_is_written_again() {
    let fake = fake_install(&FILES);
    fake.engine.apply(&picks()).unwrap();
    assert!(fake.engine.status().unwrap().package_is_current);

    let state_file = fake.engine.data_dir.join("state.json");
    let current = read(state_file.clone());
    let older = current.replace(&format!("\"rewrite_rules\": {REWRITE_RULES}"), "\"rewrite_rules\": 1");
    assert_ne!(older, current);
    std::fs::write(&state_file, older).unwrap();

    assert!(!fake.engine.status().unwrap().package_is_current);
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Already));
}

#[test]
fn applying_no_picks_still_gives_a_loadable_vanilla_package() {
    let fake = fake_install(&FILES);
    let applied = fake.engine.apply(&[]).unwrap();
    assert!(applied.changes.is_empty());
    let inside = Archive::open(&fake.engine.dota.mod_package()).unwrap().read(ITEMS_GAME).unwrap().unwrap();
    assert_eq!(inside, SAMPLE.as_bytes());
    assert_eq!(state(&fake), ModState::On);
}

#[test]
fn nothing_is_written_while_steam_is_updating_dota() {
    let fake = fake_install_in("steamapps/common", SAMPLE, &FILES.map(|path| (path, b"compiled".as_slice())));
    let engine = &fake.engine;
    let manifest = engine.dota.app_manifest().unwrap();
    std::fs::write(&manifest, "\"AppState\"\n{\n\t\"StateFlags\"\t\"1026\"\n}\n").unwrap();

    assert!(matches!(engine.apply(&picks()), Err(Error::SteamBusy)));
    assert!(matches!(engine.restore(), Err(Error::SteamBusy)));
    assert!(!engine.dota.mod_dir().exists());

    std::fs::write(&manifest, b"\"AppState\" { \"StateFlags\" \"4\"").unwrap();
    assert!(matches!(engine.apply(&picks()), Err(Error::SteamBusy)));
    assert!(matches!(engine.restore(), Err(Error::SteamBusy)));

    std::fs::write(&manifest, "\"AppState\"\n{\n\t\"StateFlags\"\t\"4\"\n}\n").unwrap();
    engine.apply(&picks()).unwrap();
    assert_eq!(engine.status().unwrap().state, ModState::On);
    engine.restore().unwrap();
    assert_eq!(engine.status().unwrap().state, ModState::Off);
}

#[test]
fn duplicate_own_files_keep_the_latest_and_never_collide_with_items_game() {
    let mut files = vec![
        (ITEMS_GAME.to_string(), b"wrong".to_vec()),
        ("Particles\\A\\One.vpcf_c".to_string(), b"older".to_vec()),
        ("particles/a/one.vpcf_c".to_string(), b"newer".to_vec()),
        ("models/b.vmdl_c".to_string(), b"only".to_vec()),
    ];
    dedup_own_files(&mut files);
    assert_eq!(files, vec![("particles/a/one.vpcf_c".to_string(), b"newer".to_vec()), ("models/b.vmdl_c".to_string(), b"only".to_vec())]);
}

#[test]
fn restore_recovers_from_verified_backup_when_markers_or_signatures_are_damaged() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    fake.engine.apply(&picks()).unwrap();

    let damaged = read(dota.gameinfo_branch()).replace(gameinfo::END_MARK, "");
    std::fs::write(dota.gameinfo_branch(), damaged).unwrap();
    let restored = fake.engine.restore().unwrap();
    assert!(restored.gameinfo_restored && restored.signatures_restored && restored.package_removed);
    assert!(restored.notes.is_empty());
    assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert_eq!(state(&fake), ModState::Off);

    fake.engine.apply(&picks()).unwrap();
    std::fs::write(dota.signatures(), "corrupt garbage").unwrap();
    let restored = fake.engine.restore().unwrap();
    assert!(restored.gameinfo_restored && restored.signatures_restored && restored.package_removed);
    assert_eq!(read(dota.gameinfo_branch()), BRANCH_TEXT);
    assert_eq!(read(dota.signatures()), fake.signatures);
    assert_eq!(state(&fake), ModState::Off);

    fake.engine.apply(&picks()).unwrap();
    let backup_branch = fake.engine.data_dir.join("backup").join("6973").join(BRANCH_FILE);
    std::fs::write(&backup_branch, "tampered backup").unwrap();
    let damaged = read(dota.gameinfo_branch()).replace(gameinfo::END_MARK, "");
    std::fs::write(dota.gameinfo_branch(), damaged).unwrap();
    assert!(fake.engine.restore().is_err(), "never restores a backup that fails Valve's hash");
}

#[test]
fn shop_builds_work_alone_and_alongside_cosmetics_and_clean_up_on_restore() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let shop = ShopBuilds {
        tag: "v1:100:7.42:3:9".to_string(),
        files: vec![("itembuilds/default_axe.txt".to_string(), b"\"itembuilds\"\n{\n}\n".to_vec())],
    };

    assert!(matches!(fake.engine.make_ready_with(&[], &with_shop(&shop)).unwrap(), Ready::Applied(_)));
    assert_eq!(state(&fake), ModState::On);
    assert!(dota.mod_itembuilds_dir().join("default_axe.txt").is_file());
    let package = Archive::open(&dota.mod_package()).unwrap();
    assert!(package.contains("itembuilds/default_axe.txt"));
    assert!(!package.contains(ITEMS_GAME), "no cosmetic picks means items_game.txt is untouched");
    assert!(matches!(fake.engine.make_ready_with(&[], &with_shop(&shop)).unwrap(), Ready::Already));

    let check = fake.engine.check_setup(&Loadout::default());
    assert_eq!(check.package, PackageCheck::Verified);
    assert_eq!(check.installed_guides, Some(true));
    assert_eq!(check.installed_matches, Some(true));
    assert_eq!(fake.engine.check_setup(&Loadout::from_picks(picks())).installed_matches, Some(false));
    let guide = dota.mod_itembuilds_dir().join("default_axe.txt");
    std::fs::write(&guide, b"changed").unwrap();
    assert_eq!(fake.engine.check_setup(&Loadout::default()).package, PackageCheck::Repair);
    assert_eq!(std::fs::read(&guide).unwrap(), b"changed");
    std::fs::remove_file(guide).unwrap();
    assert!(matches!(fake.engine.make_ready_with(&[], &with_shop(&shop)).unwrap(), Ready::Applied(_)));

    assert!(matches!(fake.engine.make_ready_with(&picks(), &with_shop(&shop)).unwrap(), Ready::Applied(_)));
    let package = Archive::open(&dota.mod_package()).unwrap();
    assert!(package.contains(ITEMS_GAME));
    assert!(package.contains("itembuilds/default_axe.txt"));
    assert!(dota.mod_itembuilds_dir().join("default_axe.txt").is_file());

    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(!dota.mod_itembuilds_dir().exists());
    assert_eq!(fake.engine.status().unwrap().shop_builds_tag, "");

    assert!(matches!(fake.engine.make_ready_with(&[], &with_shop(&shop)).unwrap(), Ready::Applied(_)));
    fake.engine.restore().unwrap();
    assert_eq!(state(&fake), ModState::Off);
    assert!(!dota.mod_dir().exists());
}

const GUIDE: &[u8] = b"\"itembuilds\"\n{\n}\n";

fn fake_with_guides() -> Fake {
    let fake = fake_install(&FILES);
    let shop = ShopBuilds { tag: "v1:100".to_string(), files: vec![("itembuilds/default_axe.txt".to_string(), GUIDE.to_vec())] };
    fake.engine.make_ready_with(&picks(), &ApplyOptions { shop_builds: Some(&shop), ..ApplyOptions::default() }).unwrap();
    fake
}

fn keeping_guides(engine: &Engine, picks: &[Pick], play: bool) -> Result<(bool, Guides)> {
    if play {
        engine.make_ready_keeping_guides(picks, ApplyOptions::default()).map(|(ready, guides)| (!matches!(ready, Ready::Already), guides))
    } else {
        engine.apply_keeping_guides(picks, ApplyOptions::default()).map(|(_, guides)| (true, guides))
    }
}

fn guide(engine: &Engine) -> [Option<Vec<u8>>; 2] {
    let packed = Archive::open(&engine.dota.mod_package()).unwrap().read("itembuilds/default_axe.txt").unwrap();
    [std::fs::read(engine.dota.mod_itembuilds_dir().join("default_axe.txt")).ok(), packed]
}

#[test]
fn a_caller_without_shop_builds_can_leave_those_in_the_game_there() {
    let whole = [Some(GUIDE.to_vec()), Some(GUIDE.to_vec())];
    for play in [true, false] {
        let fake = fake_with_guides();
        let engine = &fake.engine;
        assert_eq!(keeping_guides(engine, &picks(), play).unwrap(), (!play, Guides::Kept));
        for picks in [&picks()[..1], &[]] {
            assert_eq!(keeping_guides(engine, picks, play).unwrap(), (true, Guides::Kept));
            assert_eq!(guide(engine), whole);
            let status = engine.status().unwrap();
            assert_eq!((status.state, status.shop_builds_tag.as_str()), (ModState::On, "v1:100"));
            assert_eq!(status.picks, picks);
        }
        let loose = engine.dota.mod_itembuilds_dir().join("default_axe.txt");
        std::fs::write(&loose, "something else").unwrap();
        assert_eq!(keeping_guides(engine, &picks(), play).unwrap(), (true, Guides::Kept));
        assert_eq!(guide(engine), whole);
        engine.make_ready_with(&picks(), &ApplyOptions::default()).unwrap();
        assert_eq!(guide(engine), [None, None]);
        assert_eq!(keeping_guides(engine, &picks(), play).unwrap().1, Guides::NoneThere);
    }
}

fn older_rules(engine: &Engine) {
    engine.save(&Saved { rewrite_rules: 29, ..engine.load() }).unwrap();
}

#[test]
fn guides_an_older_version_put_in_stay_while_its_package_is_written_again() {
    for play in [true, false] {
        for picks in [picks(), Vec::new()] {
            let fake = fake_with_guides();
            let engine = &fake.engine;
            engine.make_ready_keeping_guides(&picks, ApplyOptions::default()).unwrap();
            older_rules(engine);
            let generation = engine.load().generation;
            assert!(!engine.status().unwrap().package_is_current, "new rules make the package an old one");

            assert_eq!(keeping_guides(engine, &picks, play).unwrap(), (true, Guides::Kept));
            assert_eq!(guide(engine), [Some(GUIDE.to_vec()), Some(GUIDE.to_vec())]);
            let saved = engine.load();
            assert_eq!((saved.shop_builds_tag.as_str(), saved.rewrite_rules), ("v1:100", REWRITE_RULES));
            assert_ne!(saved.generation, generation, "the package is written again");
            assert!(engine.status().unwrap().package_is_current);
            assert_eq!(keeping_guides(engine, &picks, true).unwrap(), (false, Guides::Kept), "once");
        }
    }
    let fake = fake_with_guides();
    older_rules(&fake.engine);
    let shop = ShopBuilds { tag: "v1:100".to_string(), files: vec![("itembuilds/default_axe.txt".to_string(), GUIDE.to_vec())] };
    let options = ApplyOptions { shop_builds: Some(&shop), ..ApplyOptions::default() };
    assert!(matches!(fake.engine.make_ready_with(&picks(), &options).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready_with(&picks(), &options).unwrap(), Ready::Already));
}

#[test]
fn guides_as_they_are_made_now_are_of_the_kind_that_is_kept() {
    let file = br#"{ "format": 2, "made": 1700000000, "source": "STRATZ", "patch": "7.42", "sampled": 500,
        "items": ["item_tango"], "skills": [], "heroes": { "npc_dota_hero_axe": [
            { "role": 0, "pair": 1, "matches": 1000, "start": [[0, 1, 900, 450]], "items": [], "talents": [] }] } }"#;
    let builds = crate::builds::Builds::parse(file).unwrap();
    let texts = crate::builds::GameTexts::from_files(crate::names::Names::default(), &[], b"", b"");
    let made = crate::shop_builds::generate(&builds, &texts, crate::draft::Rank::Archon, None);
    assert!(!made.files.is_empty() && made.tag.starts_with(install::GUIDES_FORMAT), "{:?}", made.tag);
}

#[test]
fn an_archive_that_cannot_be_looked_at_stops_the_write() {
    for play in [true, false] {
        for picks in [&picks()[..1], &[]] {
            let fake = fake_with_guides();
            let engine = &fake.engine;
            let archive = engine.dota.game_archive();
            let away = archive.with_extension("away");
            let files = [engine.state_file(), engine.dota.mod_package(), engine.dota.signatures(), engine.dota.gameinfo_branch()];
            let before = files.each_ref().map(|file| std::fs::read(file).unwrap());
            std::fs::rename(&archive, &away).unwrap();
            let done = keeping_guides(engine, picks, play);
            assert!(matches!(done, Err(Error::Io { action: "inspect", .. })), "{done:?}");
            assert_eq!(files.each_ref().map(|file| std::fs::read(file).unwrap()), before, "something was written");
            assert_eq!(guide(engine), [Some(GUIDE.to_vec()), Some(GUIDE.to_vec())]);
            assert!(!engine.status().unwrap().package_is_current, "for the rest, it is an old package");
            std::fs::rename(&away, &archive).unwrap();
            assert_eq!(keeping_guides(engine, picks, play).unwrap(), (true, Guides::Kept));
        }
    }
}

#[test]
fn guides_that_are_old_or_damaged_do_not_come_back() {
    type Harm = fn(&Engine);
    const NEXT_BUILD: &str = "ClientVersion=6974\r\nVersionDate=Nov 10 2026\r\n";
    fn touch(engine: &Engine, longer: bool) {
        let archive = std::fs::OpenOptions::new().write(true).open(engine.dota.game_archive()).unwrap();
        let (len, at) = (archive.metadata().unwrap().len(), archive.metadata().unwrap().modified().unwrap());
        if longer {
            archive.set_len(len + 1).unwrap();
        }
        archive.set_modified(if longer { at } else { at + std::time::Duration::from_secs(60) }).unwrap();
    }
    fn tagged(engine: &Engine, tag: &str) {
        engine.save(&Saved { shop_builds_tag: tag.to_string(), ..engine.load() }).unwrap();
    }
    let cases: [(&str, Harm); 13] = [
        ("another build", |engine| std::fs::write(engine.dota.steam_inf(), NEXT_BUILD).unwrap()),
        ("another build and older rules", |engine| {
            older_rules(engine);
            std::fs::write(engine.dota.steam_inf(), NEXT_BUILD).unwrap();
        }),
        ("an archive of another time", |engine| touch(engine, false)),
        ("an archive of another size", |engine| touch(engine, true)),
        ("an archive of another time and older rules", |engine| {
            older_rules(engine);
            touch(engine, false);
        }),
        ("guides of a newer kind", |engine| tagged(engine, "v2:100")),
        ("guides of a kind that only starts alike", |engine| tagged(engine, "v10:100")),
        ("guides of no known kind", |engine| tagged(engine, "100")),
        ("a package without an id", |engine| engine.save(&Saved { package_id: String::new(), ..engine.load() }).unwrap()),
        ("a damaged state.json", |engine| std::fs::write(engine.state_file(), "{").unwrap()),
        ("a guide damaged in the package", |engine| {
            let chunk = engine.dota.mod_dir().join("pak01_000.vpk");
            let bytes = std::fs::read(&chunk).unwrap();
            let at = bytes.windows(GUIDE.len()).position(|part| part == GUIDE).unwrap();
            let changed = [&bytes[..at], b"X", &bytes[at + 1..]].concat();
            std::fs::write(&chunk, changed).unwrap();
        }),
        ("a package that is not the one written", |engine| {
            let other = [PackFile { path: "itembuilds/default_axe.txt", data: b"stale" }];
            vpk::write_package(&engine.dota.mod_package(), &other).unwrap();
        }),
        ("a package without its data", |engine| std::fs::remove_file(engine.dota.mod_dir().join("pak01_000.vpk")).unwrap()),
    ];
    for (case, harm) in cases {
        for play in [true, false] {
            let fake = fake_with_guides();
            harm(&fake.engine);
            assert_eq!(keeping_guides(&fake.engine, &picks(), play).unwrap(), (true, Guides::TakenOut), "{case}");
            assert_eq!(guide(&fake.engine), [None, None], "{case}");
            assert_eq!(fake.engine.status().unwrap().shop_builds_tag, "", "{case}");
            assert_eq!(keeping_guides(&fake.engine, &picks(), play).unwrap().1, Guides::NoneThere, "{case}: said once");
        }
    }
}

#[test]
fn damage_elsewhere_in_the_package_does_not_cost_the_guides() {
    let fake = fake_with_guides();
    let chunk = fake.engine.dota.mod_dir().join("pak01_000.vpk");
    let whole = std::fs::read(&chunk).unwrap();
    let at = whole.windows(12).position(|part| part == b"\"items_game\"").unwrap();
    let mut bytes = whole.clone();
    bytes[at] ^= 1;
    std::fs::write(&chunk, bytes).unwrap();
    assert_eq!(keeping_guides(&fake.engine, &picks(), true).unwrap(), (true, Guides::Kept));
    assert_eq!(std::fs::read(&chunk).unwrap(), whole);
}

#[test]
fn guides_are_read_after_an_interrupted_write_is_put_right_and_behind_its_lock() {
    let fake = fake_with_guides();
    let live = fake.engine.dota.mod_dir();
    let work = work_folder(&fake);
    std::fs::create_dir(&work).unwrap();
    std::fs::write(work.join("generation"), "uncommitted").unwrap();
    std::fs::rename(&live, work.join("previous")).unwrap();
    let newer = [PackFile { path: "itembuilds/default_axe.txt", data: b"newer" }];
    std::fs::create_dir(&live).unwrap();
    vpk::write_package(&live.join("pak01_dir.vpk"), &newer).unwrap();
    assert_eq!(keeping_guides(&fake.engine, &picks(), true).unwrap(), (false, Guides::Kept));
    assert_eq!(guide(&fake.engine), [Some(GUIDE.to_vec()), Some(GUIDE.to_vec())]);

    let writer = fake.engine.begin_write().unwrap();
    for play in [true, false] {
        assert!(matches!(keeping_guides(&fake.engine, &[], play), Err(Error::Refused(_))));
    }
    drop(writer);
    assert_eq!(keeping_guides(&fake.engine, &picks(), true).unwrap(), (false, Guides::Kept));
}

#[cfg(windows)]
#[test]
fn guides_that_cannot_be_read_right_now_stop_the_write() {
    use std::os::windows::fs::OpenOptionsExt;
    for held in ["state.json", "pak01_dir.vpk", "pak01_000.vpk"] {
        for play in [true, false] {
            for picks in [&picks()[..1], &[]] {
                let fake = fake_with_guides();
                let engine = &fake.engine;
                let path = if held == "state.json" { engine.state_file() } else { engine.dota.mod_dir().join(held) };
                let files = [engine.state_file(), engine.dota.mod_package(), engine.dota.signatures(), engine.dota.gameinfo_branch()];
                let before = files.each_ref().map(|file| std::fs::read(file).unwrap());
                let nobody_else = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
                let done = keeping_guides(engine, picks, play);
                drop(nobody_else);
                assert!(matches!(done, Err(Error::Io { .. })), "{held}: {done:?}");
                assert_eq!(files.each_ref().map(|file| std::fs::read(file).unwrap()), before, "{held}: something was written");
                assert_eq!(guide(engine), [Some(GUIDE.to_vec()), Some(GUIDE.to_vec())], "{held}");
                assert_eq!(keeping_guides(engine, picks, play).unwrap(), (true, Guides::Kept), "{held}");
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn loose_shop_builds_and_forget_applied_wait_out_briefly_held_files() {
    use crate::fsutil::tests::hold;
    use std::time::Duration;

    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;
    let shop_v1 = ShopBuilds {
        tag: "v1:100".to_string(),
        files: vec![("itembuilds/default_axe.txt".to_string(), b"\"itembuilds\" { \"v\" \"1\" }\n".to_vec())],
    };
    let shop_v2 = ShopBuilds {
        tag: "v1:200".to_string(),
        files: vec![("itembuilds/default_axe.txt".to_string(), b"\"itembuilds\" { \"v\" \"2\" }\n".to_vec())],
    };

    fake.engine.apply_with(&[], &with_shop(&shop_v1)).unwrap();
    let loose_file = dota.mod_itembuilds_dir().join("default_axe.txt");
    assert!(loose_file.is_file());

    let held_build = hold(&loose_file, Duration::from_millis(350));
    fake.engine.apply_with(&[], &with_shop(&shop_v2)).unwrap();
    held_build.join().unwrap();
    assert_eq!(std::fs::read(&loose_file).unwrap(), b"\"itembuilds\" { \"v\" \"2\" }\n");

    let held_state = hold(&fake.engine.state_file(), Duration::from_millis(350));
    fake.engine.restore().unwrap();
    held_state.join().unwrap();
    assert!(!fake.engine.state_file().exists());
    assert_eq!(state(&fake), ModState::Off);
}

#[test]
fn dead_stripped_refit_stand_ins_are_not_packed_after_placement() {
    let refit = concat!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"model\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"models/items/axe/tpl_lvl1/shoulder.vmdl\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/tpl_lvl1/shoulder_refit.vmdl\"\r\n\t\t\t\t}\r\n",
    );
    let items_game = sample_with(refit);
    let mut files: Vec<(&str, &[u8])> = FILES[..3].iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push(("particles/_2econ/items/axe/vanguard/weapon.vpcf_c", b"the active effect"));
    files.push(("models/items/axe/tpl_lvl2/shoulder.vmdl_c", b"dead refit asset"));
    files.push(("models/items/axe/tpl_lvl2/shoulder_refit.vmdl_c", b"dead refit modifier"));
    let fake = fake_install_of(&items_game, &files);
    let applied = fake.engine.apply(&picks()).unwrap();
    assert!(applied.missing_files.is_empty(), "{:?}", applied.missing_files);

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    assert!(package.contains("particles/econ/items/axe/vanguard/weapon.vpcf_c"), "active effect stand-in is packed");
    assert!(!package.contains("models/items/axe/tpl_lvl1/shoulder.vmdl_c"), "dead stripped refit asset must not be packed");
    assert!(!package.contains("models/items/axe/tpl_lvl1/shoulder_refit.vmdl_c"), "dead stripped refit modifier must not be packed");
    assert!(package.contains("particles/dme_preload/axe.vpcf_c"));
    assert_eq!(package.len(), 5);
}

#[test]
fn apply_redirects_cross_player_reverse_referenced_stock_models_in_archive() {
    use crate::bodies::tests::fake_vmdl;
    use crate::kv3::{self, Value};

    let axe_body = "models/heroes/axe/axe.vmdl";
    let axe_bare = "models/items/axe/bare/axe_bare.vmdl";
    let stock_other = "models/items/axe/other_set/other_axe.vmdl_c";

    let mut template = vec![5, b'3', b'V', b'K'];
    template.resize(20 + 25 * 4, 0);
    let vanilla_body = fake_vmdl(&[], &template);
    let picked_body = fake_vmdl(&[], &template);
    let other_data = kv3::write(
        &Value::Object(vec![("m_refAnimIncludeModels".to_string(), Value::Array(vec![Value::String(Some(axe_body.to_string()))]))]),
        &template,
    )
    .unwrap();
    let stock_other_bytes = fake_vmdl(&[axe_body], &other_data);

    let body_swap = format!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{{\r\n\t\t\t\t\t\"type\"\t\t\"entity_model\"\r\n\t\t\t\t\t\"asset\"\t\t\"{AXE}\"\r\n\t\t\t\t\t\"modifier\"\t\t\"{axe_bare}\"\r\n\t\t\t\t}}\r\n"
    );
    let items_game = sample_with(&body_swap);
    let hero_txt = format!(
        "\"DOTAHeroes\"\n{{\n\t\"{AXE}\"\n\t{{\n\t\t\"Model\"\t\t\"{axe_body}\"\n\t\t\"ItemSlots\"\n\t\t{{\n\t\t\t\"0\" {{ \"SlotName\" \"weapon\" }}\n\t\t}}\n\t}}\n}}\n"
    );

    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push(("scripts/npc/heroes/npc_dota_hero_axe.txt", hero_txt.as_bytes()));
    files.push(("models/heroes/axe/axe.vmdl_c", &vanilla_body));
    files.push(("models/items/axe/bare/axe_bare.vmdl_c", &picked_body));
    files.push((stock_other, &stock_other_bytes));

    let fake = fake_install_of(&items_game, &files);
    fake.engine.apply(&[Pick::hero(AXE, "weapon", "9040")]).unwrap();

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let alias = bodies::alias_path(axe_body).unwrap();
    assert_eq!(package.read(&format!("{alias}_c")).unwrap().as_deref(), Some(vanilla_body.as_slice()));
    let redirected = package.read(stock_other).unwrap().expect("stock cosmetic referencing overwritten body must be redirected and packed");
    assert_eq!(resource::references(&redirected).unwrap(), vec![alias.clone()]);
    let val = kv3::Compiled::parse(&redirected).unwrap().values().unwrap();
    assert_eq!(val.get("m_refAnimIncludeModels"), Some(&Value::Array(vec![Value::String(Some(alias))])));
}

#[test]
fn apply_recovers_ability_prefixed_hero_sound_swaps_and_refreshes_corrupt_backups() {
    use crate::kv3::Value;
    use crate::kv3::tests::{compiled, object, text};

    let event = |file: &str| object(&[("type", text("dota_src1_3d")), ("vsnd_files", Value::Array(vec![text(file)]))]);
    let axe_sounds = compiled(&object(&[
        ("Ability.CullingBlade", event("sounds/axe/cull.vsnd")),
        ("Ability.CullingBlade.Vanguard", event("sounds/axe/cull_vanguard.vsnd")),
    ]));
    let sound_path = "soundevents/game_sounds_heroes/game_sounds_axe.vsndevts_c";
    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&path| (path, b"compiled".as_slice())).collect();
    files.push((sound_path, &axe_sounds));

    let swap = "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"sound\"\r\n\t\t\t\t\t\"asset\"\t\t\"Ability.CullingBlade\"\r\n\t\t\t\t\t\"modifier\"\t\t\"Ability.CullingBlade.Vanguard\"\r\n\t\t\t\t}\r\n";
    let items_game = sample_with(swap);

    let fake = fake_install_of(&items_game, &files);
    fake.engine.apply(&picks()).unwrap();

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let written = package.read(sound_path).unwrap().expect("Ability.* sound swap must load Axe's sound file");
    let values = crate::kv3::Compiled::parse(&written).unwrap().values().unwrap();
    assert_eq!(values.get("Ability.CullingBlade"), Some(&event("sounds/axe/cull_vanguard.vsnd")));

    let backup_branch = fake.engine.data_dir.join("backup").join("6973").join(BRANCH_FILE);
    std::fs::write(&backup_branch, b"truncated").unwrap();
    fake.engine.apply(&picks()).unwrap();
    assert_eq!(read(backup_branch), BRANCH_TEXT);
}

#[test]
fn apply_reads_eight_or_more_placed_models_in_parallel_and_packs_all_of_them() {
    let mut item_defs = String::new();
    let mut archive_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut picks = Vec::new();
    for i in 0..10usize {
        let def_id = 100 + i;
        let pick_id = 200 + i;
        let slot = format!("slot_{i}");
        let def_model = format!("models/heroes/axe/default_{i}.vmdl");
        let pick_model = format!("models/items/axe/picked_{i}.vmdl");
        item_defs.push_str(&format!(
            "\"{def_id}\" {{ \"name\" \"Def {i}\" \"prefab\" \"default_item\" \"item_slot\" \"{slot}\" \"model_player\" \"{def_model}\" \"used_by_heroes\" {{ \"{AXE}\" \"1\" }} }}\n"
        ));
        item_defs.push_str(&format!(
            "\"{pick_id}\" {{ \"name\" \"Pick {i}\" \"prefab\" \"wearable\" \"item_slot\" \"{slot}\" \"model_player\" \"{pick_model}\" \"used_by_heroes\" {{ \"{AXE}\" \"1\" }} }}\n"
        ));
        archive_files.push((format!("{pick_model}_c"), format!("model-bytes-{i}").into_bytes()));
        picks.push(Pick::hero(AXE, &slot, &pick_id.to_string()));
    }
    let items_game = format!(
        "\"items_game\" {{ \"prefabs\" {{ \"default_item\" {{ \"item_class\" \"dota_item_wearable\" \"baseitem\" \"1\" }} \"wearable\" {{ \"item_class\" \"dota_item_wearable\" }} }} \"items\" {{ {item_defs} }} }}"
    );
    let refs: Vec<(&str, &[u8])> = archive_files.iter().map(|(p, d)| (p.as_str(), d.as_slice())).collect();
    let fake = fake_install_of(&items_game, &refs);
    let applied = fake.engine.apply(&picks).unwrap();
    assert_eq!(applied.changes.len(), 10);

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    for i in 0..10usize {
        let target = format!("models/heroes/axe/default_{i}.vmdl_c");
        assert_eq!(package.read(&target).unwrap().as_deref(), Some(format!("model-bytes-{i}").as_bytes()));
    }
}

#[test]
fn write_loose_shop_builds_uses_clean_error_grammar_and_cleans_staging_on_error() {
    let fake = fake_install(&FILES);
    let mod_dir = fake.engine.dota.mod_dir();
    std::fs::create_dir_all(&mod_dir).unwrap();
    let target = fake.engine.dota.mod_itembuilds_dir();
    let staging = mod_dir.with_file_name("mod_enjoyer.dme-work");
    let shop = ShopBuilds {
        tag: "v1:err".to_string(),
        files: vec![("itembuilds/default_axe.txt".to_string(), b"\"itembuilds\" {}\n".to_vec())],
    };
    #[cfg(windows)]
    {
        let bad_shop = ShopBuilds {
            tag: "v1:err".to_string(),
            files: vec![("itembuilds/default_bad?name.txt".to_string(), b"x".to_vec())],
        };
        let err = fake.engine.apply_with(&[], &with_shop(&bad_shop)).unwrap_err();
        assert!(matches!(err, Error::Io { action: "write", .. }), "expected 'write' grammar, got {err:?}");
        assert!(!staging.exists(), "staging dir must be cleaned up after write error");
    }
    fake.engine.apply_with(&[], &with_shop(&shop)).unwrap();
    assert!(target.join("default_axe.txt").is_file());
    assert!(!staging.exists());
}

#[test]
fn apply_strips_missing_particle_replacement_but_keeps_stand_in_particle() {
    let extras = concat!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"particle\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"particles/vanilla_hit.vpcf\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"particles/econ/items/axe/vanguard/missing_hit.vpcf\"\r\n\t\t\t\t}\r\n",
        "\t\t\t\t\"asset_modifier2\"\r\n\t\t\t\t{\r\n\t\t\t\t\t\"type\"\t\t\"particle\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"particles/vanilla_cast.vpcf\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"particles/econ/items/axe/vanguard/moved_cast.vpcf\"\r\n\t\t\t\t}\r\n",
    );
    let items_text = sample_with(extras);
    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&p| (p, b"compiled".as_slice())).collect();
    files.push(("particles/vanilla_cast.vpcf_c", b"vanilla-cast"));
    files.push(("particles/_2econ/items/axe/vanguard/moved_cast.vpcf_c", b"moved-cast-bytes"));
    let fake = fake_install_of(&items_text, &files);

    let applied = fake.engine.apply(&[Pick::hero(AXE, "weapon", "9040")]).unwrap();
    assert!(applied.missing_files.is_empty(), "missing particle replacement stripped cleanly: {:?}", applied.missing_files);
    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let inside = package.read(ITEMS_GAME).unwrap().unwrap();
    let text = String::from_utf8_lossy(&inside);
    let game = ItemsGame::parse(&inside).unwrap();
    let weapon = game.item("2").unwrap();
    let weapon_text = &text[weapon.block.start()..weapon.block.end()];
    assert!(!weapon_text.contains("missing_hit.vpcf"), "genuinely missing particle replacement is stripped");
    assert!(weapon_text.contains("moved_cast.vpcf"), "stand-in particle replacement is preserved");
    assert_eq!(package.read("particles/econ/items/axe/vanguard/moved_cast.vpcf_c").unwrap().as_deref(), Some(b"moved-cast-bytes".as_slice()));
}

#[test]
fn same_build_pak01_dir_hotfix_invalidates_package_is_current() {
    let fake = fake_install(&FILES);
    let dota = &fake.engine.dota;

    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(fake.engine.status().unwrap().package_is_current);
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Already));

    let mut updated_files = vec![PackFile { path: ITEMS_GAME, data: SAMPLE.as_bytes() }];
    updated_files.extend(FILES.iter().map(|&path| PackFile { path, data: b"compiled".as_slice() }));
    updated_files.push(PackFile { path: "particles/hotfix_extra.vpcf_c", data: b"new-hotfix-data" });
    std::fs::write(dota.game_archive(), vpk::build(&updated_files).unwrap()).unwrap();

    assert!(!fake.engine.status().unwrap().package_is_current, "same-build pak01_dir.vpk size change must invalidate package_is_current");
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(fake.engine.status().unwrap().package_is_current);
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Already));

    let state_file = fake.engine.state_file();
    let mut saved: Saved = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    assert!(saved.pak01_dir_len.is_some() && saved.pak01_dir_mtime.is_some());
    saved.pak01_dir_mtime = saved.pak01_dir_mtime.map(|m| m.saturating_sub(60));
    std::fs::write(&state_file, serde_json::to_vec_pretty(&saved).unwrap()).unwrap();

    assert!(!fake.engine.status().unwrap().package_is_current, "same-build pak01_dir.vpk mtime change must invalidate package_is_current");
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Applied(_)));
    assert!(matches!(fake.engine.make_ready(&picks(), &EffectsFor::Every).unwrap(), Ready::Already));
}

#[test]
fn apply_packs_walk_trail_preload_vpcf_and_bakes_vanilla_and_swapped_hero_bodies() {
    use crate::kv3::{self, Compiled, Value, earlier};
    use crate::resource::tests::build_multi_block_file;

    let compiled_vpcf = |version: u8, root: Value| {
        build_multi_block_file(&[(b"DATA", 4, &earlier::Document::made(version, 1, root).write().unwrap())])
    };
    let compiled_vmdl = |data_val: &Value, mdat_val: &Value| {
        let data = kv3::encode_block_uncompressed([1u8; 16], data_val).unwrap();
        let mdat = kv3::encode_block_uncompressed([2u8; 16], mdat_val).unwrap();
        build_multi_block_file(&[(b"DATA", 1, &data), (b"MDAT", 1, &mdat)])
    };

    let axe_vmdl = compiled_vmdl(
        &Value::Object(vec![
            (
                "m_meshGroups".to_string(),
                Value::Typed(
                    kv3::SHORT_ARRAY,
                    kv3::kind::STRING,
                    vec![
                        Value::String(Some("arm_@0_#&0".to_string())),
                        Value::String(Some("arm_@1_#&1".to_string())),
                    ],
                ),
            ),
            ("m_nDefaultMeshGroupMask".to_string(), Value::Int(kv3::kind::UINT64, 1)),
            (
                "m_materialGroups".to_string(),
                Value::Typed(
                    kv3::SHORT_ARRAY,
                    kv3::OBJECT,
                    vec![
                        Value::Object(vec![
                            ("m_name".to_string(), Value::String(Some("default".to_string()))),
                            (
                                "m_materials".to_string(),
                                Value::TypedMarked(
                                    kv3::SHORT_ARRAY,
                                    kv3::kind::STRING,
                                    1,
                                    vec![Value::String(Some("materials/axe/body_s0.vmat".to_string()))],
                                ),
                            ),
                        ]),
                        Value::Object(vec![
                            ("m_name".to_string(), Value::String(Some("skin1".to_string()))),
                            (
                                "m_materials".to_string(),
                                Value::TypedMarked(
                                    kv3::SHORT_ARRAY,
                                    kv3::kind::STRING,
                                    1,
                                    vec![Value::String(Some("materials/axe/body_s1.vmat".to_string()))],
                                ),
                            ),
                        ]),
                    ],
                ),
            ),
        ]),
        &Value::Object(vec![("m_material".to_string(), Value::String(Some("materials/axe/body_s0.vmat".to_string())))]),
    );
    let tb_root_vpcf = compiled_vpcf(
        4,
        Value::Object(vec![
            ("_class".to_string(), Value::String(Some("CParticleSystemDefinition".to_string()))),
            ("m_bShouldHitboxesFallbackToRenderBounds".to_string(), Value::Bool(false)),
        ]),
    );
    let tb_child_vpcf = compiled_vpcf(
        2,
        Value::Object(vec![
            ("_class".to_string(), Value::String(Some("CParticleSystemDefinition".to_string()))),
            ("m_bShouldHitboxesFallbackToRenderBounds".to_string(), Value::Bool(false)),
        ]),
    );
    let ef_vpcf = compiled_vpcf(
        2,
        Value::Object(vec![("_class".to_string(), Value::String(Some("CParticleSystemDefinition".to_string())))]),
    );
    let hero_txt = "\"DOTAHeroes\"\n{\n\t\"npc_dota_hero_axe\"\n\t{\n\t\t\"Model\"\t\t\"models/heroes/axe/axe.vmdl\"\n\t\t\"ItemSlots\"\n\t\t{\n\t\t\t\"0\" { \"SlotName\" \"weapon\" }\n\t\t\t\"1\" { \"SlotName\" \"head\" }\n\t\t\t\"2\" { \"SlotName\" \"misc\" }\n\t\t}\n\t}\n}\n";

    let bg_and_skin = concat!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n",
        "\t\t\t\t\t\"type\"\t\t\"bodygroup_visibility\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"models/heroes/axe/axe.vmdl\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"arm\"\r\n",
        "\t\t\t\t\t\"style\"\t\t\"0\"\r\n",
        "\t\t\t\t\t\"value\"\t\t\"1\"\r\n\t\t\t\t}\r\n",
        "\t\t\t\t\"asset_modifier2\"\r\n\t\t\t\t{\r\n",
        "\t\t\t\t\t\"type\"\t\t\"model_skin\"\r\n",
        "\t\t\t\t\t\"skin\"\t\t\"1\"\r\n\t\t\t\t}\r\n",
    );
    let attached_section = concat!(
        "\t\"attribute_controlled_attached_particles\"\r\n\t{\r\n",
        "\t\t\"15\"\r\n\t\t{\r\n",
        "\t\t\t\"system\"\t\t\"particles/econ/courier/courier_trail_01/courier_trail_01.vpcf\"\r\n",
        "\t\t}\r\n\t}\r\n",
    );
    let items_text = sample_with(bg_and_skin).replacen("\"prefabs\"", &format!("{attached_section}\t\"prefabs\""), 1);

    let tb = trails::kind("tb_footprints").unwrap();
    let tb_root_path = format!("{}_c", tb.system);
    let tb_alias_path = format!("{}_c", tb.alias_system());
    let tb_child_path = format!("{}_c", tb.feet_children[0]);
    let ef_root_path = "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf_c";
    let ef_child_path = "particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf_c";
    let ef_alias_path = format!("{}_c", trails::hero_fx_alias(15));
    let mut files: Vec<(&str, &[u8])> = FILES.iter().map(|&p| (p, b"compiled".as_slice())).collect();
    files.push(("scripts/npc/heroes/npc_dota_hero_axe.txt", hero_txt.as_bytes()));
    files.push(("models/heroes/axe/axe.vmdl_c", &axe_vmdl));
    files.push((&tb_root_path, &tb_root_vpcf));
    files.push((&tb_child_path, &tb_child_vpcf));
    files.push((ef_root_path, &ef_vpcf));
    files.push((ef_child_path, &ef_vpcf));

    let fake = fake_install_of(&items_text, &files);
    let mut wanted = picks();
    wanted.push(Pick::world(trails::SLOT, "tb_footprints").styled(13));
    wanted.push(Pick::hero(AXE, apply::HERO_EFFECT_SLOT, "15").styled(12));
    let applied = fake.engine.apply_with(&wanted, &ApplyOptions::default()).unwrap();
    assert!(
        applied.missing_files.is_empty(),
        "synthetic preload/trail/hero_fx aliases must not be reported missing: {:?}",
        applied.missing_files
    );
    assert_eq!(applied.changes.len(), 5);

    let package = Archive::open(&fake.engine.dota.mod_package()).unwrap();
    let packed_root = package.read(&tb_alias_path).unwrap().expect("aliased trail root vpcf_c packed");
    let decoded_root = kv3::decode_block(Compiled::parse(&packed_root).unwrap().data()).unwrap();
    assert_eq!(decoded_root.value.get("m_bShouldHitboxesFallbackToRenderBounds"), Some(&Value::Plain(13)));
    let packed_child = package.read(&tb_child_path).unwrap().expect("trail feet child vpcf_c packed");
    let decoded_child = kv3::decode_block(Compiled::parse(&packed_child).unwrap().data()).unwrap();
    assert_eq!(decoded_child.value.get("m_bShouldHitboxesFallbackToRenderBounds"), Some(&Value::Bool(true)));

    let packed_ef = package.read(&ef_alias_path).unwrap().expect("aliased hero_fx root vpcf_c packed");
    let decoded_ef = kv3::decode_block(Compiled::parse(&packed_ef).unwrap().data()).unwrap();
    assert_eq!(decoded_ef.value.get("m_bShouldHitboxesFallbackToRenderBounds"), Some(&Value::Bool(true)));
    assert!(package.contains(ef_child_path), "hero_fx feet child vpcf_c packed");

    let preload_bytes = package.read("particles/dme_preload/axe.vpcf_c").unwrap().expect("preload vpcf_c packed");
    let preload_refs = resource::references(&preload_bytes).unwrap();
    assert_eq!(preload_refs, vec!["models/items/axe/vanguard_misc/vanguard_misc.vmdl".to_string()]);

    let is_baked = |package: &Archive, which: &str| {
        let body = package.read("models/heroes/axe/axe.vmdl_c").unwrap().expect(which);
        let blocks = resource::block_table(&body, which).unwrap();
        let value = |name: &[u8; 4]| kv3::decode_block(blocks.iter().find(|b| &b.name == name).unwrap().bytes(&body, which).unwrap()).unwrap().value;
        assert_eq!(value(b"DATA").get("m_nDefaultMeshGroupMask").and_then(Value::as_u64), Some(2), "{which}");
        assert_eq!(value(b"MDAT").get("m_material"), Some(&Value::String(Some("materials/axe/body_s1.vmat".to_string()))), "{which}");
    };
    is_baked(&package, "the vanilla hero body");

    let swapped_bg_and_skin = concat!(
        "\t\t\t\t\"asset_modifier1\"\r\n\t\t\t\t{\r\n",
        "\t\t\t\t\t\"type\"\t\t\"entity_model\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"npc_dota_hero_axe\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"models/items/axe/bare/axe_bare.vmdl\"\r\n\t\t\t\t}\r\n",
        "\t\t\t\t\"asset_modifier2\"\r\n\t\t\t\t{\r\n",
        "\t\t\t\t\t\"type\"\t\t\"bodygroup_visibility\"\r\n",
        "\t\t\t\t\t\"asset\"\t\t\"models/items/axe/bare/axe_bare.vmdl\"\r\n",
        "\t\t\t\t\t\"modifier\"\t\t\"arm\"\r\n",
        "\t\t\t\t\t\"value\"\t\t\"1\"\r\n\t\t\t\t}\r\n",
        "\t\t\t\t\"asset_modifier3\"\r\n\t\t\t\t{\r\n",
        "\t\t\t\t\t\"type\"\t\t\"model_skin\"\r\n",
        "\t\t\t\t\t\"skin\"\t\t\"1\"\r\n\t\t\t\t}\r\n",
    );
    let swapped_items = sample_with(swapped_bg_and_skin);
    let mut swapped_files = files;
    swapped_files.push(("models/items/axe/bare/axe_bare.vmdl_c", &axe_vmdl));
    let fake_swapped = fake_install_of(&swapped_items, &swapped_files);
    fake_swapped.engine.apply(&[Pick::hero(AXE, "weapon", "9040")]).unwrap();
    let pkg_swapped = Archive::open(&fake_swapped.engine.dota.mod_package()).unwrap();
    is_baked(&pkg_swapped, "the swapped hero body");
}

#[test]
fn setup_checks_are_independent_and_do_not_repair_the_package() {
    let fake = fake_install(&FILES);
    let engine = &fake.engine;
    let selection = Loadout::from_picks(picks());
    let initial = engine.check_setup(&selection);
    assert_eq!(initial.package, PackageCheck::Off);
    assert!(initial.archive_ok && !initial.picks_ok);
    selection.save(&engine.loadout_file()).unwrap();
    engine.apply(&picks()).unwrap();
    assert_eq!(engine.check_setup(&selection).package, PackageCheck::Verified);
    let chunk = engine.dota.mod_dir().join("pak01_000.vpk");
    let mut bytes = std::fs::read(&chunk).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&chunk, &bytes).unwrap();
    let bad = engine.check_setup(&selection);
    assert_eq!(bad.package, PackageCheck::Repair);
    assert!(bad.archive_ok && bad.picks_ok);
    assert_eq!(std::fs::read(chunk).unwrap(), bytes);
    std::fs::write(engine.loadout_file(), b"{").unwrap();
    assert!(!engine.check_setup(&selection).picks_ok);
    std::fs::write(engine.dota.game_archive(), b"bad directory").unwrap();
    assert!(!engine.check_setup(&selection).archive_ok);
}
