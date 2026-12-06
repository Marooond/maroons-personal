//! Per-app GPU preference: the same setting as Windows Settings → Display →
//! Graphics, stored per user in `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`.
//! Each value is named after the program path (or a packaged app's ID) and holds
//! `key=value;` tokens such as `GpuPreference=2;`. Only the `GpuPreference`
//! token is changed here; every other token Windows stores is kept as it was.
//! No administrator rights are needed, and the change applies the next time
//! the app starts.

use mp_core::AppError;
use serde::{Deserialize, Serialize};

pub const KEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
/// Values in the key that are global settings, not apps.
const NOT_APPS: &[&str] = &["DirectXUserGlobalSettings", "GraphicsFeaturesNotificationConfig"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuPref {
    /// Windows decides (usually the power-saving GPU for most apps).
    Auto,
    /// The power-saving GPU (on laptops: the one built into the CPU).
    PowerSaving,
    /// The high-performance GPU (on laptops: the dedicated one).
    HighPerformance,
}

impl GpuPref {
    pub fn code(self) -> u32 {
        match self {
            GpuPref::Auto => 0,
            GpuPref::PowerSaving => 1,
            GpuPref::HighPerformance => 2,
        }
    }
    pub fn from_code(c: u32) -> Option<Self> {
        match c {
            0 => Some(GpuPref::Auto),
            1 => Some(GpuPref::PowerSaving),
            2 => Some(GpuPref::HighPerformance),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The value name: a full program path, or a packaged app's ID.
    pub app: String,
    pub pref: GpuPref,
    /// The raw value, so nothing Windows stores is hidden.
    pub raw: String,
}

/// Reads `GpuPreference` from a value such as `SwapEffectUpgradeEnable=1;GpuPreference=2;`.
/// A value without the token means Windows decides.
pub fn parse_pref(raw: &str) -> GpuPref {
    tokens(raw)
        .find(|(k, _)| k.eq_ignore_ascii_case("GpuPreference"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .and_then(GpuPref::from_code)
        .unwrap_or(GpuPref::Auto)
}

fn tokens(raw: &str) -> impl Iterator<Item = (&str, &str)> {
    raw.split(';').filter(|t| !t.trim().is_empty()).map(|t| t.split_once('=').unwrap_or((t, "")))
}

/// Returns `raw` with its GpuPreference token set to `pref`, keeping every other
/// token and its order. `None` means the value can be deleted (nothing else left
/// and the preference is Auto, which is the same as no entry at all).
pub fn with_pref(raw: &str, pref: GpuPref) -> Option<String> {
    let mut out = String::new();
    let mut set = false;
    for t in raw.split(';').filter(|t| !t.trim().is_empty()) {
        let key = t.split('=').next().unwrap_or("").trim();
        if key.eq_ignore_ascii_case("GpuPreference") {
            if !set && pref != GpuPref::Auto {
                out.push_str(&format!("GpuPreference={};", pref.code()));
            }
            set = true;
        } else {
            out.push_str(t);
            out.push(';');
        }
    }
    if !set && pref != GpuPref::Auto {
        out.push_str(&format!("GpuPreference={};", pref.code()));
    }
    (!out.is_empty()).then_some(out)
}

/// A value name this module may write: a full program path to an .exe, or a
/// packaged app ID (`Family_publisher!App`). Global settings are never touched.
pub fn valid_app(app: &str) -> bool {
    if app.is_empty() || app.len() > 1024 || NOT_APPS.iter().any(|n| n.eq_ignore_ascii_case(app)) || app.contains('\0') {
        return false;
    }
    let path = std::path::Path::new(app);
    let exe = path.is_absolute() && app.to_ascii_lowercase().ends_with(".exe");
    let packaged = !app.contains('\\') && app.contains('!') && app.contains('_');
    exe || packaged
}

#[cfg(windows)]
mod reg {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from RegOpenKeyExW/RegCreateKeyExW and is closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    pub fn read_all() -> Result<Vec<Entry>, AppError> {
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: valid NUL-terminated subkey; `h` receives the handle.
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w(KEY).as_ptr(), 0, KEY_READ, &mut h) };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(Vec::new());
        }
        if rc != ERROR_SUCCESS {
            return Err(AppError::Internal(format!("could not open the GPU preference key (error {rc})")));
        }
        let key = Key(h);
        let mut out = Vec::new();
        let mut i = 0u32;
        loop {
            let mut name = vec![0u16; 2048];
            let mut name_len = name.len() as u32;
            let mut data = vec![0u8; 4096];
            let mut data_len = data.len() as u32;
            let mut ty = 0u32;
            // SAFETY: buffers and their lengths are valid for the call.
            let rc = unsafe {
                RegEnumValueW(key.0, i, name.as_mut_ptr(), &mut name_len, std::ptr::null(), &mut ty, data.as_mut_ptr(), &mut data_len)
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            i += 1;
            if rc != ERROR_SUCCESS || ty != REG_SZ {
                continue;
            }
            let app = String::from_utf16_lossy(&name[..name_len as usize]);
            if NOT_APPS.iter().any(|n| n.eq_ignore_ascii_case(&app)) {
                continue;
            }
            let wide: Vec<u16> = data[..data_len as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let raw = String::from_utf16_lossy(&wide).trim_end_matches('\0').to_string();
            out.push(Entry { pref: parse_pref(&raw), app, raw });
        }
        out.sort_by(|a, b| a.app.to_lowercase().cmp(&b.app.to_lowercase()));
        Ok(out)
    }

    pub fn raw_of(app: &str) -> Result<Option<String>, AppError> {
        Ok(read_all()?.into_iter().find(|e| e.app.eq_ignore_ascii_case(app)).map(|e| e.raw))
    }

    /// Writes (or deletes) one app's value.
    pub fn write(app: &str, value: Option<&str>) -> Result<(), AppError> {
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: valid subkey; `h` receives the handle.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                w(KEY).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_READ,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(AppError::Internal(format!("could not open the GPU preference key for writing (error {rc})")));
        }
        let key = Key(h);
        let name = w(app);
        let rc = match value {
            Some(v) => {
                let data = w(v);
                // SAFETY: REG_SZ data is the NUL-terminated UTF-16 buffer, length in bytes.
                unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) }
            }
            // SAFETY: valid key and value name.
            None => match unsafe { RegDeleteValueW(key.0, name.as_ptr()) } {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                rc => rc,
            },
        };
        if rc != ERROR_SUCCESS {
            return Err(AppError::Internal(format!("could not save the GPU preference for {app} (error {rc})")));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use reg::{raw_of, read_all, write};

/// One requested change, as confirmed by the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub app: String,
    pub pref: GpuPref,
}

/// Applies changes; returns `(app, previous raw value)` so they can be undone.
#[cfg(windows)]
pub fn apply(changes: &[Change]) -> Result<Vec<(String, Option<String>)>, AppError> {
    let mut done = Vec::new();
    for c in changes {
        if !valid_app(&c.app) {
            return Err(AppError::Invalid(format!("'{}' is not a program path or packaged app", c.app)));
        }
        let before = raw_of(&c.app)?;
        let next = with_pref(before.as_deref().unwrap_or(""), c.pref);
        write(&c.app, next.as_deref())?;
        done.push((c.app.clone(), before));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_preference_token() {
        assert_eq!(parse_pref("GpuPreference=2;"), GpuPref::HighPerformance);
        assert_eq!(parse_pref("SwapEffectUpgradeEnable=1;GpuPreference=1;"), GpuPref::PowerSaving);
        assert_eq!(parse_pref("AppStatus=4096;"), GpuPref::Auto);
        assert_eq!(parse_pref("GpuPreference=9;"), GpuPref::Auto);
        assert_eq!(parse_pref(""), GpuPref::Auto);
    }

    #[test]
    fn changes_only_the_preference_and_keeps_other_tokens() {
        assert_eq!(with_pref("", GpuPref::HighPerformance).as_deref(), Some("GpuPreference=2;"));
        assert_eq!(with_pref("GpuPreference=2;", GpuPref::PowerSaving).as_deref(), Some("GpuPreference=1;"));
        assert_eq!(
            with_pref("SwapEffectUpgradeEnable=1;GpuPreference=2;VRROptimizeEnable=0;", GpuPref::PowerSaving).as_deref(),
            Some("SwapEffectUpgradeEnable=1;GpuPreference=1;VRROptimizeEnable=0;")
        );
        assert_eq!(with_pref("AppStatus=4096;", GpuPref::HighPerformance).as_deref(), Some("AppStatus=4096;GpuPreference=2;"));
    }

    #[test]
    fn auto_removes_the_token_and_empty_values_are_deleted() {
        assert_eq!(with_pref("GpuPreference=2;", GpuPref::Auto), None);
        assert_eq!(with_pref("AppStatus=0;GpuPreference=1;", GpuPref::Auto).as_deref(), Some("AppStatus=0;"));
        assert_eq!(with_pref("", GpuPref::Auto), None);
    }

    #[test]
    fn only_program_paths_and_packaged_apps_are_writable() {
        assert!(valid_app(r"C:\Program Files (x86)\Steam\steamapps\common\Warframe\Warframe.x64.exe"));
        assert!(valid_app("Microsoft.4297127D64EC6_8wekyb3d8bbwe!Minecraft"));
        assert!(!valid_app("DirectXUserGlobalSettings"));
        assert!(!valid_app("GraphicsFeaturesNotificationConfig"));
        assert!(!valid_app(r"relative\game.exe"));
        assert!(!valid_app(r"C:\Windows\notepad.txt"));
        assert!(!valid_app(""));
    }
}
