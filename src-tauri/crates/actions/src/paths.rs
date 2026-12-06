//! Path validation for anything that deletes or moves files.
//! Paths are canonicalised (junctions/symlinks resolved) and checked against
//! protected roots before any file operation.

use mp_core::AppError;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum Purpose {
    /// Automatic cleanup categories: only inside these roots, never in user folders.
    Cleanup { allowed_roots: Vec<PathBuf> },
    /// Files the user picked one by one (e.g. a duplicate copy). May be in user
    /// folders, never in system or program folders.
    UserSelected,
}

/// Lower-case, `\\?\`-stripped, backslash-normalised string form for prefix checks.
pub fn norm(p: &Path) -> String {
    let s = p.display().to_string().replace('/', "\\");
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.trim_end_matches('\\').to_ascii_lowercase()
}

pub fn is_under(path: &str, root: &str) -> bool {
    path == root || (path.starts_with(root) && path.as_bytes().get(root.len()) == Some(&b'\\'))
}

fn env_path(var: &str) -> Option<String> {
    std::env::var(var).ok().map(|p| norm(Path::new(&p)))
}

/// System and program locations nothing in this app may delete from.
pub fn protected_roots() -> Vec<String> {
    let mut v: Vec<String> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].iter().filter_map(|v| env_path(v)).collect();
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_lowercase();
    for p in ["windows", "program files", "program files (x86)", "programdata", "$recycle.bin", "system volume information", "recovery", "boot", "efi", "windows.old"] {
        v.push(format!("{sys}\\{p}"));
    }
    v.sort();
    v.dedup();
    v
}

/// Files Windows itself owns at a drive root.
const ROOT_SYSTEM_FILES: &[&str] = &["pagefile.sys", "hiberfil.sys", "swapfile.sys", "dumpstack.log.tmp", "dumpstack.log", "bootmgr", "bootnxt"];

/// User folders that automatic cleanup must never touch.
pub fn user_folders() -> Vec<String> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::*;
    let ids = [&FOLDERID_Documents, &FOLDERID_Desktop, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos, &FOLDERID_Downloads];
    let mut out = Vec::new();
    for id in ids {
        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
        unsafe {
            if SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null() {
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                out.push(norm(Path::new(&String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))));
            }
            CoTaskMemFree(p.cast());
        }
    }
    out
}

/// The user's Downloads folder (wherever it was moved to).
pub fn downloads_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{SHGetKnownFolderPath, FOLDERID_Downloads};
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null();
        let out = ok.then(|| {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p.cast());
        out
    }
}
/// The single gate every delete/move goes through. Returns the canonical path.
pub fn validate_delete(path: &Path, purpose: &Purpose) -> Result<PathBuf, AppError> {
    if !path.is_absolute() {
        return Err(AppError::Refused(format!("{} is not an absolute path", path.display())));
    }
    let md = std::fs::symlink_metadata(path).map_err(|_| AppError::NotFound(format!("{} no longer exists", path.display())))?;
    {
        use std::os::windows::fs::MetadataExt;
        if md.file_attributes() & 0x400 != 0 {
            return Err(AppError::Refused(format!("{} is a link or junction; it is never followed or deleted", path.display())));
        }
    }
    let canon = std::fs::canonicalize(path).map_err(|e| AppError::Refused(format!("{}: {e}", path.display())))?;
    check_canonical(&norm(&canon), &protected_roots(), &user_folders(), purpose)?;
    Ok(canon)
}

/// Pure decision logic (unit-testable with any root lists).
pub fn check_canonical(p: &str, protected: &[String], user: &[String], purpose: &Purpose) -> Result<(), AppError> {
    let parts: Vec<&str> = p.split('\\').collect();
    if parts.len() <= 1 || (parts.len() == 2 && parts[1].is_empty()) {
        return Err(AppError::Refused(format!("{p} is a drive root")));
    }
    if parts.len() == 2 && ROOT_SYSTEM_FILES.contains(&parts[1]) {
        return Err(AppError::Refused(format!("{p} is a Windows system file (page file, hibernation file or boot file)")));
    }
    let cleanup_root_ok = |p: &str| match purpose {
        Purpose::Cleanup { allowed_roots } => allowed_roots.iter().any(|r| is_under(p, &norm(r))),
        Purpose::UserSelected => false,
    };
    for root in protected {
        if is_under(p, root) {
            // A cleanup category may target one specific folder inside a protected tree
            // (e.g. C:\Windows\Temp), but never the system folders themselves.
            let deep_system = ["\\system32", "\\syswow64", "\\winsxs", "\\system32\\driverstore", "\\servicing"].iter().any(|s| p.contains(s));
            if cleanup_root_ok(p) && !deep_system {
                continue;
            }
            return Err(AppError::Refused(format!("{p} is inside a protected Windows or program folder ({root})")));
        }
    }
    match purpose {
        Purpose::Cleanup { allowed_roots } => {
            for u in user {
                if is_under(p, u) {
                    return Err(AppError::Refused(format!("{p} is in one of your personal folders ({u}); cleanup never touches these")));
                }
            }
            if !allowed_roots.iter().any(|r| is_under(p, &norm(r))) {
                return Err(AppError::Refused(format!("{p} is outside this cleanup category's folders")));
            }
        }
        Purpose::UserSelected => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prot() -> Vec<String> {
        vec![r"c:\windows".into(), r"c:\program files".into(), r"c:\program files (x86)".into(), r"c:\programdata".into()]
    }
    fn user() -> Vec<String> {
        vec![r"c:\users\maroon\documents".into(), r"c:\users\maroon\desktop".into(), r"c:\users\maroon\pictures".into()]
    }
    fn temp() -> Purpose {
        Purpose::Cleanup { allowed_roots: vec![PathBuf::from(r"C:\Users\Maroon\AppData\Local\Temp"), PathBuf::from(r"C:\Windows\Temp")] }
    }

    /// Golden "never" tests: cleanup and duplicate deletion refuse these paths.
    #[test]
    fn golden_never_delete_system_paths() {
        for p in [
            r"c:\windows\system32\kernel32.dll",
            r"c:\windows\winsxs\amd64_x\file.dll",
            r"c:\windows\system32\driverstore\filerepository\x.inf",
            r"c:\windows\explorer.exe",
            r"c:\program files\app\app.exe",
            r"c:\program files (x86)\steam\steam.exe",
            r"c:\programdata\microsoft\x",
            r"c:\pagefile.sys",
            r"c:\hiberfil.sys",
            r"c:\swapfile.sys",
            r"c:\",
            r"c:",
        ] {
            assert!(check_canonical(p, &prot(), &user(), &temp()).is_err(), "cleanup must refuse {p}");
            assert!(check_canonical(p, &prot(), &user(), &Purpose::UserSelected).is_err(), "user-selected must refuse {p}");
        }
    }

    #[test]
    fn golden_cleanup_never_touches_user_folders() {
        for p in [r"c:\users\maroon\documents\thesis.docx", r"c:\users\maroon\desktop\a.txt", r"c:\users\maroon\pictures\x.jpg"] {
            assert!(check_canonical(p, &prot(), &user(), &temp()).is_err(), "{p}");
        }
        // …but an explicit user selection (Review tier) may.
        assert!(check_canonical(r"c:\users\maroon\pictures\copy.jpg", &prot(), &user(), &Purpose::UserSelected).is_ok());
    }

    #[test]
    fn cleanup_allows_only_its_own_roots() {
        assert!(check_canonical(r"c:\users\maroon\appdata\local\temp\x.tmp", &prot(), &user(), &temp()).is_ok());
        assert!(check_canonical(r"c:\windows\temp\setup.log", &prot(), &user(), &temp()).is_ok());
        assert!(check_canonical(r"c:\users\maroon\appdata\local\other\x.tmp", &prot(), &user(), &temp()).is_err());
        // Prefix trick: "temp2" is not under "temp".
        assert!(check_canonical(r"c:\users\maroon\appdata\local\temp2\x", &prot(), &user(), &temp()).is_err());
    }

    #[test]
    fn real_paths_are_canonicalised_and_links_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"x").unwrap();
        let purpose = Purpose::Cleanup { allowed_roots: vec![std::fs::canonicalize(d.path()).unwrap()] };
        assert!(validate_delete(&f, &purpose).is_ok());
        assert!(validate_delete(Path::new("relative.txt"), &purpose).is_err());
        assert!(validate_delete(&d.path().join("missing.txt"), &purpose).is_err());
        // `..` cannot escape the allowed root.
        let escape = d.path().join("..").join(d.path().file_name().unwrap()).join("..").join("x.txt");
        assert!(validate_delete(&escape, &purpose).is_err());
        let sys = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("notepad.exe");
        assert!(validate_delete(&sys, &Purpose::UserSelected).is_err());
    }
}
