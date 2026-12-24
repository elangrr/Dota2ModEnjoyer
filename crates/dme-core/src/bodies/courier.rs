use std::borrow::Cow;

use super::vmdl::{build_rerl_block, replace_blocks_by_index};
use super::{DONKEY_DIRE, DONKEY_FLY_DIRE, DONKEY_FLY_RADIANT, DONKEY_RADIANT};
use crate::apply::{self, Placed};
use crate::error::{Error, Result};
use crate::kv::{Block, Pair};
use crate::kv3::{self, Compiled, Value, kind};
use crate::resource;
use crate::trails::HERO_FX_ALIAS_PREFIX;

const WHAT: &str = "a courier's model";
const MODEL_TEXT_HEADER: &str = "<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:vmdlkeys4:version{9f5c1002-f19f-470c-bd42-c3c26c063d33} -->";

const STATES: [(&str, bool, bool); 4] = [
    (DONKEY_RADIANT, false, false),
    (DONKEY_DIRE, false, true),
    (DONKEY_FLY_RADIANT, true, false),
    (DONKEY_FLY_DIRE, true, true),
];

type Read<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>>;

#[derive(Debug)]
pub(crate) struct Kept {
    pub item: Vec<u8>,
    pub models: Vec<(String, Vec<u8>)>,
    pub particles: Vec<(String, Vec<u8>)>,
}

struct Effect {
    pair: usize,
    states: [bool; 4],
    made: usize,
}

pub(crate) fn keep_on_models(item: &[u8], placed: &[Placed], read: Read<'_>) -> Result<Option<Kept>> {
    let Some(vis_pair) = Block::document(item).pairs().find(|pair| pair.key.eq_ignore_ascii_case(b"visuals")) else { return Ok(None) };
    let Some(visuals) = vis_pair.value.as_block() else { return Ok(None) };
    let pairs: Vec<Pair<'_>> = visuals.pairs().collect();

    let mut effects = Vec::new();
    let mut particles: Vec<(String, Vec<u8>)> = Vec::new();
    let mut made: Vec<(String, Named)> = Vec::new();
    for (index, pair) in pairs.iter().enumerate() {
        let Some(block) = pair.value.as_block() else { continue };
        let Some((system, states)) = effect_in(block) else { continue };
        let known = made.iter().position(|(known, _)| *known == system);
        if known.is_none() {
            let Some(file) = read(&system)? else { continue };
            let Ok((file, config)) = held_by_its_model(&file, &points_of(&pairs, &system)) else { continue };
            let path = format!("{HERO_FX_ALIAS_PREFIX}courier_{}.vpcf", made.len());
            particles.push((format!("{path}_c"), file));
            made.push((system, Named { path, config }));
        }
        effects.push(Effect { pair: index, states, made: known.unwrap_or(made.len() - 1) });
    }

    let skin = visuals.str("skin").and_then(apply::as_text).and_then(|skin| skin.trim().parse::<u32>().ok()).filter(|&skin| skin > 0);
    if effects.is_empty() && skin.is_none() {
        return Ok(None);
    }

    let mut models = Vec::new();
    for (state, (at, _, _)) in STATES.iter().enumerate() {
        let picked = placed.iter().find(|placed| resource::normal_cow(&placed.at).as_ref() == *at);
        let mut named: Vec<&Named> = Vec::new();
        for effect in effects.iter().filter(|effect| effect.states[state]) {
            let one = &made[effect.made].1;
            if !named.iter().any(|known| known.path == one.path) {
                named.push(one);
            }
        }
        if named.is_empty() && skin.is_none() {
            continue;
        }
        let Some(mut model) = read(picked.map_or(*at, |placed| &placed.model))? else { return Ok(None) };
        if let Ok(Some(skinned)) = super::patch_vmdl_data(&model, &[], skin) {
            model = skinned;
        }
        if !named.is_empty() {
            let Ok(with_effects) = with_particles(&model, &named) else { return Ok(None) };
            model = with_effects;
        }
        models.push((format!("{at}_c"), model));
    }

    if models.is_empty() {
        return Ok(None);
    }

    let moved = |index: usize, pair: &Pair<'_>| {
        effects.iter().any(|effect| effect.pair == index)
            || pair.value.as_block().and_then(point_in).is_some_and(|(system, _, _)| made.iter().any(|(known, _)| *known == system))
    };
    let kept: Vec<Cow<'_, [u8]>> = pairs
        .iter()
        .enumerate()
        .filter(|(index, pair)| !moved(*index, pair))
        .map(|(_, pair)| Cow::Borrowed(&item[pair.start..pair.end]))
        .collect();
    let updated = apply::rewrite_pair(item, &vis_pair, visuals, &kept);
    let item = apply::splice(item, vec![(vis_pair.start..vis_pair.end, updated)])?;
    Ok(Some(Kept { item, models, particles }))
}

struct Named {
    path: String,
    config: String,
}

fn effect_in(block: Block<'_>) -> Option<(String, [bool; 4])> {
    let is_kind = block.str("type")?.eq_ignore_ascii_case(b"particle_create");
    let set = |key: &str| block.str(key).is_some_and(|value| !matches!(value.trim_ascii(), b"" | b"0"));
    if !is_kind || set("style") || set("spawn_in_loadout_only") {
        return None;
    }
    let system = block.str("modifier").and_then(apply::as_text).map(resource::normal).filter(|system| system.ends_with(".vpcf"))?;
    let states = STATES.map(|(_, flies, dire)| {
        !(set("flying_courier_only") && !flies || set("ground_courier_only") && flies || set("dire_only") && !dire || set("radiant_only") && dire)
    });
    states.contains(&true).then_some((system, states))
}

fn point_in(block: Block<'_>) -> Option<(String, i64, [f64; 3])> {
    if !block.str("type")?.eq_ignore_ascii_case(b"particle_control_point")
        || block.str("style").is_some_and(|style| !matches!(style.trim_ascii(), b"" | b"0"))
    {
        return None;
    }
    let text = |key: &str| block.str(key).and_then(apply::as_text);
    let mut numbers = text("cp_position")?.split_whitespace().map(|number| number.parse::<f64>().ok());
    let position = [numbers.next()??, numbers.next()??, numbers.next()??];
    let point = text("control_point_number")?.trim().parse::<u8>().ok()?;
    if point >= 64 || numbers.next().is_some() || !position.iter().all(|n| n.is_finite()) {
        return None;
    }
    Some((resource::normal(text("asset")?), i64::from(point), position))
}

fn points_of(pairs: &[Pair<'_>], system: &str) -> Vec<(i64, [f64; 3])> {
    let points = pairs.iter().filter_map(|pair| point_in(pair.value.as_block()?));
    points.filter(|(of, _, _)| of == system).map(|(_, point, position)| (point, position)).collect()
}

fn held_by_its_model(file: &[u8], points: &[(i64, [f64; 3])]) -> Result<(Vec<u8>, String)> {
    let text = |text: &str| Value::String(Some(text.to_string()));
    let member = |key: &str, value: Value| (key.to_string(), value);
    let compiled = Compiled::parse(file)?;
    let mut data = kv3::decode_block(&kv3::from_the_first_version(compiled.data())?)?;
    if kv3::decode_block(&data.encode_uncompressed()?)?.value != data.value {
        return Err(Error::format("a courier's effect", "it does not come out as it went in"));
    }
    let list = if data.version() >= 4 { kind::SHORT_ARRAY } else { kind::LONG_ARRAY };
    let Value::Object(root) = &mut data.value else { return Err(Error::format("a courier's effect", "it holds no object")) };

    const CONFIGS: &str = "m_controlPointConfigurations";
    const DRIVERS: &str = "m_drivers";
    if !root.iter().any(|(key, value)| key == CONFIGS && value.as_array().is_some_and(|configs| !configs.is_empty())) {
        let driver = Value::Object(vec![member("m_entityName", text("self"))]);
        let config = Value::Object(vec![member("m_name", text("preview")), member(DRIVERS, Value::Typed(list, kind::OBJECT, vec![driver]))]);
        root.retain(|(key, _)| key != CONFIGS);
        root.push(member(CONFIGS, Value::Typed(list, kind::OBJECT, vec![config])));
    }
    let configs = data.value.get_mut(CONFIGS).and_then(Value::as_array_mut).ok_or_else(|| Error::format("a courier's effect", "it has no configurations"))?;
    let place = |name: &str| configs.iter().position(|config| config.get("m_name").and_then(Value::as_str) == Some(name));
    let config = place("game").or_else(|| place("preview")).unwrap_or(0);
    let Value::Object(config) = &mut configs[config] else { return Err(Error::format("a courier's effect", "a configuration is no object")) };
    let name = config
        .iter()
        .find(|(key, _)| key == "m_name")
        .and_then(|(_, name)| name.as_str())
        .ok_or_else(|| Error::format("a courier's effect", "a configuration has no name"))?
        .to_string();
    if name.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')) {
        return Err(Error::format("a courier's effect", "its configuration name cannot be written into model keys"));
    }
    if !config.iter().any(|(key, value)| key == DRIVERS && value.as_array().is_some()) {
        config.retain(|(key, _)| key != DRIVERS);
        config.push(member(DRIVERS, Value::Typed(list, kind::OBJECT, Vec::new())));
    }
    let drivers = config.iter_mut().find(|(key, _)| key == DRIVERS).and_then(|(_, drivers)| drivers.as_array_mut());
    let drivers = drivers.ok_or_else(|| Error::format("a courier's effect", "a configuration has no drivers"))?;
    let point_of = |driver: &Value| match driver.get("m_iControlPoint") {
        None | Some(Value::Plain(kind::INT_ZERO)) => Some(0),
        Some(Value::Plain(kind::INT_ONE)) => Some(1),
        Some(Value::Int(_, point)) => Some(*point),
        Some(_) => None,
    };
    drivers.retain(|driver| !points.iter().any(|(point, _)| point_of(driver) == Some(*point)));
    if !drivers.iter().any(|driver| point_of(driver) == Some(0)) && !points.iter().any(|(point, _)| *point == 0) {
        drivers.insert(0, Value::Object(vec![member("m_entityName", text("self"))]));
    }
    for driver in drivers.iter_mut() {
        let Value::Object(driver) = driver else { continue };
        match driver.iter_mut().find(|(key, _)| key == "m_entityName") {
            Some((_, entity)) if entity.as_str() == Some("parent") => *entity = text("self"),
            Some(_) => {}
            None => driver.push(member("m_entityName", text("self"))),
        }
    }
    for &(point, position) in points {
        drivers.push(Value::Object(vec![
            member("m_iControlPoint", Value::Int(kind::INT32, point)),
            member("m_iAttachType", text("PATTACH_WORLDORIGIN")),
            member("m_vecOffset", Value::Typed(list, kind::DOUBLE, position.map(Value::Double).to_vec())),
            member("m_entityName", text("self")),
        ]));
    }
    Ok((compiled.with_data(&data.encode_uncompressed()?)?, name))
}

fn with_particles(model: &[u8], effects: &[&Named]) -> Result<Vec<u8>> {
    let blocks = resource::block_table(model, WHAT)?;
    let find = |tag: &[u8; 4]| {
        let index = blocks.iter().rposition(|block| &block.name == tag).ok_or_else(|| Error::format(WHAT, "it lacks a block"))?;
        let bytes = blocks[index].end().and_then(|end| model.get(blocks[index].start..end)).ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
        Ok::<_, Error>((index, bytes))
    };
    let (data_index, data) = find(b"DATA")?;
    let (refs_index, _) = find(b"RERL")?;

    let mut data = kv3::decode_block(&kv3::from_the_first_version(data)?)?;
    let keys = data
        .value
        .get_mut("m_modelInfo")
        .and_then(|info| info.get_mut("m_keyValueText"))
        .ok_or_else(|| Error::format(WHAT, "it has no text of keys"))?;
    let text = with_particle_keys(keys.as_str().unwrap_or(""), effects).ok_or_else(|| Error::format(WHAT, "its text of keys is not as expected"))?;
    *keys = Value::String(Some(text));

    let mut files = resource::references(model)?;
    files.extend(effects.iter().map(|effect| effect.path.clone()));
    replace_blocks_by_index(model, &blocks, &[(data_index, data.encode_uncompressed()?), (refs_index, build_rerl_block(&files)?)])
}

fn with_particle_keys(text: &str, effects: &[&Named]) -> Option<String> {
    let entries: String = effects
        .iter()
        .map(|effect| format!("\n\t\t{{\n\t\t\tname = resource:\"{}\"\n\t\t\tconfig = \"{}\"\n\t\t}},", effect.path, effect.config))
        .collect();
    if text.trim().is_empty() {
        return Some(format!("{MODEL_TEXT_HEADER}\n{{\n\tparticle_cfg_list = \n\t[{entries}\n\t]\n}}\n"));
    }
    const LIST: &str = "particle_cfg_list";
    let (at, entries) = match text.find(LIST) {
        Some(list) => {
            let after = list + LIST.len();
            let open = text[after..].find('[')?;
            if text[after..after + open].trim() != "=" {
                return None;
            }
            (after + open + 1, entries)
        }
        None => (text.rfind('}')?, format!("\t{LIST} = \n\t[{entries}\n\t]\n")),
    };
    Some([&text[..at], &entries, &text[at..]].concat())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const AMBIENT: &str = "particles/c/ambient.vpcf";

    fn text(text: &str) -> Value {
        Value::String(Some(text.to_string()))
    }

    fn object(fields: &[(&str, Value)]) -> Value {
        Value::Object(fields.iter().map(|(key, value)| (key.to_string(), value.clone())).collect())
    }

    fn list(items: Vec<Value>) -> Value {
        Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, items)
    }

    fn material(name: &str) -> Value {
        object(&[("m_materials", Value::Typed(kind::SHORT_ARRAY, kind::STRING, vec![text(name)]))])
    }

    pub(crate) fn model(keys: Option<&str>) -> Vec<u8> {
        let data = object(&[
            ("m_modelInfo", object(&[("m_keyValueText", Value::String(keys.map(str::to_string)))])),
            ("m_materialGroups", list(vec![material("materials/a.vmat"), material("materials/b.vmat")])),
        ]);
        super::super::vmdl::build_particle(&["materials/a.vmat".to_string()], &data).unwrap()
    }

    pub(crate) fn particle(config: &str) -> Vec<u8> {
        let eye = object(&[("m_iAttachType", text("PATTACH_POINT_FOLLOW")), ("m_attachmentName", text("attach_eye_l")), ("m_entityName", text("parent"))]);
        let color = object(&[("m_iControlPoint", Value::Int(kind::INT32, 15)), ("m_entityName", text("parent"))]);
        let config = object(&[("m_name", text(config)), ("m_drivers", list(vec![eye, color]))]);
        super::super::vmdl::build_particle(&[], &object(&[("m_controlPointConfigurations", list(vec![config]))])).unwrap()
    }

    fn read(path: &str) -> Result<Option<Vec<u8>>> {
        Ok(match path {
            "models/c/broken.vmdl" => Some(b"no model".to_vec()),
            path if path.ends_with(".vmdl") => Some(model(None)),
            "particles/c/gone.vpcf" => None,
            path => Some(particle(if path.contains("game") { "game" } else { "preview" })),
        })
    }

    fn placed(model: &str) -> Vec<Placed> {
        STATES.iter().map(|(at, _, _)| Placed { at: at.to_string(), model: model.to_string() }).collect()
    }

    fn effect(system: &str, more: &str) -> String {
        format!("\"m\" {{ \"type\" \"particle_create\" \"modifier\" \"{system}\" {more} }}\n")
    }

    fn item(visuals: &str) -> Vec<u8> {
        format!("\n\"name\" \"Default Courier\"\n\"visuals\"\n{{\n{visuals}}}\n").into_bytes()
    }

    fn data_of(file: &[u8]) -> Value {
        kv3::decode_block(resource::block(file, b"DATA").unwrap().unwrap()).unwrap().value
    }

    fn keys_of(kept: &Kept, at: &str) -> String {
        let model = kept.models.iter().find(|(path, _)| *path == format!("{at}_c"));
        model.map(|(_, model)| data_of(model).get("m_modelInfo").unwrap().get("m_keyValueText").unwrap().as_str().unwrap_or("").to_string()).unwrap_or_default()
    }

    #[test]
    fn each_of_the_four_models_gets_the_effects_for_its_side_and_for_walking_or_flying() {
        let visuals = [
            effect("particles/c/all.vpcf", ""),
            effect("particles/c/fly.vpcf", "\"flying_courier_only\" \"1\""),
            effect("particles/c/walk_dire.vpcf", "\"ground_courier_only\" \"1\" \"dire_only\" \"1\""),
            effect("particles/c/radiant.vpcf", "\"radiant_only\" \"1\" \"dire_only\" \"0\""),
        ];
        let kept = keep_on_models(&item(&visuals.concat()), &placed("models/c/c.vmdl"), &read).unwrap().unwrap();
        let has = |at: &str| -> Vec<usize> { (0..4).filter(|n| keys_of(&kept, at).contains(&format!("dme_fx/courier_{n}.vpcf"))).collect() };
        assert_eq!(has(DONKEY_RADIANT), [0, 3]);
        assert_eq!(has(DONKEY_DIRE), [0, 2]);
        assert_eq!(has(DONKEY_FLY_RADIANT), [0, 1, 3]);
        assert_eq!(has(DONKEY_FLY_DIRE), [0, 1]);
        for (_, model) in &kept.models {
            let files = resource::references(model).unwrap();
            assert_eq!(files[0], "materials/a.vmat", "what the model was made of stays");
            assert!(files.contains(&"particles/dme_fx/courier_0.vpcf".to_string()));
        }
        assert_eq!(kept.particles.len(), 4);
        assert!(!String::from_utf8_lossy(&kept.item).contains("particle_create"), "nothing is created twice");
    }

    #[test]
    fn an_effect_is_held_by_the_model_and_keeps_its_attachment_and_the_color_of_its_gem() {
        let point = |number: u32, at: &str| {
            format!("\"p\" {{ \"type\" \"particle_control_point\" \"asset\" \"{AMBIENT}\" \"control_point_number\" \"{number}\" \"cp_position\" \"{at}\" }}\n")
        };
        let visuals = [effect(AMBIENT, ""), point(15, "255 202 21"), point(16, "1 0 0")].concat();
        let kept = keep_on_models(&item(&visuals), &placed("models/c/c.vmdl"), &read).unwrap().unwrap();
        assert!(!String::from_utf8_lossy(&kept.item).contains("particle_control_point"));
        let data = data_of(&kept.particles[0].1);
        let drivers = data.get("m_controlPointConfigurations").unwrap().as_array().unwrap()[0].get("m_drivers").unwrap().as_array().unwrap();
        assert_eq!(drivers.len(), 3, "the file's own control point 15 made room");
        assert!(drivers.iter().all(|driver| driver.get("m_entityName").unwrap().as_str() == Some("self")));
        assert_eq!(drivers[0].get("m_attachmentName").unwrap().as_str(), Some("attach_eye_l"));
        let offset = |driver: &Value| driver.get("m_vecOffset").unwrap().as_array().unwrap().to_vec();
        assert_eq!(offset(&drivers[1]), [255.0, 202.0, 21.0].map(Value::Double));
        assert_eq!(offset(&drivers[2]), [1.0, 0.0, 0.0].map(Value::Double));
    }

    #[test]
    fn an_effect_without_a_picked_courier_goes_on_the_games_own_models() {
        let kept = keep_on_models(&item(&effect("particles/c/game.vpcf", "")), &[], &read).unwrap().unwrap();
        assert_eq!(kept.models.len(), 4);
        assert!(keys_of(&kept, DONKEY_FLY_DIRE).contains("config = \"game\""));
    }

    #[test]
    fn what_cannot_move_stays_on_the_item() {
        let gone = effect("particles/c/gone.vpcf", "");
        let loadout = effect("particles/c/loadout.vpcf", "\"spawn_in_loadout_only\" \"1\"");
        let courier = placed("models/c/c.vmdl");
        assert!(keep_on_models(&item(&[gone.clone(), loadout.clone()].concat()), &courier, &read).unwrap().is_none());
        let kept = keep_on_models(&item(&[gone, loadout, effect(AMBIENT, "")].concat()), &courier, &read).unwrap().unwrap();
        let left = String::from_utf8_lossy(&kept.item).into_owned();
        assert!(left.contains("gone.vpcf") && left.contains("loadout.vpcf") && !left.contains(AMBIENT));
        assert!(keep_on_models(&item(&effect(AMBIENT, "")), &placed("models/c/broken.vmdl"), &read).unwrap().is_none());
        let mut partial = placed("models/c/c.vmdl");
        partial[3].model = "models/c/missing.vmdl".to_string();
        let missing = |path: &str| if path == "models/c/missing.vmdl" { Ok(None) } else { read(path) };
        assert!(keep_on_models(&item(&effect(AMBIENT, "")), &partial, &missing).unwrap().is_none());
    }

    #[test]
    fn the_skin_of_a_picked_courier_is_worked_into_its_models() {
        let kept = keep_on_models(&item("\"skin\" \"1\"\n"), &placed("models/c/c.vmdl"), &read).unwrap().unwrap();
        assert_eq!(kept.models.len(), 4);
        let first = data_of(&kept.models[0].1).get("m_materialGroups").unwrap().as_array().unwrap()[0].clone();
        assert_eq!(first, material("materials/b.vmat"));
        assert!(keep_on_models(&item("\"skin\" \"0\"\n"), &placed("models/c/c.vmdl"), &read).unwrap().is_none());
    }

    #[test]
    fn a_model_keeps_the_effects_and_the_other_keys_it_has() {
        let named = Named { path: "particles/new.vpcf".to_string(), config: "preview".to_string() };
        let had = with_particle_keys("", &[&Named { path: "particles/old.vpcf".to_string(), config: "a".to_string() }]).unwrap();
        let both = with_particle_keys(&had, &[&named]).unwrap();
        assert!(both.contains("old.vpcf") && both.contains("new.vpcf") && both.matches("particle_cfg_list").count() == 1);
        let other = with_particle_keys("<!-- h -->\n{\n\tprop_data = \n\t{\n\t}\n}\n", &[&named]).unwrap();
        assert!(other.contains("prop_data") && other.ends_with("\t]\n}\n"));
        assert!(with_particle_keys("particle_cfg_list", &[&named]).is_none());
    }

    #[test]
    #[ignore = "requires a local Dota 2 installation"]
    fn every_courier_of_the_game_gives_its_effects_and_its_skin_to_its_models() {
        use crate::apply::{EffectsFor, Pick};
        use crate::dota::DotaInstall;
        use crate::vpk::{Archive, OpenFiles};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dota = DotaInstall::find().expect("Dota 2 install found");
        let archive = Archive::open(&dota.game_archive()).unwrap();
        let vanilla = archive.read("scripts/items/items_game.txt").unwrap().unwrap();
        let game = crate::items::ItemsGame::parse(&vanilla).unwrap();
        let mut picks = Vec::new();
        for item in game.items_for(None, "courier") {
            let styles = item.styles_to_choose();
            for style in styles.iter().map(|style| style.index).chain(styles.is_empty().then_some(0)) {
                let pick = Pick::world("courier", item.id).styled(style);
                picks.push(pick.clone().with_effect(Some(15)));
                picks.push(pick);
            }
        }
        let next = AtomicUsize::new(0);
        let (moved, skinned) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let check = |pick: &Pick, open: &OpenFiles| -> std::result::Result<(), String> {
            let exists = |file: &str| archive.contains(&format!("{}_c", resource::normal(file)));
            let mut prepared = apply::prepare_for(&game, &vanilla, std::slice::from_ref(pick), &|_, _| true, &EffectsFor::Picked).map_err(|e| e.to_string())?;
            let placed = prepared.place_models_and_bodies(&game, &|_| None, &|_| None, &exists).map_err(|e| e.to_string())?;
            let mut gems = Vec::new();
            for &(id, roshan) in &prepared.attached_particles {
                let effect = game.attached_effect(id).unwrap();
                if roshan {
                    let file = archive.read_keeping_open(&format!("{}_c", effect.system), open).unwrap().unwrap();
                    gems.push((format!("{}_c", crate::trails::roshan_fx_alias(id)), file));
                } else {
                    gems.extend(crate::trails::hero_fx_files(&archive, effect).unwrap());
                }
            }
            let item = prepared.world_item(&game, "courier").ok_or("no item")?.to_vec();
            let read = |path: &str| {
                let path = format!("{}_c", resource::normal(path));
                let gem = gems.iter().find(|(known, _)| *known == path).map(|(_, file)| file.clone());
                gem.map_or_else(|| archive.read_keeping_open(&path, open), |file| Ok(Some(file)))
            };
            let visuals = Block::document(&item).block("visuals").ok_or("no visuals")?;
            let skin = visuals.str("skin").is_some_and(|skin| skin != b"0");
            let wanted: Vec<_> = visuals.pairs().filter_map(|pair| effect_in(pair.value.as_block()?)).collect();
            let Some(kept) = keep_on_models(&item, &placed, &read).map_err(|e| e.to_string())? else {
                return if wanted.is_empty() && !skin { Ok(()) } else { Err("nothing was kept".to_string()) };
            };
            let left = Block::document(&kept.item).block("visuals").unwrap();
            if let Some((system, _)) = left.pairs().find_map(|pair| effect_in(pair.value.as_block()?)) {
                return Err(format!("{system} stays on the item"));
            }
            for (state, (at, _, _)) in STATES.iter().enumerate() {
                let effects: std::collections::BTreeSet<_> = wanted.iter().filter(|(_, states)| states[state]).map(|(system, _)| system).collect();
                let Some((_, model)) = kept.models.iter().find(|(path, _)| *path == format!("{at}_c")) else {
                    if effects.is_empty() && !skin { continue } else { return Err(format!("{at} is not there")) }
                };
                let files = resource::references(model).map_err(|e| e.to_string())?;
                let data = kv3::from_the_first_version(resource::block(model, b"DATA").unwrap().unwrap()).and_then(|data| kv3::decode_block(&data)).map_err(|e| e.to_string())?;
                let keys = data.value.get("m_modelInfo").and_then(|info| info.get("m_keyValueText")).and_then(Value::as_str).unwrap_or("").to_string();
                let named = kept.particles.iter().filter(|(path, _)| files.contains(&path[..path.len() - 2].to_string()) && keys.contains(&path[..path.len() - 2])).count();
                if named != effects.len() {
                    return Err(format!("{at} names {named} of {} effects", effects.len()));
                }
                moved.fetch_add(named, Ordering::Relaxed);
                if skin {
                    let skin: usize = visuals.str("skin").and_then(apply::as_text).unwrap().parse().unwrap();
                    let groups = data.value.get("m_materialGroups").and_then(Value::as_array).unwrap_or(&[]);
                    if let Some(group) = groups.get(skin) {
                        if groups[0].get("m_materials") != group.get("m_materials") {
                            return Err(format!("{at} does not have skin {skin}"));
                        }
                        skinned.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            prepared.set_world_item(&game, "courier", kept.item);
            prepared.finish(&game, &vanilla, false).map(|_| ()).map_err(|e| e.to_string())
        };
        let failed = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) {
                scope.spawn(|| {
                    let open = OpenFiles::default();
                    while let Some(pick) = picks.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Err(why) = check(pick, &open) {
                            failed.lock().unwrap().push(format!("{} style {} effect {:?}: {why}", pick.item, pick.style, pick.effect));
                        }
                    }
                });
            }
        });
        println!("{} picks, {moved:?} effects on models, {skinned:?} models with a skin", picks.len());
        let failed = failed.into_inner().unwrap();
        assert!(failed.is_empty(), "{} failed:\n{}", failed.len(), failed.join("\n"));
    }
}
