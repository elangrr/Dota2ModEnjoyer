use std::cmp::Reverse;
use std::path::Path;

use dme_core::apply::{self, EffectsFor, HERO_EFFECT_SLOT, PERSONA_SELECTOR, Pick};
use dme_core::catalog::{Catalog, Hero, Set};
use dme_core::loadout::Loadout;
use dme_core::{fsutil, items};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemPreset {
    HighRarity,
    SurpriseMe,
}

impl ItemPreset {
    pub fn name(self) -> &'static str {
        match self {
            Self::HighRarity => tr!(HighRarity),
            Self::SurpriseMe => tr!(SurpriseMe),
        }
    }

    pub fn pick(self, catalog: &Catalog, current: &Loadout) -> (Loadout, usize) {
        let mut next = current.clone();
        let mut heroes = 0;
        for hero in &catalog.heroes {
            let gear: Vec<_> = current.of(Some(&hero.id)).filter(|p| !p.slot.eq_ignore_ascii_case(HERO_EFFECT_SLOT)).collect();
            let worn = |set: &Set| set.pieces.iter().all(|piece| gear.iter().any(|p| p.slot.eq_ignore_ascii_case(&piece.slot) && p.item == piece.item));
            let unchanged = |set: &Set| gear.len() == set.pieces.len() && worn(set);
            let choices = hero.sets.iter().filter(|set| fits(hero, set, &next));
            let chosen = match self {
                Self::HighRarity => choices.filter_map(|set| {
                    let rank = set.rarity?;
                    let rarity = catalog.rarities.get(rank)?;
                    (!rarity.id.eq_ignore_ascii_case("seasonal")).then_some((rank, set))
                }).max_by_key(|(rank, set)| (*rank, worn(set), set.pieces.len(), Reverse(&set.key))).map(|(_, set)| set),
                Self::SurpriseMe => {
                    let mut sets: Vec<_> = choices.collect();
                    if sets.iter().any(|set| !unchanged(set)) {
                        sets.retain(|set| !unchanged(set));
                    }
                    fastrand::choice(sets)
                }
            };
            let Some(set) = chosen else { continue };
            heroes += 1;
            if unchanged(set) {
                continue;
            }
            for piece in gear {
                next.clear(Some(&hero.id), &piece.slot);
            }
            for piece in &set.pieces {
                next.set(piece.clone());
            }
        }
        (next, heroes)
    }
}

fn fits(hero: &Hero, set: &Set, loadout: &Loadout) -> bool {
    let mut persona = None;
    for (i, piece) in set.pieces.iter().enumerate() {
        if piece.hero.as_deref() != Some(&hero.id) || set.pieces[..i].iter().any(|p| p.slot.eq_ignore_ascii_case(&piece.slot)) {
            return false;
        }
        let Some(slot) = hero.slots.iter().find(|slot| slot.id == piece.slot) else { return false };
        let Some(entry) = slot.entry(&piece.item) else { return false };
        if slot.is_preview_only() || !entry.gaps.is_empty() || !entry.has_style(piece.style)
            || slot.shared_with.iter().any(|other| loadout.get(Some(&other.id), &slot.id).is_some())
        {
            return false;
        }
        if slot.id == PERSONA_SELECTOR {
            let Some(number) = entry.persona else { return false };
            persona = Some(number);
        }
    }
    !set.pieces.is_empty() && set.pieces.iter().all(|piece| match items::persona_number_of(&piece.slot) {
        Some(number) => persona == Some(number),
        None => persona.is_none() || !apply::persona_takes_the_place_of(&piece.slot),
    })
}

pub const LONGEST_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub picks: Vec<Pick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects_for: Option<EffectsFor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presets {
    presets: Vec<Preset>,
}

impl Presets {
    pub fn load(path: &Path) -> dme_core::Result<Presets> {
        Ok(fsutil::read_saved(path)?.unwrap_or_default())
    }

    pub fn save(&self, path: &Path) -> dme_core::Result<()> {
        if let Some(folder) = path.parent() {
            fsutil::create_dir_all(folder)?;
        }
        fsutil::save_with_backup(path, self)
    }

    pub fn all(&self) -> &[Preset] {
        &self.presets
    }

    pub fn keep(&mut self, name: &str, picks: &[Pick], effects_for: Option<&EffectsFor>) -> Option<String> {
        let name = tidied(name);
        if name.is_empty() || picks.is_empty() {
            return None;
        }
        let preset = Preset { name: name.clone(), picks: picks.to_vec(), effects_for: effects_for.cloned() };
        match place_of(&self.presets, &name) {
            Some(place) => self.presets[place] = preset,
            None => self.presets.push(preset),
        }
        Some(name)
    }

    pub fn rename(&mut self, place: usize, name: &str) -> bool {
        let name = tidied(name);
        if name.is_empty() || self.is_taken(place, &name) {
            return false;
        }
        let Some(preset) = self.presets.get_mut(place) else { return false };
        preset.name = name;
        true
    }

    pub fn is_taken(&self, place: usize, name: &str) -> bool {
        let lower = tidied(name).to_lowercase();
        self.presets.iter().enumerate().any(|(other, known)| other != place && known.name.to_lowercase() == lower)
    }

    pub fn free_name(&self, name: &str) -> String {
        let name = tidied(name);
        let (mut free, mut number) = (name.clone(), 1);
        while place_of(&self.presets, &free).is_some() {
            number += 1;
            let end = format!(" {number}");
            let start: String = name.chars().take(LONGEST_NAME.saturating_sub(end.len())).collect();
            free = format!("{}{end}", start.trim_end());
        }
        free
    }

    pub fn forget(&mut self, place: usize) -> Option<Preset> {
        (place < self.presets.len()).then(|| self.presets.remove(place))
    }
}

fn tidied(name: &str) -> String {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST_NAME).collect();
    name.trim().to_string()
}

pub fn place_of(presets: &[Preset], name: &str) -> Option<usize> {
    let name = tidied(name);
    let lower = name.to_lowercase();
    let same = presets.iter().position(|known| known.name == name);
    same.or_else(|| presets.iter().position(|known| known.name.to_lowercase() == lower))
}

pub fn settled_scope(catalog: &Catalog, effects_for: &EffectsFor) -> (EffectsFor, usize) {
    let EffectsFor::These(heroes) = effects_for else { return (effects_for.clone(), 0) };
    let mut there: Vec<String> = Vec::new();
    let mut gone = 0;
    for hero in heroes {
        match catalog.any_hero(hero) {
            Some(known) if !there.iter().any(|kept| kept.eq_ignore_ascii_case(&known.id)) => there.push(known.id.clone()),
            Some(_) => {}
            None => gone += 1,
        }
    }
    (EffectsFor::These(there), gone)
}

pub fn same_scope(a: &EffectsFor, b: &EffectsFor) -> bool {
    let (EffectsFor::These(a), EffectsFor::These(b)) = (a, b) else { return a == b };
    let within = |some: &[String], all: &[String]| some.iter().all(|hero| all.iter().any(|other| other.eq_ignore_ascii_case(hero)));
    within(a, b) && within(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::catalog::{Entry, Gap, Rarity, Sharer, Slot};

    fn outfit(hero: &str, rank: usize, pieces: &[(&str, &str)]) -> Set {
        let picks = pieces.iter().map(|(slot, id)| Pick::hero(hero, slot, id)).collect();
        Set { key: pieces[0].1.into(), name: String::new(), picture: None, pieces: picks, rarity: Some(rank) }
    }

    fn with_sets(id: &str, sets: Vec<Set>) -> Hero {
        let entry = |item: &str| Entry {
            id: item.into(), name: item.into(), picture: None, styles: Vec::new(), rarity: None,
            worn_in: None, persona: None, gaps: Vec::new(),
        };
        let mut slots: Vec<Slot> = Vec::new();
        for p in sets.iter().flat_map(|set| &set.pieces) {
            if !slots.iter().any(|s| s.id == p.slot) {
                slots.push(Slot {
                    id: p.slot.clone(), name: p.slot.clone(), default: entry(&format!("{id}_{}", p.slot)),
                    items: vec![], effects: Default::default(), shared_with: vec![],
                });
            }
            let slot = slots.iter_mut().find(|s| s.id == p.slot).unwrap();
            slot.items.push(Entry { persona: (p.slot == PERSONA_SELECTOR).then_some(1), ..entry(&p.item) });
        }
        Hero { id: id.into(), name: id.into(), sets, slots, aliases: Vec::new(), picture: None, attribute: None }
    }

    fn with_heroes(heroes: Vec<Hero>) -> Catalog {
        let rarities = ["mythical", "immortal", "arcana", "seasonal"].map(|id| Rarity { id: id.into(), name: id.into(), color: [0; 3] });
        let mut catalog = Catalog { heroes, rarities: rarities.into(), ..Default::default() };
        catalog.rebuild_indexes();
        catalog
    }

    #[test]
    fn highest_rarity_is_per_set_and_per_hero_and_never_fills_spare_slots_with_other_gear() {
        let mut axe = with_sets("axe", vec![
            outfit("axe", 0, &[("weapon", "1"), ("back", "2"), ("arms", "3")]),
            outfit("axe", 1, &[("weapon", "4"), ("head", "5")]),
            outfit("axe", 3, &[("weapon", "6"), ("head", "7")]),
        ]);
        axe.slots[0].items[0].rarity = Some(2);
        let catalog = with_heroes(vec![axe, with_sets("io", vec![outfit("io", 0, &[("head", "9")])]), with_sets("kez", vec![])]);
        let unchanged = [
            Pick::world("courier", "12").with_effect(Some(15)).styled(3),
            Pick::hero("axe", HERO_EFFECT_SLOT, "15").styled(4),
            Pick::hero("kez", "head", "10"),
        ];
        let mut old = Loadout::from_picks(unchanged.clone());
        old.set_effects_for(EffectsFor::These(vec!["axe".into()]));
        old.set(Pick::hero("axe", "back", "2"));
        old.set(Pick::hero("axe", "weapon", "1").with_effect(Some(15)));
        let (picks, n) = ItemPreset::HighRarity.pick(&catalog, &old);
        assert_eq!(n, 2);
        assert_eq!(picks.effects_for(), old.effects_for());
        assert_eq!(picks.picks(), [unchanged.as_slice(), &catalog.heroes[0].sets[1].pieces, &catalog.heroes[1].sets[0].pieces].concat());
        assert_eq!(ItemPreset::HighRarity.pick(&catalog, &picks).0, picks);
    }

    #[test]
    fn equal_rarities_keep_a_worn_set_and_surprise_me_switches_to_another_whole_set() {
        let catalog = with_heroes(vec![with_sets("am", vec![
            outfit("am", 1, &[("head", "1"), ("weapon", "2"), ("back", "3")]),
            outfit("am", 1, &[(PERSONA_SELECTOR, "4"), ("head_persona_1", "5")]),
        ])]);
        let sets = &catalog.heroes[0].sets;
        let normal = Loadout::from_picks(sets[0].pieces.clone());
        let persona = Loadout::from_picks(sets[1].pieces.clone());
        assert_eq!(ItemPreset::HighRarity.pick(&catalog, &Loadout::default()).0, normal);
        assert_eq!(ItemPreset::HighRarity.pick(&catalog, &persona).0, persona);
        assert_eq!(ItemPreset::SurpriseMe.pick(&catalog, &normal).0, persona);
        assert_eq!(ItemPreset::SurpriseMe.pick(&catalog, &persona).0, normal);
    }

    #[test]
    fn an_unusable_piece_disqualifies_the_set_and_a_shared_slot_is_never_stolen() {
        let mut hero = with_sets("a", vec![
            outfit("a", 2, &[("back", "1"), ("pet", "2")]),
            outfit("a", 2, &[("head", "3"), ("arms", "4")]),
            outfit("a", 2, &[("arms", "5"), ("arms", "6")]),
            outfit("a", 2, &[(PERSONA_SELECTOR, "7"), ("head_persona_2", "8")]),
            outfit("a", 2, &[(PERSONA_SELECTOR, "7"), ("head", "9")]),
            outfit("a", 2, &[("weapon", "10")]),
            outfit("a", 0, &[("head", "11")]),
        ]);
        hero.slots.iter_mut().find(|s| s.id == "pet").unwrap().shared_with.push(Sharer { id: "b".into(), name: "B".into() });
        hero.slots.iter_mut().find(|s| s.id == "arms").unwrap().items[0].gaps.push(Gap::Files);
        hero.slots.retain(|s| s.id != "weapon");
        let mut catalog = with_heroes(vec![hero]);
        let old = Loadout::from_picks([Pick::hero("b", "pet", "12"), Pick::hero("a", "back", "1")]);
        for (i, set) in catalog.heroes[0].sets.iter().enumerate() {
            assert_eq!(fits(&catalog.heroes[0], set, &old), i == 6, "set {i}");
        }
        let wanted = Loadout::from_picks([Pick::hero("b", "pet", "12"), Pick::hero("a", "head", "11")]);
        for preset in [ItemPreset::HighRarity, ItemPreset::SurpriseMe] {
            assert_eq!(preset.pick(&catalog, &old), (wanted.clone(), 1));
        }
        catalog.heroes[0].sets.pop();
        assert_eq!(ItemPreset::HighRarity.pick(&catalog, &old), (old, 0));
    }

    #[test]
    fn a_name_in_other_capitals_is_the_same_name_in_every_alphabet() {
        let (one, two) = ([Pick::world("courier", "1")], [Pick::world("courier", "2")]);
        let mut presets = Presets::default();
        presets.keep("Мой Набор", &one, None);
        assert_eq!(presets.keep("мой набор", &two, None).as_deref(), Some("мой набор"));
        assert_eq!(presets.all(), [Preset { name: "мой набор".to_string(), picks: two.to_vec(), effects_for: None }]);

        presets.presets.push(Preset { name: "МОЙ НАБОР".to_string(), picks: two.to_vec(), effects_for: None });
        presets.keep("МОЙ НАБОР", &one, None);
        assert_eq!(presets.all().iter().map(|preset| &preset.picks[..]).collect::<Vec<_>>(), [&two[..], &one[..]]);
        assert_eq!(place_of(presets.all(), "Другой набор"), None);
    }

    #[test]
    fn a_name_as_it_is_typed_finds_the_very_preset_that_keeping_it_replaces() {
        let picks = [Pick::world("courier", "1")];
        let mut presets = Presets::default();
        for name in ["Ranked look", "Мой набор", &"x".repeat(LONGEST_NAME), &format!("{} b", "y".repeat(LONGEST_NAME - 1))] {
            presets.keep(name, &picks, None);
        }
        let there = presets.all().len();
        for (typed, place) in [
            ("Ranked look", Some(0)),
            ("  ranked \t  LOOK ", Some(0)),
            ("МОЙ\u{a0}  набор", Some(1)),
            (&"X".repeat(LONGEST_NAME + 9), Some(2)),
            (&format!("{}   z", "y".repeat(LONGEST_NAME - 1)), Some(3)),
            ("Rankedlook", None),
            ("   ", None),
        ] {
            assert_eq!(place_of(presets.all(), typed), place, "{typed:?}");
            let mut after = presets.clone();
            let kept = after.keep(typed, &picks, None);
            assert_eq!(after.all().len(), there + usize::from(kept.is_some() && place.is_none()), "{typed:?}");
            assert_eq!(kept.map(|kept| after.all().iter().position(|preset| preset.name == kept)), (!typed.trim().is_empty()).then_some(place.or(Some(there))), "{typed:?}");
        }
    }

    #[test]
    fn presets_are_kept_under_their_names_and_between_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deeper").join("presets.json");
        assert_eq!(Presets::load(&path).unwrap(), Presets::default());

        let ranked = [Pick::hero("npc_dota_hero_axe", "weapon", "5675"), Pick::world("courier", "10096")];
        let mut presets = Presets::default();
        assert_eq!(presets.keep("  Ranked   look ", &ranked, None).as_deref(), Some("Ranked look"), "the name is tidied");
        assert_eq!(presets.keep("Fun", &ranked[..1], None).as_deref(), Some("Fun"));
        assert_eq!(presets.keep("   ", &ranked, None), None, "no name");
        assert_eq!(presets.keep("Empty", &[], None), None, "nothing to keep");
        assert_eq!(presets.keep(&"x".repeat(90), &ranked, None).map(|name| name.len()), Some(LONGEST_NAME));
        presets.forget(2);
        assert_eq!(presets.all().iter().map(|preset| preset.name.as_str()).collect::<Vec<_>>(), ["Ranked look", "Fun"]);

        presets.keep("ranked LOOK", &ranked[1..], None);
        assert_eq!(presets.all().len(), 2);
        assert_eq!(presets.all()[0].picks, ranked[1..]);

        presets.save(&path).unwrap();
        assert_eq!(Presets::load(&path).unwrap(), presets);
        assert_eq!(presets.forget(0).map(|preset| preset.name), Some("ranked LOOK".to_string()));
        assert_eq!(presets.forget(5), None);
        std::fs::write(&path, b"not json").unwrap();
        assert!(Presets::load(&path).is_err());
        assert!(presets.save(&path).is_err());
        fsutil::recover_saved::<Presets>(&path, true).unwrap();
        assert_eq!(Presets::load(&path).unwrap().all().len(), 2);
    }

    #[test]
    fn who_gets_the_effects_is_kept_and_a_preset_of_an_older_version_still_does_not_say() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("presets.json");
        let old = r#"{
  "presets": [
    {
      "name": "Old one",
      "picks": [
        {
          "hero": "npc_dota_hero_axe",
          "slot": "weapon",
          "item": "9040",
          "style": 2
        },
        {
          "slot": "courier",
          "item": "10003",
          "effect": 15
        }
      ]
    }
  ]
}"#;
        std::fs::write(&path, old).unwrap();
        let mut presets = Presets::load(&path).unwrap();
        let picks = [Pick::hero("npc_dota_hero_axe", "weapon", "9040").styled(2), Pick::world("courier", "10003").with_effect(Some(15))];
        assert_eq!(presets.all(), [Preset { name: "Old one".to_string(), picks: picks.to_vec(), effects_for: None }]);
        presets.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old, "not a byte of it is another");

        let these = EffectsFor::These(vec!["npc_dota_hero_kez".to_string()]);
        for (name, scope) in [("Every", EffectsFor::Every), ("Usual", EffectsFor::Picked), ("These", these), ("Nobody", EffectsFor::These(Vec::new()))] {
            presets.keep(name, &picks, Some(&scope));
            presets.save(&path).unwrap();
            assert_eq!(Presets::load(&path).unwrap().all().last().unwrap().effects_for, Some(scope), "{name}");
        }
        assert_eq!(Presets::load(&path).unwrap(), presets);
        assert_eq!(presets.all()[0].effects_for, None);

        #[derive(Deserialize)]
        struct Older {
            presets: Vec<OlderPreset>,
        }
        #[derive(Deserialize)]
        struct OlderPreset {
            name: String,
            picks: Vec<Pick>,
        }
        let older: Older = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(older.presets.iter().map(|preset| preset.name.as_str()).collect::<Vec<_>>(), ["Old one", "Every", "Usual", "These", "Nobody"]);
        assert!(older.presets.iter().all(|preset| preset.picks == picks));
    }

    #[test]
    fn a_preset_is_renamed_to_any_name_that_no_other_has() {
        let picks = [Pick::world("courier", "1")];
        let mut presets = Presets::default();
        presets.keep("Мой набор", &picks, Some(&EffectsFor::Every));
        presets.keep("Fun", &picks, None);
        for refused in ["", "   ", "fun", " FUN "] {
            assert!(!presets.rename(0, refused), "{refused:?}");
        }
        assert!(!presets.rename(2, "Nobody"), "there is none in that place");
        assert_eq!(presets.all()[0].name, "Мой набор");
        assert!(presets.rename(0, "МОЙ  набор "), "its own name in other capitals");
        assert_eq!(presets.all()[0], Preset { name: "МОЙ набор".to_string(), picks: picks.to_vec(), effects_for: Some(EffectsFor::Every) });
    }

    #[test]
    fn a_free_name_is_one_that_no_preset_has_and_is_not_too_long() {
        let picks = [Pick::world("courier", "1")];
        let mut presets = Presets::default();
        assert_eq!(presets.free_name("  My   look"), "My look");
        let long = "ы".repeat(LONGEST_NAME);
        for _ in 0..11 {
            for name in ["my LOOK", &long] {
                let free = presets.free_name(name);
                assert!(place_of(presets.all(), &free).is_none() && free.chars().count() <= LONGEST_NAME, "{free:?}");
                assert_eq!(presets.keep(&free, &picks, None), Some(free));
            }
        }
        assert_eq!(presets.all().len(), 22);
        assert_eq!((presets.all()[2].name.as_str(), presets.all()[20].name.as_str()), ("my LOOK 2", "my LOOK 11"));
        assert_eq!(presets.free_name(""), "", "no name stays none");
    }

    #[test]
    fn a_choice_of_heroes_is_the_same_in_any_order_and_goes_without_those_the_game_has_not() {
        let these = |heroes: &[&str]| EffectsFor::These(heroes.iter().map(|hero| format!("npc_dota_hero_{hero}")).collect());
        assert!(same_scope(&these(&["axe", "kez"]), &these(&["KEZ", "axe"])));
        assert!(!same_scope(&these(&["axe", "kez"]), &these(&["axe"])));
        assert!(!same_scope(&these(&["axe"]), &these(&["axe", "kez"])));
        assert!(!same_scope(&these(&[]), &EffectsFor::Picked));
        assert!(same_scope(&EffectsFor::Every, &EffectsFor::Every));

        let hero = |id: &str| dme_core::catalog::Hero { id: format!("npc_dota_hero_{id}"), name: id.to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let mut catalog = Catalog { heroes: vec![hero("axe")], plain_heroes: vec![hero("kez")], ..Catalog::default() };
        catalog.rebuild_indexes();
        assert_eq!(settled_scope(&catalog, &these(&["axe", "gone", "kez"])), (these(&["axe", "kez"]), 1));
        assert_eq!(settled_scope(&catalog, &these(&["AXE", "axe", "gone", "KEZ"])), (these(&["axe", "kez"]), 1));
        assert_eq!(settled_scope(&catalog, &these(&["gone"])), (these(&[]), 1));
        assert_eq!(settled_scope(&catalog, &EffectsFor::Every), (EffectsFor::Every, 0));
    }

    #[test]
    fn full_cosmetic_presets_round_trip_styles_colours_effects_and_world_recipients() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("presets.json");
        let picks = vec![
            Pick::hero("npc_dota_hero_axe", "weapon", "9040").styled(2),
            Pick::hero("npc_dota_hero_axe", dme_core::apply::HERO_EFFECT_SLOT, "15").styled(3),
            Pick::world("courier", "10096").with_effect(Some(0)),
            Pick::world("courier", "10003").styled(1).with_effect(Some(15)),
            Pick::world(dme_core::trails::SLOT, "ethereal_flame").styled(13),
            Pick::world("trees", "autumn"),
        ];
        let scope = EffectsFor::These(vec!["npc_dota_hero_axe".to_string(), "npc_dota_hero_kez".to_string()]);
        let mut presets = Presets::default();
        presets.keep("Full look", &picks, Some(&scope));
        presets.save(&path).unwrap();
        let loaded = Presets::load(&path).unwrap();
        assert_eq!(loaded, presets);
        assert_eq!(loaded.all()[0].effects_for, Some(scope));
        assert_eq!(loaded.all()[0].picks, picks);
    }
}
