mod persona;
mod placement;
mod rewrite;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::effects;
use crate::error::{Error, Result};
use crate::hash::{FxBuildHasher, FxHashMap, FxHashSet};
use crate::items::{self, AttachedEffect, Item, ItemsGame};
use crate::kv::{self, Block, Pair, Value};
use crate::trails;

pub use persona::{PERSONA_SELECTOR, persona_takes_the_place_of};
pub use placement::{EMPTY_MODEL, PRELOAD_PARTICLE_PREFIX, Placed, place_models, place_models_with};
pub(crate) use rewrite::{as_text, replace_key, rewrite_pair, splice};

pub const HERO_EFFECT_SLOT: &str = "hero_effect";

pub(crate) fn is_generated_particle(path: &str) -> bool {
    let norm = crate::resource::normal_cow(path);
    norm.starts_with(PRELOAD_PARTICLE_PREFIX)
        || norm.starts_with(trails::ALIAS_PREFIX)
        || norm.starts_with(trails::HERO_FX_ALIAS_PREFIX)
}

use persona::{HERO_BASE, PERSONA_TYPE, Persona, personas};
use rewrite::{
    Layout, SKIP_MODEL_COMBINE, Visual, Visuals, add_effects, as_written, event_texts, event_visuals, gem_blocks, is, parse_number, put_in_sockets, referenced_files,
    with_looks, without_key, without_looks, write_block,
};

pub const LOOKS: &[&str] = &[
    "model_player",
    "model_player1",
    "model_player2",
    "model_player3",
    "visuals",
    "portraits",
    "particle_folder",
    "match_cycle_to_parent",
    "override_attack_attachments",
    "disable_hero_portrait_override",
    "set_parent_skin",
    "courier_slots",
    "image_inventory",
    "item_name",
    "item_description",
    "item_type_name",
];

pub const NOT_COPIED: &[&str] = &[
    "name",
    "prefab",
    "used_by_heroes",
    "item_slot",
    "baseitem",
    "item_class",
    "min_ilevel",
    "max_ilevel",
    "player_loadout",
    "is_dedicated_showcase_background",
    "particle_snapshot",
    "styles",
    "item_quality",
    "item_rarity",
    "forced_item_quality",
    "static_attributes",
    "capabilities",
    "price_info",
    "tool",
    "bundle",
    "tags",
    "associated_item",
    "equip_all_items_in_set",
    "has_store_custom_item_details_panel",
    "hide_in_store",
    "hide_tradecraftdelete",
    "hide_in_purchase_popup",
    "shards_purchase_price",
    "treasure_display_override",
    "plus_auto_grant_yearly_pattern_start",
    "plus_auto_grant_yearly_pattern_end",
    "creation_date",
    "expiration_date",
    "event_id",
    "branding",
    "developer",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero: Option<String>,
    pub slot: String,
    pub item: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub style: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u32>,
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectsFor {
    Every,
    #[default]
    Picked,
    These(Vec<String>),
}

impl EffectsFor {
    pub fn is_every(&self) -> bool {
        *self == EffectsFor::Every
    }

    pub fn is_usual(&self) -> bool {
        *self == EffectsFor::default()
    }

    pub fn reaches(&self, hero: &str, picks: &[Pick]) -> bool {
        match self {
            EffectsFor::Every => true,
            EffectsFor::Picked => picks.iter().any(|pick| pick.hero.as_deref().is_some_and(|owner| owner.eq_ignore_ascii_case(hero))),
            EffectsFor::These(heroes) => heroes.iter().any(|chosen| chosen.eq_ignore_ascii_case(hero)),
        }
    }

    pub fn reaches_anyone(&self, picks: &[Pick]) -> bool {
        match self {
            EffectsFor::Every => true,
            EffectsFor::Picked => picks.iter().any(|pick| pick.hero.is_some()),
            EffectsFor::These(heroes) => !heroes.is_empty(),
        }
    }
}

pub fn is_for_heroes(pick: &Pick) -> bool {
    effects::is_emblem_pick(pick)
        || trails::is_pick(pick)
        || (pick.hero.is_none() && (effects::kind_of(&pick.slot).is_some() || matches!(pick.slot.as_str(), "head_effect" | "death_effect")))
}

pub fn reach_nobody(picks: &[Pick], effects_for: &EffectsFor) -> bool {
    picks.iter().any(is_for_heroes) && !effects_for.reaches_anyone(picks)
}

impl Pick {
    pub fn hero(hero: &str, slot: &str, item: &str) -> Pick {
        Pick { hero: Some(hero.to_string()), slot: slot.to_string(), item: item.to_string(), style: 0, effect: None }
    }

    pub fn world(slot: &str, item: &str) -> Pick {
        Pick { hero: None, slot: slot.to_string(), item: item.to_string(), style: 0, effect: None }
    }

    pub fn styled(mut self, style: u32) -> Pick {
        self.style = style;
        self
    }

    pub fn default_courier_effect(&self) -> Option<u32> {
        if self.hero.is_some() || !self.slot.eq_ignore_ascii_case("courier") {
            return None;
        }
        match self.item.as_str() {
            "10096" => Some(47),
            "10374" => Some(163),
            "10478" => Some(206),
            "10479" => Some(205),
            _ => None,
        }
    }

    pub fn effective_effect(&self) -> Option<u32> {
        match self.effect {
            Some(0) if self.default_courier_effect().is_some() => None,
            choice => choice.or_else(|| self.default_courier_effect()),
        }
    }

    pub fn with_effect(mut self, effect: Option<u32>) -> Pick {
        self.effect = effect;
        self
    }

    pub fn place(&self) -> String {
        match &self.hero {
            Some(hero) => format!("{}'s {} slot", items::hero_short_name(hero), self.slot),
            None => format!("the {} slot", self.slot),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub hero: Option<String>,
    pub slot: String,
    pub default_id: String,
    pub item_id: String,
    pub item_name: String,
    pub style: u32,
    pub model: Option<String>,
    pub files: Vec<String>,
}

#[derive(Debug)]
pub struct Patched {
    pub bytes: Vec<u8>,
    pub changes: Vec<Change>,
    pub placed: Vec<Placed>,
    pub(crate) bare: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub item_name: String,
    pub reason: String,
}

#[derive(Debug)]
pub struct SetPicks {
    pub picks: Vec<Pick>,
    pub skipped: Vec<Skipped>,
}

pub fn set_picks(game: &ItemsGame<'_>, hero: &str, set_key: &str, style: u32) -> Result<SetPicks> {
    if game.hero_slots(hero).is_empty() {
        return Err(Error::NotFound(format!("there is no hero called {hero}")));
    }
    let set = game
        .set(set_key)
        .ok_or_else(|| Error::NotFound(format!("there is no set called {set_key}")))?;
    if !game.set_is_for(set, hero) {
        return Err(Error::NotFound(format!("{set_key} is not a set for {hero}")));
    }

    let mut picks = Vec::new();
    let mut skipped = Vec::new();
    let mut slots_filled = FxHashSet::default();
    for item in game.set_items(set).into_iter().flatten() {
        let name = item.name.unwrap_or(item.id);
        let mut skip = |reason: String| skipped.push(Skipped { item_name: name.to_string(), reason });
        let Some(slot) = game.slot(item) else {
            skip("it has no slot".to_string());
            continue;
        };
        let taunt = items::TAUNTS.contains(&slot.as_str()) && !item.supplementary_visuals(&slot).is_empty();
        if !taunt && game.default_item(Some(hero), &slot).is_none() {
            skip(if item.has_prefab("wearable") {
                format!("the hero has no built-in item in the {slot} slot")
            } else {
                format!("it is a {}, not something the hero wears", item.prefab.unwrap_or("special item"))
            });
            continue;
        }
        if !game.fits(item, Some(hero), &slot) {
            skip("it cannot take the place of a built-in item".to_string());
            continue;
        }
        if !slots_filled.insert(slot.clone()) {
            skip(format!("another item of the set already fills the {slot} slot"));
            continue;
        }
        let style = if (item.styles_to_choose().len() as u32) > style { style } else { 0 };
        picks.push(Pick::hero(hero, &slot, item.id).styled(style));
    }
    Ok(SetPicks { picks, skipped })
}

pub fn patch_items_game(vanilla: &[u8], picks: &[Pick]) -> Result<Patched> {
    patch(&ItemsGame::parse(vanilla)?, vanilla, picks)
}

pub fn patch<'a>(game: &ItemsGame<'a>, vanilla: &'a [u8], picks: &[Pick]) -> Result<Patched> {
    patch_with(game, vanilla, picks, &|_, _| true)
}

pub fn patch_with<'a>(game: &ItemsGame<'a>, vanilla: &'a [u8], picks: &[Pick], live: &dyn Fn(&str, &str) -> bool) -> Result<Patched> {
    patch_for(game, vanilla, picks, live, &EffectsFor::Every)
}

pub struct Prepared {
    pub(crate) attached_particles: std::collections::BTreeSet<(u32, bool)>,
    pub(super) edits: Vec<ItemEdit>,
    pub(super) skip_combine_edits: Vec<ItemEdit>,
    pub changes: Vec<Change>,
    pub placed: Vec<Placed>,
    pub preload_models: Vec<(String, Vec<String>)>,
    pub preload_particles: Vec<(String, String, Vec<String>)>,
    pub bodygroups: Vec<(String, Vec<(String, u32)>)>,
    pub hero_skins: Vec<(String, u32)>,
    pub(super) bare: HashSet<String>,
    pub(super) persona_heroes: FxHashSet<String>,
    pub(super) persona_base_ids: FxHashSet<String>,
    pub(super) shared: FxHashSet<String>,
    pub(super) dead_defaults: FxHashSet<String>,
    pub(super) expected: Vec<Expected>,
    pub(super) places: Vec<(String, &'static str)>,
}

pub(super) struct ItemEdit {
    pub id: String,
    pub range: Range<usize>,
    pub content: Vec<u8>,
}

pub fn patch_for<'a>(game: &ItemsGame<'a>, vanilla: &'a [u8], picks: &[Pick], live: &dyn Fn(&str, &str) -> bool, effects_for: &EffectsFor) -> Result<Patched> {
    let prepared = prepare_for(game, vanilla, picks, live, effects_for)?;
    let (patched, _) = prepared.finish(game, vanilla, false)?;
    Ok(patched)
}

pub fn prepare_for<'a>(game: &ItemsGame<'a>, vanilla: &'a [u8], picks: &[Pick], live: &dyn Fn(&str, &str) -> bool, effects_for: &EffectsFor) -> Result<Prepared> {
    let reaches = |hero: &str| effects_for.reaches(hero, picks);
    let reaches_all = |default: &Item<'_>| default.heroes.iter().all(|hero| reaches(hero));
    let mut plans: Vec<Plan<'_, 'a>> = Vec::new();
    let mut plan_index: FxHashMap<&'a str, usize> = FxHashMap::default();
    let mut effects_taken = FxHashSet::default();
    let mut for_all: Vec<ForAll<'_, 'a>> = Vec::new();
    let mut extras = Vec::new();
    let mut emblem: Option<Emblem<'_, 'a>> = None;
    let mut trail: Option<(usize, &'static trails::Trail, u32)> = None;
    let mut hero_effects: Vec<HeroEffect<'_, 'a>> = Vec::new();
    let personas = personas(game, picks, live)?;
    let persona_of_hero = |hero: Option<&str>| hero.and_then(|hero| personas.iter().find(|persona| persona.hero.eq_ignore_ascii_case(hero)));

    for (index, pick) in picks.iter().enumerate() {
        let hero = pick.hero.as_deref();
        if let Some(hero) = hero
            && game.hero_slots(hero).is_empty()
        {
            return Err(Error::NotFound(format!("there is no hero called {hero}")));
        }
        let place = pick.place();
        if let Some(persona) = persona_of_hero(hero) {
            if persona.takes(pick) {
                continue;
            }
            if let Some(other_number) = items::persona_number_of(&pick.slot)
                && other_number != persona.number
            {
                let name = persona.item.name.unwrap_or(persona.item.id);
                return Err(Error::Refused(format!("{place} is for another persona, while the hero has {name}")));
            }
            if persona_takes_the_place_of(&pick.slot) {
                let name = persona.item.name.unwrap_or(persona.item.id);
                return Err(Error::Refused(format!("{place} cannot have a pick while the hero has a persona ({name}), which takes its place")));
            }
        }
        if let Some(hero) = hero
            && pick.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT)
        {
            if hero_effects.iter().any(|known| known.hero.eq_ignore_ascii_case(hero)) {
                return Err(Error::Refused(format!("{place} is picked more than once")));
            }
            let effect = pick
                .item
                .parse::<u32>()
                .ok()
                .and_then(|id| game.attached_effect(id))
                .ok_or_else(|| Error::NotFound(format!("there is no effect numbered {}", pick.item)))?;
            let valid_style = if trails::is_colorable_attached_effect(effect) {
                pick.style == 0 || trails::prismatic_color(pick.style).is_some()
            } else {
                pick.style == 0
            };
            if !valid_style {
                return Err(Error::NotFound(format!("effect {} has no color style {}", effect.id, pick.style)));
            }
            hero_effects.push(HeroEffect { index, hero: hero.to_string(), effect, style: pick.style });
            continue;
        }
        let find_item = || game.item(&pick.item).ok_or_else(|| Error::NotFound(format!("there is no item with id {}", pick.item)));

        let slot = pick.slot.to_ascii_lowercase();
        if items::supplementary(hero, &slot) && game.default_item(hero, &slot).is_none() {
            let item = find_item()?;
            let blocks = item.supplementary_visuals(&slot);
            if !game.fits(item, hero, &slot) || blocks.is_empty() || pick.style != 0 || pick.effect.is_some() {
                return Err(Error::NotFound(format!("{} cannot supply this look for {place}", item.name.unwrap_or(item.id))));
            }
            if !effects_taken.insert((hero.unwrap_or("").to_ascii_lowercase(), slot.clone())) {
                return Err(Error::Refused(format!("{place} is picked more than once")));
            }
            extras.push(ForAll { index, slot, item, style: 0, blocks });
            continue;
        }

        if effects::is_emblem_pick(pick) {
            let item = find_item()?;
            let blocks = effects::emblem_blocks(game, item);
            if blocks.is_empty() {
                return Err(Error::NotFound(format!("{} is no emblem that shows on a hero", item.name.unwrap_or(item.id))));
            }
            if emblem.is_some() {
                return Err(Error::Refused(format!("{place} is picked more than once")));
            }
            emblem = Some(Emblem { index, item, blocks });
            continue;
        }

        if trails::is_pick(pick) {
            let kind = trails::kind(&pick.item)
                .ok_or_else(|| Error::NotFound(format!("there is no walk trail called {}", pick.item)))?;
            let style = if pick.style == 0 {
                trails::canonical_legacy(&pick.item).map_or(0, |(_, legacy_style)| legacy_style)
            } else {
                pick.style
            };
            if !kind.has_style(style) {
                return Err(Error::NotFound(format!("{} has no color style {style}", kind.name)));
            }
            if trail.is_some() {
                return Err(Error::Refused(format!("{place} is picked more than once")));
            }
            trail = Some((index, kind, style));
            continue;
        }

        if let Some(kind) = effects::kind_of(&pick.slot).filter(|_| hero.is_none()) {
            let item = find_item()?;
            let levels = if effects::is_pack(game, item) { effects::variants(item, kind) } else { Vec::new() };
            let Some(level) = levels.into_iter().nth(pick.style as usize) else {
                return Err(Error::NotFound(format!("{} has no such effect for {place}", item.name.unwrap_or(item.id))));
            };
            if for_all.iter().any(|known| known.slot == kind.slot()) {
                return Err(Error::Refused(format!("{place} is picked more than once")));
            }
            for_all.push(ForAll { index, slot: kind.slot(), item, style: pick.style, blocks: level.blocks });
            continue;
        }
        let effects = hero.and_then(|hero| Some((hero, items::effects_slot(&pick.slot)?)));

        let (default, item) = match effects {
            Some((hero, _)) => {
                let item = find_item()?;
                let name = item.name.unwrap_or(item.id);
                let carrier = game.carrier(hero, item).filter(|_| game.fits(item, Some(hero), &pick.slot));
                let carrier = carrier.ok_or_else(|| Error::NotFound(format!("{name} has no ability effects for {place}")))?;
                let carrier = persona_of_hero(Some(hero)).and_then(|persona| persona.moved(carrier)).unwrap_or(carrier);
                if pick.style > 0 && !item.styles().iter().any(|style| style.index == pick.style) {
                    return Err(Error::NotFound(format!("{name} has no style {}", pick.style)));
                }
                (carrier, item)
            }
            None => {
                let default = game.default_item(hero, &pick.slot).ok_or_else(|| {
                    Error::NotFound(format!("the game has no default item for {place}, so nothing can be shown there"))
                })?;
                let item = find_item()?;
                if !game.fits(item, hero, &pick.slot) {
                    return Err(Error::NotFound(format!("{} does not go in {place}", item.name.unwrap_or(item.id))));
                }
                (default, item)
            }
        };
        let twice = || Error::Refused(format!("{place} is picked more than once"));
        let plan = plan_for(&mut plans, &mut plan_index, default, hero);
        match effects {
            Some((hero, slot)) => {
                if !effects_taken.insert((hero.to_ascii_lowercase(), pick.slot.to_ascii_lowercase())) {
                    return Err(twice());
                }
                let style = if item.switches_styles_itself() { 0 } else { pick.style };
                plan.effects.push(Effects { index, slot: pick.slot.to_ascii_lowercase(), number: slot.number, item, style });
            }
            None if plan.look.is_some() && plan.hero.as_deref().is_some_and(|other| !hero.is_some_and(|hero| hero.eq_ignore_ascii_case(other))) => {
                let other = plan.hero.as_deref().map(items::hero_short_name).unwrap_or_default();
                return Err(Error::Refused(format!("{place} and {other}'s have one default item between them, so only one of the two can have a pick")));
            }
            None if plan.look.is_some() => return Err(twice()),
            None => {
                let slot = match game.world_slot_name(&pick.slot).filter(|_| hero.is_none()) {
                    Some(name) => name.to_string(),
                    None => pick.slot.to_ascii_lowercase(),
                };
                let style = if item.switches_styles_itself() { 0 } else { pick.style };
                let effect = match pick.effective_effect() {
                    Some(id) if pick.effect.is_none() => game.attached_effect(id).filter(|fx| fx.is_for_couriers()),
                    Some(id) => Some(game.attached_effect(id).ok_or_else(|| Error::NotFound(format!("there is no effect numbered {id}")))?),
                    None => None,
                };
                plan.look = Some(Look { index, slot, item, style, effect, reported: true });
            }
        }
    }
    let mut persona_heroes = FxHashSet::default();
    for persona in &personas {
        persona_heroes.insert(persona.hero.to_ascii_lowercase());
        let base = plan_for(&mut plans, &mut plan_index, persona.base, Some(&persona.hero));
        base.look = Some(Look {
            index: persona.index,
            slot: persona.base_slot.to_string(),
            item: persona.item,
            style: persona.style,
            effect: None,
            reported: persona.reported,
        });
        base.persona_base = true;
        let mut mirrored = persona.base_slot == HERO_BASE;
        let mirror_blocks = persona.mirrored_visuals();
        for part in &persona.parts {
            let needs_mirror = !mirrored && !mirror_blocks.is_empty() && (part.slot == AMBIENT_SLOT || part.worn.is_some());
            if part.worn.is_none() && !part.is_bare() && !needs_mirror {
                continue;
            }
            let plan = plan_for(&mut plans, &mut plan_index, part.default, Some(&persona.hero));
            match &part.worn {
                Some(worn) => {
                    let effect = match worn.effect {
                        Some(id) => Some(game.attached_effect(id).ok_or_else(|| Error::NotFound(format!("there is no effect numbered {id}")))?),
                        None => None,
                    };
                    let reported = worn.index.is_some();
                    let index = worn.index.unwrap_or(persona.index);
                    plan.look = Some(Look { index, slot: part.slot.to_string(), item: worn.item, style: worn.style, effect, reported });
                }
                None if part.is_bare() => plan.bare = true,
                None => {}
            }
            if needs_mirror {
                plan.persona_visuals.extend(mirror_blocks.iter().copied());
                mirrored = true;
            }
        }
        if !mirrored
            && !mirror_blocks.is_empty()
            && let Some(first) = persona.parts.iter().find(|part| !part.is_bare()).or_else(|| persona.parts.first())
        {
            plan_for(&mut plans, &mut plan_index, first.default, Some(&persona.hero)).persona_visuals.extend(mirror_blocks);
        }
    }

    if !for_all.is_empty() {
        for (hero, default) in game.hero_default_items().into_iter().filter(|(_, default)| reaches_all(default)) {
            plan_for(&mut plans, &mut plan_index, default, Some(hero));
        }
    }
    for_all.sort_by(|one, other| one.slot.cmp(&other.slot));
    let needs_carrier = extras.iter().any(|extra| picks[extra.index].hero.is_some() || is_for_heroes(&picks[extra.index]));
    let carriers = if emblem.is_some() || trail.is_some() || !hero_effects.is_empty() || needs_carrier {
        emblem_carriers_with_personas(game, picks, live, &personas)
    } else {
        Vec::new()
    };
    if emblem.is_some() {
        for carrier in carriers.iter().filter(|carrier| reaches(carrier.hero)) {
            plan_for(&mut plans, &mut plan_index, carrier.default, Some(carrier.hero)).emblem = true;
        }
    }
    if trail.is_some() {
        for carrier in carriers.iter().filter(|carrier| reaches(carrier.hero)) {
            plan_for(&mut plans, &mut plan_index, carrier.default, Some(carrier.hero)).trail = true;
        }
    }
    let mut hero_effect_changes: Vec<(usize, Change)> = Vec::with_capacity(hero_effects.len());
    for he in &hero_effects {
        let carrier = hero_effect_carrier(game, &plans, &plan_index, live, &personas, &carriers, &he.hero, he.effect).ok_or_else(|| {
            Error::NotFound(format!("{} has no slot that can carry an effect", items::hero_short_name(&he.hero)))
        })?;
        plan_for(&mut plans, &mut plan_index, carrier, Some(&he.hero))
            .extra_effects
            .push((he.effect, he.style));
        let file = if trails::is_colorable_attached_effect(he.effect) {
            trails::hero_fx_alias(he.effect.id)
        } else {
            he.effect.system.to_string()
        };
        hero_effect_changes.push((
            he.index,
            Change {
                hero: Some(he.hero.clone()),
                slot: HERO_EFFECT_SLOT.to_string(),
                default_id: carrier.id.to_string(),
                item_id: he.effect.id.to_string(),
                item_name: he.effect.system.to_string(),
                style: he.style,
                model: None,
                files: vec![file],
            },
        ));
    }

    let mut arcana_levels: FxHashMap<String, u32> = FxHashMap::default();
    for plan in &plans {
        let (Some(hero), Some(look)) = (&plan.hero, &plan.look) else { continue };
        let Some(visuals) = look.item.visuals() else { continue };
        for pair in visuals.pairs() {
            let Some(block) = pair.value.as_block() else { continue };
            if !block.str("type").is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"arcana_level")) {
                continue;
            }
            if !block.str("style").and_then(parse_number).is_none_or(|s| s == look.style) {
                continue;
            }
            let level = block.str("level").and_then(parse_number).unwrap_or(1);
            let entry = arcana_levels.entry(hero.to_ascii_lowercase()).or_insert(0);
            *entry = (*entry).max(level);
        }
    }

    let mut attached_particles = std::collections::BTreeSet::new();
    let mut edits: Vec<ItemEdit> = Vec::with_capacity(plans.len());
    let mut changes: Vec<(usize, Change)> = Vec::new();
    for extra in extras {
        let pick = &picks[extra.index];
        let mut default_id = String::new();
        if let Some(hero) = pick.hero.as_deref() {
            let carrier = carriers.iter().find(|c| c.hero.eq_ignore_ascii_case(hero) && c.default.heroes.len() == 1)
                .ok_or_else(|| Error::NotFound(format!("no individual carrier for {}", pick.place())))?;
            default_id = carrier.default.id.to_string();
            plan_for(&mut plans, &mut plan_index, carrier.default, Some(hero)).extra_visuals.extend(&extra.blocks);
        } else if is_for_heroes(pick) {
            for c in carriers.iter().filter(|c| reaches(c.hero) && reaches_all(c.default)) {
                plan_for(&mut plans, &mut plan_index, c.default, Some(c.hero)).extra_visuals.extend(&extra.blocks);
            }
        } else {
            let slot = if extra.slot == "courier_effect" { "courier" } else { "roshan" };
            let default = game.default_item(None, slot).ok_or_else(|| Error::NotFound(format!("no default {slot}")))?;
            default_id = default.id.to_string();
            plan_for(&mut plans, &mut plan_index, default, None).extra_visuals.extend(&extra.blocks);
        }
        let texts = event_texts(vanilla, &extra.blocks);
        changes.push((extra.index, Change {
            hero: pick.hero.clone(), slot: extra.slot, default_id, item_id: extra.item.id.to_string(),
            item_name: extra.item.name.unwrap_or(extra.item.id).to_string(), style: 0, model: None,
            files: referenced_files(&texts.join(b"\n".as_slice())),
        }));
    }
    let mut expected = Vec::with_capacity(plans.len());
    let mut bare = HashSet::new();
    let mut persona_base_ids = FxHashSet::default();
    for plan in &mut plans {
        let default = plan.default;
        if plan.bare {
            bare.insert(default.id.to_string());
        }
        if plan.persona_base {
            persona_base_ids.insert(default.id.to_string());
        }
        let arcana_level = plan
            .hero
            .as_deref()
            .and_then(|hero| crate::hash::with_ascii_lower(hero, |lower| arcana_levels.get(lower).copied()))
            .unwrap_or(0);
        let mut rewritten = match &plan.look {
            Some(look) => with_looks(vanilla, default.block, look.item, look.style, &look.slot, arcana_level)?,
            None if plan.bare => without_looks(vanilla, default),
            None => as_written(vanilla, default),
        };
        let layout = Layout::of(vanilla, default.block);
        let mut sockets = None;
        if let Some(look) = &plan.look {
            let held: Vec<Vec<u8>> = look.item.static_sockets().iter().map(|pair| vanilla[pair.start..pair.end].to_vec()).collect();
            sockets = Some(put_in_sockets(vanilla, default.block, &mut rewritten.parts, &held));
        } else if plan.bare {
            sockets = Some(put_in_sockets(vanilla, default.block, &mut rewritten.parts, &[]));
        }
        plan.effects.sort_by_key(|effects| effects.number);
        let gem = plan.look.as_ref().and_then(|look| look.effect);
        let carries = plan.hero.is_some() && reaches_all(default) && !for_all.is_empty();
        let emblem = emblem.as_ref().filter(|_| plan.emblem);
        let trail_pick = trail.filter(|_| plan.trail).map(|(_, kind, style)| (kind, style));
        let mut added = Vec::new();
        let mut blocks = None;
        if !plan.effects.is_empty()
            || gem.is_some()
            || !plan.extra_effects.is_empty()
            || carries
            || emblem.is_some()
            || trail_pick.is_some()
            || plan.persona_base
            || !plan.persona_visuals.is_empty()
            || !plan.extra_visuals.is_empty()
        {
            let mut visuals = Visuals::of(&rewritten.parts)?;
            if plan.persona_base {
                visuals.shown.retain(|visual| visual.kind.as_deref() != Some(PERSONA_TYPE));
            }
            for pair in &plan.extra_visuals {
                let Some(block) = pair.value.as_block() else { continue };
                if block.str("type") == Some(b"particle_create")
                    && let Some(system) = block.str("modifier").filter(|m| m.starts_with(b"particles/econ/world/ancient/"))
                {
                    visuals.add(rewrite::made_block(&layout, &[
                        ("type", b"particle_clientside"), ("asset", items::ANCIENT_AMBIENT.as_bytes()), ("modifier", system),
                    ]));
                    continue;
                }
                if block.str("type") == Some(b"diretide_effect")
                    && let Some(system) = block.str("modifier").filter(|m| m.ends_with(b".vpcf"))
                {
                    visuals.add(rewrite::made_block(&layout, &[("type", b"particle_create"), ("modifier", system)]));
                    continue;
                }
                let text = if block.get("style").is_some() {
                    without_key(vanilla, pair, block, "style")
                } else {
                    vanilla[pair.start..pair.end].to_vec()
                };
                visuals.add(Visual::new(pair, text));
            }
            for pair in &plan.persona_visuals {
                let text = match pair.value.as_block().filter(|b| b.get("style").is_some()) {
                    Some(block) => without_key(vanilla, pair, block, "style"),
                    None => vanilla[pair.start..pair.end].to_vec(),
                };
                visuals.add(Visual::new(pair, text));
            }
            added = add_effects(vanilla, &layout, &mut visuals, &plan.effects, arcana_level)?;
            let piece = gem.filter(|fx| {
                !trails::is_colorable_attached_effect(fx) || !hero_effects.iter().any(|he| {
                    he.effect.id == fx.id && plan.hero.as_deref().is_some_and(|h| he.hero.eq_ignore_ascii_case(h))
                })
            });
            for (effect, style) in piece.map(|fx| (fx, 0)).into_iter().chain(plan.extra_effects.iter().copied()) {
                if trails::is_colorable_attached_effect(effect) {
                    let roshan = matches!(effect.id, 47 | 163 | 205 | 206) && plan.look.as_ref().is_some_and(|look| {
                        let pick = &picks[look.index];
                        pick.default_courier_effect().is_some() || (pick.hero.is_none() && pick.slot.eq_ignore_ascii_case("courier")
                            && look.item.visuals_of_type("courier", true).iter().any(|block| {
                                block.str("modifier").and_then(as_text).is_some_and(|path| {
                                    crate::resource::normal_cow(path).starts_with("models/courier/baby_rosh/")
                                })
                            }))
                    });
                    attached_particles.insert((effect.id, roshan));
                    let alias = if roshan { trails::roshan_fx_alias(effect.id) } else { trails::hero_fx_alias(effect.id) };
                    let color = trails::color_for_attached(effect, style);
                    for block in rewrite::trail_blocks(&layout, &mut visuals, &alias, effect.system, color) {
                        visuals.add(block);
                    }
                } else {
                    for block in gem_blocks(&layout, &visuals, effect) {
                        visuals.add(block);
                    }
                }
            }
            if carries {
                for event in &for_all {
                    for visual in event_visuals(vanilla, &layout, &event.blocks) {
                        visuals.add(visual);
                    }
                }
            }
            for pair in emblem.iter().flat_map(|emblem| &emblem.blocks) {
                visuals.add(Visual::new(pair, vanilla[pair.start..pair.end].to_vec()));
            }
            if let Some((t, style)) = trail_pick {
                let alias = t.alias_system();
                let color = t.color_for_style(style);
                for block in rewrite::trail_blocks(&layout, &mut visuals, &alias, t.system, color) {
                    visuals.add(block);
                }
            }
            for (effects, added) in plan.effects.iter().zip(&mut added) {
                added.blocks = visuals.shown.iter().filter(|visual| visual.mark == Some(effects.number)).count();
            }
            blocks = Some(visuals.put_back(vanilla, default.block, &mut rewritten.parts));
        }

        let texts: Vec<Cow<'_, [u8]>> = rewritten.parts.iter().map(|(_, text)| Cow::Borrowed(text.as_ref())).collect();
        let content = write_block(vanilla, default.block, &texts);
        let model = rewritten.model.map(|model| String::from_utf8_lossy(model).into_owned());
        let change = |slot: &str, item: &Item<'_>, style: u32, model: Option<String>, files: Vec<String>| Change {
            hero: plan.hero.clone(),
            slot: slot.to_string(),
            default_id: default.id.to_string(),
            item_id: item.id.to_string(),
            item_name: item.name.unwrap_or(item.id).to_string(),
            style,
            model,
            files,
        };
        if let Some(look) = plan.look.as_ref().filter(|look| look.reported) {
            changes.push((look.index, change(&look.slot, look.item, look.style, model.clone(), referenced_files(&content))));
        }
        for (effects, added) in plan.effects.iter().zip(&added) {
            changes.push((effects.index, change(&effects.slot, effects.item, effects.style, None, referenced_files(&added.text))));
        }
        expected.push(Expected {
            id: default.id.to_string(),
            hero: plan.hero.clone(),
            slot: match &plan.look {
                Some(look) => look.slot.clone(),
                None if plan.hero.is_none() => game.world_slot(default).unwrap_or_default(),
                None => game.slot(default).unwrap_or_default(),
            },
            model,
            marked: plan.effects.iter().zip(&added).map(|(effects, added)| (effects.number, added.blocks)).collect(),
            blocks,
            sockets,
        });
        edits.push(ItemEdit { id: default.id.to_string(), range: default.block.start()..default.block.end(), content });
    }
    let for_every_hero = |slot: &str, item: &Item<'_>, style: u32, texts: Vec<Vec<u8>>| Change {
        hero: None,
        slot: slot.to_string(),
        default_id: String::new(),
        item_id: item.id.to_string(),
        item_name: item.name.unwrap_or(item.id).to_string(),
        style,
        model: None,
        files: referenced_files(&texts.join(b"\n".as_slice())),
    };
    for event in &for_all {
        let texts = event_texts(vanilla, &event.blocks);
        changes.push((event.index, for_every_hero(&event.slot, event.item, event.style, texts)));
    }
    if let Some(emblem) = &emblem {
        let texts = emblem.blocks.iter().map(|pair| vanilla[pair.start..pair.end].to_vec()).collect();
        changes.push((emblem.index, for_every_hero(effects::EMBLEM_SLOT, emblem.item, 0, texts)));
    }
    if let Some((index, t, style)) = trail {
        changes.push((
            index,
            Change {
                hero: None,
                slot: trails::SLOT.to_string(),
                default_id: String::new(),
                item_id: t.id.to_string(),
                item_name: t.name.to_string(),
                style,
                model: None,
                files: vec![t.alias_system()],
            },
        ));
    }
    changes.extend(hero_effect_changes);
    changes.sort_by_key(|(index, _)| *index);
    let changes: Vec<Change> = changes.into_iter().map(|(_, change)| change).collect();

    let (shared, dead_defaults) = placement::shared_and_dead_defaults(game, live);

    Ok(Prepared {
        attached_particles,
        edits,
        skip_combine_edits: Vec::new(),
        changes,
        placed: Vec::new(),
        preload_models: Vec::new(),
        preload_particles: Vec::new(),
        bodygroups: Vec::new(),
        hero_skins: Vec::new(),
        bare,
        persona_heroes,
        persona_base_ids,
        shared,
        dead_defaults,
        expected,
        places: Vec::new(),
    })
}

impl Prepared {
    pub(crate) fn world_item(&self, game: &ItemsGame<'_>, slot: &str) -> Option<&[u8]> {
        let default = game.default_item(None, slot)?;
        self.edits.iter().find(|edit| edit.id == default.id).map(|edit| edit.content.as_slice())
    }

    pub(crate) fn set_world_item(&mut self, game: &ItemsGame<'_>, slot: &str, content: Vec<u8>) {
        let index = game.default_item(None, slot).and_then(|default| self.edits.iter().position(|edit| edit.id == default.id));
        if let Some(index) = index {
            self.expected[index].blocks = Block::document(&content).block("visuals").map(|v| v.pairs().count());
            self.edits[index].content = content;
            self.expected[index].marked.clear();
        }
    }

    pub fn referenced_files(&self) -> Vec<String> {
        let mut files = Vec::new();
        for edit in &self.edits {
            for file in referenced_files(&edit.content) {
                if !is_generated_particle(&file) {
                    files.push(file);
                }
            }
        }
        files.sort();
        files.dedup();
        files
    }

    pub fn finish(self, before: &ItemsGame<'_>, vanilla: &[u8], collect_sounds: bool) -> Result<(Patched, Vec<crate::sounds::Swap>)> {
        let mut pairs: Vec<(ItemEdit, Option<Expected>)> = Vec::with_capacity(self.edits.len() + self.skip_combine_edits.len());
        pairs.extend(self.edits.into_iter().zip(self.expected.into_iter().map(Some)));
        pairs.extend(self.skip_combine_edits.into_iter().map(|edit| (edit, None)));
        pairs.sort_by_key(|(edit, _)| edit.range.start);

        let extra_len: usize = pairs.iter().map(|(e, _)| e.content.len()).sum();
        let mut bytes = Vec::with_capacity(vanilla.len() + extra_len);
        let mut new_ranges: Vec<Range<usize>> = Vec::with_capacity(pairs.len());
        let mut at = 0usize;
        for (edit, _) in &pairs {
            if edit.range.start < at || edit.range.end > vanilla.len() {
                return Err(Error::Refused("two picks would rewrite the same item".to_string()));
            }
            bytes.extend_from_slice(&vanilla[at..edit.range.start]);
            let start = bytes.len();
            bytes.extend_from_slice(&edit.content);
            new_ranges.push(start..bytes.len());
            at = edit.range.end;
        }
        bytes.extend_from_slice(&vanilla[at..]);

        let wrong = |detail: String| Error::format("the edited item database", detail);
        let mut edited_blocks: Vec<(&str, Block<'_>)> = Vec::with_capacity(pairs.len());
        let mut block_by_id: FxHashMap<&str, Block<'_>> = FxHashMap::with_capacity_and_hasher(pairs.len(), FxBuildHasher);

        for ((edit, expected), range) in pairs.iter().zip(new_ranges) {
            if range.start == 0 || range.end >= bytes.len() || bytes[range.start - 1] != b'{' || bytes[range.end] != b'}' {
                return Err(wrong(format!("item {} braces are out of place", edit.id)));
            }
            kv::validate(&bytes[range.start - 1..=range.end], "the edited item database")?;
            let Some(original) = before.item(&edit.id) else {
                return Err(wrong(format!("item {} is gone", edit.id)));
            };
            let block = Block::document(&bytes[range.start..range.end]);
            match expected {
                Some(expected) => {
                    if !check_edited_item(before, original, block, expected) {
                        return Err(wrong(format!("item {} did not come out as intended", expected.id)));
                    }
                    edited_blocks.push((edit.id.as_str(), block));
                    block_by_id.insert(edit.id.as_str(), block);
                }
                None => {
                    if !check_skip_combine_item(original, block) {
                        return Err(wrong(format!("item {} did not get skip_model_combine cleanly", edit.id)));
                    }
                }
            }
        }

        for (id, key) in &self.places {
            let expected = before.item(id).and_then(|item| item.block.str(key));
            let actual = block_by_id
                .get(id.as_str())
                .copied()
                .or_else(|| before.item(id).map(|item| item.block))
                .and_then(|block| block.str(key));
            if actual != expected {
                return Err(wrong(format!("item {id} does not name its default model after placement")));
            }
        }

        let swaps = if collect_sounds { crate::sounds::swaps_in_blocks(before, &edited_blocks) } else { Vec::new() };
        Ok((Patched { bytes, changes: self.changes, placed: self.placed, bare: self.bare }, swaps))
    }
}

struct Plan<'g, 'a> {
    default: &'g Item<'a>,
    hero: Option<String>,
    look: Option<Look<'g, 'a>>,
    effects: Vec<Effects<'g, 'a>>,
    extra_effects: Vec<(&'g AttachedEffect<'a>, u32)>,
    emblem: bool,
    trail: bool,
    bare: bool,
    persona_base: bool,
    persona_visuals: Vec<Pair<'a>>,
    extra_visuals: Vec<Pair<'a>>,
}

fn plan_for<'p, 'g, 'a>(plans: &'p mut Vec<Plan<'g, 'a>>, index: &mut FxHashMap<&'a str, usize>, default: &'g Item<'a>, hero: Option<&str>) -> &'p mut Plan<'g, 'a> {
    let at = *index.entry(default.id).or_insert_with(|| {
        let at = plans.len();
        plans.push(Plan {
            default,
            hero: hero.map(str::to_string),
            look: None,
            effects: Vec::new(),
            extra_effects: Vec::new(),
            emblem: false,
            trail: false,
            bare: false,
            persona_base: false,
            persona_visuals: Vec::new(),
            extra_visuals: Vec::new(),
        });
        at
    });
    &mut plans[at]
}

struct HeroEffect<'g, 'a> {
    index: usize,
    hero: String,
    effect: &'g AttachedEffect<'a>,
    style: u32,
}

const MODEL_CARRIER_PRIORITY: &[&str] = &[
    "weapon",
    "offhand_weapon",
    "head",
    "back",
    "armor",
    "shoulder",
    "arms",
    "legs",
    "belt",
    "tail",
    "mount",
];

fn item_has_model(item: &Item<'_>, style: u32) -> bool {
    item.model.is_some()
        || item
            .styles()
            .into_iter()
            .find(|s| s.index == style)
            .is_some_and(|s| s.block.str("model_player").is_some())
}

#[allow(clippy::too_many_arguments)]
fn hero_effect_carrier<'g, 'a>(
    game: &'g ItemsGame<'a>,
    plans: &[Plan<'g, 'a>],
    plan_index: &FxHashMap<&'a str, usize>,
    live: &dyn Fn(&str, &str) -> bool,
    active_personas: &[Persona<'g, 'a>],
    carriers: &[EmblemCarrier<'g, 'a>],
    hero: &str,
    effect: &AttachedEffect<'_>,
) -> Option<&'g Item<'a>> {
    let fallback = || carriers.iter().find(|c| c.hero.eq_ignore_ascii_case(hero)).map(|c| c.default);
    if effect.is_for_couriers() {
        return fallback();
    }
    let persona = active_personas.iter().find(|p| p.hero.eq_ignore_ascii_case(hero));
    let priority = |slot: &str| {
        MODEL_CARRIER_PRIORITY
            .iter()
            .position(|known| known.eq_ignore_ascii_case(slot))
            .unwrap_or(usize::MAX)
    };
    let mut best: Option<([usize; 4], &'g Item<'a>)> = None;
    for (order, (slot, default)) in game.hero_slots(hero).into_iter().enumerate() {
        if !carries_an_emblem(slot) || !live(hero, slot) || persona.is_some_and(|p| p.is_bare_slot(slot)) {
            continue;
        }
        let existing = plan_index.get(default.id).map(|&idx| &plans[idx]);
        if existing.is_some_and(|plan| plan.bare) {
            continue;
        }
        let (is_picked, has_mesh) = match existing.and_then(|plan| plan.look.as_ref()) {
            Some(look) => (look.reported, item_has_model(look.item, look.style)),
            None => (false, item_has_model(default, 0)),
        };
        if !has_mesh {
            continue;
        }
        let semantic_slot = persona
            .and_then(|p| p.parts.iter().find(|part| part.default.id == default.id))
            .and_then(|part| part.worn.as_ref())
            .and_then(|worn| worn.slot.rsplit_once("_persona_").map(|(base, _)| base))
            .unwrap_or(slot);
        let key = [usize::from(default.heroes.len() > 1), usize::from(!is_picked), priority(semantic_slot), order];
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, default));
        }
    }
    best.map(|(_, default)| default).or_else(fallback)
}

struct Emblem<'g, 'a> {
    index: usize,
    item: &'g Item<'a>,
    blocks: Vec<Pair<'a>>,
}

#[derive(Debug)]
pub struct EmblemCarrier<'g, 'a> {
    pub hero: &'a str,
    pub slot: &'g str,
    pub default: &'g Item<'a>,
    pub others: usize,
}

impl EmblemCarrier<'_, '_> {
    pub fn always_worn(&self) -> bool {
        self.others == 0
    }
}

const AMBIENT_SLOT: &str = "ambient_effects";

pub(super) fn carries_an_emblem(slot: &str) -> bool {
    const NOT: [&str; 8] = ["summon", "voice", "costume", "hero_base", "persona_selector", "shapeshift", "taunt", HERO_EFFECT_SLOT];
    !slot.to_ascii_lowercase().starts_with("ability") && !NOT.iter().any(|known| known.eq_ignore_ascii_case(slot)) && items::persona_of(slot).is_empty()
}

pub fn emblem_carriers<'g, 'a>(game: &'g ItemsGame<'a>, picks: &[Pick], live: &dyn Fn(&str, &str) -> bool) -> Vec<EmblemCarrier<'g, 'a>> {
    let active = personas(game, picks, live).unwrap_or_default();
    emblem_carriers_with_personas(game, picks, live, &active)
}

fn emblem_carriers_with_personas<'g, 'a>(
    game: &'g ItemsGame<'a>,
    picks: &[Pick],
    live: &dyn Fn(&str, &str) -> bool,
    active_personas: &[Persona<'g, 'a>],
) -> Vec<EmblemCarrier<'g, 'a>> {
    let to_pick = game.items_to_pick();
    let mut carriers = Vec::new();
    for hero in game.heroes() {
        let persona = active_personas.iter().find(|persona| persona.hero.eq_ignore_ascii_case(hero));
        let slots: Vec<(&'g str, &'g Item<'a>)> = game
            .hero_slots(hero)
            .into_iter()
            .filter(|(slot, _)| {
                carries_an_emblem(slot) && live(hero, slot) && persona.is_none_or(|p| !p.is_bare_slot(slot))
            })
            .collect();
        let others = |slot: &str| to_pick.get(&(hero.to_ascii_lowercase(), slot.to_string())).copied().unwrap_or(0);
        let picked_for = |slot: &str| {
            picks
                .iter()
                .any(|pick| pick.slot.eq_ignore_ascii_case(slot) && pick.hero.as_deref().is_some_and(|owner| owner.eq_ignore_ascii_case(hero)))
                || persona.is_some_and(|p| {
                    p.parts.iter().any(|part| part.slot.eq_ignore_ascii_case(slot) && part.worn.as_ref().is_some_and(|w| w.index.is_some()))
                })
        };
        let first = |fits: &dyn Fn(&str) -> bool| {
            let fitting = || slots.iter().filter(|(slot, _)| fits(slot));
            fitting()
                .find(|(slot, _)| *slot == AMBIENT_SLOT)
                .or_else(|| fitting().find(|(_, default)| item_has_model(default, 0)))
                .or_else(|| fitting().next())
                .copied()
        };
        let always_worn = first(&|slot| others(slot) == 0);
        let fewest_others = || {
            slots
                .iter()
                .min_by_key(|(slot, default)| (others(slot), *slot != AMBIENT_SLOT, !item_has_model(default, 0)))
                .copied()
        };
        if let Some((slot, default)) = always_worn.or_else(|| first(&picked_for)).or_else(fewest_others) {
            carriers.push(EmblemCarrier { hero, slot, default, others: others(slot) });
        }
    }
    carriers
}

struct Look<'g, 'a> {
    index: usize,
    slot: String,
    item: &'g Item<'a>,
    style: u32,
    effect: Option<&'g AttachedEffect<'a>>,
    reported: bool,
}

struct ForAll<'g, 'a> {
    index: usize,
    slot: String,
    item: &'g Item<'a>,
    style: u32,
    blocks: Vec<Pair<'a>>,
}

pub(super) struct Effects<'g, 'a> {
    index: usize,
    pub slot: String,
    pub number: u32,
    pub item: &'g Item<'a>,
    pub style: u32,
}

pub(super) struct Expected {
    pub id: String,
    pub hero: Option<String>,
    pub slot: String,
    pub model: Option<String>,
    pub marked: Vec<(u32, usize)>,
    pub blocks: Option<usize>,
    pub sockets: Option<usize>,
}

fn check_edited_item(before: &ItemsGame<'_>, original: &Item<'_>, block: Block<'_>, expected: &Expected) -> bool {
    let mut name: Option<&str> = None;
    let mut prefab: Option<&str> = None;
    let mut own_slot: Option<&str> = None;
    let mut own_baseitem: Option<&str> = None;
    let mut model: Option<&str> = None;
    let mut heroes: Vec<&str> = Vec::new();
    let mut visuals: Option<Block<'_>> = None;
    let mut static_attributes: Option<Block<'_>> = None;

    for pair in block.pairs() {
        match pair.value {
            Value::Str(value) => {
                if name.is_none() && is(pair.key, "name") {
                    name = as_text(value);
                } else if prefab.is_none() && is(pair.key, "prefab") {
                    prefab = as_text(value);
                } else if own_slot.is_none() && is(pair.key, "item_slot") {
                    own_slot = as_text(value);
                } else if own_baseitem.is_none() && is(pair.key, "baseitem") {
                    own_baseitem = as_text(value);
                } else if model.is_none() && is(pair.key, "model_player") {
                    model = as_text(value);
                } else if is(pair.key, "used_by_heroes") {
                    heroes.extend(as_text(value).filter(|h| is_hero_id(h)));
                }
            }
            Value::Block(inner) => {
                if is(pair.key, "used_by_heroes") {
                    heroes.clear();
                    for hp in inner.pairs() {
                        if hp.value.as_str().is_some_and(|v| v != b"0")
                            && let Some(h) = as_text(hp.key)
                            && is_hero_id(h)
                        {
                            heroes.push(h);
                        }
                    }
                } else if visuals.is_none() && is(pair.key, "visuals") {
                    visuals = Some(inner);
                } else if static_attributes.is_none() && is(pair.key, "static_attributes") {
                    static_attributes = Some(inner);
                }
            }
        }
    }

    if name != original.name || prefab != original.prefab || heroes != original.heroes || model != expected.model.as_deref() {
        return false;
    }

    let still_the_default = before
        .default_item(expected.hero.as_deref(), &expected.slot)
        .is_some_and(|default| default.id == expected.id)
        && match expected.hero.as_deref() {
            Some(_) => own_slot.map_or(original.own_slot.is_none(), |s| s.eq_ignore_ascii_case(&expected.slot)),
            None => {
                let base_preserved = own_baseitem == original.block.str("baseitem").and_then(as_text);
                let orig_own_is_world = original.own_slot.is_some_and(|s| before.world_slot_name(s).is_some());
                let slot_preserved = match own_slot.filter(|s| before.world_slot_name(s).is_some()) {
                    Some(s) => s.eq_ignore_ascii_case(&expected.slot),
                    None => !orig_own_is_world,
                };
                base_preserved && slot_preserved
            }
        };
    if !still_the_default {
        return false;
    }

    for &(number, count) in &expected.marked {
        let actual = visuals.map_or(0, |vis| {
            vis.pairs()
                .filter(|pair| {
                    pair.value
                        .as_block()
                        .and_then(|b| b.str(items::EFFECTS_MARK))
                        .and_then(parse_number)
                        == Some(number)
                })
                .count()
        });
        if actual != count {
            return false;
        }
    }

    if let Some(expected_blocks) = expected.blocks
        && visuals.map_or(0, |v| v.pairs().count()) != expected_blocks
    {
        return false;
    }

    if let Some(expected_sockets) = expected.sockets {
        let actual_sockets = static_attributes.map_or(0, |sa| sa.pairs().filter(|pair| items::socket_number(pair.key).is_some()).count());
        if actual_sockets != expected_sockets {
            return false;
        }
    }

    true
}

fn check_skip_combine_item(original: &Item<'_>, block: Block<'_>) -> bool {
    let name_ok = block.str("name").and_then(as_text) == original.name;
    let skip_ok = block
        .block("visuals")
        .and_then(|vis| vis.str(SKIP_MODEL_COMBINE))
        .is_some_and(|val| val.trim_ascii() == b"1");
    name_ok && skip_ok
}

fn is_hero_id(text: &str) -> bool {
    const PREFIX: &str = "npc_dota_hero_";
    text.len() > PREFIX.len()
        && text.get(..PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
}
