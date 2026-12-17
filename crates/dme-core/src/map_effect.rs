use crate::apply::Pick;
use crate::error::{Error, Result};
use crate::items::{Item, ItemsGame};
use crate::kv3::{self, Value, earlier};
use crate::resource;
use crate::vpk::{Archive, NewFile};

pub const SLOT: &str = "map_effect";

pub const OWN: &str = "materials/dev/deferred_post_process.vmat";

const TYPE: &[u8] = b"map_effect";
const FOR_THE_MAP: &[u8] = b"map_shader";

const WHAT: &str = "a map effect material";
const OUTLINES_SHADER: &str = "deferred_post_process_outlines.vfx";
const FOG_MODULATION_PARAM: &str = "g_tFogModulationTexture";
pub(crate) const MIST_TEXTURE: &str = "materials/models/effects/mist_00_color_psd_e168b78b.vtex";
const RESOURCE_ID_SEED: u32 = 0xEDAB_CDEF;

pub fn is_pick(pick: &Pick) -> bool {
    pick.hero.is_none() && pick.slot.eq_ignore_ascii_case(SLOT)
}

pub fn material<'a>(game: &ItemsGame<'a>, item: &Item<'a>) -> Option<&'a str> {
    if !item.heroes.is_empty() || game.world_slot(item).as_deref() != Some(SLOT) {
        return None;
    }
    let is = |value: Option<&[u8]>, wanted: &[u8]| value.is_some_and(|value| value.eq_ignore_ascii_case(wanted));
    let blocks = item.block.block("visuals")?.pairs().filter_map(|pair| pair.value.as_block());
    let for_the_map = blocks.into_iter().find(|block| is(block.str("type"), TYPE) && is(block.str("asset"), FOR_THE_MAP))?;
    for_the_map.str("modifier").and_then(|material| std::str::from_utf8(material).ok())
}

const CHECKERED: &[&str] = &["materials/dev/deferred_post_process_aghanim_bp.vmat"];

pub fn shows_checkered(game: &ItemsGame<'_>, item: &Item<'_>) -> bool {
    material(game, item).is_some_and(|material| CHECKERED.iter().any(|known| known.eq_ignore_ascii_case(material)))
}

pub fn is_there(game: &ItemsGame<'_>, archive: &Archive, item: &Item<'_>) -> bool {
    material(game, item).is_some_and(|material| archive.contains(&compiled(material))) && archive.contains(&compiled(OWN))
}

pub fn files(game: &ItemsGame<'_>, archive: &Archive, item: &Item<'_>) -> Result<Vec<NewFile>> {
    let name = item.name.unwrap_or(item.id);
    let material = material(game, item).ok_or_else(|| Error::NotFound(format!("{name} is no map effect")))?;
    let gone = |file: &str| Error::NotFound(format!("this copy of Dota does not have {file}, which {name} needs"));
    if !archive.contains(&compiled(OWN)) {
        return Err(gone(OWN));
    }
    let mut bytes = archive.read(&compiled(material))?.ok_or_else(|| gone(material))?;
    if archive.contains(&compiled(MIST_TEXTURE))
        && let Some(patched) = patch_outlines_fog_texture(&bytes)?
    {
        bytes = patched;
    }
    Ok(vec![(compiled(OWN), bytes)])
}

pub fn patch_outlines_fog_texture(file: &[u8]) -> Result<Option<Vec<u8>>> {
    if file.len() < 16 || u16::from_le_bytes([file[4], file[5]]) != 12 {
        return Ok(None);
    }
    let Ok(blocks) = resource::block_table(file, WHAT) else {
        return Ok(None);
    };
    if blocks.iter().any(|b| b.end().is_none_or(|end| end > file.len())) {
        return Ok(None);
    }
    let Some(data_blk) = blocks.iter().rfind(|b| &b.name == b"DATA") else {
        return Ok(None);
    };
    let Some(data_end) = data_blk.end() else {
        return Ok(None);
    };
    let data = &file[data_blk.start..data_end];
    if !earlier::is_earlier(data) {
        return Ok(None);
    }
    let mut document = earlier::read(data)?;
    let is_outlines = matches!(
        document.root.get("m_shaderName"),
        Some(Value::String(Some(shader))) if shader.eq_ignore_ascii_case(OUTLINES_SHADER)
    );
    if !is_outlines {
        return Ok(None);
    }
    let existing_refs = resource::references(file)?;
    if existing_refs.iter().any(|r| resource::normal_cow(r).as_ref() == MIST_TEXTURE) {
        return Ok(None);
    }
    let is_empty_textures = matches!(
        document.root.get("m_textureParams"),
        Some(Value::Array(items) | Value::Typed(_, _, items)) if items.is_empty()
    );
    if !is_empty_textures {
        return Ok(None);
    }
    if earlier::unpacked(&document.write()?)? != earlier::unpacked(data)? {
        return Err(Error::format(WHAT, "it does not come out as it went in"));
    }

    let Value::Object(members) = &mut document.root else {
        return Ok(None);
    };
    let Some((_, texture_params)) = members.iter_mut().find(|(name, _)| name == "m_textureParams") else {
        return Ok(None);
    };
    *texture_params = Value::Typed(
        kv3::SHORT_ARRAY,
        kv3::OBJECT,
        vec![Value::Object(vec![
            ("m_name".to_string(), Value::String(Some(FOG_MODULATION_PARAM.to_string()))),
            ("m_pValue".to_string(), Value::Marked(1, Box::new(Value::String(Some(MIST_TEXTURE.to_string()))))),
        ])],
    );
    document.not_compressed();
    let new_data = document.write()?;

    let mut new_refs: Vec<&str> = existing_refs.iter().map(String::as_str).collect();
    new_refs.push(MIST_TEXTURE);
    let new_rerl = build_rerl_block(&new_refs)?;

    let has_rerl = blocks.iter().any(|b| &b.name == b"RERL");
    let mut out_blocks: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(blocks.len() + usize::from(!has_rerl));
    if !has_rerl {
        out_blocks.push((*b"RERL", new_rerl.clone()));
    }
    for block in &blocks {
        let end = block.end().ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
        let payload = if &block.name == b"RERL" {
            new_rerl.clone()
        } else if &block.name == b"DATA" {
            new_data.clone()
        } else {
            file[block.start..end].to_vec()
        };
        out_blocks.push((block.name, payload));
    }
    rebuild_vrf(&file[4..8], &out_blocks).map(Some)
}

fn build_rerl_block(paths: &[&str]) -> Result<Vec<u8>> {
    let count = u32::try_from(paths.len()).map_err(|_| Error::format(WHAT, "too many references"))?;
    let strings_start = 8usize
        .checked_add(paths.len().checked_mul(16).ok_or_else(|| Error::format(WHAT, "too many references"))?)
        .ok_or_else(|| Error::format(WHAT, "too many references"))?;
    let total_strings: usize = paths.iter().map(|p| p.len() + 1).sum();
    let mut out = Vec::with_capacity(strings_start + total_strings);
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let mut string_pos = strings_start;
    for (i, path) in paths.iter().enumerate() {
        let rid = resource::murmur64b(path.as_bytes(), RESOURCE_ID_SEED);
        let rel_field_at = 8 + i * 16 + 8;
        let path_rel = u32::try_from(string_pos - rel_field_at).map_err(|_| Error::format(WHAT, "reference table too large"))?;
        out.extend_from_slice(&rid.to_le_bytes());
        out.extend_from_slice(&path_rel.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        string_pos += path.len() + 1;
    }
    for path in paths {
        out.extend_from_slice(path.as_bytes());
        out.push(0);
    }
    Ok(out)
}

fn rebuild_vrf(version_bytes: &[u8], blocks: &[([u8; 4], Vec<u8>)]) -> Result<Vec<u8>> {
    let count = u32::try_from(blocks.len()).map_err(|_| Error::format(WHAT, "too many blocks"))?;
    let table_end = 16usize
        .checked_add(blocks.len().checked_mul(12).ok_or_else(|| Error::format(WHAT, "too many blocks"))?)
        .ok_or_else(|| Error::format(WHAT, "too many blocks"))?;
    let mut out = vec![0u8; table_end];
    out[4..8].copy_from_slice(version_bytes);
    out[8..12].copy_from_slice(&8u32.to_le_bytes());
    out[12..16].copy_from_slice(&count.to_le_bytes());
    for (index, (tag, payload)) in blocks.iter().enumerate() {
        let aligned = out.len().div_ceil(16) * 16;
        out.resize(aligned, 0);
        let start = out.len();
        out.extend_from_slice(payload);
        let entry = 16 + index * 12;
        let rel = u32::try_from(start - (entry + 4)).map_err(|_| Error::format(WHAT, "the file would be too big"))?;
        let len = u32::try_from(payload.len()).map_err(|_| Error::format(WHAT, "the file would be too big"))?;
        out[entry..entry + 4].copy_from_slice(tag);
        out[entry + 4..entry + 8].copy_from_slice(&rel.to_le_bytes());
        out[entry + 8..entry + 12].copy_from_slice(&len.to_le_bytes());
    }
    let total = u32::try_from(out.len()).map_err(|_| Error::format(WHAT, "the file would be too big"))?;
    out[0..4].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

fn compiled(material: &str) -> String {
    format!("{material}_c")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::trees::tests::archive_with;

    pub(crate) const MAP_EFFECTS: &str = r##"
"items_game"
{
	"player_loadout_slots"
	{
		"0"		"courier"
		"1"		"map_effect"
	}
	"prefabs"
	{
		"courier"
		{
			"item_slot"		"courier"
		}
		"map_effect"
		{
			"item_slot"		"map_effect"
		}
	}
	"items"
	{
		"595"
		{
			"name"		"Default Courier"
			"prefab"		"courier"
			"baseitem"		"1"
		}
		"600"
		{
			"name"		"A Courier"
			"prefab"		"courier"
			"visuals"
			{
				"asset_modifier"
				{
					"type"		"map_effect"
					"asset"		"map_shader"
					"modifier"		"materials/dev/deferred_post_process_graphic.vmat"
				}
			}
		}
		"18380"
		{
			"name"		"Graphic Shader Effect"
			"prefab"		"map_effect"
			"image_inventory"		"econ/tools/graphic_shader"
			"item_name"		"#DOTA_Item_Graphic_Shader_Effect"
			"item_rarity"		"seasonal"
			"visuals"
			{
				"asset_modifier0"
				{
					"type"		"map_effect"
					"asset"		"MAP_SHADER"
					"modifier"		"materials/dev/deferred_post_process_graphic.vmat"
				}
				"asset_modifier1"
				{
					"type"		"map_effect"
					"modifier"		"materials/dev/deferred_post_process_graphic_ui.vmat"
				}
			}
		}
		"18381"
		{
			"name"		"Screen Effect"
			"prefab"		"map_effect"
			"visuals"
			{
				"asset_modifier"
				{
					"type"		"map_effect"
					"asset"		"post_effect_shader"
					"modifier"		"materials/dev/postprocess_special_effect_crt.vmat"
				}
			}
		}
	}
}
"##;

    pub(crate) const GRAPHIC: &str = "materials/dev/deferred_post_process_graphic.vmat_c";
    pub(crate) const OWN_FILE: &str = "materials/dev/deferred_post_process.vmat_c";

    #[test]
    fn a_map_effect_names_the_material_to_draw_the_map_through() {
        let game = ItemsGame::parse(MAP_EFFECTS.as_bytes()).unwrap();
        let of = |id: &str| material(&game, game.item(id).unwrap());
        assert_eq!(of("18380"), Some("materials/dev/deferred_post_process_graphic.vmat"));
        assert_eq!(of("18381"), None, "it changes something else than the map's material");
        assert_eq!(of("600"), None, "a courier is no map effect, whatever it names");
        assert_eq!(of("595"), None);

        assert!(is_pick(&Pick::world("map_effect", "18380")));
        assert!(is_pick(&Pick::world("Map_Effect", "1")));
        assert!(!is_pick(&Pick::world("courier", "18380")));
        assert!(!is_pick(&Pick::hero("npc_dota_hero_axe", "map_effect", "18380")));
    }

    #[test]
    fn the_map_effect_with_checkered_fog_is_known() {
        let text = MAP_EFFECTS.replace("deferred_post_process_graphic.vmat\"", "Deferred_Post_Process_Aghanim_BP.vmat\"");
        let game = ItemsGame::parse(text.as_bytes()).unwrap();
        assert!(shows_checkered(&game, game.item("18380").unwrap()));
        assert!(!shows_checkered(&game, game.item("600").unwrap()), "a courier is no map effect");
        let game = ItemsGame::parse(MAP_EFFECTS.as_bytes()).unwrap();
        assert!(!shows_checkered(&game, game.item("18380").unwrap()));
    }

    #[test]
    fn its_material_goes_in_the_package_under_the_name_of_the_games_own() {
        let game = ItemsGame::parse(MAP_EFFECTS.as_bytes()).unwrap();
        let effect = game.item("18380").unwrap();
        let both = archive_with(&[GRAPHIC.to_string(), OWN_FILE.to_string()]);
        assert!(is_there(&game, &both, effect));
        let made = files(&game, &both, effect).unwrap();
        assert_eq!(made, [(OWN_FILE.to_string(), GRAPHIC.as_bytes().to_vec())]);

        for there in [GRAPHIC, OWN_FILE] {
            let archive = archive_with(&[there.to_string()]);
            assert!(!is_there(&game, &archive, effect), "{there} alone");
            assert!(matches!(files(&game, &archive, effect), Err(Error::NotFound(_))), "{there} alone");
        }
        let other = game.item("18381").unwrap();
        assert!(!is_there(&game, &both, other));
        assert!(matches!(files(&game, &both, other), Err(Error::NotFound(why)) if why == "Screen Effect is no map effect"));
    }

    fn fake_outlines_vmat(shader: &str, with_rerl: bool, texture_params: Value) -> Vec<u8> {
        use crate::kv3::tests::{object, text};
        let root = object(&[
            ("m_materialName", text("materials/dev/deferred_post_process_outlines.vmat")),
            ("m_shaderName", text(shader)),
            ("m_intParams", Value::Array(Vec::new())),
            ("m_floatParams", Value::Array(Vec::new())),
            ("m_vectorParams", Value::Array(Vec::new())),
            ("m_textureParams", texture_params),
        ]);
        let data = earlier::Document::made(4, 1, root).write().unwrap();
        let mut blocks = Vec::new();
        if with_rerl {
            blocks.push((*b"RERL", build_rerl_block(&[]).unwrap()));
        }
        blocks.push((*b"RED2", b"fake-red2-metadata".to_vec()));
        blocks.push((*b"DATA", data));
        blocks.push((*b"INSG", b"fake-insg-block".to_vec()));
        rebuild_vrf(&[12, 0, 1, 0], &blocks).unwrap()
    }

    #[test]
    fn outlines_material_gets_fog_modulation_texture_in_rerl_and_data() {
        let raw = fake_outlines_vmat(OUTLINES_SHADER, false, Value::Array(Vec::new()));
        let patched = patch_outlines_fog_texture(&raw).unwrap().expect("outlines material should be patched");

        assert_eq!(u32::from_le_bytes([patched[0], patched[1], patched[2], patched[3]]) as usize, patched.len());
        let blocks = resource::block_table(&patched, WHAT).unwrap();
        let tags: Vec<&[u8; 4]> = blocks.iter().map(|b| &b.name).collect();
        assert_eq!(tags, [b"RERL", b"RED2", b"DATA", b"INSG"]);
        for blk in &blocks {
            assert_eq!(blk.start % 16, 0, "block {:?} must be 16-byte aligned", std::str::from_utf8(&blk.name));
            assert!(blk.end().unwrap() <= patched.len());
        }
        assert_eq!(&patched[blocks[1].start..blocks[1].end().unwrap()], b"fake-red2-metadata");
        assert_eq!(&patched[blocks[3].start..blocks[3].end().unwrap()], b"fake-insg-block");

        let rerl = &patched[blocks[0].start..blocks[0].end().unwrap()];
        assert_eq!(rerl.len(), 81);
        let rid = u64::from_le_bytes(rerl[8..16].try_into().unwrap());
        assert_eq!(rid, resource::murmur64b(MIST_TEXTURE.as_bytes(), RESOURCE_ID_SEED));
        assert_eq!(resource::references(&patched).unwrap(), vec![MIST_TEXTURE.to_string()]);

        let data = &patched[blocks[2].start..blocks[2].end().unwrap()];
        let doc = earlier::read(data).unwrap();
        let expected_param = Value::Typed(
            kv3::SHORT_ARRAY,
            kv3::OBJECT,
            vec![Value::Object(vec![
                ("m_name".to_string(), Value::String(Some(FOG_MODULATION_PARAM.to_string()))),
                ("m_pValue".to_string(), Value::Marked(1, Box::new(Value::String(Some(MIST_TEXTURE.to_string()))))),
            ])],
        );
        assert_eq!(doc.root.get("m_textureParams"), Some(&expected_param));

        assert_eq!(patch_outlines_fog_texture(&patched).unwrap(), None);

        let with_empty_rerl = fake_outlines_vmat(OUTLINES_SHADER, true, Value::Array(Vec::new()));
        let patched2 = patch_outlines_fog_texture(&with_empty_rerl).unwrap().unwrap();
        assert_eq!(resource::references(&patched2).unwrap(), vec![MIST_TEXTURE.to_string()]);

        let other_shader = fake_outlines_vmat("deferred_post_process.vfx", false, Value::Array(Vec::new()));
        assert_eq!(patch_outlines_fog_texture(&other_shader).unwrap(), None);
        assert_eq!(patch_outlines_fog_texture(b"not a vrf").unwrap(), None);
    }

    #[test]
    fn files_patches_outlines_material_only_when_mist_texture_exists() {
        use crate::vpk::{self, PackFile};
        use std::path::PathBuf;

        let text = MAP_EFFECTS.replace("deferred_post_process_graphic.vmat\"", "deferred_post_process_outlines.vmat\"");
        let game = ItemsGame::parse(text.as_bytes()).unwrap();
        let effect = game.item("18380").unwrap();
        let outlines_path = "materials/dev/deferred_post_process_outlines.vmat_c";
        let mist_path = compiled(MIST_TEXTURE);
        let raw = fake_outlines_vmat(OUTLINES_SHADER, false, Value::Array(Vec::new()));

        let with_mist = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[
                PackFile { path: OWN_FILE, data: b"own" },
                PackFile { path: outlines_path, data: &raw },
                PackFile { path: &mist_path, data: b"mist" },
            ])
            .unwrap(),
        )
        .unwrap();
        let made = files(&game, &with_mist, effect).unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].0, OWN_FILE);
        assert_eq!(resource::references(&made[0].1).unwrap(), vec![MIST_TEXTURE.to_string()]);

        let without_mist = Archive::from_bytes(
            PathBuf::from("pak01_dir.vpk"),
            vpk::build(&[
                PackFile { path: OWN_FILE, data: b"own" },
                PackFile { path: outlines_path, data: &raw },
            ])
            .unwrap(),
        )
        .unwrap();
        let made_unpatched = files(&game, &without_mist, effect).unwrap();
        assert_eq!(made_unpatched[0].1, raw);
    }
}
