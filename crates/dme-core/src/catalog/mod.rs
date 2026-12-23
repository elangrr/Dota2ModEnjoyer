mod build;
mod cache;

#[cfg(test)]
mod tests;

use std::borrow::Borrow;
use std::collections::HashMap;
use std::ops::Deref;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::apply::Pick;
use crate::dota::DotaInstall;
use crate::effects;
use crate::error::Result;
use crate::hash;
use crate::heroes::Attribute;
use crate::items::{self, ItemsGame};
use crate::map_effect;
use crate::names::Names;
use crate::trails;
use crate::trees;
use crate::vpk::Archive;

pub use build::read_names;
pub use cache::clear_cache;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub heroes: Vec<Hero>,
    pub every_hero: Vec<(String, String)>,
    pub plain_heroes: Vec<Hero>,
    pub world: Vec<Slot>,
    pub rarities: Vec<Rarity>,
    #[serde(default, serialize_with = "serialize_arc_effects", deserialize_with = "deserialize_arc_effects")]
    pub hero_effects: Arc<[Effect]>,
    pub lost_files: Vec<String>,
    pub moved_files: Vec<(String, String)>,
    pub english: HashMap<String, String>,
    #[doc(hidden)]
    #[serde(skip)]
    pub hero_index: HashMap<String, (bool, usize)>,
    #[doc(hidden)]
    #[serde(skip)]
    pub all_hero_order: Vec<(bool, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub id: u32,
    pub name: String,
    pub for_couriers: bool,
    #[serde(default)]
    pub colorable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_color: Option<[u8; 3]>,
}

#[repr(transparent)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effects(Arc<[Effect]>);

impl Effects {
    pub fn empty() -> Self {
        static EMPTY: OnceLock<Arc<[Effect]>> = OnceLock::new();
        Self(Arc::clone(EMPTY.get_or_init(|| Arc::from([]))))
    }

    pub fn as_arc(&self) -> &Arc<[Effect]> {
        &self.0
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for Effects {
    fn default() -> Self {
        Self::empty()
    }
}

impl Deref for Effects {
    type Target = [Effect];

    #[inline]
    fn deref(&self) -> &[Effect] {
        &self.0
    }
}

impl AsRef<[Effect]> for Effects {
    #[inline]
    fn as_ref(&self) -> &[Effect] {
        &self.0
    }
}

impl Borrow<[Effect]> for Effects {
    #[inline]
    fn borrow(&self) -> &[Effect] {
        &self.0
    }
}

impl<'a> IntoIterator for &'a Effects {
    type Item = &'a Effect;
    type IntoIter = std::slice::Iter<'a, Effect>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl From<Arc<[Effect]>> for Effects {
    fn from(arc: Arc<[Effect]>) -> Self {
        Self(arc)
    }
}

impl From<Vec<Effect>> for Effects {
    fn from(vec: Vec<Effect>) -> Self {
        if vec.is_empty() {
            Self::empty()
        } else {
            Self(Arc::from(vec))
        }
    }
}

impl From<&[Effect]> for Effects {
    fn from(slice: &[Effect]) -> Self {
        if slice.is_empty() {
            Self::empty()
        } else {
            Self(Arc::from(slice))
        }
    }
}

impl<const N: usize> From<[Effect; N]> for Effects {
    fn from(array: [Effect; N]) -> Self {
        if N == 0 {
            Self::empty()
        } else {
            Self(Arc::from(array))
        }
    }
}

impl PartialEq<[Effect]> for Effects {
    fn eq(&self, other: &[Effect]) -> bool {
        self.0.as_ref() == other
    }
}

impl PartialEq<&[Effect]> for Effects {
    fn eq(&self, other: &&[Effect]) -> bool {
        self.0.as_ref() == *other
    }
}

impl PartialEq<Vec<Effect>> for Effects {
    fn eq(&self, other: &Vec<Effect>) -> bool {
        self.0.as_ref() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[Effect; N]> for Effects {
    fn eq(&self, other: &[Effect; N]) -> bool {
        self.0.as_ref() == other.as_slice()
    }
}

impl Serialize for Effects {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Effects {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        Vec::<Effect>::deserialize(deserializer).map(Self::from)
    }
}

fn serialize_arc_effects<S: Serializer>(effects: &Arc<[Effect]>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    effects.as_ref().serialize(serializer)
}

fn deserialize_arc_effects<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Arc<[Effect]>, D::Error> {
    Vec::<Effect>::deserialize(deserializer).map(Arc::from)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gap {
    Files,
    ArcanaLevel,
    Checkered,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rarity {
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
}

pub const NO_COLOR: [u8; 3] = [0xb0, 0xb0, 0xb0];

#[derive(Debug, Serialize, Deserialize)]
pub struct Hero {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub attribute: Option<Attribute>,
    pub picture: Option<String>,
    pub sets: Vec<Set>,
    pub slots: Vec<Slot>,
}

impl Hero {
    pub fn fits(&self, wanted: &str) -> Option<u8> {
        if wanted.is_empty() {
            return Some(0);
        }
        if wanted.is_ascii() {
            let name_fits = ascii_fits(&self.name, wanted, false);
            if name_fits == Some(0) {
                return Some(0);
            }
            let mut best = name_fits;
            for alias in &self.aliases {
                let rank = if alias.is_ascii() {
                    ascii_fits(alias, wanted, true)
                } else {
                    unicode_fits(alias, wanted, true)
                };
                if let Some(rank) = rank {
                    best = Some(best.map_or(rank, |prev| prev.min(rank)));
                    if best == Some(0) {
                        return Some(0);
                    }
                }
            }
            return best;
        }
        let mut best = unicode_fits(&self.name, wanted, false);
        if best == Some(0) {
            return Some(0);
        }
        for alias in &self.aliases {
            if let Some(rank) = unicode_fits(alias, wanted, true) {
                best = Some(best.map_or(rank, |prev| prev.min(rank)));
                if best == Some(0) {
                    return Some(0);
                }
            }
        }
        best
    }
}

fn ascii_fits(text: &str, wanted: &str, exact_is_zero: bool) -> Option<u8> {
    if !text.is_ascii() {
        return unicode_fits(text, wanted, exact_is_zero);
    }
    let bytes = text.as_bytes();
    let needle = wanted.as_bytes();
    let starts_with_ci = |hay: &[u8]| hay.len() >= needle.len() && hay[..needle.len()].eq_ignore_ascii_case(needle);
    if exact_is_zero {
        if bytes.eq_ignore_ascii_case(needle) {
            return Some(0);
        }
    } else if starts_with_ci(bytes) {
        return Some(0);
    }
    if text.split([' ', '-', '\'']).any(|word| starts_with_ci(word.as_bytes())) {
        return Some(1);
    }
    if bytes.windows(needle.len()).any(|win| win.eq_ignore_ascii_case(needle)) {
        return Some(2);
    }
    None
}

fn unicode_fits(text: &str, wanted: &str, exact_is_zero: bool) -> Option<u8> {
    let lower = text.to_lowercase();
    if exact_is_zero {
        if lower == wanted {
            return Some(0);
        }
    } else if lower.starts_with(wanted) {
        return Some(0);
    }
    if lower.split([' ', '-', '\'']).any(|word| word.starts_with(wanted)) {
        Some(1)
    } else if lower.contains(wanted) {
        Some(2)
    } else {
        None
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Set {
    pub key: String,
    pub name: String,
    pub picture: Option<String>,
    pub pieces: Vec<Pick>,
    pub rarity: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Slot {
    pub id: String,
    pub name: String,
    pub default: Entry,
    pub items: Vec<Entry>,
    pub effects: Effects,
    pub shared_with: Vec<Sharer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharer {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub picture: Option<String>,
    pub styles: Vec<StyleEntry>,
    pub rarity: Option<usize>,
    pub worn_in: Option<String>,
    pub gaps: Vec<Gap>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleEntry {
    pub index: u32,
    pub name: String,
    pub picture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

pub const NAME_FILES: [&str; 3] = ["items", "dota", "abilities"];

pub fn names_file(file: &str, language: &str) -> String {
    format!("resource/localization/{file}_{language}.txt")
}

pub trait Words: Sync {
    fn preview(&self, slot: &str) -> String {
        format!("{slot} (view only)")
    }
    fn persona(&self, slot: &str) -> String {
        format!("Persona {slot}")
    }
    fn effects_of(&self, ability: &str, persona: bool) -> String {
        if persona { format!("Persona {ability} effects") } else { format!("{ability} effects") }
    }
    fn level(&self, number: u32) -> String {
        format!("Level {number}")
    }
    fn style(&self, number: u32) -> String {
        format!("Style {number}")
    }
    fn no_emblem(&self) -> String {
        "No emblem".to_string()
    }
    fn trails(&self) -> String {
        "Walk trail".to_string()
    }
    fn no_trail(&self) -> String {
        "No walk trail".to_string()
    }
    fn trees(&self) -> String {
        "Trees".to_string()
    }
    fn own_trees(&self) -> String {
        "The map's own trees".to_string()
    }
    fn map_as_it_is(&self) -> String {
        "The map as it is".to_string()
    }
    fn event_kind(&self, kind: &effects::Kind, _game_name: Option<&str>) -> String {
        kind.name.to_string()
    }
    fn tree_kind(&self, kind: &trees::Kind) -> String {
        kind.name.to_string()
    }
    fn trail_kind(&self, trail: &trails::Trail) -> String {
        trail.name.to_string()
    }
    fn trail_default_color(&self) -> String {
        "Default".to_string()
    }
    fn prismatic_color(&self, color: &trails::PrismaticColor) -> String {
        color.name.to_string()
    }
}

pub struct English;

impl Words for English {}

impl Catalog {
    pub fn load(archive: &Archive) -> Result<Catalog> {
        Catalog::load_in(archive, "english", &English)
    }

    pub fn load_in(archive: &Archive, language: &str, words: &dyn Words) -> Result<Catalog> {
        build::load_in(archive, language, words)
    }

    pub fn load_cached(dota: &DotaInstall, archive: &Archive, language: &str, words: &dyn Words, cache_dir: &Path) -> Result<Catalog> {
        let build = dota.version().map(|v| v.build).unwrap_or_default();
        let stamp = cache::archive_stamp(&dota.game_archive());
        let cache_file = (!build.is_empty()).then(|| cache::cache_path(cache_dir, &build, language));
        if let (Some(path), Some(stamp)) = (&cache_file, stamp)
            && let Some(catalog) = cache::read_cached(path, &build, language, stamp)
        {
            return Ok(catalog);
        }

        let catalog = Catalog::load_in(archive, language, words)?;
        if let (Some(path), Some(stamp)) = (cache_file, stamp) {
            cache::write_cached(&path, cache_dir, &build, language, stamp, &catalog);
        }
        Ok(catalog)
    }

    pub fn build(game: &ItemsGame<'_>, names: &Names, archive: &Archive) -> Catalog {
        Catalog::build_in(game, names, None, archive, &English)
    }

    pub fn build_in(game: &ItemsGame<'_>, names: &Names, english: Option<&Names>, archive: &Archive, words: &dyn Words) -> Catalog {
        build::build_in(game, names, english, archive, words)
    }

    pub fn rebuild_indexes(&mut self) {
        let mut hero_index = HashMap::with_capacity(self.heroes.len() + self.plain_heroes.len());
        let mut all_hero_order = Vec::with_capacity(self.heroes.len() + self.plain_heroes.len());
        for (i, hero) in self.heroes.iter().enumerate() {
            hero_index.insert(hero.id.to_ascii_lowercase(), (true, i));
            all_hero_order.push((true, i));
        }
        for (i, hero) in self.plain_heroes.iter().enumerate() {
            hero_index.insert(hero.id.to_ascii_lowercase(), (false, i));
            all_hero_order.push((false, i));
        }
        all_hero_order.sort_by_cached_key(|&(pickable, i)| {
            let hero = if pickable { &self.heroes[i] } else { &self.plain_heroes[i] };
            hero.name.to_lowercase()
        });
        self.hero_index = hero_index;
        self.all_hero_order = all_hero_order;
    }

    fn lookup_hero_ref(&self, id: &str) -> Option<(bool, usize)> {
        hash::with_ascii_lower(id, |lower| self.hero_index.get(lower).copied())
    }

    pub fn hero(&self, id: &str) -> Option<&Hero> {
        if !self.hero_index.is_empty() {
            return match self.lookup_hero_ref(id) {
                Some((true, i)) => self.heroes.get(i),
                _ => None,
            };
        }
        self.heroes.iter().find(|hero| hero.id.eq_ignore_ascii_case(id))
    }

    pub fn any_hero(&self, id: &str) -> Option<&Hero> {
        if !self.hero_index.is_empty() {
            return match self.lookup_hero_ref(id) {
                Some((true, i)) => self.heroes.get(i),
                Some((false, i)) => self.plain_heroes.get(i),
                None => None,
            };
        }
        self.hero(id).or_else(|| self.plain_heroes.iter().find(|hero| hero.id.eq_ignore_ascii_case(id)))
    }

    pub fn hero_by_id(&self, id: &str) -> Option<&Hero> {
        self.any_hero(id)
    }

    pub fn all_heroes(&self) -> Vec<&Hero> {
        if !self.all_hero_order.is_empty() {
            return self
                .all_hero_order
                .iter()
                .filter_map(|&(pickable, i)| if pickable { self.heroes.get(i) } else { self.plain_heroes.get(i) })
                .collect();
        }
        let mut all: Vec<&Hero> = self.heroes.iter().chain(&self.plain_heroes).collect();
        all.sort_by_cached_key(|hero| hero.name.to_lowercase());
        all
    }

    pub fn slots(&self, hero: Option<&str>) -> &[Slot] {
        match hero {
            Some(hero) => self.hero(hero).map_or(&[][..], |hero| hero.slots.as_slice()),
            None => &self.world,
        }
    }

    pub fn slot(&self, hero: Option<&str>, slot: &str) -> Option<&Slot> {
        self.slots(hero).iter().find(|known| known.id.eq_ignore_ascii_case(slot))
    }

    pub fn entry(&self, pick: &Pick) -> Option<&Entry> {
        self.slot(pick.hero.as_deref(), &pick.slot)?.entry(&pick.item)
    }

    pub fn settled(&self, pick: &Pick) -> Option<Pick> {
        if let Some(hero) = pick.hero.as_deref()
            && pick.slot.eq_ignore_ascii_case(crate::apply::HERO_EFFECT_SLOT)
        {
            self.any_hero(hero)?;
            let id = pick.item.parse::<u32>().ok()?;
            let effect = self.hero_effects.iter().find(|effect| effect.id == id)?;
            let style = if effect.colorable && (pick.style == 0 || trails::prismatic_color(pick.style).is_some()) {
                pick.style
            } else {
                0
            };
            return Some(Pick { style, effect: None, item: id.to_string(), ..pick.clone() });
        }
        if trails::is_pick(pick) {
            let (item, raw_style) = match trails::canonical_legacy(&pick.item) {
                Some((canonical, default_style)) => (
                    canonical.to_string(),
                    if pick.style == 0 { default_style } else { pick.style },
                ),
                None => (pick.item.clone(), pick.style),
            };
            let slot = self.slot(None, &pick.slot)?;
            let entry = slot.entry(&item)?;
            let style = if entry.has_style(raw_style) { raw_style } else { entry.first_style() };
            return Some(Pick { item, style, effect: None, ..pick.clone() });
        }
        let slot = self.slot(pick.hero.as_deref(), &pick.slot)?;
        if slot.is_preview_only() {
            return None;
        }
        let entry = slot.entry(&pick.item)?;
        let style = if entry.has_style(pick.style) { pick.style } else { entry.first_style() };
        let effect = pick.effect.filter(|&id| slot.effect(id).is_some() || (id == 0 && pick.default_courier_effect().is_some()));
        Some(Pick { style, effect, ..pick.clone() })
    }
}

impl Slot {
    pub fn is_preview_only(&self) -> bool {
        self.id.starts_with("preview_")
    }

    pub fn entry(&self, item: &str) -> Option<&Entry> {
        self.items.iter().find(|entry| entry.id == item)
    }

    pub fn effect(&self, id: u32) -> Option<&Effect> {
        self.effects.iter().find(|effect| effect.id == id)
    }

    pub fn is_for_an_event(&self) -> bool {
        effects::kind_of(&self.id).is_some()
    }

    pub fn is_for_an_emblem(&self) -> bool {
        self.id == effects::EMBLEM_SLOT
    }

    pub fn is_for_trails(&self) -> bool {
        self.id == trails::SLOT
    }

    pub fn is_for_trees(&self) -> bool {
        self.id == trees::SLOT
    }

    pub fn is_for_the_map(&self) -> bool {
        self.id == map_effect::SLOT
    }

    pub fn is_for_effects(&self) -> bool {
        items::effects_slot(&self.id).is_some()
    }

    pub fn group(&self) -> Group {
        Group::of(&self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    HeroOverlays,
    Worn,
    Effects,
    Persona,
    PersonaEffects,
    Events,
    Experiments,
}

impl Group {
    pub(super) fn of(slot: &str) -> Group {
        if slot == trails::SLOT || slot == effects::EMBLEM_SLOT || matches!(slot, "head_effect" | "death_effect") {
            return Group::HeroOverlays;
        }
        if effects::kind_of(slot).is_some() {
            return Group::Events;
        }
        if slot == trees::SLOT || slot == map_effect::SLOT {
            return Group::Experiments;
        }
        let persona = !items::persona_of(slot).is_empty() || slot.eq_ignore_ascii_case(PERSONA_SELECTOR);
        match (persona, items::effects_slot(slot).is_some()) {
            (false, false) => Group::Worn,
            (false, true) => Group::Effects,
            (true, false) => Group::Persona,
            (true, true) => Group::PersonaEffects,
        }
    }
}

pub(super) const PERSONA_SELECTOR: &str = "persona_selector";

impl Entry {
    pub fn has_style(&self, index: u32) -> bool {
        if self.styles.is_empty() { index == 0 } else { self.styles.iter().any(|style| style.index == index) }
    }

    pub fn first_style(&self) -> u32 {
        self.styles.first().map_or(0, |style| style.index)
    }

    pub fn in_style(&self, index: u32) -> (Option<&str>, Option<&str>) {
        match self.styles.iter().find(|style| style.index == index) {
            Some(style) => (Some(&style.name), style.picture.as_deref().or(self.picture.as_deref())),
            None => (None, self.picture.as_deref()),
        }
    }
}
