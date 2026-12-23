use crate::error::{Error, Result};
use crate::items::{self, Item, ItemsGame};
use crate::kv::Pair;

use super::rewrite::{as_text, is_stripped_visual, parse_number};
use super::{AMBIENT_SLOT, Pick, carries_an_emblem};

pub(super) const HERO_BASE: &str = "hero_base";
pub const PERSONA_SELECTOR: &str = "persona_selector";
pub(super) const PERSONA_TYPE: &[u8] = b"persona";
const PERSONA_DIRECT_SLOTS: &[&str] = &["shapeshift", "summon", "voice"];

pub fn persona_takes_the_place_of(slot: &str) -> bool {
    let slot = slot.to_ascii_lowercase();
    slot == HERO_BASE || slot == "taunt" || carries_an_emblem(&slot)
}

pub(super) struct Persona<'g, 'a> {
    pub index: usize,
    pub hero: String,
    pub item: &'g Item<'a>,
    pub style: u32,
    pub number: u32,
    pub reported: bool,
    pub base: &'g Item<'a>,
    pub base_slot: &'static str,
    pub parts: Vec<PersonaSlot<'g, 'a>>,
}

pub(super) struct PersonaSlot<'g, 'a> {
    pub slot: &'g str,
    pub default: &'g Item<'a>,
    pub worn: Option<Worn<'g, 'a>>,
}

impl PersonaSlot<'_, '_> {
    pub(super) fn is_bare(&self) -> bool {
        self.worn.is_none() && self.slot != AMBIENT_SLOT
    }
}

pub(super) struct Worn<'g, 'a> {
    pub slot: &'g str,
    pub default: &'g Item<'a>,
    pub item: &'g Item<'a>,
    pub style: u32,
    pub effect: Option<u32>,
    pub index: Option<usize>,
}

impl<'g, 'a> Persona<'g, 'a> {
    pub(super) fn takes(&self, pick: &Pick) -> bool {
        pick.slot.eq_ignore_ascii_case(PERSONA_SELECTOR)
            || self.parts.iter().filter_map(|part| part.worn.as_ref()).any(|worn| worn.slot.eq_ignore_ascii_case(&pick.slot))
    }

    pub(super) fn moved(&self, persona_default: &Item<'a>) -> Option<&'g Item<'a>> {
        let worn_in = |part: &&PersonaSlot<'g, 'a>| part.worn.as_ref().is_some_and(|worn| worn.default.id == persona_default.id);
        self.parts.iter().find(worn_in).map(|part| part.default)
    }

    pub(super) fn is_bare_slot(&self, slot: &str) -> bool {
        self.parts.iter().any(|part| part.slot.eq_ignore_ascii_case(slot) && part.is_bare())
    }

    pub(super) fn mirrored_visuals(&self) -> Vec<Pair<'a>> {
        if self.base_slot == HERO_BASE {
            return Vec::new();
        }
        self.item
            .visuals()
            .into_iter()
            .flat_map(|visuals| visuals.pairs())
            .filter(|pair| {
                pair.value.as_block().is_some_and(|block| {
                    let Some(kind) = block.str("type") else { return false };
                    let excluded_kind = kind.eq_ignore_ascii_case(b"persona")
                        || kind.eq_ignore_ascii_case(b"entity_model")
                        || kind.eq_ignore_ascii_case(b"entity_clientside_model")
                        || kind.eq_ignore_ascii_case(b"hero_model_change")
                        || kind.eq_ignore_ascii_case(b"model")
                        || kind.eq_ignore_ascii_case(b"additional_wearable")
                        || is_stripped_visual(block);
                    let loadout_only = block.str("spawn_in_loadout_only").and_then(as_text).is_some_and(|v| v.trim() == "1");
                    let loadout_asset = block.str("asset").and_then(as_text).is_some_and(|a| a.trim().eq_ignore_ascii_case("npc_dota_loadout_generic"));
                    !excluded_kind
                        && !loadout_only
                        && !loadout_asset
                        && block.str("style").and_then(parse_number).is_none_or(|s| s == self.style)
                })
            })
            .collect()
    }
}

fn persona_number(item: &Item<'_>) -> Option<u32> {
    item.persona_number()
}

pub(super) fn personas<'g, 'a>(game: &'g ItemsGame<'a>, picks: &[Pick], live: &dyn Fn(&str, &str) -> bool) -> Result<Vec<Persona<'g, 'a>>> {
    let mut active: Vec<(usize, String, &'g Item<'a>, u32, u32, bool)> = Vec::new();
    for (index, pick) in picks.iter().enumerate() {
        let Some(hero) = pick.hero.as_deref().filter(|_| pick.slot.eq_ignore_ascii_case(PERSONA_SELECTOR)) else { continue };
        let Some(item) = game.item(&pick.item).filter(|item| game.fits(item, Some(hero), PERSONA_SELECTOR)) else { continue };
        let Some(number) = persona_number(item) else { continue };
        if active.iter().any(|(_, known, ..)| known.eq_ignore_ascii_case(hero)) {
            return Err(Error::Refused(format!("{} is picked more than once", pick.place())));
        }
        active.push((index, hero.to_string(), item, pick.style, number, true));
    }
    for (index, pick) in picks.iter().enumerate() {
        let Some(hero) = pick.hero.as_deref() else { continue };
        if active.iter().any(|(_, known, ..)| known.eq_ignore_ascii_case(hero)) {
            continue;
        }
        let Some(number) = items::persona_number_of(&pick.slot) else { continue };
        let has_normal_conflict = picks.iter().any(|other| {
            other.hero.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(hero)) && persona_takes_the_place_of(&other.slot)
        });
        if has_normal_conflict {
            continue;
        }
        if let Some(item) = game.items_for(Some(hero), PERSONA_SELECTOR).into_iter().find(|item| persona_number(item) == Some(number)) {
            active.push((index, hero.to_string(), item, 0, number, false));
        }
    }

    let mut found: Vec<Persona<'g, 'a>> = Vec::new();
    for (index, hero, item, style, number, reported) in active {
        let place = format!("{}'s {} slot", items::hero_short_name(&hero), PERSONA_SELECTOR);
        let (base, base_slot) = match game.default_item(Some(&hero), HERO_BASE) {
            Some(base) => (base, HERO_BASE),
            None => (
                game.default_item(Some(&hero), PERSONA_SELECTOR)
                    .ok_or_else(|| Error::NotFound(format!("the game has no default item for {place}")))?,
                PERSONA_SELECTOR,
            ),
        };
        let suffix = format!("_persona_{number}");
        let slots = game.hero_slots(&hero);
        let worn_by_hero: Vec<(&'g str, &'g Item<'a>)> = slots
            .iter()
            .copied()
            .filter(|(slot, _)| items::persona_of(slot).is_empty() && carries_an_emblem(slot) && live(&hero, slot))
            .collect();
        let mut parts: Vec<Worn<'g, 'a>> = Vec::new();
        let mut direct_parts: Vec<PersonaSlot<'g, 'a>> = Vec::new();
        for (slot, default) in slots.iter().copied() {
            let Some(stands_for) = slot.to_ascii_lowercase().strip_suffix(&suffix).map(str::to_string) else { continue };
            if !live(&hero, slot) {
                continue;
            }
            let mut matching = picks.iter().enumerate().filter(|(_, other)| {
                other.hero.as_deref().is_some_and(|owner| owner.eq_ignore_ascii_case(&hero)) && other.slot.eq_ignore_ascii_case(slot)
            });
            let picked = matching.next();
            if let Some((_, duplicate)) = matching.next() {
                return Err(Error::Refused(format!("{} is picked more than once", duplicate.place())));
            }
            let worn = match picked {
                Some((at, other)) => {
                    let part = game.item(&other.item).filter(|part| game.fits(part, Some(&hero), slot));
                    let part = part.ok_or_else(|| Error::NotFound(format!("{} does not go in {}", other.item, other.place())))?;
                    Worn {
                        slot,
                        default,
                        item: part,
                        style: if part.switches_styles_itself() { 0 } else { other.style },
                        effect: other.effect,
                        index: Some(at),
                    }
                }
                None => Worn { slot, default, item: default, style: 0, effect: None, index: None },
            };
            if carries_an_emblem(&stands_for) {
                parts.push(worn);
            } else if (PERSONA_DIRECT_SLOTS.contains(&stands_for.as_str())
                || (stands_for.starts_with("ability") && items::effects_slot(&stands_for).is_none()))
                && let Some((hero_slot, hero_default)) = slots.iter().copied().find(|(s, _)| s.eq_ignore_ascii_case(&stands_for) && live(&hero, s))
            {
                let hero_picked = picks.iter().any(|other| {
                    other.hero.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&hero)) && other.slot.eq_ignore_ascii_case(hero_slot)
                });
                if !hero_picked && hero_default.heroes.len() == 1 {
                    direct_parts.push(PersonaSlot { slot: hero_slot, default: hero_default, worn: Some(worn) });
                }
            }
        }
        let mut placed: Vec<Option<Worn<'g, 'a>>> = worn_by_hero.iter().map(|_| None).collect();
        let mut with_model: Vec<Worn<'g, 'a>> = Vec::new();
        let mut without_model: Vec<Worn<'g, 'a>> = Vec::new();
        for part in parts {
            if part_has_model(&part) {
                with_model.push(part);
            } else {
                without_model.push(part);
            }
        }
        let stands_for_slot = |part: &Worn<'_, '_>| part.slot[..part.slot.len() - suffix.len()].to_ascii_lowercase();
        let exact_pos = |stands_for: &str| worn_by_hero.iter().position(|(slot, _)| slot.eq_ignore_ascii_case(stands_for));
        let find_free = |placed: &[Option<Worn<'_, '_>>], pred: &dyn Fn(&str, &Item<'_>) -> bool| {
            placed
                .iter()
                .zip(&worn_by_hero)
                .position(|(taken, (slot, default))| taken.is_none() && pred(slot, default))
        };

        let mut homeless_with_model: Vec<Worn<'g, 'a>> = Vec::new();
        for part in with_model {
            let stands_for = stands_for_slot(&part);
            if let Some(at) = exact_pos(&stands_for)
                && worn_by_hero[at].1.model.is_some()
                && placed[at].is_none()
            {
                placed[at] = Some(part);
            } else {
                homeless_with_model.push(part);
            }
        }
        for part in homeless_with_model {
            let stands_for = stands_for_slot(&part);
            let no_persona_match = |slot: &str| !parts_stand_for(slots.as_slice(), slot, &suffix);
            let free = find_free(&placed, &|slot, default| default.model.is_some() && slot != AMBIENT_SLOT && no_persona_match(slot))
                .or_else(|| find_free(&placed, &|slot, default| default.model.is_some() && slot != AMBIENT_SLOT))
                .or_else(|| find_free(&placed, &|_, default| default.model.is_some()))
                .or_else(|| exact_pos(&stands_for).filter(|&at| placed[at].is_none()))
                .or_else(|| find_free(&placed, &|slot, _| slot != AMBIENT_SLOT && no_persona_match(slot)))
                .or_else(|| find_free(&placed, &|slot, _| slot != AMBIENT_SLOT))
                .or_else(|| find_free(&placed, &|_, _| true));
            match free {
                Some(at) => placed[at] = Some(part),
                None => return Err(Error::Refused(format!("{place}: the hero has no slot left for the persona's {}", part.slot))),
            }
        }

        let mut homeless_without_model: Vec<Worn<'g, 'a>> = Vec::new();
        for part in without_model {
            let stands_for = stands_for_slot(&part);
            if let Some(at) = exact_pos(&stands_for)
                && worn_by_hero[at].1.model.is_none()
                && placed[at].is_none()
            {
                placed[at] = Some(part);
            } else {
                homeless_without_model.push(part);
            }
        }
        for part in homeless_without_model {
            let stands_for = stands_for_slot(&part);
            let no_persona_match = |slot: &str| !parts_stand_for(slots.as_slice(), slot, &suffix);
            let free = find_free(&placed, &|slot, default| default.model.is_none() && slot != AMBIENT_SLOT && no_persona_match(slot))
                .or_else(|| find_free(&placed, &|slot, default| default.model.is_none() && slot != AMBIENT_SLOT))
                .or_else(|| exact_pos(&stands_for).filter(|&at| placed[at].is_none()))
                .or_else(|| find_free(&placed, &|slot, _| slot != AMBIENT_SLOT && no_persona_match(slot)))
                .or_else(|| find_free(&placed, &|slot, _| slot != AMBIENT_SLOT))
                .or_else(|| find_free(&placed, &|_, _| true));
            match free {
                Some(at) => placed[at] = Some(part),
                None => return Err(Error::Refused(format!("{place}: the hero has no slot left for the persona's {}", part.slot))),
            }
        }
        let mut mapped: Vec<PersonaSlot<'g, 'a>> = worn_by_hero.iter().zip(placed).map(|((slot, default), worn)| PersonaSlot { slot, default, worn }).collect();
        mapped.extend(direct_parts);
        found.push(Persona { index, hero, item, style, number, reported, base, base_slot, parts: mapped });
    }
    Ok(found)
}

fn part_has_model(part: &Worn<'_, '_>) -> bool {
    part.item.model.is_some()
        || part.item.styles().into_iter().any(|s| {
            (part.item.switches_styles_itself() || s.index == part.style)
                && s.block.str("model_player").is_some()
        })
}

fn parts_stand_for(slots: &[(&str, &Item<'_>)], slot: &str, suffix: &str) -> bool {
    slots.iter().any(|(other, _)| other.eq_ignore_ascii_case(&format!("{slot}{suffix}")))
}
