use std::path::Path;
use std::time::{Duration, Instant};

pub const AFTER_AN_UPDATE: Duration = Duration::from_secs(15);
pub const AT_A_START: Duration = Duration::from_millis(300);
pub const FOR_ITS_WINDOW: Duration = Duration::from_secs(5);

pub enum Taken {
    Alone(Held),
    Other,
}

pub enum Met {
    Shown,
    Gone(Held),
    Unseen,
}

pub struct Held {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

fn normalize_path(data_dir: &Path) -> String {
    let mut text = data_dir.to_string_lossy().replace('/', "\\").to_lowercase();
    while text.ends_with('\\') && !(text.len() == 3 && text.as_bytes()[1] == b':') {
        text.pop();
    }
    text
}

fn hash(data_dir: &Path) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalize_path(data_dir).bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn name(data_dir: &Path) -> String {
    format!("Local\\Dota2ModEnjoyer-{:016x}", hash(data_dir))
}

#[cfg(windows)]
pub fn take(data_dir: &Path, wait: Duration) -> Taken {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

    let name: Vec<u16> = name(data_dir).encode_utf16().chain(Some(0)).collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Taken::Alone(Held { handle });
    }
    let millis = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
    match unsafe { WaitForSingleObject(handle, millis) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Taken::Alone(Held { handle }),
        _ => {
            unsafe { CloseHandle(handle) };
            Taken::Other
        }
    }
}

#[cfg(not(windows))]
pub fn take(_data_dir: &Path, _wait: Duration) -> Taken {
    Taken::Alone(Held {})
}

pub fn meet(data_dir: &Path, wait: Duration, mut show: impl FnMut() -> bool) -> Met {
    let until = Instant::now() + wait;
    loop {
        if show() {
            return Met::Shown;
        }
        if let Taken::Alone(held) = take(data_dir, AT_A_START) {
            return Met::Gone(held);
        }
        if Instant::now() >= until {
            return Met::Unseen;
        }
    }
}

#[cfg(windows)]
impl Drop for Held {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::ReleaseMutex;
        if !self.handle.is_null() {
            unsafe {
                ReleaseMutex(self.handle);
                CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(windows)]
const MARK: windows_sys::core::PCWSTR = windows_sys::core::w!("Dota2ModEnjoyer-data-folder");

#[cfg(windows)]
fn mark_of(data_dir: &Path) -> usize {
    hash(data_dir) as usize | 1
}

#[cfg(windows)]
pub fn mark(window: &impl raw_window_handle::HasWindowHandle, data_dir: &Path) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::HWND;

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else { return };
    set_mark(win32.hwnd.get() as HWND, mark_of(data_dir));
}

#[cfg(not(windows))]
pub fn mark(_window: &impl raw_window_handle::HasWindowHandle, _data_dir: &Path) {}

#[cfg(windows)]
fn set_mark(hwnd: windows_sys::Win32::Foundation::HWND, mark: usize) {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetPropW(hwnd, MARK, mark as windows_sys::Win32::Foundation::HANDLE) };
}

#[cfg(windows)]
pub fn bring_forward(data_dir: &Path) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow};

    let own_file = std::env::current_exe().ok().and_then(|path| file_name(&path)).unwrap_or_default();
    let found = find(crate::app::TITLE, mark_of(data_dir), &own_file);
    unsafe {
        if IsWindowVisible(found) == 0 {
            return false;
        }
        if IsIconic(found) != 0 {
            ShowWindow(found, SW_RESTORE);
        }
        SetForegroundWindow(found);
    }
    true
}

#[cfg(not(windows))]
pub fn bring_forward(_data_dir: &Path) -> bool {
    false
}

#[cfg(windows)]
fn find(title: &str, mark: usize, own_file: &str) -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetPropW, GetWindowTextW, GetWindowThreadProcessId};

    struct Search<'a> {
        title: Vec<u16>,
        mark: usize,
        own_file: &'a str,
        found: HWND,
    }

    unsafe extern "system" fn check(hwnd: HWND, lparam: LPARAM) -> i32 {
        let search = unsafe { &mut *(lparam as *mut Search<'_>) };
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 || &buf[..len as usize] != search.title.as_slice() {
            return 1;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 || pid == std::process::id() {
            return 1;
        }
        let its = match unsafe { GetPropW(hwnd, MARK) } as usize {
            0 => program_of(pid).is_some_and(|file| is_ours(&file, search.own_file)),
            mark => mark == search.mark,
        };
        if its {
            search.found = hwnd;
            return 0;
        }
        1
    }

    let mut search = Search { title: title.encode_utf16().collect(), mark, own_file, found: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(check), (&raw mut search) as LPARAM) };
    search.found
}

#[cfg(windows)]
fn program_of(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut image = [0u16; 1024];
    let mut size = image.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut size) } != 0;
    unsafe { CloseHandle(process) };
    if !ok {
        return None;
    }
    file_name(Path::new(&String::from_utf16_lossy(&image[..size as usize])))
}

#[cfg(windows)]
fn file_name(path: &Path) -> Option<String> {
    path.file_name().map(|name| name.to_string_lossy().to_lowercase())
}

#[cfg(windows)]
fn is_ours(file: &str, own_file: &str) -> bool {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let Some((copy, update)) = file.strip_prefix("dota2modenjoyer").and_then(|rest| rest.split_once(".exe")) else { return file == own_file };
    let copy_fits = copy.is_empty() || copy.strip_prefix(' ').unwrap_or(copy).strip_prefix('(').and_then(|copy| copy.strip_suffix(')')).is_some_and(is_number);
    let update_fits = matches!(update, "" | ".old") || update.strip_prefix(".old.").is_some_and(is_number);
    file == own_file || (copy_fits && update_fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_data_folder_has_a_name_of_its_own_whatever_its_case() {
        let real = name(Path::new(r"D:\People\someone\AppData\Local\Dota2ModEnjoyer"));
        assert_eq!(real, name(Path::new(r"d:\people\SOMEONE\appdata\local\dota2modenjoyer")));
        assert_eq!(real, name(Path::new(r"D:\People\someone\AppData\Local\Dota2ModEnjoyer\")));
        assert_eq!(real, name(Path::new("D:/People/someone/AppData/Local/Dota2ModEnjoyer/")));
        assert_ne!(real, name(Path::new(r"C:\scratch\data")));
        assert!(real.starts_with("Local\\Dota2ModEnjoyer-") && real.len() == "Local\\Dota2ModEnjoyer-".len() + 16);
        assert_eq!(name(Path::new("Data")), "Local\\Dota2ModEnjoyer-855b556730a34a05");
        assert_eq!(normalize_path(Path::new(r"C:\")), r"c:\");
        assert_eq!(normalize_path(Path::new("C:/")), r"c:\");
    }

    #[cfg(windows)]
    #[test]
    fn a_program_is_the_app_by_its_name_whatever_a_download_or_an_update_put_at_its_end() {
        for file in ["dota2modenjoyer.exe", "dota2modenjoyer (1).exe", "dota2modenjoyer(12).exe", "dota2modenjoyer.exe.old", "dota2modenjoyer (1).exe.old.9"] {
            assert!(is_ours(file, "mods.exe"), "{file}");
        }
        for own in ["mods.exe", "dota2modenjoyer-mine.exe"] {
            assert!(is_ours(own, own));
        }
        for file in [
            "", "explorer.exe", "chrome.exe", "my dota2modenjoyer.exe", "dota2modenjoyer", "dota2modenjoyerpro.exe", "dota2modenjoyer-setup.exe", "dota2modenjoyer 2.exe",
            "dota2modenjoyer ().exe", "dota2modenjoyer (a).exe", "dota2modenjoyer .exe", "dota2modenjoyer.exe.older", "dota2modenjoyer.exe.old.x", "dota2modenjoyer.exe.exe",
        ] {
            assert!(!is_ours(file, "dota2modenjoyer (1).exe"), "{file}");
        }
    }

    #[cfg(windows)]
    const WINDOW_FOR_A_TEST: &str = "DME_TEST_WINDOW";

    #[cfg(windows)]
    #[test]
    fn the_window_of_another_program() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};
        let Ok(asked) = std::env::var(WINDOW_FOR_A_TEST) else { return };
        let (title, mark) = asked.split_once('|').unwrap();
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let none = std::ptr::null_mut();
        let hwnd = unsafe { CreateWindowExW(0, windows_sys::core::w!("STATIC"), wide.as_ptr(), 0, 0, 0, 0, 0, none, none, none, std::ptr::null()) };
        assert!(!hwnd.is_null());
        let mark = mark.parse().unwrap();
        set_mark(hwnd, mark);
        assert!(find(title, mark, "").is_null(), "a copy does not find itself");
        println!("\nthe window is there");
        let _ = std::io::stdin().read_line(&mut String::new());
        unsafe { DestroyWindow(hwnd) };
    }

    #[cfg(windows)]
    #[test]
    fn a_renamed_copy_finds_the_window_of_its_data_folder() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};

        let (data, elsewhere) = (mark_of(Path::new(r"C:\one\data")), mark_of(Path::new(r"C:\another\data")));
        assert_ne!(data, elsewhere);
        let this = std::env::current_exe().unwrap();
        let its_file = file_name(&this).unwrap();
        let finds = |mark: usize, own_file: &str| {
            let title = format!("A window of a test of Dota2ModEnjoyer {} {mark}", std::process::id());
            let mut other = Command::new(&this)
                .args(["--exact", "one_copy::tests::the_window_of_another_program", "--nocapture"])
                .env(WINDOW_FOR_A_TEST, format!("{title}|{mark}"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut said = std::io::BufReader::new(other.stdout.take().unwrap()).lines();
            let there = said.any(|line| line.is_ok_and(|line| line == "the window is there"));
            let found = !find(&title, data, own_file).is_null();
            drop(other.stdin.take());
            said.for_each(drop);
            assert!(there && other.wait().unwrap().success());
            found
        };
        assert!(finds(data, "mods.exe"), "its mark is enough, whatever the programs are called");
        assert!(!finds(elsewhere, &its_file), "a copy with another data folder is left alone, even one of the same name");
        assert!(finds(0, &its_file));
        assert!(!finds(0, "dota2modenjoyer.exe"), "{its_file} is not the app");
    }

    #[cfg(windows)]
    #[test]
    fn a_second_copy_waits_for_the_window_or_the_end_of_the_first_before_it_says_anything() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let Taken::Alone(first) = take(data, AT_A_START) else { panic!("nobody had it") };
        let meets = |wait: u64, shown_at: usize| {
            let mut looks = 0;
            let met = meet(data, Duration::from_millis(wait), || {
                looks += 1;
                looks == shown_at
            });
            match met {
                Met::Shown => "shown",
                Met::Gone(_) => "gone",
                Met::Unseen => "unseen",
            }
        };
        std::thread::scope(|scope| {
            let open = scope.spawn(|| meets(5000, 1));
            let starting = scope.spawn(|| meets(5000, 3));
            let without_a_window = scope.spawn(|| meets(400, 0));
            assert_eq!([open, starting, without_a_window].map(|copy| copy.join().unwrap()), ["shown", "shown", "unseen"]);
            let closing = scope.spawn(|| meets(5000, 0));
            std::thread::sleep(Duration::from_millis(100));
            drop(first);
            assert_eq!(closing.join().unwrap(), "gone", "this copy goes on in its place");
        });
    }

    #[cfg(windows)]
    #[test]
    fn a_second_copy_finds_the_first_and_takes_over_once_it_has_closed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let Taken::Alone(first) = take(&data, AT_A_START) else { panic!("nobody had it") };
        let second = {
            let data = data.clone();
            std::thread::spawn(move || matches!(take(&data, Duration::from_millis(100)), Taken::Other))
        };
        assert!(second.join().unwrap(), "the first copy has it");
        let elsewhere = tempfile::tempdir().unwrap();
        let path = elsewhere.path().to_path_buf();
        assert!(std::thread::spawn(move || matches!(take(&path, Duration::ZERO), Taken::Alone(_))).join().unwrap());
        let waiting = {
            let data = data.clone();
            std::thread::spawn(move || matches!(take(&data, Duration::from_secs(5)), Taken::Alone(_)))
        };
        std::thread::sleep(Duration::from_millis(200));
        drop(first);
        assert!(waiting.join().unwrap(), "it took over");
    }
}
