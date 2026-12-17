use raw_window_handle::HasWindowHandle;

#[cfg(any(windows, test))]
const ACRYLIC_MIN_BUILD: u32 = 22621;

#[cfg(any(windows, test))]
fn is_acrylic_build(major: u32, build: u32) -> bool {
    major > 10 || (major == 10 && build >= ACRYLIC_MIN_BUILD)
}

#[cfg(windows)]
pub fn supports_acrylic() -> bool {
    use windows_sys::Win32::Foundation::S_OK;
    use windows_sys::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    #[repr(C)]
    struct OsVersionInfoW {
        os_version_info_size: u32,
        major_version: u32,
        minor_version: u32,
        build_number: u32,
        platform_id: u32,
        csd_version: [u16; 128],
    }

    type RtlGetVersionFn = unsafe extern "system" fn(*mut OsVersionInfoW) -> i32;

    let ntdll_name: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    unsafe {
        let ntdll = GetModuleHandleW(ntdll_name.as_ptr());
        if ntdll.is_null() {
            return false;
        }
        let Some(proc) = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast()) else {
            return false;
        };
        let rtl_get_version: RtlGetVersionFn = std::mem::transmute(proc);
        let mut info = OsVersionInfoW {
            os_version_info_size: size_of::<OsVersionInfoW>() as u32,
            major_version: 0,
            minor_version: 0,
            build_number: 0,
            platform_id: 0,
            csd_version: [0; 128],
        };
        if rtl_get_version(&mut info) != 0 || !is_acrylic_build(info.major_version, info.build_number) {
            return false;
        }
        let mut enabled: i32 = 0;
        DwmIsCompositionEnabled(&mut enabled) == S_OK && enabled != 0
    }
}

#[cfg(not(windows))]
pub fn supports_acrylic() -> bool {
    false
}

#[cfg(windows)]
pub fn set_dark_titlebar(window: &impl HasWindowHandle, night: bool) {
    use std::ffi::c_void;

    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::{HWND, S_OK};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

    const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: u32 = 19;

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else { return };
    let hwnd = win32.hwnd.get() as HWND;
    let dark: i32 = night.into();
    unsafe {
        if DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast::<c_void>(), size_of::<i32>() as u32) != S_OK {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1, (&raw const dark).cast::<c_void>(), size_of::<i32>() as u32);
        }
    }
}

#[cfg(not(windows))]
pub fn set_dark_titlebar(_window: &impl HasWindowHandle, _night: bool) {}

#[cfg(windows)]
pub fn frost(window: &impl HasWindowHandle, night: bool) -> bool {
    use std::ffi::c_void;

    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::{HWND, S_OK};
    use windows_sys::Win32::Graphics::Dwm::{
        DWM_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;

    set_dark_titlebar(window, night);
    let Ok(handle) = window.window_handle() else { return false };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else { return false };
    let hwnd = win32.hwnd.get() as HWND;
    let everywhere = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    let backdrop: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
    unsafe {
        let set = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, (&raw const backdrop).cast::<c_void>(), size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32);
        set == S_OK && DwmExtendFrameIntoClientArea(hwnd, &everywhere) == S_OK
    }
}

#[cfg(not(windows))]
pub fn frost(_window: &impl HasWindowHandle, _night: bool) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_11_22h2_and_later_request_acrylic() {
        assert!(!is_acrylic_build(6, 7601), "Windows 7");
        assert!(!is_acrylic_build(10, 19045), "Windows 10 22H2");
        assert!(!is_acrylic_build(10, 20348), "Windows Server 2022");
        assert!(!is_acrylic_build(10, 22000), "Windows 11 21H2");
        assert!(is_acrylic_build(10, 22621), "Windows 11 22H2");
        assert!(is_acrylic_build(10, 26100), "Windows 11 24H2");
        assert!(is_acrylic_build(11, 1000), "future major version");
        let _ = supports_acrylic();
    }
}
