use std::path::PathBuf;
use std::time::Duration;

use dme_core::update;

pub(crate) const TRIAL_STEPS: u64 = 20;
const TRIAL_STEP: Duration = if cfg!(test) { Duration::from_millis(1) } else { Duration::from_millis(250) };

pub(crate) fn try_spawn(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new().name(name.to_string()).spawn(work).map(|_| ())
}

pub(crate) fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    try_spawn(name, work).is_ok()
}

pub(crate) fn fetch(address: &str, limit: usize, testing: bool) -> Result<Vec<u8>, String> {
    fetch_counting(address, limit, testing, None)
}

pub(crate) fn fetch_counting(address: &str, limit: usize, testing: bool, mut come: Option<&mut dyn FnMut(u64)>) -> Result<Vec<u8>, String> {
    if !update::may_fetch(address, testing) {
        return Err(format!("{address} is not an https address"));
    }
    if update::is_at(address, "https://") || update::is_at(address, "http://") {
        return get(address, limit, &mut |bytes| {
            if let Some(come) = come.as_mut() {
                come(bytes);
            }
        });
    }
    let file = std::fs::read(PathBuf::from(address)).map_err(|error| format!("{address} could not be read: {error}"))?;
    if file.len() > limit {
        return Err(too_large(limit));
    }
    if let Some(come) = come {
        for step in 1..=TRIAL_STEPS {
            std::thread::sleep(TRIAL_STEP);
            come(file.len() as u64 * step / TRIAL_STEPS);
        }
    }
    Ok(file)
}

fn too_large(limit: usize) -> String {
    format!("what came is larger than the {limit} bytes it could be at most")
}

#[cfg(any(windows, test))]
const MAX_ZERO_READS: u8 = 2;

#[cfg(any(windows, test))]
fn read_chunks(
    limit: usize,
    mut query: impl FnMut() -> Result<u32, String>,
    mut read: impl FnMut(&mut [u8]) -> Result<u32, String>,
    come: &mut dyn FnMut(u64),
) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut zero_reads: u8 = 0;
    loop {
        let coming = query()?;
        if coming == 0 {
            return Ok(body);
        }
        let have = body.len();
        let Some(next_len) = have.checked_add(coming as usize) else {
            return Err(too_large(limit));
        };
        if next_len > limit {
            return Err(too_large(limit));
        }
        body.resize(next_len, 0);
        let got = read(&mut body[have..])?;
        let got = (got as usize).min(coming as usize);
        body.truncate(have + got);
        if got == 0 {
            zero_reads += 1;
            if zero_reads > MAX_ZERO_READS {
                return Err("the connection closed before the server finished sending".to_string());
            }
            continue;
        }
        zero_reads = 0;
        come(body.len() as u64);
    }
}

#[cfg(windows)]
fn get(address: &str, limit: usize, come: &mut dyn FnMut(u64)) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, GetLastError};
    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
        WINHTTP_DECOMPRESSION_FLAG_GZIP, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPTION_DECOMPRESSION,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts,
    };

    const PATIENCE: i32 = 20_000;

    struct Handle(*mut c_void);

    impl Handle {
        fn of(handle: *mut c_void, what: &str) -> Result<Handle, String> {
            if handle.is_null() { Err(failed(what)) } else { Ok(Handle(handle)) }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn failed(what: &str) -> String {
        format!("{what} did not work (Windows error {})", unsafe { GetLastError() })
    }

    let address_wide = wide(address);
    let (mut host, mut path, mut query) = ([0u16; 256], [0u16; 2048], [0u16; 2048]);
    let mut parts: URL_COMPONENTS = unsafe { std::mem::zeroed() };
    parts.dwStructSize = size_of::<URL_COMPONENTS>() as u32;
    (parts.lpszHostName, parts.dwHostNameLength) = (host.as_mut_ptr(), host.len() as u32);
    (parts.lpszUrlPath, parts.dwUrlPathLength) = (path.as_mut_ptr(), path.len() as u32);
    (parts.lpszExtraInfo, parts.dwExtraInfoLength) = (query.as_mut_ptr(), query.len() as u32);
    if unsafe { WinHttpCrackUrl(address_wide.as_ptr(), 0, 0, &mut parts) } == 0 {
        return Err(failed("reading the address"));
    }
    let mut object: Vec<u16> = path.iter().copied().take_while(|&unit| unit != 0).chain(query.iter().copied().take_while(|&unit| unit != 0)).collect();
    object.push(0);
    let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS { WINHTTP_FLAG_SECURE } else { 0 };

    let agent = wide(concat!("Dota2ModEnjoyer/", env!("CARGO_PKG_VERSION")));
    unsafe {
        let mut raw_session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
        if raw_session.is_null() && GetLastError() == ERROR_INVALID_PARAMETER {
            raw_session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0);
        }
        let session = Handle::of(raw_session, "getting ready to reach the internet")?;
        WinHttpSetTimeouts(session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE);
        let connection = Handle::of(WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0), "reaching the server")?;
        let request = Handle::of(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), object.as_ptr(), null(), null(), null(), secure), "asking the server")?;
        let mut decompress: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        let _ = WinHttpSetOption(request.0, WINHTTP_OPTION_DECOMPRESSION, (&raw mut decompress).cast(), size_of::<u32>() as u32);
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0 {
            return Err(failed("reaching the server"));
        }
        if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(failed("waiting for the server's answer"));
        }
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let level = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(request.0, level, null(), (&raw mut status).cast(), &mut size, null_mut()) == 0 {
            return Err(failed("reading the server's answer"));
        }
        if status != 200 {
            return Err(format!("the server answered {status} where 200 says that all is well"));
        }
        let handle = request.0;
        read_chunks(
            limit,
            || {
                let mut coming = 0u32;
                if WinHttpQueryDataAvailable(handle, &mut coming) == 0 {
                    Err(failed("receiving"))
                } else {
                    Ok(coming)
                }
            },
            |buf| {
                let mut got = 0u32;
                if WinHttpReadData(handle, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got) == 0 {
                    Err(failed("receiving"))
                } else {
                    Ok(got)
                }
            },
            come,
        )
    }
}

#[cfg(not(windows))]
fn get(_address: &str, _limit: usize, _come: &mut dyn FnMut(u64)) -> Result<Vec<u8>, String> {
    Err("this app fetches over the network on Windows only".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_may_fetch_from_a_file_and_a_player_may_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("update.json");
        std::fs::write(&file, b"twelve bytes").unwrap();
        let address = file.to_string_lossy().into_owned();
        assert_eq!(fetch(&address, 64, true).unwrap(), b"twelve bytes");
        assert_eq!(fetch(&address, 12, true).unwrap().len(), 12);
        assert!(fetch(&address, 11, true).unwrap_err().contains("larger"), "more than was asked for is refused");
        assert!(fetch(&address, 64, false).unwrap_err().contains("not an https address"));
        assert!(fetch("http://127.0.0.1:1/update.json", 64, false).unwrap_err().contains("not an https address"), "nothing is asked of the network");
        assert!(fetch(&dir.path().join("missing.json").to_string_lossy(), 64, true).is_err());
    }

    #[test]
    fn gzip_trailing_zero_reads_succeed_while_repeated_stalls_fail() {
        use std::cell::Cell;

        let run_script = |steps: &[(u32, &[u8])]| -> (Result<Vec<u8>, String>, Vec<u64>) {
            let mut iter = steps.iter().copied();
            let pending = Cell::new(b"".as_slice());
            let mut progress = Vec::new();
            let out = read_chunks(
                64,
                || {
                    let (coming, data) = iter.next().unwrap();
                    pending.set(data);
                    Ok(coming)
                },
                |buf| {
                    let data = pending.get();
                    let n = data.len().min(buf.len());
                    buf[..n].copy_from_slice(&data[..n]);
                    Ok(n as u32)
                },
                &mut |bytes| progress.push(bytes),
            );
            (out, progress)
        };

        let (out, progress) = run_script(&[(5, b"hello"), (8, b""), (0, b"")]);
        assert_eq!(out.unwrap(), b"hello");
        assert_eq!(progress, [5]);

        let (out, _) = run_script(&[(4, b"ok"), (8, b""), (4, b""), (0, b"")]);
        assert_eq!(out.unwrap(), b"ok");

        let (err, _) = run_script(&[(8, b""), (8, b""), (8, b""), (0, b"")]);
        let err = err.unwrap_err();
        assert!(err.contains("connection closed"), "{err}");

        let (out, _) = run_script(&[(8, b""), (8, b""), (2, b"ab"), (8, b""), (8, b""), (0, b"")]);
        assert_eq!(out.unwrap(), b"ab");
    }
}
