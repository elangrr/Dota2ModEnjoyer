use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

use md5::Md5;
use sha1::{Digest, Sha1};

#[derive(Default)]
pub(crate) struct FxHasher {
    hash: u64,
}

const FX_K: u64 = 0x517C_C1B7_2722_0A95;

impl FxHasher {
    #[inline]
    fn add_to_hash(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(FX_K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            self.add_to_hash(word);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let word = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            self.add_to_hash(u64::from(word));
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let word = u16::from_ne_bytes([bytes[0], bytes[1]]);
            self.add_to_hash(u64::from(word));
            bytes = &bytes[2..];
        }
        if let Some(&last) = bytes.first() {
            self.add_to_hash(u64::from(last));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add_to_hash(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add_to_hash(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add_to_hash(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add_to_hash(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add_to_hash(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct FxBuildHasher;

impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher;

    #[inline]
    fn build_hasher(&self) -> FxHasher {
        FxHasher::default()
    }
}

pub(crate) type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;
pub(crate) type FxHashSet<K> = HashSet<K, FxBuildHasher>;

pub(crate) const FNV1A_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01B3;

#[inline]
pub(crate) fn fnv1a_lower_byte(hash: u64, byte: u8) -> u64 {
    let folded = if byte == b'\\' { b'/' } else { byte.to_ascii_lowercase() };
    (hash ^ u64::from(folded)).wrapping_mul(FNV1A_PRIME)
}

#[inline]
pub(crate) fn fnv1a_lower_feed(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash = fnv1a_lower_byte(hash, byte);
    }
    hash
}

#[inline]
pub(crate) fn fnv1a_lower(bytes: &[u8]) -> u64 {
    fnv1a_lower_feed(FNV1A_OFFSET, bytes)
}

#[inline]
pub(crate) fn with_ascii_lower<R>(text: &str, f: impl FnOnce(&str) -> R) -> R {
    const STACK_LEN: usize = 256;
    if !text.bytes().any(|b| b.is_ascii_uppercase()) {
        return f(text);
    }
    if text.len() <= STACK_LEN {
        let mut buf = [0u8; STACK_LEN];
        for (dst, &src) in buf[..text.len()].iter_mut().zip(text.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        let lower = std::str::from_utf8(&buf[..text.len()]).expect("ASCII lowercasing preserves UTF-8");
        f(lower)
    } else {
        let lower = text.to_ascii_lowercase();
        f(&lower)
    }
}

pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&Md5::digest(data));
    out
}

#[derive(Default)]
pub struct StreamingMd5(Md5);

impl StreamingMd5 {
    pub fn new() -> Self {
        Self(Md5::new())
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finalize_reset(&mut self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out.copy_from_slice(&self.0.finalize_reset());
        out
    }
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex_upper(&Sha1::digest(data))
}

pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

pub fn signature_crc_hex(data: &[u8]) -> String {
    hex_upper(&crc32(data).to_le_bytes())
}

pub fn hex_upper(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0F) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(sha1_hex(b"abc"), "A9993E364706816ABA3E25717850C26C9CD0D89D");
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(hex_upper(&md5(b"")), "D41D8CD98F00B204E9800998ECF8427E");
    }

    #[test]
    fn signature_crc_is_little_endian() {
        assert_eq!(signature_crc_hex(b"123456789"), "2639F4CB");
    }

    #[test]
    fn fx_hash_map_and_fnv1a_lower_work_consistently() {
        let mut map: FxHashMap<String, usize> = FxHashMap::default();
        map.insert("alpha".to_string(), 1);
        map.insert("beta_longer_key_12345".to_string(), 2);
        assert_eq!(map.get("alpha"), Some(&1));
        assert_eq!(map.get("beta_longer_key_12345"), Some(&2));
        assert_eq!(map.get("missing"), None);

        assert_eq!(fnv1a_lower(b"Models\\Axe/Weapon.VMDL"), fnv1a_lower(b"models/axe/weapon.vmdl"));
        assert_eq!(
            fnv1a_lower_feed(fnv1a_lower_byte(fnv1a_lower(b"models/axe"), b'/'), b"weapon.vmdl"),
            fnv1a_lower(b"models/axe/weapon.vmdl")
        );
    }

    #[test]
    fn with_ascii_lower_handles_short_long_and_utf8_text() {
        assert_eq!(with_ascii_lower("already_lower", str::to_string), "already_lower");
        assert_eq!(with_ascii_lower("Mixed_Case_123", str::to_string), "mixed_case_123");
        assert_eq!(with_ascii_lower("Axe_\u{0410}\u{0431}_Head", str::to_string), "axe_\u{0410}\u{0431}_head");
        let long = "A".repeat(300);
        assert_eq!(with_ascii_lower(&long, |s| s.len()), 300);
        assert!(with_ascii_lower(&long, |s| s.bytes().all(|b| b == b'a')));
    }
}
