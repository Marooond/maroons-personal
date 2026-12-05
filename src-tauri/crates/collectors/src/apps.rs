//! Installed applications: Uninstall registry keys (HKLM, HKLM WOW6432Node,
//! HKCU) plus the user's MSIX/Store packages (WinRT PackageManager).
//! `QuietUninstallString` is deliberately never read.

use crate::win::{from_wide_buf, reg_dword, reg_string, wide};
use serde::Serialize;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    /// Stable id used by commands (never a command line).
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_date: Option<String>,
    pub install_location: Option<String>,
    pub size_bytes: Option<u64>,
    pub source: &'static str,
    pub icon_exe: Option<String>,
    pub can_uninstall: bool,
    pub uninstall_kind: &'static str,
    #[serde(skip)]
    pub uninstall_string: Option<String>,
    pub package_family: Option<String>,
    pub app_user_model_id: Option<String>,
}

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let w = wide(path);
    let mut h: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut h) } != ERROR_SUCCESS {
        return vec![];
    }
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        let rc = unsafe { RegEnumKeyExW(h, i, name.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        if rc != ERROR_SUCCESS {
            break;
        }
        out.push(from_wide_buf(&name[..len as usize]));
    }
    unsafe { RegCloseKey(h) };
    out
}

fn date(s: Option<String>) -> Option<String> {
    let s = s?;
    (s.len() == 8 && s.chars().all(|c| c.is_ascii_digit())).then(|| format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]))
}

fn icon_exe(icon: Option<String>) -> Option<String> {
    let i = icon?;
    let p = i.trim_matches('"');
    let p = p.rsplit_once(',').map(|(a, _)| a).unwrap_or(p).trim_matches('"');
    p.to_ascii_lowercase().ends_with(".exe").then(|| p.to_string())
}

pub fn registry_apps() -> Vec<InstalledApp> {
    let mut out = Vec::new();
    for (root, path, src, scope) in [
        (HKEY_LOCAL_MACHINE, UNINSTALL, "Registry (all users, 64-bit)", "hklm"),
        (HKEY_LOCAL_MACHINE, UNINSTALL32, "Registry (all users, 32-bit)", "hklm32"),
        (HKEY_CURRENT_USER, UNINSTALL, "Registry (current user)", "hkcu"),
    ] {
        for k in subkeys(root, path) {
            let kp = format!(r"{path}\{k}");
            let Some(name) = reg_string(root, &kp, "DisplayName").filter(|n| !n.is_empty()) else { continue };
            // Hidden the same way Settings hides them.
            if reg_dword(root, &kp, "SystemComponent") == Some(1) || reg_string(root, &kp, "ParentKeyName").is_some() {
                continue;
            }
            if matches!(reg_string(root, &kp, "ReleaseType").as_deref(), Some("Update" | "Hotfix" | "Security Update")) {
                continue;
            }
            let uninstall = reg_string(root, &kp, "UninstallString").filter(|s| !s.is_empty());
            let msi = reg_dword(root, &kp, "WindowsInstaller") == Some(1);
            let no_remove = reg_dword(root, &kp, "NoRemove") == Some(1);
            out.push(InstalledApp {
                id: format!("reg:{scope}:{k}"),
                version: reg_string(root, &kp, "DisplayVersion").filter(|s| !s.is_empty()),
                publisher: reg_string(root, &kp, "Publisher").filter(|s| !s.is_empty()),
                install_date: date(reg_string(root, &kp, "InstallDate")),
                install_location: reg_string(root, &kp, "InstallLocation").map(|s| s.trim_matches('"').to_string()).filter(|s| !s.is_empty()),
                size_bytes: reg_dword(root, &kp, "EstimatedSize").filter(|s| *s > 0).map(|kb| kb as u64 * 1024),
                source: src,
                icon_exe: icon_exe(reg_string(root, &kp, "DisplayIcon")),
                can_uninstall: uninstall.is_some() && !no_remove,
                uninstall_kind: if msi { "Windows Installer (MSI)" } else { "Vendor uninstaller" },
                uninstall_string: uninstall,
                package_family: None,
                app_user_model_id: None,
                name,
            });
        }
    }
    out
}

/// The current user's MSIX/Store packages that have a visible app entry.
pub fn store_apps() -> Result<Vec<InstalledApp>, String> {
    use windows::core::HSTRING;
    use windows::Management::Deployment::PackageManager;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let pm = PackageManager::new().map_err(|e| e.to_string())?;
    let pkgs = pm.FindPackagesByUserSecurityId(&HSTRING::new()).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for p in pkgs {
        if p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(true) || p.IsBundle().unwrap_or(false) {
            continue;
        }
        // SignatureKind::System = built into Windows; Settings lists those separately and they cannot be uninstalled normally.
        let system = p.SignatureKind().map(|k| k.0 == 4).unwrap_or(false);
        let entries = match p.GetAppListEntries() {
            Ok(e) => e,
            Err(_) => continue,
        };
        let first = entries.into_iter().next();
        let Some(entry) = first else { continue };
        let id = p.Id().map_err(|e| e.to_string())?;
        let name = p.DisplayName().map(|s| s.to_string()).unwrap_or_default();
        if name.is_empty() || name.starts_with("ms-resource:") {
            continue;
        }
        let v = id.Version().ok();
        let loc = p.InstalledPath().ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
        let date = p.InstalledDate().ok().map(|d| {
            let ms = (d.UniversalTime - 116_444_736_000_000_000) / 10_000;
            let secs = ms / 1000;
            // yyyy-mm-dd from Unix seconds (civil-from-days).
            let days = secs.div_euclid(86_400);
            let (y, m, dd) = civil(days);
            format!("{y:04}-{m:02}-{dd:02}")
        });
        out.push(InstalledApp {
            id: format!("msix:{}", id.FamilyName().map(|s| s.to_string()).unwrap_or_default()),
            name,
            version: v.map(|v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision)),
            publisher: p.PublisherDisplayName().ok().map(|s| s.to_string()),
            install_date: date,
            install_location: loc,
            size_bytes: None,
            source: if system { "Microsoft Store (Windows built-in)" } else { "Microsoft Store / MSIX" },
            icon_exe: None,
            can_uninstall: !system,
            uninstall_kind: "Windows Settings (Store app)",
            uninstall_string: None,
            package_family: id.FamilyName().ok().map(|s| s.to_string()),
            app_user_model_id: entry.AppUserModelId().ok().map(|s| s.to_string()),
        });
    }
    Ok(out)
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn norm_name(s: &str) -> String {
    s.to_ascii_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Registry + Store, deduplicated by name and version.
pub fn list() -> (Vec<InstalledApp>, Option<String>) {
    let mut all = registry_apps();
    let store = store_apps();
    let err = store.as_ref().err().cloned();
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    for (i, a) in all.iter().enumerate() {
        seen.insert((norm_name(&a.name), a.version.clone().unwrap_or_default()), i);
    }
    for a in store.unwrap_or_default() {
        let k = (norm_name(&a.name), a.version.clone().unwrap_or_default());
        if !seen.contains_key(&k) {
            seen.insert(k, all.len());
            all.push(a);
        }
    }
    // Same app registered in both 32- and 64-bit views: keep the entry that can be
    // uninstalled and carries the most details.
    let richness = |a: &InstalledApp| (a.can_uninstall as u8) * 8 + a.publisher.is_some() as u8 * 2 + a.install_location.is_some() as u8 + a.size_bytes.is_some() as u8;
    let mut dedup: HashMap<(String, String), InstalledApp> = HashMap::new();
    for a in all {
        let k = (norm_name(&a.name), a.version.clone().unwrap_or_default());
        match dedup.get(&k) {
            Some(existing) if richness(existing) >= richness(&a) => {}
            _ => {
                dedup.insert(k, a);
            }
        }
    }
    let mut v: Vec<_> = dedup.into_values().collect();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (v, err)
}

/// Splits an UninstallString into (file, parameters) for ShellExecute,
/// without adding anything (never a silent switch).
pub fn split_command(cmd: &str) -> Option<(String, String)> {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    let lower = c.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        let (f, p) = c.split_at(i + 4);
        return Some((f.to_string(), p.trim().to_string()));
    }
    Some((c.to_string(), String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_uninstall_strings_without_changing_them() {
        assert_eq!(split_command(r#""C:\Program Files\X\unins000.exe""#), Some((r"C:\Program Files\X\unins000.exe".into(), "".into())));
        assert_eq!(split_command(r#""C:\a b\u.exe" /uninstall"#), Some((r"C:\a b\u.exe".into(), "/uninstall".into())));
        assert_eq!(split_command("MsiExec.exe /X{1234}"), Some(("MsiExec.exe".into(), "/X{1234}".into())));
        assert_eq!(split_command(r"C:\Prog\u.exe --remove"), Some((r"C:\Prog\u.exe".into(), "--remove".into())));
    }

    /// Golden safety test: this app cannot uninstall silently. The quiet uninstall
    /// command is never read, and the normal one is passed on unchanged.
    #[test]
    fn golden_never_reads_quiet_uninstall_string() {
        let needle = ["\"Quiet", "UninstallString\""].concat();
        for (name, src) in [("apps.rs", include_str!("apps.rs")), ("commands/apps.rs", include_str!("../../../src/commands/apps.rs"))] {
            assert!(!src.contains(&needle), "{name} must never read the quiet uninstall command");
        }
        for silent in ["/S", "/quiet", "/qn", "/silent", "/VERYSILENT"] {
            let (_, params) = split_command(r#""C:\X\uninstall.exe""#).unwrap();
            assert!(!params.contains(silent));
        }
    }

    #[test]
    fn date_and_civil() {
        assert_eq!(date(Some("20240115".into())), Some("2024-01-15".into()));
        assert_eq!(date(Some("bad".into())), None);
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_737), (2024, 1, 15));
    }

    #[test]
    fn lists_real_apps() {
        let (apps, _) = list();
        assert!(apps.len() > 5);
        assert!(apps.iter().all(|a| !a.name.is_empty()));
    }
}
