//! Windows power plans via the documented power-scheme APIs (powrprof).

use mp_core::AppError;
use serde::Serialize;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
use windows_sys::Win32::System::Power::{PowerEnumerate, PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme, ACCESS_SCHEME};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scheme {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

pub fn guid_to_string(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

pub fn parse_guid(s: &str) -> Option<GUID> {
    let h: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if h.len() != 32 || s.len() != 36 {
        return None;
    }
    let p = |a: usize, b: usize| u64::from_str_radix(&h[a..b], 16).ok();
    let mut d4 = [0u8; 8];
    for (i, b) in d4.iter_mut().enumerate() {
        *b = p(16 + i * 2, 18 + i * 2)? as u8;
    }
    Some(GUID { data1: p(0, 8)? as u32, data2: p(8, 12)? as u16, data3: p(12, 16)? as u16, data4: d4 })
}

pub fn active() -> Option<String> {
    let mut p: *mut GUID = std::ptr::null_mut();
    unsafe {
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut p) != ERROR_SUCCESS || p.is_null() {
            return None;
        }
        let s = guid_to_string(&*p);
        LocalFree(p.cast());
        Some(s)
    }
}

fn friendly_name(g: &GUID) -> String {
    let mut size = 0u32;
    unsafe {
        PowerReadFriendlyName(std::ptr::null_mut(), g, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), &mut size);
        if size == 0 {
            return guid_to_string(g);
        }
        let mut buf = vec![0u8; size as usize];
        if PowerReadFriendlyName(std::ptr::null_mut(), g, std::ptr::null(), std::ptr::null(), buf.as_mut_ptr(), &mut size) != ERROR_SUCCESS {
            return guid_to_string(g);
        }
        let w: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        String::from_utf16_lossy(&w)
    }
}

pub fn list() -> Vec<Scheme> {
    let act = active();
    let mut out: Vec<Scheme> = Vec::new();
    for i in 0.. {
        let mut g = GUID { data1: 0, data2: 0, data3: 0, data4: [0; 8] };
        let mut size = std::mem::size_of::<GUID>() as u32;
        let rc = unsafe { PowerEnumerate(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), ACCESS_SCHEME, i, (&mut g as *mut GUID).cast(), &mut size) };
        if rc != ERROR_SUCCESS {
            break;
        }
        let guid = guid_to_string(&g);
        if out.iter().any(|s| s.guid == guid) {
            continue;
        }
        out.push(Scheme { active: act.as_deref() == Some(guid.as_str()), name: friendly_name(&g), guid });
    }
    out
}

/// Switches the active plan and verifies by reading it back.
pub fn set_active(guid: &str) -> Result<(), AppError> {
    let g = parse_guid(guid).ok_or_else(|| AppError::Invalid(format!("not a GUID: {guid}")))?;
    if !list().iter().any(|s| s.guid == guid) {
        return Err(AppError::NotFound(format!("Power plan {guid} does not exist on this PC")));
    }
    let rc = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &g) };
    if rc != ERROR_SUCCESS {
        return Err(AppError::PermissionRequired(format!("PowerSetActiveScheme failed ({rc})")));
    }
    match active() {
        Some(a) if a == guid => Ok(()),
        other => Err(AppError::Internal(format!("Power plan reads back as {other:?} after switching"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guid_round_trip() {
        let s = "381b4222-f694-41f0-9685-ff5bb260df2e";
        assert_eq!(guid_to_string(&parse_guid(s).unwrap()), s);
        assert!(parse_guid("nope").is_none());
    }
    #[test]
    fn lists_plans_with_one_active() {
        let l = list();
        assert!(!l.is_empty());
        assert_eq!(l.iter().filter(|s| s.active).count(), 1);
    }
}
