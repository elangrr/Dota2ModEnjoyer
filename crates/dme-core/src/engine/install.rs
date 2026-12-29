use super::*;

#[cfg(windows)]
pub(super) struct Writer(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for Writer {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(windows))]
pub(super) struct Writer(#[allow(dead_code)] std::fs::File);

fn rename(from: &Path, to: &Path) -> Result<()> {
    fsutil::rename_patiently(from, to).map_err(|e| Error::io("rename", from, e))
}

fn present(path: &Path) -> Result<bool> {
    fsutil::long_path(path).try_exists().map_err(|e| Error::io("inspect", path, e))
}

fn kind(path: &Path) -> Result<Option<std::fs::FileType>> {
    match std::fs::symlink_metadata(fsutil::long_path(path).as_ref()) {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io("inspect", path, e)),
    }
}

fn loose_path(base: &Path, name: &str) -> Result<PathBuf> {
    let name = name.strip_prefix("itembuilds/").filter(|s| s.starts_with("default_") && s.ends_with(".txt")
        && !s.contains(['/', '\\', ':'])).ok_or_else(|| Error::Refused("Unexpected shop guide name.".into()))?;
    Ok(base.join("itembuilds").join(name))
}

fn is_unfinished_marker(name: &std::ffi::OsStr) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name.to_str().and_then(|n| n.strip_prefix("generation.")?.strip_suffix(".dme-tmp")?.split_once('.'))
        .is_some_and(|(process, count)| number(process) && number(count))
}

fn unless_damaged<T>(read: Result<T>) -> Result<Option<T>> {
    match read {
        Ok(found) => Ok(Some(found)),
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e @ Error::Io { .. }) => Err(e),
        Err(_) => Ok(None),
    }
}

fn is_recorded(folder: &Path, saved: &Saved) -> Result<bool> {
    let id = unless_damaged(Archive::open(&folder.join("pak01_dir.vpk")).and_then(|archive| archive.verify_package()))?;
    Ok(id.is_some_and(|id| id == saved.package_id))
}

pub(super) const GUIDES_FORMAT: &str = "v1:";

fn guides(folder: &Path, saved: &Saved) -> Result<Option<Vec<NewFile>>> {
    let index = folder.join("pak01_dir.vpk");
    let Some(bytes) = unless_damaged(fsutil::read(&index))? else { return Ok(None) };
    if crate::hash::hex_upper(&crate::hash::md5(&bytes)) != saved.package_id {
        return Ok(None);
    }
    let archive = Archive::from_bytes(index, bytes)?;
    let open = vpk::OpenFiles::default();
    let mut found = Vec::new();
    for entry in archive.entries() {
        let path = archive.path_of(entry);
        if !path.starts_with("itembuilds/") {
            continue;
        }
        match unless_damaged(archive.read_keeping_open(&path, &open))?.flatten() {
            Some(guide) if crate::hash::crc32(&guide) == entry.crc() => found.push((path, guide)),
            _ => return Ok(None),
        }
    }
    Ok(Some(found))
}

pub(super) fn verify(folder: &Path, shop: Option<&ShopBuilds>) -> Result<String> {
    let fingerprint = Archive::open(&folder.join("pak01_dir.vpk"))?.verify_package()?;
    if let Some(shop) = shop {
        for (name, bytes) in &shop.files {
            if fsutil::read(&loose_path(folder, name)?)? != *bytes {
                return Err(Error::format("shop guides", "a guide has changed"));
            }
        }
    } else if present(&folder.join("itembuilds"))? {
        return Err(Error::format("shop guides", "unexpected guides"));
    }
    Ok(fingerprint)
}

pub(super) fn check_saved(folder: &Path, saved: &Saved) -> bool {
    let Ok(archive) = Archive::open(&folder.join("pak01_dir.vpk")) else { return false };
    if !archive.verify_package().is_ok_and(|id| id == saved.package_id) {
        return false;
    }
    let mut guides = false;
    for entry in archive.entries() {
        let name = archive.path_of(entry);
        if !name.starts_with("itembuilds/") {
            continue;
        }
        guides = true;
        let Ok(path) = loose_path(folder, &name) else { return false };
        let (Ok(loose), Ok(packed)) = (fsutil::read(&path), archive.read_entry(entry)) else { return false };
        if loose != packed {
            return false;
        }
    }
    if guides { !saved.shop_builds_tag.is_empty() } else { saved.shop_builds_tag.is_empty() && !folder.join("itembuilds").exists() }
}

impl Engine {
    fn writer(&self) -> Result<Writer> {
        let root = self.dota.root();
        let busy = || Error::Refused("Another copy is changing Dota's files. Try again in a moment.".into());
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
            use windows_sys::Win32::System::Threading::CreateMutexW;
            let path = std::fs::canonicalize(fsutil::long_path(root).as_ref()).map_err(|e| Error::io("open", root, e))?;
            let key = crate::hash::sha1_hex(path.to_string_lossy().to_lowercase().as_bytes());
            let name: Vec<u16> = format!("Global\\DME-install-{key}\0").encode_utf16().collect();
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(Error::io("lock", root, std::io::Error::last_os_error()));
            }
            let guard = Writer(handle);
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                return Err(busy());
            }
            Ok(guard)
        }
        #[cfg(not(windows))]
        {
            let file = std::fs::File::open(root).map_err(|e| Error::io("open", root, e))?;
            file.try_lock().map_err(|_| busy())?;
            Ok(Writer(file))
        }
    }

    fn work(&self) -> PathBuf {
        self.dota.mod_dir().with_file_name("mod_enjoyer.dme-work")
    }

    fn recorded(&self) -> Result<Saved> {
        Ok(unless_damaged(fsutil::read_saved::<Saved>(&self.state_file()))?.flatten().unwrap_or_default())
    }

    pub(super) fn guides_to_keep(&self) -> Result<(Option<ShopBuilds>, Guides)> {
        let live = self.dota.mod_dir();
        let saved = self.recorded()?;
        let tag = saved.shop_builds_tag.clone();
        if tag.starts_with(GUIDES_FORMAT) && saved.is_for(&self.dota.version()?.build, self.read_pak01_dir_stamp()?)
            && let Some(files) = guides(&live, &saved)?
        {
            return Ok((Some(ShopBuilds { tag, files }), Guides::Kept));
        }
        let were_in = present(&live)? && (!tag.is_empty() || present(&live.join("itembuilds"))?);
        Ok((None, if were_in { Guides::TakenOut } else { Guides::NoneThere }))
    }

    pub(super) fn begin_write(&self) -> Result<Writer> {
        let guard = self.writer()?;
        self.check_not_running()?;
        self.check_not_busy()?;
        let work = self.work();
        let found = kind(&work)?;
        if found.is_some_and(|k| k.is_symlink()) {
            Self::remove_work(&work)?;
        } else if found.is_some() {
            let previous = work.join("previous");
            let live = self.dota.mod_dir();
            if let Some(found) = kind(&previous)? {
                let saved = self.recorded()?;
                let generation = work.join("generation");
                let finished = if present(&generation)? {
                    !saved.generation.is_empty() && fsutil::read(&generation)? == saved.generation.as_bytes()
                } else {
                    is_recorded(&live, &saved)?
                };
                if !present(&live)? || !finished {
                    if !found.is_dir() {
                        return Err(Error::Refused(format!(
                            "{} is a link or a file, not the folder the app keeps there. Nothing was changed. Move it somewhere else, then try again.",
                            previous.display())));
                    }
                    if present(&live)? {
                        rename(&live, &work.join("next"))?;
                    }
                    rename(&previous, &live)?;
                }
            }
            Self::clean_work(&work)?;
        }
        Ok(guard)
    }

    fn clean_work(work: &Path) -> Result<()> {
        for name in ["next", "previous"] {
            fsutil::remove_dir_all_if_exists(&work.join(name))?;
        }
        let generation = work.join("generation");
        if present(&generation)? {
            fsutil::remove_file_patiently(&generation).map_err(|e| Error::io("delete", &generation, e))?;
        }
        let inspect = |e| Error::io("inspect", work, e);
        for entry in fsutil::patiently(|| std::fs::read_dir(fsutil::long_path(work).as_ref())).map_err(inspect)? {
            let entry = entry.map_err(inspect)?;
            if is_unfinished_marker(&entry.file_name()) && entry.file_type().map_err(inspect)?.is_file() {
                fsutil::remove_file_patiently(&entry.path()).map_err(|e| Error::io("delete", &entry.path(), e))?;
            }
        }
        Self::remove_work(work)
    }

    fn remove_work(work: &Path) -> Result<()> {
        match fsutil::patiently(|| std::fs::remove_dir(fsutil::long_path(work).as_ref())) {
            Err(e) if e.kind() != std::io::ErrorKind::DirectoryNotEmpty => Err(Error::io("remove", work, e)),
            _ => Ok(()),
        }
    }

    pub(super) fn stage_and_commit(
        &self, package: &vpk::PreparedPackage<'_>, shop: Option<&ShopBuilds>, files: &GameFiles,
        signatures: &str, branch: &str, mut saved: Saved,
    ) -> Result<usize> {
        let work = self.work();
        let next = work.join("next");
        let previous = work.join("previous");
        let live = self.dota.mod_dir();
        let sig_path = self.dota.signatures();
        let branch_path = self.dota.gameinfo_branch();
        let original_sigs = fsutil::read(&sig_path)?;
        let original_branch = fsutil::read(&branch_path)?;
        if &self.read_game_files()? != files {
            return Err(Error::SteamBusy);
        }
        fsutil::create_dir_all(&work)?;
        saved.generation = format!("{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
        fsutil::write_atomic(&work.join("generation"), saved.generation.as_bytes())?;
        fsutil::create_dir_all(&next)?;
        let result = (|| {
            if let Some(shop) = shop {
                fsutil::create_dir_all(&next.join("itembuilds"))?;
                for (name, data) in &shop.files {
                    let path = loose_path(&next, name)?;
                    fsutil::patiently(|| std::fs::write(fsutil::long_path(&path).as_ref(), data))
                        .map_err(|e| Error::io("write", &path, e))?;
                }
            }
            let len = vpk::write_prepared(&next.join("pak01_dir.vpk"), package)?;
            saved.package_id = verify(&next, shop)?;
            self.check_not_running()?;
            self.check_not_busy()?;
            if self.dota.version()?.build != saved.game_build
                || self.pak01_dir_stamp() != (saved.pak01_dir_len, saved.pak01_dir_mtime)
                || fsutil::read(&sig_path)? != original_sigs || fsutil::read(&branch_path)? != original_branch
            {
                return Err(Error::SteamBusy);
            }
            self.back_up_originals(files, &saved.game_build)?;
            if present(&live)? {
                rename(&live, &previous)?;
            }
            rename(&next, &live)?;
            fsutil::write_atomic(&sig_path, signatures.as_bytes())?;
            fsutil::write_atomic(&branch_path, branch.as_bytes())?;
            self.save(&saved)?;
            Ok(len)
        })();
        if result.is_err() {
            self.check_not_running()?;
            self.check_not_busy()?;
            if !present(&next)? {
                for (path, before, after) in [(&branch_path, &original_branch, branch), (&sig_path, &original_sigs, signatures)] {
                    if before != after.as_bytes() && fsutil::read(path)? == after.as_bytes() {
                        fsutil::write_atomic(path, before)?;
                    }
                }
                rename(&live, &next)?;
            }
            if present(&previous)? {
                rename(&previous, &live)?;
            }
        }
        let _ = Self::clean_work(&work);
        result
    }
}
