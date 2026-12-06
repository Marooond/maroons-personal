//! Safety Net and undo for file removal.
//!
//! Files the Recycle Bin cannot take (bigger than the bin allows, a bin set to
//! "delete immediately", or a drive without a bin) are moved to a hidden
//! `.MaroonsPersonal-SafetyNet` folder on the same drive instead of being
//! deleted. A move within one drive is instant and byte-identical, so they can
//! be put back exactly. Each run is a folder with a `manifest.jsonl`.
//!
//! Undo also restores files from the Recycle Bin, matching each one by its
//! original path and the time it was deleted.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const DIR: &str = ".MaroonsPersonal-SafetyNet";
const MANIFEST: &str = "manifest.jsonl";
/// When the bin's size limit for a drive is not known, larger files go to the Safety Net.
const UNKNOWN_BIN_LIMIT: u64 = 1 << 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub original: String,
    pub stored: String,
    pub size: u64,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetRun {
    pub id: String,
    pub drive: String,
    pub created: i64,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub restored: Vec<String>,
    /// Something new now exists at the original path; it is never overwritten.
    pub collisions: Vec<String>,
    /// Not found in the Recycle Bin or the Safety Net (e.g. the bin was emptied).
    pub missing: Vec<String>,
    pub failed: Vec<(String, String)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// "C:\" for a path on drive C (None for UNC or relative paths).
pub fn drive_root(path: &Path) -> Option<String> {
    let s = path.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

pub fn valid_run_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase() || c == b'-')
}

pub fn new_run_id() -> String {
    format!("{}-{:x}", mp_core::now_ms(), std::process::id())
}

/// Whether the Recycle Bin on this file's drive can take a file of `size` bytes.
pub fn bin_accepts(path: &Path, size: u64) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeNameForVolumeMountPointW};
    const DRIVE_FIXED: u32 = 3;
    let Some(root) = drive_root(path) else { return false };
    let w = wide(&root);
    if unsafe { GetDriveTypeW(w.as_ptr()) } != DRIVE_FIXED {
        return false; // removable and network drives have no Recycle Bin
    }
    let mut buf = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } == 0 {
        return size <= UNKNOWN_BIN_LIMIT;
    }
    let vol = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    let Some(guid) = vol.find('{').and_then(|a| vol[a..].find('}').map(|b| vol[a..a + b + 1].to_string())) else {
        return size <= UNKNOWN_BIN_LIMIT;
    };
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}");
    if read_dword(&key, "NukeOnDelete") == Some(1) {
        return false;
    }
    match read_dword(&key, "MaxCapacity") {
        Some(mb) => size <= (mb as u64) << 20,
        None => size <= UNKNOWN_BIN_LIMIT,
    }
}

fn read_dword(key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (k, v) = (wide(key), wide(value));
    let mut data = 0u32;
    let mut len = 4u32;
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut data as *mut u32).cast(), &mut len) };
    (rc == 0).then_some(data)
}

fn net_root(drive: &str) -> PathBuf {
    PathBuf::from(drive).join(DIR)
}

fn hide(p: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    let w = wide(&p.to_string_lossy());
    unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
}

/// Moves one file into the Safety Net run `run` on its own drive.
pub fn move_in(run: &str, path: &Path, size: u64) -> Result<(), String> {
    if !valid_run_id(run) {
        return Err("invalid run id".into());
    }
    let drive = drive_root(path).ok_or("not on a lettered drive")?;
    let root = net_root(&drive);
    let fresh = !root.exists();
    let dir = root.join(run);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if fresh {
        hide(&root);
    }
    let n = std::fs::read_dir(&dir).map(|r| r.count()).unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let stored = dir.join(format!("{n:06}-{name}"));
    // A rename on the same drive never copies, so the file is never half-moved.
    std::fs::rename(path, &stored).map_err(|e| if e.raw_os_error() == Some(32) { "in use by another program".to_string() } else { e.to_string() })?;
    let entry = Entry { original: path.display().to_string(), stored: stored.display().to_string(), size, at: mp_core::now_ms() };
    let line = serde_json::to_string(&entry).map_err(|e| e.to_string())? + "\n";
    let written = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(MANIFEST)).and_then(|mut f| f.write_all(line.as_bytes()));
    if let Err(e) = written {
        // Without a manifest entry the file could not be found again: put it back.
        let _ = std::fs::rename(&stored, path);
        return Err(format!("could not record the move: {e}"));
    }
    Ok(())
}

fn entries(dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(dir.join(MANIFEST)).map(|t| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()).unwrap_or_default()
}

fn drives() -> Vec<String> {
    (b'A'..=b'Z').map(|c| format!("{}:\\", c as char)).filter(|d| net_root(d).is_dir()).collect()
}

fn run_dir(id: &str) -> Option<PathBuf> {
    if !valid_run_id(id) {
        return None;
    }
    drives().into_iter().map(|d| net_root(&d).join(id)).find(|p| p.is_dir())
}

/// Every Safety Net run on every drive, newest first. Only files still present count.
pub fn runs() -> Vec<NetRun> {
    let mut out = Vec::new();
    for d in drives() {
        let Ok(rd) = std::fs::read_dir(net_root(&d)) else { continue };
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !valid_run_id(&id) || !e.path().is_dir() {
                continue;
            }
            let present: Vec<Entry> = entries(&e.path()).into_iter().filter(|x| Path::new(&x.stored).is_file()).collect();
            let created = present.iter().map(|x| x.at).min().unwrap_or_else(|| id.split('-').next().and_then(|t| t.parse().ok()).unwrap_or(0));
            out.push(NetRun { id, drive: d.clone(), created, files: present.len(), bytes: present.iter().map(|x| x.size).sum() });
        }
    }
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

/// Puts a run's files back where they were (all of them, or only `only`).
pub fn restore_run(id: &str, only: Option<&[String]>) -> RestoreReport {
    let mut rep = RestoreReport::default();
    let Some(dir) = run_dir(id) else {
        if let Some(o) = only {
            rep.missing.extend(o.iter().cloned());
        }
        return rep;
    };
    for e in entries(&dir) {
        if only.is_some_and(|o| !o.iter().any(|p| p.eq_ignore_ascii_case(&e.original))) {
            continue;
        }
        let (src, dst) = (Path::new(&e.stored), Path::new(&e.original));
        if !src.is_file() {
            rep.missing.push(e.original);
        } else if dst.exists() {
            rep.collisions.push(e.original);
        } else {
            let r = dst.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::rename(src, dst));
            match r {
                Ok(()) => rep.restored.push(e.original),
                Err(err) => rep.failed.push((e.original, err.to_string())),
            }
        }
    }
    remove_if_empty(&dir);
    rep
}

fn remove_if_empty(dir: &Path) {
    let has_files = std::fs::read_dir(dir).map(|r| r.flatten().any(|e| e.file_name() != MANIFEST)).unwrap_or(true);
    if !has_files {
        let _ = std::fs::remove_file(dir.join(MANIFEST));
        let _ = std::fs::remove_dir(dir);
        if let Some(root) = dir.parent() {
            let _ = std::fs::remove_dir(root); // only succeeds when no run is left
        }
    }
}

/// Permanently deletes a run's files. Returns (files, bytes) freed.
pub fn purge_run(id: &str) -> (usize, u64) {
    let Some(dir) = run_dir(id) else { return (0, 0) };
    let (mut n, mut bytes) = (0, 0);
    for e in entries(&dir) {
        // Only files inside this run's folder, as listed in its manifest.
        let p = Path::new(&e.stored);
        if p.parent() == Some(dir.as_path()) && std::fs::remove_file(p).is_ok() {
            n += 1;
            bytes += e.size;
        }
    }
    remove_if_empty(&dir);
    (n, bytes)
}

/// Purges runs older than `days` (the Safety Net's retention).
pub fn purge_older_than(days: u32) -> (usize, u64) {
    let cutoff = mp_core::now_ms() - days as i64 * 86_400_000;
    runs().into_iter().filter(|r| r.created < cutoff).map(|r| purge_run(&r.id)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// The path without the `\\?\` prefix canonical paths carry.
fn plain(p: &str) -> &str {
    p.strip_prefix(r"\\?\").unwrap_or(p)
}

/// Restores files from the Recycle Bin by original path, choosing the newest
/// copy deleted at or after `since_secs` (Unix seconds). Never overwrites.
pub fn restore_from_bin(paths: &[String], since_secs: i64) -> RestoreReport {
    let mut rep = RestoreReport::default();
    if paths.is_empty() {
        return rep;
    }
    let items = match trash::os_limited::list() {
        Ok(i) => i,
        Err(e) => {
            rep.failed = paths.iter().map(|p| (p.clone(), format!("could not read the Recycle Bin: {e}"))).collect();
            return rep;
        }
    };
    let mut chosen = Vec::new();
    for p in paths {
        let want = plain(p);
        let best = items.iter().filter(|i| i.time_deleted >= since_secs - 5 && plain(&i.original_path().to_string_lossy()).eq_ignore_ascii_case(want)).max_by_key(|i| i.time_deleted);
        match best {
            None => rep.missing.push(p.clone()),
            Some(_) if Path::new(p).exists() => rep.collisions.push(p.clone()),
            Some(i) => chosen.push(i.clone()),
        }
    }
    let wanted: Vec<String> = chosen.iter().map(|i| i.original_path().display().to_string()).collect();
    for chunk in chosen.chunks(200) {
        if let Err(e) = trash::os_limited::restore_all(chunk.to_vec()) {
            for i in chunk {
                let p = i.original_path();
                if !p.exists() {
                    rep.failed.push((p.display().to_string(), e.to_string()));
                }
            }
        }
    }
    for p in wanted {
        if Path::new(&p).exists() && !rep.failed.iter().any(|(f, _)| f == &p) {
            rep.restored.push(p);
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_roots_and_run_ids() {
        assert_eq!(drive_root(Path::new(r"c:\users\x\a.txt")).as_deref(), Some("C:\\"));
        assert_eq!(drive_root(Path::new(r"\\?\D:\big.iso")).as_deref(), Some("D:\\"));
        assert_eq!(drive_root(Path::new(r"\\server\share\a")), None);
        assert!(valid_run_id("1796524753978-1a2b"));
        assert!(!valid_run_id("../x"));
        assert!(!valid_run_id(""));
    }

    /// Safety Net round trip on the temp drive: move in, list, restore byte-identical.
    #[test]
    fn move_in_and_restore_is_byte_identical() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("big.bin");
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&f, &data).unwrap();
        let run = format!("test-{}", new_run_id());
        move_in(&run, &f, data.len() as u64).unwrap();
        assert!(!f.exists());
        let r = runs().into_iter().find(|r| r.id == run).expect("run listed");
        assert_eq!((r.files, r.bytes), (1, 100_000));
        // A new file at the original path is never overwritten.
        std::fs::write(&f, b"new").unwrap();
        let rep = restore_run(&run, None);
        assert_eq!(rep.collisions.len(), 1);
        std::fs::remove_file(&f).unwrap();
        let rep = restore_run(&run, None);
        assert_eq!(rep.restored.len(), 1, "{rep:?}");
        assert_eq!(std::fs::read(&f).unwrap(), data);
        assert!(run_dir(&run).is_none(), "emptied run folder is removed");
    }

    #[test]
    fn purge_deletes_only_listed_files() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("gone.bin");
        std::fs::write(&f, vec![7u8; 4096]).unwrap();
        let run = format!("test-{}", new_run_id());
        move_in(&run, &f, 4096).unwrap();
        assert_eq!(purge_run(&run), (1, 4096));
        assert!(run_dir(&run).is_none());
        assert_eq!(purge_run("../../windows"), (0, 0));
    }

    #[test]
    fn small_files_fit_the_system_bin() {
        let sys = PathBuf::from(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\x.txt");
        assert!(bin_accepts(&sys, 10));
        assert!(!bin_accepts(Path::new(r"\\server\share\x.txt"), 10));
    }

    /// Recycle then undo through the real Recycle Bin.
    #[test]
    #[ignore = "puts a small file in the real Recycle Bin and restores it"]
    fn recycle_then_restore_from_bin() {
        let d = tempfile::tempdir().unwrap();
        let f = std::fs::canonicalize(d.path()).unwrap().join("undo-me.txt");
        std::fs::write(&f, b"restore me exactly").unwrap();
        let since = mp_core::now_ms() / 1000;
        trash::delete(&f).unwrap();
        assert!(!f.exists());
        let p = f.display().to_string();
        let p = p.strip_prefix(r"\\?\").unwrap_or(&p).to_string();
        let rep = restore_from_bin(&[p], since);
        assert_eq!(rep.restored.len(), 1, "{rep:?}");
        assert_eq!(std::fs::read(&f).unwrap(), b"restore me exactly");
    }
}
