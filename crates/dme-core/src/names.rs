use crate::hash;
use crate::kv::{Cursor, CursorVal};

const EMPTY_BUCKET: u32 = u32::MAX;

#[derive(Default)]
pub struct Names {
    arena: String,
    entries: Vec<(u32, u32, u32, u32)>,
    buckets: Vec<(u64, u32)>,
}

impl Names {
    pub fn parse(bytes: &[u8]) -> Names {
        let mut names = Names::default();
        names.parse_into(bytes);
        names
    }

    pub fn parse_into(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self.entries.is_empty() {
            let est = (bytes.len() / 56).max(16);
            self.arena.reserve(bytes.len());
            self.entries.reserve(est);
            self.ensure_capacity(est);
        }
        let mut cursor = Cursor::new(bytes, "localization");
        let mut found_lang = false;
        let _ = cursor.read_document(|cursor, _, val| {
            if !found_lang && matches!(val, CursorVal::Block) {
                found_lang = true;
                let mut found_tokens = false;
                cursor.read_block(|cursor, key, val| {
                    if !found_tokens && key.eq_ignore_ascii_case(b"Tokens") && matches!(val, CursorVal::Block) {
                        found_tokens = true;
                        cursor.read_block(|_, tk, tv| {
                            if let CursorVal::Str(raw) = tv
                                && let Ok(key) = std::str::from_utf8(tk)
                            {
                                self.insert_raw(key, raw);
                            }
                            Ok(())
                        })?;
                    }
                    Ok(())
                })?;
            }
            Ok(())
        });
    }

    pub fn extend(&mut self, other: Names) {
        if other.entries.is_empty() {
            return;
        }
        if self.entries.is_empty() {
            *self = other;
            return;
        }
        for &(ks, kl, vs, vl) in &other.entries {
            let key = slice(&other.arena, ks, kl);
            let val = slice(&other.arena, vs, vl);
            self.insert_unescaped(key, val);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, token: &str) -> Option<&str> {
        if self.buckets.is_empty() {
            return None;
        }
        let key = token.strip_prefix('#').unwrap_or(token);
        let h = hash::fnv1a_lower(key.as_bytes());
        let mask = self.buckets.len() - 1;
        let mut slot = bucket_slot(h, mask);
        loop {
            let (bh, idx) = self.buckets[slot];
            if idx == EMPTY_BUCKET {
                return None;
            }
            if bh == h {
                let (ks, kl, vs, vl) = self.entries[idx as usize];
                let stored = slice(&self.arena, ks, kl);
                if stored.eq_ignore_ascii_case(key) {
                    return Some(slice(&self.arena, vs, vl));
                }
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn search(&self, part: &str) -> Vec<(&str, &str)> {
        let part = part.to_ascii_lowercase();
        let mut found: Vec<(&str, &str)> = self
            .entries
            .iter()
            .filter_map(|&(ks, kl, vs, vl)| {
                let token = slice(&self.arena, ks, kl);
                token.contains(&part).then(|| (token, slice(&self.arena, vs, vl)))
            })
            .collect();
        found.sort_unstable();
        found
    }

    fn insert_raw(&mut self, key: &str, raw_value: &[u8]) {
        let h = hash::fnv1a_lower(key.as_bytes());
        if self.contains_hashed(key, h) {
            return;
        }
        let Ok(k_start) = u32::try_from(self.arena.len()) else { return };
        hash::with_ascii_lower(key, |lower| self.arena.push_str(lower));
        let Ok(k_len) = u32::try_from(self.arena.len() - k_start as usize) else { return };
        let Ok(v_start) = u32::try_from(self.arena.len()) else { return };
        unescape_into(&mut self.arena, raw_value);
        let Ok(v_len) = u32::try_from(self.arena.len() - v_start as usize) else { return };
        self.push_entry(h, (k_start, k_len, v_start, v_len));
    }

    fn insert_unescaped(&mut self, key: &str, value: &str) {
        let h = hash::fnv1a_lower(key.as_bytes());
        if self.contains_hashed(key, h) {
            return;
        }
        let Ok(k_start) = u32::try_from(self.arena.len()) else { return };
        hash::with_ascii_lower(key, |lower| self.arena.push_str(lower));
        let Ok(k_len) = u32::try_from(self.arena.len() - k_start as usize) else { return };
        let Ok(v_start) = u32::try_from(self.arena.len()) else { return };
        self.arena.push_str(value);
        let Ok(v_len) = u32::try_from(self.arena.len() - v_start as usize) else { return };
        self.push_entry(h, (k_start, k_len, v_start, v_len));
    }

    fn contains_hashed(&self, key: &str, h: u64) -> bool {
        if self.buckets.is_empty() {
            return false;
        }
        let mask = self.buckets.len() - 1;
        let mut slot = bucket_slot(h, mask);
        loop {
            let (bh, idx) = self.buckets[slot];
            if idx == EMPTY_BUCKET {
                return false;
            }
            if bh == h {
                let (ks, kl, _, _) = self.entries[idx as usize];
                if slice(&self.arena, ks, kl).eq_ignore_ascii_case(key) {
                    return true;
                }
            }
            slot = (slot + 1) & mask;
        }
    }

    fn push_entry(&mut self, h: u64, span: (u32, u32, u32, u32)) {
        let Ok(idx) = u32::try_from(self.entries.len()) else { return };
        if idx == EMPTY_BUCKET {
            return;
        }
        self.ensure_capacity(self.entries.len() + 1);
        self.entries.push(span);
        let mask = self.buckets.len() - 1;
        let mut slot = bucket_slot(h, mask);
        while self.buckets[slot].1 != EMPTY_BUCKET {
            slot = (slot + 1) & mask;
        }
        self.buckets[slot] = (h, idx);
    }

    fn ensure_capacity(&mut self, needed_entries: usize) {
        let min_buckets = needed_entries.saturating_mul(2).max(16);
        if self.buckets.len() >= min_buckets {
            return;
        }
        let new_cap = min_buckets.next_power_of_two();
        let mask = new_cap - 1;
        let mut next = vec![(0u64, EMPTY_BUCKET); new_cap];
        for &(h, idx) in &self.buckets {
            if idx == EMPTY_BUCKET {
                continue;
            }
            let mut slot = bucket_slot(h, mask);
            while next[slot].1 != EMPTY_BUCKET {
                slot = (slot + 1) & mask;
            }
            next[slot] = (h, idx);
        }
        self.buckets = next;
    }
}

#[inline]
fn slice(arena: &str, start: u32, len: u32) -> &str {
    let start = start as usize;
    &arena[start..start + len as usize]
}

#[inline]
fn bucket_slot(h: u64, mask: usize) -> usize {
    ((h ^ (h >> 32)) as usize) & mask
}

fn unescape_into(out: &mut String, raw: &[u8]) {
    let text = String::from_utf8_lossy(raw);
    if memchr::memchr(b'\\', text.as_bytes()).is_none() {
        out.push_str(&text);
        return;
    }
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_names_up_by_token() {
        let file = "\u{feff}\"lang\"\r\n{\r\n\t\"Language\"\t\"English\"\r\n\t\"Tokens\"\r\n\t{\r\n\t\t\"DOTA_Set_Armor_of_the_Vanguard\"\t\"Armor of the Vanguard\"\r\n\t\t\"DOTA_Item_Quoted\"\t\"The \\\"Best\\\" Axe\"\r\n\t}\r\n}\r\n";
        let names = Names::parse(file.as_bytes());
        assert_eq!(names.len(), 2);
        assert_eq!(names.get("#DOTA_Set_Armor_of_the_Vanguard"), Some("Armor of the Vanguard"));
        assert_eq!(names.get("dota_set_armor_of_the_vanguard"), Some("Armor of the Vanguard"));
        assert_eq!(names.get("#DOTA_Item_Quoted"), Some("The \"Best\" Axe"));
        assert_eq!(names.get("#Missing"), None);
        assert_eq!(names.search("ITEM_q"), [("dota_item_quoted", "The \"Best\" Axe")]);
        assert_eq!(names.search("dota_").len(), 2);
        assert!(names.search("nothing").is_empty());
    }

    #[test]
    fn names_of_several_files_can_be_put_together() {
        let file = |tokens: &str| format!("\"lang\" {{ \"Tokens\" {{ {tokens} }} }}");
        let mut names = Names::parse(file("\"Item_A\" \"A\" \"Shared\" \"first\"").as_bytes());
        names.extend(Names::parse(file("\"Style_B\" \"B\" \"SHARED\" \"second\"").as_bytes()));
        names.parse_into(file("\"Style_C\" \"C\" \"SHARED\" \"third\"").as_bytes());
        assert_eq!(names.len(), 4);
        assert_eq!(names.get("#Style_B"), Some("B"));
        assert_eq!(names.get("#Style_C"), Some("C"));
        assert_eq!(names.get("#Shared"), Some("first"), "the name already there is kept");
    }

    #[test]
    fn unreadable_files_give_no_names() {
        assert!(Names::parse(b"").is_empty());
        assert!(Names::parse(b"\"lang\" { \"Language\" \"English\" }").is_empty());
        assert!(Names::parse(&[0xFF, 0x00, 0x7B]).is_empty());
    }

    #[test]
    fn growing_past_initial_bucket_table_preserves_every_token() {
        let mut body = String::from("\"lang\" { \"Tokens\" { ");
        for i in 0..200 {
            body.push_str(&format!("\"Token_{i}\" \"Value \\\"#{i}\\\"\" "));
        }
        body.push_str("} }");
        let names = Names::parse(body.as_bytes());
        assert_eq!(names.len(), 200);
        assert_eq!(names.get("#token_0"), Some("Value \"#0\""));
        assert_eq!(names.get("TOKEN_199"), Some("Value \"#199\""));
        assert_eq!(names.get("token_200"), None);
    }
}
