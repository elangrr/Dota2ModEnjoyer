use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::hash::{FxBuildHasher, FxHashMap, FxHashSet};
use crate::kv3::{self, Value, kind};
use crate::resource::{self, BlockInfo};

const WHAT_MODEL: &str = "a compiled model";
const WHAT_VPCF: &str = "a generated particle file";
const RESOURCE_ID_SEED: u32 = 0xEDAB_CDEF;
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
    let data_blk = blocks[data_idx];
    let data_end = data_blk.end().ok_or_else(|| Error::format(WHAT_MODEL, "the file is cut short"))?;
    let data_bytes = bytes
        .get(data_blk.start..data_end)
        .ok_or_else(|| Error::format(WHAT_MODEL, "the file is cut short"))?;

    let mut kv_block = kv3::decode_block(data_bytes)?;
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
                let group_name = group_name.trim();
                if group_name.is_empty() {
                    continue;
                }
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
            let end = blk.end().ok_or_else(|| Error::format(WHAT_MODEL, "the file is cut short"))?;
            let mdat = bytes
                .get(blk.start..end)
                .ok_or_else(|| Error::format(WHAT_MODEL, "the file is cut short"))?;
            if let Some(updated) = kv3::replace_strings(mdat, &mat_replacements)? {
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
    let cut_short = || Error::format(WHAT_MODEL, "the file is cut short");
    let table_end = blocks
        .iter()
        .try_fold(16usize, |acc, b| b.entry.checked_add(12).map(|e| acc.max(e)))
        .ok_or_else(cut_short)?;
    if table_end > file.len() {
        return Err(cut_short());
    }
    let mut rep_map: FxHashMap<usize, &[u8]> = FxHashMap::with_capacity_and_hasher(replacements.len(), FxBuildHasher);
    for (idx, payload) in replacements {
        rep_map.insert(*idx, payload.as_slice());
    }
    for (idx, b) in blocks.iter().enumerate() {
        if b.len > 0 || rep_map.contains_key(&idx) {
            let end = b.end().ok_or_else(cut_short)?;
            if end > file.len() || (b.len > 0 && b.start < table_end) {
                return Err(cut_short());
            }
        }
    }

    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&i| (blocks[i].start, i));

    let mut est_len = file.len().saturating_add(blocks.len() * 16);
    for (idx, payload) in replacements {
        est_len = est_len.saturating_sub(blocks[*idx].len).saturating_add(payload.len());
    }
    let mut out = Vec::with_capacity(est_len);
    out.extend_from_slice(&file[..table_end]);

    let mut written = vec![(0usize, 0usize); blocks.len()];
    for idx in order {
        let b = blocks[idx];
        let payload = if let Some(&new_payload) = rep_map.get(&idx) {
            new_payload
        } else if b.len == 0 && b.start < table_end {
            written[idx] = (b.entry + 4, 0);
            continue;
        } else {
            &file[b.start..b.start + b.len]
        };
        let align_to = if b.start.is_multiple_of(16) { 16 } else { 4 };
        let padded = out.len().div_ceil(align_to) * align_to;
        out.resize(padded, 0);
        let new_start = out.len();
        out.extend_from_slice(payload);
        written[idx] = (new_start, payload.len());
    }

    let too_big = |_| Error::format(WHAT_MODEL, "the file would be too big");
    for (idx, b) in blocks.iter().enumerate() {
        let (new_start, new_len) = written[idx];
        let rel = new_start
            .checked_sub(b.entry + 4)
            .ok_or_else(|| Error::format(WHAT_MODEL, "a block would start before its table entry"))?;
        let rel_u32 = u32::try_from(rel).map_err(too_big)?;
        let len_u32 = u32::try_from(new_len).map_err(too_big)?;
        out[b.entry + 4..b.entry + 8].copy_from_slice(&rel_u32.to_le_bytes());
        out[b.entry + 8..b.entry + 12].copy_from_slice(&len_u32.to_le_bytes());
    }
    let total = u32::try_from(out.len()).map_err(too_big)?;
    out[0..4].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

pub fn build_preload_vpcf(vmdl_paths: &[String]) -> Result<Vec<u8>> {
    let mut seen: FxHashSet<String> = FxHashSet::with_capacity_and_hasher(vmdl_paths.len(), FxBuildHasher);
    let mut models: Vec<String> = Vec::with_capacity(vmdl_paths.len());
    for raw in vmdl_paths {
        let norm = resource::normal(raw.trim());
        let clean = norm.strip_suffix("_c").unwrap_or(norm.as_str());
        if clean.is_empty() {
            continue;
        }
        let path = clean.to_string();
        if seen.insert(path.clone()) {
            models.push(path);
        }
    }

    build_particle(&models, &preload_definition(&models))
}

pub(super) fn build_particle(resources: &[String], definition: &Value) -> Result<Vec<u8>> {
    let rerl = build_rerl_block(resources)?;
    let data = kv3::encode_block_uncompressed(VPCF66_FORMAT_GUID, definition)?;
    let too_big = |_| Error::format(WHAT_VPCF, "the particle file would be too big");
    let rerl_start = 48usize;
    let data_start = (rerl_start + rerl.len()).div_ceil(16) * 16;
    let total = data_start.checked_add(data.len()).ok_or_else(|| Error::format(WHAT_VPCF, "the particle file would be too big"))?;
    let total_u32 = u32::try_from(total).map_err(too_big)?;

    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&total_u32.to_le_bytes());
    out.extend_from_slice(&12u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());

    out.extend_from_slice(b"RERL");
    out.extend_from_slice(&u32::try_from(rerl_start - 20).map_err(too_big)?.to_le_bytes());
    out.extend_from_slice(&u32::try_from(rerl.len()).map_err(too_big)?.to_le_bytes());

    out.extend_from_slice(b"DATA");
    out.extend_from_slice(&u32::try_from(data_start - 32).map_err(too_big)?.to_le_bytes());
    out.extend_from_slice(&u32::try_from(data.len()).map_err(too_big)?.to_le_bytes());

    out.resize(rerl_start, 0);
    out.extend_from_slice(&rerl);
    out.resize(data_start, 0);
    out.extend_from_slice(&data);
    Ok(out)
}

pub(super) fn build_rerl_block(paths: &[String]) -> Result<Vec<u8>> {
    let too_big = |_| Error::format(WHAT_VPCF, "the RERL table would be too big");
    if paths.is_empty() {
        return Ok(vec![0u8; 8]);
    }
    let entries_off = 16usize;
    let count = u32::try_from(paths.len()).map_err(too_big)?;
    let str_base = entries_off
        .checked_add(paths.len().checked_mul(16).ok_or_else(|| Error::format(WHAT_VPCF, "the RERL table would be too big"))?)
        .ok_or_else(|| Error::format(WHAT_VPCF, "the RERL table would be too big"))?;
    let mut rerl = Vec::with_capacity(str_base + paths.iter().map(|p| p.len() + 1).sum::<usize>());
    rerl.extend_from_slice(&(entries_off as u32).to_le_bytes());
    rerl.extend_from_slice(&count.to_le_bytes());
    rerl.resize(entries_off, 0);

    let mut strings = Vec::new();
    for (idx, path) in paths.iter().enumerate() {
        let rid = resource::murmur64b(path.as_bytes(), RESOURCE_ID_SEED);
        let entry_at = entries_off + 16 * idx;
        let soff = u32::try_from(str_base + strings.len() - (entry_at + 8)).map_err(too_big)?;
        rerl.extend_from_slice(&rid.to_le_bytes());
        rerl.extend_from_slice(&soff.to_le_bytes());
        rerl.extend_from_slice(&0u32.to_le_bytes());
        strings.extend_from_slice(path.as_bytes());
        strings.push(0);
    }
    rerl.extend_from_slice(&strings);
    Ok(rerl)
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
    let mut members = vec![
        ("_class".to_string(), text("CParticleSystemDefinition")),
        ("m_bShouldHitboxesFallbackToRenderBounds".to_string(), Value::Plain(kind::FALSE)),
        ("m_nMaxParticles".to_string(), Value::Plain(kind::INT_ZERO)),
        ("m_nBehaviorVersion".to_string(), Value::Int(kind::INT32, 12)),
        ("m_controlPointConfigurations".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, vec![preview])),
    ];
    if !models.is_empty() {
        let list_kind = if models.len() <= usize::from(u8::MAX) {
            kind::SHORT_ARRAY
        } else {
            kind::LONG_ARRAY
        };
        let model_entries: Vec<Value> = models
            .iter()
            .map(|path| Value::Object(vec![("m_model".to_string(), Value::Marked(1, Box::new(text(path))))]))
            .collect();
        let renderer = Value::Object(vec![
            ("_class".to_string(), text("C_OP_RenderModels")),
            ("m_bDisableOperator".to_string(), Value::Plain(kind::TRUE)),
            ("m_ModelList".to_string(), Value::Typed(list_kind, kind::OBJECT, model_entries)),
        ]);
        members.push(("m_Renderers".to_string(), Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, vec![renderer])));
    }
    Value::Object(members)
}
