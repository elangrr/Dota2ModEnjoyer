use std::path::Path;

use dme_core::catalog;
use dme_core::draft::{Mode, Rank, Role, Style};
use dme_core::engine::Note;
use dme_core::error::{Error, Plain};
use dme_core::heroes::Attribute;
use dme_core::launch::GraphicsApi;
use dme_core::share::{self, NotACode};
use dme_core::{effects, trails, trees};

use crate::lang::{self, Language, T};

pub fn error(error: &Error, dota: &Path) -> String {
    match error.plain_kind(dota) {
        Plain::Held { dota: true } => tr!(HeldDota).to_string(),
        Plain::Held { dota: false } => tr!(HeldOwn).to_string(),
        Plain::DiskFull => tr!(DiskFull).to_string(),
        Plain::DotaRunning => tr!(DotaRunning).to_string(),
        Plain::SteamBusy => tr!(SteamBusy).to_string(),
        Plain::DotaNotFound([]) => tr!(NoSteamFolder).to_string(),
        Plain::DotaNotFound(folders) => tr!(LookedIn, folders = folders.join("; ")),
        Plain::NotDota(folder) => tr!(NotDota, folder = folder.display()),
        Plain::Launch(reason) => tr!(LaunchFailed, error = reason),
        Plain::NoSteam => tr!(NoSteam).to_string(),
        Plain::NotValves => tr!(NotValves).to_string(),
        Plain::MissingModels(models) => tr!(MissingModels, models = models.join(", ")),
        Plain::Other(said) => tr!(OtherError, error = said),
    }
}

pub fn note(note: Note) -> &'static str {
    match note {
        Note::BranchNotValves => tr!(NoteBranch),
        Note::OtherToolsLines => tr!(NoteOtherTool),
    }
}

pub fn not_a_code(why: NotACode) -> String {
    match why {
        NotACode::Missing => tr!(NotACodeMissing, prefix = share::PREFIX),
        NotACode::Broken => tr!(NotACodeBroken).to_string(),
        NotACode::Newer => tr!(NotACodeNewer).to_string(),
    }
}

pub fn attribute(attribute: Attribute) -> &'static str {
    match attribute {
        Attribute::Strength => tr!(Strength),
        Attribute::Agility => tr!(Agility),
        Attribute::Intelligence => tr!(Intelligence),
        Attribute::Universal => tr!(Universal),
    }
}

pub fn role(role: Role) -> &'static str {
    match role {
        Role::Carry => tr!(RoleCarry),
        Role::Mid => tr!(RoleMid),
        Role::Offlane => tr!(RoleOfflane),
        Role::SoftSupport => tr!(RoleSoftSupport),
        Role::HardSupport => tr!(RoleHardSupport),
    }
}

pub fn as_played(role: Role) -> &'static str {
    match role {
        Role::Carry => tr!(AsCarry),
        Role::Mid => tr!(InMid),
        Role::Offlane => tr!(InOfflane),
        Role::SoftSupport => tr!(AsSoftSupport),
        Role::HardSupport => tr!(AsHardSupport),
    }
}

pub fn player(role: Role) -> &'static str {
    match role {
        Role::Carry => tr!(CarryPlayer),
        Role::Mid => tr!(MidPlayer),
        Role::Offlane => tr!(OfflanePlayer),
        Role::SoftSupport => tr!(SoftSupportPlayer),
        Role::HardSupport => tr!(HardSupportPlayer),
    }
}

pub fn rank(rank: Rank) -> &'static str {
    match rank {
        Rank::Herald => tr!(Herald),
        Rank::Guardian => tr!(Guardian),
        Rank::Crusader => tr!(Crusader),
        Rank::Archon => tr!(Archon),
        Rank::Legend => tr!(Legend),
        Rank::Ancient => tr!(Ancient),
        Rank::Divine => tr!(Divine),
        Rank::Immortal => tr!(Immortal),
    }
}

pub fn style(style: Style) -> &'static str {
    match style {
        Style::Team => tr!(StyleTeam),
        Style::Lane => tr!(StyleLane),
    }
}

pub fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::AllPick => tr!(ModeAllPick),
        Mode::CaptainsMode => tr!(ModeCaptains),
    }
}

pub fn graphics_api(api: GraphicsApi) -> &'static str {
    match api {
        GraphicsApi::Default => tr!(GraphicsApiDefault),
        GraphicsApi::Dx11 => tr!(GraphicsApiDx11),
        GraphicsApi::Vulkan => tr!(GraphicsApiVulkan),
    }
}

pub fn trail_default_color() -> &'static str {
    tr!(TrailDefaultColor)
}

pub fn prismatic_color(color: &trails::PrismaticColor) -> &'static str {
    prismatic_color_in(lang::current(), color)
}

fn prismatic_color_in(language: &Language, color: &trails::PrismaticColor) -> &'static str {
    let key = match color.id {
        "pyroclastic" => Some(T::PrismaticPyroclastic),
        "ember_flame" => Some(T::PrismaticEmberFlame),
        "midas_gold" => Some(T::PrismaticMidasGold),
        "diretide_orange" => Some(T::PrismaticDiretideOrange),
        "reflections_shade" => Some(T::PrismaticReflectionsShade),
        "vermillion" => Some(T::PrismaticVermillion),
        "blossom_red" => Some(T::PrismaticBlossomRed),
        "plushy_shag" => Some(T::PrismaticPlushyShag),
        "rubiline" => Some(T::PrismaticRubiline),
        "champions_purple" => Some(T::PrismaticChampionsPurple),
        "bright_purple" => Some(T::PrismaticBrightPurple),
        "champions_blue" => Some(T::PrismaticChampionsBlue),
        "glacial_flow" => Some(T::PrismaticGlacialFlow),
        "bright_green" => Some(T::PrismaticBrightGreen),
        "creators_light" => Some(T::PrismaticCreatorsLight),
        "ships_in_the_night" => Some(T::PrismaticShipsInTheNight),
        _ => None,
    };
    match key {
        Some(key) => lang::text_in(language, key),
        None => color.name,
    }
}

pub struct CatalogWords(pub &'static Language);

impl catalog::Words for CatalogWords {
    fn preview(&self, slot: &str) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::PreviewSlot), &[("slot", &slot)])
    }

    fn persona(&self, slot: &str) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::PersonaSlot), &[("slot", &slot)])
    }

    fn effects_of(&self, ability: &str, persona: bool) -> String {
        let key = if persona { T::PersonaAbilityEffectsOf } else { T::AbilityEffectsOf };
        lang::fill_in(self.0, lang::text_in(self.0, key), &[("ability", &ability)])
    }

    fn level(&self, number: u32) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::LevelNumber), &[("number", &number)])
    }

    fn style(&self, number: u32) -> String {
        lang::fill_in(self.0, lang::text_in(self.0, T::StyleNumber), &[("number", &number)])
    }

    fn no_emblem(&self) -> String {
        lang::text_in(self.0, T::NoEmblem).to_string()
    }

    fn trails(&self) -> String {
        lang::text_in(self.0, T::TrailsSlot).to_string()
    }

    fn no_trail(&self) -> String {
        lang::text_in(self.0, T::NoTrail).to_string()
    }

    fn trees(&self) -> String {
        lang::text_in(self.0, T::TreesSlot).to_string()
    }

    fn own_trees(&self) -> String {
        lang::text_in(self.0, T::OwnTrees).to_string()
    }

    fn map_as_it_is(&self) -> String {
        lang::text_in(self.0, T::MapAsItIs).to_string()
    }

    fn event_kind(&self, kind: &effects::Kind, game_name: Option<&str>) -> String {
        let own = match kind.id {
            "teleport" => Some(T::KindTeleport),
            "attack" => Some(T::KindAttack),
            "level_up" => Some(T::KindLevelUp),
            "fountain" => Some(T::KindFountain),
            "last_hit" => Some(T::KindLastHit),
            "deny" => Some(T::KindDeny),
            "high_five" => Some(T::KindHighFive),
            _ => None,
        };
        match (own, game_name) {
            (Some(key), _) => lang::text_in(self.0, key).to_string(),
            (None, Some(game)) if self.0.code != "en" => game.to_string(),
            (None, _) => kind.name.to_string(),
        }
    }

    fn tree_kind(&self, kind: &trees::Kind) -> String {
        match kind.id {
            "autumn" => lang::text_in(self.0, T::AutumnTrees).to_string(),
            "winter" => lang::text_in(self.0, T::WinterTrees).to_string(),
            "spring" => lang::text_in(self.0, T::SpringTrees).to_string(),
            _ => kind.name.to_string(),
        }
    }

    fn trail_kind(&self, trail: &trails::Trail) -> String {
        let key = match trail.id {
            "ethereal_flame" => Some(T::TrailEtherealFlame),
            "burning_doom" => Some(T::TrailBurningDoom),
            "touch_of_flame" => Some(T::TrailTouchOfFlame),
            "touch_of_midas" => Some(T::TrailTouchOfMidas),
            "touch_of_frost" => Some(T::TrailTouchOfFrost),
            "ionic_vapor" => Some(T::TrailIonicVapor),
            "dark_moon" => Some(T::TrailDarkMoon),
            "jade_roshan" => Some(T::TrailJadeRoshan),
            "lotus_blossom" => Some(T::TrailLotusBlossom),
            "spirit_of_ember" => Some(T::TrailSpiritOfEmber),
            "spirit_of_earth" => Some(T::TrailSpiritOfEarth),
            "sunfire" => Some(T::TrailSunfire),
            "resonant_energy" => Some(T::TrailResonantEnergy),
            "orbital_decay" => Some(T::TrailOrbitalDecay),
            "bleak_hallucination" => Some(T::TrailBleakHallucination),
            "champions_2012" => Some(T::TrailChampions2012),
            "champions_2013" => Some(T::TrailChampions2013),
            "champions_2014" => Some(T::TrailChampions2014),
            "rubiline_sheen" => Some(T::TrailRubilineSheen),
            "divine_essence" => Some(T::TrailDivineEssence),
            "emerald_ectoplasm" => Some(T::TrailEmeraldEctoplasm),
            "frostivus_frost" => Some(T::TrailFrostivusFrost),
            "diretide_corruption" => Some(T::TrailDiretideCorruption),
            "felicity_blessing" => Some(T::TrailFelicityBlessing),
            "crystal_rift" => Some(T::TrailCrystalRift),
            "wyvern_fire" => Some(T::TrailWyvernFire),
            "tb_footprints" => Some(T::TrailTbFootprints),
            "sf_fire_trail" => Some(T::TrailSfFireTrail),
            "hellfire" => Some(T::TrailHellfire),
            "arcane_flame" => Some(T::TrailArcaneFlame),
            "ck_hoofprints" => Some(T::TrailCkHoofprints),
            "burning_steps" => Some(T::TrailBurningSteps),
            "golden_embers" => Some(T::TrailGoldenEmbers),
            "molten_lava" => Some(T::TrailMoltenLava),
            "frost_steps" => Some(T::TrailFrostSteps),
            "grim_ink" => Some(T::TrailGrimInk),
            _ => None,
        };
        match key {
            Some(key) => lang::text_in(self.0, key).to_string(),
            None => trail.name.to_string(),
        }
    }

    fn trail_default_color(&self) -> String {
        lang::text_in(self.0, T::TrailDefaultColor).to_string()
    }

    fn prismatic_color(&self, color: &trails::PrismaticColor) -> String {
        prismatic_color_in(self.0, color).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::catalog::Words;

    #[test]
    fn the_catalogs_words_in_english_are_those_it_had() {
        let (ours, english) = (CatalogWords(lang::LANGUAGES[0]), catalog::English);
        assert_eq!(ours.persona("Weapon"), english.persona("Weapon"));
        assert_eq!(ours.effects_of("Blade Fury", false), english.effects_of("Blade Fury", false));
        assert_eq!(ours.effects_of("Blade Fury", true), english.effects_of("Blade Fury", true));
        assert_eq!((ours.level(2), ours.style(3)), (english.level(2), english.style(3)));
        assert_eq!((ours.no_emblem(), ours.trails(), ours.no_trail(), ours.trees(), ours.own_trees(), ours.map_as_it_is()), (english.no_emblem(), english.trails(), english.no_trail(), english.trees(), english.own_trees(), english.map_as_it_is()));
        for kind in effects::KINDS {
            assert_eq!(ours.event_kind(kind, Some("A game name")), kind.name, "{}", kind.id);
        }
        for kind in trees::KINDS {
            assert_eq!(ours.tree_kind(kind), kind.name);
        }
        for trail in trails::TRAILS {
            assert_eq!(ours.trail_kind(trail), trail.name, "{}", trail.id);
        }
        assert_eq!(ours.trail_default_color(), english.trail_default_color());
        let ru = CatalogWords(lang::by_code("ru").unwrap());
        assert_eq!(ru.trees(), lang::text_in(lang::by_code("ru").unwrap(), T::TreesSlot));
        assert_eq!(ru.trails(), "След при ходьбе");
        assert_eq!(ru.no_trail(), "Без следа");
        assert_eq!(ru.trail_default_color(), "По умолчанию");
        for trail in trails::TRAILS {
            assert_ne!(ru.trail_kind(trail), trail.name, "missing Russian translation for {}", trail.id);
        }
        let high_five = effects::KINDS.iter().find(|k| k.id == "high_five").unwrap();
        assert_eq!(ours.event_kind(high_five, None), "High Five");
        assert_eq!(ru.event_kind(high_five, None), "Дай пять");
    }

    #[test]
    fn every_prismatic_color_has_exact_en_and_distinct_ru_translation() {
        let en = CatalogWords(lang::LANGUAGES[0]);
        let ru = CatalogWords(lang::by_code("ru").unwrap());
        let english = catalog::English;
        assert_eq!(en.trail_default_color(), english.trail_default_color());
        assert_ne!(ru.trail_default_color(), en.trail_default_color());
        for color in trails::PRISMATIC_COLORS {
            assert_eq!(en.prismatic_color(color), color.name, "EN mismatch for {}", color.id);
            assert_eq!(en.prismatic_color(color), english.prismatic_color(color));
            assert_eq!(prismatic_color(color), color.name);
            let ru_name = ru.prismatic_color(color);
            assert!(!ru_name.trim().is_empty(), "empty RU for {}", color.id);
            assert_ne!(ru_name, color.name, "missing Russian translation for prismatic color {}", color.id);
        }
    }

    #[test]
    fn errors_are_said_as_the_engine_says_them_in_english() {
        let dota = Path::new(r"D:\Games\dota 2 beta");
        let errors = [
            Error::io("write", &dota.join("game"), std::io::Error::from_raw_os_error(32)),
            Error::io("write", Path::new(r"D:\elsewhere"), std::io::Error::from_raw_os_error(32)),
            Error::io("write", &dota.join("game"), std::io::Error::from_raw_os_error(112)),
            Error::io("read", &dota.join("game"), std::io::Error::from_raw_os_error(3)),
            Error::DotaRunning,
            Error::SteamBusy,
            Error::DotaNotFound(Vec::new()),
            Error::DotaNotFound(vec![r"D:\a".to_string(), r"E:\b".to_string()]),
            Error::NotDota(dota.to_path_buf()),
            Error::Launch("access denied.".to_string()),
            Error::NoSteam,
            Error::NotValves,
            Error::MissingModels(vec!["models/a.vmdl".to_string(), "models/b.vmdl".to_string()]),
            Error::Refused("something".to_string()),
        ];
        for error in &errors {
            assert_eq!(super::error(error, dota), error.plain(dota));
        }
        assert_eq!(not_a_code(NotACode::Missing), NotACode::Missing.to_string());
        assert_eq!(not_a_code(NotACode::Broken), NotACode::Broken.to_string());
        assert_eq!(not_a_code(NotACode::Newer), NotACode::Newer.to_string());
        assert_eq!(note(Note::BranchNotValves), Note::BranchNotValves.to_string());
        assert_eq!(note(Note::OtherToolsLines), Note::OtherToolsLines.to_string());
    }

    #[test]
    fn names_of_roles_ranks_and_attributes_in_english_are_the_engines() {
        for each in Role::ALL {
            assert_eq!(role(each), each.name());
            assert_eq!(as_played(each), each.as_played());
        }
        for each in Rank::ALL {
            assert_eq!(rank(each), each.name());
        }
        for each in Attribute::ALL {
            assert_eq!(attribute(each), each.name());
        }
        for each in Style::ALL {
            assert_eq!(style(each), each.name());
        }
    }
}
