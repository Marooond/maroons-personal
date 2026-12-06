//! Temp cleanup categories (known-safe locations only). Scanning is read-only;
//! deletion happens only after a confirmed preview, through `files::remove_files`.

use crate::paths::Purpose;
use mp_collectors::fsscan::list_files;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub what_you_lose: &'static str,
    pub tier: &'static str,
    #[serde(skip)]
    pub roots: Vec<PathBuf>,
    pub min_age_hours: Option<u32>,
    /// Browser processes that must be closed first.
    pub requires_closed: Vec<&'static str>,
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default()
}

fn browser_cache_dirs(user_data: PathBuf, subdirs: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&user_data) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" {
            for s in subdirs {
                let p = e.path().join(s);
                if p.is_dir() {
                    out.push(p);
                }
            }
        }
    }
    out
}

pub fn categories() -> Vec<Category> {
    let l = local();
    let temp = std::env::temp_dir();
    let windir = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()));
    let chromium = ["Cache\\Cache_Data", "Code Cache", "GPUCache"];
    let mut firefox = Vec::new();
    if let Ok(rd) = std::fs::read_dir(l.join("Mozilla\\Firefox\\Profiles")) {
        for e in rd.flatten() {
            let c = e.path().join("cache2");
            if c.is_dir() {
                firefox.push(c);
            }
        }
    }
    vec![
        Category {
            id: "user-temp",
            name: "Your temporary files",
            description: "Files programs left in your Temp folder, older than 24 hours.",
            what_you_lose: "Nothing you need. Files still in use are skipped.",
            tier: "safe",
            roots: vec![temp],
            min_age_hours: Some(24),
            requires_closed: vec![],
        },
        Category {
            id: "windows-temp",
            name: "Windows temporary files",
            description: "C:\\Windows\\Temp, older than 24 hours, where your account is allowed to read it.",
            what_you_lose: "Nothing you need. Usually needs administrator to read.",
            tier: "safe",
            roots: vec![windir.join("Temp")],
            min_age_hours: Some(24),
            requires_closed: vec![],
        },
        Category {
            id: "chrome-cache",
            name: "Google Chrome cache",
            description: "Cached web content. Only when Chrome is closed. Cookies, passwords and history are not touched.",
            what_you_lose: "Websites load a little slower the first time.",
            tier: "safe",
            roots: browser_cache_dirs(l.join("Google\\Chrome\\User Data"), &chromium),
            min_age_hours: None,
            requires_closed: vec!["chrome.exe"],
        },
        Category {
            id: "edge-cache",
            name: "Microsoft Edge cache",
            description: "Cached web content. Only when Edge is closed. Cookies, passwords and history are not touched.",
            what_you_lose: "Websites load a little slower the first time.",
            tier: "safe",
            roots: browser_cache_dirs(l.join("Microsoft\\Edge\\User Data"), &chromium),
            min_age_hours: None,
            requires_closed: vec!["msedge.exe"],
        },
        Category {
            id: "brave-cache",
            name: "Brave cache",
            description: "Cached web content. Only when Brave is closed.",
            what_you_lose: "Websites load a little slower the first time.",
            tier: "safe",
            roots: browser_cache_dirs(l.join("BraveSoftware\\Brave-Browser\\User Data"), &chromium),
            min_age_hours: None,
            requires_closed: vec!["brave.exe"],
        },
        Category {
            id: "firefox-cache",
            name: "Firefox cache",
            description: "Cached web content (cache2). Only when Firefox is closed.",
            what_you_lose: "Websites load a little slower the first time.",
            tier: "safe",
            roots: firefox,
            min_age_hours: None,
            requires_closed: vec!["firefox.exe"],
        },
        Category {
            id: "shader-cache",
            name: "DirectX and GPU shader caches",
            description: "Compiled shaders from Windows (D3DSCache), NVIDIA and AMD. Rebuilt automatically.",
            what_you_lose: "Games may stutter briefly the first time while shaders are rebuilt.",
            tier: "safe",
            roots: ["D3DSCache", "NVIDIA\\DXCache", "NVIDIA\\GLCache", "AMD\\DxCache", "AMD\\DxcCache", "AMD\\VkCache"].iter().map(|s| l.join(s)).filter(|p| p.is_dir()).collect(),
            min_age_hours: None,
            requires_closed: vec![],
        },
        Category {
            id: "thumbnails",
            name: "Thumbnail cache",
            description: "Explorer's picture/video thumbnails. Windows regenerates them.",
            what_you_lose: "Thumbnails reappear as you browse folders. Files Explorer has open are skipped.",
            tier: "safe",
            roots: vec![l.join("Microsoft\\Windows\\Explorer")],
            min_age_hours: None,
            requires_closed: vec![],
        },
        Category {
            id: "crash-dumps",
            name: "App crash dumps and error reports",
            description: "Crash dumps (CrashDumps) and Windows Error Reporting archives for your account.",
            what_you_lose: "Old crash data you would only need to send to a developer.",
            tier: "safe",
            roots: [l.join("CrashDumps"), l.join("Microsoft\\Windows\\WER\\ReportArchive"), l.join("Microsoft\\Windows\\WER\\ReportQueue")].into_iter().filter(|p| p.is_dir()).collect(),
            min_age_hours: None,
            requires_closed: vec![],
        },
    ]
}

pub fn purpose(c: &Category) -> Purpose {
    Purpose::Cleanup { allowed_roots: c.roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect() }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryPreview {
    pub category: Category,
    pub available: bool,
    pub blocked_reason: Option<String>,
    pub files: u64,
    pub bytes: u64,
    /// Up to 300 largest files for the expandable list.
    pub sample: Vec<(String, u64)>,
    #[serde(skip)]
    pub all: Vec<(PathBuf, u64)>,
}

pub fn preview(c: &Category, running: &[String], cancel: &AtomicBool) -> CategoryPreview {
    let mut p = CategoryPreview { category: c.clone(), available: true, blocked_reason: None, files: 0, bytes: 0, sample: vec![], all: vec![] };
    if c.roots.is_empty() {
        p.available = false;
        p.blocked_reason = Some("Not present on this PC".into());
        return p;
    }
    if let Some(b) = c.requires_closed.iter().find(|b| running.iter().any(|r| r.eq_ignore_ascii_case(b))) {
        p.available = false;
        p.blocked_reason = Some(format!("{b} is running. Close it to clean its cache (open browsers keep these files in use)."));
        return p;
    }
    let mut denied = 0;
    for r in &c.roots {
        if std::fs::read_dir(r).is_err() {
            denied += 1;
            continue;
        }
        let only_thumbs = c.id == "thumbnails";
        for (path, size, _) in list_files(r, !only_thumbs, c.min_age_hours.map(|h| h as i64 * 3_600_000), cancel) {
            if only_thumbs {
                let n = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                if !(n.starts_with("thumbcache_") || n.starts_with("iconcache_")) {
                    continue;
                }
            }
            p.files += 1;
            p.bytes += size;
            p.all.push((path, size));
        }
    }
    if denied == c.roots.len() {
        p.available = false;
        p.blocked_reason = Some("Requires administrator to read this location".into());
    }
    let mut s: Vec<(String, u64)> = p.all.iter().map(|(a, b)| (a.display().to_string(), *b)).collect();
    s.sort_by(|a, b| b.1.cmp(&a.1));
    s.truncate(300);
    p.sample = s;
    p
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub permanent: bool,
    /// Every file actually removed, with its size: the log lists exactly these.
    pub removed: Vec<(String, u64)>,
    pub estimated_bytes: u64,
    pub skipped_in_use: usize,
    pub refused: usize,
    pub categories: Vec<serde_json::Value>,
    /// Files moved to the Safety Net because the Recycle Bin could not take them.
    pub safety_net: Vec<(String, u64)>,
    pub safety_net_runs: Vec<String>,
    /// Free space after − before on the drive holding the files (None if unreadable).
    pub measured_free_space_change: Option<i64>,
}

/// Executes a confirmed cleanup using exactly the preview's file lists.
pub fn run(previews: &[CategoryPreview], chosen: &[String], permanent: bool) -> RunReport {
    let mut rep = RunReport { permanent, ..Default::default() };
    let first_root = previews.iter().find(|p| chosen.contains(&p.category.id.to_string())).and_then(|p| p.category.roots.first().cloned());
    let before = first_root.as_deref().and_then(crate::files::free_space);
    for p in previews.iter().filter(|p| chosen.contains(&p.category.id.to_string()) && p.available) {
        let purpose = purpose(&p.category);
        let r = crate::files::remove_files(&p.all, &purpose, permanent);
        let mut dirs = 0;
        if p.category.id != "thumbnails" {
            for root in &p.category.roots {
                if let Ok(c) = std::fs::canonicalize(root) {
                    dirs += crate::files::remove_empty_dirs(&c, &purpose);
                }
            }
        }
        rep.estimated_bytes += r.bytes;
        rep.skipped_in_use += r.failed.len();
        rep.refused += r.refused.len();
        rep.categories.push(serde_json::json!({
            "category": p.category.name, "removed": r.removed.len(), "bytes": r.bytes,
            "skippedInUse": r.failed.len(), "refused": r.refused, "emptyFoldersRemoved": dirs,
        }));
        rep.removed.extend(r.removed);
        rep.safety_net.extend(r.safety_net);
        rep.safety_net_runs.extend(r.safety_net_run);
    }
    let after = first_root.as_deref().and_then(crate::files::free_space);
    rep.measured_free_space_change = before.zip(after).map(|(b, a)| a as i64 - b as i64);
    rep
}

/// A file in the Review tier: never pre-selected; the user picks each one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFile {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    pub kind: &'static str,
}

/// What a Downloads file is, by extension (None: not an installer or archive).
pub fn download_kind(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" => Some("Installer"),
        "iso" | "img" => Some("Disk image"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" => Some("Archive"),
        _ => None,
    }
}

/// Installers, disk images and archives in `dir` not modified for `days` days,
/// largest first. Cloud placeholders are skipped (never downloaded by a scan).
pub fn old_downloads(dir: &std::path::Path, days: u32, cancel: &AtomicBool) -> Vec<ReviewFile> {
    let mut v: Vec<ReviewFile> = list_files(dir, true, Some(days as i64 * 86_400_000), cancel)
        .into_iter()
        .filter_map(|(p, size, modified)| Some(ReviewFile { kind: download_kind(&p)?, path: p.display().to_string(), size, modified }))
        .collect();
    v.sort_by(|a, b| b.size.cmp(&a.size));
    v
}
/// Recycle Bin size across all drives (SHQueryRecycleBinW).
pub fn recycle_bin() -> Option<(u64, u64)> {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut i: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    i.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    (unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut i) } == 0).then_some((i.i64Size as u64, i.i64NumItems as u64))
}

/// Empties the Recycle Bin on every drive (only called after the user confirms).
pub fn empty_recycle_bin() -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    let rc = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    // S_OK, or E_UNEXPECTED when already empty.
    if rc == 0 || rc == 0x8000FFFFu32 as i32 {
        Ok(())
    } else {
        Err(format!("SHEmptyRecycleBin failed (0x{:08X})", rc as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::check_canonical;

    #[test]
    fn categories_never_point_into_user_or_system_folders() {
        let prot = crate::paths::protected_roots();
        let user = crate::paths::user_folders();
        for c in categories() {
            for r in &c.roots {
                let n = crate::paths::norm(r);
                for u in &user {
                    assert!(!crate::paths::is_under(&n, u), "{} root {n} is inside user folder {u}", c.id);
                }
                // Each root must pass validation for its own purpose (as a path inside it).
                let probe = format!("{n}\\probe.tmp");
                let res = check_canonical(&probe, &prot, &user, &Purpose::Cleanup { allowed_roots: vec![r.clone()] });
                assert!(res.is_ok(), "{}: {res:?}", c.id);
            }
        }
    }

    #[test]
    fn browser_category_blocks_while_running() {
        let c = categories().into_iter().find(|c| c.id == "chrome-cache").unwrap();
        let mut c2 = c.clone();
        c2.roots = vec![std::env::temp_dir()];
        let p = preview(&c2, &["chrome.exe".into()], &AtomicBool::new(false));
        assert!(!p.available);
        assert!(p.blocked_reason.unwrap().contains("chrome.exe is running"));
    }

    /// Acceptance: a run reports exactly what was removed and the bytes, removes only
    /// previewed files inside the category, and leaves files created after the preview.
    #[test]
    fn run_removes_exactly_the_previewed_files() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.tmp"), vec![1u8; 100]).unwrap();
        std::fs::write(root.join("sub/b.tmp"), vec![2u8; 250]).unwrap();
        let c = Category { id: "t", name: "Test", description: "", what_you_lose: "", tier: "safe", roots: vec![root.clone()], min_age_hours: None, requires_closed: vec![] };
        let mut pv = preview(&c, &[], &AtomicBool::new(false));
        assert_eq!((pv.files, pv.bytes), (2, 350));
        // A file created after the preview must not be touched.
        std::fs::write(root.join("late.tmp"), b"late").unwrap();
        // A path smuggled into the list from outside the category is refused.
        let outside = tempfile::tempdir().unwrap();
        let evil = outside.path().join("keep.txt");
        std::fs::write(&evil, b"keep").unwrap();
        pv.all.push((evil.clone(), 4));
        let rep = run(&[pv], &["t".to_string()], true);
        let mut removed: Vec<_> = rep.removed.iter().map(|(p, s)| (std::path::Path::new(p).file_name().unwrap().to_string_lossy().to_string(), *s)).collect();
        removed.sort();
        assert_eq!(removed, vec![("a.tmp".to_string(), 100), ("b.tmp".to_string(), 250)]);
        assert_eq!(rep.estimated_bytes, 350);
        assert_eq!(rep.refused, 1);
        assert!(root.join("late.tmp").exists());
        assert!(evil.exists());
        assert!(!root.join("sub").exists(), "emptied sub-folder is removed");
        assert!(rep.measured_free_space_change.is_some());
    }

    #[test]
    fn old_downloads_lists_only_old_installers_and_archives() {
        let d = tempfile::tempdir().unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
        for (name, age) in [("setup.exe", old), ("photos.zip", old), ("notes.txt", old), ("new.msi", std::time::SystemTime::now())] {
            let p = d.path().join(name);
            std::fs::write(&p, vec![0u8; 10]).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(age).unwrap();
        }
        let mut names: Vec<_> = old_downloads(d.path(), 30, &AtomicBool::new(false)).into_iter().map(|f| (std::path::Path::new(&f.path).file_name().unwrap().to_string_lossy().to_string(), f.kind)).collect();
        names.sort();
        assert_eq!(names, vec![("photos.zip".to_string(), "Archive"), ("setup.exe".to_string(), "Installer")]);
    }
    #[test]
    fn age_filter_applies() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("fresh.tmp"), b"new").unwrap();
        let c = Category {
            id: "t",
            name: "t",
            description: "",
            what_you_lose: "",
            tier: "safe",
            roots: vec![d.path().to_path_buf()],
            min_age_hours: Some(24),
            requires_closed: vec![],
        };
        let p = preview(&c, &[], &AtomicBool::new(false));
        assert_eq!(p.files, 0, "files younger than 24 h are kept");
        let c0 = Category { min_age_hours: None, ..c };
        assert_eq!(preview(&c0, &[], &AtomicBool::new(false)).files, 1);
    }
}
