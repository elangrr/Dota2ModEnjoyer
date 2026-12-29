use crate::error::{Error, Result};
use crate::hash::{self, FxHashMap, FxHashSet};
use crate::items;
use crate::kv::{self, Block};
use crate::vpk::{Archive, OpenFiles};

pub const HERO_FILES: &str = "scripts/npc/heroes/";
pub const UNIT_FILE: &str = "scripts/npc/npc_units.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroSlot {
    pub slot: String,
    pub text: String,
    pub shown: bool,
}

impl HeroSlot {
    pub fn name_token(&self) -> Option<&str> {
        self.text.strip_prefix('#').filter(|token| !token.is_empty())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Attribute {
    Strength,
    Agility,
    Intelligence,
    Universal,
}

impl Attribute {
    pub const ALL: [Attribute; 4] = [Attribute::Strength, Attribute::Agility, Attribute::Intelligence, Attribute::Universal];

    fn read(value: &[u8]) -> Option<Attribute> {
        let value = std::str::from_utf8(value).ok()?.trim();
        let prefix = "DOTA_ATTRIBUTE_";
        let rest = value.get(..prefix.len()).filter(|p| p.eq_ignore_ascii_case(prefix)).map(|_| &value[prefix.len()..])?;
        if rest.eq_ignore_ascii_case("STRENGTH") {
            Some(Attribute::Strength)
        } else if rest.eq_ignore_ascii_case("AGILITY") {
            Some(Attribute::Agility)
        } else if rest.eq_ignore_ascii_case("INTELLECT") {
            Some(Attribute::Intelligence)
        } else if rest.eq_ignore_ascii_case("ALL") {
            Some(Attribute::Universal)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeroFile {
    pub attribute: Option<Attribute>,
    pub slots: Vec<HeroSlot>,
    pub aliases: Vec<String>,
    pub models: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbilitySlot<'f> {
    pub slot: &'f str,
    pub ability: &'f str,
}

#[derive(Debug, Default)]
pub struct HeroFiles {
    by_hero: FxHashMap<String, HeroFile>,
}

impl HeroFiles {
    pub fn read(archive: &Archive) -> HeroFiles {
        HeroFiles::read_all(archive).0
    }

    pub(crate) fn read_all(archive: &Archive) -> (HeroFiles, Option<Error>) {
        let paths = archive.paths_in_dir(HERO_FILES, None);
        let read = |paths: &[String]| {
            let open = OpenFiles::default();
            let mut parsed = Vec::with_capacity(paths.len());
            let mut unread = None;
            for path in paths {
                match read_text(archive, path, &open) {
                    Ok(file) => parse_hero_entries(&file.unwrap_or_default(), &mut parsed),
                    Err(error) => unread = unread.or(Some(error)),
                }
            }
            (parsed, unread)
        };
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
        let parts: Vec<_> = std::thread::scope(|scope| {
            let read = &read;
            let handles: Vec<_> = paths.chunks(paths.len().div_ceil(workers).max(1)).map(|slice| scope.spawn(move || read(slice))).collect();
            let stopped = |_| (Vec::new(), Some(Error::format("the heroes' files", "reading them stopped unexpectedly")));
            handles.into_iter().map(|handle| handle.join().unwrap_or_else(stopped)).collect()
        });
        let mut by_hero = FxHashMap::with_capacity_and_hasher(paths.len(), hash::FxBuildHasher);
        let mut unread = None;
        for (parsed, error) in parts {
            by_hero.extend(parsed);
            unread = unread.or(error);
        }
        (HeroFiles { by_hero }, unread)
    }

    pub(crate) fn load_hero(&mut self, archive: &Archive, open: &OpenFiles, hero: &str) -> bool {
        let base = hero.rsplit_once("_variant_").map_or(hero, |(base, _)| base);
        if self.of(base).is_some() {
            return true;
        }
        let path = hash::with_ascii_lower(base, |lower| format!("{HERO_FILES}{lower}.txt"));
        if let Ok(Some(file)) = archive.read_keeping_open(&path, open) {
            self.add(&file);
        }
        self.of(base).is_some()
    }

    pub fn add(&mut self, file: &[u8]) {
        let mut parsed = Vec::new();
        parse_hero_entries(file, &mut parsed);
        self.by_hero.extend(parsed);
    }

    pub fn of(&self, hero: &str) -> Option<&HeroFile> {
        hash::with_ascii_lower(hero, |key| self.by_hero.get(key))
    }

    pub fn slot(&self, hero: &str, slot: &str) -> Option<&HeroSlot> {
        self.of(hero)?.slots.iter().find(|known| known.slot.eq_ignore_ascii_case(slot))
    }

    pub fn has_slot(&self, hero: &str, slot: &str) -> bool {
        self.of(hero).is_none_or(|file| file.slots.iter().any(|known| known.slot.eq_ignore_ascii_case(slot)))
    }

    pub fn place(&self, hero: &str, slot: &str) -> Option<usize> {
        self.of(hero)?.slots.iter().position(|known| known.slot.eq_ignore_ascii_case(slot))
    }

    pub fn ability_slots<'f>(&'f self, hero: &str) -> Vec<AbilitySlot<'f>> {
        let slots = self.of(hero).map_or(&[][..], |file| file.slots.as_slice());
        let for_an_ability = |slot: &'f HeroSlot| {
            items::effects_slot(&slot.slot)?;
            (!slot.text.is_empty() && !slot.text.starts_with('#')).then_some(AbilitySlot { slot: &slot.slot, ability: &slot.text })
        };
        slots.iter().filter_map(for_an_ability).collect()
    }

    pub fn ability(&self, hero: &str, slot: &str) -> Option<&str> {
        self.ability_slots(hero).into_iter().find(|known| known.slot.eq_ignore_ascii_case(slot)).map(|known| known.ability)
    }

    pub fn aliases(&self, hero: &str) -> &[String] {
        self.of(hero).map_or(&[], |file| file.aliases.as_slice())
    }

    pub fn attribute(&self, hero: &str) -> Option<Attribute> {
        self.of(hero)?.attribute
    }

    pub fn model(&self, hero: &str) -> Option<&str> {
        let (hero, size) = match hero.rsplit_once("_variant_") {
            Some((hero, size)) => (hero, size.parse().ok()?),
            None => (hero, 0),
        };
        self.of(hero)?.models.get(size).map(String::as_str)
    }
}

#[derive(Debug, Default)]
pub struct UnitFiles {
    models: FxHashMap<String, String>,
}

pub(crate) fn read_text(archive: &Archive, path: &str, open: &OpenFiles) -> Result<Option<Vec<u8>>> {
    let file = archive.read_keeping_open(path, open)?;
    if let (Some(file), Some(entry)) = (&file, archive.find(path))
        && hash::crc32(file) != entry.crc()
    {
        return Err(Error::format(path, "the file is damaged: its checksum is not the one the game's archive lists"));
    }
    Ok(file)
}

fn parse_hero_entries(file: &[u8], out: &mut Vec<(String, HeroFile)>) {
    if kv::validate(file, "a hero's file").is_err() {
        return;
    }
    let Some(heroes) = Block::document(file).block("DOTAHeroes") else { return };
    for hero in heroes.pairs() {
        let Some(body) = hero.value.as_block() else { continue };
        let Some(listed) = body.block("ItemSlots") else { continue };
        let read = |slot: Block<'_>| {
            let text = |key: &str| slot.str(key).and_then(|value| std::str::from_utf8(value).ok());
            Some(HeroSlot {
                slot: text("SlotName")?.trim().to_ascii_lowercase(),
                text: text("SlotText").unwrap_or_default().trim().to_string(),
                shown: text("DisplayInLoadout").is_none_or(|shown| shown.trim() != "0"),
            })
        };
        let mut seen_slots: FxHashSet<String> = FxHashSet::default();
        let slots: Vec<HeroSlot> = listed
            .pairs()
            .filter_map(|pair| pair.value.as_block())
            .filter_map(read)
            .filter(|slot| seen_slots.insert(slot.slot.clone()))
            .collect();
        if slots.is_empty() {
            continue;
        }
        let aliases = body.str("NameAliases").and_then(|names| std::str::from_utf8(names).ok()).unwrap_or_default();
        let aliases = aliases.split([';', ',']).map(str::trim).filter(|alias| !alias.is_empty()).map(str::to_string).collect();
        let attribute = body.str("AttributePrimary").and_then(Attribute::read);
        let model = |key: &str| body.str(key).and_then(|model| std::str::from_utf8(model).ok()).map(str::trim).filter(|model| !model.is_empty()).map(str::to_string);
        let mut models: Vec<String> = model("Model").into_iter().collect();
        while let Some(next) = model(&format!("Model{}", models.len())).filter(|_| !models.is_empty()) {
            models.push(next);
        }
        out.push((String::from_utf8_lossy(hero.key).to_ascii_lowercase(), HeroFile { attribute, slots, aliases, models }));
    }
}

const LANES: [&str; 3] = ["_top", "_mid", "_bot"];

impl UnitFiles {
    pub fn read(archive: &Archive) -> UnitFiles {
        let mut files = UnitFiles::default();
        if let Ok(Some(bytes)) = archive.read(UNIT_FILE) {
            files.add(&bytes);
        }
        files
    }

    pub fn add(&mut self, file: &[u8]) {
        if kv::validate(file, "the game's unit list").is_err() {
            return;
        }
        let Some(units) = Block::document(file).block("DOTAUnits") else { return };
        for unit in units.pairs() {
            let Some(body) = unit.value.as_block() else { continue };
            let Some(model) = body.str("Model").and_then(|value| std::str::from_utf8(value).ok()) else { continue };
            let model = model.trim();
            if !model.is_empty() {
                self.models.insert(String::from_utf8_lossy(unit.key).to_ascii_lowercase(), model.to_string());
            }
        }
    }

    pub fn model(&self, unit: &str) -> Option<&str> {
        self.with_or_without_npc(unit).or_else(|| {
            let key = unit.trim().to_ascii_lowercase();
            LANES.into_iter().find_map(|lane| self.with_or_without_npc(key.strip_suffix(lane)?))
        })
    }

    fn with_or_without_npc(&self, unit: &str) -> Option<&str> {
        let key = unit.trim().to_ascii_lowercase();
        if let Some(model) = self.resolve(&key) {
            return Some(model);
        }
        if key.starts_with("dota_")
            && let Some(model) = self.resolve(&format!("npc_{key}"))
        {
            return Some(model);
        }
        if let Some(without_npc) = key.strip_prefix("npc_")
            && let Some(model) = self.resolve(without_npc)
        {
            return Some(model);
        }
        None
    }

    fn resolve(&self, key: &str) -> Option<&str> {
        let lookup = |name: &str| -> Option<&str> {
            if let Some(model) = self.models.get(name) {
                return Some(model.as_str());
            }
            for suffix in ["1", "_1", "1_top"] {
                if let Some(model) = self.models.get(&format!("{name}{suffix}")) {
                    return Some(model.as_str());
                }
            }
            None
        };
        if let Some(model) = lookup(key) {
            return Some(model);
        }
        for lane in LANES {
            if let Some(base) = key.strip_suffix(lane)
                && let Some(model) = lookup(base)
            {
                return Some(model);
            }
        }
        let stripped = key.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
        if !stripped.is_empty() && stripped != key && let Some(model) = lookup(stripped) {
            return Some(model);
        }
        if let Some(base) = stripped.strip_suffix("_scepter") && let Some(model) = lookup(base) {
            return Some(model);
        }
        if let Some(model) = lookup(&key.replace("_greater_", "_")) {
            return Some(model);
        }
        if matches!(stripped, "npc_dota_eidolon" | "npc_dota_greater_eidolon" | "npc_dota_dire_eidolon") {
            return lookup("npc_dota_lesser_eidolon");
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const JUGGERNAUT_FILE: &str = r##"
"DOTAHeroes"
{
	"npc_dota_hero_juggernaut"
	{
		"Model"		"models/heroes/juggernaut/juggernaut.vmdl"
		"NameAliases"		"Yurnero; jugg ,"
		"AttributePrimary"		"DOTA_ATTRIBUTE_AGILITY"
		"ItemSlots"
		{
			"0"
			{
				"SlotIndex"		"0"
				"SlotName"		"weapon"
				"SlotText"		"#LoadoutSlot_Weapon"
			}
			"1"
			{
				"SlotIndex"		"1"
				"SlotName"		"Head"
				"SlotText"		"#LoadoutSlot_Juggernaut_Mask"
			}
			"2"
			{
				"SlotIndex"		"2"
				"SlotName"		"weapon_persona_1"
				"SlotText"		"#LoadoutSlot_Weapon_Juggernaut_Persona"
			}
			"9"
			{
				"SlotIndex" "9"
				"SlotName" "ability_effects_1"
				"SlotText" "juggernaut_blade_fury"
				"DisplayInLoadout" "0"
			}
			"10"
			{
				"SlotIndex" "10"
				"SlotName" "Ability_Effects_4"
				"SlotText" "juggernaut_omni_slash"
				"DisplayInLoadout" "0"
			}
			"11"
			{
				"SlotIndex" "11"
				"SlotName" "ability_effects_2"
				"SlotText" "juggernaut_healing_ward"
			}
			"12"
			{
				"SlotIndex" "12"
				"SlotName" "ability_effects_1_persona_1"
				"SlotText" "juggernaut_blade_fury"
			}
			"13"
			{
				"SlotIndex" "13"
				"SlotName" "ability_effects_3"
			}
		}
	}
}
"##;

    const JUGG: &str = "npc_dota_hero_juggernaut";

    #[test]
    fn a_heros_file_lists_its_slots() {
        let mut files = HeroFiles::default();
        files.add(JUGGERNAUT_FILE.as_bytes());
        let file = files.of("NPC_DOTA_HERO_JUGGERNAUT").unwrap();
        let slots: Vec<&str> = file.slots.iter().map(|slot| slot.slot.as_str()).collect();
        assert_eq!(
            slots,
            [
                "weapon",
                "head",
                "weapon_persona_1",
                "ability_effects_1",
                "ability_effects_4",
                "ability_effects_2",
                "ability_effects_1_persona_1",
                "ability_effects_3"
            ],
            "in the file's order, lower-cased"
        );

        let head = files.slot(JUGG, "HEAD").unwrap();
        assert_eq!(head.name_token(), Some("LoadoutSlot_Juggernaut_Mask"));
        assert!(head.shown);
        let fury = files.slot(JUGG, "ability_effects_1").unwrap();
        assert_eq!(fury.name_token(), None, "it names an ability, not itself");
        assert!(!fury.shown);
        assert_eq!(files.slot(JUGG, "ability_effects_3").unwrap().text, "");
        assert!(files.slot(JUGG, "back").is_none());

        assert_eq!(files.place(JUGG, "Weapon"), Some(0));
        assert_eq!(files.place(JUGG, "weapon_persona_1"), Some(2));
        assert_eq!(files.place(JUGG, "back"), None);
        assert!(files.has_slot(JUGG, "head") && !files.has_slot(JUGG, "back"));
        assert_eq!(files.by_hero.len(), 1);
    }

    #[test]
    fn a_heros_file_names_its_slots_for_ability_effects() {
        let mut files = HeroFiles::default();
        files.add(JUGGERNAUT_FILE.as_bytes());
        let found: Vec<(&str, &str)> = files.ability_slots(JUGG).iter().map(|slot| (slot.slot, slot.ability)).collect();
        assert_eq!(
            found,
            [
                ("ability_effects_1", "juggernaut_blade_fury"),
                ("ability_effects_4", "juggernaut_omni_slash"),
                ("ability_effects_2", "juggernaut_healing_ward"),
                ("ability_effects_1_persona_1", "juggernaut_blade_fury"),
            ],
            "in the file's order; other slots, and one that names no ability, are left out"
        );
        assert_eq!(files.ability(JUGG, "Ability_Effects_4"), Some("juggernaut_omni_slash"));
        assert_eq!(files.ability(JUGG, "weapon"), None);
        assert!(files.ability_slots("npc_dota_hero_axe").is_empty());
    }

    #[test]
    fn a_heros_file_has_the_names_the_game_finds_the_hero_by() {
        let mut files = HeroFiles::default();
        files.add(JUGGERNAUT_FILE.as_bytes());
        assert_eq!(files.aliases(JUGG), ["Yurnero", "jugg"], "separated by ; or by , and tidied");
        assert!(files.aliases("npc_dota_hero_axe").is_empty());
        assert_eq!(files.attribute(JUGG), Some(Attribute::Agility));
        assert_eq!(files.attribute("npc_dota_hero_axe"), None);
        assert_eq!(Attribute::read(b" dota_attribute_all "), Some(Attribute::Universal));
        assert_eq!(Attribute::read(b"DOTA_ATTRIBUTE_INTELLECT"), Some(Attribute::Intelligence));
        assert_eq!(Attribute::read(b"STRENGTH"), None);
    }

    #[test]
    fn a_heros_file_names_its_body_and_a_hero_that_grows_one_for_each_size() {
        let mut files = HeroFiles::default();
        files.add(JUGGERNAUT_FILE.as_bytes());
        let tiny = "\"DOTAHeroes\"\n{\n\"npc_dota_hero_tiny\"\n{\n\"Model\" \"models/heroes/tiny/tiny_01.vmdl\"\n\"Model1\" \"models/heroes/tiny/tiny_02.vmdl\"\n\"Model2\" \"models/heroes/tiny/tiny_03.vmdl\"\n\"Model4\" \"models/heroes/tiny/skipped.vmdl\"\n\"ItemSlots\"\n{\n\"0\"\n{\n\"SlotName\" \"head\"\n}\n}\n}\n}\n";
        files.add(tiny.as_bytes());
        assert_eq!(files.model(JUGG), Some("models/heroes/juggernaut/juggernaut.vmdl"));
        assert_eq!(files.model("npc_dota_hero_tiny"), Some("models/heroes/tiny/tiny_01.vmdl"));
        assert_eq!(files.model("npc_dota_hero_tiny_variant_0"), Some("models/heroes/tiny/tiny_01.vmdl"));
        assert_eq!(files.model("npc_dota_hero_tiny_variant_2"), Some("models/heroes/tiny/tiny_03.vmdl"));
        assert_eq!(files.model("npc_dota_hero_tiny_variant_3"), None, "the sizes go in order, with none missing");
        assert_eq!(files.model("npc_dota_hero_axe"), None);
    }

    #[test]
    fn a_hero_without_a_file_has_whatever_slot_it_is_asked_about() {
        let files = HeroFiles::default();
        assert!(files.of("npc_dota_hero_axe").is_none());
        assert!(files.has_slot("npc_dota_hero_axe", "weapon"), "nothing says otherwise");
        assert_eq!(files.place("npc_dota_hero_axe", "weapon"), None);
    }

    #[test]
    fn files_that_are_not_a_heros_add_nothing() {
        let mut files = HeroFiles::default();
        for odd in ["", "\"DOTAHeroes\" { \"npc_dota_hero_axe\" { \"ItemSlots\" { ", "\"Something\" { }", "\"DOTAHeroes\" { \"npc_dota_hero_axe\" { } }"] {
            files.add(odd.as_bytes());
        }
        assert!(files.by_hero.is_empty());
    }

    #[test]
    fn unit_files_resolve_exact_and_tiered_unit_names() {
        let txt = r#"
"DOTAUnits"
{
    "npc_dota_phoenix_sun" { "Model" "models/heroes/phoenix/phoenix_egg.vmdl" }
    "npc_dota_lycan_wolf1" { "Model" "models/heroes/lycan/summon_wolves.vmdl" }
    "npc_dota_venomancer_plague_ward" { "Model" "models/heroes/venomancer/venomancer_ward.vmdl" }
    "npc_dota_shadow_shaman_ward_1" { "Model" "models/heroes/shadowshaman/shadowshaman_totem.vmdl" }
    "npc_dota_visage_familiar1" { "Model" "models/heroes/visage/visage_familiar.vmdl" }
    "npc_dota_warlock_golem" { "Model" "models/heroes/warlock/warlock_demon.vmdl" }
    "npc_dota_beastmaster_boar" { "Model" "models/heroes/beastmaster/beastmaster_beast.vmdl" }
    "npc_dota_lesser_eidolon" { "Model" "models/heroes/enigma/eidelon.vmdl" }
    "npc_dota_observer_wards" { "Model" "models/props_gameplay/default_ward.vmdl" }
    "npc_dota_goodguys_tower1_top" { "Model" "models/props_structures/tower_good.vmdl" }
}
"#;
        let mut units = UnitFiles::default();
        units.add(txt.as_bytes());
        assert_eq!(units.models.len(), 10);
        assert_eq!(units.model("npc_dota_phoenix_sun"), Some("models/heroes/phoenix/phoenix_egg.vmdl"));
        assert_eq!(units.model("npc_dota_lycan_wolf"), Some("models/heroes/lycan/summon_wolves.vmdl"));
        assert_eq!(units.model("npc_dota_venomancer_plague_ward_1"), Some("models/heroes/venomancer/venomancer_ward.vmdl"));
        assert_eq!(units.model("npc_dota_shadow_shaman_ward"), Some("models/heroes/shadowshaman/shadowshaman_totem.vmdl"));
        assert_eq!(units.model("npc_dota_visage_familiar2"), Some("models/heroes/visage/visage_familiar.vmdl"));
        assert_eq!(units.model("npc_dota_warlock_golem_scepter_"), Some("models/heroes/warlock/warlock_demon.vmdl"));
        assert_eq!(units.model("npc_dota_beastmaster_greater_boar"), Some("models/heroes/beastmaster/beastmaster_beast.vmdl"));
        assert_eq!(units.model("npc_dota_eidolon"), Some("models/heroes/enigma/eidelon.vmdl"));
        assert_eq!(units.model("npc_dota_observer_wards"), Some("models/props_gameplay/default_ward.vmdl"));
        assert_eq!(units.model("npc_dota_goodguys_tower"), Some("models/props_structures/tower_good.vmdl"));
        assert_eq!(units.model("npc_dota_missing"), None);
    }

    #[test]
    fn unit_files_resolve_tower4_and_non_npc_prefixed_units() {
        let txt = r#"
"DOTAUnits"
{
    "npc_dota_goodguys_tower4" { "Model" "models/props_structures/tower_good.vmdl" }
    "npc_dota_badguys_tower4" { "Model" "models/props_structures/tower_bad.vmdl" }
    "dota_goodguys_custom_fort" { "Model" "models/props_structures/radiant_fort.vmdl" }
    "dota_badguys_custom_fort" { "Model" "models/props_structures/dire_fort.vmdl" }
    "dota_death_prophet_exorcism_spirit" { "Model" "models/heroes/death_prophet/death_prophet_ghost.vmdl" }
    "npc_dota_lesser_eidolon" { "Model" "models/heroes/enigma/eidelon.vmdl" }
}
"#;
        let mut units = UnitFiles::default();
        units.add(txt.as_bytes());
        assert_eq!(units.models.len(), 6);
        assert_eq!(units.model("dota_goodguys_tower4_top"), Some("models/props_structures/tower_good.vmdl"));
        assert_eq!(units.model("dota_goodguys_tower4_bot"), Some("models/props_structures/tower_good.vmdl"));
        assert_eq!(units.model("dota_badguys_tower4_top"), Some("models/props_structures/tower_bad.vmdl"));
        assert_eq!(units.model("dota_badguys_tower4_bot"), Some("models/props_structures/tower_bad.vmdl"));
        assert_eq!(units.model("npc_dota_goodguys_tower4_top"), Some("models/props_structures/tower_good.vmdl"));
        assert_eq!(units.model("dota_goodguys_custom_fort"), Some("models/props_structures/radiant_fort.vmdl"));
        assert_eq!(units.model("npc_dota_badguys_custom_fort"), Some("models/props_structures/dire_fort.vmdl"));
        assert_eq!(units.model("dota_death_prophet_exorcism_spirit"), Some("models/heroes/death_prophet/death_prophet_ghost.vmdl"));
        assert_eq!(units.model("npc_dota_dire_eidolon2"), Some("models/heroes/enigma/eidelon.vmdl"));
    }

    #[test]
    fn a_unit_named_with_a_lane_is_found_by_every_rule_and_the_closest_name_wins() {
        let listed = [
            "npc_dota_thinker", "dota_fort", "npc_dota_warlock_golem", "npc_dota_lesser_eidolon", "npc_dota_boar", "npc_dota_boar_top",
            "npc_dota_tower", "npc_dota_tower2_top", "npc_dota_ward", "dota_ward2_top",
        ];
        let blocks: String = listed.iter().map(|unit| format!("\"{unit}\" {{ \"Model\" \"{unit}.vmdl\" }}\n")).collect();
        let mut units = UnitFiles::default();
        units.add(format!("\"DOTAUnits\" {{ {blocks} }}").as_bytes());
        for (asked, found) in [
            ("npc_dota_thinker2_top", Some("npc_dota_thinker")),
            ("dota_thinker2_mid", Some("npc_dota_thinker")),
            (" NPC_Dota_Thinker2_BOT ", Some("npc_dota_thinker")),
            ("npc_dota_fort3_bot", Some("dota_fort")),
            ("dota_warlock_golem_scepter_2_mid", Some("npc_dota_warlock_golem")),
            ("npc_dota_greater_boar_bot", Some("npc_dota_boar")),
            ("dota_dire_eidolon2_top", Some("npc_dota_lesser_eidolon")),
            ("npc_dota_tower2_top", Some("npc_dota_tower2_top")),
            ("dota_tower2_top", Some("npc_dota_tower2_top")),
            ("npc_dota_tower2_mid", Some("npc_dota_tower")),
            ("npc_dota_greater_boar_top", Some("npc_dota_boar_top")),
            ("npc_dota_ward2_top", Some("dota_ward2_top")),
            ("npc_dota_ward2_bot", Some("npc_dota_ward")),
            ("npc_dota_thinker_top_mid", Some("npc_dota_thinker")),
            ("npc_dota_thinker2_top_mid", None),
            ("npc_dota_missing2_top", None),
            ("_top", None),
        ] {
            assert_eq!(units.model(asked), found.map(|unit| format!("{unit}.vmdl")).as_deref(), "{asked}");
        }
    }

    #[test]
    fn parallel_hero_files_read_loads_all_heroes_from_archive() {
        use crate::vpk::{self, PackFile};
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for i in 0..24 {
            let text = format!(
                "\"DOTAHeroes\" {{ \"npc_dota_hero_test_{i}\" {{ \"Model\" \"models/heroes/t{i}/t{i}.vmdl\" \"AttributePrimary\" \"DOTA_ATTRIBUTE_STRENGTH\" \"ItemSlots\" {{ \"0\" {{ \"SlotName\" \"weapon\" }} }} }} }}"
            );
            files.push((format!("{HERO_FILES}npc_dota_hero_test_{i}.txt"), text.into_bytes()));
        }
        let packed: Vec<PackFile<'_>> = files.iter().map(|(p, d)| PackFile { path: p, data: d }).collect();
        let archive = Archive::from_bytes(std::path::PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
        let heroes = HeroFiles::read(&archive);
        assert_eq!(heroes.by_hero.len(), 24);
        assert_eq!(heroes.model("npc_dota_hero_test_0"), Some("models/heroes/t0/t0.vmdl"));
        assert_eq!(heroes.model("npc_dota_hero_test_23"), Some("models/heroes/t23/t23.vmdl"));
        assert_eq!(heroes.attribute("NPC_DOTA_HERO_TEST_12"), Some(Attribute::Strength));
    }

    #[test]
    fn a_heros_file_that_cannot_be_read_is_told_and_one_that_valve_ships_broken_is_not() {
        use crate::resource::tests::archive_with_unreadable;
        use crate::vpk::PackFile;
        for count in [3, 24] {
            let path = |i: usize| format!("{HERO_FILES}npc_dota_hero_test_{i}.txt");
            let text = |i: usize| format!("\"DOTAHeroes\" {{ \"npc_dota_hero_test_{i}\" {{ \"ItemSlots\" {{ \"0\" {{ \"SlotName\" \"weapon\" }} }} }} }}");
            let mut files: Vec<(String, String)> = (0..count).map(|i| (path(i), text(i))).collect();
            files[1].1.push('{');
            let packed: Vec<PackFile<'_>> = files.iter().map(|(path, text)| PackFile { path, data: text.as_bytes() }).collect();
            let read = |bytes: Vec<u8>| HeroFiles::read_all(&Archive::from_bytes("pak01_dir.vpk".into(), bytes).unwrap());

            let healthy = archive_with_unreadable(&packed, &[]);
            let (heroes, unread) = read(healthy.clone());
            assert!(unread.is_none() && heroes.by_hero.len() == count - 1);

            let (heroes, unread) = read(archive_with_unreadable(&packed, &[&path(2)]));
            assert!(matches!(unread, Some(Error::Io { .. })));
            assert!(heroes.by_hero.len() == count - 2 && heroes.of("npc_dota_hero_test_0").is_some(), "the others are read all the same");

            let whole = files[2].1.as_bytes();
            let at = healthy.windows(whole.len()).position(|part| part == whole).unwrap();
            for (part, byte) in [(whole.len() - 1..whole.len(), b'{'), (0..whole.len(), 0)] {
                let mut damaged = healthy.clone();
                damaged[at..][part].fill(byte);
                let (heroes, unread) = read(damaged);
                assert!(matches!(unread, Some(Error::Format { .. })) && heroes.by_hero.len() == count - 2);
            }
        }
    }

    #[test]
    fn duplicate_slots_in_a_heros_file_keep_only_the_first_occurrence() {
        let lich = r##"
"DOTAHeroes"
{
    "npc_dota_hero_lich"
    {
        "ItemSlots"
        {
            "0" { "SlotName" "head" "SlotText" "#LoadoutSlot_Head" }
            "1" { "SlotName" "ability_effects_1" "SlotText" "lich_frost_nova" "DisplayInLoadout" "0" }
            "2" { "SlotName" "ability_effects_3" "SlotText" "lich_sinister_gaze" "DisplayInLoadout" "0" }
            "3" { "SlotName" "ability_effects_4" "SlotText" "lich_chain_frost" "DisplayInLoadout" "0" }
            "4" { "SlotName" "ABILITY_EFFECTS_1" "SlotText" "lich_frost_nova_dup" "DisplayInLoadout" "1" }
            "5" { "SlotName" "ability_effects_3" "SlotText" "lich_sinister_gaze" "DisplayInLoadout" "0" }
            "6" { "SlotName" "ability_effects_4" "SlotText" "lich_chain_frost" "DisplayInLoadout" "0" }
        }
    }
}
"##;
        let mut files = HeroFiles::default();
        files.add(lich.as_bytes());
        let slots = &files.of("npc_dota_hero_lich").unwrap().slots;
        let names: Vec<&str> = slots.iter().map(|s| s.slot.as_str()).collect();
        assert_eq!(names, ["head", "ability_effects_1", "ability_effects_3", "ability_effects_4"]);
        assert_eq!(slots[1].text, "lich_frost_nova", "first occurrence wins");
        assert!(!slots[1].shown, "first occurrence's DisplayInLoadout is preserved");
    }
}
