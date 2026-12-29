use std::borrow::Cow;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

const HELD_FOR: Duration = if cfg!(test) { Duration::from_millis(1200) } else { Duration::from_secs(5) };
const PAUSE: Duration = Duration::from_millis(200);

#[cfg(windows)]
const LONG_PATH_THRESHOLD: usize = 240;

#[cfg(windows)]
pub fn long_path(path: &Path) -> Cow<'_, Path> {
    if path.as_os_str().len() < LONG_PATH_THRESHOLD || !path.is_absolute() {
        return Cow::Borrowed(path);
    }
    extend_windows_path(path).map_or(Cow::Borrowed(path), Cow::Owned)
}

#[cfg(not(windows))]
pub fn long_path(path: &Path) -> Cow<'_, Path> {
    Cow::Borrowed(path)
}

#[cfg(windows)]
fn extend_windows_path(path: &Path) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    let mut components = path.components();
    let Component::Prefix(prefix) = components.next()? else { return None };
    let mut out = OsString::with_capacity(path.as_os_str().len() + 8);
    match prefix.kind() {
        Prefix::Verbatim(_) | Prefix::VerbatimUNC(..) | Prefix::VerbatimDisk(_) | Prefix::DeviceNS(_) => {
            return None;
        }
        Prefix::Disk(drive) => {
            out.push(format!(r"\\?\{}:", char::from(drive)));
        }
        Prefix::UNC(server, share) => {
            out.push(r"\\?\UNC\");
            out.push(server);
            out.push(r"\");
            out.push(share);
        }
    }
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for component in components {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(part) => parts.push(part),
            Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        out.push(r"\");
    } else {
        for part in parts {
            out.push(r"\");
            out.push(part);
        }
    }
    Some(PathBuf::from(out))
}

pub fn read_saved<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(long_path(path).as_ref()) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e|
            Error::format(path.display().to_string(), format!("{e}. Open the app to recover this file."))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io("read", path, e)),
    }
}

pub fn save_with_backup<T: serde::Serialize + serde::de::DeserializeOwned>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| Error::format("saved choices", e.to_string()))?;
    let backup = path.with_extension("previous.json");
    match fs::read(long_path(path).as_ref()) {
        Ok(previous) => {
            serde_json::from_slice::<T>(&previous).map_err(|e| Error::format(path.display().to_string(), e.to_string()))?;
            if previous == bytes {
                return Ok(());
            }
            write_atomic(&backup, &previous)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            write_atomic(&backup, &bytes)?;
        }
        Err(e) => return Err(Error::io("read", path, e)),
    }
    write_atomic(path, &bytes)
}

pub fn recover_saved<T: serde::Serialize + serde::de::DeserializeOwned + Default>(path: &Path, previous: bool) -> Result<()> {
    let damaged = read(path)?;
    if serde_json::from_slice::<T>(&damaged).is_ok() {
        return Ok(());
    }
    let value = if previous {
        read_saved::<T>(&path.with_extension("previous.json"))?
            .ok_or_else(|| Error::Refused("The previous copy is missing.".into()))?
    } else {
        T::default()
    };
    let bytes = serde_json::to_vec_pretty(&value).map_err(|e| Error::format("saved choices", e.to_string()))?;
    let copy = path.with_extension(format!("damaged-{}.json", crate::hash::sha1_hex(&damaged)));
    write_atomic(&copy, &damaged)?;
    if read(path)? != damaged {
        return Err(Error::Refused("The file changed. Try again.".into()));
    }
    write_atomic(path, &bytes)
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(long_path(path).as_ref()).map_err(|e| Error::io("read", path, e))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = temp_sibling(path);
    let tmp_io = long_path(&tmp);
    let written = patiently(|| {
        let mut file = clearing_readonly(|| File::create(tmp_io.as_ref()), || clear_readonly_io(tmp_io.as_ref()))?;
        file.write_all(bytes)?;
        file.sync_all()
    })
    .and_then(|()| rename_patiently(&tmp, path));
    if written.is_err() {
        let _ = remove_file_patiently(&tmp);
    }
    written.map_err(|e| Error::io("write", path, e))
}

fn temp_sibling(path: &Path) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{}.dme-tmp", std::process::id(), seq));
    path.with_file_name(name)
}

pub fn create_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(long_path(path).as_ref()).map_err(|e| Error::io("create folder", path, e))
}

pub fn remove_dir_all_if_exists(path: &Path) -> Result<bool> {
    let target = long_path(path);
    match patiently(|| clearing_readonly(|| fs::remove_dir_all(target.as_ref()), || clear_readonly_recursive(target.as_ref()))) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io("delete folder", path, e)),
    }
}

pub(crate) fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    let from_io = long_path(from);
    let to_io = long_path(to);
    patiently(|| clearing_readonly(
        || fs::rename(from_io.as_ref(), to_io.as_ref()),
        || clear_readonly_io(to_io.as_ref()) | clear_readonly_io(from_io.as_ref()),
    ))
}

pub(crate) fn remove_file_patiently(path: &Path) -> std::io::Result<()> {
    let target = long_path(path);
    patiently(|| clearing_readonly(|| fs::remove_file(target.as_ref()), || clear_readonly_io(target.as_ref())))
}

fn clearing_readonly<T>(work: impl Fn() -> std::io::Result<T>, clear: impl Fn() -> bool) -> std::io::Result<T> {
    match work() {
        Err(error) if is_access_denied(&error) && clear() => work(),
        done => done,
    }
}

fn is_access_denied(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(5) || error.kind() == std::io::ErrorKind::PermissionDenied
}

fn clear_readonly_io(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    let mut perms = meta.permissions();
    if !perms.readonly() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(perms.mode() | 0o200);
    }
    #[cfg(not(unix))]
    {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
    }
    fs::set_permissions(path, perms).is_ok()
}

fn clear_readonly_recursive(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    let mut cleared = clear_readonly_io(path);
    if meta.file_type().is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            let child = entry.path();
            let child_io = long_path(&child);
            cleared |= clear_readonly_recursive(child_io.as_ref());
        }
    }
    cleared
}

pub fn is_held(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

pub fn is_disk_full(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(39 | 112))
}

pub(crate) fn patiently<T>(mut work: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let until = Instant::now() + HELD_FOR;
    loop {
        match work() {
            Err(error) if is_held(&error) && Instant::now() < until => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn remove_missing_dir_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!remove_dir_all_if_exists(&dir.path().join("nope")).unwrap());
    }

    #[test]
    fn two_programs_never_write_through_the_same_temporary_file() {
        let path = Path::new(r"C:\data\picks.json");
        let first = temp_sibling(path);
        let second = temp_sibling(path);
        assert_eq!(first.parent(), path.parent());
        assert_ne!(first, second, "concurrent threads in one process get distinct temp names");
        let name = first.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(&format!("picks.json.{}.", std::process::id())));
        assert!(name.ends_with(".dme-tmp"));
    }

    #[cfg(windows)]
    pub(crate) fn hold(path: &Path, for_how_long: Duration) -> std::thread::JoinHandle<()> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let file = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(for_how_long);
            drop(file);
        })
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_for_a_moment_is_written_once_it_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dota.signatures");
        fs::write(&path, b"Valve's").unwrap();
        let held = hold(&path, Duration::from_millis(500));
        write_atomic(&path, b"ours").unwrap();
        held.join().unwrap();
        assert_eq!(read(&path).unwrap(), b"ours");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file is left");
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_for_longer_is_given_up_on_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dota.signatures");
        fs::write(&path, b"Valve's").unwrap();
        let held = hold(&path, HELD_FOR + Duration::from_millis(800));
        let Err(Error::Io { source, .. }) = write_atomic(&path, b"ours") else { panic!("the write went through") };
        assert!(is_held(&source), "{source}");
        held.join().unwrap();
        assert_eq!(read(&path).unwrap(), b"Valve's", "nothing was changed");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file is left");
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_with_a_file_held_for_a_moment_is_deleted_once_it_is_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("mod_enjoyer");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("pak01_dir.vpk");
        fs::write(&file, b"package").unwrap();
        let held = hold(&file, Duration::from_millis(500));
        assert!(remove_dir_all_if_exists(&folder).unwrap());
        held.join().unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn a_readonly_file_can_be_overwritten_and_a_folder_with_readonly_files_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gameinfo_branchspecific.gi");
        fs::write(&file, b"original").unwrap();
        let mut perms = fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file, perms).unwrap();

        write_atomic(&file, b"updated").unwrap();
        assert_eq!(read(&file).unwrap(), b"updated");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file is left");

        let folder = dir.path().join("mod_enjoyer");
        let nested = folder.join("itembuilds");
        fs::create_dir_all(&nested).unwrap();
        let ro_file = nested.join("default_axe.txt");
        fs::write(&ro_file, b"build").unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        assert!(remove_dir_all_if_exists(&folder).unwrap());
        assert!(!folder.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_readonly_file_can_be_renamed_over_another_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("pak01_dir.vpk.dme-new"), dir.path().join("pak01_dir.vpk"));
        for file in [&from, &to] {
            fs::write(file, file.as_os_str().as_encoded_bytes()).unwrap();
            let mut perms = fs::metadata(file).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(file, perms).unwrap();
        }
        rename_patiently(&from, &to).unwrap();
        assert_eq!(read(&to).unwrap(), from.as_os_str().as_encoded_bytes());
        assert!(!fs::metadata(&to).unwrap().permissions().readonly(), "the mark of either file is gone");

        let mut perms = fs::metadata(&to).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&to, perms).unwrap();
        remove_file_patiently(&to).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn long_windows_paths_get_extended_prefix_and_work_past_max_path() {
        let short = Path::new(r"C:\short\file.txt");
        assert_eq!(long_path(short).as_ref(), short);

        let relative = PathBuf::from(format!("{}/file.txt", "a".repeat(250)));
        assert_eq!(long_path(&relative).as_ref(), relative.as_path());

        let already = PathBuf::from(format!(r"\\?\C:\{}\file.txt", "b".repeat(250)));
        assert_eq!(long_path(&already).as_ref(), already.as_path());

        let mixed = PathBuf::from(format!("C:/dir/./sub/../{}/file.txt", "c".repeat(245)));
        let extended = long_path(&mixed);
        let text = extended.to_string_lossy();
        assert!(text.starts_with(r"\\?\C:\dir\"), "got {text}");
        assert!(!text.contains('/'), "forward slashes must be normalized: {text}");
        assert!(!text.contains(".."), "parent segments must be resolved: {text}");

        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        while deep.as_os_str().len() < 265 {
            deep.push("nested_folder_segment_0123456789");
        }
        create_dir_all(&deep).unwrap();
        let deep_file = deep.join("state.json");
        assert!(deep_file.as_os_str().len() > 260);
        write_atomic(&deep_file, b"ok").unwrap();
        assert_eq!(read(&deep_file).unwrap(), b"ok");
        assert!(remove_dir_all_if_exists(&dir.path().join("nested_folder_segment_0123456789")).unwrap());
    }
}
