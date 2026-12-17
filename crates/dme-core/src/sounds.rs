use crate::apply::Change;
use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::items::{self, Item, ItemsGame};
use crate::kv::Block;
use crate::kv3::{self, Compiled, Value};
use crate::vpk::{Archive, NewFile};

pub const FOLDER: &str = "soundevents/game_sounds_heroes/";

const KV3_DOUBLE_ZERO: u8 = 17;

const LAYER_DEDUPE_DURATION: f64 = 0.25;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub on: String,
    pub add: String,
}

pub fn companion_edits(swaps: &[Swap], changes: &[Change]) -> (Vec<Swap>, Vec<Layer>) {
    let mut extra_swaps: Vec<Swap> = Vec::new();
    let mut layers: Vec<Layer> = Vec::new();
    let has_swap = |from: &str, to: &str| {
        swaps
            .iter()
            .any(|swap| swap.from.eq_ignore_ascii_case(from) && swap.to.eq_ignore_ascii_case(to))
    };
    let mut push_swap = |from: &str, to: &str| {
        if swaps.iter().any(|s| s.from.eq_ignore_ascii_case(from))
            || extra_swaps.iter().any(|s| s.from.eq_ignore_ascii_case(from))
        {
            return;
        }
        extra_swaps.push(Swap { from: from.to_string(), to: to.to_string() });
    };
    let mut push_layer = |on: &str, add: &str| {
        if layers.iter().any(|l| l.on.eq_ignore_ascii_case(on) && l.add.eq_ignore_ascii_case(add)) {
            return;
        }
        layers.push(Layer { on: on.to_string(), add: add.to_string() });
    };

    let qop_arcana_sonic = has_swap("Hero_QueenOfPain.SonicWave.Precast", "Hero_QueenOfPain.SonicWave.Precast.Arcana");
    let qop_arcana_worn = changes
        .iter()
        .any(|c| c.item_id == "12930" && items::effects_slot(&c.slot).is_none())
        || (changes.is_empty() && qop_arcana_sonic);
    let qop_other_sonic_fx = changes.iter().any(|c| {
        c.hero.as_deref().is_some_and(|h| h.eq_ignore_ascii_case("npc_dota_hero_queenofpain"))
            && items::effects_slot(&c.slot).is_some_and(|fx| fx.number == 4 && fx.whose.is_empty())
            && c.item_id != "12930"
    });
    if (qop_arcana_sonic || qop_arcana_worn) && !qop_other_sonic_fx {
        push_layer("Hero_QueenOfPain.SonicWave", "Hero_QueenOfPain.SonicWave.ArcanaLayer");
    }

    let axe_other_culling_fx = changes.iter().any(|c| {
        c.hero.as_deref().is_some_and(|h| h.eq_ignore_ascii_case("npc_dota_hero_axe"))
            && items::effects_slot(&c.slot).is_some_and(|fx| fx.number == 4 && fx.whose.is_empty())
            && c.item_id != "12964"
    });
    let axe_unleashed_dunk = !axe_other_culling_fx
        && (has_swap("Hero_Axe.Attack", "Hero_Axe.Attack.Jungle")
            || changes.iter().any(|c| {
                c.item_id == "12964"
                    && match items::effects_slot(&c.slot) {
                        None => true,
                        Some(fx) => fx.number == 4 && fx.whose.is_empty(),
                    }
            }));
    if axe_unleashed_dunk {
        push_layer("Hero_Axe.Culling_Blade_Success", "Hero_Axe.JungleWeapon.Dunk");
    }

    if has_swap("Hero_MonkeyKing.Strike.Impact", "Hero_MonkeyKing.Strike.Impact.Immortal") {
        push_swap("Hero_MonkeyKing.Strike.Impact.EndPos", "Hero_MonkeyKing.Strike.Impact.EndPos.Immortal");
    }

    if has_swap("Hero_Magnataur.ShockWave.Particle", "Hero_Magnataur.ShockWave.Particle.Anvil") {
        push_swap("Hero_Magnataur.ShockWave.Cast", "Hero_Magnataur.ShockWave.Cast.Anvil");
    }

    (extra_swaps, layers)
}

pub fn swaps(before: &ItemsGame<'_>, after: &ItemsGame<'_>) -> Vec<Swap> {
    let mut found: Vec<Swap> = Vec::new();
    for item in after.hero_default_item_iter() {
        let own = before.item(item.id).map(item_swaps).unwrap_or_default();
        for swap in item_swaps(item) {
            if !own.contains(&swap) && !found.contains(&swap) {
                found.push(swap);
            }
        }
    }
    found
}

pub(crate) fn swaps_in_blocks(before: &ItemsGame<'_>, edited: &[(&str, Block<'_>)]) -> Vec<Swap> {
    let mut found: Vec<Swap> = Vec::new();
    for &(id, block) in edited {
        let Some(own_item) = before.item(id) else { continue };
        if !own_item.is_default() || own_item.heroes.is_empty() {
            continue;
        }
        let own = item_swaps(own_item);
        for swap in swaps_in_visuals(block.block("visuals"), true) {
            if !own.contains(&swap) && !found.contains(&swap) {
                found.push(swap);
            }
        }
    }
    found
}

fn item_swaps(item: &Item<'_>) -> Vec<Swap> {
    swaps_in_visuals(item.visuals(), true)
}

pub fn all_swaps(item: &Item<'_>) -> Vec<Swap> {
    swaps_in_visuals(item.visuals(), false)
}

fn swaps_in_visuals(visuals: Option<Block<'_>>, first_style: bool) -> Vec<Swap> {
    let Some(visuals) = visuals else { return Vec::new() };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut found: Vec<Swap> = Vec::new();
    for pair in visuals.pairs() {
        let Some(block) = pair.value.as_block() else { continue };
        if !block.str("type").is_some_and(|written| written.eq_ignore_ascii_case(b"sound")) {
            continue;
        }
        if first_style
            && !block
                .str("style")
                .and_then(|s| std::str::from_utf8(s).ok()?.trim().parse::<u32>().ok())
                .is_none_or(|style| style == 0)
        {
            continue;
        }
        let (Some(asset), Some(modifier)) = (block.str("asset"), block.str("modifier")) else { continue };
        let swap = Swap { from: text(asset), to: text(modifier) };
        if !swap.from.eq_ignore_ascii_case(&swap.to) && !found.contains(&swap) {
            found.push(swap);
        }
    }
    found
}

pub struct Sounds {
    files: Vec<SoundFile>,
    events: FxHashMap<String, (usize, usize)>,
}

struct SoundFile {
    path: String,
    bytes: Vec<u8>,
    values: Vec<(String, Value)>,
}

#[derive(Debug, Default)]
pub struct Made {
    pub files: Vec<NewFile>,
    pub done: Vec<Swap>,
    pub left: Vec<(Swap, &'static str)>,
    pub layers_done: Vec<Layer>,
    pub layers_left: Vec<(Layer, &'static str)>,
}

impl Sounds {
    pub fn read(archive: &Archive) -> Result<Sounds> {
        let paths = archive.paths_in_dir(FOLDER, Some("vsndevts_c"));
        let open = crate::vpk::OpenFiles::default();
        let files = read_sound_files(archive, &open, &paths)?;
        Ok(Sounds::from_files(files))
    }

    pub fn read_for_swaps<'a>(
        archive: &Archive,
        swaps: &[Swap],
        heroes: impl IntoIterator<Item = &'a str>,
    ) -> Result<Sounds> {
        Self::read_for_edits(archive, swaps, &[], heroes)
    }

    pub fn read_for_edits<'a>(
        archive: &Archive,
        swaps: &[Swap],
        layers: &[Layer],
        heroes: impl IntoIterator<Item = &'a str>,
    ) -> Result<Sounds> {
        if swaps.is_empty() && layers.is_empty() {
            return Ok(Sounds { files: Vec::new(), events: FxHashMap::default() });
        }
        let mut wanted_tokens: Vec<String> = Vec::new();
        let mut push_token = |token: &str| {
            let norm = normalize_hero_token(token);
            if !norm.is_empty() && !wanted_tokens.contains(&norm) {
                wanted_tokens.push(norm);
            }
        };
        for hero in heroes {
            push_token(crate::items::hero_short_name(hero));
        }
        for event_name in swaps.iter().map(|s| s.from.as_str()).chain(layers.iter().map(|l| l.on.as_str())) {
            let trimmed = if event_name.as_bytes().get(..5).is_some_and(|p| p.eq_ignore_ascii_case(b"hero_")) {
                &event_name[5..]
            } else {
                event_name
            };
            if let Some(token) = trimmed.split('.').next().filter(|t| !t.is_empty()) {
                push_token(token);
            }
        }
        if wanted_tokens.is_empty() {
            return Ok(Sounds { files: Vec::new(), events: FxHashMap::default() });
        }

        let paths = archive.paths_in_dir(FOLDER, Some("vsndevts_c"));
        let selected: Vec<String> = paths
            .into_iter()
            .filter(|path| {
                let file = path.rsplit('/').next().unwrap_or(path);
                let stem = file.strip_suffix(".vsndevts_c").unwrap_or(file);
                let hero_part = stem.strip_prefix("game_sounds_").unwrap_or(stem);
                let norm = normalize_hero_token(hero_part);
                wanted_tokens.iter().any(|tok| tok == &norm)
            })
            .collect();
        if selected.is_empty() {
            return Ok(Sounds { files: Vec::new(), events: FxHashMap::default() });
        }
        let open = crate::vpk::OpenFiles::default();
        let files = read_sound_files(archive, &open, &selected)?;
        Ok(Sounds::from_files(files))
    }

    fn from_files(files: Vec<SoundFile>) -> Sounds {
        let total_events: usize = files.iter().map(|f| f.values.len()).sum();
        let mut events = FxHashMap::with_capacity_and_hasher(total_events, FxBuildHasher);
        for (file, sound_file) in files.iter().enumerate() {
            for (place, (name, _)) in sound_file.values.iter().enumerate() {
                events.entry(name.to_ascii_lowercase()).or_insert((file, place));
            }
        }
        Sounds { files, events }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    fn lookup_event(&self, name: &str) -> Option<(usize, usize)> {
        hash::with_ascii_lower(name, |lower| self.events.get(lower).copied())
    }

    fn plays_after_edits<'a>(
        &'a self,
        start_value: &'a Value,
        target: (usize, usize),
        replaced: &'a FxHashMap<(usize, usize), Value>,
    ) -> bool {
        let mut seen: FxHashSet<(usize, usize)> = FxHashSet::default();
        let mut todo: Vec<&'a Value> = vec![start_value];
        while let Some(value) = todo.pop() {
            let mut found = false;
            value.for_each_string(&mut |key, text| {
                if key.is_some_and(|key| key.starts_with("limiter_")) {
                    return;
                }
                let Some(loc) = self.lookup_event(text) else { return };
                if loc == target {
                    found = true;
                } else if seen.insert(loc) {
                    let next = replaced.get(&loc).unwrap_or(&self.files[loc.0].values[loc.1].1);
                    todo.push(next);
                }
            });
            if found {
                return true;
            }
        }
        false
    }

    fn plan_edits(&self, swaps: &[Swap], layers: &[Layer]) -> (Made, PlannedEdits) {
        let mut made = Made::default();
        let mut replaced: FxHashMap<(usize, usize), Value> = FxHashMap::default();
        let mut edit_order: Vec<(usize, usize)> = Vec::new();

        for swap in swaps {
            let Some((file, place)) = self.lookup_event(&swap.from) else {
                made.left.push((swap.clone(), "the hero has no such sound of its own"));
                continue;
            };
            let Some((to_file, to_place)) = self.lookup_event(&swap.to) else {
                made.left.push((swap.clone(), "the game has no such sound in the heroes' files"));
                continue;
            };
            if to_file != file {
                made.left.push((swap.clone(), "the item's sound is in another hero's file"));
                continue;
            }
            let to = &self.files[to_file].values[to_place].1;
            if made.done.iter().any(|done| done.from.eq_ignore_ascii_case(&swap.from)) {
                made.left.push((swap.clone(), "another pick changes this sound already"));
                continue;
            }
            if self.plays_after_edits(to, (file, place), &replaced) {
                made.left.push((swap.clone(), "the item's sound plays the hero's own along with it"));
                continue;
            }
            if !replaced.contains_key(&(file, place)) {
                edit_order.push((file, place));
            }
            replaced.insert((file, place), to.clone());
            made.done.push(swap.clone());
        }

        for layer in layers {
            let Some((file, place)) = self.lookup_event(&layer.on) else {
                made.layers_left.push((layer.clone(), "the hero has no such sound of its own"));
                continue;
            };
            let Some((add_file, add_place)) = self.lookup_event(&layer.add) else {
                made.layers_left.push((layer.clone(), "the game has no such sound in the heroes' files"));
                continue;
            };
            if add_file != file {
                made.layers_left.push((layer.clone(), "the item's sound is in another hero's file"));
                continue;
            }
            if (add_file, add_place) == (file, place) {
                made.layers_left.push((layer.clone(), "the layer is the same sound as its target"));
                continue;
            }
            let add_val = replaced.get(&(add_file, add_place)).unwrap_or(&self.files[add_file].values[add_place].1);
            if self.plays_after_edits(add_val, (file, place), &replaced) {
                made.layers_left.push((layer.clone(), "the layer plays the hero's own sound along with it"));
                continue;
            }
            let canonical_add = &self.files[add_file].values[add_place].0;
            let current = replaced.get(&(file, place)).unwrap_or(&self.files[file].values[place].1);
            let Some(layered) = add_sound_layer(current, canonical_add) else {
                made.layers_left.push((layer.clone(), "the hero's sound cannot take another layer"));
                continue;
            };
            if !replaced.contains_key(&(file, place)) {
                edit_order.push((file, place));
            }
            replaced.insert((file, place), layered);
            let current_add = replaced.get(&(add_file, add_place)).unwrap_or(&self.files[add_file].values[add_place].1);
            if let Some(deduped) = dedupe_layered_event(current_add) {
                if !replaced.contains_key(&(add_file, add_place)) {
                    edit_order.push((add_file, add_place));
                }
                replaced.insert((add_file, add_place), deduped);
            }
            made.layers_done.push(layer.clone());
        }

        let mut edits: PlannedEdits = Vec::new();
        for (file, place) in edit_order {
            let Some(value) = replaced.remove(&(file, place)) else { continue };
            match edits.iter_mut().find(|(known, _)| *known == file) {
                Some((_, places)) => places.push((place, value)),
                None => edits.push((file, vec![(place, value)])),
            }
        }
        (made, edits)
    }

    pub fn files_for(&self, swaps: &[Swap]) -> Result<Made> {
        self.files_for_edits(swaps, &[])
    }

    pub fn files_for_edits(&self, swaps: &[Swap], layers: &[Layer]) -> Result<Made> {
        let (mut made, edits) = self.plan_edits(swaps, layers);
        for (file, places) in edits {
            let sound_file = &self.files[file];
            let mut values = sound_file.values.clone();
            for (place, value) in places {
                values[place].1 = value;
            }
            let bytes = Compiled::parse(&sound_file.bytes)?.with_values(&Value::Object(values))?;
            made.files.push((sound_file.path.clone(), bytes));
        }
        Ok(made)
    }

    pub fn into_files_for(self, swaps: &[Swap]) -> Result<Made> {
        self.into_files_for_edits(swaps, &[])
    }

    pub fn into_files_for_edits(mut self, swaps: &[Swap], layers: &[Layer]) -> Result<Made> {
        let (mut made, edits) = self.plan_edits(swaps, layers);
        for (file, places) in edits {
            let sound_file = &mut self.files[file];
            let mut values = std::mem::take(&mut sound_file.values);
            for (place, value) in places {
                values[place].1 = value;
            }
            let bytes = Compiled::parse(&sound_file.bytes)?.with_values(&Value::Object(values))?;
            made.files.push((std::mem::take(&mut sound_file.path), bytes));
        }
        Ok(made)
    }
}

fn add_sound_layer(event: &Value, layer_name: &str) -> Option<Value> {
    let Value::Object(members) = event else { return None };
    let supports_layers = members.iter().any(|(k, v)| {
        k == "type"
            && matches!(
                v,
                Value::String(Some(kind))
                    if kind.eq_ignore_ascii_case("dota_update_default")
                        || kind.eq_ignore_ascii_case("dota_src1_3d")
            )
    });
    if !supports_layers {
        return None;
    }
    let already_layered = members.iter().any(|(k, v)| {
        k.starts_with("soundevent_layer")
            && matches!(v, Value::String(Some(existing)) if existing.eq_ignore_ascii_case(layer_name))
    });
    if already_layered {
        return None;
    }
    let slot = (2..=4).find(|n| {
        let name_key = format!("soundevent_layer{n}");
        let on_key = format!("soundevent_layer{n}_on");
        !members.iter().any(|(k, _)| k.eq_ignore_ascii_case(&name_key) || k.eq_ignore_ascii_case(&on_key))
    })?;
    let mut updated = members.clone();
    let insert_at = updated
        .iter()
        .position(|(k, _)| k == "vsnd_files")
        .unwrap_or(updated.len());
    updated.insert(insert_at, (format!("soundevent_layer{slot}_on"), Value::Plain(kv3::DOUBLE_ONE)));
    updated.insert(insert_at, (format!("soundevent_layer{slot}"), Value::String(Some(layer_name.to_string()))));
    Some(Value::Object(updated))
}

fn dedupe_layered_event(event: &Value) -> Option<Value> {
    let Value::Object(members) = event else { return None };
    let stack = members.iter().find_map(|(k, v)| {
        if k == "type"
            && let Value::String(Some(kind)) = v
        {
            Some(kind.as_str())
        } else {
            None
        }
    })?;
    let fields: &[(&str, Value)] = if stack.eq_ignore_ascii_case("dota_update_default") {
        let limiter_active = members.iter().any(|(k, v)| k.eq_ignore_ascii_case("limiter_on") && is_nonzero_kv3(v));
        if limiter_active {
            return None;
        }
        &[
            ("block_duration", Value::Double(LAYER_DEDUPE_DURATION)),
            ("block_distance", Value::Plain(KV3_DOUBLE_ZERO)),
        ]
    } else if stack.eq_ignore_ascii_case("dota_src1_3d") {
        &[
            ("block_multiple_instances", Value::Plain(kv3::DOUBLE_ONE)),
            ("block_match_entity", Value::Plain(KV3_DOUBLE_ZERO)),
            ("block_duration", Value::Double(LAYER_DEDUPE_DURATION)),
            ("block_distance", Value::Plain(KV3_DOUBLE_ZERO)),
        ]
    } else {
        return None;
    };

    let missing: Vec<(&str, Value)> = fields
        .iter()
        .filter(|(key, _)| !members.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(key)))
        .cloned()
        .collect();
    if missing.is_empty() {
        return None;
    }

    let mut updated = members.clone();
    let insert_at = updated
        .iter()
        .position(|(k, _)| k == "vsnd_files")
        .unwrap_or(updated.len());
    for (offset, (key, val)) in missing.into_iter().enumerate() {
        updated.insert(insert_at + offset, (key.to_string(), val));
    }
    Some(Value::Object(updated))
}

fn is_nonzero_kv3(value: &Value) -> bool {
    match value {
        Value::Plain(kind) => matches!(*kind, 13 | 16 | kv3::DOUBLE_ONE),
        Value::Bool(flag) => *flag,
        Value::Int(_, n) => *n != 0,
        Value::Double(n) => *n != 0.0,
        _ => false,
    }
}

type PlannedEdits = Vec<(usize, Vec<(usize, Value)>)>;

fn normalize_hero_token(token: &str) -> String {
    token.bytes().filter(|&b| b != b'_').map(|b| b.to_ascii_lowercase() as char).collect()
}

fn read_sound_files(archive: &Archive, open: &crate::vpk::OpenFiles, paths: &[String]) -> Result<Vec<SoundFile>> {
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = archive
            .read_keeping_open(path, open)?
            .ok_or_else(|| Error::format("the game's archive", format!("{path} is missing")))?;
        let values = match Compiled::parse(&bytes)?.values()? {
            Value::Object(members) => members,
            _ => return Err(Error::format(path, "it does not hold a list of sound events")),
        };
        files.push(SoundFile { path: path.clone(), bytes, values });
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
