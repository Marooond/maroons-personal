//! Small Win32 helpers shared by collectors.

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_QWORD, RRF_RT_REG_SZ,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads a NUL-terminated UTF-16 string from a pointer.
///
/// # Safety
/// `p` must be null or point to a NUL-terminated UTF-16 string.
pub unsafe fn from_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

/// Converts a fixed UTF-16 buffer (possibly NUL-terminated) to a String.
pub fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn reg_string(root: HKEY, subkey: &str, value: &str) -> Option<String> {
    let sk = wide(subkey);
    let v = wide(value);
    let mut size: u32 = 0;
    unsafe {
        if RegGetValueW(root, sk.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut buf = vec![0u16; (size as usize / 2) + 1];
        let mut size2 = (buf.len() * 2) as u32;
        if RegGetValueW(
            root,
            sk.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size2,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        Some(from_wide_buf(&buf).trim().to_string())
    }
}

pub fn reg_dword(root: HKEY, subkey: &str, value: &str) -> Option<u32> {
    let sk = wide(subkey);
    let v = wide(value);
    let mut out: u32 = 0;
    let mut size = 4u32;
    let rc = unsafe {
        RegGetValueW(root, sk.as_ptr(), v.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut out as *mut u32).cast(), &mut size)
    };
    (rc == ERROR_SUCCESS).then_some(out)
}

pub fn reg_qword(root: HKEY, subkey: &str, value: &str) -> Option<u64> {
    let sk = wide(subkey);
    let v = wide(value);
    let mut out: u64 = 0;
    let mut size = 8u32;
    let rc = unsafe {
        RegGetValueW(root, sk.as_ptr(), v.as_ptr(), RRF_RT_REG_QWORD, std::ptr::null_mut(), (&mut out as *mut u64).cast(), &mut size)
    };
    (rc == ERROR_SUCCESS).then_some(out)
}

pub fn cpu_name() -> Option<String> {
    reg_string(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
}

pub fn logical_processors() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// Whether this process runs elevated (admin token).
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::mem::zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}
