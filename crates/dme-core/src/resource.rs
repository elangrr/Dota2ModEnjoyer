use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::error::{Error, Result};
use crate::vpk::{Archive, OpenFiles};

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

pub(crate) fn block_table(file: &[u8], what: &str) -> Result<Vec<BlockInfo>> {
    let cut_short = || Error::format(what, "the file is cut short");
    let blocks_at = 8usize.checked_add(read_u32(file, 8, what)?).ok_or_else(cut_short)?;
    let block_count = read_u32(file, 12, what)?.min(64);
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

pub fn references(file: &[u8]) -> Result<Vec<String>> {
    let cut_short = || Error::format(WHAT, "the file is cut short");
    let Some(rerl) = find_block(file, b"RERL", WHAT)? else { return Ok(Vec::new()) };
    let list = rerl.start;
    let entries = list.checked_add(read_u32(file, list, WHAT)?).ok_or_else(cut_short)?;
    let count = read_u32(file, list.checked_add(4).ok_or_else(cut_short)?, WHAT)?;
    let mut found = Vec::new();
    for index in 0..count.min(100_000) {
        let at = index.checked_mul(16).and_then(|off| entries.checked_add(off)).and_then(|e| e.checked_add(8)).ok_or_else(cut_short)?;
        let path_at = at.checked_add(read_u32(file, at, WHAT)?).ok_or_else(cut_short)?;
        let rest = file.get(path_at..).ok_or_else(cut_short)?;
        let path = &rest[..rest.iter().position(|&byte| byte == 0).ok_or_else(cut_short)?];
        found.push(String::from_utf8_lossy(path).into_owned());
    }
    Ok(found)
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
        let len = rest.iter().position(|&byte| byte == 0).ok_or_else(cut_short)?;
        let raw = std::str::from_utf8(&rest[..len]).unwrap_or("");
        if let Some(alias) = map.get(&normal(raw)) {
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

const RERL_PREFIX_BYTES: usize = 16 * 1024;

fn references_from_prefix(prefix: &[u8]) -> Option<Vec<String>> {
    let Some(rerl) = find_block(prefix, b"RERL", WHAT).ok()? else {
        return Some(Vec::new());
    };
    if rerl.end().is_some_and(|end| end <= prefix.len()) {
        references(prefix).ok()
    } else {
        None
    }
}

fn hash_lower(bytes: &[u8]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for &b in bytes {
        hash ^= b.to_ascii_lowercase() as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

type NameIndex = HashMap<(u64, u64), Vec<u32>>;

pub struct Wholeness<'a> {
    archive: &'a Archive,
    core: Option<Archive>,
    known: RefCell<HashMap<String, bool>>,
    waiting: RefCell<Vec<String>>,
    waiting_at: RefCell<HashMap<String, usize>>,
    gone: RefCell<BTreeSet<String>>,
    stand_ins: RefCell<BTreeMap<String, String>>,
    by_name: RefCell<Option<NameIndex>>,
    open: OpenFiles,
}

impl<'a> Wholeness<'a> {
    pub fn new(archive: &'a Archive) -> Wholeness<'a> {
        let core = archive.dir_path().parent().map(|folder| CORE_ARCHIVE.iter().fold(folder.to_path_buf(), |path, part| path.join(part)));
        let core = core.filter(|path| path.is_file()).and_then(|path| Archive::open(&path).ok());
        Wholeness {
            archive,
            core,
            known: RefCell::new(HashMap::new()),
            waiting: RefCell::new(Vec::new()),
            waiting_at: RefCell::new(HashMap::new()),
            gone: RefCell::new(BTreeSet::new()),
            stand_ins: RefCell::new(BTreeMap::new()),
            by_name: RefCell::new(None),
            open: OpenFiles::default(),
        }
    }

    fn stand_in(&self, compiled: &str) -> Option<String> {
        let (folders, file) = compiled.rsplit_once('/')?;
        let (name, ext) = file.rsplit_once('.')?;
        let wanted: Vec<&[u8]> = folders.split('/').map(str::as_bytes).collect();
        let one_folder_apart = |dir: &[u8]| {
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
        };
        let mut by_name = self.by_name.borrow_mut();
        let index = by_name.get_or_insert_with(|| {
            let entries = self.archive.entries();
            let mut map: NameIndex = HashMap::with_capacity(entries.len() / 2);
            for (idx, entry) in entries.iter().enumerate() {
                let (_, n, e) = self.archive.entry_parts(entry);
                map.entry((hash_lower(n), hash_lower(e))).or_default().push(idx as u32);
            }
            map
        });
        let (name_b, ext_b) = (name.as_bytes(), ext.as_bytes());
        let candidates = index.get(&(hash_lower(name_b), hash_lower(ext_b)))?;
        let entries = self.archive.entries();
        let mut near = candidates.iter().filter_map(|&idx| {
            let entry = &entries[idx as usize];
            let (dir, n, e) = self.archive.entry_parts(entry);
            (n.eq_ignore_ascii_case(name_b) && e.eq_ignore_ascii_case(ext_b) && one_folder_apart(dir))
                .then(|| self.archive.path_of(entry))
        });
        let found = near.next()?;
        near.next().is_none().then_some(found)
    }

    pub fn stand_ins(&self) -> Vec<(String, String)> {
        self.stand_ins.borrow().iter().map(|(named, there)| (named.clone(), there.clone())).collect()
    }

    fn find<'s, 'c>(&'s self, compiled: &'c str) -> Option<(&'s Archive, Cow<'c, str>)> {
        if self.archive.contains(compiled) {
            return Some((self.archive, Cow::Borrowed(compiled)));
        }
        if let Some(core) = self.core.as_ref().filter(|c| c.contains(compiled)) {
            return Some((core, Cow::Borrowed(compiled)));
        }
        let ui_path = format!("{INTERFACE_PICTURES}{compiled}");
        if self.archive.contains(&ui_path) {
            return Some((self.archive, Cow::Owned(ui_path)));
        }
        self.core.as_ref().filter(|c| c.contains(&ui_path)).map(|c| (c, Cow::Owned(ui_path)))
    }

    pub fn gone(&self) -> Vec<String> {
        self.gone.borrow().iter().cloned().collect()
    }

    pub fn is_whole(&self, path: &str) -> bool {
        self.look(&normal(path)).0
    }

    fn look(&self, path: &str) -> (bool, Option<usize>) {
        if !CHECKED.iter().any(|ending| path.ends_with(ending)) {
            return (true, None);
        }
        if let Some(&known) = self.known.borrow().get(path) {
            return (known, None);
        }
        if let Some(&place) = self.waiting_at.borrow().get(path) {
            return (true, Some(place));
        }
        let place = self.waiting.borrow().len();
        self.waiting.borrow_mut().push(path.to_string());
        self.waiting_at.borrow_mut().insert(path.to_string(), place);
        let compiled = format!("{path}_c");
        let found = self.find(&compiled).or_else(|| {
            let there = self.stand_in(&compiled)?;
            self.stand_ins.borrow_mut().insert(compiled.clone(), there.clone());
            Some((self.archive, Cow::Owned(there)))
        });
        let (whole, leans_on) = match found {
            None => {
                self.gone.borrow_mut().insert(path.to_string());
                (false, None)
            }
            Some(_) if !NAMING.iter().any(|ending| path.ends_with(ending)) => (true, None),
            Some((archive, at)) => {
                let parts = match archive.read_prefix_keeping_open(&at, &self.open, RERL_PREFIX_BYTES) {
                    Ok(Some(prefix)) => match references_from_prefix(&prefix) {
                        Some(parts) => Some(parts),
                        None => match archive.read_keeping_open(&at, &self.open) {
                            Ok(Some(file)) => Some(references(&file).unwrap_or_default()),
                            _ => None,
                        },
                    },
                    _ => None,
                };
                match parts {
                    Some(parts) => {
                        let answers = parts.iter().filter(|named| !named.eq_ignore_ascii_case(path)).map(|named| self.look(&normal(named)));
                        answers.fold((true, None), |(whole, first), (part, on)| (whole && part, first.into_iter().chain(on).min()))
                    }
                    None => (false, None),
                }
            }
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

pub fn normal(path: &str) -> String {
    let mut path = path.trim().replace('\\', "/").to_ascii_lowercase();
    while path.contains("//") {
        path = path.replace("//", "/");
    }
    path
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
        file.extend_from_slice(b"RERL");
        push(&mut file, 40 - 20);
        push(&mut file, 8 + 16 * named.len() as u32);
        file.extend_from_slice(b"DATA");
        push(&mut file, 0);
        push(&mut file, 0);
        push(&mut file, 8);
        push(&mut file, named.len() as u32);
        let paths_at = 48 + 16 * named.len();
        let mut paths = Vec::new();
        for (index, path) in named.iter().enumerate() {
            let entry = 48 + 16 * index;
            file.extend_from_slice(&(index as u64 + 1).to_le_bytes());
            push(&mut file, (paths_at + paths.len() - (entry + 8)) as u32);
            push(&mut file, 0);
            paths.extend_from_slice(path.as_bytes());
            paths.push(0);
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
}
