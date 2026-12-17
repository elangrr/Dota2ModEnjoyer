use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use crate::error::{Error, Result};
use crate::hash::{self, FxBuildHasher, FxHashMap, FxHashSet};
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
}

fn read_u32(file: &[u8], at: usize, what: &str) -> Result<usize> {
    let end = at.checked_add(4).ok_or_else(|| Error::format(what, "the file is cut short"))?;
    file.get(at..end)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or_else(|| Error::format(what, "the file is cut short"))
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
    let Some(info) = find_block(file, tag, WHAT)? else {
        return Ok(None);
    };
    let end = info.end().ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
    file.get(info.start..end)
        .map(Some)
        .ok_or_else(|| Error::format(WHAT, "the file is cut short"))
}

pub fn replace_block(file: &[u8], tag: &[u8; 4], new_block: &[u8]) -> Result<Vec<u8>> {
    let cut_short = || Error::format(WHAT, "the file is cut short");
    let blocks = block_table(file, WHAT)?;
    let target_idx = blocks
        .iter()
        .rposition(|b| &b.name == tag)
        .ok_or_else(|| Error::format(WHAT, format!("it has no block {}", String::from_utf8_lossy(tag))))?;
    let table_end = blocks
        .iter()
        .try_fold(16usize, |acc, b| b.entry.checked_add(12).map(|e| acc.max(e)))
        .ok_or_else(cut_short)?;
    if table_end > file.len() {
        return Err(cut_short());
    }
    for (idx, b) in blocks.iter().enumerate() {
        if b.len > 0 || idx == target_idx {
            let end = b.end().ok_or_else(cut_short)?;
            if end > file.len() || (b.len > 0 && b.start < table_end) {
                return Err(cut_short());
            }
        }
    }
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&i| (blocks[i].start, i));

    let est_len = file
        .len()
        .saturating_sub(blocks[target_idx].len)
        .saturating_add(new_block.len())
        .saturating_add(blocks.len() * 16);
    let mut out = Vec::with_capacity(est_len);
    out.extend_from_slice(&file[..table_end]);

    let mut written = vec![(0usize, 0usize); blocks.len()];
    for idx in order {
        let b = blocks[idx];
        let payload = if idx == target_idx {
            new_block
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

    let too_big = |_| Error::format(WHAT, "the file would be too big");
    for (idx, b) in blocks.iter().enumerate() {
        let (new_start, new_len) = written[idx];
        let rel = new_start
            .checked_sub(b.entry + 4)
            .ok_or_else(|| Error::format(WHAT, "a block would start before its table entry"))?;
        let rel_u32 = u32::try_from(rel).map_err(too_big)?;
        let len_u32 = u32::try_from(new_len).map_err(too_big)?;
        out[b.entry + 4..b.entry + 8].copy_from_slice(&rel_u32.to_le_bytes());
        out[b.entry + 8..b.entry + 12].copy_from_slice(&len_u32.to_le_bytes());
    }
    let total = u32::try_from(out.len()).map_err(too_big)?;
    out[0..4].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

fn references_in_block(rerl_bytes: &[u8]) -> Result<Vec<String>> {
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
    let mut len = data.len();
    let mut h1 = seed ^ (len as u32);
    let mut h2: u32 = 0;
    let mut i = 0;
    while len >= 8 {
        let mut k1 = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        k1 = k1.wrapping_mul(M);
        k1 ^= k1 >> R;
        k1 = k1.wrapping_mul(M);
        h1 = h1.wrapping_mul(M) ^ k1;
        i += 4;
        len -= 4;

        let mut k2 = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        k2 = k2.wrapping_mul(M);
        k2 ^= k2 >> R;
        k2 = k2.wrapping_mul(M);
        h2 = h2.wrapping_mul(M) ^ k2;
        i += 4;
        len -= 4;
    }
    if len >= 4 {
        let mut k1 = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        k1 = k1.wrapping_mul(M);
        k1 ^= k1 >> R;
        k1 = k1.wrapping_mul(M);
        h1 = h1.wrapping_mul(M) ^ k1;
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

const RERL_PREFIX_BYTES: usize = 4 * 1024;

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

#[inline]
fn skin_for_path(path: &str, skin: Option<u32>) -> Option<u32> {
    skin.filter(|_| path.ends_with(".vmdl"))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CheckKey {
    path: String,
    skin: Option<u32>,
}

impl CheckKey {
    fn new(path: String, skin: Option<u32>) -> Self {
        let skin = skin_for_path(&path, skin);
        CheckKey { path, skin }
    }
}

mod skin_kv3 {
    use crate::kv3::lz4;

    const MAX_DEPTH: usize = 64;
    const MAX_PREALLOC: usize = 4096;
    const TRAILER: u32 = 0xFFEE_DD00;
    const UNPACKED: u32 = 0;
    const LZ4: u32 = 1;
    const MARK: u8 = 0x80;

    const V5_HEADER: usize = 20 + 25 * 4;

    mod kind {
        pub const NULL: u8 = 1;
        pub const BOOL: u8 = 2;
        pub const INT64: u8 = 3;
        pub const UINT64: u8 = 4;
        pub const DOUBLE: u8 = 5;
        pub const STRING: u8 = 6;
        pub const ARRAY: u8 = 8;
        pub const OBJECT: u8 = 9;
        pub const LONG_ARRAY: u8 = 10;
        pub const INT32: u8 = 11;
        pub const UINT32: u8 = 12;
        pub const TRUE: u8 = 13;
        pub const FALSE: u8 = 14;
        pub const INT_ZERO: u8 = 15;
        pub const INT_ONE: u8 = 16;
        pub const DOUBLE_ZERO: u8 = 17;
        pub const DOUBLE_ONE: u8 = 18;
        pub const SHORT_ARRAY: u8 = 24;
        pub const SIDE_ARRAY: u8 = 25;
    }

    enum Val {
        Int(i64),
        Float(f64),
        Str(String),
        Array(Vec<Val>),
        Object(Vec<(String, Val)>),
        Other,
    }

    impl Val {
        fn get(&self, key: &str) -> Option<&Val> {
            match self {
                Val::Object(members) => members.iter().find(|(name, _)| name == key).map(|(_, v)| v),
                _ => None,
            }
        }

        fn as_str(&self) -> Option<&str> {
            match self {
                Val::Str(s) => Some(s.as_str()),
                _ => None,
            }
        }

        fn as_array(&self) -> Option<&[Val]> {
            match self {
                Val::Array(items) => Some(items.as_slice()),
                _ => None,
            }
        }

        fn as_skin_u32(&self) -> Option<u32> {
            match self {
                Val::Int(n) => u32::try_from(*n).ok(),
                Val::Float(f) if *f >= 0.0 && f.fract() == 0.0 && *f <= f64::from(u32::MAX) => Some(*f as u32),
                Val::Object(_) => {
                    if self.get("m_nType").and_then(Val::as_str) == Some("PF_TYPE_LITERAL") {
                        self.get("m_nLiteralValue").and_then(Val::as_skin_u32)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
    }

    #[inline]
    fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
        let end = at.checked_add(4)?;
        let b = bytes.get(at..end)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    fn checked_align(at: usize, to: usize) -> Option<usize> {
        at.div_ceil(to).checked_mul(to)
    }

    #[inline]
    fn checked_slice(buf: &[u8], at: usize, len: usize) -> Option<&[u8]> {
        let end = at.checked_add(len)?;
        buf.get(at..end)
    }

    fn read_c_strings(blob: &[u8], count: usize) -> Option<(Vec<String>, &[u8])> {
        let mut strings = Vec::with_capacity(count.min(blob.len()).min(MAX_PREALLOC));
        let mut rest = blob;
        for _ in 0..count {
            let end = memchr::memchr(0, rest)?;
            strings.push(String::from_utf8_lossy(&rest[..end]).into_owned());
            rest = &rest[end + 1..];
        }
        Some((strings, rest))
    }

    fn decode(block: &[u8]) -> Option<Val> {
        if block.len() < 4 || &block[1..4] != b"3VK" {
            return None;
        }
        match block[0] {
            5 => decode_v5(block),
            2..=4 => decode_earlier(block),
            _ => None,
        }
    }

    struct V5Reader<'b> {
        strings: Vec<String>,
        counts: &'b [u8],
        bytes: &'b [u8],
        ints: &'b [u8],
        eights: &'b [u8],
        side_ints: &'b [u8],
        side_eights: &'b [u8],
        kinds: &'b [u8],
        at: [usize; 7],
        nodes_left: usize,
    }

    const V5_COUNTS: usize = 0;
    const V5_BYTES: usize = 1;
    const V5_INTS: usize = 2;
    const V5_EIGHTS: usize = 3;
    const V5_SIDE_INTS: usize = 4;
    const V5_SIDE_EIGHTS: usize = 5;
    const V5_KINDS: usize = 6;

    impl<'b> V5Reader<'b> {
        fn next(&mut self, stream: usize, len: usize) -> Option<&'b [u8]> {
            let buf = [self.counts, self.bytes, self.ints, self.eights, self.side_ints, self.side_eights, self.kinds][stream];
            let at = self.at[stream];
            let slice = checked_slice(buf, at, len)?;
            self.at[stream] = at + len;
            Some(slice)
        }

        fn i32_from(&mut self, stream: usize) -> Option<i32> {
            let b = self.next(stream, 4)?;
            Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        fn u32_from(&mut self, stream: usize) -> Option<u32> {
            let b = self.next(stream, 4)?;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        fn eight_from(&mut self, stream: usize) -> Option<[u8; 8]> {
            let b = self.next(stream, 8)?;
            Some([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        }

        fn string(&mut self, stream: usize) -> Option<Option<String>> {
            let idx = self.i32_from(stream)?;
            if idx == -1 {
                return Some(None);
            }
            let idx = usize::try_from(idx).ok()?;
            self.strings.get(idx).cloned().map(Some)
        }

        fn next_kind(&mut self) -> Option<u8> {
            let raw = self.next(V5_KINDS, 1)?[0];
            if raw & MARK != 0 {
                let _mark = self.next(V5_KINDS, 1)?;
                Some(raw & !MARK)
            } else {
                Some(raw)
            }
        }

        fn value(&mut self, of: Option<u8>, side: bool, depth: usize) -> Option<Val> {
            if depth >= MAX_DEPTH || self.nodes_left == 0 {
                return None;
            }
            self.nodes_left -= 1;
            let of = match of {
                Some(of) => of,
                None => self.next_kind()?,
            };
            let int_stream = if side { V5_SIDE_INTS } else { V5_INTS };
            let eight_stream = if side { V5_SIDE_EIGHTS } else { V5_EIGHTS };
            let val = match of {
                kind::NULL | kind::TRUE | kind::FALSE => Val::Other,
                kind::INT_ZERO => Val::Int(0),
                kind::INT_ONE => Val::Int(1),
                kind::DOUBLE_ZERO => Val::Float(0.0),
                kind::DOUBLE_ONE => Val::Float(1.0),
                kind::BOOL => {
                    let _ = self.next(V5_BYTES, 1)?;
                    Val::Other
                }
                kind::INT64 => Val::Int(i64::from_le_bytes(self.eight_from(eight_stream)?)),
                kind::UINT64 => Val::Int(u64::from_le_bytes(self.eight_from(eight_stream)?) as i64),
                kind::DOUBLE => Val::Float(f64::from_le_bytes(self.eight_from(eight_stream)?)),
                kind::INT32 => Val::Int(i64::from(self.i32_from(int_stream)?)),
                kind::UINT32 => Val::Int(i64::from(self.u32_from(int_stream)?)),
                kind::STRING => match self.string(int_stream)? {
                    Some(s) => Val::Str(s),
                    None => Val::Other,
                },
                kind::ARRAY => {
                    let len = usize::try_from(self.i32_from(V5_INTS)?).ok()?;
                    let mut items = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        items.push(self.value(None, false, depth + 1)?);
                    }
                    Val::Array(items)
                }
                kind::OBJECT => {
                    let len = self.u32_from(V5_COUNTS)? as usize;
                    let mut members = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        let name = self.string(V5_INTS)??;
                        members.push((name, self.value(None, false, depth + 1)?));
                    }
                    Val::Object(members)
                }
                kind::LONG_ARRAY | kind::SHORT_ARRAY | kind::SIDE_ARRAY => {
                    let len = if of == kind::LONG_ARRAY {
                        usize::try_from(self.i32_from(V5_INTS)?).ok()?
                    } else {
                        usize::from(self.next(V5_BYTES, 1)?[0])
                    };
                    let item_kind = self.next_kind()?;
                    let item_side = of == kind::SIDE_ARRAY;
                    let mut items = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        items.push(self.value(Some(item_kind), item_side, depth + 1)?);
                    }
                    Val::Array(items)
                }
                _ => return None,
            };
            Some(val)
        }
    }

    fn decode_v5(block: &[u8]) -> Option<Val> {
        if block.len() < V5_HEADER {
            return None;
        }
        let mut nums = [0u32; 25];
        for (i, n) in nums.iter_mut().enumerate() {
            *n = u32_at(block, 20 + 4 * i)?;
        }
        let (first, second) = match nums[0] {
            UNPACKED => {
                if nums[14] != 0 || nums[16] != 0 {
                    return None;
                }
                let first_end = V5_HEADER.checked_add(nums[13] as usize)?;
                let second_end = first_end.checked_add(nums[15] as usize)?;
                (block.get(V5_HEADER..first_end)?.to_vec(), block.get(first_end..second_end)?.to_vec())
            }
            LZ4 => {
                let first_end = V5_HEADER.checked_add(nums[14] as usize)?;
                let second_end = first_end.checked_add(nums[16] as usize)?;
                let f = lz4::unpack(block.get(V5_HEADER..first_end)?, nums[13] as usize).ok()?;
                let s = lz4::unpack(block.get(first_end..second_end)?, nums[15] as usize).ok()?;
                (f, s)
            }
            _ => return None,
        };

        let string_bytes = nums[2] as usize;
        let blob = checked_slice(&first, 0, string_bytes)?;
        let ints_at = checked_align(string_bytes, 4)?;
        let first_ints_cnt = nums[3] as usize;
        if first_ints_cnt == 0 {
            return None;
        }
        let string_count = u32_at(&first, ints_at)? as usize;
        let (strings, _) = read_c_strings(blob, string_count)?;
        let side_ints_len = first_ints_cnt.checked_sub(1)?.checked_mul(4)?;
        let side_ints = checked_slice(&first, ints_at.checked_add(4)?, side_ints_len)?;
        let after_ints = ints_at.checked_add(first_ints_cnt.checked_mul(4)?)?;
        let side_eights_cnt = nums[4] as usize;
        let side_eights_at = if side_eights_cnt > 0 { checked_align(after_ints, 8)? } else { after_ints };
        let side_eights_len = side_eights_cnt.checked_mul(8)?;
        let side_eights = checked_slice(&first, side_eights_at, side_eights_len)?;
        if side_eights_at.checked_add(side_eights_len)? != first.len() {
            return None;
        }

        let mut at = 0usize;
        let counts_len = (nums[22] as usize).checked_mul(4)?;
        let counts = checked_slice(&second, at, counts_len)?;
        at = at.checked_add(counts_len)?;
        let bytes_len = nums[17] as usize;
        let bytes = checked_slice(&second, at, bytes_len)?;
        at = at.checked_add(bytes_len)?;
        let shorts_cnt = nums[18] as usize;
        if shorts_cnt > 0 {
            at = checked_align(at, 2)?.checked_add(shorts_cnt.checked_mul(2)?)?;
        }
        let ints_cnt = nums[19] as usize;
        let ints = if ints_cnt > 0 {
            at = checked_align(at, 4)?;
            let len = ints_cnt.checked_mul(4)?;
            let slice = checked_slice(&second, at, len)?;
            at = at.checked_add(len)?;
            slice
        } else {
            &[]
        };
        let eights_cnt = nums[20] as usize;
        let eights = if eights_cnt > 0 {
            at = checked_align(at, 8)?;
            let len = eights_cnt.checked_mul(8)?;
            let slice = checked_slice(&second, at, len)?;
            at = at.checked_add(len)?;
            slice
        } else {
            &[]
        };
        let kinds_len = nums[5] as usize;
        let kinds = checked_slice(&second, at, kinds_len)?;
        at = at.checked_add(kinds_len)?;
        if u32_at(&second, at)? != TRAILER || at.checked_add(4)? != second.len() {
            return None;
        }

        let nodes_left = first.len().saturating_add(second.len()).saturating_mul(16).max(65_536);
        let mut reader = V5Reader { strings, counts, bytes, ints, eights, side_ints, side_eights, kinds, at: [0; 7], nodes_left };
        reader.value(None, false, 0)
    }

    struct EarlierReader<'b> {
        strings: Vec<String>,
        bytes: &'b [u8],
        ints: &'b [u8],
        eights: &'b [u8],
        kinds: &'b [u8],
        at: [usize; 4],
        nodes_left: usize,
    }

    const E_BYTES: usize = 0;
    const E_INTS: usize = 1;
    const E_EIGHTS: usize = 2;
    const E_KINDS: usize = 3;

    impl<'b> EarlierReader<'b> {
        fn next(&mut self, stream: usize, len: usize) -> Option<&'b [u8]> {
            let buf = [self.bytes, self.ints, self.eights, self.kinds][stream];
            let at = self.at[stream];
            let slice = checked_slice(buf, at, len)?;
            self.at[stream] = at + len;
            Some(slice)
        }

        fn i32(&mut self) -> Option<i32> {
            let b = self.next(E_INTS, 4)?;
            Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        fn eight(&mut self) -> Option<[u8; 8]> {
            let b = self.next(E_EIGHTS, 8)?;
            Some([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        }

        fn string(&mut self) -> Option<Option<String>> {
            let idx = self.i32()?;
            if idx == -1 {
                return Some(None);
            }
            let idx = usize::try_from(idx).ok()?;
            self.strings.get(idx).cloned().map(Some)
        }

        fn next_kind(&mut self) -> Option<u8> {
            let raw = self.next(E_KINDS, 1)?[0];
            if raw & MARK != 0 {
                let _mark = self.next(E_KINDS, 1)?;
                Some(raw & !MARK)
            } else {
                Some(raw)
            }
        }

        fn value(&mut self, of: Option<u8>, depth: usize) -> Option<Val> {
            if depth >= MAX_DEPTH || self.nodes_left == 0 {
                return None;
            }
            self.nodes_left -= 1;
            let of = match of {
                Some(of) => of,
                None => self.next_kind()?,
            };
            let val = match of {
                kind::NULL | kind::TRUE | kind::FALSE => Val::Other,
                kind::INT_ZERO => Val::Int(0),
                kind::INT_ONE => Val::Int(1),
                kind::DOUBLE_ZERO => Val::Float(0.0),
                kind::DOUBLE_ONE => Val::Float(1.0),
                kind::BOOL => {
                    let _ = self.next(E_BYTES, 1)?;
                    Val::Other
                }
                kind::INT64 => Val::Int(i64::from_le_bytes(self.eight()?)),
                kind::UINT64 => Val::Int(u64::from_le_bytes(self.eight()?) as i64),
                kind::DOUBLE => Val::Float(f64::from_le_bytes(self.eight()?)),
                kind::INT32 => Val::Int(i64::from(self.i32()?)),
                kind::UINT32 => Val::Int(i64::from(self.i32()? as u32)),
                kind::STRING => match self.string()? {
                    Some(s) => Val::Str(s),
                    None => Val::Other,
                },
                kind::ARRAY => {
                    let len = usize::try_from(self.i32()?).ok()?;
                    let mut items = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        items.push(self.value(None, depth + 1)?);
                    }
                    Val::Array(items)
                }
                kind::OBJECT => {
                    let len = usize::try_from(self.i32()?).ok()?;
                    let mut members = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        let name = self.string()??;
                        members.push((name, self.value(None, depth + 1)?));
                    }
                    Val::Object(members)
                }
                kind::LONG_ARRAY | kind::SHORT_ARRAY => {
                    let len = if of == kind::LONG_ARRAY {
                        usize::try_from(self.i32()?).ok()?
                    } else {
                        usize::from(self.next(E_BYTES, 1)?[0])
                    };
                    let item_kind = self.next_kind()?;
                    let mut items = Vec::with_capacity(len.min(MAX_PREALLOC));
                    for _ in 0..len {
                        items.push(self.value(Some(item_kind), depth + 1)?);
                    }
                    Val::Array(items)
                }
                _ => return None,
            };
            Some(val)
        }
    }

    fn decode_earlier(block: &[u8]) -> Option<Val> {
        let ver = block[0];
        let header_len = if ver >= 4 { 72 } else { 64 };
        if block.len() < header_len {
            return None;
        }
        let compression = u32_at(block, 20)?;
        let bytes_cnt = u32_at(block, 28)? as usize;
        let ints_cnt = u32_at(block, 32)? as usize;
        let eights_cnt = u32_at(block, 36)? as usize;
        let sk_len = u32_at(block, 40)? as usize;
        let size = u32_at(block, 48)? as usize;
        let packed = u32_at(block, 52)? as usize;
        let blocks_cnt = u32_at(block, 56)?;
        if blocks_cnt != 0 {
            return None;
        }
        let twos = if ver >= 4 { u32_at(block, 64)? as usize } else { 0 };
        let payload = checked_slice(block, header_len, packed)?;
        let buf = match compression {
            UNPACKED => {
                if payload.len() != size {
                    return None;
                }
                payload.to_vec()
            }
            LZ4 => lz4::unpack(payload, size).ok()?,
            _ => return None,
        };

        let bytes = checked_slice(&buf, 0, bytes_cnt)?;
        let after_twos = if ver >= 4 && twos > 0 {
            checked_align(bytes_cnt, 2)?.checked_add(twos.checked_mul(2)?)?
        } else {
            bytes_cnt
        };
        let ints_at = checked_align(after_twos, 4)?;
        let ints = checked_slice(&buf, ints_at, ints_cnt.checked_mul(4)?)?;
        let eights_at = checked_align(ints_at.checked_add(ints.len())?, 8)?;
        let eights = checked_slice(&buf, eights_at, eights_cnt.checked_mul(8)?)?;
        let rest_at = eights_at.checked_add(eights.len())?;
        let rest = checked_slice(&buf, rest_at, sk_len)?;
        if u32_at(&buf, rest_at.checked_add(rest.len())?)? != TRAILER || rest_at.checked_add(rest.len())?.checked_add(4)? != buf.len() {
            return None;
        }

        let nodes_left = buf.len().saturating_mul(16).max(65_536);
        let mut reader = EarlierReader { strings: Vec::new(), bytes, ints, eights, kinds: &[], at: [0; 4], nodes_left };
        let str_count = usize::try_from(reader.i32()?).ok()?;
        let (strings, kinds) = read_c_strings(rest, str_count)?;
        reader.strings = strings;
        reader.kinds = kinds;
        reader.value(None, 0)
    }

    pub(super) fn vmdl_material_groups(data: &[u8]) -> Option<Vec<Vec<String>>> {
        let root = decode(data)?;
        let groups = root.get("m_materialGroups")?.as_array()?;
        if groups.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(groups.len());
        for group in groups {
            let mats = group
                .get("m_materials")
                .and_then(Val::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Val::as_str)
                        .map(super::normal)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            out.push(mats);
        }
        Some(out)
    }

    pub(super) fn vpcf_model_skins(data: &[u8]) -> Option<Vec<(String, Option<u32>)>> {
        let root = decode(data)?;
        let renderers = root.get("m_Renderers")?.as_array()?;
        let mut out = Vec::new();
        for renderer in renderers {
            if renderer.get("_class").and_then(Val::as_str) != Some("C_OP_RenderModels") {
                continue;
            }
            let skin = renderer.get("m_nSkin").and_then(Val::as_skin_u32);
            let Some(models) = renderer.get("m_ModelList").and_then(Val::as_array) else { continue };
            for item in models {
                if let Some(model) = item.get("m_model").and_then(Val::as_str) {
                    out.push((super::normal(model), skin));
                }
            }
        }
        Some(out)
    }
}

fn read_block_bytes<'p>(
    archive: &Archive,
    entry: &Entry,
    open: &OpenFiles,
    prefix: &'p [u8],
    full_size: usize,
    block: BlockInfo,
) -> Option<Cow<'p, [u8]>> {
    let end = block.end()?;
    if end <= prefix.len() {
        return Some(Cow::Borrowed(&prefix[block.start..end]));
    }
    if end <= full_size && block.len <= MAX_KV3_DATA_BYTES {
        return archive.read_entry_range_keeping_open(entry, open, block.start..end).ok().map(Cow::Owned);
    }
    None
}

fn read_entry_deps(
    archive: &Archive,
    entry: &Entry,
    open: &OpenFiles,
    path: &str,
    skin: Option<u32>,
) -> Option<Vec<CheckKey>> {
    let prefix = archive.read_entry_prefix_keeping_open(entry, open, RERL_PREFIX_BYTES).ok()?;
    let full_size = entry.size();
    let (parts, data_bytes): (Vec<String>, Option<Vec<u8>>) = match block_table(&prefix, WHAT) {
        Ok(blocks) => {
            let rerl = blocks.iter().rfind(|b| &b.name == b"RERL").copied();
            let parts = match rerl {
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
                        None => archive
                            .read_entry_range_keeping_open(entry, open, 0..full_size)
                            .ok()
                            .map(|file| references(&file).unwrap_or_default())?,
                    }
                }
            };
            let need_data = (path.ends_with(".vmdl") && skin.is_some())
                || (path.ends_with(".vpcf")
                    && parts.iter().any(|r| r.len() >= 5 && r.as_bytes()[r.len() - 5..].eq_ignore_ascii_case(b".vmdl")));
            let data_bytes = if need_data {
                blocks
                    .iter()
                    .rfind(|b| &b.name == b"DATA")
                    .copied()
                    .and_then(|block| read_block_bytes(archive, entry, open, &prefix, full_size, block))
                    .map(Cow::into_owned)
            } else {
                None
            };
            (parts, data_bytes)
        }
        Err(_) => {
            if prefix.len() == full_size {
                return Some(Vec::new());
            }
            let file = archive.read_entry_range_keeping_open(entry, open, 0..full_size).ok()?;
            let parts = references(&file).unwrap_or_default();
            let need_data = (path.ends_with(".vmdl") && skin.is_some())
                || (path.ends_with(".vpcf")
                    && parts.iter().any(|r| r.len() >= 5 && r.as_bytes()[r.len() - 5..].eq_ignore_ascii_case(b".vmdl")));
            let data_bytes = if need_data {
                find_block(&file, b"DATA", WHAT)
                    .ok()
                    .flatten()
                    .and_then(|block| block.end().and_then(|end| file.get(block.start..end)).map(<[u8]>::to_vec))
            } else {
                None
            };
            (parts, data_bytes)
        }
    };

    Some(resolve_deps(path, skin, parts, data_bytes.as_deref()))
}

fn resolve_deps(path: &str, skin: Option<u32>, parts: Vec<String>, data: Option<&[u8]>) -> Vec<CheckKey> {
    if path.ends_with(".vmdl")
        && let Some(skin_idx) = skin
        && let Some(data) = data
        && let Some(groups) = skin_kv3::vmdl_material_groups(data)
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
        for named in &parts {
            if named.eq_ignore_ascii_case(path) {
                continue;
            }
            let dep = normal_cow(named);
            if !CHECKED.iter().any(|ending| dep.ends_with(ending)) {
                continue;
            }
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
        data.and_then(skin_kv3::vpcf_model_skins).filter(|list| !list.is_empty())
    } else {
        None
    };

    let mut deps = Vec::with_capacity(parts.len());
    for named in parts {
        if named.eq_ignore_ascii_case(path) {
            continue;
        }
        let dep = normal_cow(&named);
        if !CHECKED.iter().any(|ending| dep.ends_with(ending)) {
            continue;
        }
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

fn stand_in_linear(archive: &Archive, compiled: &str) -> Option<(Entry, String)> {
    let (folders, file) = compiled.rsplit_once('/')?;
    let (name, ext) = file.rsplit_once('.')?;
    let wanted: Vec<&[u8]> = folders.split('/').map(str::as_bytes).collect();
    let (name_b, ext_b) = (name.as_bytes(), ext.as_bytes());
    let mut found: Option<Entry> = None;
    for entry in archive.entries() {
        let (dir, n, e) = archive.entry_parts(entry);
        if e.len() != ext_b.len() || n.len() != name_b.len() {
            continue;
        }
        if n.eq_ignore_ascii_case(name_b) && e.eq_ignore_ascii_case(ext_b) && one_folder_apart(dir, &wanted) {
            if found.is_some() {
                return None;
            }
            found = Some(*entry);
        }
    }
    found.map(|entry| (entry, archive.path_of(&entry)))
}

fn stand_in_indexed(archive: &Archive, index: &[(u64, u32)], compiled: &str) -> Option<(Entry, String)> {
    let (folders, file) = compiled.rsplit_once('/')?;
    let (name, ext) = file.rsplit_once('.')?;
    let wanted: Vec<&[u8]> = folders.split('/').map(str::as_bytes).collect();
    let (name_b, ext_b) = (name.as_bytes(), ext.as_bytes());
    let key = name_ext_hash(name_b, ext_b);
    let entries = archive.entries();
    let start = index.partition_point(|&(h, _)| h < key);
    let mut found: Option<Entry> = None;
    for &(h, idx) in &index[start..] {
        if h != key {
            break;
        }
        let entry = &entries[idx as usize];
        let (dir, n, e) = archive.entry_parts(entry);
        if e.len() == ext_b.len()
            && n.len() == name_b.len()
            && n.eq_ignore_ascii_case(name_b)
            && e.eq_ignore_ascii_case(ext_b)
            && one_folder_apart(dir, &wanted)
        {
            if found.is_some() {
                return None;
            }
            found = Some(*entry);
        }
    }
    found.map(|entry| (entry, archive.path_of(&entry)))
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
fn with_compiled<R>(path: &str, f: impl FnOnce(&str) -> R) -> R {
    const STACK_LEN: usize = 320;
    let total = path.len() + 2;
    if total <= STACK_LEN {
        let mut buf = [0u8; STACK_LEN];
        buf[..path.len()].copy_from_slice(path.as_bytes());
        buf[path.len()..total].copy_from_slice(b"_c");
        let text = std::str::from_utf8(&buf[..total]).expect("valid UTF-8 plus ASCII _c");
        f(text)
    } else {
        let owned = format!("{path}_c");
        f(&owned)
    }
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
    stand_ins: RefCell<BTreeMap<String, String>>,
    stand_in_misses: Cell<usize>,
    by_name: RefCell<Option<Vec<(u64, u32)>>>,
    open: OpenFiles,
}

enum Discovered {
    Missing,
    Leaf,
    Interior(Vec<CheckKey>),
}

impl<'a> Wholeness<'a> {
    pub fn new(archive: &'a Archive) -> Wholeness<'a> {
        let core = archive.dir_path().parent().map(|folder| CORE_ARCHIVE.iter().fold(folder.to_path_buf(), |path, part| path.join(part)));
        let core = core.filter(|path| path.is_file()).and_then(|path| Archive::open(&path).ok());
        Wholeness {
            archive,
            core,
            known: RefCell::new(FxHashMap::default()),
            waiting: RefCell::new(Vec::new()),
            waiting_at: RefCell::new(FxHashMap::default()),
            gone: RefCell::new(BTreeSet::new()),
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
            return stand_in_linear(self.archive, compiled);
        }
        let mut by_name = self.by_name.borrow_mut();
        let index = by_name.get_or_insert_with(|| build_stand_in_index(self.archive));
        stand_in_indexed(self.archive, index, compiled)
    }

    pub fn stand_ins(&self) -> Vec<(String, String)> {
        self.stand_ins.borrow().iter().map(|(named, there)| (named.clone(), there.clone())).collect()
    }

    fn find_entry(&self, compiled: &str) -> Option<(&Archive, Entry)> {
        find_entry_in(self.archive, self.core.as_ref(), compiled)
    }

    pub fn gone(&self) -> Vec<String> {
        self.gone.borrow().iter().cloned().collect()
    }

    pub fn is_whole(&self, path: &str) -> bool {
        self.check_with_skin(path, None)
    }

    pub fn check_with_skin(&self, path: &str, skin: Option<u32>) -> bool {
        let norm = normal_cow(path);
        let skin = skin_for_path(norm.as_ref(), skin);
        self.look(norm.as_ref(), skin).0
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

        let workers = std::thread::available_parallelism()
            .map_or(6, |n| n.get())
            .clamp(2, 8)
            .min(roots.len());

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
                                            stand_in_linear(main_archive, compiled)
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
                                    Some(deps) => {
                                        new_deps.extend(deps.iter().cloned());
                                        Discovered::Interior(deps)
                                    }
                                    None => Discovered::Missing,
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
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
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
            None => (false, None),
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
            self.find_entry(compiled).or_else(|| {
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
                Some(deps) => deps
                    .into_iter()
                    .map(|dep| self.look(&dep.path, dep.skin))
                    .fold((true, None), |(whole, first), (part, on)| (whole && part, first.into_iter().chain(on).min())),
                None => (false, None),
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
    use crate::vpk::{self, PackFile};

    pub(crate) fn compiled_file(named: &[&str]) -> Vec<u8> {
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
        file.extend_from_slice(b"RERL");
        push(&mut file, 40 - 20);
        push(&mut file, (8 + 16 * named.len() + paths.len()) as u32);
        file.extend_from_slice(b"DATA");
        push(&mut file, 0);
        push(&mut file, 0);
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
        file
    }

    #[test]
    fn a_compiled_file_says_which_files_it_names() {
        let file = compiled_file(&["particles/a/child.vpcf", "materials/a/smoke.vtex"]);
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
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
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
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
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
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();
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

        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();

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

    fn kv3_v5_like() -> Vec<u8> {
        let mut block = b"\x053VK".to_vec();
        block.extend_from_slice(&[7; 16]);
        block.extend_from_slice(&0u32.to_le_bytes());
        block.resize(120, 0);
        block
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
            kv3::write(&root, &kv3_v5_like()).unwrap()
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
            let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
            let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();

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

            let no_morph: Vec<PackFile<'_>> = files
                .iter()
                .filter(|(p, _)| p != "models/rosh/morph.vtex_c")
                .map(|(path, data)| PackFile { path, data })
                .collect();
            let archive_no_morph = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&no_morph).unwrap()).unwrap();
            let broken_morph = Wholeness::new(&archive_no_morph);
            assert!(!broken_morph.check_with_skin("models/rosh/babyroshan_alt.vmdl", Some(1)));
            assert_eq!(broken_morph.gone(), ["models/rosh/morph.vtex"]);
        }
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
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();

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
        let packed: Vec<PackFile<'_>> = files.iter().map(|(path, data)| PackFile { path, data }).collect();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&packed).unwrap()).unwrap();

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

        let without_targets: Vec<PackFile<'_>> = files
            .iter()
            .filter(|(p, _)| !p.starts_with("materials/models/heroes/mars/"))
            .map(|(path, data)| PackFile { path, data })
            .collect();
        let missing_archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), vpk::build(&without_targets).unwrap()).unwrap();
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

    fn build_multi_block_file(specs: &[(&[u8; 4], usize, &[u8])]) -> Vec<u8> {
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
    fn replace_block_keeps_redirect_references_working_after_middle_block_edit() {
        use crate::kv3::{self, Value, tests::{object, text}};
        let target = "models/heroes/tiny/tiny_01/tiny_01.vmdl";
        let alias = "models/dme_hr/tiny/tiny_01/tiny_01.vmdl";
        assert_eq!(target.len(), alias.len());

        let data_kv3 = kv3::write(&object(&[("m_refAnimIncludeModels", Value::Array(vec![text(target)]))]), &kv3_v5_like()).unwrap();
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
