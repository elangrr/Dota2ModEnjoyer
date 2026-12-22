use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::error::{Error, Result};
use crate::{fsutil, hash};

const MAGIC: u32 = 0x55AA_1234;
const EMBEDDED: u16 = 0x7FFF;
const ENTRY_LEN: usize = 18;
const TERMINATOR: u16 = 0xFFFF;
const OTHER_MD5_LEN: usize = 48;
const DATA_ALIGN: usize = 16;
const MAX_CHUNK: usize = 100 * 1024 * 1024;
const MD5_CHUNK: usize = 1024 * 1024;
const EMPTY_SLOT: u32 = u32::MAX;

static NEXT_ARCHIVE_ID: AtomicUsize = AtomicUsize::new(1);

pub struct Archive {
    id: usize,
    dir_path: PathBuf,
    source_modified: Option<std::time::SystemTime>,
    data: Vec<u8>,
    version: u32,
    header_len: usize,
    tree_len: usize,
    embedded_len: usize,
    archive_md5_len: usize,
    other_md5_len: usize,
    entries: Vec<Entry>,
    index: Vec<(u32, u32)>,
    model_dirs: std::sync::OnceLock<Vec<ModelDir>>,
}

pub(crate) type ModelRefs = std::sync::OnceLock<Vec<String>>;

struct ModelDir {
    first: usize,
    refs: Vec<ModelRefs>,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    ext: Text,
    dir: Text,
    name: Text,
    preload_at: u32,
    preload_len: u16,
    archive: u16,
    offset: u32,
    length: u32,
    crc: u32,
}

#[derive(Clone, Copy, Debug)]
struct Text {
    at: u32,
    len: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checksums {
    pub tree: bool,
    pub archive_section: bool,
    pub whole_file: bool,
}

impl Checksums {
    pub fn all_ok(&self) -> bool {
        self.tree && self.archive_section && self.whole_file
    }
}

impl Entry {
    pub fn size(&self) -> usize {
        self.preload_len as usize + self.length as usize
    }

    pub fn crc(&self) -> u32 {
        self.crc
    }

    pub fn is_embedded(&self) -> bool {
        self.archive == EMBEDDED
    }

    pub fn archive_index(&self) -> u16 {
        self.archive
    }

    pub fn offset(&self) -> u32 {
        self.offset
    }
}

impl Archive {
    pub fn dir_path(&self) -> &Path {
        &self.dir_path
    }

    pub fn open(dir_path: &Path) -> Result<Archive> {
        let modified = || std::fs::metadata(fsutil::long_path(dir_path).as_ref()).ok()?.modified().ok();
        let before = modified();
        let mut archive = Archive::from_bytes(dir_path.to_path_buf(), fsutil::read(dir_path)?)?;
        if before != modified() {
            return Err(Error::format("the archive", "the file changed while it was being read"));
        }
        archive.source_modified = before;
        Ok(archive)
    }

    pub(crate) fn matches_source(&self, path: &Path) -> bool {
        self.dir_path == path && self.source_modified.is_some()
            && std::fs::metadata(fsutil::long_path(path).as_ref()).is_ok_and(|meta|
                meta.len() == self.data.len() as u64 && meta.modified().ok() == self.source_modified)
    }

    pub fn from_bytes(dir_path: PathBuf, data: Vec<u8>) -> Result<Archive> {
        let what = dir_path.display().to_string();
        let bad = |detail: &str| Error::format(what.clone(), detail);

        if data.len() < 12 {
            return Err(bad("the file is too short to be a VPK"));
        }
        if u32_at(&data, 0) != MAGIC {
            return Err(bad("the file does not start with the VPK magic number"));
        }
        let version = u32_at(&data, 4);
        let tree_len = u32_at(&data, 8) as usize;
        let (header_len, sections) = match version {
            1 => (12, None),
            2 => {
                if data.len() < 28 {
                    return Err(bad("the version 2 header is cut short"));
                }
                let sizes = [
                    u32_at(&data, 12) as usize,
                    u32_at(&data, 16) as usize,
                    u32_at(&data, 20) as usize,
                ];
                (28, Some(sizes))
            }
            _ => return Err(bad(&format!("VPK version {version} is not supported"))),
        };
        let tree_end = header_len + tree_len;
        if tree_end > data.len() {
            return Err(bad("the file list runs past the end of the file"));
        }
        let [embedded_len, archive_md5_len, other_md5_len] =
            sections.unwrap_or([data.len() - tree_end, 0, 0]);

        let (entries, hashes) = parse_tree(&data, header_len, tree_end).ok_or_else(|| bad("the file list is damaged"))?;
        if entries.len() >= EMPTY_SLOT as usize {
            return Err(bad("the file list has too many entries"));
        }

        let index = build_index(&hashes);
        let id = NEXT_ARCHIVE_ID.fetch_add(1, Ordering::Relaxed);

        Ok(Archive {
            id,
            dir_path,
            source_modified: None,
            data,
            version,
            header_len,
            tree_len,
            embedded_len,
            archive_md5_len,
            other_md5_len,
            entries,
            index,
            model_dirs: Default::default(),
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn models_in(&self, accepts: impl Fn(&[u8]) -> bool) -> impl Iterator<Item = (&Entry, &ModelRefs)> {
        let dirs = self.model_dirs.get_or_init(|| {
            let mut dirs = Vec::new();
            let mut first = 0;
            for group in self.entries.chunk_by(|a, b| a.ext.at == b.ext.at && a.dir.at == b.dir.at) {
                if self.entry_parts(&group[0]).2.eq_ignore_ascii_case(b"vmdl_c") {
                    dirs.push(ModelDir { first, refs: (0..group.len()).map(|_| ModelRefs::new()).collect() });
                }
                first += group.len();
            }
            dirs
        });
        dirs.iter()
            .filter(move |dir| accepts(self.entry_parts(&self.entries[dir.first]).0))
            .flat_map(|dir| self.entries[dir.first..].iter().zip(&dir.refs))
    }

    pub fn path_of(&self, entry: &Entry) -> String {
        let (dir, name, ext) = (
            text(&self.data, entry.dir),
            text(&self.data, entry.name),
            text(&self.data, entry.ext),
        );
        let mut out = String::with_capacity(dir.len() + name.len() + ext.len() + 2);
        if !dir.is_empty() {
            out.push_str(&String::from_utf8_lossy(dir));
            out.push('/');
        }
        out.push_str(&String::from_utf8_lossy(name));
        if !ext.is_empty() {
            out.push('.');
            out.push_str(&String::from_utf8_lossy(ext));
        }
        out
    }

    pub fn named(&self, name: &str, ext: &str) -> Vec<String> {
        let (name, ext) = (name.as_bytes(), ext.as_bytes());
        let fits = |entry: &&Entry| same_part_ci(text(&self.data, entry.name), name) && same_part_ci(text(&self.data, entry.ext), ext);
        self.entries.iter().filter(fits).map(|entry| self.path_of(entry)).collect()
    }

    pub fn paths_in_dir(&self, dir_prefix: &str, ext: Option<&str>) -> Vec<String> {
        let prefix = dir_prefix.trim_matches(['/', '\\']).as_bytes();
        let ext = ext.map(str::as_bytes);
        let mut paths: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| {
                ext.is_none_or(|wanted| same_part_ci(text(&self.data, entry.ext), wanted))
                    && has_dir_prefix(text(&self.data, entry.dir), prefix)
            })
            .map(|entry| self.path_of(entry))
            .collect();
        paths.sort_unstable();
        paths
    }

    pub(crate) fn entry_parts(&self, entry: &Entry) -> (&[u8], &[u8], &[u8]) {
        (text(&self.data, entry.dir), text(&self.data, entry.name), text(&self.data, entry.ext))
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        if self.index.is_empty() {
            return None;
        }
        let (dir, name, ext) = split_path_slices(path);
        let wanted = fold_hash(hash_parts(dir, name, ext));
        let mask = self.index.len() - 1;
        let mut slot = hash_slot(wanted, mask);
        loop {
            let (h, idx) = self.index[slot];
            if idx == EMPTY_SLOT {
                return None;
            }
            if h == wanted {
                let e = &self.entries[idx as usize];
                if same_part_ci(text(&self.data, e.dir), dir)
                    && same_part_ci(text(&self.data, e.name), name)
                    && same_part_ci(text(&self.data, e.ext), ext)
                {
                    return Some(e);
                }
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn contains(&self, path: &str) -> bool {
        self.find(path).is_some()
    }

    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        self.find(path).map(|e| self.read_entry(e)).transpose()
    }

    pub fn read_entry(&self, entry: &Entry) -> Result<Vec<u8>> {
        self.read_entry_slice(entry, None, None)
    }

    pub fn read_keeping_open(&self, path: &str, kept: &OpenFiles) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.find(path) else { return Ok(None) };
        self.read_entry_slice(entry, Some(kept), None).map(Some)
    }

    pub fn read_prefix_keeping_open(&self, path: &str, kept: &OpenFiles, max_bytes: usize) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.find(path) else { return Ok(None) };
        self.read_entry_slice(entry, Some(kept), Some(max_bytes)).map(Some)
    }

    pub(crate) fn read_entry_prefix_keeping_open(&self, entry: &Entry, kept: &OpenFiles, max_bytes: usize) -> Result<Vec<u8>> {
        self.read_entry_slice(entry, Some(kept), Some(max_bytes))
    }

    pub(crate) fn read_entry_range_keeping_open(&self, entry: &Entry, kept: &OpenFiles, range: std::ops::Range<usize>) -> Result<Vec<u8>> {
        self.read_entry_range(entry, Some(kept), range, false)
    }

    fn read_entry_slice(&self, entry: &Entry, kept: Option<&OpenFiles>, max_bytes: Option<usize>) -> Result<Vec<u8>> {
        let what = || self.dir_path.display().to_string();
        let total = (entry.preload_len as usize)
            .checked_add(entry.length as usize)
            .ok_or_else(|| Error::format(what(), "a file is too large"))?;
        let wanted = max_bytes.map_or(total, |limit| total.min(limit));
        self.read_entry_range(entry, kept, 0..wanted, max_bytes.is_none())
    }

    fn read_entry_range(
        &self,
        entry: &Entry,
        kept: Option<&OpenFiles>,
        range: std::ops::Range<usize>,
        check_full_len: bool,
    ) -> Result<Vec<u8>> {
        let what = || self.dir_path.display().to_string();
        let preload_at = entry.preload_at as usize;
        let preload_len = entry.preload_len as usize;
        let length = entry.length as usize;
        let preload = preload_at
            .checked_add(preload_len)
            .and_then(|end| self.data.get(preload_at..end))
            .ok_or_else(|| Error::format(what(), "a file's preload data runs past the end of the file"))?;

        let total = preload_len.checked_add(length).ok_or_else(|| Error::format(what(), "a file is too large"))?;
        if range.start > range.end || range.end > total {
            return Err(Error::format(what(), "a file's data runs past the end of the file"));
        }
        let wanted = range.end - range.start;
        let pre_start = range.start.min(preload_len);
        let pre_end = range.end.min(preload_len);
        let take_preload = pre_end - pre_start;
        let data_start = range.start.saturating_sub(preload_len);
        let data_end = range.end.saturating_sub(preload_len);
        let take_data = data_end - data_start;

        if take_data == 0 {
            return Ok(preload[pre_start..pre_end].to_vec());
        }
        if entry.archive == EMBEDDED {
            let base = self.header_len + self.tree_len + entry.offset as usize;
            let needed = if check_full_len { length } else { data_end };
            let end_needed = base.checked_add(needed).ok_or_else(|| Error::format(what(), "a file's data runs past the end of the file"))?;
            if end_needed > self.data.len() {
                return Err(Error::format(what(), "a file's data runs past the end of the file"));
            }
            let mut out = Vec::with_capacity(wanted);
            out.extend_from_slice(&preload[pre_start..pre_end]);
            out.extend_from_slice(&self.data[base + data_start..base + data_end]);
            Ok(out)
        } else {
            let read_from_file = |file: &mut File, file_len: u64, chunk_for_err: Option<&Path>| -> Result<Vec<u8>> {
                let needed = if check_full_len { u64::from(entry.length) } else { data_end as u64 };
                let end = u64::from(entry.offset).checked_add(needed);
                if end.is_none_or(|end| end > file_len) {
                    return Err(Error::format(what(), "a file's data runs past the end of its numbered data file"));
                }
                let seek_to = u64::from(entry.offset) + data_start as u64;
                let mut out = Vec::with_capacity(wanted);
                out.extend_from_slice(&preload[pre_start..pre_end]);
                out.resize(wanted, 0);
                file.seek(SeekFrom::Start(seek_to))
                    .and_then(|_| file.read_exact(&mut out[take_preload..]))
                    .map_err(|e| {
                        let owned;
                        let err_path = match chunk_for_err {
                            Some(path) => path,
                            None => {
                                owned = self.chunk_path(entry.archive).unwrap_or_else(|_| self.dir_path.clone());
                                &owned
                            }
                        };
                        Error::io("read", err_path, e)
                    })?;
                Ok(out)
            };
            if let Some(kept) = kept {
                let key = (self.id, entry.archive);
                let mut open = kept.0.borrow_mut();
                if let Some((file, file_len)) = open.get_mut(&key) {
                    return read_from_file(file, *file_len, None);
                }
                let chunk = self.chunk_path(entry.archive)?;
                let io_chunk = fsutil::long_path(&chunk);
                let file = File::open(io_chunk.as_ref()).map_err(|e| Error::io("open", &chunk, e))?;
                let file_len = file.metadata().map_err(|e| Error::io("read", &chunk, e))?.len();
                let (file, file_len) = open.entry(key).or_insert((file, file_len));
                read_from_file(file, *file_len, Some(&chunk))
            } else {
                let chunk = self.chunk_path(entry.archive)?;
                let io_chunk = fsutil::long_path(&chunk);
                let mut file = File::open(io_chunk.as_ref()).map_err(|e| Error::io("open", &chunk, e))?;
                let file_len = file.metadata().map_err(|e| Error::io("read", &chunk, e))?.len();
                read_from_file(&mut file, file_len, Some(&chunk))
            }
        }
    }

    fn chunk_path(&self, index: u16) -> Result<PathBuf> {
        chunk_path_for(&self.dir_path, index)
    }

    pub fn verify_package(&self) -> Result<String> {
        let bad = |reason| Error::format("the mod package", reason);
        if !self.verify_checksums().is_some_and(|s| s.all_ok()) || !self.is_external_unsigned_package()
            || self.entries.is_empty() || !self.archive_md5_len.is_multiple_of(28)
            || self.header_len + self.tree_len + self.archive_md5_len + OTHER_MD5_LEN != self.data.len()
        {
            return Err(bad("the directory is damaged"));
        }
        let start = self.header_len + self.tree_len;
        let mut records = self.data[start..start + self.archive_md5_len].as_chunks::<28>().0.iter();
        let mut buffer = vec![0; MD5_CHUNK];
        let mut entries = self.entries.as_slice();
        let mut index = 0u16;
        while !entries.is_empty() {
            let count = entries.iter().take_while(|e| e.archive == index).count();
            if count == 0 || index >= EMBEDDED {
                return Err(bad("unexpected data file number"));
            }
            let (chunk, rest) = entries.split_at(count);
            entries = rest;
            let mut total = 0usize;
            for entry in chunk {
                if entry.preload_len != 0 || entry.offset as usize != total.next_multiple_of(DATA_ALIGN) {
                    return Err(bad("unexpected file offset"));
                }
                total = entry.offset as usize + entry.length as usize;
            }
            let path = self.chunk_path(index)?;
            let io = |e| Error::io("read", &path, e);
            let mut file = File::open(fsutil::long_path(&path).as_ref()).map_err(io)?;
            if file.metadata().map_err(io)?.len() != total as u64 {
                return Err(bad("wrong data file length"));
            }
            let mut pending = chunk.iter().peekable();
            let mut crc = crc32fast::Hasher::new();
            for offset in (0..total).step_by(MD5_CHUNK) {
                let len = MD5_CHUNK.min(total - offset);
                let bytes = &mut buffer[..len];
                let record = records.next().ok_or_else(|| bad("missing data checksum"))?;
                file.read_exact(bytes).map_err(io)?;
                if u32_at(record, 0) != u32::from(index) || u32_at(record, 4) as usize != offset
                    || u32_at(record, 8) as usize != len || hash::md5(bytes) != record[12..]
                {
                    return Err(Error::format(path.display().to_string(), format!("damaged data at byte {offset}")));
                }
                while let Some(entry) = pending.peek() {
                    let from = entry.offset as usize;
                    let end = from + entry.length as usize;
                    if from >= offset + len {
                        break;
                    }
                    crc.update(&bytes[from.saturating_sub(offset)..(end - offset).min(len)]);
                    if end > offset + len {
                        break;
                    }
                    if crc.finalize() != entry.crc {
                        return Err(bad("the contents of a file have changed"));
                    }
                    crc = crc32fast::Hasher::new();
                    pending.next();
                }
            }
            if pending.any(|e| e.length != 0 || e.crc != 0) {
                return Err(bad("missing file data"));
            }
            index += 1;
        }
        if records.next().is_some() {
            return Err(bad("unexpected data checksum"));
        }
        Ok(hash::hex_upper(&hash::md5(&self.data)))
    }

    pub fn is_external_unsigned_package(&self) -> bool {
        self.version == 2 && self.embedded_len == 0 && u32_at(&self.data, 24) == 0
    }

    pub fn verify_checksums(&self) -> Option<Checksums> {
        if self.version != 2 || self.other_md5_len != OTHER_MD5_LEN {
            return None;
        }
        let tree_start = self.header_len;
        let tree_end = tree_start + self.tree_len;
        let archive_start = tree_end.checked_add(self.embedded_len)?;
        let other = archive_start.checked_add(self.archive_md5_len)?;
        let stored = self.data.get(other..other.checked_add(OTHER_MD5_LEN)?)?;
        Some(Checksums {
            tree: hash::md5(&self.data[tree_start..tree_end]) == stored[..16],
            archive_section: hash::md5(&self.data[archive_start..other]) == stored[16..32],
            whole_file: hash::md5(&self.data[..other + 32]) == stored[32..],
        })
    }
}

pub struct PackFile<'a> {
    pub path: &'a str,
    pub data: &'a [u8],
}

pub type NewFile = (String, Vec<u8>);

fn chunk_path_for(dir_path: &Path, index: u16) -> Result<PathBuf> {
    let stem = dir_stem(dir_path).ok_or_else(|| {
        Error::format(
            dir_path.display().to_string(),
            "the file name does not end in _dir.vpk, so its numbered data files cannot be found",
        )
    })?;
    Ok(dir_path.with_file_name(format!("{stem}_{index:03}.vpk")))
}

fn dir_stem(dir_path: &Path) -> Option<&str> {
    let name = dir_path.file_name()?.to_str()?;
    let at = name.len().checked_sub("_dir.vpk".len())?;
    (name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case("_dir.vpk")).then(|| &name[..at])
}

pub fn package_is_complete(dir_path: &Path) -> bool {
    let io_dir = fsutil::long_path(dir_path);
    let Ok(mut file) = File::open(io_dir.as_ref()) else { return false };
    let Ok(dir_len) = file.metadata().map(|m| m.len()) else { return false };
    let mut head = [0u8; 28];
    if file.read_exact(&mut head[..12]).is_err() || u32_at(&head, 0) != MAGIC {
        return false;
    }
    let version = u32_at(&head, 4);
    let tree_len = u64::from(u32_at(&head, 8));
    match version {
        1 => {
            let Some(min_dir_len) = 12u64.checked_add(tree_len) else {
                return false;
            };
            dir_len >= min_dir_len
        }
        2 => {
            if file.read_exact(&mut head[12..28]).is_err() {
                return false;
            }
            let embedded_len = u64::from(u32_at(&head, 12));
            let archive_md5_len = u32_at(&head, 16) as usize;
            let other_md5_len = u64::from(u32_at(&head, 20)).max(OTHER_MD5_LEN as u64);
            let Some(min_dir_len) = 28u64
                .checked_add(tree_len)
                .and_then(|n| n.checked_add(embedded_len))
                .and_then(|n| n.checked_add(archive_md5_len as u64))
                .and_then(|n| n.checked_add(other_md5_len))
            else {
                return false;
            };
            if dir_len < min_dir_len {
                return false;
            }
            if embedded_len == 0 {
                let mut required: BTreeMap<u16, u64> = BTreeMap::new();
                required.insert(0, 0);
                if archive_md5_len > 0 {
                    if !archive_md5_len.is_multiple_of(28) || archive_md5_len > 16 * 1024 * 1024 {
                        return false;
                    }
                    if file.seek(SeekFrom::Start(28 + tree_len)).is_err() {
                        return false;
                    }
                    let mut md5_sec = vec![0u8; archive_md5_len];
                    if file.read_exact(&mut md5_sec).is_err() {
                        return false;
                    }
                    for record in md5_sec.as_chunks::<28>().0 {
                        let Ok(idx16) = u16::try_from(u32_at(record, 0)) else { return false };
                        let start = u64::from(u32_at(record, 4));
                        let len = u64::from(u32_at(record, 8));
                        let Some(end) = start.checked_add(len) else { return false };
                        let slot = required.entry(idx16).or_insert(0);
                        *slot = (*slot).max(end);
                    }
                }
                for (idx16, needed) in required {
                    let Ok(chunk) = chunk_path_for(dir_path, idx16) else { return false };
                    let io_chunk = fsutil::long_path(&chunk);
                    let Ok(meta) = std::fs::metadata(io_chunk.as_ref()) else { return false };
                    if !meta.is_file() || meta.len() < needed {
                        return false;
                    }
                }
            }
            true
        }
        _ => false,
    }
}

type Groups<'a> = BTreeMap<String, BTreeMap<String, BTreeMap<String, &'a [u8]>>>;

pub struct PreparedPackage<'a> {
    groups: Groups<'a>,
}

fn group_files<'a>(files: &[PackFile<'a>]) -> Result<Groups<'a>> {
    let bad = |detail: String| Error::format("the mod package", detail);
    let mut groups: Groups<'a> = BTreeMap::new();
    for file in files {
        let (dir, name, ext) = split_path(file.path);
        if name.is_empty() || file.path.contains('\0') {
            return Err(bad(format!("{:?} is not a usable file path", file.path)));
        }
        if u32::try_from(file.data.len()).is_err() {
            return Err(bad(format!("{:?} is larger than 4 GB", file.path)));
        }
        let names = groups.entry(ext).or_default().entry(dir).or_default();
        if names.insert(name, file.data).is_some() {
            return Err(bad(format!("{:?} is listed twice", file.path)));
        }
    }
    Ok(groups)
}

pub fn prepare<'a>(files: &[PackFile<'a>]) -> Result<PreparedPackage<'a>> {
    Ok(PreparedPackage { groups: group_files(files)? })
}

pub fn validate(files: &[PackFile<'_>]) -> Result<()> {
    prepare(files)?;
    Ok(())
}

pub fn build(files: &[PackFile<'_>]) -> Result<Vec<u8>> {
    let bad = |detail: String| Error::format("the mod package", detail);
    let groups = group_files(files)?;

    let total: usize = files.iter().map(|f| f.data.len()).sum();
    let total_u32 = u32::try_from(total).map_err(|_| bad("the files are larger than 4 GB in total".into()))?;

    let mut tree = Vec::new();
    let mut offset = 0u32;
    for (ext, dirs) in &groups {
        push_cstr(&mut tree, ext);
        for (dir, names) in dirs {
            push_cstr(&mut tree, dir);
            for (name, data) in names {
                push_cstr(&mut tree, name);
                tree.extend_from_slice(&hash::crc32(data).to_le_bytes());
                tree.extend_from_slice(&0u16.to_le_bytes());
                tree.extend_from_slice(&EMBEDDED.to_le_bytes());
                tree.extend_from_slice(&offset.to_le_bytes());
                tree.extend_from_slice(&(data.len() as u32).to_le_bytes());
                tree.extend_from_slice(&TERMINATOR.to_le_bytes());
                offset += data.len() as u32;
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);
    let tree_len = u32::try_from(tree.len()).map_err(|_| bad("the file list is too large".into()))?;

    let mut out = Vec::with_capacity(28 + tree.len() + total + OTHER_MD5_LEN);
    for field in [MAGIC, 2, tree_len, total_u32, 0, OTHER_MD5_LEN as u32, 0] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&tree);
    for names in groups.values().flat_map(|dirs| dirs.values()) {
        for data in names.values() {
            out.extend_from_slice(data);
        }
    }
    out.extend_from_slice(&hash::md5(&tree));
    out.extend_from_slice(&hash::md5(&[]));
    let whole = hash::md5(&out);
    out.extend_from_slice(&whole);
    Ok(out)
}

pub fn write_package(dir_path: &Path, files: &[PackFile<'_>]) -> Result<usize> {
    write_prepared(dir_path, &prepare(files)?)
}

pub fn write_prepared(dir_path: &Path, prepared: &PreparedPackage<'_>) -> Result<usize> {
    let bad = |detail: String| Error::format("the mod package", detail);
    let groups = &prepared.groups;
    chunk_path_for(dir_path, 0)?;

    let mut tree = Vec::new();
    let mut chunks: Vec<Vec<(u32, &[u8])>> = vec![Vec::new()];
    let mut archive_idx: u16 = 0;
    let mut offset: usize = 0;

    for (ext, dirs) in groups {
        push_cstr(&mut tree, ext);
        for (dir, names) in dirs {
            push_cstr(&mut tree, dir);
            for (name, data) in names {
                let mut aligned = offset.div_ceil(DATA_ALIGN) * DATA_ALIGN;
                let needs_new_chunk = !chunks[archive_idx as usize].is_empty()
                    && (aligned.saturating_add(data.len()) > MAX_CHUNK || u32::try_from(aligned.saturating_add(data.len())).is_err());
                if needs_new_chunk {
                    archive_idx = archive_idx
                        .checked_add(1)
                        .filter(|&next| next < EMBEDDED)
                        .ok_or_else(|| bad("the package would have too many numbered data files".into()))?;
                    chunks.push(Vec::new());
                    aligned = 0;
                }
                let end = aligned
                    .checked_add(data.len())
                    .filter(|&end| u32::try_from(end).is_ok())
                    .ok_or_else(|| bad("a file is too large for a VPK chunk".into()))?;

                push_cstr(&mut tree, name);
                tree.extend_from_slice(&hash::crc32(data).to_le_bytes());
                tree.extend_from_slice(&0u16.to_le_bytes());
                tree.extend_from_slice(&archive_idx.to_le_bytes());
                tree.extend_from_slice(&(aligned as u32).to_le_bytes());
                tree.extend_from_slice(&(data.len() as u32).to_le_bytes());
                tree.extend_from_slice(&TERMINATOR.to_le_bytes());

                chunks[archive_idx as usize].push((aligned as u32, data));
                offset = end;
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);
    let tree_len = u32::try_from(tree.len()).map_err(|_| bad("the file list is too large".into()))?;

    remove_staged_leftovers(dir_path);

    let mut staged_chunks: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(chunks.len());
    for index in 0..chunks.len() {
        let chunk_path = chunk_path_for(dir_path, index as u16)?;
        let staged = staged_path(&chunk_path);
        staged_chunks.push((staged, chunk_path));
    }

    let cleanup = |pairs: &[(PathBuf, PathBuf)]| {
        for (staged, _) in pairs {
            let _ = std::fs::remove_file(fsutil::long_path(staged).as_ref());
        }
    };

    let mut md5_tasks: Vec<(usize, usize, usize)> = Vec::new();
    for (index, entries) in chunks.iter().enumerate() {
        let chunk_len = entries.last().map_or(0, |&(aligned, data)| aligned as usize + data.len());
        let mut start = 0usize;
        while start < chunk_len {
            let end = (start + MD5_CHUNK).min(chunk_len);
            md5_tasks.push((index, start, end));
            start = end;
        }
    }

    let (write_result, digests) = write_chunks_and_hash(&chunks, &staged_chunks, &md5_tasks);
    let total_data_bytes = match write_result {
        Ok(total) => total,
        Err(err) => {
            cleanup(&staged_chunks);
            return Err(err);
        }
    };

    let mut archive_md5 = Vec::with_capacity(md5_tasks.len() * 28);
    for ((chunk_idx, start, end), digest) in md5_tasks.iter().zip(&digests) {
        push_archive_record(&mut archive_md5, *chunk_idx as u32, *start as u32, (*end - *start) as u32, digest);
    }

    let archive_md5_len = match u32::try_from(archive_md5.len()) {
        Ok(len) => len,
        Err(_) => {
            cleanup(&staged_chunks);
            return Err(bad("the archive checksum section is too large".into()));
        }
    };
    let mut out = Vec::with_capacity(28 + tree.len() + archive_md5.len() + OTHER_MD5_LEN);
    for field in [MAGIC, 2, tree_len, 0, archive_md5_len, OTHER_MD5_LEN as u32, 0] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&tree);
    out.extend_from_slice(&archive_md5);
    out.extend_from_slice(&hash::md5(&tree));
    out.extend_from_slice(&hash::md5(&archive_md5));
    let whole = hash::md5(&out);
    out.extend_from_slice(&whole);

    let dir_staged = staged_path(dir_path);
    if let Err(err) = write_staged_with(&dir_staged, |w| w.write_all(&out)) {
        cleanup(&staged_chunks);
        let _ = std::fs::remove_file(fsutil::long_path(&dir_staged).as_ref());
        return Err(err);
    }

    let dir_old = old_path(dir_path);
    let moved_old = match fsutil::rename_patiently(dir_path, &dir_old) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            cleanup(&staged_chunks);
            let _ = std::fs::remove_file(fsutil::long_path(&dir_staged).as_ref());
            return Err(Error::io("write", dir_path, err));
        }
    };

    for (staged, target) in &staged_chunks {
        if let Err(err) = fsutil::rename_patiently(staged, target) {
            cleanup(&staged_chunks);
            let _ = std::fs::remove_file(fsutil::long_path(&dir_staged).as_ref());
            return Err(Error::io("write", target, err));
        }
    }
    if let Err(err) = fsutil::rename_patiently(&dir_staged, dir_path) {
        let _ = std::fs::remove_file(fsutil::long_path(&dir_staged).as_ref());
        return Err(Error::io("write", dir_path, err));
    }

    if moved_old {
        let _ = fsutil::remove_file_patiently(&dir_old);
    }

    remove_stale_chunks(dir_path, chunks.len());
    Ok(out.len() + total_data_bytes)
}

fn hash_chunk_range(entries: &[(u32, &[u8])], block_start: usize, block_end: usize) -> [u8; 16] {
    let zeros = [0u8; DATA_ALIGN];
    let mut hasher = hash::StreamingMd5::new();
    let mut idx = entries.partition_point(|&(aligned, data)| aligned as usize + data.len() <= block_start);
    let mut pos = block_start;
    while pos < block_end && idx < entries.len() {
        let (aligned, data) = entries[idx];
        let aligned = aligned as usize;
        if pos < aligned {
            let mut pad = (aligned - pos).min(block_end - pos);
            while pad > 0 {
                let step = pad.min(zeros.len());
                hasher.update(&zeros[..step]);
                pos += step;
                pad -= step;
            }
            if pos >= block_end {
                break;
            }
        }
        let off = pos - aligned;
        let take = (data.len() - off).min(block_end - pos);
        if take > 0 {
            hasher.update(&data[off..off + take]);
            pos += take;
        }
        idx += 1;
    }
    hasher.finalize_reset()
}

fn write_chunks_and_hash(
    chunks: &[Vec<(u32, &[u8])>],
    staged_chunks: &[(PathBuf, PathBuf)],
    md5_tasks: &[(usize, usize, usize)],
) -> (Result<usize>, Vec<[u8; 16]>) {
    let write_all_chunks = || -> Result<usize> {
        let zeros = [0u8; DATA_ALIGN];
        let mut total = 0usize;
        for (entries, (staged, _)) in chunks.iter().zip(staged_chunks) {
            let written = write_staged_with(staged, |out| {
                let mut pos = 0usize;
                for &(aligned, data) in entries {
                    let pad = aligned as usize - pos;
                    if pad > 0 {
                        out.write_all(&zeros[..pad])?;
                        pos += pad;
                    }
                    out.write_all(data)?;
                    pos += data.len();
                }
                Ok(pos)
            })?;
            total += written;
        }
        Ok(total)
    };

    if md5_tasks.len() <= 2 {
        let write_res = write_all_chunks();
        let digests = if write_res.is_ok() {
            md5_tasks
                .iter()
                .map(|&(chunk_idx, start, end)| hash_chunk_range(&chunks[chunk_idx], start, end))
                .collect()
        } else {
            Vec::new()
        };
        return (write_res, digests);
    }

    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(2, 8)
        .min(md5_tasks.len());
    let next_task = AtomicUsize::new(0);
    let mut digests = vec![[0u8; 16]; md5_tasks.len()];

    let (write_res, partials) = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let next_ref = &next_task;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let task_idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if task_idx >= md5_tasks.len() {
                        break;
                    }
                    let (chunk_idx, start, end) = md5_tasks[task_idx];
                    local.push((task_idx, hash_chunk_range(&chunks[chunk_idx], start, end)));
                }
                local
            }));
        }

        let write_res = write_all_chunks();
        let mut main_local = Vec::new();
        if write_res.is_ok() {
            loop {
                let task_idx = next_task.fetch_add(1, Ordering::Relaxed);
                if task_idx >= md5_tasks.len() {
                    break;
                }
                let (chunk_idx, start, end) = md5_tasks[task_idx];
                main_local.push((task_idx, hash_chunk_range(&chunks[chunk_idx], start, end)));
            }
        } else {
            next_task.store(md5_tasks.len(), Ordering::Relaxed);
        }

        let mut partials = vec![main_local];
        for handle in handles {
            if let Ok(local) = handle.join() {
                partials.push(local);
            }
        }
        (write_res, partials)
    });

    if write_res.is_ok() {
        for local in partials {
            for (task_idx, digest) in local {
                digests[task_idx] = digest;
            }
        }
    }
    (write_res, digests)
}

fn staged_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".dme-new");
    path.with_file_name(name)
}

fn old_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".dme-old");
    path.with_file_name(name)
}

fn write_staged_with<T>(staged: &Path, mut write: impl FnMut(&mut std::io::BufWriter<File>) -> std::io::Result<T>) -> Result<T> {
    let io_staged = fsutil::long_path(staged);
    fsutil::patiently(|| {
        let file = File::create(io_staged.as_ref())?;
        let mut out = std::io::BufWriter::with_capacity(256 * 1024, file);
        let value = write(&mut out)?;
        out.flush()?;
        out.into_inner().map_err(std::io::IntoInnerError::into_error)?.sync_all()?;
        Ok(value)
    })
    .map_err(|e| Error::io("write", staged, e))
}

fn remove_staged_leftovers(dir_path: &Path) {
    let (Some(parent), Some(stem)) = (dir_path.parent(), dir_stem(dir_path)) else { return };
    let prefix = format!("{}_", stem.to_ascii_lowercase());
    let io_parent = fsutil::long_path(parent);
    let Ok(entries) = std::fs::read_dir(io_parent.as_ref()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let lower = name.to_ascii_lowercase();
        if lower.starts_with(&prefix) && (lower.ends_with(".vpk.dme-new") || lower.ends_with(".vpk.dme-old")) {
            let _ = fsutil::remove_file_patiently(&entry.path());
        }
    }
}

fn push_archive_record(out: &mut Vec<u8>, archive: u32, start: u32, len: u32, digest: &[u8; 16]) {
    out.extend_from_slice(&archive.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(digest);
}

fn remove_stale_chunks(dir_path: &Path, keep: usize) {
    let (Some(parent), Some(stem)) = (dir_path.parent(), dir_stem(dir_path)) else { return };
    let prefix = format!("{}_", stem.to_ascii_lowercase());
    let io_parent = fsutil::long_path(parent);
    let Ok(entries) = std::fs::read_dir(io_parent.as_ref()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let lower = name.to_ascii_lowercase();
        let Some(rest) = lower.strip_prefix(&prefix).and_then(|rest| rest.strip_suffix(".vpk")) else { continue };
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) && rest.parse::<usize>().is_ok_and(|n| n >= keep) {
            let _ = fsutil::remove_file_patiently(&entry.path());
        }
    }
}

fn push_cstr(tree: &mut Vec<u8>, part: &str) {
    tree.extend_from_slice(if part.is_empty() { b" " } else { part.as_bytes() });
    tree.push(0);
}

fn parse_tree(data: &[u8], tree_start: usize, tree_end: usize) -> Option<(Vec<Entry>, Vec<u32>)> {
    let mut pos = tree_start;
    let cstr = |pos: &mut usize| -> Option<Text> {
        let len = memchr::memchr(0, data.get(*pos..tree_end)?)?;
        let at = *pos;
        *pos += len + 1;
        Some(Text {
            at: u32::try_from(at).ok()?,
            len: u16::try_from(len).ok()?,
        })
    };

    let estimated = (tree_end - tree_start) / 52;
    let mut entries = Vec::with_capacity(estimated);
    let mut hashes = Vec::with_capacity(estimated);
    loop {
        let raw_ext = cstr(&mut pos)?;
        if raw_ext.len == 0 {
            return Some((entries, hashes));
        }
        let ext = blank_if_space(data, raw_ext);
        let ext_bytes = text(data, ext);
        loop {
            let raw_dir = cstr(&mut pos)?;
            if raw_dir.len == 0 {
                break;
            }
            let dir = blank_if_space(data, raw_dir);
            let dir_bytes = text(data, dir);
            let dir_hash = if dir_bytes.is_empty() {
                hash::FNV1A_OFFSET
            } else {
                hash::fnv1a_lower_byte(hash::fnv1a_lower_feed(hash::FNV1A_OFFSET, dir_bytes), b'/')
            };
            loop {
                let name = cstr(&mut pos)?;
                if name.len == 0 {
                    break;
                }
                let raw = data.get(pos..pos.checked_add(ENTRY_LEN)?)?;
                if pos + ENTRY_LEN > tree_end || u16_at(raw, 16) != TERMINATOR {
                    return None;
                }
                let preload_len = u16_at(raw, 4);
                let preload_at = pos + ENTRY_LEN;
                pos = preload_at + preload_len as usize;
                if pos > tree_end {
                    return None;
                }
                let mut h = hash::fnv1a_lower_feed(dir_hash, text(data, name));
                if !ext_bytes.is_empty() {
                    h = hash::fnv1a_lower_byte(h, b'.');
                    h = hash::fnv1a_lower_feed(h, ext_bytes);
                }
                hashes.push(fold_hash(h));
                entries.push(Entry {
                    ext,
                    dir,
                    name,
                    preload_at: u32::try_from(preload_at).ok()?,
                    preload_len,
                    archive: u16_at(raw, 6),
                    offset: u32_at(raw, 8),
                    length: u32_at(raw, 12),
                    crc: u32_at(raw, 0),
                });
            }
        }
    }
}

#[inline]
fn fold_hash(h: u64) -> u32 {
    (h ^ (h >> 32)) as u32
}

#[inline]
fn hash_slot(folded: u32, mask: usize) -> usize {
    (folded as usize) & mask
}

fn build_index(hashes: &[u32]) -> Vec<(u32, u32)> {
    if hashes.is_empty() {
        return Vec::new();
    }
    let cap = hashes.len().saturating_mul(2).max(16).next_power_of_two();
    let mask = cap - 1;
    let mut table = vec![(0u32, EMPTY_SLOT); cap];
    for (i, &h) in hashes.iter().enumerate() {
        let mut slot = hash_slot(h, mask);
        while table[slot].1 != EMPTY_SLOT {
            slot = (slot + 1) & mask;
        }
        table[slot] = (h, i as u32);
    }
    table
}

fn blank_if_space(data: &[u8], part: Text) -> Text {
    if text(data, part) == b" " {
        Text { at: part.at, len: 0 }
    } else {
        part
    }
}

fn text(data: &[u8], part: Text) -> &[u8] {
    &data[part.at as usize..part.at as usize + part.len as usize]
}

fn split_path_slices(path: &str) -> (&[u8], &[u8], &[u8]) {
    let bytes = path.as_bytes();
    let start = bytes.iter().position(|&b| b != b'/' && b != b'\\').unwrap_or(bytes.len());
    let bytes = &bytes[start..];
    let (dir, file) = match bytes.iter().rposition(|&b| b == b'/' || b == b'\\') {
        Some(at) => (&bytes[..at], &bytes[at + 1..]),
        None => (b"".as_slice(), bytes),
    };
    let (name, ext) = match file.iter().rposition(|&b| b == b'.') {
        Some(at) => (&file[..at], &file[at + 1..]),
        None => (file, b"".as_slice()),
    };
    (dir, name, ext)
}

fn split_path(path: &str) -> (String, String, String) {
    let (dir, name, ext) = split_path_slices(path);
    let norm = |part: &[u8]| String::from_utf8_lossy(part).replace('\\', "/").to_ascii_lowercase();
    (norm(dir), norm(name), norm(ext))
}

fn has_dir_prefix(stored_dir: &[u8], prefix: &[u8]) -> bool {
    if prefix.is_empty() {
        return true;
    }
    stored_dir.len() >= prefix.len()
        && same_part_ci(&stored_dir[..prefix.len()], prefix)
        && (stored_dir.len() == prefix.len() || matches!(stored_dir[prefix.len()], b'/' | b'\\'))
}

fn same_part_ci(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| fold(x) == fold(y))
}

fn fold(byte: u8) -> u8 {
    if byte == b'\\' { b'/' } else { byte.to_ascii_lowercase() }
}

fn hash_parts(dir: &[u8], name: &[u8], ext: &[u8]) -> u64 {
    let mut h = hash::FNV1A_OFFSET;
    if !dir.is_empty() {
        h = hash::fnv1a_lower_feed(h, dir);
        h = hash::fnv1a_lower_byte(h, b'/');
    }
    h = hash::fnv1a_lower_feed(h, name);
    if !ext.is_empty() {
        h = hash::fnv1a_lower_byte(h, b'.');
        h = hash::fnv1a_lower_feed(h, ext);
    }
    h
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[derive(Default)]
pub struct OpenFiles(RefCell<hash::FxHashMap<(usize, u16), (File, u64)>>);

impl OpenFiles {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        build(&[
            PackFile { path: "scripts/items/items_game.txt", data: b"hello items" },
            PackFile { path: "scripts/items/other.txt", data: b"" },
            PackFile { path: "models/a/b.vmdl_c", data: &[1, 2, 3, 4, 5] },
            PackFile { path: "rootfile.txt", data: b"at the root" },
            PackFile { path: "folder/noextension", data: b"no ext" },
        ])
        .unwrap()
    }

    fn open(bytes: Vec<u8>) -> Archive {
        Archive::from_bytes(PathBuf::from("test_dir.vpk"), bytes).unwrap()
    }

    #[test]
    fn what_is_written_reads_back() {
        let archive = open(sample());
        assert_eq!(archive.version(), 2);
        assert_eq!(archive.len(), 5);
        assert_eq!(archive.read("scripts/items/items_game.txt").unwrap().unwrap(), b"hello items");
        assert_eq!(archive.read("scripts/items/other.txt").unwrap().unwrap(), b"");
        assert_eq!(archive.read("models/a/b.vmdl_c").unwrap().unwrap(), [1, 2, 3, 4, 5]);
        assert_eq!(archive.read("rootfile.txt").unwrap().unwrap(), b"at the root");
        assert_eq!(archive.read("folder/noextension").unwrap().unwrap(), b"no ext");
        assert!(archive.read("scripts/items/missing.txt").unwrap().is_none());
        assert!(archive.read("items_game.txt").unwrap().is_none());
    }

    #[test]
    fn lookup_ignores_case_and_slash_direction() {
        let archive = open(sample());
        assert!(archive.contains("Scripts\\Items\\ITEMS_GAME.TXT"));
        assert!(archive.contains("/models/a/b.vmdl_c"));
        assert!(!archive.contains("models/a/b.vmdl"));
    }

    #[test]
    fn entries_report_path_size_and_crc() {
        let archive = open(sample());
        let entry = archive.find("models/a/b.vmdl_c").unwrap();
        assert_eq!(archive.path_of(entry), "models/a/b.vmdl_c");
        assert_eq!(entry.size(), 5);
        assert_eq!(entry.crc(), hash::crc32(&[1, 2, 3, 4, 5]));
        assert!(entry.is_embedded());

        let mut paths: Vec<String> = archive.entries().iter().map(|e| archive.path_of(e)).collect();
        paths.sort();
        assert_eq!(
            paths,
            ["folder/noextension", "models/a/b.vmdl_c", "rootfile.txt", "scripts/items/items_game.txt", "scripts/items/other.txt"]
        );
    }

    #[test]
    fn written_checksums_verify_and_notice_damage() {
        let bytes = sample();
        assert_eq!(open(bytes.clone()).verify_checksums().unwrap(), Checksums { tree: true, archive_section: true, whole_file: true });

        let mut damaged = bytes.clone();
        let at = damaged.len() - OTHER_MD5_LEN - 1;
        damaged[at] ^= 0xFF;
        assert_eq!(open(damaged).verify_checksums().unwrap(), Checksums { tree: true, archive_section: true, whole_file: false });
    }

    #[test]
    fn output_is_the_same_whatever_the_input_order() {
        let a = build(&[PackFile { path: "a/x.txt", data: b"1" }, PackFile { path: "b/y.txt", data: b"2" }]).unwrap();
        let b = build(&[PackFile { path: "b/y.txt", data: b"2" }, PackFile { path: "a/x.txt", data: b"1" }]).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn build_rejects_duplicates_and_empty_names() {
        assert!(build(&[PackFile { path: "a.txt", data: b"" }, PackFile { path: "A.TXT", data: b"" }]).is_err());
        assert!(build(&[PackFile { path: "folder/", data: b"" }]).is_err());
    }

    #[test]
    fn damaged_files_are_errors_not_panics() {
        let good = sample();
        for cut in [0, 4, 11, 12, 20, 27, 28, 40, good.len() / 2] {
            let _ = Archive::from_bytes(PathBuf::from("cut_dir.vpk"), good[..cut].to_vec());
        }
        let mut wrong_magic = good.clone();
        wrong_magic[0] = 0;
        assert!(Archive::from_bytes(PathBuf::from("x_dir.vpk"), wrong_magic).is_err());
        let mut huge_tree = good.clone();
        huge_tree[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Archive::from_bytes(PathBuf::from("x_dir.vpk"), huge_tree).is_err());
        let mut no_terminator = good.clone();
        let tree_end = 28 + u32_at(&good, 8) as usize;
        no_terminator[tree_end - 1] = b'x';
        assert!(Archive::from_bytes(PathBuf::from("x_dir.vpk"), no_terminator).is_err());
    }

    #[test]
    fn data_in_numbered_files_is_read_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut tree = Vec::new();
        for part in ["txt", "docs", "readme"] {
            tree.extend_from_slice(part.as_bytes());
            tree.push(0);
        }
        tree.extend_from_slice(&0u32.to_le_bytes());
        tree.extend_from_slice(&2u16.to_le_bytes());
        tree.extend_from_slice(&3u16.to_le_bytes());
        tree.extend_from_slice(&4u32.to_le_bytes());
        tree.extend_from_slice(&5u32.to_le_bytes());
        tree.extend_from_slice(&TERMINATOR.to_le_bytes());
        tree.extend_from_slice(b"PR");
        tree.extend_from_slice(&[0, 0, 0]);
        let mut bytes = Vec::new();
        for field in [MAGIC, 1, tree.len() as u32] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        bytes.extend_from_slice(&tree);

        let dir_path = dir.path().join("pak01_dir.vpk");
        std::fs::write(&dir_path, &bytes).unwrap();
        std::fs::write(dir.path().join("pak01_003.vpk"), b"....HELLO....").unwrap();

        let archive = Archive::open(&dir_path).unwrap();
        assert_eq!(archive.version(), 1);
        let entry = archive.find("docs/readme.txt").unwrap();
        assert!(!entry.is_embedded());
        assert_eq!(entry.archive_index(), 3);
        assert_eq!(archive.read_entry(entry).unwrap(), b"PRHELLO");
        assert!(archive.verify_checksums().is_none());
    }

    #[test]
    fn write_package_streams_aligned_numbered_data_files_with_archive_md5() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        let stale = dir.path().join("pak01_001.vpk");
        std::fs::write(&stale, b"stale chunk").unwrap();
        let big = vec![0xABu8; MD5_CHUNK + 37];
        let written = write_package(
            &dir_path,
            &[
                PackFile { path: "scripts/items/items_game.txt", data: b"hello items" },
                PackFile { path: "scripts/items/empty.txt", data: b"" },
                PackFile { path: "models/a/big.vmdl_c", data: &big },
                PackFile { path: "models/a/small.vmdl_c", data: &[1, 2, 3, 4, 5] },
            ],
        )
        .unwrap();

        let chunk_path = dir.path().join("pak01_000.vpk");
        assert!(package_is_complete(&dir_path));
        assert!(!stale.exists(), "higher-numbered chunks from an earlier package are cleaned up");
        assert_eq!(written as u64, std::fs::metadata(&dir_path).unwrap().len() + std::fs::metadata(&chunk_path).unwrap().len());

        let archive = Archive::open(&dir_path).unwrap();
        assert_eq!(archive.version(), 2);
        assert_eq!(archive.embedded_len, 0);
        assert_eq!(archive.archive_md5_len, 2 * 28, "1 MB record plus the remainder");
        archive.verify_package().unwrap();
        assert!(archive.verify_checksums().unwrap().all_ok());
        for entry in archive.entries() {
            assert!(!entry.is_embedded());
            assert_eq!(entry.archive_index(), 0);
            assert_eq!(entry.offset() as usize % DATA_ALIGN, 0, "every entry is 16-byte aligned");
        }
        assert_eq!(archive.read("scripts/items/items_game.txt").unwrap().unwrap(), b"hello items");
        assert_eq!(archive.read("scripts/items/empty.txt").unwrap().unwrap(), b"");
        assert_eq!(archive.read("models/a/big.vmdl_c").unwrap().unwrap(), big);
        assert_eq!(archive.read("models/a/small.vmdl_c").unwrap().unwrap(), [1, 2, 3, 4, 5]);

        let chunk_bytes = std::fs::read(&chunk_path).unwrap();
        let section_start = archive.header_len + archive.tree_len;
        let section = &archive.data[section_start..section_start + archive.archive_md5_len];
        for record in section.as_chunks::<28>().0 {
            let idx = u32_at(record, 0);
            let start = u32_at(record, 4) as usize;
            let count = u32_at(record, 8) as usize;
            assert_eq!(idx, 0);
            assert_eq!(hash::md5(&chunk_bytes[start..start + count]), record[12..28]);
        }

        std::fs::remove_file(&chunk_path).unwrap();
        assert!(!package_is_complete(&dir_path));
    }

    #[test]
    fn package_is_complete_checks_every_referenced_chunk() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        let tree = b"txt\0\0readme\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xFF\xFF\0\0\0";
        let mut archive_md5 = Vec::new();
        push_archive_record(&mut archive_md5, 0, 0, 1, &hash::md5(b"a"));
        push_archive_record(&mut archive_md5, 1, 0, 1, &hash::md5(b"b"));
        let mut out = Vec::new();
        for field in [MAGIC, 2, tree.len() as u32, 0, archive_md5.len() as u32, OTHER_MD5_LEN as u32, 0] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(tree);
        out.extend_from_slice(&archive_md5);
        out.extend_from_slice(&hash::md5(tree));
        out.extend_from_slice(&hash::md5(&archive_md5));
        let whole = hash::md5(&out);
        out.extend_from_slice(&whole);
        std::fs::write(&dir_path, &out).unwrap();
        std::fs::write(dir.path().join("pak01_000.vpk"), b"a").unwrap();
        assert!(!package_is_complete(&dir_path), "missing chunk 001 must fail completeness");
        std::fs::write(dir.path().join("pak01_001.vpk"), b"").unwrap();
        assert!(!package_is_complete(&dir_path), "truncated chunk 001 must fail completeness");
        std::fs::write(dir.path().join("pak01_001.vpk"), b"b").unwrap();
        assert!(package_is_complete(&dir_path));
    }

    #[test]
    fn remove_stale_chunks_cleans_any_digit_length_and_write_prepared_leaves_no_staged_files() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        let stale4 = dir.path().join("pak01_1000.vpk");
        let leftover = dir.path().join("pak01_000.vpk.dme-new");
        let leftover_old = dir.path().join("pak01_dir.vpk.dme-old");
        std::fs::write(&stale4, b"old").unwrap();
        std::fs::write(&leftover, b"leftover").unwrap();
        std::fs::write(&leftover_old, b"old dir").unwrap();
        let files = [PackFile { path: "a/b.txt", data: b"hello" }];
        let prepared = prepare(&files).unwrap();
        write_prepared(&dir_path, &prepared).unwrap();
        assert!(!stale4.exists(), "4-digit stale chunk is removed");
        assert!(!leftover.exists(), "staged leftover is cleaned up");
        assert!(!leftover_old.exists(), "old dir leftover is cleaned up");
        assert!(package_is_complete(&dir_path));
    }

    #[test]
    fn parallel_archive_md5_matches_chunk_bytes_across_several_megabytes() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        let part1: Vec<u8> = (0..(MD5_CHUNK + 13)).map(|i| (i * 31) as u8).collect();
        let part2: Vec<u8> = (0..(MD5_CHUNK * 2 + 7)).map(|i| (i * 17 + 3) as u8).collect();
        write_package(
            &dir_path,
            &[
                PackFile { path: "a/empty.bin", data: b"" },
                PackFile { path: "a/first.bin", data: &part1 },
                PackFile { path: "b/tiny.bin", data: b"123" },
                PackFile { path: "b/second.bin", data: &part2 },
            ],
        )
        .unwrap();

        let archive = Archive::open(&dir_path).unwrap();
        assert!(archive.verify_checksums().unwrap().all_ok());
        assert_eq!(archive.archive_md5_len, 4 * 28);
        let chunk_bytes = std::fs::read(dir.path().join("pak01_000.vpk")).unwrap();
        let section_start = archive.header_len + archive.tree_len;
        let section = &archive.data[section_start..section_start + archive.archive_md5_len];
        for record in section.as_chunks::<28>().0 {
            let start = u32_at(record, 4) as usize;
            let count = u32_at(record, 8) as usize;
            assert_eq!(hash::md5(&chunk_bytes[start..start + count]), record[12..28]);
        }

        let open = OpenFiles::default();
        let entry = archive.find("b/second.bin").unwrap();
        let mid = archive.read_entry_range_keeping_open(entry, &open, 100..250).unwrap();
        assert_eq!(mid, &part2[100..250]);
    }

    #[test]
    fn package_is_complete_rejects_truncated_dir_checksum_tail() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        write_package(&dir_path, &[PackFile { path: "a/b.txt", data: b"hello" }]).unwrap();
        assert!(package_is_complete(&dir_path));

        let mut bytes = std::fs::read(&dir_path).unwrap();
        bytes.pop();
        std::fs::write(&dir_path, &bytes).unwrap();
        assert!(!package_is_complete(&dir_path), "dir truncated inside OtherMD5Section must fail");
    }

    #[test]
    fn package_is_complete_rejects_corrupt_versions_and_truncated_v1_or_embedded_v2() {
        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");

        for bad_ver in [0u32, 3, 999] {
            let mut bytes = sample();
            bytes[4..8].copy_from_slice(&bad_ver.to_le_bytes());
            std::fs::write(&dir_path, &bytes).unwrap();
            assert!(!package_is_complete(&dir_path), "version {bad_ver} must fail completeness");
        }

        let embedded = sample();
        std::fs::write(&dir_path, &embedded).unwrap();
        assert!(package_is_complete(&dir_path), "complete embedded v2 package must pass");
        std::fs::write(&dir_path, &embedded[..embedded.len() - 1]).unwrap();
        assert!(!package_is_complete(&dir_path), "embedded v2 missing 1 byte of OtherMD5Section must fail");
        let tree_end = 28 + u32_at(&embedded, 8) as usize;
        std::fs::write(&dir_path, &embedded[..tree_end + 1]).unwrap();
        assert!(!package_is_complete(&dir_path), "embedded v2 truncated inside embedded file data must fail");

        let mut v1 = Vec::new();
        for field in [MAGIC, 1u32, 4u32] {
            v1.extend_from_slice(&field.to_le_bytes());
        }
        v1.extend_from_slice(&[0u8; 4]);
        std::fs::write(&dir_path, &v1).unwrap();
        assert!(package_is_complete(&dir_path), "complete v1 header + tree must pass");
        std::fs::write(&dir_path, &v1[..v1.len() - 1]).unwrap();
        assert!(!package_is_complete(&dir_path), "truncated v1 tree must fail");
    }

    #[cfg(windows)]
    #[test]
    fn interrupted_chunk_swap_moves_dir_aside_instead_of_leaving_stale_dir() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let dir_path = dir.path().join("pak01_dir.vpk");
        let chunk_path = dir.path().join("pak01_000.vpk");
        write_package(&dir_path, &[PackFile { path: "a/one.txt", data: b"version one" }]).unwrap();
        assert!(package_is_complete(&dir_path));

        const FILE_SHARE_READ: u32 = 1;
        let lock = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&chunk_path).unwrap();
        let failed = write_package(&dir_path, &[PackFile { path: "a/two.txt", data: b"version two longer payload" }]);
        drop(lock);

        assert!(failed.is_err());
        assert!(!dir_path.exists(), "existing pak01_dir.vpk must be moved aside before chunk swap");
        assert!(!package_is_complete(&dir_path), "interrupted commit must not report complete");
        assert!(old_path(&dir_path).exists(), "previous dir was moved to .dme-old");
        assert!(!staged_path(&chunk_path).exists(), "staged chunk was cleaned up");
        assert!(!staged_path(&dir_path).exists(), "staged dir was cleaned up");

        write_package(&dir_path, &[PackFile { path: "a/two.txt", data: b"version two longer payload" }]).unwrap();
        assert!(package_is_complete(&dir_path));
        assert!(!old_path(&dir_path).exists(), ".dme-old is deleted after new dir commits");
        let archive = Archive::open(&dir_path).unwrap();
        assert_eq!(archive.read("a/two.txt").unwrap().unwrap(), b"version two longer payload");
    }
}
