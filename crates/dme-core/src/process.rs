#[cfg(windows)]
pub fn is_dota_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return true;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

        const DOTA: &[u8] = b"dota2.exe";
        let mut found = false;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if len == DOTA.len()
                && entry.szExeFile[..len]
                    .iter()
                    .zip(DOTA)
                    .all(|(&w, &b)| w <= 0x7F && (w as u8).eq_ignore_ascii_case(&b))
            {
                found = true;
                break;
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        let busy = found || GetLastError() != ERROR_NO_MORE_FILES;
        CloseHandle(snapshot);
        busy
    }
}

#[cfg(not(windows))]
pub fn is_dota_running() -> bool {
    false
}
