use std::collections::HashMap;

use crate::error::Result;
use crate::kv3::{self, Value, kind};
use crate::resource::{self, BlockInfo};

const WHAT_MODEL: &str = "a compiled model";
const WHAT_VPCF: &str = "a generated particle file";
const VPCF66_FORMAT_GUID: [u8; 16] = [
    0xE4, 0x1B, 0x57, 0xDD, 0x6E, 0x58, 0x41, 0x4F,
    0x8B, 0x2D, 0x5B, 0xBC, 0x96, 0x9E, 0x1C, 0x53,
];

fn parse_mesh_group_choice(entry: &str) -> Option<(&str, u32)> {
    let at = entry.find("_@")?;
    let group = &entry[..at];
    let after = &entry[at + 2..];
    let digits = after.split("_#&").next()?;
    if group.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let choice = digits.parse::<u32>().ok()?;
    Some((group, choice))
}

pub fn patch_vmdl_data(
    bytes: &[u8],
    bodygroups: &[(String, u32)],
    target_skin: Option<u32>,
) -> Result<Option<Vec<u8>>> {
    let want_skin = target_skin.filter(|&skin| skin > 0);
    if bodygroups.is_empty() && want_skin.is_none() {
        return Ok(None);
    }

    let blocks = resource::block_table(bytes, WHAT_MODEL)?;
    let Some(data_idx) = blocks.iter().rposition(|b| &b.name == b"DATA") else {
        return Ok(None);
    };
    let mut kv_block = kv3::decode_block(blocks[data_idx].bytes(bytes, WHAT_MODEL)?)?;
    let mut data_changed = false;
    let mut mat_replacements: HashMap<String, String> = HashMap::new();

    if !bodygroups.is_empty() {
        let mesh_groups: Vec<Option<String>> = kv_block
            .value
            .get("m_meshGroups")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if !mesh_groups.is_empty()
            && let Some(orig_mask) = kv_block.value.get("m_nDefaultMeshGroupMask").and_then(Value::as_u64)
        {
            let mut mask = orig_mask;
            for (group_name, choice) in bodygroups {
                let mut group_bits = 0u64;
                let mut chosen_bit: Option<u64> = None;
                for (idx, entry) in mesh_groups.iter().enumerate() {
                    if idx >= 64 {
                        break;
                    }
                    let Some(name) = entry.as_deref() else { continue };
                    if let Some((g, c)) = parse_mesh_group_choice(name)
                        && g.eq_ignore_ascii_case(group_name)
                    {
                        let bit = 1u64 << idx;
                        group_bits |= bit;
                        if c == *choice {
                            chosen_bit = Some(bit);
                        }
                    }
                }
                if group_bits != 0 {
                    if let Some(bit) = chosen_bit {
                        mask = (mask & !group_bits) | bit;
                    }
                } else if let Some(idx) = mesh_groups
                    .iter()
                    .enumerate()
                    .take(64)
                    .find_map(|(idx, entry)| entry.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(group_name)).then_some(idx))
                {
                    if *choice != 0 {
                        mask |= 1u64 << idx;
                    } else {
                        mask &= !(1u64 << idx);
                    }
                }
            }
            if mask != orig_mask
                && let Some(slot) = kv_block.value.get_mut("m_nDefaultMeshGroupMask")
            {
                *slot = Value::Int(kind::UINT64, mask as i64);
                data_changed = true;
            }
        }
    }

    if let Some(skin) = want_skin
        && let Some(groups) = kv_block.value.get_mut("m_materialGroups").and_then(Value::as_array_mut)
    {
        let skin_idx = skin as usize;
        if skin_idx < groups.len() {
            let old_mats: Vec<String> = groups[0]
                .get("m_materials")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let new_mats_val = groups[skin_idx].get("m_materials").cloned();
            let new_mats: Vec<String> = new_mats_val
                .as_ref()
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();

            for (old, new) in old_mats.iter().zip(&new_mats) {
                if old.is_empty() || new.is_empty() {
                    continue;
                }
                let old_norm = resource::normal(old);
                if old_norm != resource::normal_cow(new).as_ref() {
                    mat_replacements.insert(old_norm, new.clone());
                }
            }

            if let Some(new_val) = new_mats_val
                && let Some(dst) = groups[0].get_mut("m_materials")
                && *dst != new_val
            {
                *dst = new_val;
                data_changed = true;
            }
        }
    }

    let mut replacements: Vec<(usize, Vec<u8>)> = Vec::new();
    if !mat_replacements.is_empty() {
        for (idx, blk) in blocks.iter().enumerate() {
            if &blk.name != b"MDAT" || blk.len == 0 {
                continue;
            }
            if let Some(updated) = kv3::replace_strings(blk.bytes(bytes, WHAT_MODEL)?, &mat_replacements)? {
                replacements.push((idx, updated));
            }
        }
    }
    if data_changed {
        replacements.push((data_idx, kv_block.encode_uncompressed()?));
    }
    if replacements.is_empty() {
        return Ok(None);
    }
    replace_blocks_by_index(bytes, &blocks, &replacements).map(Some)
}

pub(super) fn replace_blocks_by_index(file: &[u8], blocks: &[BlockInfo], replacements: &[(usize, Vec<u8>)]) -> Result<Vec<u8>> {
    resource::replace_blocks_by_index(file, blocks, replacements, WHAT_MODEL)
}

pub fn build_preload_vpcf(models: &[String]) -> Result<Vec<u8>> {
    build_particle(models, &preload_definition(models))
}

pub(super) fn build_particle(resources: &[String], definition: &Value) -> Result<Vec<u8>> {
    let rerl = build_rerl_block(resources)?;
    let data = kv3::encode_block_uncompressed(VPCF66_FORMAT_GUID, definition)?;
    resource::build_file(&[12, 0, 1, 0], &[(*b"RERL", rerl), (*b"DATA", data)], WHAT_VPCF)
}

pub(super) fn build_rerl_block(paths: &[String]) -> Result<Vec<u8>> {
    if paths.is_empty() {
        return Ok(vec![0u8; 8]);
    }
    resource::build_rerl_block(16, paths, WHAT_VPCF)
}

fn preload_definition(models: &[String]) -> Value {
    let text = |s: &str| Value::String(Some(s.to_string()));
    let driver = Value::Object(vec![
        ("m_iAttachType".to_string(), text("PATTACH_ABSORIGIN_FOLLOW")),
        ("m_entityName".to_string(), text("parent")),
    ]);
    let preview = Value::Object(vec![
        ("m_name".to_string(), text("preview")),
        ("m_drivers".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, vec![driver])),
    ]);
    let model_entries: Vec<Value> = models
        .iter()
        .map(|path| Value::Object(vec![("m_model".to_string(), Value::Marked(1, Box::new(text(path))))]))
        .collect();
    let renderer = Value::Object(vec![
        ("_class".to_string(), text("C_OP_RenderModels")),
        ("m_bDisableOperator".to_string(), Value::Plain(kind::TRUE)),
        ("m_ModelList".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, model_entries)),
    ]);
    Value::Object(vec![
        ("_class".to_string(), text("CParticleSystemDefinition")),
        ("m_bShouldHitboxesFallbackToRenderBounds".to_string(), Value::Plain(kind::FALSE)),
        ("m_nMaxParticles".to_string(), Value::Plain(kind::INT_ZERO)),
        ("m_nBehaviorVersion".to_string(), Value::Int(kind::INT32, 12)),
        ("m_controlPointConfigurations".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, vec![preview])),
        ("m_Renderers".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, vec![renderer])),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::tests::{build_multi_block_file, file_with_empty_blocks};

    #[test]
    fn blocks_are_replaced_beside_empty_ones_and_an_empty_one_past_the_end_is_refused() {
        let replace = |file: &[u8]| {
            let blocks = resource::block_table(file, WHAT_MODEL).unwrap();
            replace_blocks_by_index(file, &blocks, &[(1, b"a longer block".to_vec()), (2, b"new".to_vec())])
        };
        let replaced = replace(&file_with_empty_blocks(0)).unwrap();
        for (tag, data) in [(b"CTRL", b"".as_slice()), (b"ASEQ", b"a longer block"), (b"DATA", b"new"), (b"INSG", b"")] {
            assert_eq!(resource::block(&replaced, tag).unwrap(), Some(data));
        }
        for past in [1, 4096] {
            assert!(replace(&file_with_empty_blocks(past)).is_err());
        }
    }

    #[test]
    fn a_particle_is_its_list_of_files_and_its_values_each_on_16_bytes() {
        let definition = preload_definition(&[]);
        let data = kv3::encode_block_uncompressed(VPCF66_FORMAT_GUID, &definition).unwrap();
        assert_eq!(build_rerl_block(&[]).unwrap(), [0; 8]);
        for (names, len) in [(&[][..], 8), (&["models/a/b.vmdl"], 48), (&["models/a.vmdl"], 46), (&["a.vmdl", "models/b.vmdl"], 69)] {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            let rerl = build_rerl_block(&names).unwrap();
            assert_eq!(rerl.len(), len, "{names:?}");
            let expected = build_multi_block_file(&[(b"RERL", 16, &rerl), (b"DATA", 16, &data)]);
            assert_eq!(build_particle(&names, &definition).unwrap(), expected, "{names:?}");
        }
    }
}
