use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
use crate::kv3::{self, Value, kind};
use crate::vpk::{Archive, Entry, OpenFiles};

const CORE_ARCHIVE: [&str; 3] = ["..", "core", "pak01_dir.vpk"];
const INTERFACE_PICTURES: &str = "panorama/images/";

const WHAT: &str = "a compiled file of the game's";

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockInfo {
    pub name: [u8; 4],
    pub entry: usize,
    pub start: usize,
    pub len: usize,
}

impl BlockInfo {
    pub fn end(self) -> Option<usize> {
        self.start.checked_add(self.len)
    }

    pub fn bytes<'a>(self, file: &'a [u8], what: &str) -> Result<&'a [u8]> {
        self.end().and_then(|end| file.get(self.start..end)).ok_or_else(|| Error::format(what, "the file is cut short"))
    }
}

fn read_u32(file: &[u8], at: usize, what: &str) -> Result<usize> {
    crate::kv3::u32_at_what(file, at, what).map(|number| number as usize)
}

const MAX_BLOCKS: usize = 4096;

pub(crate) fn block_table(file: &[u8], what: &str) -> Result<Vec<BlockInfo>> {
    let cut_short = || Error::format(what, "the file is cut short");
    let blocks_at = 8usize.checked_add(read_u32(file, 8, what)?).ok_or_else(cut_short)?;
    let block_count = read_u32(file, 12, what)?;
    if block_count > MAX_BLOCKS {
        return Err(Error::format(what, "it has too many blocks"));
    }
    let table_bytes = block_count.checked_mul(12).ok_or_else(cut_short)?;
    let table_end = blocks_at.checked_add(table_bytes).ok_or_else(cut_short)?;
    if table_end > file.len() {
        return Err(cut_short());
    }
    let mut blocks = Vec::with_capacity(block_count);
    for index in 0..block_count {
        let entry = blocks_at + 12 * index;
        let name: [u8; 4] = file[entry..entry + 4].try_into().map_err(|_| cut_short())?;
        let rel = read_u32(file, entry + 4, what)?;
        let len = read_u32(file, entry + 8, what)?;
        let start = entry.checked_add(4).and_then(|a| a.checked_add(rel)).ok_or_else(cut_short)?;
        let _ = start.checked_add(len).ok_or_else(cut_short)?;
        blocks.push(BlockInfo { name, entry, start, len });
    }
    Ok(blocks)
}

pub(crate) fn find_block(file: &[u8], tag: &[u8; 4], what: &str) -> Result<Option<BlockInfo>> {
    Ok(block_table(file, what)?.into_iter().rfind(|b| &b.name == tag))
}

pub fn block<'a>(file: &'a [u8], tag: &[u8; 4]) -> Result<Option<&'a [u8]>> {
    find_block(file, tag, WHAT)?.map(|info| info.bytes(file, WHAT)).transpose()
}

pub fn replace_block(file: &[u8], tag: &[u8; 4], new_block: &[u8]) -> Result<Vec<u8>> {
    let blocks = block_table(file, WHAT)?;
    let target_idx = blocks
        .iter()
        .rposition(|b| &b.name == tag)
        .ok_or_else(|| Error::format(WHAT, format!("it has no block {}", String::from_utf8_lossy(tag))))?;
    replace_blocks_by_index(file, &blocks, &[(target_idx, new_block)], WHAT)
}

pub(crate) fn replace_blocks_by_index(
    file: &[u8],
    blocks: &[BlockInfo],
    replacements: &[(usize, impl AsRef<[u8]>)],
    what: &str,
) -> Result<Vec<u8>> {
    let cut_short = || Error::format(what, "the file is cut short");
    let table_end = blocks
        .iter()
        .try_fold(16usize, |acc, b| b.entry.checked_add(12).map(|e| acc.max(e)))
        .ok_or_else(cut_short)?;
    if table_end > file.len() {
        return Err(cut_short());
    }
    let mut rep_map: FxHashMap<usize, &[u8]> = FxHashMap::with_capacity_and_hasher(replacements.len(), FxBuildHasher);
    for (idx, payload) in replacements {
        rep_map.insert(*idx, payload.as_ref());
    }
    for b in blocks {
        let end = b.end().ok_or_else(cut_short)?;
        if end > file.len() || (b.len > 0 && b.start < table_end) {
            return Err(cut_short());
        }
    }

    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&i| (blocks[i].start, i));

    let mut est_len = file.len().saturating_add(blocks.len() * 16);
    for (idx, payload) in replacements {
        est_len = est_len.saturating_sub(blocks[*idx].len).saturating_add(payload.as_ref().len());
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

    let too_big = |_| Error::format(what, "the file would be too big");
    for (idx, b) in blocks.iter().enumerate() {
        let (new_start, new_len) = written[idx];
        let rel = new_start
            .checked_sub(b.entry + 4)
            .ok_or_else(|| Error::format(what, "a block would start before its table entry"))?;
        let rel_u32 = u32::try_from(rel).map_err(too_big)?;
        let len_u32 = u32::try_from(new_len).map_err(too_big)?;
        out[b.entry + 4..b.entry + 8].copy_from_slice(&rel_u32.to_le_bytes());
        out[b.entry + 8..b.entry + 12].copy_from_slice(&len_u32.to_le_bytes());
    }
    let total = u32::try_from(out.len()).map_err(too_big)?;
    out[0..4].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

pub(crate) fn build_file(version: &[u8], blocks: &[([u8; 4], Vec<u8>)], what: &str) -> Result<Vec<u8>> {
    let too_big = |_| Error::format(what, "the file would be too big");
    let count = u32::try_from(blocks.len()).map_err(too_big)?;
    let mut out = vec![0u8; 16 + 12 * blocks.len()];
    out[4..8].copy_from_slice(version);
    out[8..12].copy_from_slice(&8u32.to_le_bytes());
    out[12..16].copy_from_slice(&count.to_le_bytes());
    for (index, (tag, payload)) in blocks.iter().enumerate() {
        let aligned = out.len().div_ceil(16) * 16;
        out.resize(aligned, 0);
        let start = out.len();
        out.extend_from_slice(payload);
        let entry = 16 + index * 12;
        let rel = u32::try_from(start - (entry + 4)).map_err(too_big)?;
        let len = u32::try_from(payload.len()).map_err(too_big)?;
        out[entry..entry + 4].copy_from_slice(tag);
        out[entry + 4..entry + 8].copy_from_slice(&rel.to_le_bytes());
        out[entry + 8..entry + 12].copy_from_slice(&len.to_le_bytes());
    }
    let total = u32::try_from(out.len()).map_err(too_big)?;
    out[0..4].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

pub(crate) fn build_rerl_block(entries_at: usize, paths: &[impl AsRef<str>], what: &str) -> Result<Vec<u8>> {
    let too_big = |_| Error::format(what, "its list of files would be too big");
    let count = u32::try_from(paths.len()).map_err(too_big)?;
    let mut out = Vec::new();
    out.extend_from_slice(&(entries_at as u32).to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.resize(entries_at, 0);
    let mut path_at = entries_at + 16 * paths.len();
    for path in paths.iter().map(AsRef::as_ref) {
        let rel = u32::try_from(path_at - (out.len() + 8)).map_err(too_big)?;
        out.extend_from_slice(&murmur64b(path.as_bytes(), RESOURCE_ID_SEED).to_le_bytes());
        out.extend_from_slice(&rel.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        path_at += path.len() + 1;
    }
    for path in paths {
        out.extend_from_slice(path.as_ref().as_bytes());
        out.push(0);
    }
    Ok(out)
}

pub(crate) fn references_in_block(rerl_bytes: &[u8]) -> Result<Vec<String>> {
    let cut_short = || Error::format(WHAT, "the file is cut short");
    let entries = read_u32(rerl_bytes, 0, WHAT)?;
    let count = read_u32(rerl_bytes, 4, WHAT)?;
    let mut found = Vec::with_capacity(count.min(64));
    for index in 0..count.min(100_000) {
        let at = index
            .checked_mul(16)
            .and_then(|off| entries.checked_add(off))
            .and_then(|e| e.checked_add(8))
            .ok_or_else(cut_short)?;
        let path_at = at.checked_add(read_u32(rerl_bytes, at, WHAT)?).ok_or_else(cut_short)?;
        let rest = rerl_bytes.get(path_at..).ok_or_else(cut_short)?;
        let end = memchr::memchr(0, rest).ok_or_else(cut_short)?;
        found.push(String::from_utf8_lossy(&rest[..end]).into_owned());
    }
    Ok(found)
}

pub fn references(file: &[u8]) -> Result<Vec<String>> {
    let Some(rerl) = find_block(file, b"RERL", WHAT)? else { return Ok(Vec::new()) };
    let rest = file.get(rerl.start..).ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
    references_in_block(rest)
}

const RESOURCE_ID_SEED: u32 = 0xEDAB_CDEF;

pub fn murmur64b(data: &[u8], seed: u32) -> u64 {
    const M: u32 = 0x5BD1_E995;
    const R: u32 = 24;
    let mixed = |at: usize| {
        let k = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]).wrapping_mul(M);
        (k ^ (k >> R)).wrapping_mul(M)
    };
    let mut len = data.len();
    let mut h1 = seed ^ (len as u32);
    let mut h2: u32 = 0;
    let mut i = 0;
    while len >= 8 {
        h1 = h1.wrapping_mul(M) ^ mixed(i);
        h2 = h2.wrapping_mul(M) ^ mixed(i + 4);
        i += 8;
        len -= 8;
    }
    if len >= 4 {
        h1 = h1.wrapping_mul(M) ^ mixed(i);
        i += 4;
        len -= 4;
    }
    if len == 3 {
        h2 ^= u32::from(data[i + 2]) << 16;
    }
    if len >= 2 {
        h2 ^= u32::from(data[i + 1]) << 8;
    }
    if len >= 1 {
        h2 ^= u32::from(data[i]);
        h2 = h2.wrapping_mul(M);
    }
    h1 = (h1 ^ (h2 >> 18)).wrapping_mul(M);
    h2 = (h2 ^ (h1 >> 22)).wrapping_mul(M);
    h1 = (h1 ^ (h2 >> 17)).wrapping_mul(M);
    h2 = (h2 ^ (h1 >> 19)).wrapping_mul(M);
    (u64::from(h1) << 32) | u64::from(h2)
}

pub fn redirect_references(file: &[u8], map: &HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if map.is_empty() {
        return Ok(None);
    }
    let cut_short = || Error::format(WHAT, "the file is cut short");
    let Some(rerl) = find_block(file, b"RERL", WHAT)? else { return Ok(None) };
    let list = rerl.start;
    let entries = list.checked_add(read_u32(file, list, WHAT)?).ok_or_else(cut_short)?;
    let count = read_u32(file, list.checked_add(4).ok_or_else(cut_short)?, WHAT)?;
    let mut hits: Vec<(usize, usize, usize, &str)> = Vec::new();
    for index in 0..count.min(100_000) {
        let entry_start = index.checked_mul(16).and_then(|off| entries.checked_add(off)).ok_or_else(cut_short)?;
        let at = entry_start.checked_add(8).ok_or_else(cut_short)?;
        let path_at = at.checked_add(read_u32(file, at, WHAT)?).ok_or_else(cut_short)?;
        let rest = file.get(path_at..).ok_or_else(cut_short)?;
        let len = memchr::memchr(0, rest).ok_or_else(cut_short)?;
        let raw = std::str::from_utf8(&rest[..len]).unwrap_or("");
        if let Some(alias) = map.get(normal_cow(raw).as_ref()) {
            if alias.len() != len {
                return Err(Error::format(WHAT, format!("replacement path {alias} does not match length of {raw}")));
            }
            hits.push((entry_start, path_at, path_at + len, alias.as_str()));
        }
    }
    if hits.is_empty() {
        return Ok(None);
    }
    let mut out = file.to_vec();
    for (entry_start, start, end, alias) in hits {
        let rid = murmur64b(alias.as_bytes(), RESOURCE_ID_SEED);
        out[entry_start..entry_start + 8].copy_from_slice(&rid.to_le_bytes());
        out[start..end].copy_from_slice(alias.as_bytes());
    }
    let compiled = crate::kv3::Compiled::parse(&out)?;
    if let Some(new_data) = crate::kv3::replace_strings_same_len(compiled.data(), map)? {
        return compiled.with_data(&new_data).map(Some);
    }
    Ok(Some(out))
}

const CHECKED: [&str; 4] = [".vpcf", ".vtex", ".vmat", ".vmdl"];
const NAMING: [&str; 3] = [".vpcf", ".vmat", ".vmdl"];

pub(crate) const RERL_PREFIX_BYTES: usize = 4 * 1024;

const MAX_KV3_DATA_BYTES: usize = 16 * 1024 * 1024;

const STAND_IN_INDEX_THRESHOLD: usize = 8;

const EXPLICIT_STAND_INS: &[(&str, &str)] = &[
    (
        "models/heroes_staging/mars/smoke_trans_psd_72d2210d.vtex_c",
        "materials/models/heroes/mars/mars_volume_smoke_normal_psd_9a922304.vtex_c",
    ),
    (
        "models/heroes_staging/mars/mars03_fresnelwarprim_psd_ae741fce.vtex_c",
        "materials/models/heroes/mars/mars_fresnelwarprim_psd_aad1d229.vtex_c",
    ),
];

fn explicit_stand_in(archive: &Archive, compiled: &str) -> Option<(Entry, String)> {
    for &(named, target) in EXPLICIT_STAND_INS {
        if compiled.eq_ignore_ascii_case(named) {
            return archive.find(target).copied().map(|entry| (entry, target.to_string()));
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CheckKey {
    path: String,
    skin: Option<u32>,
}

impl CheckKey {
    fn new(path: String, skin: Option<u32>) -> Self {
        let skin = skin.filter(|_| path.ends_with(".vmdl"));
        CheckKey { path, skin }
    }
}

fn unmarked(value: &Value) -> &Value {
    match value {
        Value::Marked(_, inner) => inner,
        value => value,
    }
}

fn member<'v>(value: &'v Value, key: &str) -> Option<&'v Value> {
    unmarked(value).get(key).map(unmarked)
}

fn skin_number(value: &Value) -> Option<u32> {
    match value {
        Value::Plain(kind::DOUBLE_ZERO) => Some(0),
        Value::Plain(kind::DOUBLE_ONE) => Some(1),
        Value::Double(number) if number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(number) => Some(*number as u32),
        Value::Object(_) if member(value, "m_nType")?.as_str() == Some("PF_TYPE_LITERAL") => {
            skin_number(member(value, "m_nLiteralValue")?)
        }
        value => value.as_u64().and_then(|number| u32::try_from(number).ok()),
    }
}

fn vmdl_material_groups(data: &[u8]) -> Option<Vec<Vec<String>>> {
    let root = kv3::decode_block(data).ok()?.value;
    let groups = member(&root, "m_materialGroups")?.as_array().filter(|groups| !groups.is_empty())?;
    let materials = |group: &Value| {
        let named = member(group, "m_materials").and_then(Value::as_array).unwrap_or_default();
        named.iter().filter_map(|material| unmarked(material).as_str()).map(normal).collect()
    };
    Some(groups.iter().map(materials).collect())
}

fn vpcf_model_skins(data: &[u8]) -> Option<Vec<(String, Option<u32>)>> {
    let root = kv3::decode_block(data).ok()?.value;
    let mut out = Vec::new();
    for renderer in member(&root, "m_Renderers")?.as_array()? {
        if member(renderer, "_class").and_then(Value::as_str) != Some("C_OP_RenderModels") {
            continue;
        }
        let skin = member(renderer, "m_nSkin").and_then(skin_number);
        let models = member(renderer, "m_ModelList").and_then(Value::as_array).unwrap_or_default();
        out.extend(models.iter().filter_map(|item| member(item, "m_model")?.as_str()).map(|model| (normal(model), skin)));
    }
    Some(out)
}

fn read_block_bytes<'p>(
    archive: &Archive,
    entry: &Entry,
    open: &OpenFiles,
    prefix: &'p [u8],
    full_size: usize,
    block: BlockInfo,
) -> Result<Option<Cow<'p, [u8]>>> {
    let Some(end) = block.end() else { return Ok(None) };
    if end <= prefix.len() {
        return Ok(Some(Cow::Borrowed(&prefix[block.start..end])));
    }
    if end <= full_size && block.len <= MAX_KV3_DATA_BYTES {
        return archive.read_entry_range_keeping_open(entry, open, block.start..end).map(|data| Some(Cow::Owned(data)));
    }
    Ok(None)
}

fn read_entry_deps(
    archive: &Archive,
    entry: &Entry,
    open: &OpenFiles,
    path: &str,
    skin: Option<u32>,
) -> Result<Vec<CheckKey>> {
    let mut prefix = archive.read_entry_prefix_keeping_open(entry, open, RERL_PREFIX_BYTES)?;
    let full_size = entry.size();
    let mut blocks = block_table(&prefix, WHAT);
    if blocks.is_err() && prefix.len() != full_size {
        prefix = archive.read_entry_range_keeping_open(entry, open, 0..full_size)?;
        blocks = block_table(&prefix, WHAT);
    }
    let Ok(blocks) = blocks else { return Ok(Vec::new()) };
    let parts = match blocks.iter().rfind(|b| &b.name == b"RERL") {
        None => Vec::new(),
        Some(rerl) => {
            let from_block = rerl.end().and_then(|rerl_end| {
                if rerl_end <= prefix.len() {
                    references_in_block(&prefix[rerl.start..rerl_end]).ok()
                } else if rerl_end <= full_size {
                    let rerl_bytes = archive.read_entry_range_keeping_open(entry, open, rerl.start..rerl_end).ok()?;
                    references_in_block(&rerl_bytes).ok()
                } else {
                    None
                }
            });
            match from_block {
                Some(refs) => refs,
                None if prefix.len() == full_size => references(&prefix).unwrap_or_default(),
                None => references(&archive.read_entry_range_keeping_open(entry, open, 0..full_size)?).unwrap_or_default(),
            }
        }
    };
    let need_data = (path.ends_with(".vmdl") && skin.is_some())
        || (path.ends_with(".vpcf")
            && parts.iter().any(|r| r.len() >= 5 && r.as_bytes()[r.len() - 5..].eq_ignore_ascii_case(b".vmdl")));
    let data_bytes = match blocks.iter().rfind(|b| need_data && &b.name == b"DATA") {
        Some(&block) => read_block_bytes(archive, entry, open, &prefix, full_size, block)?,
        None => None,
    };

    Ok(resolve_deps(path, skin, parts, data_bytes.as_deref()))
}

fn checked_part<'n>(path: &str, named: &'n str) -> Option<Cow<'n, str>> {
    if named.eq_ignore_ascii_case(path) {
        return None;
    }
    Some(normal_cow(named)).filter(|dep| CHECKED.iter().any(|ending| dep.ends_with(ending)))
}

fn resolve_deps(path: &str, skin: Option<u32>, parts: Vec<String>, data: Option<&[u8]>) -> Vec<CheckKey> {
    if path.ends_with(".vmdl")
        && let Some(skin_idx) = skin
        && let Some(data) = data
        && let Some(groups) = vmdl_material_groups(data)
        && let Some(selected) = groups.get(skin_idx as usize)
        && !selected.is_empty()
    {
        let mut all_group_mats: FxHashSet<&str> = FxHashSet::default();
        for group in &groups {
            for mat in group {
                all_group_mats.insert(mat.as_str());
            }
        }
        let selected_mats: FxHashSet<&str> = selected.iter().map(String::as_str).collect();
        let mut deps = Vec::with_capacity(parts.len());
        let mut seen: FxHashSet<String> = FxHashSet::default();
        for dep in parts.iter().filter_map(|named| checked_part(path, named)) {
            if all_group_mats.contains(dep.as_ref()) && !selected_mats.contains(dep.as_ref()) {
                continue;
            }
            let owned = dep.into_owned();
            if seen.insert(owned.clone()) {
                deps.push(CheckKey::new(owned, None));
            }
        }
        for mat in selected {
            if !mat.eq_ignore_ascii_case(path)
                && CHECKED.iter().any(|ending| mat.ends_with(ending))
                && seen.insert(mat.clone())
            {
                deps.push(CheckKey::new(mat.clone(), None));
            }
        }
        return deps;
    }

    let model_skins: Option<Vec<(String, Option<u32>)>> = if path.ends_with(".vpcf") {
        data.and_then(vpcf_model_skins).filter(|list| !list.is_empty())
    } else {
        None
    };

    let mut deps = Vec::with_capacity(parts.len());
    for dep in parts.iter().filter_map(|named| checked_part(path, named)) {
        let owned = dep.into_owned();
        if owned.ends_with(".vmdl")
            && let Some(render_models) = &model_skins
        {
            let mut matched = false;
            let mut any_unskinned = false;
            let mut skins: Vec<u32> = Vec::new();
            for (model, model_skin) in render_models {
                if model == &owned {
                    matched = true;
                    match model_skin {
                        Some(s) => {
                            if !skins.contains(s) {
                                skins.push(*s);
                            }
                        }
                        None => any_unskinned = true,
                    }
                }
            }
            if matched && !any_unskinned && !skins.is_empty() {
                for s in skins {
                    deps.push(CheckKey::new(owned.clone(), Some(s)));
                }
                continue;
            }
        }
        deps.push(CheckKey::new(owned, None));
    }
    deps
}

#[inline]
fn name_ext_hash(name: &[u8], ext: &[u8]) -> u64 {
    let h = hash::fnv1a_lower(name);
    hash::fnv1a_lower_feed(hash::fnv1a_lower_byte(h, b'.'), ext)
}

fn build_stand_in_index(archive: &Archive) -> Vec<(u64, u32)> {
    let entries = archive.entries();
    let mut index = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        let (_, n, e) = archive.entry_parts(entry);
        index.push((name_ext_hash(n, e), idx as u32));
    }
    index.sort_unstable();
    index
}

fn one_folder_apart(dir: &[u8], wanted: &[&[u8]]) -> bool {
    if dir.is_empty() {
        return false;
    }
    let mut count = 0usize;
    let mut diffs = 0usize;
    for part in dir.split(|&b| b == b'/' || b == b'\\') {
        let Some(&want) = wanted.get(count) else { return false };
        if !part.eq_ignore_ascii_case(want) {
            diffs += 1;
            if diffs > 1 {
                return false;
            }
        }
        count += 1;
    }
    count == wanted.len() && diffs == 1
}

fn stand_in_among<'e>(archive: &Archive, entries: impl IntoIterator<Item = &'e Entry>, compiled: &str) -> Option<(Entry, String)> {
    let (folders, file) = compiled.rsplit_once('/')?;
    let (name, ext) = file.rsplit_once('.')?;
    let wanted: Vec<&[u8]> = folders.split('/').map(str::as_bytes).collect();
    let mut found: Option<Entry> = None;
    for entry in entries {
        let (dir, n, e) = archive.entry_parts(entry);
        if n.eq_ignore_ascii_case(name.as_bytes()) && e.eq_ignore_ascii_case(ext.as_bytes()) && one_folder_apart(dir, &wanted) {
            if found.is_some() {
                return None;
            }
            found = Some(*entry);
        }
    }
    found.map(|entry| (entry, archive.path_of(&entry)))
}

fn stand_in_indexed(archive: &Archive, index: &[(u64, u32)], compiled: &str) -> Option<(Entry, String)> {
    let (name, ext) = compiled.rsplit_once('/')?.1.rsplit_once('.')?;
    let key = name_ext_hash(name.as_bytes(), ext.as_bytes());
    let start = index.partition_point(|&(h, _)| h < key);
    let same = index[start..].iter().take_while(|&&(h, _)| h == key);
    stand_in_among(archive, same.map(|&(_, idx)| &archive.entries()[idx as usize]), compiled)
}

fn find_entry_in<'a>(archive: &'a Archive, core: Option<&'a Archive>, compiled: &str) -> Option<(&'a Archive, Entry)> {
    if let Some(&entry) = archive.find(compiled) {
        return Some((archive, entry));
    }
    if let Some(core) = core
        && let Some(&entry) = core.find(compiled)
    {
        return Some((core, entry));
    }
    with_prefix(INTERFACE_PICTURES, compiled, |ui_path| {
        if let Some(&entry) = archive.find(ui_path) {
            return Some((archive, entry));
        }
        core.and_then(|c| c.find(ui_path).copied().map(|entry| (c, entry)))
    })
}

#[inline]
pub(crate) fn with_compiled<R>(path: &str, f: impl FnOnce(&str) -> R) -> R {
    with_prefix(path, "_c", f)
}

#[inline]
fn with_prefix<R>(prefix: &str, suffix: &str, f: impl FnOnce(&str) -> R) -> R {
    const STACK_LEN: usize = 384;
    let total = prefix.len() + suffix.len();
    if total <= STACK_LEN {
        let mut buf = [0u8; STACK_LEN];
        buf[..prefix.len()].copy_from_slice(prefix.as_bytes());
        buf[prefix.len()..total].copy_from_slice(suffix.as_bytes());
        let text = std::str::from_utf8(&buf[..total]).expect("two valid UTF-8 slices");
        f(text)
    } else {
        let owned = format!("{prefix}{suffix}");
        f(&owned)
    }
}

pub struct Wholeness<'a> {
    archive: &'a Archive,
    core: Option<Archive>,
    known: RefCell<FxHashMap<CheckKey, bool>>,
    waiting: RefCell<Vec<CheckKey>>,
    waiting_at: RefCell<FxHashMap<CheckKey, usize>>,
    gone: RefCell<BTreeSet<String>>,
    unread: RefCell<Option<Error>>,
    stand_ins: RefCell<BTreeMap<String, String>>,
    stand_in_misses: Cell<usize>,
    by_name: RefCell<Option<Vec<(u64, u32)>>>,
    open: OpenFiles,
}

enum Discovered {
    Missing,
    Unread(Error),
    Leaf,
    Interior(Vec<CheckKey>),
}

impl<'a> Wholeness<'a> {
    pub fn new(archive: &'a Archive) -> Wholeness<'a> {
        let core = archive.dir_path().parent().map(|folder| CORE_ARCHIVE.iter().fold(folder.to_path_buf(), |path, part| path.join(part)));
        let (core, unread) = match core.filter(|path| path.is_file()).map(|path| Archive::open(&path)).transpose() {
            Ok(core) => (core, None),
            Err(error) => (None, Some(error)),
        };
        Wholeness {
            archive,
            core,
            known: RefCell::new(FxHashMap::default()),
            waiting: RefCell::new(Vec::new()),
            waiting_at: RefCell::new(FxHashMap::default()),
            gone: RefCell::new(BTreeSet::new()),
            unread: RefCell::new(unread),
            stand_ins: RefCell::new(BTreeMap::new()),
            stand_in_misses: Cell::new(0),
            by_name: RefCell::new(None),
            open: OpenFiles::default(),
        }
    }

    fn stand_in(&self, compiled: &str) -> Option<(Entry, String)> {
        if let Some(found) = explicit_stand_in(self.archive, compiled) {
            return Some(found);
        }
        let misses = self.stand_in_misses.get() + 1;
        self.stand_in_misses.set(misses);
        if misses <= STAND_IN_INDEX_THRESHOLD && self.by_name.borrow().is_none() {
            return stand_in_among(self.archive, self.archive.entries(), compiled);
        }
        let mut by_name = self.by_name.borrow_mut();
        let index = by_name.get_or_insert_with(|| build_stand_in_index(self.archive));
        stand_in_indexed(self.archive, index, compiled)
    }

    pub fn stand_ins(&self) -> Vec<(String, String)> {
        self.stand_ins.borrow().iter().map(|(named, there)| (named.clone(), there.clone())).collect()
    }

    pub fn gone(&self) -> Vec<String> {
        self.gone.borrow().iter().cloned().collect()
    }

    pub(crate) fn take_unread(&self) -> Option<Error> {
        self.unread.borrow_mut().take()
    }

    pub fn is_whole(&self, path: &str) -> bool {
        self.check_with_skin(path, None)
    }

    pub fn check_with_skin(&self, path: &str, skin: Option<u32>) -> bool {
        self.look(normal_cow(path).as_ref(), skin).0
    }

    pub fn check_batch<S: AsRef<str>>(&self, paths: &[S]) -> Vec<bool> {
        let requests: Vec<(&str, Option<u32>)> = paths.iter().map(|p| (p.as_ref(), None)).collect();
        self.check_batch_with_skins(&requests)
    }

    pub fn check_batch_with_skins<S: AsRef<str>>(&self, requests: &[(S, Option<u32>)]) -> Vec<bool> {
        let mut normalized: Vec<Option<CheckKey>> = Vec::with_capacity(requests.len());
        let mut unique_roots: Vec<CheckKey> = Vec::new();
        {
            let known = self.known.borrow();
            let mut seen = FxHashSet::with_capacity_and_hasher(requests.len().min(4096), FxBuildHasher);
            for (path, skin) in requests {
                let norm = normal_cow(path.as_ref());
                if !CHECKED.iter().any(|ending| norm.ends_with(ending)) {
                    normalized.push(None);
                    continue;
                }
                let key = CheckKey::new(norm.into_owned(), *skin);
                if !known.contains_key(&key) && seen.insert(key.clone()) {
                    unique_roots.push(key.clone());
                }
                normalized.push(Some(key));
            }
        }

        if unique_roots.len() <= 16 {
            for root in &unique_roots {
                self.look(&root.path, root.skin);
            }
        } else {
            self.discover_and_resolve_parallel(unique_roots);
        }

        let known = self.known.borrow();
        normalized
            .into_iter()
            .map(|opt| opt.is_none_or(|k| known.get(&k).copied().unwrap_or(false)))
            .collect()
    }

    fn discover_and_resolve_parallel(&self, roots: Vec<CheckKey>) {
        struct QueueState {
            pending: Vec<CheckKey>,
            seen: FxHashSet<CheckKey>,
            active: usize,
        }
        struct Shared<'s> {
            queue: Mutex<QueueState>,
            wake: Condvar,
            stand_in_index: OnceLock<Vec<(u64, u32)>>,
            stand_in_misses: AtomicUsize,
            known_before: &'s FxHashMap<CheckKey, bool>,
        }

        let known_before = self.known.borrow();
        let existing_index = self.by_name.borrow_mut().take();
        let stand_in_index = OnceLock::new();
        if let Some(index) = existing_index {
            let _ = stand_in_index.set(index);
        }

        let mut initial_seen = FxHashSet::with_capacity_and_hasher(roots.len() * 2, FxBuildHasher);
        for root in &roots {
            initial_seen.insert(root.clone());
        }

        let shared = Shared {
            queue: Mutex::new(QueueState { pending: roots.clone(), seen: initial_seen, active: 0 }),
            wake: Condvar::new(),
            stand_in_index,
            stand_in_misses: AtomicUsize::new(self.stand_in_misses.get()),
            known_before: &known_before,
        };

        let workers = std::thread::available_parallelism().map_or(6, |n| n.get()).clamp(2, 8);

        struct WorkerBatch {
            nodes: Vec<(CheckKey, Discovered)>,
            stand_ins: Vec<(String, String)>,
        }

        struct ActiveGuard<'a, 's> {
            shared: &'a Shared<'s>,
            armed: bool,
        }
        impl Drop for ActiveGuard<'_, '_> {
            fn drop(&mut self) {
                if self.armed {
                    let mut state = self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
                    state.active = state.active.saturating_sub(1);
                    self.shared.wake.notify_all();
                }
            }
        }

        let main_archive = self.archive;
        let core_archive = self.core.as_ref();

        let worker_results: Vec<WorkerBatch> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                let shared_ref = &shared;
                handles.push(scope.spawn(move || {
                    let open = OpenFiles::default();
                    let mut local_nodes: Vec<(CheckKey, Discovered)> = Vec::new();
                    let mut local_stand_ins: Vec<(String, String)> = Vec::new();
                    let mut batch: Vec<CheckKey> = Vec::with_capacity(32);
                    let mut new_deps: Vec<CheckKey> = Vec::new();

                    loop {
                        batch.clear();
                        let mut active_guard = {
                            let mut state = shared_ref.queue.lock().unwrap_or_else(PoisonError::into_inner);
                            loop {
                                if !state.pending.is_empty() {
                                    let take = state.pending.len().min(32);
                                    let split = state.pending.len() - take;
                                    batch.extend(state.pending.drain(split..));
                                    state.active += 1;
                                    break ActiveGuard { shared: shared_ref, armed: true };
                                }
                                if state.active == 0 {
                                    shared_ref.wake.notify_all();
                                    return WorkerBatch { nodes: local_nodes, stand_ins: local_stand_ins };
                                }
                                state = shared_ref.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
                            }
                        };

                        new_deps.clear();
                        for key in batch.drain(..) {
                            let found = with_compiled(&key.path, |compiled| {
                                find_entry_in(main_archive, core_archive, compiled).or_else(|| {
                                    let found = explicit_stand_in(main_archive, compiled).or_else(|| {
                                        let misses = shared_ref.stand_in_misses.fetch_add(1, Ordering::Relaxed) + 1;
                                        if misses <= STAND_IN_INDEX_THRESHOLD && shared_ref.stand_in_index.get().is_none() {
                                            stand_in_among(main_archive, main_archive.entries(), compiled)
                                        } else {
                                            let idx = shared_ref.stand_in_index.get_or_init(|| build_stand_in_index(main_archive));
                                            stand_in_indexed(main_archive, idx, compiled)
                                        }
                                    });
                                    let (entry, there) = found?;
                                    local_stand_ins.push((compiled.to_string(), there));
                                    Some((main_archive, entry))
                                })
                            });

                            let node = match found {
                                None => Discovered::Missing,
                                Some(_) if !NAMING.iter().any(|ending| key.path.ends_with(ending)) => Discovered::Leaf,
                                Some((archive, entry)) => match read_entry_deps(archive, &entry, &open, &key.path, key.skin) {
                                    Ok(deps) => {
                                        new_deps.extend(deps.iter().cloned());
                                        Discovered::Interior(deps)
                                    }
                                    Err(error) => Discovered::Unread(error),
                                },
                            };
                            local_nodes.push((key, node));
                        }

                        {
                            let mut state = shared_ref.queue.lock().unwrap_or_else(PoisonError::into_inner);
                            for dep in new_deps.drain(..) {
                                if !shared_ref.known_before.contains_key(&dep) && state.seen.insert(dep.clone()) {
                                    state.pending.push(dep);
                                }
                            }
                            state.active = state.active.saturating_sub(1);
                            active_guard.armed = false;
                            if !state.pending.is_empty() || state.active == 0 {
                                shared_ref.wake.notify_all();
                            }
                        }
                    }
                }));
            }
            let stopped = |_| self.note_unread(Error::format("the game's compiled files", "looking through them stopped unexpectedly"));
            handles.into_iter().filter_map(|h| h.join().map_err(stopped).ok()).collect()
        });

        let total_misses = shared.stand_in_misses.load(Ordering::Relaxed);
        let built_index = shared.stand_in_index.into_inner();
        drop(known_before);

        self.stand_in_misses.set(total_misses);
        if let Some(index) = built_index {
            *self.by_name.borrow_mut() = Some(index);
        }

        let mut graph: FxHashMap<CheckKey, Vec<CheckKey>> = FxHashMap::default();
        {
            let mut known = self.known.borrow_mut();
            let mut gone = self.gone.borrow_mut();
            let mut stand_ins = self.stand_ins.borrow_mut();
            for batch in worker_results {
                for (compiled, there) in batch.stand_ins {
                    stand_ins.insert(compiled, there);
                }
                for (key, state) in batch.nodes {
                    match state {
                        Discovered::Missing => {
                            gone.insert(key.path.clone());
                            known.insert(key, false);
                        }
                        Discovered::Unread(error) => {
                            self.note_unread(error);
                            known.insert(key, true);
                        }
                        Discovered::Leaf => {
                            known.insert(key, true);
                        }
                        Discovered::Interior(deps) => {
                            graph.insert(key, deps);
                        }
                    }
                }
            }
        }

        for root in &roots {
            self.resolve_in_graph(root, &graph);
        }
    }

    fn note_unread(&self, error: Error) {
        self.unread.borrow_mut().get_or_insert(error);
    }

    fn resolve_in_graph(&self, key: &CheckKey, graph: &FxHashMap<CheckKey, Vec<CheckKey>>) -> (bool, Option<usize>) {
        if let Some(&known) = self.known.borrow().get(key) {
            return (known, None);
        }
        if let Some(&place) = self.waiting_at.borrow().get(key) {
            return (true, Some(place));
        }
        let place = self.waiting.borrow().len();
        self.waiting.borrow_mut().push(key.clone());
        self.waiting_at.borrow_mut().insert(key.clone(), place);

        let (whole, leans_on) = match graph.get(key) {
            Some(deps) => deps.iter().fold((true, None), |(whole, first), dep| {
                let (part, on) = self.resolve_in_graph(dep, graph);
                (whole && part, first.into_iter().chain(on).min())
            }),
            None => (true, None),
        };

        if leans_on.is_some_and(|on| on < place) {
            return (whole, leans_on);
        }
        let settled = self.waiting.borrow_mut().split_off(place);
        let (mut waiting_at, mut known) = (self.waiting_at.borrow_mut(), self.known.borrow_mut());
        for file in settled {
            waiting_at.remove(&file);
            known.insert(file, whole);
        }
        (whole, None)
    }

    fn look(&self, path: &str, skin: Option<u32>) -> (bool, Option<usize>) {
        if !CHECKED.iter().any(|ending| path.ends_with(ending)) {
            return (true, None);
        }
        let key = CheckKey::new(path.to_string(), skin);
        if let Some(&known) = self.known.borrow().get(&key) {
            return (known, None);
        }
        if let Some(&place) = self.waiting_at.borrow().get(&key) {
            return (true, Some(place));
        }
        let place = self.waiting.borrow().len();
        self.waiting.borrow_mut().push(key.clone());
        self.waiting_at.borrow_mut().insert(key.clone(), place);
        let found = with_compiled(&key.path, |compiled| {
            find_entry_in(self.archive, self.core.as_ref(), compiled).or_else(|| {
                let (entry, there) = self.stand_in(compiled)?;
                self.stand_ins.borrow_mut().insert(compiled.to_string(), there);
                Some((self.archive, entry))
            })
        });
        let (whole, leans_on) = match found {
            None => {
                self.gone.borrow_mut().insert(key.path.clone());
                (false, None)
            }
            Some(_) if !NAMING.iter().any(|ending| key.path.ends_with(ending)) => (true, None),
            Some((archive, entry)) => match read_entry_deps(archive, &entry, &self.open, &key.path, key.skin) {
                Ok(deps) => deps
                    .into_iter()
                    .map(|dep| self.look(&dep.path, dep.skin))
                    .fold((true, None), |(whole, first), (part, on)| (whole && part, first.into_iter().chain(on).min())),
                Err(error) => {
                    self.note_unread(error);
                    (true, None)
                }
            },
        };
        if leans_on.is_some_and(|on| on < place) {
            return (whole, leans_on);
        }
        let settled = self.waiting.borrow_mut().split_off(place);
        let (mut waiting_at, mut known) = (self.waiting_at.borrow_mut(), self.known.borrow_mut());
        for file in settled {
            waiting_at.remove(&file);
            known.insert(file, whole);
        }
        (whole, None)
    }
}

pub(crate) fn normal_cow(path: &str) -> Cow<'_, str> {
    let s = path.trim();
    let mut prev_slash = false;
    let mut clean = true;
    for &b in s.as_bytes() {
        if b == b'\\' || b.is_ascii_uppercase() || (b == b'/' && prev_slash) {
            clean = false;
            break;
        }
        prev_slash = b == b'/';
    }
    if clean {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut last_slash = false;
    for ch in s.chars() {
        let ch = match ch {
            '\\' => '/',
            c if c.is_ascii_uppercase() => c.to_ascii_lowercase(),
            c => c,
        };
        if ch == '/' {
            if !last_slash {
                out.push('/');
                last_slash = true;
            }
        } else {
            out.push(ch);
            last_slash = false;
        }
    }
    Cow::Owned(out)
}

pub fn normal(path: &str) -> String {
    normal_cow(path).into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::trees::tests::archive_of;
    use crate::vpk::{self, PackFile};

    pub(crate) fn compiled_file(named: &[&str]) -> Vec<u8> {
        compiled_file_with_data(named, &[])
    }

    pub(crate) fn archive_with_unreadable(files: &[PackFile<'_>], unreadable: &[&str]) -> Vec<u8> {
        let mut bytes = vpk::build(files).unwrap();
        for path in unreadable {
            let data = files.iter().find(|file| file.path == *path).expect("one of the files").data;
            let name = path.rsplit_once('/').unwrap().1.rsplit_once('.').unwrap().0;
            let listed = [name.as_bytes(), b"\0", &hash::crc32(data).to_le_bytes()].concat();
            let at = bytes.windows(listed.len()).position(|part| part == listed).unwrap() + listed.len() + 2;
            bytes[at..at + 2].copy_from_slice(&7u16.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_compiled_file_says_which_files_it_names() {
        let mut file = compiled_file(&["particles/a/child.vpcf", "materials/a/smoke.vtex"]);
        assert_eq!(references(&file).unwrap(), ["particles/a/child.vpcf", "materials/a/smoke.vtex"]);
        file[32..40].fill(0);
        assert_eq!(references(&file).unwrap(), ["particles/a/child.vpcf", "materials/a/smoke.vtex"]);
        assert!(references(&compiled_file(&[])).unwrap().is_empty());
        assert!(references(&file[..30]).is_err(), "cut short");
    }

    #[test]
    fn a_file_is_whole_when_the_game_has_it_and_all_it_is_made_of() {
        let files: Vec<(String, Vec<u8>)> = vec![
            ("particles/a/whole.vpcf_c".into(), compiled_file(&["particles/a/child.vpcf", "materials/a/smoke.vtex", "particles/a/whole.vpcf"])),
            ("particles/a/child.vpcf_c".into(), compiled_file(&["materials/a/smoke.vtex", "shaders/a.vfx"])),
            ("materials/a/smoke.vtex_c".into(), b"texture".to_vec()),
            ("particles/a/broken.vpcf_c".into(), compiled_file(&["particles/a/child.vpcf", "particles/a/lost_child.vpcf"])),
            ("particles/a/lost_child.vpcf_c".into(), compiled_file(&["materials/a/gone.vtex"])),
            ("particles/a/screen.vpcf_c".into(), compiled_file(&["loadingscreens/a/loadingscreen.vtex"])),
            ("panorama/images/loadingscreens/a/loadingscreen.vtex_c".into(), b"texture".to_vec()),
        ];
        let archive = archive_of(&files);
        let whole = Wholeness::new(&archive);
        assert!(whole.is_whole("particles/a/whole.vpcf"), "it, its child and its picture; a shader is not looked for");
        assert!(whole.is_whole("Particles\\A\\Whole.vpcf"), "however it is spelled");
        assert!(!whole.is_whole("particles/a/broken.vpcf"), "a picture two steps down is gone");
        assert!(!whole.is_whole("particles/a/lost_child.vpcf"));
        assert!(!whole.is_whole("particles/a/nowhere.vpcf"));
        assert!(whole.is_whole("sounds/a.vsnd"), "not a kind that is checked");
        assert!(whole.is_whole("particles/a/screen.vpcf"), "a picture of the interface, named from where those are");
        assert_eq!(whole.gone(), ["materials/a/gone.vtex", "particles/a/nowhere.vpcf"]);
        assert!(whole.stand_ins().is_empty());
    }

    #[test]
    fn a_file_one_folder_away_from_where_it_is_named_stands_in() {
        let files: Vec<(String, Vec<u8>)> = vec![
            ("particles/_2econ/items/nyx/hit.vpcf_c".into(), compiled_file(&["particles/_2econ/items/nyx/hit_blood.vpcf"])),
            ("particles/_2econ/items/nyx/hit_blood.vpcf_c".into(), compiled_file(&[])),
            ("particles/econ/items/nyx/carapace.vpcf_c".into(), compiled_file(&["particles/econ/items/nyx/hit.vpcf"])),
            ("particles/_2econ/others/nyx/far.vpcf_c".into(), compiled_file(&[])),
            ("particles/econ/items/axe/twice.vpcf_c".into(), compiled_file(&[])),
            ("particles/econ/items/lina/twice.vpcf_c".into(), compiled_file(&[])),
            ("models/items/qop/lvl2/refit.vmdl_c".into(), compiled_file(&["materials/qop/gone.vmat"])),
        ];
        let archive = archive_of(&files);
        let whole = Wholeness::new(&archive);

        assert!(whole.is_whole("particles/econ/items/nyx/hit.vpcf"), "the one file of that name, one folder away");
        assert!(whole.is_whole("Particles/Econ/Items/Nyx/Carapace.vpcf"), "a file that names it");
        assert!(!whole.is_whole("particles/econ/items/nyx/far.vpcf"), "two folders away");
        assert!(!whole.is_whole("particles/econ/items/nyx/twice.vpcf"), "which of the two is not to be known");
        assert!(!whole.is_whole("models/items/qop/lvl1/refit.vmdl"), "what stands in has lost a part");
        assert_eq!(
            whole.stand_ins(),
            [
                ("models/items/qop/lvl1/refit.vmdl_c".to_string(), "models/items/qop/lvl2/refit.vmdl_c".to_string()),
                ("particles/econ/items/nyx/hit.vpcf_c".to_string(), "particles/_2econ/items/nyx/hit.vpcf_c".to_string()),
            ]
        );
        assert_eq!(whole.gone(), ["materials/qop/gone.vmat", "particles/econ/items/nyx/far.vpcf", "particles/econ/items/nyx/twice.vpcf"]);
    }

    #[test]
    fn files_that_name_each_other_are_whole_or_not_together_whichever_is_asked_first() {
        let files: Vec<(String, Vec<u8>)> = vec![
            ("particles/a/debut.vpcf_c".into(), compiled_file(&["models/a/arcana.vmdl", "materials/a/gone.vtex"])),
            ("models/a/arcana.vmdl_c".into(), compiled_file(&["particles/a/debut.vpcf"])),
        ];
        let archive = archive_of(&files);
        for first in ["particles/a/debut.vpcf", "models/a/arcana.vmdl"] {
            let whole = Wholeness::new(&archive);
            assert!(!whole.is_whole(first), "{first} first");
            assert!(!whole.is_whole("particles/a/debut.vpcf"), "{first} first");
            assert!(!whole.is_whole("models/a/arcana.vmdl"), "{first} first: it is made of the effect, which has lost a picture");
            assert_eq!(whole.gone(), ["materials/a/gone.vtex"]);
        }
    }

    #[test]
    fn parallel_check_batch_matches_sequential_including_cycles_stand_ins_and_large_rerl() {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut roots: Vec<String> = Vec::new();

        let mut many_refs: Vec<String> = Vec::new();
        for i in 0..120 {
            let tex = format!("materials/big/tex_{i:03}.vtex");
            files.push((format!("{tex}_c"), b"tex".to_vec()));
            many_refs.push(tex);
        }
        let many_ref_slices: Vec<&str> = many_refs.iter().map(String::as_str).collect();
        let big_rerl = compiled_file(&many_ref_slices);
        assert!(big_rerl.len() > RERL_PREFIX_BYTES, "exercise exact RERL range read past 4 KB prefix");
        files.push(("models/big/large_rerl.vmdl_c".into(), big_rerl));
        roots.push("models/big/large_rerl.vmdl".into());

        files.push(("particles/c/a.vpcf_c".into(), compiled_file(&["models/c/b.vmdl", "materials/c/missing.vtex"])));
        files.push(("models/c/b.vmdl_c".into(), compiled_file(&["particles/c/a.vpcf"])));
        roots.push("particles/c/a.vpcf".into());
        roots.push("models/c/b.vmdl".into());

        for i in 0..12 {
            let moved = format!("particles/_2econ/hero/fx_{i:02}.vpcf_c");
            files.push((moved, compiled_file(&[])));
            roots.push(format!("particles/econ/hero/fx_{i:02}.vpcf"));

            let normal = format!("particles/ok/fx_{i:02}.vpcf");
            files.push((format!("{normal}_c"), compiled_file(&[])));
            roots.push(normal);
        }
        roots.push("sounds/unchecked.vsnd".into());
        roots.push("particles/missing/nope.vpcf".into());

        let archive = archive_of(&files);

        let seq = Wholeness::new(&archive);
        let seq_results: Vec<bool> = roots.iter().map(|r| seq.is_whole(r)).collect();

        let par = Wholeness::new(&archive);
        let par_results = par.check_batch(&roots);

        assert_eq!(par_results, seq_results);
        assert_eq!(par.gone(), seq.gone());
        assert_eq!(par.stand_ins(), seq.stand_ins());
        assert!(par.is_whole("models/big/large_rerl.vmdl"));
        assert!(!par.is_whole("particles/c/a.vpcf"));
        assert!(!par.is_whole("models/c/b.vmdl"));
    }

    #[test]
    fn a_file_that_is_there_and_cannot_be_read_is_told_and_is_neither_gone_nor_said_to_lack_parts() {
        let lone = compiled_file(&[]);
        let mut files: Vec<(String, Vec<u8>)> = (0..20).map(|i| (format!("particles/ok/fx_{i:02}.vpcf_c"), lone.clone())).collect();
        files.push(("particles/a/held.vpcf_c".into(), lone));
        files.push(("particles/a/parent.vpcf_c".into(), compiled_file(&["particles/a/held.vpcf"])));
        files.push(("particles/a/lost_child.vpcf_c".into(), compiled_file(&["materials/a/gone.vtex"])));
        files.push(("particles/a/both.vpcf_c".into(), compiled_file(&["particles/a/held.vpcf", "particles/a/lost_child.vpcf"])));
        let roots: Vec<&str> = files.iter().map(|(path, _)| path.strip_suffix("_c").unwrap()).collect();
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let open = |unreadable: &[&str]| Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), archive_with_unreadable(&packed, unreadable)).unwrap();

        let archive = open(&["particles/a/held.vpcf_c"]);
        let (one_by_one, at_once) = (Wholeness::new(&archive), Wholeness::new(&archive));
        let whole: Vec<bool> = roots.iter().map(|root| one_by_one.is_whole(root)).collect();
        assert_eq!(whole, [vec![true; 22], vec![false; 2]].concat(), "what has lost a part is said to have, all the same");
        assert_eq!(at_once.check_batch(&roots), whole);
        for looked in [&one_by_one, &at_once] {
            assert_eq!(looked.gone(), ["materials/a/gone.vtex"], "only what the archive does not have");
            assert!(matches!(looked.take_unread(), Some(Error::Io { .. })));
        }

        let archive = open(&[]);
        let healthy = Wholeness::new(&archive);
        healthy.check_batch(&roots);
        assert_eq!(healthy.gone(), ["materials/a/gone.vtex"]);
        assert!(healthy.take_unread().is_none());
    }

    #[test]
    fn a_model_whose_skins_cannot_be_read_and_a_damaged_archive_of_the_core_are_failures_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dota/pak01_dir.vpk");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let model = compiled_file_with_data(&[], &[7; 3 * RERL_PREFIX_BYTES]);
        vpk::write_package(&path, &[PackFile { path: "models/a/skins.vmdl_c", data: &model }]).unwrap();
        let archive = Archive::open(&path).unwrap();
        let looked = Wholeness::new(&archive);
        assert!(looked.check_with_skin("models/a/skins.vmdl", Some(1)));
        assert!(looked.take_unread().is_none(), "no archive of the core is no failure");

        let data = std::fs::OpenOptions::new().write(true).open(dir.path().join("dota/pak01_000.vpk")).unwrap();
        data.set_len(RERL_PREFIX_BYTES as u64 + 1).unwrap();
        let looked = Wholeness::new(&archive);
        assert!(looked.is_whole("models/a/skins.vmdl") && looked.take_unread().is_none(), "its skins are not asked for");
        assert!(looked.check_with_skin("models/a/skins.vmdl", Some(1)));
        assert!(looked.gone().is_empty() && looked.take_unread().is_some());

        std::fs::create_dir_all(dir.path().join("core")).unwrap();
        std::fs::write(dir.path().join("core/pak01_dir.vpk"), b"half an archive").unwrap();
        assert!(Wholeness::new(&archive).take_unread().is_some());
    }

    #[test]
    fn normal_cow_borrows_clean_paths_and_normalizes_dirty_ones() {
        assert!(matches!(normal_cow("particles/a/b.vpcf"), Cow::Borrowed("particles/a/b.vpcf")));
        assert_eq!(normal("  Particles\\A//B///C.VPCF "), "particles/a/b/c.vpcf");
    }

    pub(crate) fn compiled_file_with_data(named: &[&str], data: &[u8]) -> Vec<u8> {
        let mut file = Vec::new();
        let push = |file: &mut Vec<u8>, number: u32| file.extend_from_slice(&number.to_le_bytes());
        push(&mut file, 0);
        file.extend_from_slice(&[12, 0, 1, 0]);
        push(&mut file, 8);
        push(&mut file, 2);
        let mut paths = Vec::new();
        for path in named {
            paths.extend_from_slice(path.as_bytes());
            paths.push(0);
        }
        let rerl_len = 8 + 16 * named.len() + paths.len();
        let data_at = (40 + rerl_len).div_ceil(16) * 16;
        file.extend_from_slice(b"RERL");
        push(&mut file, 40 - 20);
        push(&mut file, rerl_len as u32);
        file.extend_from_slice(b"DATA");
        push(&mut file, (data_at - 32) as u32);
        push(&mut file, data.len() as u32);
        push(&mut file, 8);
        push(&mut file, named.len() as u32);
        let paths_at = 48 + 16 * named.len();
        let mut path_off = 0usize;
        for (index, path) in named.iter().enumerate() {
            let entry = 48 + 16 * index;
            file.extend_from_slice(&(index as u64 + 1).to_le_bytes());
            push(&mut file, (paths_at + path_off - (entry + 8)) as u32);
            push(&mut file, 0);
            path_off += path.len() + 1;
        }
        file.extend_from_slice(&paths);
        file.resize(data_at, 0);
        file.extend_from_slice(data);
        let total = file.len() as u32;
        file[0..4].copy_from_slice(&total.to_le_bytes());
        file
    }

    pub(crate) fn vmdl_with_skins(version: u8, groups: &[&[&str]], extra_refs: &[&str]) -> Vec<u8> {
        use crate::kv3::{self, Value, earlier, tests::{object, text}};

        let mut rerl: Vec<&str> = Vec::new();
        for group in groups {
            for mat in *group {
                if !rerl.contains(mat) {
                    rerl.push(mat);
                }
            }
        }
        for extra in extra_refs {
            if !rerl.contains(extra) {
                rerl.push(extra);
            }
        }
        let group_vals: Vec<Value> = groups
            .iter()
            .enumerate()
            .map(|(idx, mats)| {
                let mat_vals: Vec<Value> = mats.iter().map(|m| text(m)).collect();
                object(&[
                    ("m_name", text(&idx.to_string())),
                    ("m_materials", Value::Array(mat_vals)),
                ])
            })
            .collect();
        let root = object(&[("m_materialGroups", Value::Array(group_vals))]);
        let data = if version == 5 {
            kv3::encode_block_uncompressed([7; 16], &root).unwrap()
        } else {
            earlier::Document::made(version, 1, root).write().unwrap()
        };
        compiled_file_with_data(&rerl, &data)
    }

    #[test]
    fn skin_aware_vmdl_check_validates_only_selected_material_group_and_non_material_refs() {
        for version in [4u8, 5u8] {
            let vmdl = vmdl_with_skins(
                version,
                &[
                    &["materials/rosh/default.vmat"],
                    &["materials/rosh/gold.vmat"],
                    &["materials/rosh/silver.vmat"],
                    &["materials/rosh/missing_ti2023.vmat"],
                ],
                &["models/rosh/morph.vtex"],
            );
            let mut files: Vec<(String, Vec<u8>)> = vec![
                ("models/rosh/babyroshan_alt.vmdl_c".into(), vmdl),
                ("materials/rosh/default.vmat_c".into(), compiled_file(&["materials/rosh/default.vtex"])),
                ("materials/rosh/default.vtex_c".into(), b"tex".to_vec()),
                ("materials/rosh/gold.vmat_c".into(), compiled_file(&["materials/rosh/gold.vtex"])),
                ("materials/rosh/gold.vtex_c".into(), b"tex".to_vec()),
                ("materials/rosh/silver.vmat_c".into(), compiled_file(&["materials/rosh/silver.vtex"])),
                ("materials/rosh/silver.vtex_c".into(), b"tex".to_vec()),
                ("models/rosh/morph.vtex_c".into(), b"morph".to_vec()),
            ];
            let mut batch: Vec<(String, Option<u32>)> = vec![
                ("models/rosh/babyroshan_alt.vmdl".into(), Some(1)),
                ("models/rosh/babyroshan_alt.vmdl".into(), Some(2)),
                ("models/rosh/babyroshan_alt.vmdl".into(), Some(3)),
                ("models/rosh/babyroshan_alt.vmdl".into(), Some(99)),
                ("models/rosh/babyroshan_alt.vmdl".into(), None),
            ];
            for i in 0..18 {
                let p = format!("particles/pad/p_{i:02}.vpcf");
                files.push((format!("{p}_c"), compiled_file(&[])));
                batch.push((p, None));
            }
            let archive = archive_of(&files);

            let clean = Wholeness::new(&archive);
            assert!(clean.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(1)), "v{version} skin 1");
            assert!(clean.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(2)), "v{version} skin 2");
            assert!(clean.gone().is_empty(), "v{version} unused skin 3 must not appear in gone");

            assert!(!clean.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(3)), "v{version} skin 3");
            assert!(!clean.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(99)), "v{version} out-of-range fallback");
            assert!(!clean.is_whole("models/rosh/babyroshan_alt.vmdl"), "v{version} unskinned checks all");
            assert_eq!(clean.gone(), ["materials/rosh/missing_ti2023.vmat"]);

            let par = Wholeness::new(&archive);
            let res = par.check_batch_with_skins(&batch);
            assert_eq!(&res[..5], &[true, true, false, false, false], "v{version} parallel results");
            assert_eq!(par.gone(), ["materials/rosh/missing_ti2023.vmat"]);

            let archive_no_morph = archive_of(files.iter().filter(|(p, _)| p != "models/rosh/morph.vtex_c"));
            let broken_morph = Wholeness::new(&archive_no_morph);
            assert!(!broken_morph.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(1)));
            assert_eq!(broken_morph.gone(), ["models/rosh/morph.vtex"]);
        }
    }

    #[test]
    fn a_model_whose_list_of_blocks_is_longer_than_the_first_read_is_read_all_the_same() {
        let small = vmdl_with_skins(5, &[&["materials/a/gone.vmat"], &["materials/a/there.vmat"]], &["materials/a/morph.vtex"]);
        let of_small = |tag| block(&small, tag).unwrap().unwrap();
        let mut blocks: Vec<(&[u8; 4], usize, &[u8])> = vec![(b"MBUF", 16, b"mesh"); 400];
        blocks.extend([(b"RERL", 4, of_small(b"RERL")), (b"DATA", 16, of_small(b"DATA"))]);
        let large = build_multi_block_file(&blocks);
        assert!(block_table(&large[..RERL_PREFIX_BYTES], WHAT).is_err(), "the list goes on after what is read first");
        let mut damaged = large.clone();
        damaged[12..16].copy_from_slice(&(MAX_BLOCKS as u32 + 1).to_le_bytes());

        let part = compiled_file(&[]);
        let archive = archive_of(&[
            ("models/a/large.vmdl_c", &large),
            ("models/a/damaged.vmdl_c", &damaged),
            ("materials/a/there.vmat_c", &part),
            ("materials/a/morph.vtex_c", &part),
        ]);
        let looked = Wholeness::new(&archive);
        assert!(looked.check_with_skin("models/a/large.vmdl", Some(1)), "its skins are read, and this one is there");
        assert!(looked.is_whole("models/a/damaged.vmdl"), "it names nothing");
        assert!(looked.gone().is_empty() && looked.take_unread().is_none());
        assert!(!looked.is_whole("models/a/large.vmdl"), "the files it names are read, and one is gone");
        assert_eq!(looked.gone(), ["materials/a/gone.vmat"]);
    }

    #[test]
    fn vpcf_render_models_propagates_explicit_skin_to_vmdl_check() {
        use crate::kv3::{Value, earlier, tests::{object, text}};

        let vmdl = vmdl_with_skins(
            5,
            &[
                &["materials/medusa/snakeheads.vmat"],
                &["materials/medusa/snakeheads_crimson.vmat"],
            ],
            &[],
        );
        let make_vpcf = |skin: Option<Value>| {
            let mut renderer_fields = vec![
                ("_class", text("C_OP_RenderModels")),
                (
                    "m_ModelList",
                    Value::Array(vec![object(&[(
                        "m_model",
                        Value::Marked(1, Box::new(text("models/medusa/snakehead.vmdl"))),
                    )])]),
                ),
            ];
            if let Some(s) = skin {
                renderer_fields.push(("m_nSkin", s));
            }
            let root = object(&[("m_Renderers", Value::Array(vec![object(&renderer_fields)]))]);
            let data = earlier::Document::made(4, 1, root).write().unwrap();
            compiled_file_with_data(&["models/medusa/snakehead.vmdl"], &data)
        };

        let mut files: Vec<(String, Vec<u8>)> = vec![
            ("models/medusa/snakehead.vmdl_c".into(), vmdl),
            ("materials/medusa/snakeheads.vmat_c".into(), compiled_file(&["materials/medusa/missing_green.vtex"])),
            ("materials/medusa/snakeheads_crimson.vmat_c".into(), compiled_file(&["materials/medusa/crimson.vtex"])),
            ("materials/medusa/crimson.vtex_c".into(), b"tex".to_vec()),
            ("particles/medusa/crimson_head.vpcf_c".into(), make_vpcf(Some(Value::Plain(16)))),
            ("particles/medusa/crimson_head_i32.vpcf_c".into(), make_vpcf(Some(Value::Int(11, 1)))),
            ("particles/medusa/default_head.vpcf_c".into(), make_vpcf(None)),
        ];
        let mut batch = vec![
            "particles/medusa/crimson_head.vpcf".to_string(),
            "particles/medusa/crimson_head_i32.vpcf".to_string(),
            "particles/medusa/default_head.vpcf".to_string(),
        ];
        for i in 0..18 {
            let p = format!("particles/pad/f_{i:02}.vpcf");
            files.push((format!("{p}_c"), compiled_file(&[])));
            batch.push(p);
        }
        let archive = archive_of(&files);

        for default_first in [false, true] {
            let w = Wholeness::new(&archive);
            if default_first {
                assert!(!w.is_whole("particles/medusa/default_head.vpcf"));
                assert!(w.is_whole("particles/medusa/crimson_head.vpcf"));
                assert!(w.is_whole("particles/medusa/crimson_head_i32.vpcf"));
            } else {
                assert!(w.is_whole("particles/medusa/crimson_head.vpcf"));
                assert!(w.is_whole("particles/medusa/crimson_head_i32.vpcf"));
                assert!(w.gone().is_empty(), "crimson check must not touch missing skin 0");
                assert!(!w.is_whole("particles/medusa/default_head.vpcf"));
            }
            assert_eq!(w.gone(), ["materials/medusa/missing_green.vtex"]);
        }

        let par = Wholeness::new(&archive);
        let results = par.check_batch(&batch);
        assert_eq!(&results[..3], &[true, true, false]);
        assert_eq!(par.gone(), ["materials/medusa/missing_green.vtex"]);
    }

    fn data_block(version: u8, root: &Value) -> Vec<u8> {
        match version {
            5 => kv3::encode_block_uncompressed([7; 16], root).unwrap(),
            _ => kv3::earlier::Document::made(version, 1, root.clone()).write().unwrap(),
        }
    }

    #[test]
    fn a_64_bit_zero_or_one_does_not_hide_the_skins() {
        use crate::kv3::tests::{object, text};

        for version in 2..=5u8 {
            let block = |root: &Value| data_block(version, root);
            let group = |material: &str| object(&[("m_materials", Value::Array(vec![text(material)]))]);
            let model = block(&object(&[
                ("m_nDefaultMeshGroupMask", Value::Plain(kind::UINT64_ONE)),
                ("m_nNone", Value::Plain(kind::UINT64_ZERO)),
                ("m_masks", Value::Typed(kind::LONG_ARRAY, kind::UINT64_ONE, vec![Value::Plain(kind::UINT64_ONE); 2])),
                ("m_materialGroups", Value::Array(vec![group("materials/a/gone.vmat"), group("materials/a/there.vmat")])),
            ]));
            assert_eq!(vmdl_material_groups(&model).unwrap(), [["materials/a/gone.vmat"], ["materials/a/there.vmat"]], "v{version}");

            for (number, skin) in [(kind::UINT64_ZERO, 0), (kind::UINT64_ONE, 1)] {
                let particle = block(&object(&[(
                    "m_Renderers",
                    Value::Array(vec![object(&[
                        ("_class", text("C_OP_RenderModels")),
                        ("m_nSkin", Value::Plain(number)),
                        ("m_ModelList", Value::Array(vec![object(&[("m_model", text("models/a/b.vmdl"))])])),
                    ])]),
                )]));
                assert_eq!(vpcf_model_skins(&particle).unwrap(), [("models/a/b.vmdl".to_string(), Some(skin))], "v{version}");
            }

            let model = compiled_file_with_data(&["materials/a/gone.vmat", "materials/a/there.vmat"], &model);
            let there = compiled_file(&[]);
            let archive = archive_of(&[("models/a/b.vmdl_c", &model), ("materials/a/there.vmat_c", &there)]);
            let looked = Wholeness::new(&archive);
            assert!(looked.check_with_skin("models/a/b.vmdl", Some(1)), "v{version}");
            assert!(looked.gone().is_empty(), "v{version}");
            assert!(!looked.check_with_skin("models/a/b.vmdl", Some(0)), "v{version}");
        }
    }

    fn two_skins(materials: impl Fn(Value) -> Value) -> Value {
        use crate::kv3::tests::{object, text};

        let group = |material: &str| object(&[("m_materials", materials(text(material)))]);
        object(&[("m_materialGroups", Value::Typed(kind::LONG_ARRAY, kind::OBJECT, vec![group("materials/a/gone.vmat"), group("materials/a/there.vmat")]))])
    }

    fn showing(skin: Value) -> Value {
        use crate::kv3::tests::{object, text};

        let models = Value::Array(vec![object(&[("m_model", Value::Marked(1, Box::new(text("models/a/b.vmdl"))))])]);
        object(&[("m_Renderers", Value::Array(vec![object(&[("_class", text("C_OP_RenderModels")), ("m_nSkin", skin), ("m_ModelList", models)])]))])
    }

    #[test]
    fn marked_materials_and_every_way_to_say_a_skin_are_read() {
        use crate::kv3::tests::{object, text};

        let marked = |value: Value| Value::Marked(1, Box::new(value));
        let of_type = |what: &str, number: Value| object(&[("m_nType", text(what)), ("m_nLiteralValue", number)]);
        let numbers = [
            (Value::Plain(kind::INT_ZERO), Some(0)),
            (Value::Plain(kind::INT_ONE), Some(1)),
            (Value::Plain(kind::DOUBLE_ZERO), Some(0)),
            (Value::Plain(kind::DOUBLE_ONE), Some(1)),
            (Value::Plain(kind::UINT64_ZERO), Some(0)),
            (Value::Plain(kind::UINT64_ONE), Some(1)),
            (Value::Double(2.0), Some(2)),
            (Value::Int(kind::INT32, 3), Some(3)),
            (Value::Int(kind::UINT32, 4), Some(4)),
            (Value::Int(kind::INT64, 5), Some(5)),
            (Value::Int(kind::UINT64, 6), Some(6)),
            (Value::Double(0.5), None),
            (Value::Double(-1.0), None),
            (Value::Double(f64::NAN), None),
            (Value::Double(8_589_934_592.0), None),
            (Value::Int(kind::INT32, -1), None),
            (Value::Int(kind::INT64, 1 << 33), None),
            (Value::Int(kind::UINT64, -1), None),
            (Value::Plain(kind::NULL), None),
            (Value::Plain(kind::TRUE), None),
            (text("1"), None),
        ];
        for version in 2..=5u8 {
            let ways: [&dyn Fn(Value) -> Value; 4] = [
                &|material| Value::TypedMarked(kind::LONG_ARRAY, kind::STRING, 1, vec![material]),
                &|material| Value::TypedMarked(kind::SHORT_ARRAY, kind::STRING, 1, vec![material]),
                &|material| Value::Array(vec![marked(material)]),
                &|material| marked(Value::Array(vec![material])),
            ];
            for materials in ways {
                let model = data_block(version, &two_skins(materials));
                assert_eq!(vmdl_material_groups(&model).unwrap(), [["materials/a/gone.vmat"], ["materials/a/there.vmat"]], "v{version}");
            }
            let said = |skin: Value| vpcf_model_skins(&data_block(version, &showing(skin))).unwrap();
            for (number, skin) in &numbers {
                let literal = of_type("PF_TYPE_LITERAL", number.clone());
                for way in [number.clone(), marked(number.clone()), literal.clone(), marked(literal)] {
                    assert_eq!(said(way.clone()), [("models/a/b.vmdl".to_string(), *skin)], "v{version} {way:?}");
                }
            }
            let changing = of_type("PF_TYPE_CONTROL_POINT_COMPONENT", Value::Plain(kind::INT_ONE));
            assert_eq!(said(changing), [("models/a/b.vmdl".to_string(), None)], "v{version}");
        }
    }

    #[test]
    fn values_that_cannot_be_read_have_every_material_looked_for() {
        use crate::kv3::tests::text;

        type Damage = fn(&mut Vec<u8>);

        let whole = |model: &[u8], particle: &[u8]| {
            let model = compiled_file_with_data(&["materials/a/gone.vmat", "materials/a/there.vmat"], model);
            let particle = compiled_file_with_data(&["models/a/b.vmdl"], particle);
            let there = compiled_file(&[]);
            let archive = archive_of(&[("models/a/b.vmdl_c", &model), ("materials/a/there.vmat_c", &there), ("particles/a.vpcf_c", &particle)]);
            (Wholeness::new(&archive).check_with_skin("models/a/b.vmdl", Some(1)), Wholeness::new(&archive).is_whole("particles/a.vpcf"))
        };
        for version in 2..=5u8 {
            let model = data_block(version, &two_skins(|material| Value::Array(vec![material])));
            let Value::Object(mut members) = showing(Value::Plain(kind::INT_ONE)) else { unreachable!() };
            members.push(("m_note".into(), text("nobody asks")));
            let mut particle = kv3::decode_block(&data_block(version, &Value::Object(members))).unwrap().encode_uncompressed().unwrap();
            assert_eq!(whole(&model, &particle), (true, true), "v{version}");

            let damages: [(&str, Damage); 7] = [
                ("the first version", |data| data[0] = 1),
                ("a later version", |data| data[0] = 6),
                ("compressed another way", |data| data[20] = 2),
                ("said to have blocks of bytes after the values", |data| data[56] = 1),
                ("cut short", |data| data.truncate(data.len() - 1)),
                ("only its first bytes", |data| data.truncate(10)),
                ("nothing", |data| data.clear()),
            ];
            for (what, damage) in damages {
                let (mut damaged_model, mut damaged_particle) = (model.clone(), particle.clone());
                damage(&mut damaged_model);
                damage(&mut damaged_particle);
                assert_eq!(whole(&damaged_model, &particle), (false, false), "v{version} model: {what}");
                assert_eq!(whole(&model, &damaged_particle), (true, false), "v{version} particle: {what}");
            }
            let at = particle.windows(11).position(|bytes| bytes == b"nobody asks").unwrap();
            particle[at] = 0xFF;
            assert_eq!(whole(&model, &particle), (true, false), "v{version}: a string that is not UTF-8, though none that is asked for");
        }
    }

    #[test]
    fn verified_explicit_stand_ins_resolve_when_target_exists_and_skip_when_absent() {
        let mut files: Vec<(String, Vec<u8>)> = vec![
            (
                "materials/oracle/blob.vmat_c".into(),
                compiled_file(&["models/heroes_staging/mars/smoke_trans_psd_72d2210d.vtex"]),
            ),
            (
                "materials/ward/glass.vmat_c".into(),
                compiled_file(&["models/heroes_staging/mars/mars03_fresnelwarprim_psd_ae741fce.vtex"]),
            ),
            (
                "materials/models/heroes/mars/mars_volume_smoke_normal_psd_9a922304.vtex_c".into(),
                b"mars_smoke".to_vec(),
            ),
            (
                "materials/models/heroes/mars/mars_fresnelwarprim_psd_aad1d229.vtex_c".into(),
                b"mars_rim".to_vec(),
            ),
        ];
        let mut batch = vec!["materials/oracle/blob.vmat".to_string(), "materials/ward/glass.vmat".to_string()];
        for i in 0..18 {
            let p = format!("particles/pad/s_{i:02}.vpcf");
            files.push((format!("{p}_c"), compiled_file(&[])));
            batch.push(p);
        }
        let archive = archive_of(&files);

        let expected_stand_ins = [
            (
                "models/heroes_staging/mars/mars03_fresnelwarprim_psd_ae741fce.vtex_c".to_string(),
                "materials/models/heroes/mars/mars_fresnelwarprim_psd_aad1d229.vtex_c".to_string(),
            ),
            (
                "models/heroes_staging/mars/smoke_trans_psd_72d2210d.vtex_c".to_string(),
                "materials/models/heroes/mars/mars_volume_smoke_normal_psd_9a922304.vtex_c".to_string(),
            ),
        ];

        let seq = Wholeness::new(&archive);
        assert!(seq.is_whole("materials/oracle/blob.vmat"));
        assert!(seq.is_whole("materials/ward/glass.vmat"));
        assert!(seq.gone().is_empty());
        assert_eq!(seq.stand_ins(), expected_stand_ins);

        let par = Wholeness::new(&archive);
        let res = par.check_batch(&batch);
        assert_eq!(&res[..2], &[true, true]);
        assert!(par.gone().is_empty());
        assert_eq!(par.stand_ins(), expected_stand_ins);

        let missing_archive = archive_of(files.iter().filter(|(p, _)| !p.starts_with("materials/models/heroes/mars/")));
        let missing = Wholeness::new(&missing_archive);
        assert!(!missing.is_whole("materials/oracle/blob.vmat"));
        assert!(!missing.is_whole("materials/ward/glass.vmat"));
        assert!(missing.stand_ins().is_empty());
        assert_eq!(
            missing.gone(),
            [
                "models/heroes_staging/mars/mars03_fresnelwarprim_psd_ae741fce.vtex",
                "models/heroes_staging/mars/smoke_trans_psd_72d2210d.vtex",
            ]
        );
    }

    pub(crate) fn build_multi_block_file(specs: &[(&[u8; 4], usize, &[u8])]) -> Vec<u8> {
        let table_end = 16 + 12 * specs.len();
        let mut out = vec![0u8; table_end];
        out[4..6].copy_from_slice(&12u16.to_le_bytes());
        out[6..8].copy_from_slice(&1u16.to_le_bytes());
        out[8..12].copy_from_slice(&8u32.to_le_bytes());
        out[12..16].copy_from_slice(&(specs.len() as u32).to_le_bytes());
        for (i, (tag, align_to, payload)) in specs.iter().enumerate() {
            let entry = 16 + 12 * i;
            let padded = out.len().div_ceil(*align_to) * *align_to;
            out.resize(padded, 0);
            let start = out.len();
            out.extend_from_slice(payload);
            out[entry..entry + 4].copy_from_slice(*tag);
            out[entry + 4..entry + 8].copy_from_slice(&((start - (entry + 4)) as u32).to_le_bytes());
            out[entry + 8..entry + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        }
        let total = out.len() as u32;
        out[0..4].copy_from_slice(&total.to_le_bytes());
        out
    }

    pub(crate) fn file_with_empty_blocks(past: u32) -> Vec<u8> {
        let mut file = build_multi_block_file(&[(b"CTRL", 4, b""), (b"ASEQ", 16, b"old"), (b"DATA", 16, b"values"), (b"INSG", 4, b"")]);
        file[16 + 4..16 + 8].fill(0);
        let insg = 16 + 12 * 3 + 4;
        let end = (file.len() - insg) as u32;
        file[insg..insg + 4].copy_from_slice(&(end + past).to_le_bytes());
        file
    }

    #[test]
    fn a_block_is_replaced_beside_empty_ones_and_an_empty_one_past_the_end_is_refused() {
        let replaced = replace_block(&file_with_empty_blocks(0), b"ASEQ", b"a longer block").unwrap();
        for (tag, data) in [(b"CTRL", b"".as_slice()), (b"ASEQ", b"a longer block"), (b"DATA", b"values"), (b"INSG", b"")] {
            assert_eq!(block(&replaced, tag).unwrap(), Some(data));
        }
        for past in [1, 4096] {
            assert!(replace_block(&file_with_empty_blocks(past), b"ASEQ", b"a longer block").is_err());
        }
    }

    #[test]
    fn a_block_that_started_on_16_bytes_stays_on_16_and_any_other_on_4() {
        let with = |aseq: &[u8]| {
            build_multi_block_file(&[(b"CTRL", 16, b"12345"), (b"RERL", 4, b"list"), (b"ASEQ", 16, aseq), (b"MBUF", 4, b"mesh"), (b"DATA", 16, b"values")])
        };
        let file = with(b"old");
        let starts: Vec<usize> = block_table(&file, WHAT).unwrap().iter().map(|b| b.start % 16).collect();
        assert_eq!(starts, [0, 8, 0, 4, 0]);
        for len in 0..=33 {
            let new = vec![7; len];
            assert_eq!(replace_block(&file, b"ASEQ", &new).unwrap(), with(&new), "{len} bytes");
        }
    }

    #[test]
    fn replace_block_handles_growing_shrinking_alignment_and_preserves_other_blocks() {
        let anim = b"ANIM_ZSTD_PAYLOAD_1234567";
        let aseq = b"ASEQ_ORIGINAL_BLOCK";
        let agrp = b"AGRP_DATA_XYZ";
        let rerl = [8u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
        let red2 = b"RED2_META_PAYLOAD_99";
        let data = b"DATA_FINAL_BLOCK_BYTES";

        let file = build_multi_block_file(&[
            (b"ANIM", 16, anim),
            (b"ASEQ", 16, aseq),
            (b"AGRP", 16, agrp),
            (b"RERL", 4, &rerl),
            (b"RED2", 16, red2),
            (b"DATA", 16, data),
        ]);

        assert_eq!(block(&file, b"ASEQ").unwrap(), Some(aseq.as_slice()));
        assert_eq!(block(&file, b"NOPE").unwrap(), None);

        let bigger = vec![0xABu8; 257];
        let grown = replace_block(&file, b"ASEQ", &bigger).unwrap();
        assert_eq!(read_u32(&grown, 0, WHAT).unwrap(), grown.len());
        assert_eq!(block(&grown, b"ANIM").unwrap(), Some(anim.as_slice()));
        assert_eq!(block(&grown, b"ASEQ").unwrap(), Some(bigger.as_slice()));
        assert_eq!(block(&grown, b"AGRP").unwrap(), Some(agrp.as_slice()));
        assert_eq!(block(&grown, b"RERL").unwrap(), Some(rerl.as_slice()));
        assert_eq!(block(&grown, b"RED2").unwrap(), Some(red2.as_slice()));
        assert_eq!(block(&grown, b"DATA").unwrap(), Some(data.as_slice()));
        let grown_table = block_table(&grown, WHAT).unwrap();
        let tags: Vec<[u8; 4]> = grown_table.iter().map(|b| b.name).collect();
        assert_eq!(tags, [*b"ANIM", *b"ASEQ", *b"AGRP", *b"RERL", *b"RED2", *b"DATA"]);
        for b in &grown_table {
            assert_eq!(b.start % 4, 0, "{:?} must be 4-byte aligned", b.name);
            if &b.name != b"RERL" {
                assert_eq!(b.start % 16, 0, "{:?} must preserve 16-byte alignment", b.name);
            }
        }
        let last = grown_table.last().unwrap();
        assert_eq!(last.end(), Some(grown.len()));

        let smaller = b"SML";
        let shrunk = replace_block(&grown, b"ASEQ", smaller).unwrap();
        assert_eq!(read_u32(&shrunk, 0, WHAT).unwrap(), shrunk.len());
        assert_eq!(block(&shrunk, b"ASEQ").unwrap(), Some(smaller.as_slice()));
        assert_eq!(block(&shrunk, b"ANIM").unwrap(), Some(anim.as_slice()));
        assert_eq!(block(&shrunk, b"AGRP").unwrap(), Some(agrp.as_slice()));
        assert_eq!(block(&shrunk, b"RERL").unwrap(), Some(rerl.as_slice()));
        assert_eq!(block(&shrunk, b"RED2").unwrap(), Some(red2.as_slice()));
        assert_eq!(block(&shrunk, b"DATA").unwrap(), Some(data.as_slice()));
        for b in block_table(&shrunk, WHAT).unwrap() {
            assert_eq!(b.start % 4, 0);
        }

        assert!(replace_block(&file, b"NOPE", b"x").is_err());
        assert!(replace_block(&file[..file.len() - 5], b"ASEQ", smaller).is_err());
    }

    #[test]
    fn a_list_of_named_files_starts_at_8_or_at_16_and_is_the_same_from_there() {
        let id = |path: &str| murmur64b(path.as_bytes(), 0xEDAB_CDEF).to_le_bytes();
        let entries = [&id("a.vtex")[..], &[24, 0, 0, 0, 0, 0, 0, 0], &id("bc.vmat"), &[15, 0, 0, 0, 0, 0, 0, 0], b"a.vtex\0bc.vmat\0"].concat();
        for (at, start) in [(8, &[8, 0, 0, 0, 2, 0, 0, 0][..]), (16, &[16, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])] {
            assert_eq!(build_rerl_block(at, &["a.vtex", "bc.vmat"], WHAT).unwrap(), [start, &entries].concat());
        }
        assert_eq!(build_rerl_block(8, &[""; 0], WHAT).unwrap(), [8, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn replace_block_keeps_redirect_references_working_after_middle_block_edit() {
        use crate::kv3::{self, Value, tests::{object, text}};
        let target = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
        let alias = "models/dme_hr/tiny/tiny_01/tiny_01.vmdl";
        assert_eq!(target.len(), alias.len());

        let data_kv3 = kv3::encode_block_uncompressed([7; 16], &object(&[("m_refAnimIncludeModels", Value::Array(vec![text(target)]))])).unwrap();
        let mut rerl = Vec::new();
        rerl.extend_from_slice(&8u32.to_le_bytes());
        rerl.extend_from_slice(&1u32.to_le_bytes());
        rerl.extend_from_slice(&murmur64b(target.as_bytes(), RESOURCE_ID_SEED).to_le_bytes());
        rerl.extend_from_slice(&8u32.to_le_bytes());
        rerl.extend_from_slice(&0u32.to_le_bytes());
        rerl.extend_from_slice(target.as_bytes());
        rerl.push(0);

        let vmdl = build_multi_block_file(&[
            (b"ANIM", 16, b"fake_anim_bytes"),
            (b"ASEQ", 16, b"old_aseq"),
            (b"RERL", 4, &rerl),
            (b"DATA", 16, &data_kv3),
        ]);
        let patched_aseq = replace_block(&vmdl, b"ASEQ", b"new_much_longer_uncompressed_aseq_block_12345").unwrap();
        let mut map = HashMap::new();
        map.insert(target.to_string(), alias.to_string());
        let redirected = redirect_references(&patched_aseq, &map).unwrap().expect("must redirect RERL and DATA");
        assert_eq!(references(&redirected).unwrap(), vec![alias.to_string()]);
        assert_eq!(block(&redirected, b"ASEQ").unwrap(), Some(b"new_much_longer_uncompressed_aseq_block_12345".as_slice()));
        let parsed_data = kv3::Compiled::parse(&redirected).unwrap().values().unwrap();
        assert_eq!(parsed_data.get("m_refAnimIncludeModels"), Some(&Value::Array(vec![text(alias)])));
    }
}
