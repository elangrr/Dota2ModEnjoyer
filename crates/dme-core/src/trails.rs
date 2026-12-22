use crate::apply::Pick;
use crate::error::{Error, Result};
use crate::items::AttachedEffect;
use crate::kv3::{self, Compiled, Value};
use crate::resource;
use crate::vpk::{Archive, NewFile};

const WHAT: &str = "a walk trail's effect file";

pub const SLOT: &str = "trail";

pub const DEFAULT_PICTURE: &str = "econ/sockets/gem_effect";

pub const ALIAS_PREFIX: &str = "particles/dme_trails/";

pub const HERO_FX_ALIAS_PREFIX: &str = "particles/dme_fx/";

const KV3_LONG_ARRAY: u8 = 10;
const KV3_TRUE: u8 = 13;

const CONFIGS: &str = "m_controlPointConfigurations";
const NAME: &str = "m_name";
const PREVIEW: &str = "preview";
const DRIVERS: &str = "m_drivers";
const POINT: &str = "m_iControlPoint";
const ENTITY: &str = "m_entityName";
const ATTACH_TYPE: &str = "m_iAttachType";
const ATTACHMENT_NAME: &str = "m_attachmentName";
const PARENT: &str = "parent";
const FALLBACK_BOUNDS: &str = "m_bShouldHitboxesFallbackToRenderBounds";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrismaticColor {
    pub index: u32,
    pub id: &'static str,
    pub name: &'static str,
    pub color_key: &'static str,
    pub rgb: [u8; 3],
}

pub const PRISMATIC_COLORS: &[PrismaticColor] = &[
    PrismaticColor { index: 1, id: "pyroclastic", name: "Pyroclastic Flow", color_key: "unusual_lava_roshan", rgb: [255, 120, 50] },
    PrismaticColor { index: 2, id: "ember_flame", name: "Ember Flame", color_key: "unusual_ember_flame", rgb: [255, 198, 4] },
    PrismaticColor { index: 3, id: "midas_gold", name: "Midas Gold", color_key: "unusual_midas_gold", rgb: [255, 202, 21] },
    PrismaticColor { index: 4, id: "diretide_orange", name: "Diretide Orange", color_key: "unusual_diretide_orange", rgb: [247, 157, 0] },
    PrismaticColor { index: 5, id: "reflections_shade", name: "Reflection's Shade", color_key: "unusual_terrorblade_abysm", rgb: [255, 60, 40] },
    PrismaticColor { index: 6, id: "vermillion", name: "Vermillion Renewal", color_key: "unusual_vermilion_renewal", rgb: [202, 1, 35] },
    PrismaticColor { index: 7, id: "blossom_red", name: "Blossom Red", color_key: "unusual_blossom_red", rgb: [215, 96, 146] },
    PrismaticColor { index: 8, id: "plushy_shag", name: "Plushy Shag", color_key: "unusual_plush_shagbark", rgb: [255, 193, 220] },
    PrismaticColor { index: 9, id: "rubiline", name: "Rubiline", color_key: "unusual_rubiline", rgb: [209, 31, 161] },
    PrismaticColor { index: 10, id: "champions_purple", name: "Champion's Purple", color_key: "unusual_international_courier_2014", rgb: [127, 72, 195] },
    PrismaticColor { index: 11, id: "bright_purple", name: "Bright Purple", color_key: "unusual_bright_purple", rgb: [130, 50, 237] },
    PrismaticColor { index: 12, id: "champions_blue", name: "Champion's Blue", color_key: "unusual_international_courier_2012", rgb: [80, 125, 254] },
    PrismaticColor { index: 13, id: "glacial_flow", name: "Glacial Flow", color_key: "unusual_ice_roshan", rgb: [50, 171, 220] },
    PrismaticColor { index: 14, id: "bright_green", name: "Bright Green", color_key: "unusual_bright_green", rgb: [161, 255, 89] },
    PrismaticColor { index: 15, id: "creators_light", name: "Creator's Light", color_key: "unusual_creators_light", rgb: [220, 242, 255] },
    PrismaticColor { index: 16, id: "ships_in_the_night", name: "Ships in the Night", color_key: "unusual_ships_in_the_night", rgb: [25, 25, 112] },
];

pub fn prismatic_color(style: u32) -> Option<&'static PrismaticColor> {
    PRISMATIC_COLORS.iter().find(|color| color.index == style)
}

pub fn prismatic_by_name(text: &str) -> Option<&'static PrismaticColor> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(exact) = PRISMATIC_COLORS.iter().find(|c| {
        c.id.eq_ignore_ascii_case(trimmed)
            || c.name.eq_ignore_ascii_case(trimmed)
            || c.color_key.eq_ignore_ascii_case(trimmed)
    }) {
        return Some(exact);
    }
    let norm = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let needle = norm(trimmed);
    if needle.is_empty() {
        return None;
    }
    PRISMATIC_COLORS
        .iter()
        .find(|c| norm(c.id) == needle || norm(c.name) == needle || norm(c.color_key) == needle)
}

pub fn rgb_string(rgb: [u8; 3]) -> String {
    format!("{} {} {}", rgb[0], rgb[1], rgb[2])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trail {
    pub id: &'static str,
    pub name: &'static str,
    pub picture: &'static str,
    pub system: &'static str,
    pub default_color: Option<[u8; 3]>,
    pub feet_children: &'static [&'static str],
    pub fallback_bounds: bool,
}

pub const TRAILS: &[Trail] = &[
    Trail {
        id: "ethereal_flame",
        name: "Ethereal Flame",
        picture: "spellicons/lina_fiery_soul",
        system: "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf",
        default_color: Some([255, 120, 50]),
        feet_children: &["particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf"],
        fallback_bounds: true,
    },
    Trail {
        id: "burning_doom",
        name: "Trail of Burning Doom",
        picture: "spellicons/batrider_firefly",
        system: "particles/econ/courier/courier_trail_lava/courier_trail_lava.vpcf",
        default_color: Some([208, 61, 51]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "touch_of_flame",
        name: "Touch of Flame",
        picture: "econ/courier/baby_rosh/babyroshan_elemental1",
        system: "particles/econ/courier/courier_roshan_lava/courier_roshan_lava.vpcf",
        default_color: Some([255, 120, 50]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "touch_of_midas",
        name: "Touch of Midas",
        picture: "econ/courier/baby_rosh/babyroshan1",
        system: "particles/econ/courier/courier_golden_roshan/golden_roshan_ambient.vpcf",
        default_color: Some([255, 202, 21]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "touch_of_frost",
        name: "Touch of Frost",
        picture: "econ/courier/baby_rosh/babyroshan_elemental2",
        system: "particles/econ/courier/courier_roshan_frost/courier_roshan_frost_ambient.vpcf",
        default_color: Some([50, 171, 220]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "ionic_vapor",
        name: "Ionic Vapor",
        picture: "econ/courier/baby_rosh/babyroshan2",
        system: "particles/econ/courier/courier_platinum_roshan/platinum_roshan_ambient.vpcf",
        default_color: Some([213, 227, 245]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "dark_moon",
        name: "Dark Moon",
        picture: "econ/courier/baby_rosh/babyroshan3",
        system: "particles/econ/courier/courier_roshan_darkmoon/courier_roshan_darkmoon.vpcf",
        default_color: Some([255, 120, 50]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "jade_roshan",
        name: "Jade Roshan",
        picture: "econ/courier/baby_rosh/babyroshan5",
        system: "particles/econ/courier/courier_roshan_ti8/courier_roshan_ti8.vpcf",
        default_color: Some([85, 255, 25]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "lotus_blossom",
        name: "Trail of the Lotus Blossom",
        picture: "econ/tools/forbidden_lotus_scrollcase",
        system: "particles/econ/courier/courier_trail_blossoms/courier_trail_blossoms.vpcf",
        default_color: Some([215, 96, 146]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "spirit_of_ember",
        name: "Spirit of Ember",
        picture: "spellicons/ember_spirit_flame_guard",
        system: "particles/econ/courier/courier_trail_ember/courier_trail_ember.vpcf",
        default_color: Some([255, 198, 4]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "spirit_of_earth",
        name: "Spirit of Earth",
        picture: "spellicons/earth_spirit_rolling_boulder",
        system: "particles/econ/courier/courier_trail_earth/courier_trail_earth.vpcf",
        default_color: Some([90, 195, 85]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "sunfire",
        name: "Sunfire",
        picture: "spellicons/phoenix_supernova",
        system: "particles/econ/courier/courier_trail_05/courier_trail_05.vpcf",
        default_color: Some([255, 238, 188]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "resonant_energy",
        name: "Resonant Energy",
        picture: "items/ethereal_blade",
        system: "particles/econ/courier/courier_trail_02/courier_trail_02.vpcf",
        default_color: Some([80, 125, 254]),
        feet_children: &["particles/econ/courier/courier_trail_02/courier_trail_02b.vpcf"],
        fallback_bounds: true,
    },
    Trail {
        id: "orbital_decay",
        name: "Orbital Decay",
        picture: "spellicons/void_spirit_astral_step",
        system: "particles/econ/courier/courier_trail_orbit/courier_trail_orbit.vpcf",
        default_color: Some([130, 50, 237]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "bleak_hallucination",
        name: "Bleak Hallucination",
        picture: "spellicons/spectre_haunt",
        system: "particles/econ/courier/courier_trail_spirit/courier_trail_spirit.vpcf",
        default_color: Some([220, 242, 255]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "champions_2012",
        name: "Champion's Aura 2012",
        picture: "econ/courier/drodo/drodo",
        system: "particles/econ/courier/courier_trail_int_2012/courier_trail_international_2012.vpcf",
        default_color: Some([80, 125, 254]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "champions_2013",
        name: "Champion's Aura 2013",
        picture: "econ/courier/smeevil_magic_carpet/smeevil_magic_carpet",
        system: "particles/econ/courier/courier_trail_international_2013/courier_international_2013.vpcf",
        default_color: Some([21, 165, 21]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "champions_2014",
        name: "Champion's Aura 2014",
        picture: "econ/courier/frull/frull_courier",
        system: "particles/econ/courier/courier_trail_international_2014/courier_international_2014.vpcf",
        default_color: Some([127, 72, 195]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "rubiline_sheen",
        name: "Rubiline Sheen",
        picture: "econ/tools/rubiline_sheen_scrollcase",
        system: "particles/econ/courier/courier_trail_ruby/courier_trail_ruby.vpcf",
        default_color: Some([209, 31, 161]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "divine_essence",
        name: "Divine Essence",
        picture: "spellicons/omniknight_purification",
        system: "particles/econ/courier/courier_trail_divine/courier_divine_ambient.vpcf",
        default_color: Some([220, 242, 255]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "emerald_ectoplasm",
        name: "Emerald Ectoplasm",
        picture: "econ/tools/emerald_polycount_scrollcase",
        system: "particles/econ/courier/courier_polycount_01/courier_trail_polycount_01.vpcf",
        default_color: Some([55, 134, 77]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "frostivus_frost",
        name: "Frostivus Frost",
        picture: "econ/tools/frostivus_chest",
        system: "particles/econ/courier/courier_trail_winter_2012/courier_trail_winter_2012.vpcf",
        default_color: Some([148, 202, 208]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "diretide_corruption",
        name: "Diretide Corruption",
        picture: "econ/tools/diretide20_pumpkin_head",
        system: "particles/econ/courier/courier_trail_hw_2012/courier_trail_hw_2012.vpcf",
        default_color: Some([161, 255, 89]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "felicity_blessing",
        name: "Felicity's Blessing",
        picture: "spellicons/furion_sprout",
        system: "particles/econ/courier/courier_trail_03/courier_trail_03.vpcf",
        default_color: Some([81, 179, 80]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "crystal_rift",
        name: "Crystal Rift",
        picture: "spellicons/crystal_maiden_crystal_nova",
        system: "particles/econ/courier/courier_crystal_rift/courier_ambient_crystal_rift.vpcf",
        default_color: Some([26, 61, 133]),
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "wyvern_fire",
        name: "Wyvern Hatchling Fire",
        picture: "econ/courier/baby_winter_wyvern/baby_winter_wyvern",
        system: "particles/econ/courier/courier_wyvern_hatchling/courier_wyvern_hatchling_fire.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "tb_footprints",
        name: "Terrorblade Footprints",
        picture: "econ/heroes/terrorblade/arcana_terrorblade",
        system: "particles/units/heroes/hero_terrorblade/terrorblade_feet_effects.vpcf",
        default_color: Some([255, 60, 40]),
        feet_children: &["particles/units/heroes/hero_terrorblade/terrorblade_feet_effects_b.vpcf"],
        fallback_bounds: true,
    },
    Trail {
        id: "sf_fire_trail",
        name: "Shadow Fiend Fire Trail",
        picture: "econ/items/nevermore/shadowfiend_demon_eater",
        system: "particles/econ/items/shadow_fiend/sf_fire_arcana/sf_fire_arcana_trail.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "hellfire",
        name: "Hellfire Footprints",
        picture: "econ/items/queenofpain/queenofpain_arcana/queenofpain_arcana",
        system: "particles/econ/items/queen_of_pain/qop_arcana/qop_arcana_feet_ambient.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: true,
    },
    Trail {
        id: "arcane_flame",
        name: "Arcane Blue Flame",
        picture: "econ/items/queenofpain/queenofpain_arcana/queenofpain_arcana_style1",
        system: "particles/econ/items/queen_of_pain/qop_arcana/qop_arcana_feet_ambient_v2.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: true,
    },
    Trail {
        id: "ck_hoofprints",
        name: "Fiery Hoofprints",
        picture: "spellicons/chaos_knight_reality_rift",
        system: "particles/units/heroes/hero_chaos_knight/chaos_knight_feet_effects.vpcf",
        default_color: None,
        feet_children: &["particles/units/heroes/hero_chaos_knight/chaos_knight_feet_effects_c.vpcf"],
        fallback_bounds: true,
    },
    Trail {
        id: "burning_steps",
        name: "Burning Embers",
        picture: "items/radiance",
        system: "particles/econ/events/ti6/radiance_owner_ti6_footprint.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: true,
    },
    Trail {
        id: "golden_embers",
        name: "Golden Embers",
        picture: "spellicons/lina/lina_ti7_immortal/lina_lightstrike_array_gold",
        system: "particles/econ/events/ti9/radiance_owner_ti9_footprint.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: true,
    },
    Trail {
        id: "molten_lava",
        name: "Molten Lava Trail",
        picture: "spellicons/doom_bringer_scorched_earth",
        system: "particles/econ/events/fall_2022/player/fall_2022_emblem_effect_player_lava_goop.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: false,
    },
    Trail {
        id: "frost_steps",
        name: "Frost Footprints",
        picture: "econ/items/drow/dread_retribution/drow_arcana_weapon",
        system: "particles/econ/items/drow/drow_arcana/drow_arcana_footsteps.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: true,
    },
    Trail {
        id: "grim_ink",
        name: "Grimstroke Ink Trail",
        picture: "spellicons/grimstroke_ink_trail",
        system: "particles/units/heroes/hero_grimstroke/grimstroke_ink_footsteps.vpcf",
        default_color: None,
        feet_children: &[],
        fallback_bounds: false,
    },
];

pub fn canonical_legacy(id: &str) -> Option<(&'static str, u32)> {
    let trimmed = id.trim();
    if trimmed.eq_ignore_ascii_case("tb_crimson") {
        Some(("tb_footprints", 0))
    } else if trimmed.eq_ignore_ascii_case("tb_cyan") {
        Some(("tb_footprints", 13))
    } else {
        None
    }
}

pub fn kind(id: &str) -> Option<&'static Trail> {
    let trimmed = id.trim();
    let lookup = canonical_legacy(trimmed).map_or(trimmed, |(canonical, _)| canonical);
    TRAILS.iter().find(|trail| trail.id.eq_ignore_ascii_case(lookup))
}

pub fn is_pick(pick: &Pick) -> bool {
    pick.hero.is_none() && pick.slot.eq_ignore_ascii_case(SLOT)
}

pub fn is_colorable_attached_effect(effect: &AttachedEffect<'_>) -> bool {
    effect.is_for_couriers() && effect.id != 4
}

pub fn hero_fx_alias(effect_id: u32) -> String {
    format!("{HERO_FX_ALIAS_PREFIX}effect_{effect_id}.vpcf")
}

pub(crate) fn roshan_fx_alias(effect_id: u32) -> String {
    format!("{HERO_FX_ALIAS_PREFIX}roshan_{effect_id}.vpcf")
}

pub fn default_color_for_attached(effect: &AttachedEffect<'_>) -> [u8; 3] {
    match effect.id {
        73 => return [130, 50, 237],
        156 => return [255, 198, 4],
        _ => {}
    }
    if let Some(rgb) = effect.default_color
        && u16::from(rgb[0]) + u16::from(rgb[1]) + u16::from(rgb[2]) >= 15
    {
        return rgb;
    }
    match effect.id {
        15 => [255, 120, 50],
        16 => [80, 125, 254],
        17 => [80, 125, 254],
        18 => [255, 120, 50],
        19 => [208, 61, 51],
        20 => [80, 125, 254],
        21 => [81, 179, 80],
        22 => [208, 61, 51],
        31 => [255, 66, 0],
        32 => [255, 238, 188],
        37 => [80, 125, 254],
        46 => [161, 255, 89],
        47 => [255, 202, 21],
        57 => [148, 202, 208],
        61 => [215, 96, 146],
        68 => [26, 61, 133],
        74 => [220, 242, 255],
        76 => [98, 110, 91],
        96 => [208, 61, 51],
        109 => [21, 165, 21],
        129 => [209, 31, 161],
        138 => [55, 134, 77],
        155 => [133, 142, 57],
        157 => [90, 195, 85],
        158 => [130, 50, 237],
        159 => [220, 242, 255],
        163 => [213, 227, 245],
        185 => [202, 1, 35],
        196 => [255, 193, 220],
        205 => [50, 171, 220],
        206 => [255, 120, 50],
        268 => [127, 72, 195],
        793 => [255, 120, 50],
        824 => [85, 255, 25],
        _ => [255, 120, 50],
    }
}

pub fn color_for_attached(effect: &AttachedEffect<'_>, style: u32) -> Option<[u8; 3]> {
    if !is_colorable_attached_effect(effect) {
        return None;
    }
    if style == 0 {
        Some(default_color_for_attached(effect))
    } else {
        prismatic_color(style).map(|color| color.rgb)
    }
}

pub fn hero_fx_feet_children(effect_id: u32) -> &'static [&'static str] {
    match effect_id {
        15 => &["particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf"],
        16 => &["particles/econ/courier/courier_trail_02/courier_trail_02b.vpcf"],
        31 => &["particles/econ/courier/courier_eye_glow_defense_01/courier_eye_glow_defense_01c.vpcf"],
        _ => &[],
    }
}

pub fn hero_fx_files(archive: &Archive, effect: &AttachedEffect<'_>) -> Result<Vec<NewFile>> {
    let feet_children = hero_fx_feet_children(effect.id);
    let fallback_bounds = !feet_children.is_empty();
    let alias = hero_fx_alias(effect.id);
    aliased_particle_files(
        archive,
        effect.system,
        &alias,
        feet_children,
        fallback_bounds,
        false,
        &format!("special effect #{}", effect.id),
    )
}

fn compiled_path(path: &str) -> String {
    format!("{}_c", resource::normal(path))
}

fn aliased_particle_files(
    archive: &Archive,
    orig_system: &str,
    alias_system: &str,
    feet_children: &[&str],
    fallback_bounds: bool,
    require_children: bool,
    label: &str,
) -> Result<Vec<NewFile>> {
    let missing = |path: &str| {
        Error::NotFound(format!("this copy of Dota does not have {path}, which {label} needs"))
    };
    let mut out = Vec::new();
    let mut seen = Vec::new();

    let root_path = compiled_path(orig_system);
    let root_bytes = archive.read(&root_path)?.ok_or_else(|| missing(&root_path))?;
    let alias_path = compiled_path(alias_system);
    seen.push(alias_path.clone());
    let root_out = patch_particle(&root_bytes, true, fallback_bounds)?.unwrap_or(root_bytes);
    out.push((alias_path, root_out));

    if fallback_bounds {
        for &child in feet_children {
            let child_path = compiled_path(child);
            if seen.iter().any(|known| known == &child_path) {
                continue;
            }
            seen.push(child_path.clone());
            let Some(child_bytes) = archive.read(&child_path)? else {
                if require_children {
                    return Err(missing(&child_path));
                }
                continue;
            };
            if let Some(patched) = patch_particle(&child_bytes, false, true)? {
                out.push((child_path, patched));
            }
        }
    }
    Ok(out)
}

impl Trail {
    pub fn is_colorable(&self) -> bool {
        self.default_color.is_some()
    }

    pub fn has_style(&self, style: u32) -> bool {
        style == 0 || (self.is_colorable() && prismatic_color(style).is_some())
    }

    pub fn color_for_style(&self, style: u32) -> Option<[u8; 3]> {
        if !self.is_colorable() {
            return None;
        }
        if style == 0 {
            self.default_color
        } else {
            prismatic_color(style).map(|color| color.rgb)
        }
    }

    pub fn alias_system(&self) -> String {
        format!("{ALIAS_PREFIX}{}.vpcf", self.id)
    }

    pub fn is_there(&self, archive: &Archive) -> bool {
        archive.contains(&compiled_path(self.system))
            && self.feet_children.iter().all(|child| archive.contains(&compiled_path(child)))
    }

    pub fn files(&self, archive: &Archive) -> Result<Vec<NewFile>> {
        let alias = self.alias_system();
        aliased_particle_files(
            archive,
            self.system,
            &alias,
            self.feet_children,
            self.fallback_bounds,
            true,
            &format!("the {} walk trail", self.name),
        )
    }
}

fn patch_particle(file: &[u8], force_parent_drivers: bool, force_fallback_bounds: bool) -> Result<Option<Vec<u8>>> {
    let compiled = Compiled::parse(file)?;
    let mut block = kv3::decode_block(compiled.data())?;
    let plain = block.encode_uncompressed()?;
    if kv3::decode_block(&plain)?.value != block.value {
        return Err(Error::format(WHAT, "it does not come out as it went in"));
    }

    let version = block.version();
    let array_kind = if version >= 4 { kv3::SHORT_ARRAY } else { KV3_LONG_ARRAY };
    let mut changed = false;
    if force_parent_drivers {
        changed |= ensure_parent_drivers(&mut block.value, array_kind);
    }
    if force_fallback_bounds {
        changed |= ensure_fallback_bounds(&mut block.value, version);
    }
    if !changed {
        return Ok(None);
    }

    let encoded = block.encode_uncompressed()?;
    compiled.with_data(&encoded).map(Some)
}

fn parent_driver() -> Value {
    Value::Object(vec![(ENTITY.to_string(), Value::String(Some(PARENT.to_string())))])
}

fn preview_config(array_kind: u8) -> Value {
    Value::Object(vec![
        (NAME.to_string(), Value::String(Some(PREVIEW.to_string()))),
        (DRIVERS.to_string(), Value::Typed(array_kind, kv3::OBJECT, vec![parent_driver()])),
    ])
}

fn driver_str<'a>(driver: &'a [(String, Value)], key: &str) -> Option<&'a str> {
    driver.iter().find(|(name, _)| name == key).and_then(|(_, val)| val.as_str())
}

fn is_world_or_custom_origin(driver: &[(String, Value)]) -> bool {
    driver_str(driver, ATTACH_TYPE).is_some_and(|kind| {
        kind.eq_ignore_ascii_case("PATTACH_WORLDORIGIN") || kind.eq_ignore_ascii_case("PATTACH_CUSTOMORIGIN")
    })
}

fn set_entity_parent(driver: &mut Vec<(String, Value)>) -> bool {
    let parent = Value::String(Some(PARENT.to_string()));
    match member_mut(driver, ENTITY) {
        Some(entity) if *entity == parent => false,
        Some(entity) => {
            *entity = parent;
            true
        }
        None => {
            driver.push((ENTITY.to_string(), parent));
            true
        }
    }
}

fn ensure_parent_drivers(root: &mut Value, array_kind: u8) -> bool {
    let Some(members) = members_mut(root) else {
        return false;
    };
    let Some(configs_val) = member_mut(members, CONFIGS) else {
        members.push((
            CONFIGS.to_string(),
            Value::Typed(array_kind, kv3::OBJECT, vec![preview_config(array_kind)]),
        ));
        return true;
    };
    if items_mut(configs_val).is_none_or(|items| items.is_empty()) {
        *configs_val = Value::Typed(array_kind, kv3::OBJECT, vec![preview_config(array_kind)]);
        return true;
    }

    let mut changed = false;
    for config in items_mut(configs_val).into_iter().flatten() {
        let Some(cfg_members) = members_mut(config) else {
            continue;
        };
        let Some(drivers_val) = member_mut(cfg_members, DRIVERS) else {
            cfg_members.push((
                DRIVERS.to_string(),
                Value::Typed(array_kind, kv3::OBJECT, vec![parent_driver()]),
            ));
            changed = true;
            continue;
        };
        if items_mut(drivers_val).is_none_or(|items| items.is_empty()) {
            *drivers_val = Value::Typed(array_kind, kv3::OBJECT, vec![parent_driver()]);
            changed = true;
            continue;
        }
        let Some(drivers) = items_mut(drivers_val) else {
            continue;
        };
        let mut found_cp0 = false;
        for driver in drivers.iter_mut().filter_map(members_mut) {
            let is_cp0 = match driver.iter().find(|(name, _)| name == POINT) {
                None | Some((_, Value::Plain(kv3::ZERO) | Value::Int(_, 0))) => true,
                Some(_) => false,
            };
            let world_or_custom = is_world_or_custom_origin(driver);
            if is_cp0 {
                found_cp0 = true;
                let keep_hitloc = !world_or_custom
                    && driver_str(driver, ATTACHMENT_NAME)
                        .is_some_and(|att| att.eq_ignore_ascii_case("attach_hitloc"));
                if !keep_hitloc {
                    let before = driver.len();
                    driver.retain(|(name, _)| name != ATTACH_TYPE && name != ATTACHMENT_NAME);
                    changed |= driver.len() != before;
                }
                changed |= set_entity_parent(driver);
            } else if !world_or_custom {
                let is_eye = driver_str(driver, ATTACHMENT_NAME).is_some_and(|att| {
                    att.len() >= "attach_eye_".len() && att[.."attach_eye_".len()].eq_ignore_ascii_case("attach_eye_")
                });
                if is_eye {
                    let before = driver.len();
                    driver.retain(|(name, _)| name != ATTACH_TYPE && name != ATTACHMENT_NAME);
                    changed |= driver.len() != before;
                }
                changed |= set_entity_parent(driver);
            }
        }
        if !found_cp0 {
            drivers.insert(0, parent_driver());
            changed = true;
        }
    }
    changed
}

fn ensure_fallback_bounds(root: &mut Value, version: u8) -> bool {
    let Some(members) = members_mut(root) else {
        return false;
    };
    let wanted = if version < 4 { Value::Bool(true) } else { Value::Plain(KV3_TRUE) };
    match member_mut(members, FALLBACK_BOUNDS) {
        Some(Value::Bool(true)) if version < 4 => false,
        Some(Value::Plain(KV3_TRUE) | Value::Bool(true)) if version >= 4 => false,
        Some(value) => {
            *value = wanted;
            true
        }
        None => {
            members.push((FALLBACK_BOUNDS.to_string(), wanted));
            true
        }
    }
}

fn members_mut(value: &mut Value) -> Option<&mut Vec<(String, Value)>> {
    match value {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

fn member_mut<'v>(members: &'v mut [(String, Value)], key: &str) -> Option<&'v mut Value> {
    members.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value)
}

fn items_mut(value: &mut Value) -> Option<&mut Vec<Value>> {
    match value {
        Value::Array(items) | Value::Typed(_, _, items) => Some(items),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::kv3::earlier;
    use crate::vpk::{self, PackFile};

    const KV3_FALSE: u8 = 14;
    const KV3_INT32: u8 = 11;

    fn text(value: &str) -> Value {
        Value::String(Some(value.to_string()))
    }

    fn object(members: &[(&str, Value)]) -> Value {
        Value::Object(members.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect())
    }

    fn compiled_vpcf(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(28 + data.len());
        let total = (28 + data.len()) as u32;
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(&12u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(b"DATA");
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn make_vpcf_earlier(version: u8, root: Value) -> Vec<u8> {
        let block = earlier::Document::made(version, 1, root).write().unwrap();
        compiled_vpcf(&block)
    }

    fn make_vpcf_v5(root: Value) -> Vec<u8> {
        let block = kv3::encode_block_uncompressed([9u8; 16], &root).unwrap();
        compiled_vpcf(&block)
    }

    pub(crate) fn files_of(trail: &Trail) -> Vec<String> {
        let mut paths = vec![compiled_path(trail.system)];
        for &child in trail.feet_children {
            paths.push(compiled_path(child));
        }
        paths.sort();
        paths.dedup();
        paths
    }

    #[test]
    fn all_36_trails_and_16_prismatic_colors_have_unique_ids_names_and_valid_paths() {
        assert_eq!(TRAILS.len(), 36);
        assert_eq!(PRISMATIC_COLORS.len(), 16);
        assert_eq!(prismatic_color(0), None);
        assert_eq!(prismatic_color(17), None);
        for (idx, color) in PRISMATIC_COLORS.iter().enumerate() {
            assert_eq!(color.index, idx as u32 + 1);
            assert!(!color.id.is_empty() && !color.name.is_empty() && color.color_key.starts_with("unusual_"));
            assert_eq!(prismatic_color(color.index), Some(color));
            assert_eq!(prismatic_by_name(color.id), Some(color));
            assert_eq!(prismatic_by_name(&color.name.to_uppercase()), Some(color));
            assert_eq!(prismatic_by_name(color.color_key), Some(color));
            assert!(PRISMATIC_COLORS[..idx].iter().all(|o| o.id != color.id && o.name != color.name && o.color_key != color.color_key));
        }
        assert_eq!(prismatic_by_name("creators light").map(|c| c.index), Some(15));
        assert_eq!(prismatic_by_name("glacial-flow").map(|c| c.index), Some(13));
        assert_eq!(prismatic_by_name("no_such_color"), None);
        assert_eq!(rgb_string([255, 120, 50]), "255 120 50");

        let colorable_count = TRAILS.iter().filter(|t| t.is_colorable()).count();
        assert_eq!(colorable_count, 26, "25 courier ethereals + tb_footprints");

        for (idx, trail) in TRAILS.iter().enumerate() {
            assert!(
                !trail.id.is_empty() && trail.id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')),
                "{}",
                trail.id
            );
            assert!(!trail.name.is_empty() && !trail.picture.is_empty(), "{}", trail.id);
            assert!(trail.system.starts_with("particles/") && trail.system.ends_with(".vpcf"), "{}", trail.system);
            assert_eq!(trail.alias_system(), format!("{ALIAS_PREFIX}{}.vpcf", trail.id));
            assert!(trail.has_style(0));
            assert_eq!(trail.has_style(1), trail.is_colorable());
            assert_eq!(trail.has_style(16), trail.is_colorable());
            assert!(!trail.has_style(17));
            assert_eq!(trail.color_for_style(0), trail.default_color);
            if trail.is_colorable() {
                assert_eq!(trail.color_for_style(13), Some([50, 171, 220]));
                assert_eq!(trail.color_for_style(17), None);
            } else {
                assert_eq!(trail.color_for_style(1), None);
            }
            for &child in trail.feet_children {
                assert!(child.starts_with("particles/") && child.ends_with(".vpcf"), "{child}");
                assert!(trail.fallback_bounds, "{} has feet_children without fallback_bounds", trail.id);
            }
            assert!(
                TRAILS[..idx].iter().all(|other| other.id != trail.id && other.name != trail.name),
                "duplicate trail {}",
                trail.id
            );
            assert_eq!(kind(&trail.id.to_uppercase()), Some(trail));
            assert_eq!(kind(&format!("  {} ", trail.id)), Some(trail));
        }
        assert_eq!(kind("no_such_trail"), None);
    }

    #[test]
    fn legacy_tb_ids_resolve_and_migrate_cleanly() {
        let tb = kind("tb_footprints").unwrap();
        assert_eq!(kind("tb_crimson"), Some(tb));
        assert_eq!(kind("TB_CYAN"), Some(tb));
        assert_eq!(canonical_legacy("tb_crimson"), Some(("tb_footprints", 0)));
        assert_eq!(canonical_legacy("tb_cyan"), Some(("tb_footprints", 13)));
        assert_eq!(canonical_legacy("ethereal_flame"), None);
    }

    #[test]
    fn hero_fx_helpers_cover_colorable_defaults_aliases_and_feet_children() {
        let ef = AttachedEffect { id: 15, system: "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf", default_color: None };
        let selfmade = AttachedEffect { id: 4, system: "particles/econ/courier/courier_selfmade/selfmade.vpcf", default_color: None };
        let ember = AttachedEffect {
            id: 156,
            system: "particles/econ/courier/courier_trail_ember/courier_trail_ember.vpcf",
            default_color: Some([54, 52, 33]),
        };
        let cursed = AttachedEffect {
            id: 73,
            system: "particles/econ/courier/courier_trail_cursed/courier_cursed_ambient.vpcf",
            default_color: Some([6, 6, 6]),
        };
        let custom_bright = AttachedEffect {
            id: 999,
            system: "particles/econ/courier/custom/custom.vpcf",
            default_color: Some([10, 200, 100]),
        };
        let seasonal = AttachedEffect { id: 826, system: "particles/econ/seasonal/seasonal_ambient_silver.vpcf", default_color: None };

        assert!(is_colorable_attached_effect(&ef));
        assert!(!is_colorable_attached_effect(&selfmade));
        assert!(!is_colorable_attached_effect(&seasonal));
        assert_eq!(hero_fx_alias(15), "particles/dme_fx/effect_15.vpcf");
        assert_eq!(default_color_for_attached(&ef), [255, 120, 50]);
        assert_eq!(default_color_for_attached(&ember), [255, 198, 4]);
        assert_eq!(default_color_for_attached(&cursed), [130, 50, 237]);
        assert_eq!(default_color_for_attached(&custom_bright), [10, 200, 100]);
        assert_eq!(color_for_attached(&ef, 0), Some([255, 120, 50]));
        assert_eq!(color_for_attached(&ef, 13), Some([50, 171, 220]));
        assert_eq!(color_for_attached(&ef, 99), None);
        assert_eq!(color_for_attached(&seasonal, 0), None);
        assert_eq!(hero_fx_feet_children(15), ["particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf"]);
        assert_eq!(hero_fx_feet_children(16), ["particles/econ/courier/courier_trail_02/courier_trail_02b.vpcf"]);
        assert_eq!(hero_fx_feet_children(31), ["particles/econ/courier/courier_eye_glow_defense_01/courier_eye_glow_defense_01c.vpcf"]);
        assert!(hero_fx_feet_children(96).is_empty());
    }

    #[test]
    fn a_pick_for_trails_is_told_by_its_slot() {
        assert!(is_pick(&Pick::world("trail", "ethereal_flame")));
        assert!(is_pick(&Pick::world("Trail", "hellfire")));
        assert!(!is_pick(&Pick::world("trees", "autumn")));
        assert!(!is_pick(&Pick::hero("npc_dota_hero_axe", "trail", "ethereal_flame")));
    }

    #[test]
    fn patches_drivers_eye_attachments_and_canonical_fallback_bounds_across_kv3_v2_v4_and_v5() {
        let root_v2 = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (FALLBACK_BOUNDS, Value::Plain(KV3_FALSE)),
            (
                CONFIGS,
                Value::Typed(
                    KV3_LONG_ARRAY,
                    kv3::OBJECT,
                    vec![object(&[
                        (NAME, text(PREVIEW)),
                        (
                            DRIVERS,
                            Value::Typed(
                                KV3_LONG_ARRAY,
                                kv3::OBJECT,
                                vec![
                                    object(&[
                                        (ATTACH_TYPE, text("PATTACH_WORLDORIGIN")),
                                        (ATTACHMENT_NAME, text("attach_hitloc")),
                                        (ENTITY, text("self")),
                                    ]),
                                    object(&[
                                        (POINT, Value::Int(KV3_INT32, 1)),
                                        (ATTACH_TYPE, text("PATTACH_WORLDORIGIN")),
                                        (ENTITY, text("self")),
                                    ]),
                                    object(&[
                                        (POINT, Value::Int(KV3_INT32, 2)),
                                        (ATTACH_TYPE, text("PATTACH_POINT_FOLLOW")),
                                        (ATTACHMENT_NAME, text("attach_eye_r")),
                                        (ENTITY, text("self")),
                                    ]),
                                    object(&[
                                        (POINT, Value::Int(KV3_INT32, 3)),
                                        (ATTACH_TYPE, text("PATTACH_POINT_FOLLOW")),
                                        (ATTACHMENT_NAME, text("attach_hitloc")),
                                        (ENTITY, text("self")),
                                    ]),
                                    object(&[
                                        (POINT, Value::Int(KV3_INT32, 4)),
                                        (ATTACH_TYPE, text("PATTACH_CUSTOMORIGIN")),
                                        (ENTITY, text("self")),
                                    ]),
                                ],
                            ),
                        ),
                    ])],
                ),
            ),
        ]);
        let patched_v2 = patch_particle(&make_vpcf_earlier(2, root_v2), true, true).unwrap().expect("v2 changed");
        let decoded_v2 = kv3::decode_block(Compiled::parse(&patched_v2).unwrap().data()).unwrap();
        assert_eq!(decoded_v2.version(), 2);
        assert_eq!(decoded_v2.value.get(FALLBACK_BOUNDS), Some(&Value::Bool(true)), "v2 must emit canonical Value::Bool(true)");
        let Value::Typed(_, _, configs) = decoded_v2.value.get(CONFIGS).unwrap() else { panic!("configs") };
        let Value::Typed(_, _, drivers) = configs[0].get(DRIVERS).unwrap() else { panic!("drivers") };
        assert_eq!(drivers.len(), 5);
        assert_eq!(drivers[0].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(drivers[0].get(ATTACH_TYPE), None);
        assert_eq!(drivers[0].get(ATTACHMENT_NAME), None);
        assert_eq!(drivers[1].get(ENTITY), Some(&text("self")));
        assert_eq!(drivers[1].get(ATTACH_TYPE), Some(&text("PATTACH_WORLDORIGIN")));
        assert_eq!(drivers[2].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(drivers[2].get(ATTACH_TYPE), None);
        assert_eq!(drivers[2].get(ATTACHMENT_NAME), None);
        assert_eq!(drivers[3].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(drivers[3].get(ATTACH_TYPE), Some(&text("PATTACH_POINT_FOLLOW")));
        assert_eq!(drivers[3].get(ATTACHMENT_NAME), Some(&text("attach_hitloc")));
        assert_eq!(drivers[4].get(ENTITY), Some(&text("self")));
        assert_eq!(drivers[4].get(ATTACH_TYPE), Some(&text("PATTACH_CUSTOMORIGIN")));
        assert_eq!(patch_particle(&patched_v2, true, true).unwrap(), None);

        let root_hitloc = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (
                CONFIGS,
                Value::Typed(
                    KV3_LONG_ARRAY,
                    kv3::OBJECT,
                    vec![object(&[
                        (NAME, text(PREVIEW)),
                        (
                            DRIVERS,
                            Value::Typed(
                                KV3_LONG_ARRAY,
                                kv3::OBJECT,
                                vec![object(&[
                                    (ATTACH_TYPE, text("PATTACH_POINT_FOLLOW")),
                                    (ATTACHMENT_NAME, text("attach_hitloc")),
                                    (ENTITY, text("self")),
                                ])],
                            ),
                        ),
                    ])],
                ),
            ),
        ]);
        let patched_hl = patch_particle(&make_vpcf_earlier(2, root_hitloc), true, false).unwrap().expect("hitloc changed");
        let decoded_hl = kv3::decode_block(Compiled::parse(&patched_hl).unwrap().data()).unwrap();
        let Value::Typed(_, _, configs) = decoded_hl.value.get(CONFIGS).unwrap() else { panic!("configs") };
        let Value::Typed(_, _, drivers) = configs[0].get(DRIVERS).unwrap() else { panic!("drivers") };
        assert_eq!(drivers[0].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(drivers[0].get(ATTACH_TYPE), Some(&text("PATTACH_POINT_FOLLOW")));
        assert_eq!(drivers[0].get(ATTACHMENT_NAME), Some(&text("attach_hitloc")));
        assert_eq!(patch_particle(&patched_hl, true, false).unwrap(), None);

        let root_v2_missing = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (FALLBACK_BOUNDS, Value::Plain(KV3_TRUE)),
        ]);
        let patched_v2_missing = patch_particle(&make_vpcf_earlier(2, root_v2_missing), true, true).unwrap().expect("v2 missing changed");
        let decoded_v2_missing = kv3::decode_block(Compiled::parse(&patched_v2_missing).unwrap().data()).unwrap();
        assert_eq!(decoded_v2_missing.version(), 2);
        assert_eq!(decoded_v2_missing.value.get(FALLBACK_BOUNDS), Some(&Value::Bool(true)), "non-canonical KV3_TRUE fixed to Bool(true) on v2");
        let Value::Typed(cfg_kind, kv3::OBJECT, configs) = decoded_v2_missing.value.get(CONFIGS).unwrap() else { panic!("v2 configs") };
        assert_eq!(*cfg_kind, KV3_LONG_ARRAY, "KV3 v2 must emit LONG_ARRAY (10)");
        let Value::Typed(drv_kind, kv3::OBJECT, drivers) = configs[0].get(DRIVERS).unwrap() else { panic!("v2 drivers") };
        assert_eq!(*drv_kind, KV3_LONG_ARRAY, "KV3 v2 drivers must emit LONG_ARRAY (10)");
        assert_eq!(drivers[0].get(ENTITY), Some(&text(PARENT)));

        let root_v4 = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (FALLBACK_BOUNDS, Value::Bool(false)),
        ]);
        let patched_v4 = patch_particle(&make_vpcf_earlier(4, root_v4), true, true).unwrap().expect("v4 changed");
        let decoded_v4 = kv3::decode_block(Compiled::parse(&patched_v4).unwrap().data()).unwrap();
        assert_eq!(decoded_v4.version(), 4);
        assert_eq!(decoded_v4.value.get(FALLBACK_BOUNDS), Some(&Value::Plain(KV3_TRUE)), "v4 emits canonical KV3_TRUE");
        let Value::Typed(cfg_kind, kv3::OBJECT, configs) = decoded_v4.value.get(CONFIGS).unwrap() else { panic!("configs") };
        assert_eq!(*cfg_kind, kv3::SHORT_ARRAY, "KV3 v4 must emit SHORT_ARRAY (24)");
        let Value::Typed(drv_kind, kv3::OBJECT, drivers) = configs[0].get(DRIVERS).unwrap() else { panic!("drivers") };
        assert_eq!(*drv_kind, kv3::SHORT_ARRAY, "KV3 v4 drivers must emit SHORT_ARRAY (24)");
        assert_eq!(drivers[0].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(patch_particle(&patched_v4, true, true).unwrap(), None);

        let root_v5 = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (CONFIGS, Value::Typed(kv3::SHORT_ARRAY, kv3::OBJECT, vec![object(&[(NAME, text(PREVIEW))])])),
        ]);
        let patched_v5 = patch_particle(&make_vpcf_v5(root_v5), true, true).unwrap().expect("v5 changed");
        let compiled_v5 = Compiled::parse(&patched_v5).unwrap();
        let val_v5 = compiled_v5.values().unwrap();
        assert_eq!(val_v5.get(FALLBACK_BOUNDS), Some(&Value::Plain(KV3_TRUE)));
        let Value::Typed(_, _, configs) = val_v5.get(CONFIGS).unwrap() else { panic!("configs") };
        let Value::Typed(_, _, drivers) = configs[0].get(DRIVERS).unwrap() else { panic!("drivers") };
        assert_eq!(drivers[0].get(ENTITY), Some(&text(PARENT)));
        assert_eq!(patch_particle(&patched_v5, true, true).unwrap(), None);
    }

    #[test]
    fn trail_files_always_outputs_aliased_root_and_modified_feet_children() {
        let already_parent = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (FALLBACK_BOUNDS, Value::Bool(false)),
            (CONFIGS, Value::Typed(KV3_LONG_ARRAY, kv3::OBJECT, vec![preview_config(KV3_LONG_ARRAY)])),
        ]);
        let child_feet = object(&[
            ("_class", text("CParticleSystemDefinition")),
            (FALLBACK_BOUNDS, Value::Bool(false)),
        ]);

        let lava = kind("molten_lava").unwrap();
        let lava_bytes = make_vpcf_earlier(2, already_parent.clone());
        let lava_path = compiled_path(lava.system);
        let archive_lava = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[PackFile { path: &lava_path, data: &lava_bytes }]).unwrap(),
        )
        .unwrap();
        assert!(lava.is_there(&archive_lava));
        let produced_lava = lava.files(&archive_lava).unwrap();
        assert_eq!(produced_lava.len(), 1);
        assert_eq!(produced_lava[0].0, "particles/dme_trails/molten_lava.vpcf_c");
        assert_eq!(produced_lava[0].1, lava_bytes, "unchanged root packed verbatim at alias path");

        let tb = kind("tb_footprints").unwrap();
        let tb_root_bytes = make_vpcf_earlier(4, already_parent);
        let tb_child_bytes = make_vpcf_earlier(2, child_feet);
        let tb_root_path = compiled_path(tb.system);
        let tb_child_path = compiled_path(tb.feet_children[0]);
        let archive_tb = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[
                PackFile { path: &tb_root_path, data: &tb_root_bytes },
                PackFile { path: &tb_child_path, data: &tb_child_bytes },
            ])
            .unwrap(),
        )
        .unwrap();
        assert!(tb.is_there(&archive_tb));
        let produced = tb.files(&archive_tb).unwrap();
        let paths: Vec<&str> = produced.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["particles/dme_trails/tb_footprints.vpcf_c", tb_child_path.as_str()]);
        let dec_root = kv3::decode_block(Compiled::parse(&produced[0].1).unwrap().data()).unwrap();
        let dec_child = kv3::decode_block(Compiled::parse(&produced[1].1).unwrap().data()).unwrap();
        assert_eq!(dec_root.value.get(FALLBACK_BOUNDS), Some(&Value::Plain(KV3_TRUE)));
        assert_eq!(dec_child.value.get(FALLBACK_BOUNDS), Some(&Value::Bool(true)));

        let archive_partial = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[PackFile { path: &tb_root_path, data: &tb_root_bytes }]).unwrap(),
        )
        .unwrap();
        assert!(!tb.is_there(&archive_partial));
        assert!(matches!(tb.files(&archive_partial), Err(Error::NotFound(_))));
    }

    #[test]
    fn hero_fx_files_outputs_aliased_root_and_patches_feet_children() {
        let root_v5 = make_vpcf_v5(object(&[
            ("_class", text("CParticleSystemDefinition")),
            (
                CONFIGS,
                Value::Typed(
                    kv3::SHORT_ARRAY,
                    kv3::OBJECT,
                    vec![object(&[
                        (NAME, text(PREVIEW)),
                        (
                            DRIVERS,
                            Value::Typed(
                                kv3::SHORT_ARRAY,
                                kv3::OBJECT,
                                vec![object(&[(ENTITY, text("self"))])],
                            ),
                        ),
                    ])],
                ),
            ),
        ]));
        let child_v5 = make_vpcf_v5(object(&[("_class", text("CParticleSystemDefinition"))]));
        let ef = AttachedEffect {
            id: 15,
            system: "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf",
            default_color: None,
        };
        let archive = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[
                PackFile { path: "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf_c", data: &root_v5 },
                PackFile { path: "particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf_c", data: &child_v5 },
            ])
            .unwrap(),
        )
        .unwrap();
        let produced = hero_fx_files(&archive, &ef).unwrap();
        assert_eq!(
            produced.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
            ["particles/dme_fx/effect_15.vpcf_c", "particles/econ/courier/courier_trail_01/courier_trail_01b.vpcf_c"]
        );
        let root_val = Compiled::parse(&produced[0].1).unwrap().values().unwrap();
        assert_eq!(root_val.get(FALLBACK_BOUNDS), Some(&Value::Plain(KV3_TRUE)));
        let child_val = Compiled::parse(&produced[1].1).unwrap().values().unwrap();
        assert_eq!(child_val.get(FALLBACK_BOUNDS), Some(&Value::Plain(KV3_TRUE)));
    }

    #[test]
    #[ignore = "requires a local Dota 2 installation"]
    fn live_dota_verifies_all_trails() {
        let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
        let archive = Archive::open(&dota.game_archive()).expect("open pak01_dir.vpk");

        let default_pic = crate::pictures::archive_path(DEFAULT_PICTURE);
        let default_pic_bytes = archive.read(&default_pic).unwrap().expect("default trail thumbnail exists");
        crate::pictures::read_texture(&default_pic_bytes).expect("default trail thumbnail parses");

        let verify_drivers = |decoded: &kv3::Kv3Block, path: &str| {
            let expected_arr = if decoded.version() >= 4 { kv3::SHORT_ARRAY } else { KV3_LONG_ARRAY };
            let configs = match decoded.value.get(CONFIGS) {
                Some(Value::Typed(arr_kind, kv3::OBJECT, items)) => {
                    assert_eq!(*arr_kind, expected_arr, "unexpected config array kind on {path} (v{})", decoded.version());
                    items
                }
                Some(Value::Array(items)) => items,
                other => panic!("missing configs on {path}: {other:?}"),
            };
            assert!(!configs.is_empty(), "empty configs on {path}");
            for cfg in configs {
                let drivers = match cfg.get(DRIVERS) {
                    Some(Value::Typed(arr_kind, kv3::OBJECT, items)) => {
                        assert_eq!(*arr_kind, expected_arr, "unexpected driver array kind on {path} (v{})", decoded.version());
                        items
                    }
                    Some(Value::Array(items)) => items,
                    other => panic!("missing drivers on {path}: {other:?}"),
                };
                let mut found_cp0 = false;
                for driver in drivers {
                    let is_cp0 = match driver.get(POINT) {
                        None | Some(Value::Plain(kv3::ZERO) | Value::Int(_, 0)) => true,
                        Some(_) => false,
                    };
                    let world_or_custom = driver.get(ATTACH_TYPE).and_then(Value::as_str).is_some_and(|k| {
                        k.eq_ignore_ascii_case("PATTACH_WORLDORIGIN") || k.eq_ignore_ascii_case("PATTACH_CUSTOMORIGIN")
                    });
                    if is_cp0 {
                        found_cp0 = true;
                        assert_eq!(driver.get(ENTITY), Some(&text(PARENT)), "CP0 entity not parent on {path}");
                        let is_hitloc = driver
                            .get(ATTACHMENT_NAME)
                            .and_then(Value::as_str)
                            .is_some_and(|a| a.eq_ignore_ascii_case("attach_hitloc"));
                        if !is_hitloc {
                            assert_eq!(driver.get(ATTACH_TYPE), None, "CP0 still has m_iAttachType on {path}");
                            assert_eq!(driver.get(ATTACHMENT_NAME), None, "CP0 still has m_attachmentName on {path}");
                        } else {
                            assert!(!world_or_custom, "CP0 hitloc must not be WORLDORIGIN/CUSTOMORIGIN on {path}");
                        }
                    } else if !world_or_custom {
                        assert_eq!(driver.get(ENTITY), Some(&text(PARENT)), "secondary entity-bound CP not parent on {path}");
                        if let Some(att) = driver.get(ATTACHMENT_NAME).and_then(Value::as_str) {
                            assert!(
                                !(att.len() >= 11 && att[..11].eq_ignore_ascii_case("attach_eye_")),
                                "secondary CP still has {att} on {path}"
                            );
                        }
                    }
                }
                assert!(found_cp0, "no CP0 driver on {path}");
            }
        };

        let mut total_packed = 0usize;
        for trail in TRAILS {
            assert!(trail.is_there(&archive), "missing compiled particle(s) for {}", trail.id);

            let pic_path = crate::pictures::archive_path(trail.picture);
            let pic_bytes = archive
                .read(&pic_path)
                .unwrap()
                .unwrap_or_else(|| panic!("missing thumbnail {pic_path} for {}", trail.id));
            crate::pictures::read_texture(&pic_bytes)
                .unwrap_or_else(|e| panic!("invalid thumbnail {pic_path} for {}: {e}", trail.id));

            let alias_path = compiled_path(&trail.alias_system());
            let produced = trail.files(&archive).unwrap_or_else(|e| panic!("{} files() failed: {e}", trail.id));
            assert!(!produced.is_empty(), "{} must always emit aliased root", trail.id);
            assert_eq!(produced[0].0, alias_path, "first output must be alias path for {}", trail.id);

            let mut seen = std::collections::HashSet::new();
            for (path, bytes) in &produced {
                assert!(seen.insert(path.as_str()), "duplicate output path {path} for {}", trail.id);
                let compiled = Compiled::parse(bytes).unwrap_or_else(|e| panic!("Compiled::parse failed on {path}: {e}"));
                let decoded = kv3::decode_block(compiled.data()).unwrap_or_else(|e| panic!("decode_block failed on {path}: {e}"));
                if decoded.version() == 5 {
                    assert_eq!(compiled.values().unwrap(), decoded.value, "v5 Compiled::values mismatch on {path}");
                } else {
                    assert_eq!(earlier::read(compiled.data()).unwrap().root, decoded.value, "v2-4 earlier::read mismatch on {path}");
                }
                let is_root = *path == alias_path;
                assert_eq!(
                    patch_particle(bytes, is_root, trail.fallback_bounds).unwrap(),
                    None,
                    "patched {path} is not idempotent"
                );
                if is_root {
                    verify_drivers(&decoded, path);
                }
                if trail.fallback_bounds {
                    if decoded.version() < 4 {
                        assert_eq!(
                            decoded.value.get(FALLBACK_BOUNDS),
                            Some(&Value::Bool(true)),
                            "KV3 v{} must use canonical Value::Bool(true) on {path}",
                            decoded.version()
                        );
                    } else {
                        assert!(
                            matches!(decoded.value.get(FALLBACK_BOUNDS), Some(Value::Plain(KV3_TRUE) | Value::Bool(true))),
                            "fallback_bounds not true on {path}"
                        );
                    }
                }
            }
            total_packed += produced.len();
            println!(
                "PASS {:<20} colorable={:<5} packed={} ({:?})",
                trail.id,
                trail.is_colorable(),
                produced.len(),
                produced.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>()
            );
        }
        println!("ALL 36 TRAILS PASSED (total packed files across all 36 = {total_packed})");

        let catalog = crate::catalog::Catalog::load(&archive).expect("Catalog::load");
        assert!(catalog.world[0].is_for_trails(), "world[0] must be trail, got {}", catalog.world[0].id);
        assert!(catalog.world[1].is_for_an_emblem(), "world[1] must be emblem, got {}", catalog.world[1].id);
        assert_eq!(catalog.world[0].group(), crate::catalog::Group::HeroOverlays);
        assert_eq!(catalog.world[1].group(), crate::catalog::Group::HeroOverlays);

        let trail_slot = &catalog.world[0];
        assert_eq!(trail_slot.default.picture.as_deref(), Some(default_pic.as_str()));
        assert_eq!(trail_slot.items.len(), 36);
        for (entry, trail) in trail_slot.items.iter().zip(TRAILS.iter()) {
            assert_eq!(entry.id, trail.id);
            assert_eq!(entry.name, trail.name);
            assert_eq!(entry.picture.as_deref(), Some(crate::pictures::archive_path(trail.picture).as_str()));
            if trail.is_colorable() {
                assert_eq!(entry.styles.len(), 17, "{} must have 17 color styles", trail.id);
                assert_eq!(entry.styles[0].index, 0);
                assert_eq!(entry.styles[0].color, trail.default_color);
                for (style, color) in entry.styles[1..].iter().zip(PRISMATIC_COLORS.iter()) {
                    assert_eq!(style.index, color.index);
                    assert_eq!(style.name, color.name);
                    assert_eq!(style.color, Some(color.rgb));
                }
            } else {
                assert!(entry.styles.is_empty(), "{} must have 0 styles", trail.id);
            }
        }

        let vanilla = archive.read(crate::engine::ITEMS_GAME).unwrap().unwrap();
        let game = crate::items::ItemsGame::parse_fast(&vanilla).unwrap();
        let mut colorable_fx = 0usize;
        for effect in catalog.hero_effects.iter().filter(|e| e.colorable) {
            let attached = game.attached_effect(effect.id).expect("attached effect exists");
            assert!(is_colorable_attached_effect(attached));
            assert!(effect.default_color.is_some());
            let files = hero_fx_files(&archive, attached).unwrap_or_else(|e| panic!("hero_fx_files({}) failed: {e}", effect.id));
            assert_eq!(files[0].0, compiled_path(&hero_fx_alias(effect.id)));
            let root_dec = kv3::decode_block(Compiled::parse(&files[0].1).unwrap().data()).unwrap();
            verify_drivers(&root_dec, &files[0].0);
            if matches!(effect.id, 15 | 16 | 31) {
                assert_eq!(files.len(), 2, "effect {} must pack root + feet child", effect.id);
            }
            colorable_fx += 1;
        }
        assert!(colorable_fx >= 34, "expected >= 34 colorable hero effects, got {colorable_fx}");
        println!("ALL {colorable_fx} COLORABLE HERO SPECIAL EFFECTS PASSED");
    }
}
