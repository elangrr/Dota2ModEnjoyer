use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crate::apply::Pick;
use crate::fsutil;
use crate::hash;
use crate::heroes::Attribute;

use super::{Catalog, Effect, Effects, Entry, Gap, Hero, Rarity, Set, Sharer, Slot, StyleEntry};

pub(super) const CATALOG_CACHE_VERSION: u32 = 3;
const CACHE_MAGIC: [u8; 4] = *b"DMEC";
const CACHE_SCHEMA_FINGERPRINT: u32 = schema_fingerprint(0x444D_4507, env!("CARGO_PKG_VERSION"));
const FIXED_HEADER_LEN: usize = 44;
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PREALLOC: usize = 65_536;

const POOL_EMPTY: u8 = 0;
const POOL_HERO: u8 = 1;
const POOL_COURIER: u8 = 2;
const POOL_CUSTOM: u8 = 3;

const PICK_HERO_NONE: u8 = 0;
const PICK_HERO_SAME: u8 = 1;
const PICK_HERO_OTHER: u8 = 2;

const ENTRY_HAS_PICTURE: u8 = 1 << 0;
const ENTRY_HAS_STYLES: u8 = 1 << 1;
const ENTRY_HAS_RARITY: u8 = 1 << 2;
const ENTRY_HAS_WORN_IN: u8 = 1 << 3;
const ENTRY_HAS_GAPS: u8 = 1 << 4;
const ENTRY_KNOWN_MASK: u8 =
    ENTRY_HAS_PICTURE | ENTRY_HAS_STYLES | ENTRY_HAS_RARITY | ENTRY_HAS_WORN_IN | ENTRY_HAS_GAPS;

const fn schema_fingerprint(base: u32, version: &str) -> u32 {
    let bytes = version.as_bytes();
    let mut h = 0x811C_9DC5u32 ^ base;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u32;
        h = h.wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
}

pub(super) fn archive_stamp(path: &Path) -> Option<(u64, u64, u32)> {
    let meta = std::fs::metadata(fsutil::long_path(path).as_ref()).ok()?;
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), mtime.as_secs(), mtime.subsec_nanos()))
}

fn cache_slug(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') { c } else { '_' }).collect()
}

pub(super) fn cache_path(cache_dir: &Path, build: &str, language: &str) -> PathBuf {
    cache_dir.join(format!("catalog_{}_{}_v{CATALOG_CACHE_VERSION}.bin", cache_slug(build), cache_slug(language)))
}

pub(super) fn read_cached(path: &Path, expected_build: &str, expected_lang: &str, expected_stamp: (u64, u64, u32)) -> Option<Catalog> {
    let io_path = fsutil::long_path(path);
    let file_len = std::fs::metadata(io_path.as_ref()).ok()?.len();
    if file_len < FIXED_HEADER_LEN as u64 || file_len > MAX_CACHE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(io_path.as_ref()).ok()?;
    decode_file(&bytes, expected_build, expected_lang, expected_stamp)
}

pub(super) fn write_cached(path: &Path, cache_dir: &Path, build: &str, language: &str, stamp: (u64, u64, u32), catalog: &Catalog) {
    let Some(bytes) = encode_file(build, language, stamp, catalog) else { return };
    let _ = fsutil::create_dir_all(cache_dir);
    if fsutil::write_atomic(path, &bytes).is_ok() {
        cleanup_stale_caches(cache_dir, path.file_name().and_then(|n| n.to_str()));
    }
}

pub fn clear_cache(cache_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(fsutil::long_path(cache_dir).as_ref()) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if is_catalog_cache_filename(name) && fsutil::remove_file_patiently(&entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn cleanup_stale_caches(cache_dir: &Path, keep_name: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(fsutil::long_path(cache_dir).as_ref()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if keep_name.is_some_and(|keep| keep.eq_ignore_ascii_case(name)) {
            continue;
        }
        if is_catalog_cache_filename(name) {
            let _ = fsutil::remove_file_patiently(&entry.path());
        }
    }
}

fn is_catalog_cache_filename(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("catalog_") else { return false };
    let Some(stem) = rest.strip_suffix(".bin").or_else(|| rest.strip_suffix(".json")) else {
        return false;
    };
    let Some((_, version)) = stem.rsplit_once("_v") else { return false };
    !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn encode_file(build: &str, language: &str, stamp: (u64, u64, u32), catalog: &Catalog) -> Option<Vec<u8>> {
    let build_len = u16::try_from(build.len()).ok()?;
    let lang_len = u16::try_from(language.len()).ok()?;
    let payload = encode_payload(catalog)?;
    let payload_len = u32::try_from(payload.len()).ok()?;
    let total = FIXED_HEADER_LEN.checked_add(build.len())?.checked_add(language.len())?.checked_add(payload.len())?;
    if total > MAX_CACHE_BYTES {
        return None;
    }
    let crc = hash::crc32(&payload);
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&CACHE_MAGIC);
    out.extend_from_slice(&CATALOG_CACHE_VERSION.to_le_bytes());
    out.extend_from_slice(&CACHE_SCHEMA_FINGERPRINT.to_le_bytes());
    out.extend_from_slice(&stamp.0.to_le_bytes());
    out.extend_from_slice(&stamp.1.to_le_bytes());
    out.extend_from_slice(&stamp.2.to_le_bytes());
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&build_len.to_le_bytes());
    out.extend_from_slice(&lang_len.to_le_bytes());
    out.extend_from_slice(build.as_bytes());
    out.extend_from_slice(language.as_bytes());
    out.extend_from_slice(&payload);
    Some(out)
}

pub(super) fn decode_file(bytes: &[u8], expected_build: &str, expected_lang: &str, expected_stamp: (u64, u64, u32)) -> Option<Catalog> {
    if bytes.len() < FIXED_HEADER_LEN || bytes.len() > MAX_CACHE_BYTES {
        return None;
    }
    let hdr: &[u8; FIXED_HEADER_LEN] = bytes[..FIXED_HEADER_LEN].try_into().ok()?;
    let (build_len, lang_len, payload_len, payload_crc) =
        parse_and_validate_header(hdr, expected_build, expected_lang, expected_stamp, bytes.len() as u64)?;
    let meta_end = FIXED_HEADER_LEN + build_len + lang_len;
    if &bytes[FIXED_HEADER_LEN..FIXED_HEADER_LEN + build_len] != expected_build.as_bytes()
        || &bytes[FIXED_HEADER_LEN + build_len..meta_end] != expected_lang.as_bytes()
    {
        return None;
    }
    let payload = bytes.get(meta_end..meta_end + payload_len)?;
    if hash::crc32(payload) != payload_crc {
        return None;
    }
    let mut catalog = decode_payload(payload)?;
    catalog.rebuild_indexes();
    Some(catalog)
}

fn parse_and_validate_header(
    hdr: &[u8; FIXED_HEADER_LEN],
    expected_build: &str,
    expected_lang: &str,
    expected_stamp: (u64, u64, u32),
    file_len: u64,
) -> Option<(usize, usize, usize, u32)> {
    if hdr[0..4] != CACHE_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(hdr[4..8].try_into().ok()?);
    let schema = u32::from_le_bytes(hdr[8..12].try_into().ok()?);
    let archive_len = u64::from_le_bytes(hdr[12..20].try_into().ok()?);
    let mtime_secs = u64::from_le_bytes(hdr[20..28].try_into().ok()?);
    let mtime_nanos = u32::from_le_bytes(hdr[28..32].try_into().ok()?);
    let payload_len = u32::from_le_bytes(hdr[32..36].try_into().ok()?) as usize;
    let payload_crc = u32::from_le_bytes(hdr[36..40].try_into().ok()?);
    let build_len = u16::from_le_bytes(hdr[40..42].try_into().ok()?) as usize;
    let lang_len = u16::from_le_bytes(hdr[42..44].try_into().ok()?) as usize;

    if version != CATALOG_CACHE_VERSION
        || schema != CACHE_SCHEMA_FINGERPRINT
        || (archive_len, mtime_secs, mtime_nanos) != expected_stamp
        || build_len != expected_build.len()
        || lang_len != expected_lang.len()
    {
        return None;
    }
    let expected_total = (FIXED_HEADER_LEN as u64)
        .checked_add(build_len as u64)?
        .checked_add(lang_len as u64)?
        .checked_add(payload_len as u64)?;
    if expected_total != file_len {
        return None;
    }
    Some((build_len, lang_len, payload_len, payload_crc))
}

fn encode_payload(catalog: &Catalog) -> Option<Vec<u8>> {
    let catalog_hero_pool = (!catalog.hero_effects.is_empty()).then(|| Effects::from(Arc::clone(&catalog.hero_effects)));
    let hero_pool = catalog_hero_pool.as_ref().or_else(|| {
        catalog
            .heroes
            .iter()
            .chain(&catalog.plain_heroes)
            .flat_map(|h| &h.slots)
            .find(|s| !s.effects.is_empty())
            .map(|s| &s.effects)
    });
    let courier_pool = catalog
        .world
        .iter()
        .find(|s| !s.effects.is_empty())
        .map(|s| &s.effects);

    let mut enc = Encoder::with_capacity(2 * 1024 * 1024);
    enc.write_effects_slice(hero_pool.map_or(&[], |p| p.as_ref()))?;
    enc.write_effects_slice(courier_pool.map_or(&[], |p| p.as_ref()))?;
    enc.write_u8(u8::from(!catalog.hero_effects.is_empty()));

    enc.write_slice(&catalog.heroes, |e, hero| e.write_hero(hero, hero_pool, courier_pool))?;
    enc.write_slice(&catalog.every_hero, |e, (id, name)| {
        e.write_str(id)?;
        e.write_str(name)
    })?;
    enc.write_slice(&catalog.plain_heroes, |e, hero| e.write_hero(hero, hero_pool, courier_pool))?;
    enc.write_slice(&catalog.world, |e, slot| e.write_slot(slot, hero_pool, courier_pool))?;
    enc.write_slice(&catalog.rarities, |e, rarity| {
        e.write_str(&rarity.id)?;
        e.write_str(&rarity.name)?;
        e.buf.extend_from_slice(&rarity.color);
        Some(())
    })?;
    enc.write_slice(&catalog.lost_files, |e, path| e.write_str(path))?;
    enc.write_slice(&catalog.moved_files, |e, (named, there)| {
        e.write_str(named)?;
        e.write_str(there)
    })?;
    enc.write_usize(catalog.english.len())?;
    for (k, v) in &catalog.english {
        enc.write_str(k)?;
        enc.write_str(v)?;
    }
    Some(enc.buf)
}

fn decode_payload(payload: &[u8]) -> Option<Catalog> {
    let mut dec = Decoder::new(payload);
    let hero_pool = Effects::from(dec.read_effects_vec()?);
    let courier_pool = Effects::from(dec.read_effects_vec()?);
    let has_hero_effects = match dec.read_u8()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let hero_effects = if has_hero_effects { Arc::clone(hero_pool.as_arc()) } else { Arc::from([]) };
    let empty_pool = Effects::empty();

    let heroes = dec.read_vec(|d| d.read_hero(&empty_pool, &hero_pool, &courier_pool))?;
    let every_hero = dec.read_vec(|d| Some((d.read_str()?, d.read_str()?)))?;
    let plain_heroes = dec.read_vec(|d| d.read_hero(&empty_pool, &hero_pool, &courier_pool))?;
    let world = dec.read_vec(|d| d.read_slot(&empty_pool, &hero_pool, &courier_pool))?;
    let rarities = dec.read_vec(|d| {
        let id = d.read_str()?;
        let name = d.read_str()?;
        let color_bytes = d.read_bytes(3)?;
        Some(Rarity { id, name, color: [color_bytes[0], color_bytes[1], color_bytes[2]] })
    })?;
    let lost_files = dec.read_vec(Decoder::read_str)?;
    let moved_files = dec.read_vec(|d| Some((d.read_str()?, d.read_str()?)))?;

    let english_len = dec.read_usize()?;
    let mut english = HashMap::with_capacity(english_len.min(dec.remaining() / 2).min(MAX_PREALLOC));
    for _ in 0..english_len {
        let k = dec.read_str()?;
        let v = dec.read_str()?;
        english.insert(k, v);
    }
    if dec.remaining() != 0 {
        return None;
    }

    Some(Catalog {
        heroes,
        every_hero,
        plain_heroes,
        world,
        rarities,
        hero_effects,
        lost_files,
        moved_files,
        english,
        hero_index: HashMap::new(),
        all_hero_order: Vec::new(),
    })
}

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn with_capacity(cap: usize) -> Self {
        Self { buf: Vec::with_capacity(cap) }
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    #[inline]
    fn write_varint(&mut self, mut value: u32) {
        if value < 0x80 {
            self.buf.push(value as u8);
            return;
        }
        while value >= 0x80 {
            self.buf.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) -> Option<()> {
        self.write_varint(u32::try_from(value).ok()?);
        Some(())
    }

    #[inline]
    fn write_str(&mut self, text: &str) -> Option<()> {
        self.write_usize(text.len())?;
        self.buf.extend_from_slice(text.as_bytes());
        Some(())
    }

    #[inline]
    fn write_opt_str(&mut self, text: Option<&str>) -> Option<()> {
        match text {
            None => self.write_varint(0),
            Some(s) => {
                let tagged = u32::try_from(s.len()).ok()?.checked_add(1)?;
                self.write_varint(tagged);
                self.buf.extend_from_slice(s.as_bytes());
            }
        }
        Some(())
    }

    #[inline]
    fn write_opt_usize(&mut self, value: Option<usize>) -> Option<()> {
        match value {
            None => self.write_varint(0),
            Some(v) => {
                let tagged = u32::try_from(v).ok()?.checked_add(1)?;
                self.write_varint(tagged);
            }
        }
        Some(())
    }

    #[inline]
    fn write_opt_u32(&mut self, value: Option<u32>) {
        match value {
            None => self.write_u8(0),
            Some(v) => {
                self.write_u8(1);
                self.write_varint(v);
            }
        }
    }

    #[inline]
    fn write_opt_rgb(&mut self, value: Option<[u8; 3]>) {
        match value {
            None => self.write_u8(0),
            Some(rgb) => {
                self.write_u8(1);
                self.buf.extend_from_slice(&rgb);
            }
        }
    }

    fn write_slice<T>(&mut self, slice: &[T], mut write_item: impl FnMut(&mut Self, &T) -> Option<()>) -> Option<()> {
        self.write_usize(slice.len())?;
        for item in slice {
            write_item(self, item)?;
        }
        Some(())
    }

    fn write_effects_slice(&mut self, effects: &[Effect]) -> Option<()> {
        self.write_slice(effects, |e, effect| {
            e.write_varint(effect.id);
            e.write_str(&effect.name)?;
            let flags = u8::from(effect.for_couriers) | (u8::from(effect.colorable) << 1);
            e.write_u8(flags);
            e.write_opt_rgb(effect.default_color);
            Some(())
        })
    }

    fn write_hero(&mut self, hero: &Hero, hero_pool: Option<&Effects>, courier_pool: Option<&Effects>) -> Option<()> {
        self.write_str(&hero.id)?;
        self.write_str(&hero.name)?;
        self.write_slice(&hero.aliases, |e, alias| e.write_str(alias))?;
        self.write_u8(match hero.attribute {
            None => 0,
            Some(Attribute::Strength) => 1,
            Some(Attribute::Agility) => 2,
            Some(Attribute::Intelligence) => 3,
            Some(Attribute::Universal) => 4,
        });
        self.write_opt_str(hero.picture.as_deref())?;
        self.write_slice(&hero.sets, |e, set| e.write_set(set, &hero.id))?;
        self.write_slice(&hero.slots, |e, slot| e.write_slot(slot, hero_pool, courier_pool))
    }

    fn write_set(&mut self, set: &Set, hero_id: &str) -> Option<()> {
        self.write_str(&set.key)?;
        self.write_str(&set.name)?;
        self.write_opt_str(set.picture.as_deref())?;
        self.write_slice(&set.pieces, |e, pick| e.write_pick(pick, hero_id))?;
        self.write_opt_usize(set.rarity)
    }

    fn write_pick(&mut self, pick: &Pick, hero_id: &str) -> Option<()> {
        match pick.hero.as_deref() {
            None => self.write_u8(PICK_HERO_NONE),
            Some(h) if h == hero_id => self.write_u8(PICK_HERO_SAME),
            Some(h) => {
                self.write_u8(PICK_HERO_OTHER);
                self.write_str(h)?;
            }
        }
        self.write_str(&pick.slot)?;
        self.write_str(&pick.item)?;
        self.write_varint(pick.style);
        self.write_opt_u32(pick.effect);
        Some(())
    }

    fn write_slot(&mut self, slot: &Slot, hero_pool: Option<&Effects>, courier_pool: Option<&Effects>) -> Option<()> {
        self.write_str(&slot.id)?;
        self.write_str(&slot.name)?;
        self.write_entry(&slot.default)?;
        self.write_slice(&slot.items, |e, entry| e.write_entry(entry))?;
        if slot.effects.is_empty() {
            self.write_u8(POOL_EMPTY);
        } else if hero_pool.is_some_and(|pool| slot.effects.ptr_eq(pool) || slot.effects == *pool) {
            self.write_u8(POOL_HERO);
        } else if courier_pool.is_some_and(|pool| slot.effects.ptr_eq(pool) || slot.effects == *pool) {
            self.write_u8(POOL_COURIER);
        } else {
            self.write_u8(POOL_CUSTOM);
            self.write_effects_slice(&slot.effects)?;
        }
        self.write_slice(&slot.shared_with, |e, sharer| {
            e.write_str(&sharer.id)?;
            e.write_str(&sharer.name)
        })
    }

    fn write_entry(&mut self, entry: &Entry) -> Option<()> {
        self.write_str(&entry.id)?;
        self.write_str(&entry.name)?;
        let mut mask = 0u8;
        if entry.picture.is_some() {
            mask |= ENTRY_HAS_PICTURE;
        }
        if !entry.styles.is_empty() {
            mask |= ENTRY_HAS_STYLES;
        }
        if entry.rarity.is_some() {
            mask |= ENTRY_HAS_RARITY;
        }
        if entry.worn_in.is_some() {
            mask |= ENTRY_HAS_WORN_IN;
        }
        if !entry.gaps.is_empty() {
            mask |= ENTRY_HAS_GAPS;
        }
        self.write_u8(mask);
        if let Some(picture) = &entry.picture {
            self.write_str(picture)?;
        }
        if !entry.styles.is_empty() {
            self.write_slice(&entry.styles, |e, style| {
                e.write_varint(style.index);
                e.write_str(&style.name)?;
                e.write_opt_str(style.picture.as_deref())?;
                e.write_opt_rgb(style.color);
                Some(())
            })?;
        }
        if let Some(rarity) = entry.rarity {
            self.write_usize(rarity)?;
        }
        if let Some(worn_in) = &entry.worn_in {
            self.write_str(worn_in)?;
        }
        if !entry.gaps.is_empty() {
            self.write_slice(&entry.gaps, |e, gap| {
                e.write_u8(match gap {
                    Gap::Files => 0,
                    Gap::ArcanaLevel => 1,
                    Gap::Checkered => 2,
                });
                Some(())
            })?;
        }
        Some(())
    }
}

struct Decoder<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self { src, pos: 0 }
    }

    #[inline]
    fn remaining(&self) -> usize {
        self.src.len() - self.pos
    }

    #[inline]
    fn read_u8(&mut self) -> Option<u8> {
        let &byte = self.src.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    #[inline]
    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.src.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    #[inline]
    fn read_varint(&mut self) -> Option<u32> {
        let first = self.read_u8()?;
        if first < 0x80 {
            return Some(u32::from(first));
        }
        let mut out = u32::from(first & 0x7F);
        let mut shift = 7u32;
        for _ in 1..5 {
            let byte = self.read_u8()?;
            if shift == 28 && byte > 0x0F {
                return None;
            }
            out |= u32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Some(out);
            }
            shift += 7;
        }
        None
    }

    #[inline]
    fn read_usize(&mut self) -> Option<usize> {
        Some(self.read_varint()? as usize)
    }

    #[inline]
    fn read_str(&mut self) -> Option<String> {
        let len = self.read_usize()?;
        let bytes = self.read_bytes(len)?;
        std::str::from_utf8(bytes).ok().map(str::to_string)
    }

    #[inline]
    fn read_opt_str(&mut self) -> Option<Option<String>> {
        let tagged = self.read_varint()?;
        if tagged == 0 {
            return Some(None);
        }
        let bytes = self.read_bytes((tagged - 1) as usize)?;
        std::str::from_utf8(bytes).ok().map(|s| Some(s.to_string()))
    }

    #[inline]
    fn read_opt_usize(&mut self) -> Option<Option<usize>> {
        let tagged = self.read_varint()?;
        Some(if tagged == 0 { None } else { Some((tagged - 1) as usize) })
    }

    #[inline]
    fn read_opt_u32(&mut self) -> Option<Option<u32>> {
        match self.read_u8()? {
            0 => Some(None),
            1 => Some(Some(self.read_varint()?)),
            _ => None,
        }
    }

    #[inline]
    fn read_opt_rgb(&mut self) -> Option<Option<[u8; 3]>> {
        match self.read_u8()? {
            0 => Some(None),
            1 => {
                let bytes = self.read_bytes(3)?;
                Some(Some([bytes[0], bytes[1], bytes[2]]))
            }
            _ => None,
        }
    }

    fn read_vec<T>(&mut self, mut read_item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.read_usize()?;
        let mut out = Vec::with_capacity(count.min(self.remaining()).min(MAX_PREALLOC));
        for _ in 0..count {
            out.push(read_item(self)?);
        }
        Some(out)
    }

    fn read_effects_vec(&mut self) -> Option<Vec<Effect>> {
        self.read_vec(|d| {
            let id = d.read_varint()?;
            let name = d.read_str()?;
            let flags = d.read_u8()?;
            if flags & !0x03 != 0 {
                return None;
            }
            let for_couriers = flags & 0x01 != 0;
            let colorable = flags & 0x02 != 0;
            let default_color = d.read_opt_rgb()?;
            Some(Effect { id, name, for_couriers, colorable, default_color })
        })
    }

    fn read_hero(&mut self, empty_pool: &Effects, hero_pool: &Effects, courier_pool: &Effects) -> Option<Hero> {
        let id = self.read_str()?;
        let name = self.read_str()?;
        let aliases = self.read_vec(Self::read_str)?;
        let attribute = match self.read_u8()? {
            0 => None,
            1 => Some(Attribute::Strength),
            2 => Some(Attribute::Agility),
            3 => Some(Attribute::Intelligence),
            4 => Some(Attribute::Universal),
            _ => return None,
        };
        let picture = self.read_opt_str()?;
        let sets = self.read_vec(|d| d.read_set(&id))?;
        let slots = self.read_vec(|d| d.read_slot(empty_pool, hero_pool, courier_pool))?;
        Some(Hero { id, name, aliases, attribute, picture, sets, slots })
    }

    fn read_set(&mut self, hero_id: &str) -> Option<Set> {
        let key = self.read_str()?;
        let name = self.read_str()?;
        let picture = self.read_opt_str()?;
        let pieces = self.read_vec(|d| d.read_pick(hero_id))?;
        let rarity = self.read_opt_usize()?;
        Some(Set { key, name, picture, pieces, rarity })
    }

    fn read_pick(&mut self, hero_id: &str) -> Option<Pick> {
        let hero = match self.read_u8()? {
            PICK_HERO_NONE => None,
            PICK_HERO_SAME => Some(hero_id.to_string()),
            PICK_HERO_OTHER => Some(self.read_str()?),
            _ => return None,
        };
        let slot = self.read_str()?;
        let item = self.read_str()?;
        let style = self.read_varint()?;
        let effect = self.read_opt_u32()?;
        Some(Pick { hero, slot, item, style, effect })
    }

    fn read_slot(&mut self, empty_pool: &Effects, hero_pool: &Effects, courier_pool: &Effects) -> Option<Slot> {
        let id = self.read_str()?;
        let name = self.read_str()?;
        let default = self.read_entry()?;
        let items = self.read_vec(Self::read_entry)?;
        let effects = match self.read_u8()? {
            POOL_EMPTY => empty_pool.clone(),
            POOL_HERO => hero_pool.clone(),
            POOL_COURIER => courier_pool.clone(),
            POOL_CUSTOM => Effects::from(self.read_effects_vec()?),
            _ => return None,
        };
        let shared_with = self.read_vec(|d| Some(Sharer { id: d.read_str()?, name: d.read_str()? }))?;
        Some(Slot { id, name, default, items, effects, shared_with })
    }

    fn read_entry(&mut self) -> Option<Entry> {
        let id = self.read_str()?;
        let name = self.read_str()?;
        let mask = self.read_u8()?;
        if mask & !ENTRY_KNOWN_MASK != 0 {
            return None;
        }
        let picture = if mask & ENTRY_HAS_PICTURE != 0 { Some(self.read_str()?) } else { None };
        let styles = if mask & ENTRY_HAS_STYLES != 0 {
            self.read_vec(|d| {
                let index = d.read_varint()?;
                let name = d.read_str()?;
                let picture = d.read_opt_str()?;
                let color = d.read_opt_rgb()?;
                Some(StyleEntry { index, name, picture, color })
            })?
        } else {
            Vec::new()
        };
        let rarity = if mask & ENTRY_HAS_RARITY != 0 { Some(self.read_usize()?) } else { None };
        let worn_in = if mask & ENTRY_HAS_WORN_IN != 0 { Some(self.read_str()?) } else { None };
        let gaps = if mask & ENTRY_HAS_GAPS != 0 {
            self.read_vec(|d| match d.read_u8()? {
                0 => Some(Gap::Files),
                1 => Some(Gap::ArcanaLevel),
                2 => Some(Gap::Checkered),
                _ => None,
            })?
        } else {
            Vec::new()
        };
        Some(Entry { id, name, picture, styles, rarity, worn_in, gaps })
    }
}
