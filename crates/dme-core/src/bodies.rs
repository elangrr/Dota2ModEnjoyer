use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::Range;

use crate::apply::{self, Patched, Placed};
use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::items::{Item, ItemsGame};
use crate::kv::{Block, Pair};
use crate::resource;
use crate::vpk::{Archive, Entry, OpenFiles};

pub(crate) mod ambient;
pub(crate) mod courier;
mod vmdl;
pub use vmdl::{build_preload_vpcf, patch_vmdl_data};

const HEROES_MODELS: &str = "models/heroes/";
const RUBICK_HERO: &str = "npc_dota_hero_rubick";
const RUBICK_MODELS: &str = "models/heroes/rubick/";
const HERO_PARTICLE_MODELS: &str = "particles/models/heroes/";
const GAMEPLAY_MODELS: &str = "models/props_gameplay/";
const CREEP_MODELS: &str = "models/creeps/";
const STRUCTURE_MODELS: &str = "models/props_structures/";
const DONKEY_RADIANT: &str = "models/props_gameplay/donkey.vmdl";
const DONKEY_DIRE: &str = "models/props_gameplay/donkey_dire.vmdl";
const DONKEY_FLY_RADIANT: &str = "models/props_gameplay/donkey_wings.vmdl";
const DONKEY_FLY_DIRE: &str = "models/props_gameplay/donkey_dire_wings.vmdl";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub from: String,
    pub model: String,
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

fn item_swaps(item: &Item<'_>) -> Vec<Swap> {
    swaps_in(item, false)
}

pub fn all_swaps(item: &Item<'_>) -> Vec<Swap> {
    swaps_in(item, true)
}

fn swaps_in(item: &Item<'_>, every_style: bool) -> Vec<Swap> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
    let rubick = is_rubick_item(item);
    let of_hero = item.visuals_of_type("entity_model", every_style).into_iter().filter(|block| block.str("asset").is_some_and(|asset| asset.starts_with(b"npc_dota_hero_")));
    let of_form = item.visuals_of_type("hero_model_change", every_style);
    let mut found: Vec<Swap> = Vec::new();
    let swaps = of_hero
        .chain(of_form)
        .filter_map(|block| Some(Swap { from: text(block.str("asset")?), model: text(block.str("modifier")?) }))
        .filter(|swap| !swap.from.is_empty() && !swap.model.is_empty() && (!rubick || is_rubick_own_target(&swap.from)));
    for swap in swaps {
        if !found.contains(&swap) {
            found.push(swap);
        }
    }
    found
}

fn is_hero_asset(asset: &str) -> bool {
    asset.as_bytes().get(..14).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"npc_dota_hero_"))
}

fn is_rubick_item(item: &Item<'_>) -> bool {
    item.heroes.iter().any(|h| h.eq_ignore_ascii_case(RUBICK_HERO))
}

fn is_rubick_own_target(asset: &str) -> bool {
    asset.eq_ignore_ascii_case(RUBICK_HERO) || resource::normal_cow(asset).starts_with(RUBICK_MODELS)
}

pub(crate) struct RewriteCtx<'a> {
    pub claimed: &'a mut FxHashMap<String, String>,
    pub placed: &'a mut Vec<Placed>,
    pub hero_model: &'a dyn Fn(&str) -> Option<String>,
    pub unit_model: &'a dyn Fn(&str) -> Option<String>,
    pub exists: &'a dyn Fn(&str) -> bool,
}

fn lookup_unit_model(asset: &str, unit_model: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(found) = unit_model(asset) {
        return Some(found);
    }
    let lower = asset.trim().to_ascii_lowercase();
    let try_lanes = |name: &str| {
        unit_model(name).or_else(|| {
            ["_top", "_mid", "_bot"]
                .into_iter()
                .find_map(|lane| name.strip_suffix(lane).and_then(unit_model))
        })
    };
    if let Some(found) = try_lanes(&lower) {
        return Some(found);
    }
    if lower.starts_with("dota_") {
        return try_lanes(&format!("npc_{lower}"));
    }
    if let Some(without_npc) = lower.strip_prefix("npc_") {
        return try_lanes(without_npc);
    }
    None
}

fn resolve_target(
    kind: &str,
    asset: &str,
    is_hero: bool,
    is_world_courier: bool,
    hero_model: &dyn Fn(&str) -> Option<String>,
    unit_model: &dyn Fn(&str) -> Option<String>,
) -> std::result::Result<String, &'static str> {
    match kind {
        "entity_model" | "entity_clientside_model" if !asset.is_empty() => {
            let at = if is_hero_asset(asset) {
                hash::with_ascii_lower(asset, hero_model).ok_or("the hero's own file names no body")?
            } else if resource::normal_cow(asset).ends_with(".vmdl") {
                asset.to_string()
            } else {
                lookup_unit_model(asset, unit_model).ok_or("the unit has no known default model")?
            };
            let norm = resource::normal_cow(&at);
            let allowed = if is_hero {
                norm.starts_with(HEROES_MODELS) || norm.starts_with(HERO_PARTICLE_MODELS)
            } else {
                norm.starts_with(GAMEPLAY_MODELS)
                    || norm.starts_with(CREEP_MODELS)
                    || norm.starts_with(STRUCTURE_MODELS)
                    || norm.starts_with(HEROES_MODELS)
            };
            if allowed { Ok(at) } else { Err("what it swaps is not a hero's own model") }
        }
        "hero_model_change" if is_hero && !asset.is_empty() => {
            let norm = resource::normal_cow(asset);
            if norm.starts_with(HEROES_MODELS) {
                Ok(asset.to_string())
            } else {
                Err("what it swaps is not a hero's own model")
            }
        }
        "courier" | "courier_flying" if is_world_courier => {
            let flying = kind == "courier_flying";
            let (rad, dire) = if flying { (DONKEY_FLY_RADIANT, DONKEY_FLY_DIRE) } else { (DONKEY_RADIANT, DONKEY_DIRE) };
            Ok(if asset.eq_ignore_ascii_case("dire") { dire } else { rad }.to_string())
        }
        _ => Err("what it swaps is not a hero's own model"),
    }
}

pub fn placements(swaps: &[Swap], hero_model: &dyn Fn(&str) -> Option<String>, exists: &dyn Fn(&str) -> bool, taken: &[Placed]) -> (Vec<Placed>, Vec<(Swap, &'static str)>) {
    let mut placed: Vec<Placed> = Vec::new();
    let mut left = Vec::new();
    let mut claimed: FxHashMap<String, String> = FxHashMap::with_capacity_and_hasher(taken.len() + swaps.len(), FxBuildHasher);
    for entry in taken {
        claimed.insert(resource::normal(&entry.at), resource::normal(&entry.model));
    }
    for swap in swaps {
        let kind = if is_hero_asset(&swap.from) {
            "entity_model"
        } else {
            "hero_model_change"
        };
        let at = match resolve_target(kind, &swap.from, true, false, hero_model, &|_| None) {
            Ok(at) => at,
            Err(why) => {
                left.push((swap.clone(), why));
                continue;
            }
        };
        let (at_path, model_path) = (resource::normal(&at), resource::normal(&swap.model));
        if at_path == model_path {
            left.push((swap.clone(), "it swaps the model for itself"));
        } else if !exists(&swap.model) {
            left.push((swap.clone(), "the game does not have the item's model"));
        } else if let std::collections::hash_map::Entry::Vacant(entry) = claimed.entry(at_path) {
            entry.insert(model_path);
            placed.push(Placed { at, model: swap.model.clone() });
        } else {
            left.push((swap.clone(), "another pick puts a model there already"));
        }
    }
    (placed, left)
}

pub fn place_all(
    before: &ItemsGame<'_>,
    patched: &mut Patched,
    hero_model: &dyn Fn(&str) -> Option<String>,
    unit_model: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<Vec<Placed>> {
    let mut placed: Vec<Placed> = Vec::new();
    let mut claimed: FxHashMap<String, String> = FxHashMap::with_capacity_and_hasher(patched.placed.len() + 16, FxBuildHasher);
    for entry in &patched.placed {
        claimed.insert(resource::normal(&entry.at), resource::normal(&entry.model));
    }
    let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    {
        let after = ItemsGame::parse_fast(&patched.bytes)?;
        let mut ctx = RewriteCtx { claimed: &mut claimed, placed: &mut placed, hero_model, unit_model, exists };
        let mut defaults: Vec<(&Item<'_>, Pair<'_>, Block<'_>)> = Vec::new();
        for own in before.items().iter().filter(|item| item.is_default() || before.is_base(item)) {
            let Some(rewritten) = after.item(own.id) else { continue };
            let own_vis = own.visuals().map(|b| before.src_slice(b));
            let new_vis = rewritten.visuals().map(|b| &patched.bytes[b.start()..b.end()]);
            if own_vis == new_vis {
                continue;
            }
            let Some(vis_pair) = rewritten.block.pairs().find(|pair| pair.key.eq_ignore_ascii_case(b"visuals")) else {
                continue;
            };
            let Some(vis_block) = vis_pair.value.as_block() else { continue };
            defaults.push((own, vis_pair, vis_block));
        }
        let has_model_swap = |vis: Block<'_>| {
            vis.pairs().filter_map(|p| p.value.as_block()).any(|b| {
                b.str("type").and_then(apply::as_text).is_some_and(|k| {
                    k.eq_ignore_ascii_case("entity_model")
                        || k.eq_ignore_ascii_case("entity_clientside_model")
                        || k.eq_ignore_ascii_case("hero_model_change")
                })
            })
        };
        for idx in 0..defaults.len() {
            let own = defaults[idx].0;
            if !before.slot(own).is_some_and(|slot| slot.eq_ignore_ascii_case("hero_base")) || own.heroes.is_empty() {
                continue;
            }
            let earlier = (0..idx).find(|&prev| {
                let (prev_item, _, prev_vis) = defaults[prev];
                !before.slot(prev_item).is_some_and(|slot| slot.eq_ignore_ascii_case("hero_base"))
                    && prev_item
                        .heroes
                        .iter()
                        .any(|h| own.heroes.iter().any(|oh| oh.eq_ignore_ascii_case(h)))
                    && has_model_swap(prev_vis)
            });
            if let Some(target) = earlier {
                defaults[target..=idx].rotate_right(1);
            }
        }
        for (own, vis_pair, vis_block) in defaults {
            let is_world_courier = own.heroes.is_empty() && before.world_slot(own).as_deref() == Some("courier");
            if let Some(updated) = rewrite_visuals(&patched.bytes, own, &vis_pair, vis_block, is_world_courier, &mut ctx) {
                edits.push((vis_pair.start..vis_pair.end, updated));
            }
        }
    }
    if !edits.is_empty() {
        edits.sort_by_key(|(range, _)| range.start);
        let bytes = apply::splice(&patched.bytes, edits)?;
        let after = ItemsGame::parse_fast(&bytes)?;
        if after.items().len() != before.items().len() || after.raw_sets_len() != before.raw_sets_len() {
            return Err(Error::format("the edited item database", "the number of items or sets changed as bodies were put in place"));
        }
        patched.bytes = bytes;
    }
    let by_source = build_by_source(&claimed, &placed);
    if !by_source.is_empty() {
        let mut ref_edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
        {
            let after = ItemsGame::parse_fast(&patched.bytes)?;
            for own in before.items().iter().filter(|item| item.is_default() || before.is_base(item)) {
                let Some(rewritten) = after.item(own.id) else { continue };
                let Some(vis_pair) = rewritten.block.pairs().find(|pair| pair.key.eq_ignore_ascii_case(b"visuals")) else {
                    continue;
                };
                let Some(vis_block) = vis_pair.value.as_block() else { continue };
                if let Some(updated) = rewrite_asset_refs(&patched.bytes, &vis_pair, vis_block, &by_source) {
                    ref_edits.push((vis_pair.start..vis_pair.end, updated));
                }
            }
        }
        if !ref_edits.is_empty() {
            let bytes = apply::splice(&patched.bytes, ref_edits)?;
            let after = ItemsGame::parse_fast(&bytes)?;
            if after.items().len() != before.items().len() || after.raw_sets_len() != before.raw_sets_len() {
                return Err(Error::format("the edited item database", "the number of items or sets changed as body asset references were rewritten"));
            }
            patched.bytes = bytes;
        }
    }
    Ok(placed)
}

pub(crate) fn build_by_source(
    claimed: &FxHashMap<String, String>,
    placed: &[Placed],
) -> FxHashMap<String, String> {
    let mut by_source: FxHashMap<String, String> = FxHashMap::with_capacity_and_hasher(claimed.len(), FxBuildHasher);
    for entry in placed {
        let src = resource::normal(&entry.model);
        if src == apply::EMPTY_MODEL {
            continue;
        }
        by_source.entry(src).or_insert_with(|| entry.at.clone());
    }
    for (at_norm, src_norm) in claimed {
        if src_norm == apply::EMPTY_MODEL {
            continue;
        }
        by_source.entry(src_norm.clone()).or_insert_with(|| at_norm.clone());
    }
    by_source
}

pub(crate) fn rewrite_asset_refs(
    src: &[u8],
    vis_pair: &Pair<'_>,
    vis_block: Block<'_>,
    by_source: &FxHashMap<String, String>,
) -> Option<Vec<u8>> {
    if by_source.is_empty() {
        return None;
    }
    let mut new_parts: Vec<Cow<'_, [u8]>> = Vec::new();
    let mut changed = false;
    for pair in vis_block.pairs() {
        if let Some(block) = pair.value.as_block()
            && let Some(kind) = block.str("type").and_then(apply::as_text)
            && (kind.eq_ignore_ascii_case("bodygroup_visibility") || kind.eq_ignore_ascii_case("default_idle_expression"))
            && let Some(asset) = block.str("asset").and_then(apply::as_text).map(str::trim)
        {
            let asset_norm = resource::normal_cow(asset);
            if asset_norm.ends_with(".vmdl")
                && let Some(target) = by_source.get(asset_norm.as_ref())
                && resource::normal_cow(target).as_ref() != asset_norm.as_ref()
            {
                new_parts.push(Cow::Owned(apply::replace_key(src, &pair, block, "asset", target.as_bytes())));
                changed = true;
                continue;
            }
        }
        new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
    }
    changed.then(|| apply::rewrite_pair(src, vis_pair, vis_block, &new_parts))
}

fn replace_modifier(src: &[u8], pair: &Pair<'_>, block: Block<'_>, new_modifier: &[u8], strip_replace_animations: bool) -> Vec<u8> {
    if !strip_replace_animations || block.get("replace_animations").is_none() {
        return apply::replace_key(src, pair, block, "modifier", new_modifier);
    }
    let parts: Vec<Cow<'_, [u8]>> = block
        .pairs()
        .filter(|inner| !inner.key.eq_ignore_ascii_case(b"replace_animations"))
        .map(|inner| {
            if inner.key.eq_ignore_ascii_case(b"modifier") {
                Cow::Owned([b"\"modifier\"\t\t\"", new_modifier, b"\""].concat())
            } else {
                Cow::Borrowed(&src[inner.start..inner.end])
            }
        })
        .collect();
    apply::rewrite_pair(src, pair, block, &parts)
}

pub(crate) fn rewrite_visuals(
    src: &[u8],
    own: &Item<'_>,
    vis_pair: &Pair<'_>,
    vis_block: Block<'_>,
    is_world_courier: bool,
    ctx: &mut RewriteCtx<'_>,
) -> Option<Vec<u8>> {
    let own_blocks: Vec<(String, String, String)> = own
        .visuals()
        .into_iter()
        .flat_map(|v| v.pairs())
        .filter_map(|p| p.value.as_block())
        .filter_map(|b| {
            let k = apply::as_text(b.str("type")?)?.to_ascii_lowercase();
            let a = b.str("asset").and_then(apply::as_text).unwrap_or("").trim().to_ascii_lowercase();
            let m = b.str("modifier").and_then(apply::as_text).map(resource::normal).unwrap_or_default();
            Some((k, a, m))
        })
        .collect();

    let is_hero = !own.heroes.is_empty();
    let is_world = own.heroes.is_empty();
    let is_rubick = is_rubick_item(own);

    let mut new_parts: Vec<Cow<'_, [u8]>> = Vec::new();
    let mut vis_changed = false;
    let mut has_vmdl_asset_ref = false;

    enum Outcome {
        Keep,
        Rewrite(String),
        Strip,
    }

    for pair in vis_block.pairs() {
        let Some(block) = pair.value.as_block() else {
            new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
            continue;
        };
        let style_zero = block
            .str("style")
            .and_then(apply::as_text)
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_none_or(|s| s == 0);
        let kind = block.str("type").and_then(apply::as_text).map(str::to_ascii_lowercase);
        let asset = block.str("asset").and_then(apply::as_text).map(str::trim).unwrap_or("");
        let modifier = block.str("modifier").and_then(apply::as_text).map(str::trim).unwrap_or("");
        let kind_str = kind.as_deref().unwrap_or("");

        if is_world && matches!(kind_str, "additional_wearable" | "model") && resource::normal_cow(asset).ends_with(".vmdl") {
            let already_vanilla = own_blocks.iter().any(|(k, a, _)| k == kind_str && a.eq_ignore_ascii_case(asset));
            if !already_vanilla {
                vis_changed = true;
                continue;
            }
        }

        if matches!(kind_str, "bodygroup_visibility" | "default_idle_expression") {
            if resource::normal_cow(asset).ends_with(".vmdl") {
                has_vmdl_asset_ref = true;
            }
            new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
            continue;
        }

        if is_world && kind_str == "pet" && asset.starts_with("models/pets/poogie/") && asset.ends_with(".vmdl") {
            let base = "models/pets/poogie/poogie.vmdl";
            if asset != base && (ctx.exists)(asset) && (ctx.exists)(base) {
                claim_model(ctx.claimed, ctx.placed, ctx.exists, base, asset);
            }
        }
        if modifier.is_empty() {
            if matches!(kind_str, "entity_model" | "entity_clientside_model") && resource::normal_cow(asset).ends_with(".vmdl") {
                let already_vanilla = own_blocks.iter().any(|(k, a, m)| k == kind_str && a.eq_ignore_ascii_case(asset) && m.is_empty());
                if !already_vanilla {
                    vis_changed = true;
                    continue;
                }
            }
            new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
            continue;
        }
        let modifier_norm = resource::normal_cow(modifier);
        let already_vanilla = own_blocks.iter().any(|(k, a, m)| k == kind_str && a.eq_ignore_ascii_case(asset) && m == modifier_norm.as_ref());
        if already_vanilla {
            new_parts.push(Cow::Borrowed(&src[pair.start..pair.end]));
            continue;
        }

        let is_model_swap = matches!(kind_str, "entity_model" | "entity_clientside_model" | "hero_model_change" | "courier" | "courier_flying");
        let outcome = if !is_model_swap || asset.eq_ignore_ascii_case("npc_dota_loadout_generic") {
            Outcome::Keep
        } else if !style_zero {
            if modifier_norm.ends_with(".vmdl") { Outcome::Strip } else { Outcome::Keep }
        } else if is_world && kind_str == "entity_clientside_model"
            && modifier_norm.starts_with("models/mh_monsters/") && modifier_norm.ends_with(".vmdl")
            && !asset.is_empty() && (ctx.exists)(modifier)
            && vis_block.pairs().filter_map(|p| p.value.as_block()).any(|event| {
                event.str("type") == Some(b"gameevent_ancient_animation")
                    && event.block("random_clientside_model_assets").and_then(|names| names.str(asset)) == Some(b"1")
            })
        {
            Outcome::Keep
        } else if is_hero
            && matches!(kind_str, "entity_model" | "entity_clientside_model")
            && upgrade_placed_body(ctx.claimed, ctx.placed, ctx.exists, asset, modifier, is_rubick)
        {
            Outcome::Strip
        } else if is_rubick && !is_rubick_own_target(asset) {
            Outcome::Strip
        } else if let Ok(at) = resolve_target(kind_str, asset, is_hero, is_world_courier, ctx.hero_model, ctx.unit_model) {
            if matches!(kind_str, "courier" | "courier_flying")
                && !asset.eq_ignore_ascii_case("radiant")
                && !asset.eq_ignore_ascii_case("dire")
            {
                let dire = if kind_str == "courier_flying" { DONKEY_FLY_DIRE } else { DONKEY_DIRE };
                let _ = claim_model(ctx.claimed, ctx.placed, ctx.exists, dire, modifier);
            }
            let at_norm = resource::normal_cow(&at);
            if at_norm.as_ref() == modifier_norm.as_ref() {
                Outcome::Keep
            } else if (ctx.exists)(modifier) && (claim_model(ctx.claimed, ctx.placed, ctx.exists, &at, modifier) || ctx.claimed.contains_key(at_norm.as_ref())) {
                Outcome::Rewrite(at)
            } else if modifier_norm.ends_with(".vmdl") {
                Outcome::Strip
            } else {
                Outcome::Keep
            }
        } else if modifier_norm.ends_with(".vmdl") {
            Outcome::Strip
        } else {
            Outcome::Keep
        };

        match outcome {
            Outcome::Keep => new_parts.push(Cow::Borrowed(&src[pair.start..pair.end])),
            Outcome::Rewrite(at) => {
                let strip_replace_animations = kind_str == "entity_clientside_model";
                new_parts.push(Cow::Owned(replace_modifier(src, &pair, block, at.as_bytes(), strip_replace_animations)));
                vis_changed = true;
            }
            Outcome::Strip => {
                vis_changed = true;
            }
        }
    }

    if has_vmdl_asset_ref {
        let by_source = build_by_source(ctx.claimed, ctx.placed);
        if !by_source.is_empty() {
            for part in &mut new_parts {
                let bytes = part.as_ref();
                let Some(pair) = Block::document(bytes).pairs().next() else { continue };
                let Some(block) = pair.value.as_block() else { continue };
                let Some(kind) = block.str("type").and_then(apply::as_text) else { continue };
                if !kind.eq_ignore_ascii_case("bodygroup_visibility") && !kind.eq_ignore_ascii_case("default_idle_expression") {
                    continue;
                }
                let Some(asset) = block.str("asset").and_then(apply::as_text).map(str::trim) else { continue };
                let asset_norm = resource::normal_cow(asset);
                if asset_norm.ends_with(".vmdl")
                    && let Some(target) = by_source.get(asset_norm.as_ref())
                    && resource::normal_cow(target).as_ref() != asset_norm.as_ref()
                {
                    *part = Cow::Owned(apply::replace_key(bytes, &pair, block, "asset", target.as_bytes()));
                    vis_changed = true;
                }
            }
        }
    }

    vis_changed.then(|| apply::rewrite_pair(src, vis_pair, vis_block, &new_parts))
}

fn claim_model(
    claimed: &mut FxHashMap<String, String>,
    placed: &mut Vec<Placed>,
    exists: &dyn Fn(&str) -> bool,
    at: &str,
    model: &str,
) -> bool {
    let (at_norm, model_norm) = (resource::normal(at), resource::normal(model));
    if at_norm == model_norm || !exists(model) {
        return false;
    }
    match claimed.get(&at_norm) {
        Some(prev) if *prev == model_norm => true,
        Some(_) => false,
        None => {
            claimed.insert(at_norm, model_norm);
            placed.push(Placed { at: at.to_string(), model: model.to_string() });
            true
        }
    }
}

fn upgrade_placed_body(
    claimed: &mut FxHashMap<String, String>,
    placed: &mut Vec<Placed>,
    exists: &dyn Fn(&str) -> bool,
    asset: &str,
    modifier: &str,
    rubick_only: bool,
) -> bool {
    let asset_norm = resource::normal_cow(asset);
    if !asset_norm.ends_with(".vmdl")
        || asset_norm.as_ref() == apply::EMPTY_MODEL
        || asset_norm.starts_with(HEROES_MODELS)
        || asset_norm.starts_with(HERO_PARTICLE_MODELS)
    {
        return false;
    }
    let modifier_norm = resource::normal_cow(modifier);
    if !modifier_norm.ends_with(".vmdl") || !exists(modifier) {
        return false;
    }
    let allowed_target = |at_norm: &str| {
        if rubick_only {
            at_norm.starts_with(RUBICK_MODELS)
        } else {
            at_norm.starts_with(HEROES_MODELS) || at_norm.starts_with(HERO_PARTICLE_MODELS)
        }
    };
    if let Some(entry) = placed.iter_mut().find(|entry| {
        resource::normal_cow(&entry.model).as_ref() == asset_norm.as_ref() && allowed_target(resource::normal_cow(&entry.at).as_ref())
    }) {
        let at_norm = resource::normal(&entry.at);
        if at_norm != modifier_norm.as_ref() {
            entry.model = modifier.to_string();
            claimed.insert(at_norm, modifier_norm.into_owned());
        }
        return true;
    }
    if let Some(at_norm) = claimed
        .iter()
        .find_map(|(at, src)| (src == asset_norm.as_ref() && allowed_target(at)).then(|| at.clone()))
    {
        if at_norm != modifier_norm.as_ref() {
            claimed.insert(at_norm.clone(), modifier_norm.into_owned());
            placed.push(Placed { at: at_norm, model: modifier.to_string() });
        }
        return true;
    }
    false
}

pub fn alias_path(target: &str) -> Option<String> {
    let norm = resource::normal(target);
    let swapped = if let Some(rest) = norm.strip_prefix("models/heroes/") {
        format!("models/dme_hr/{rest}")
    } else if let Some(rest) = norm.strip_prefix("models/creeps/") {
        format!("models/dme_cr/{rest}")
    } else if let Some(rest) = norm.strip_prefix("models/props_gameplay/") {
        format!("models/dme_prop_gamep/{rest}")
    } else if let Some(rest) = norm.strip_prefix("models/props_structures/") {
        format!("models/dme_prop_structu/{rest}")
    } else if let Some(rest) = norm.strip_prefix("particles/models/heroes/") {
        format!("particles/models/dme_hr/{rest}")
    } else {
        let rest = norm.strip_prefix("models/")?;
        format!("dme_00/{rest}")
    };
    (swapped.len() == norm.len() && swapped != norm).then_some(swapped)
}

pub fn break_reference_cycles(
    placed_files: &mut Vec<(String, Vec<u8>)>,
    read_vanilla: &mut dyn FnMut(&str) -> Result<Option<Vec<u8>>>,
) -> Result<usize> {
    break_reference_cycles_inner(placed_files, read_vanilla, None)
}

pub fn break_reference_cycles_in_archive(
    placed_files: &mut Vec<(String, Vec<u8>)>,
    archive: &Archive,
    open: &OpenFiles,
) -> Result<usize> {
    break_reference_cycles_inner(
        placed_files,
        &mut |path| archive.read_keeping_open(path, open),
        Some((archive, open)),
    )
}

const RERL_PREFIX_BYTES: usize = 4 * 1024;

fn break_reference_cycles_inner(
    placed_files: &mut Vec<(String, Vec<u8>)>,
    read_vanilla: &mut dyn FnMut(&str) -> Result<Option<Vec<u8>>>,
    archive_scan: Option<(&Archive, &OpenFiles)>,
) -> Result<usize> {
    let mut placed_targets: FxHashSet<String> = FxHashSet::with_capacity_and_hasher(placed_files.len(), FxBuildHasher);
    let mut placed_paths: FxHashSet<String> = FxHashSet::with_capacity_and_hasher(placed_files.len(), FxBuildHasher);
    for (path, _) in placed_files.iter() {
        let norm = resource::normal(path);
        if let Some(target) = norm.strip_suffix("_c").filter(|p| p.ends_with(".vmdl")) {
            placed_targets.insert(target.to_string());
        }
        placed_paths.insert(norm);
    }
    if placed_targets.is_empty() {
        return Ok(0);
    }
    let mut vanilla_copies: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut worklist: VecDeque<String> = VecDeque::new();
    let mut redirected = 0usize;

    let collect_redirects_from_refs = |refs: &[String],
                                       vanilla_copies: &mut BTreeMap<String, Vec<u8>>,
                                       worklist: &mut VecDeque<String>,
                                       read_vanilla: &mut dyn FnMut(&str) -> Result<Option<Vec<u8>>>|
     -> Result<HashMap<String, String>> {
        let mut redirects: HashMap<String, String> = HashMap::new();
        for ref_path in refs {
            let norm = resource::normal(ref_path);
            if !placed_targets.contains(&norm) || redirects.contains_key(&norm) {
                continue;
            }
            let Some(alias) = alias_path(&norm) else { continue };
            let alias_compiled = format!("{alias}_c");
            if let std::collections::btree_map::Entry::Vacant(entry) = vanilla_copies.entry(alias_compiled.clone()) {
                let Some(orig_bytes) = read_vanilla(&format!("{norm}_c"))? else { continue };
                entry.insert(orig_bytes);
                worklist.push_back(alias_compiled);
            }
            redirects.insert(norm, alias);
        }
        Ok(redirects)
    };

    let collect_redirects = |data: &[u8],
                             vanilla_copies: &mut BTreeMap<String, Vec<u8>>,
                             worklist: &mut VecDeque<String>,
                             read_vanilla: &mut dyn FnMut(&str) -> Result<Option<Vec<u8>>>|
     -> Result<HashMap<String, String>> {
        let Ok(refs) = resource::references(data) else {
            return Ok(HashMap::new());
        };
        collect_redirects_from_refs(&refs, vanilla_copies, worklist, read_vanilla)
    };

    for (path, data) in placed_files.iter_mut() {
        if !resource::normal_cow(path).ends_with(".vmdl_c") {
            continue;
        }
        let redirects = collect_redirects(data, &mut vanilla_copies, &mut worklist, read_vanilla)?;
        if !redirects.is_empty()
            && let Some(updated) = resource::redirect_references(data, &redirects)?
        {
            *data = updated;
            redirected += 1;
        }
    }

    let mut extra_redirected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    if let Some((archive, open)) = archive_scan {
        let candidate_dirs = candidate_dirs_for_targets(&placed_targets);
        if !candidate_dirs.is_empty() {
            let mut seen_candidates: FxHashSet<String> = FxHashSet::default();
            let mut candidates = Vec::new();
            let in_scope = |dir: &[u8]| candidate_dirs.iter().any(|prefix| dir_has_prefix(dir, prefix.as_bytes()));
            for (entry, cached) in archive.models_in(in_scope) {
                let path = archive.path_of(entry);
                let norm_path = resource::normal(&path);
                if placed_paths.contains(&norm_path) || !seen_candidates.insert(norm_path.clone()) {
                    continue;
                }
                candidates.push((entry, norm_path, cached));
            }

            struct ArchiveHit {
                norm_path: String,
                refs: Vec<String>,
                stock_bytes: Vec<u8>,
            }
            let scan_slice = |slice: &[(&Entry, String, &crate::vpk::ModelRefs)], open_files: &OpenFiles| -> Result<Vec<ArchiveHit>> {
                let mut found = Vec::new();
                for (entry, norm_path, cached) in slice {
                    let mut maybe_bytes = None;
                    if cached.get().is_none() {
                        let Some((mut refs, bytes)) = read_entry_rerl_paths(archive, entry, open_files) else { continue };
                        refs.retain(|r| resource::normal_cow(r).ends_with(".vmdl"));
                        maybe_bytes = bytes;
                        let _ = cached.set(refs);
                    }
                    let refs = cached.get().expect("model references initialized above");
                    if !refs.iter().any(|r| placed_targets.contains(resource::normal_cow(r).as_ref())) {
                        continue;
                    }
                    let stock_bytes = match maybe_bytes {
                        Some(bytes) => bytes,
                        None => archive.read_entry_range_keeping_open(entry, open_files, 0..entry.size())?,
                    };
                    found.push(ArchiveHit { norm_path: norm_path.clone(), refs: refs.clone(), stock_bytes });
                }
                Ok(found)
            };

            let mut hits: Vec<ArchiveHit> = if candidates.len() < 8 {
                scan_slice(&candidates, open)?
            } else {
                let workers = std::thread::available_parallelism()
                    .map_or(4, |n| n.get())
                    .clamp(2, 8)
                    .min(candidates.len());
                let chunk_size = candidates.len().div_ceil(workers);
                let chunks: Vec<Result<Vec<ArchiveHit>>> = std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for slice in candidates.chunks(chunk_size) {
                        handles.push(scope.spawn(move || {
                            let thread_open = OpenFiles::default();
                            scan_slice(slice, &thread_open)
                        }));
                    }
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|_| Err(Error::format("a compiled model", "background model scan panicked"))))
                        .collect()
                });
                let mut found = Vec::new();
                for chunk in chunks {
                    found.extend(chunk?);
                }
                found
            };
            hits.sort_by(|a, b| a.norm_path.cmp(&b.norm_path));

            let mut to_redirect: Vec<(String, Vec<u8>, HashMap<String, String>)> = Vec::with_capacity(hits.len());
            for hit in hits {
                let redirects = collect_redirects_from_refs(&hit.refs, &mut vanilla_copies, &mut worklist, read_vanilla)?;
                if !redirects.is_empty() {
                    to_redirect.push((hit.norm_path, hit.stock_bytes, redirects));
                }
            }

            if to_redirect.len() < 4 {
                for (norm_path, stock_bytes, redirects) in to_redirect {
                    if let Some(updated) = resource::redirect_references(&stock_bytes, &redirects)? {
                        extra_redirected.insert(norm_path, updated);
                        redirected += 1;
                    }
                }
            } else {
                let workers = std::thread::available_parallelism()
                    .map_or(4, |n| n.get())
                    .clamp(2, 8)
                    .min(to_redirect.len());
                let chunk_size = to_redirect.len().div_ceil(workers);
                let chunks: Vec<Result<Vec<crate::vpk::NewFile>>> = std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for slice in to_redirect.chunks(chunk_size) {
                        handles.push(scope.spawn(move || {
                            let mut out = Vec::new();
                            for (norm_path, stock_bytes, redirects) in slice {
                                if let Some(updated) = resource::redirect_references(stock_bytes, redirects)? {
                                    out.push((norm_path.clone(), updated));
                                }
                            }
                            Ok(out)
                        }));
                    }
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|_| Err(Error::format("a compiled model", "background model redirect panicked"))))
                        .collect()
                });
                for chunk in chunks {
                    for (norm_path, updated) in chunk? {
                        extra_redirected.insert(norm_path, updated);
                        redirected += 1;
                    }
                }
            }
        }
    }

    while let Some(alias_compiled) = worklist.pop_front() {
        let Some(data) = vanilla_copies.get(&alias_compiled).cloned() else { continue };
        let redirects = collect_redirects(&data, &mut vanilla_copies, &mut worklist, read_vanilla)?;
        if !redirects.is_empty()
            && let Some(updated) = resource::redirect_references(&data, &redirects)?
        {
            vanilla_copies.insert(alias_compiled, updated);
            redirected += 1;
        }
    }

    placed_files.extend(extra_redirected);
    placed_files.extend(vanilla_copies);
    Ok(redirected)
}

fn candidate_dirs_for_targets(targets: &FxHashSet<String>) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    let mut push = |dir: String| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    for target in targets {
        if let Some(rest) = target.strip_prefix(HEROES_MODELS)
            && let Some((hero, _)) = rest.split_once('/')
            && !hero.is_empty()
        {
            push(format!("models/heroes/{hero}"));
            push(format!("models/items/{hero}"));
            if let Some(base) = hero.strip_suffix("_persona") {
                push(format!("models/items/{base}"));
            }
            let alias = match hero {
                "abyssal_underlord" => Some("underlord"),
                "gyro" => Some("gyrocopter"),
                "treant_protector" => Some("treant"),
                "winterwyvern" => Some("winter_wyvern"),
                _ => None,
            };
            if let Some(alias) = alias {
                push(format!("models/items/{alias}"));
            }
        } else if let Some(rest) = target.strip_prefix(HERO_PARTICLE_MODELS)
            && let Some((hero, _)) = rest.split_once('/')
            && !hero.is_empty()
        {
            push(format!("particles/models/heroes/{hero}"));
            push(format!("models/heroes/{hero}"));
            push(format!("models/items/{hero}"));
        } else if target.starts_with("models/creeps/lane_creeps/") {
            push("models/creeps/lane_creeps".to_string());
        } else if target.starts_with(CREEP_MODELS) {
            push("models/creeps".to_string());
        } else if target.starts_with(STRUCTURE_MODELS) {
            push("models/props_structures".to_string());
            push("models/items/world".to_string());
        } else if target.starts_with(GAMEPLAY_MODELS) {
            push("models/props_gameplay".to_string());
            push("models/items/wards".to_string());
            push("models/items/courier".to_string());
            push("models/courier".to_string());
        }
    }
    let copy = dirs.clone();
    dirs.retain(|d| !copy.iter().any(|other| other.len() < d.len() && dir_has_prefix(d.as_bytes(), other.as_bytes())));
    dirs
}

fn dir_has_prefix(dir: &[u8], prefix: &[u8]) -> bool {
    dir.len() >= prefix.len()
        && dir[..prefix.len()].iter().zip(prefix).all(|(&a, &b)| {
            let folded = if a == b'\\' { b'/' } else { a.to_ascii_lowercase() };
            folded == b
        })
        && (dir.len() == prefix.len() || matches!(dir[prefix.len()], b'/' | b'\\'))
}

fn read_entry_rerl_paths(archive: &Archive, entry: &Entry, open: &OpenFiles) -> Option<(Vec<String>, Option<Vec<u8>>)> {
    const WHAT: &str = "a compiled model";
    let prefix = archive.read_entry_prefix_keeping_open(entry, open, RERL_PREFIX_BYTES).ok()?;
    let full_size = entry.size();
    match resource::find_block(&prefix, b"RERL", WHAT) {
        Ok(None) => Some((Vec::new(), None)),
        Ok(Some(rerl)) => {
            if let Some(rerl_end) = rerl.end() {
                if rerl_end <= prefix.len() {
                    if let Some(refs) = parse_rerl_block(&prefix[rerl.start..rerl_end]) {
                        let full = (prefix.len() == full_size).then_some(prefix);
                        return Some((refs, full));
                    }
                    if prefix.len() == full_size {
                        let refs = resource::references(&prefix).ok()?;
                        return Some((refs, Some(prefix)));
                    }
                } else if rerl_end <= full_size
                    && let Ok(rerl_bytes) = archive.read_entry_range_keeping_open(entry, open, rerl.start..rerl_end)
                    && let Some(refs) = parse_rerl_block(&rerl_bytes)
                {
                    return Some((refs, None));
                }
            }
            if prefix.len() == full_size {
                let refs = resource::references(&prefix).ok()?;
                return Some((refs, Some(prefix)));
            }
            let file = archive.read_entry_range_keeping_open(entry, open, 0..full_size).ok()?;
            let refs = resource::references(&file).ok()?;
            Some((refs, Some(file)))
        }
        Err(_) => {
            if prefix.len() == full_size {
                return Some((Vec::new(), None));
            }
            let file = archive.read_entry_range_keeping_open(entry, open, 0..full_size).ok()?;
            let refs = resource::references(&file).ok()?;
            Some((refs, Some(file)))
        }
    }
}

fn parse_rerl_block(rerl: &[u8]) -> Option<Vec<String>> {
    let read_u32 = |at: usize| -> Option<usize> {
        let bytes = rerl.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
    };
    let entries = read_u32(0)?;
    let count = read_u32(4)?;
    let mut found = Vec::with_capacity(count.min(64));
    for index in 0..count.min(100_000) {
        let at = index.checked_mul(16)?.checked_add(entries)?.checked_add(8)?;
        let path_at = at.checked_add(read_u32(at)?)?;
        let rest = rerl.get(path_at..)?;
        let end = memchr::memchr(0, rest)?;
        found.push(String::from_utf8_lossy(&rest[..end]).into_owned());
    }
    Some(found)
}

#[cfg(test)]
mod tests;
