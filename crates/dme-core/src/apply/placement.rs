use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::bodies::{self, RewriteCtx};
use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::items::{self, Item, ItemsGame};
use crate::kv::Block;
use crate::resource;

use super::rewrite::{
    as_text, is, parse_number, referenced_files, replace_key, rewrite_pair, splice, string_pair, with_particle_create, with_skip_model_combine, without_key,
};
use super::{AMBIENT_SLOT, Expected, HERO_BASE, ItemEdit, PERSONA_SELECTOR, Patched, Prepared, carries_an_emblem};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub at: String,
    pub model: String,
}

const MODEL_KEYS: &[&str] = &["model_player", "model_player1", "model_player2", "model_player3"];
pub const EMPTY_MODEL: &str = "models/props_nature/prop_null.vmdl";
pub const PRELOAD_PARTICLE_PREFIX: &str = "particles/dme_preload/";

type ModelSwaps = FxHashMap<String, FxHashMap<String, String>>;

struct ModelPlacementState<'a> {
    shared: &'a FxHashSet<String>,
    exists: &'a dyn Fn(&str) -> bool,
    placed_set: FxHashSet<String>,
    placed: Vec<Placed>,
    places: Vec<(String, &'static str)>,
}

struct HeroItemPlacement {
    edits: Vec<(Range<usize>, Vec<u8>)>,
    reverted_model: Option<String>,
    stripped_vis: bool,
}

impl Prepared {
    pub fn place_models_and_bodies(
        &mut self,
        before: &ItemsGame<'_>,
        hero_model: &dyn Fn(&str) -> Option<String>,
        unit_model: &dyn Fn(&str) -> Option<String>,
        exists: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Placed>> {
        let rewritten_by_id: FxHashMap<&str, usize> = self
            .edits
            .iter()
            .enumerate()
            .map(|(i, edit)| (edit.id.as_str(), i))
            .collect();

        let mut model_swaps: ModelSwaps = FxHashMap::default();
        for own in before.hero_default_item_iter() {
            let visuals = match rewritten_by_id.get(own.id) {
                Some(&idx) => Block::document(&self.edits[idx].content).block("visuals"),
                None => own.visuals(),
            };
            collect_model_swaps(own.heroes.as_slice(), visuals, &mut model_swaps);
        }

        struct ItemPatch {
            idx: usize,
            result: HeroItemPlacement,
        }
        let mut state = ModelPlacementState {
            shared: &self.shared,
            exists,
            placed_set: FxHashSet::default(),
            placed: Vec::new(),
            places: Vec::new(),
        };
        let mut item_patches: Vec<ItemPatch> = Vec::new();
        let mut refit_untouched_ids: FxHashSet<&str> = FxHashSet::default();

        for own in before.hero_default_item_iter() {
            let edit_idx = rewritten_by_id.get(own.id).copied();
            let hero_map = own
                .heroes
                .first()
                .and_then(|hero| hash::with_ascii_lower(hero, |lower| model_swaps.get(lower)));
            if edit_idx.is_none() && hero_map.is_none() {
                continue;
            }
            let (src, rewritten_block, rewritten_vis) = match edit_idx {
                Some(idx) => {
                    let src = self.edits[idx].content.as_slice();
                    let block = Block::document(src);
                    (src, block, block.block("visuals"))
                }
                None => (before.src_slice(own.block), own.block, own.visuals()),
            };
            let prev_placed = state.placed.len();
            let result = place_hero_item(
                before,
                own,
                src,
                rewritten_block,
                rewritten_vis,
                edit_idx.is_some(),
                self.bare.contains(own.id),
                hero_map,
                &mut state,
            )?;
            if edit_idx.is_none() && state.placed.len() > prev_placed {
                refit_untouched_ids.insert(own.id);
            }
            if let Some(idx) = edit_idx
                && !result.edits.is_empty()
            {
                item_patches.push(ItemPatch { idx, result });
            }
        }

        for patch in item_patches {
            self.edits[patch.idx].content = splice(&self.edits[patch.idx].content, patch.result.edits)?;
            if let Some(model) = patch.result.reverted_model {
                self.expected[patch.idx].model = Some(model);
            }
            if patch.result.stripped_vis {
                self.expected[patch.idx].blocks = None;
                self.expected[patch.idx].marked.clear();
            }
        }
        self.placed = state.placed;
        self.places = state.places;

        let mut claimed: FxHashMap<String, String> = FxHashMap::with_capacity_and_hasher(self.placed.len() + 16, FxBuildHasher);
        for entry in &self.placed {
            claimed.insert(resource::normal(&entry.at), resource::normal(&entry.model));
        }
        let mut bodies_placed: Vec<Placed> = Vec::new();
        let mut body_patches: Vec<(usize, Range<usize>, Vec<u8>)> = Vec::new();
        let mut body_swapped_heroes: FxHashSet<String> = self.persona_heroes.clone();
        let edit_priority = |id: &str| -> u8 {
            if self.persona_base_ids.contains(id) {
                2
            } else if let Some(own) = before.item(id) {
                match before.slot(own).as_deref() {
                    Some(HERO_BASE) => 0,
                    Some(PERSONA_SELECTOR) => 2,
                    _ => 1,
                }
            } else {
                1
            }
        };
        let mut edit_order: Vec<usize> = (0..self.edits.len()).collect();
        edit_order.sort_unstable_by_key(|&idx| (edit_priority(self.edits[idx].id.as_str()), self.edits[idx].range.start));

        let mut ctx = RewriteCtx {
            claimed: &mut claimed,
            placed: &mut bodies_placed,
            hero_model,
            unit_model,
            exists,
        };
        for idx in edit_order {
            let Some(own) = before.item(&self.edits[idx].id) else { continue };
            if !own.is_default() && !before.is_base(own) {
                continue;
            }
            let src = self.edits[idx].content.as_slice();
            let rewritten_block = Block::document(src);
            let own_vis = own.visuals().map(|b| before.src_slice(b));
            let new_vis = rewritten_block.block("visuals").map(|b| &src[b.start()..b.end()]);
            if own_vis == new_vis {
                continue;
            }
            let Some(vis_pair) = rewritten_block.pairs().find(|pair| is(pair.key, "visuals")) else {
                continue;
            };
            let Some(vis_block) = vis_pair.value.as_block() else { continue };
            let is_world_courier = own.heroes.is_empty() && before.world_slot(own).as_deref() == Some("courier");
            let prev_bodies = ctx.placed.len();
            if let Some(updated) = bodies::rewrite_visuals(src, own, &vis_pair, vis_block, is_world_courier, &mut ctx) {
                body_patches.push((idx, vis_pair.start..vis_pair.end, updated));
                if ctx.placed.len() > prev_bodies && !own.heroes.is_empty() {
                    let placed_now: FxHashSet<String> = ctx.placed[prev_bodies..].iter().map(|p| resource::normal(&p.at)).collect();
                    let swaps_hero_body = vis_block.pairs().filter_map(|p| p.value.as_block()).any(|b| {
                        let Some(kind) = b.str("type").and_then(as_text) else { return false };
                        let Some(asset) = b.str("asset").and_then(as_text).map(str::trim) else { return false };
                        if kind.eq_ignore_ascii_case("hero_model_change") {
                            placed_now.contains(&resource::normal(asset))
                        } else if kind.eq_ignore_ascii_case("entity_model") || kind.eq_ignore_ascii_case("entity_clientside_model") {
                            asset.as_bytes().get(..14).is_some_and(|p| p.eq_ignore_ascii_case(b"npc_dota_hero_"))
                        } else {
                            false
                        }
                    });
                    if swaps_hero_body {
                        for &hero in &own.heroes {
                            body_swapped_heroes.insert(hero.to_ascii_lowercase());
                        }
                    }
                }
            }
        }
        for (idx, range, updated) in body_patches {
            self.edits[idx].content = splice(&self.edits[idx].content, vec![(range, updated)])?;
            self.expected[idx].blocks = None;
            self.expected[idx].marked.clear();
        }

        let by_source = bodies::build_by_source(&claimed, &bodies_placed);
        if !by_source.is_empty() {
            for edit in &mut self.edits {
                let Some(own) = before.item(&edit.id) else { continue };
                if !own.is_default() && !before.is_base(own) {
                    continue;
                }
                if let Some(updated) = rewrite_item_asset_refs(&edit.content, &by_source)? {
                    edit.content = updated;
                }
            }
        }

        let placed_targets: FxHashSet<String> = self
            .placed
            .iter()
            .chain(&bodies_placed)
            .map(|entry| resource::normal(&entry.at))
            .collect();
        let mut touched_heroes: Vec<&str> = Vec::new();
        let mut seen_touched: FxHashSet<String> = FxHashSet::default();
        for edit in &self.edits {
            let Some(own) = before.item(&edit.id) else { continue };
            for &hero in &own.heroes {
                let lower = hero.to_ascii_lowercase();
                if seen_touched.insert(lower) {
                    touched_heroes.push(hero);
                }
            }
        }
        let mut hero_body_models: FxHashMap<String, Option<String>> = FxHashMap::default();
        if !placed_targets.is_empty() {
            for &hero in &touched_heroes {
                let lower = hero.to_ascii_lowercase();
                if body_swapped_heroes.contains(&lower) {
                    continue;
                }
                let body = hero_model(hero).map(|path| resource::normal(&path));
                if body.as_deref().is_some_and(|path| placed_targets.contains(path)) {
                    body_swapped_heroes.insert(lower.clone());
                }
                hero_body_models.insert(lower, body);
            }
            let check_tiny = !body_swapped_heroes.contains("npc_dota_hero_tiny")
                && (seen_touched.contains("npc_dota_hero_tiny")
                    || placed_targets.iter().any(|target| target.starts_with("models/heroes/tiny/")));
            if check_tiny {
                for variant in [
                    "npc_dota_hero_tiny_variant_0",
                    "npc_dota_hero_tiny_variant_1",
                    "npc_dota_hero_tiny_variant_2",
                    "npc_dota_hero_tiny_variant_3",
                ] {
                    if let Some(body) = hero_model(variant)
                        && placed_targets.contains(&resource::normal(&body))
                    {
                        body_swapped_heroes.insert("npc_dota_hero_tiny".to_string());
                        break;
                    }
                }
            }
        }

        self.preload_models.clear();
        self.preload_particles.clear();
        let mut unplaced_by_hero: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for edit in &self.edits {
            let Some(own) = before.item(&edit.id) else { continue };
            if !own.is_default() || own.heroes.is_empty() || self.bare.contains(own.id) {
                continue;
            }
            let block = Block::document(&edit.content);
            for &key in MODEL_KEYS {
                let Some(written) = block.str(key).and_then(as_text) else { continue };
                let norm = resource::normal(written);
                if !norm.ends_with(".vmdl") || norm == EMPTY_MODEL {
                    continue;
                }
                if own
                    .block
                    .str(key)
                    .and_then(as_text)
                    .is_some_and(|orig| resource::normal_cow(orig).as_ref() == norm)
                {
                    continue;
                }
                if placed_targets.contains(&norm) || !exists(written) {
                    continue;
                }
                for &hero in &own.heroes {
                    unplaced_by_hero.entry(hero.to_ascii_lowercase()).or_default().push(norm.clone());
                }
            }
        }
        if !unplaced_by_hero.is_empty() {
            let mut hero_entries: Vec<(String, Vec<String>)> = unplaced_by_hero
                .into_iter()
                .map(|(hero, mut models)| {
                    models.sort();
                    models.dedup();
                    (hero, models)
                })
                .collect();
            hero_entries.sort_by(|(a, _), (b, _)| a.cmp(b));

            let to_pick = before.items_to_pick();
            let mut preload_edit_by_id: FxHashMap<String, usize> = self
                .edits
                .iter()
                .enumerate()
                .map(|(i, edit)| (edit.id.clone(), i))
                .collect();
            for (hero, models) in hero_entries {
                let vpcf = format!("{PRELOAD_PARTICLE_PREFIX}{}.vpcf", items::hero_short_name(&hero));
                if let Some((carrier_slot, carrier)) = select_preload_carrier(
                    before,
                    &hero,
                    &to_pick,
                    &preload_edit_by_id,
                    &self.dead_defaults,
                    &self.bare,
                ) {
                    if let Some(&idx) = preload_edit_by_id.get(carrier.id) {
                        let block = Block::document(&self.edits[idx].content);
                        if let Some(updated) = with_particle_create(&self.edits[idx].content, block, &vpcf) {
                            self.edits[idx].content = updated;
                            self.expected[idx].blocks = None;
                        }
                    } else {
                        let slice = before.src_slice(carrier.block);
                        if let Some(updated) = with_particle_create(slice, Block::document(slice), &vpcf) {
                            let idx = self.edits.len();
                            preload_edit_by_id.insert(carrier.id.to_string(), idx);
                            self.edits.push(ItemEdit {
                                id: carrier.id.to_string(),
                                range: carrier.block.start()..carrier.block.end(),
                                content: updated,
                            });
                            self.expected.push(Expected {
                                id: carrier.id.to_string(),
                                hero: Some(hero.clone()),
                                slot: carrier_slot.to_string(),
                                model: carrier.model.map(str::to_string),
                                marked: Vec::new(),
                                blocks: None,
                                sockets: None,
                            });
                        }
                    }
                    self.preload_particles.push((hero.clone(), vpcf, models.clone()));
                }
                self.preload_models.push((hero, models));
            }
        }

        self.skip_combine_edits.clear();
        if !body_swapped_heroes.is_empty() {
            for (idx, edit) in self.edits.iter_mut().enumerate() {
                let Some(own) = before.item(&edit.id) else { continue };
                if !own.heroes.iter().any(|h| hash::with_ascii_lower(h, |l| body_swapped_heroes.contains(l))) {
                    continue;
                }
                let block = Block::document(&edit.content);
                if let Some(updated) = with_skip_model_combine(&edit.content, block) {
                    edit.content = updated;
                    self.expected[idx].blocks = None;
                }
            }
        }
        if !body_swapped_heroes.is_empty() || !refit_untouched_ids.is_empty() || !by_source.is_empty() {
            let edited_ids: FxHashSet<&str> = self.edits.iter().map(|edit| edit.id.as_str()).collect();
            let edited_ranges: FxHashSet<usize> = self.edits.iter().map(|edit| edit.range.start).collect();
            for item in before.items() {
                if edited_ids.contains(item.id) || edited_ranges.contains(&item.block.start()) {
                    continue;
                }
                let is_refit = refit_untouched_ids.contains(item.id);
                let is_swapped_hero_item = !body_swapped_heroes.is_empty()
                    && (item.is_default() || item.has_prefab("wearable") || item.model.is_some())
                    && item.heroes.iter().any(|h| hash::with_ascii_lower(h, |l| body_swapped_heroes.contains(l)));
                let check_asset_refs = !by_source.is_empty()
                    && item.visuals().is_some()
                    && (item.is_default() || before.is_base(item) || is_swapped_hero_item);
                if !is_refit && !is_swapped_hero_item && !check_asset_refs {
                    continue;
                }
                let slice = before.src_slice(item.block);
                let ref_updated = if check_asset_refs {
                    rewrite_item_asset_refs(slice, &by_source)?
                } else {
                    None
                };
                if ref_updated.is_none() && !is_refit && !is_swapped_hero_item {
                    continue;
                }
                let current = ref_updated.as_deref().unwrap_or(slice);
                let content = with_skip_model_combine(current, Block::document(current)).or(ref_updated);
                if let Some(content) = content {
                    self.skip_combine_edits.push(ItemEdit {
                        id: item.id.to_string(),
                        range: item.block.start()..item.block.end(),
                        content,
                    });
                }
            }
        }

        let final_edit_by_id: FxHashMap<&str, usize> = self
            .edits
            .iter()
            .enumerate()
            .map(|(i, edit)| (edit.id.as_str(), i))
            .collect();
        let skip_edit_by_id: FxHashMap<&str, usize> = self
            .skip_combine_edits
            .iter()
            .enumerate()
            .map(|(i, edit)| (edit.id.as_str(), i))
            .collect();
        self.bodygroups.clear();
        self.hero_skins.clear();
        let mut sorted_touched: Vec<(String, &str)> = touched_heroes
            .into_iter()
            .map(|hero| (hero.to_ascii_lowercase(), hero))
            .collect();
        sorted_touched.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (hero_lower, hero_raw) in sorted_touched {
            let mut untouched_defs: Vec<&Item<'_>> = Vec::new();
            let mut edited_defs: Vec<(u8, usize, &Item<'_>)> = Vec::new();
            for (slot, default) in before.hero_slots(hero_raw) {
                if !items::persona_of(slot).is_empty()
                    || self.dead_defaults.contains(default.id)
                    || self.bare.contains(default.id)
                {
                    continue;
                }
                if let Some(&idx) = final_edit_by_id.get(default.id) {
                    edited_defs.push((edit_priority(default.id), self.edits[idx].range.start, default));
                } else {
                    untouched_defs.push(default);
                }
            }
            edited_defs.sort_unstable_by_key(|&(prio, start, _)| (prio, start));

            let mut raw_bgv: Vec<(String, String, u32)> = Vec::new();
            let mut active_skin: Option<u32> = None;
            let read_item_bytes = |default: &Item<'_>| -> &[u8] {
                if let Some(&idx) = final_edit_by_id.get(default.id) {
                    self.edits[idx].content.as_slice()
                } else if let Some(&idx) = skip_edit_by_id.get(default.id) {
                    self.skip_combine_edits[idx].content.as_slice()
                } else {
                    before.src_slice(default.block)
                }
            };
            for default in untouched_defs {
                collect_bodygroup_blocks(read_item_bytes(default), &mut raw_bgv);
            }
            for (_, _, default) in edited_defs {
                let bytes = read_item_bytes(default);
                collect_bodygroup_blocks(bytes, &mut raw_bgv);
                if let Some(skin) = active_hero_skin_in(bytes) {
                    active_skin = Some(skin);
                }
            }
            if !raw_bgv.is_empty() {
                let body_norm = hero_body_models
                    .entry(hero_lower.clone())
                    .or_insert_with(|| hero_model(hero_raw).map(|path| resource::normal(&path)));
                if let Some(body_norm) = body_norm.as_deref() {
                    let mut groups: Vec<(String, u32)> = Vec::new();
                    for (asset_norm, group, choice) in raw_bgv {
                        if asset_norm != body_norm {
                            continue;
                        }
                        if let Some(existing) = groups.iter_mut().find(|(name, _)| name.eq_ignore_ascii_case(&group)) {
                            existing.1 = choice;
                        } else {
                            groups.push((group, choice));
                        }
                    }
                    if !groups.is_empty() {
                        self.bodygroups.push((hero_lower.clone(), groups));
                    }
                }
            }
            if let Some(skin) = active_skin {
                self.hero_skins.push((hero_lower, skin));
            }
        }

        for change in &mut self.changes {
            if change.default_id.is_empty()
                || (change.hero.is_some()
                    && (items::effects_slot(&change.slot).is_some()
                        || change.slot.eq_ignore_ascii_case(super::HERO_EFFECT_SLOT)))
            {
                continue;
            }
            let Some(&idx) = final_edit_by_id.get(change.default_id.as_str()) else { continue };
            let mut files: Vec<String> = referenced_files(&self.edits[idx].content)
                .into_iter()
                .filter(|file| {
                    let norm = resource::normal_cow(file);
                    !placed_targets.contains(norm.as_ref()) && !norm.starts_with(PRELOAD_PARTICLE_PREFIX)
                })
                .collect();
            if let Some(model) = &change.model
                && !files.iter().any(|file| file == model)
            {
                files.push(model.clone());
                files.sort();
                files.dedup();
            }
            change.files = files;
        }
        Ok(bodies_placed)
    }
}

fn select_preload_carrier<'g, 'a>(
    game: &'g ItemsGame<'a>,
    hero: &str,
    to_pick: &HashMap<(String, String), usize>,
    rewritten_by_id: &FxHashMap<String, usize>,
    dead_defaults: &FxHashSet<String>,
    bare: &HashSet<String>,
) -> Option<(&'g str, &'g Item<'a>)> {
    let hero_lower = hero.to_ascii_lowercase();
    let mut best: Option<((u8, usize, u64), &'g str, &'g Item<'a>)> = None;
    for (slot, default) in game.hero_slots(hero) {
        if default.heroes.len() != 1
            || !items::persona_of(slot).is_empty()
            || dead_defaults.contains(default.id)
            || bare.contains(default.id)
        {
            continue;
        }
        let is_hero_base = slot.eq_ignore_ascii_case(HERO_BASE);
        if !is_hero_base && !carries_an_emblem(slot) {
            continue;
        }
        let is_ambient = slot.eq_ignore_ascii_case(AMBIENT_SLOT);
        let others = to_pick.get(&(hero_lower.clone(), slot.to_string())).copied().unwrap_or(0);
        let is_picked = rewritten_by_id.contains_key(default.id);
        let numeric_id = default.id.parse::<u64>().unwrap_or(u64::MAX);
        let tier: u8 = if is_hero_base && (is_picked || others == 0) {
            0
        } else if is_ambient && others == 0 {
            1
        } else if others == 0 {
            2
        } else if is_picked {
            3
        } else {
            4
        };
        let key = (tier, if tier == 4 { others } else { 0 }, numeric_id);
        if best.is_none_or(|(best_key, _, _)| key < best_key) {
            best = Some((key, slot, default));
        }
    }
    best.map(|(_, slot, default)| (slot, default))
}

fn collect_bodygroup_blocks(item_bytes: &[u8], out: &mut Vec<(String, String, u32)>) {
    let Some(visuals) = Block::document(item_bytes).block("visuals") else { return };
    for pair in visuals.pairs() {
        let Some(block) = pair.value.as_block() else { continue };
        if !block.str("type").is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"bodygroup_visibility")) {
            continue;
        }
        if !block.str("style").and_then(parse_number).is_none_or(|s| s == 0) {
            continue;
        }
        let Some(asset) = block.str("asset").and_then(as_text).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(group) = block.str("modifier").and_then(as_text).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(choice) = block.str("value").and_then(parse_number) else { continue };
        out.push((resource::normal(asset), group.to_string(), choice));
    }
}

fn active_hero_skin_in(item_bytes: &[u8]) -> Option<u32> {
    let visuals = Block::document(item_bytes).block("visuals")?;
    let mut found = None;
    for pair in visuals.pairs() {
        let Some(block) = pair.value.as_block() else { continue };
        if !block.str("type").is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"model_skin")) {
            continue;
        }
        if block.str("asset").is_some() || block.str("criteria").is_some() {
            continue;
        }
        if !block.str("style").and_then(parse_number).is_none_or(|s| s == 0) {
            continue;
        }
        if let Some(skin) = block.str("skin").and_then(parse_number)
            && skin > 0
        {
            found = Some(skin);
        }
    }
    found
}

fn rewrite_item_asset_refs(src: &[u8], by_source: &FxHashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if by_source.is_empty() {
        return Ok(None);
    }
    let block = Block::document(src);
    let Some(vis_pair) = block.pairs().find(|pair| is(pair.key, "visuals")) else {
        return Ok(None);
    };
    let Some(vis_block) = vis_pair.value.as_block() else {
        return Ok(None);
    };
    let Some(updated) = bodies::rewrite_asset_refs(src, &vis_pair, vis_block, by_source) else {
        return Ok(None);
    };
    splice(src, vec![(vis_pair.start..vis_pair.end, updated)]).map(Some)
}

#[cfg(test)]
pub(crate) fn ensure_skip_combine_for_heroes(before: &ItemsGame<'_>, patched: &mut Patched, heroes: &FxHashSet<String>) -> Result<()> {
    if heroes.is_empty() {
        return Ok(());
    }
    let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    {
        let after = ItemsGame::parse_fast(&patched.bytes)?;
        for item in after.items() {
            let matches_hero = (item.is_default() || item.has_prefab("wearable") || item.model.is_some())
                && item.heroes.iter().any(|h| hash::with_ascii_lower(h, |l| heroes.contains(l)));
            if !matches_hero {
                continue;
            }
            let slice = &patched.bytes[item.block.start()..item.block.end()];
            if let Some(content) = with_skip_model_combine(slice, Block::document(slice)) {
                edits.push((item.block.start()..item.block.end(), content));
            }
        }
    }
    if !edits.is_empty() {
        let bytes = splice(&patched.bytes, edits)?;
        let after = ItemsGame::parse_fast(&bytes)?;
        if after.items().len() != before.items().len() || after.raw_sets_len() != before.raw_sets_len() {
            return Err(Error::format("the edited item database", "the number of items or sets changed while adding skip_model_combine"));
        }
        patched.bytes = bytes;
    }
    Ok(())
}

pub fn place_models(before: &ItemsGame<'_>, patched: &mut Patched, exists: &dyn Fn(&str) -> bool) -> Result<()> {
    place_models_with(before, patched, &|_, _| true, exists)
}

pub fn place_models_with(
    before: &ItemsGame<'_>,
    patched: &mut Patched,
    live: &dyn Fn(&str, &str) -> bool,
    exists: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let (shared, _) = shared_and_dead_defaults(before, live);
    let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    let mut state = ModelPlacementState {
        shared: &shared,
        exists,
        placed_set: FxHashSet::default(),
        placed: Vec::new(),
        places: Vec::new(),
    };
    {
        let after = ItemsGame::parse_fast(&patched.bytes)?;
        let mut model_swaps: ModelSwaps = FxHashMap::default();
        for item in after.hero_default_item_iter() {
            collect_model_swaps(item.heroes.as_slice(), item.visuals(), &mut model_swaps);
        }
        for own in before.hero_default_item_iter() {
            let Some(rewritten) = after.item(own.id) else { continue };
            let hero_map = own
                .heroes
                .first()
                .and_then(|hero| hash::with_ascii_lower(hero, |lower| model_swaps.get(lower)));
            let is_edited = before.src_slice(own.block) != &patched.bytes[rewritten.block.start()..rewritten.block.end()];
            if !is_edited && hero_map.is_none() {
                continue;
            }
            let result = place_hero_item(
                before,
                own,
                &patched.bytes,
                rewritten.block,
                rewritten.visuals(),
                is_edited,
                patched.bare.contains(own.id),
                hero_map,
                &mut state,
            )?;
            edits.extend(result.edits);
        }
    }
    if edits.is_empty() && state.placed.is_empty() {
        return Ok(());
    }
    if !edits.is_empty() {
        let bytes = splice(&patched.bytes, edits)?;
        let wrong = |detail: String| Error::format("the edited item database", detail);
        let after = ItemsGame::parse_fast(&bytes)?;
        if after.items().len() != before.items().len() || after.raw_sets_len() != before.raw_sets_len() {
            return Err(wrong("the number of items or sets changed as models were put in place".to_string()));
        }
        for (id, key) in &state.places {
            let expected = before.item(id).and_then(|item| item.block.str(key));
            if after.item(id).and_then(|item| item.block.str(key)) != expected {
                return Err(wrong(format!("item {id} does not name its default model after placement")));
            }
        }
        patched.bytes = bytes;
    }
    patched.placed = state.placed;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn place_hero_item(
    before: &ItemsGame<'_>,
    own: &Item<'_>,
    src: &[u8],
    rewritten_block: Block<'_>,
    rewritten_vis: Option<Block<'_>>,
    can_edit: bool,
    is_bare: bool,
    hero_map: Option<&FxHashMap<String, String>>,
    state: &mut ModelPlacementState<'_>,
) -> Result<HeroItemPlacement> {
    let mut local_edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    let mut reverted_model: Option<String> = None;

    for &key in MODEL_KEYS {
        let own_at = own.block.str(key).and_then(as_text);
        let at_shared = own_at.is_some_and(|at| state.shared.contains(&resource::normal(at)));
        let Some(at) = own_at.filter(|_| !at_shared) else {
            if can_edit
                && let Some(written) = rewritten_block.str(key).and_then(as_text)
            {
                let resolved = resolve_model_swap(written, hero_map, state.exists);
                if resource::normal_cow(&resolved) != resource::normal_cow(written)
                    && let Some(pair) = rewritten_block.pairs().find(|pair| is(pair.key, key))
                {
                    local_edits.push((pair.start..pair.end, string_pair(key, resolved.as_bytes())));
                    if key == "model_player" {
                        reverted_model = Some(resolved);
                    }
                }
            }
            continue;
        };
        let at_path = resource::normal(at);
        match rewritten_block.str(key).and_then(as_text) {
            Some(written) => {
                let resolved = resolve_model_swap(written, hero_map, state.exists);
                let resolved_path = resource::normal_cow(&resolved);
                if at_path == resolved_path.as_ref() || !(state.exists)(&resolved) {
                    continue;
                }
                if !state.placed_set.insert(at_path.clone()) {
                    return Err(Error::Refused(format!("two picks would put their models where the game looks for {at}")));
                }
                if can_edit
                    && resource::normal_cow(written).as_ref() != at_path.as_str()
                    && let Some(pair) = rewritten_block.pairs().find(|pair| is(pair.key, key))
                {
                    local_edits.push((pair.start..pair.end, string_pair(key, at.as_bytes())));
                    state.places.push((own.id.to_string(), key));
                    if key == "model_player" {
                        reverted_model = Some(at.to_string());
                    }
                }
                state.placed.push(Placed { at: at.to_string(), model: resolved });
            }
            None => {
                if (is_bare || (can_edit && key == "model_player"))
                    && (state.exists)(EMPTY_MODEL)
                    && !state.placed_set.contains(&at_path)
                {
                    state.placed_set.insert(at_path);
                    state.placed.push(Placed { at: at.to_string(), model: EMPTY_MODEL.to_string() });
                }
            }
        }
    }

    let mut stripped_vis = false;
    if can_edit {
        let own_vis = own.visuals().map(|b| before.src_slice(b));
        let new_vis = rewritten_vis.map(|b| &src[b.start()..b.end()]);
        if own_vis != new_vis {
            stripped_vis = reconcile_hero_visuals(own, src, rewritten_block, state, &mut local_edits);
        }
    }

    Ok(HeroItemPlacement { edits: local_edits, reverted_model, stripped_vis })
}

fn reconcile_hero_visuals(
    own: &Item<'_>,
    src: &[u8],
    rewritten_block: Block<'_>,
    state: &mut ModelPlacementState<'_>,
    edits: &mut Vec<(Range<usize>, Vec<u8>)>,
) -> bool {
    let own_aw: Vec<&str> = additional_wearables(own);
    let own_particles: Vec<(String, String)> = own
        .visuals()
        .into_iter()
        .flat_map(|v| v.pairs())
        .filter_map(|p| p.value.as_block())
        .filter(|b| b.str("type").is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"particle")))
        .filter_map(|b| {
            let a = resource::normal(as_text(b.str("asset")?)?);
            let m = resource::normal(as_text(b.str("modifier")?)?);
            Some((a, m))
        })
        .collect();
    let own_model_norm = own.block.str("model_player").and_then(as_text).map(resource::normal);
    let is_rubick = own.heroes.len() == 1 && own.heroes[0].eq_ignore_ascii_case("npc_dota_hero_rubick");
    let mut aw_used = 0usize;
    let mut stripped_vis = false;

    if let Some(vis_pair) = rewritten_block.pairs().find(|pair| is(pair.key, "visuals"))
        && let Some(vis_block) = vis_pair.value.as_block()
    {
        let mut new_parts: Vec<Cow<'_, [u8]>> = Vec::new();
        let mut vis_changed = false;
        for pair in vis_block.pairs() {
            let Some(block) = pair.value.as_block() else {
                new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
                continue;
            };
            if is(pair.key, "styles") {
                let mut style_parts: Vec<Cow<'_, [u8]>> = Vec::new();
                let mut styles_changed = false;
                for style_pair in block.pairs() {
                    if let Some(style_block) = style_pair.value.as_block()
                        && let Some(style_model) = style_block.str("model_player").and_then(as_text)
                        && resource::normal_cow(style_model).ends_with(".vmdl")
                        && own_model_norm.as_deref() != Some(resource::normal_cow(style_model).as_ref())
                    {
                        style_parts.push(Cow::Owned(without_key(src, &style_pair, style_block, "model_player")));
                        styles_changed = true;
                        continue;
                    }
                    style_parts.push(Cow::Borrowed(&src[style_pair.start..style_pair.end]));
                }
                if styles_changed {
                    new_parts.push(Cow::Owned(rewrite_pair(src, &pair, block, &style_parts)));
                    vis_changed = true;
                } else {
                    new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
                }
                continue;
            }
            let kind = block.str("type");
            if is_rubick
                && kind.is_some_and(|k| {
                    k.eq_ignore_ascii_case(b"entity_model")
                        || k.eq_ignore_ascii_case(b"entity_clientside_model")
                        || k.eq_ignore_ascii_case(b"hero_model_change")
                })
            {
                let keep = block
                    .str("asset")
                    .and_then(as_text)
                    .map(str::trim)
                    .is_some_and(|asset| {
                        asset.eq_ignore_ascii_case("npc_dota_hero_rubick")
                            || asset.eq_ignore_ascii_case("npc_dota_loadout_generic")
                            || resource::normal_cow(asset).starts_with("models/heroes/rubick/")
                    });
                if !keep {
                    vis_changed = true;
                    stripped_vis = true;
                    continue;
                }
            }
            if kind.is_some_and(|k| k.eq_ignore_ascii_case(b"model"))
                && block.str("asset").and_then(as_text).is_some_and(|a| resource::normal_cow(a).ends_with(".vmdl"))
            {
                vis_changed = true;
                stripped_vis = true;
                continue;
            }
            if kind.is_some_and(|k| k.eq_ignore_ascii_case(b"additional_wearable")) {
                let style_zero = block.str("style").and_then(parse_number).is_none_or(|s| s == 0);
                if !style_zero {
                    vis_changed = true;
                    stripped_vis = true;
                    continue;
                }
                let Some(model_aw) = block.str("asset").and_then(as_text) else {
                    vis_changed = true;
                    stripped_vis = true;
                    continue;
                };
                if let Some(&at_aw) = own_aw.get(aw_used) {
                    aw_used += 1;
                    let at_path = resource::normal(at_aw);
                    let model_path = resource::normal_cow(model_aw);
                    if at_path == model_path.as_ref() {
                        new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
                    } else if !state.shared.contains(&at_path) && (state.exists)(model_aw) && state.placed_set.insert(at_path) {
                        state.placed.push(Placed { at: at_aw.to_string(), model: model_aw.to_string() });
                        new_parts.push(Cow::Owned(replace_key(src, &pair, block, "asset", at_aw.as_bytes())));
                        vis_changed = true;
                    } else {
                        vis_changed = true;
                        stripped_vis = true;
                    }
                } else {
                    vis_changed = true;
                    stripped_vis = true;
                }
                continue;
            }
            if kind.is_some_and(|k| k.trim_ascii().eq_ignore_ascii_case(b"particle"))
                && let Some(asset) = block.str("asset").and_then(as_text).map(str::trim)
                && let Some(modifier) = block.str("modifier").and_then(as_text).map(str::trim)
                && !asset.is_empty()
                && resource::normal_cow(modifier).ends_with(".vpcf")
            {
                let asset_norm = resource::normal_cow(asset);
                let mod_norm = resource::normal_cow(modifier);
                let already_vanilla = own_particles
                    .iter()
                    .any(|(a, m)| a == asset_norm.as_ref() && m == mod_norm.as_ref());
                if !already_vanilla && !(state.exists)(modifier) {
                    vis_changed = true;
                    stripped_vis = true;
                    continue;
                }
            }
            new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
        }
        if vis_changed {
            edits.push((vis_pair.start..vis_pair.end, rewrite_pair(src, &vis_pair, vis_block, &new_parts)));
        }
    }
    for &at_aw in own_aw.iter().skip(aw_used) {
        let at_path = resource::normal(at_aw);
        if !state.shared.contains(&at_path) && (state.exists)(EMPTY_MODEL) && state.placed_set.insert(at_path) {
            state.placed.push(Placed { at: at_aw.to_string(), model: EMPTY_MODEL.to_string() });
        }
    }
    stripped_vis
}

fn collect_model_swaps(heroes: &[&str], visuals: Option<Block<'_>>, by_hero: &mut ModelSwaps) {
    let Some(visuals) = visuals else { return };
    let mut swaps = Vec::new();
    for pair in visuals.pairs() {
        let Some(b) = pair.value.as_block() else { continue };
        if b.str("type").is_some_and(|t| t.eq_ignore_ascii_case(b"model"))
            && b.str("style").and_then(parse_number).is_none_or(|s| s == 0)
        {
            swaps.push(b);
        }
    }
    if swaps.is_empty() {
        return;
    }
    for &hero in heroes {
        let map = by_hero.entry(hero.to_ascii_lowercase()).or_default();
        for b in &swaps {
            let (Some(asset), Some(modifier)) = (b.str("asset").and_then(as_text), b.str("modifier").and_then(as_text)) else {
                continue;
            };
            let asset = resource::normal(asset);
            let modifier = modifier.trim();
            if asset.ends_with(".vmdl") && !modifier.is_empty() {
                map.entry(asset).or_insert_with(|| modifier.to_string());
            }
        }
    }
}

fn resolve_model_swap(initial: &str, hero_map: Option<&FxHashMap<String, String>>, exists: &dyn Fn(&str) -> bool) -> String {
    let mut current = initial.to_string();
    if let Some(map) = hero_map {
        for _ in 0..4 {
            let norm = resource::normal_cow(&current);
            let Some(next) = map.get(norm.as_ref()) else { break };
            if resource::normal_cow(next).as_ref() == norm.as_ref() || !exists(next) {
                break;
            }
            current = next.clone();
        }
    }
    current
}

fn additional_wearables<'a>(item: &Item<'a>) -> Vec<&'a str> {
    item.visuals_of_type("additional_wearable", false)
        .into_iter()
        .filter_map(|block| block.str("asset").and_then(as_text))
        .filter(|path| !path.is_empty())
        .collect()
}

pub(super) fn shared_and_dead_defaults(
    game: &ItemsGame<'_>,
    live: &dyn Fn(&str, &str) -> bool,
) -> (FxHashSet<String>, FxHashSet<String>) {
    let mut seen: FxHashSet<String> = FxHashSet::with_capacity_and_hasher(1536, FxBuildHasher);
    let mut shared: FxHashSet<String> = FxHashSet::default();
    let mut dead: FxHashSet<String> = FxHashSet::default();
    for item in game.default_item_iter() {
        if !item.heroes.is_empty()
            && let Some(slot) = game.slot(item)
            && !item.heroes.iter().any(|hero| live(hero, &slot))
        {
            dead.insert(item.id.to_string());
            continue;
        }
        let mut seen_keys = [false; 4];
        for pair in item.block.pairs() {
            let Some(raw) = pair.value.as_str() else { continue };
            let slot = if !seen_keys[0] && is(pair.key, MODEL_KEYS[0]) {
                0
            } else if !seen_keys[1] && is(pair.key, MODEL_KEYS[1]) {
                1
            } else if !seen_keys[2] && is(pair.key, MODEL_KEYS[2]) {
                2
            } else if !seen_keys[3] && is(pair.key, MODEL_KEYS[3]) {
                3
            } else {
                continue;
            };
            seen_keys[slot] = true;
            if let Some(model) = as_text(raw) {
                let norm = resource::normal(model);
                if !seen.insert(norm.clone()) {
                    shared.insert(norm);
                }
            }
        }
    }
    (shared, dead)
}
