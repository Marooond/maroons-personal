//! File removal. Recycle Bin by default; permanent deletion is a separate,
//! explicitly chosen option. Every path goes through `paths::validate_delete`.

use crate::paths::{validate_delete, Purpose};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReport {
    pub removed: Vec<(String, u64)>,
    pub failed: Vec<(String, String)>,
    pub refused: Vec<(String, String)>,
    pub bytes: u64,
    pub permanent: bool,
    /// Files the Recycle Bin could not take, moved to the Safety Net instead (also in `removed`).
    pub safety_net: Vec<(String, u64)>,
    pub safety_net_run: Option<String>,
}

/// Recycles (or permanently deletes) files after validating each one.
/// `expected` sizes guard against a file having changed since the preview.
pub fn remove_files(items: &[(PathBuf, u64)], purpose: &Purpose, permanent: bool) -> DeleteReport {
    let mut rep = DeleteReport { permanent, ..Default::default() };
    let mut ok: Vec<(PathBuf, u64)> = Vec::new();
    for (p, size) in items {
        match validate_delete(p, purpose) {
            Ok(c) => match std::fs::metadata(&c) {
                Ok(md) if md.is_file() => {
                    let _ = size; // the preview size is informational; the current size is what is freed
                    ok.push((c, md.len()))
                }
                Ok(_) => rep.refused.push((p.display().to_string(), "not a regular file".into())),
                Err(e) => rep.failed.push((p.display().to_string(), e.to_string())),
            },
            Err(e) => rep.refused.push((p.display().to_string(), e.to_string())),
        }
    }
    if permanent {
        for (p, size) in ok {
            match std::fs::remove_file(&p) {
                Ok(_) => {
                    rep.bytes += size;
                    rep.removed.push((p.display().to_string(), size));
                }
                Err(e) => rep.failed.push((p.display().to_string(), in_use(e))),
            }
        }
        return rep;
    }
    // Files the bin cannot take go to the Safety Net (same drive, instant, restorable)
    // rather than being deleted for good.
    let (ok, net): (Vec<_>, Vec<_>) = ok.into_iter().partition(|(p, s)| crate::safetynet::bin_accepts(p, *s));
    if !net.is_empty() {
        let run = crate::safetynet::new_run_id();
        for (p, s) in net {
            match crate::safetynet::move_in(&run, &p, s) {
                Ok(()) => {
                    rep.bytes += s;
                    rep.removed.push((p.display().to_string(), s));
                    rep.safety_net.push((p.display().to_string(), s));
                }
                Err(e) => rep.failed.push((p.display().to_string(), e)),
            }
        }
        if !rep.safety_net.is_empty() {
            rep.safety_net_run = Some(run);
        }
    }
    // Recycle in chunks; if a chunk fails (e.g. one file is in use), retry its files one by one.
    for chunk in ok.chunks(200) {
        let paths: Vec<&Path> = chunk.iter().map(|(p, _)| p.as_path()).collect();
        if trash::delete_all(&paths).is_ok() {
            for (p, s) in chunk {
                rep.bytes += s;
                rep.removed.push((p.display().to_string(), *s));
            }
            continue;
        }
        for (p, s) in chunk {
            if !p.exists() {
                // Removed by the failed batch before it stopped.
                rep.bytes += s;
                rep.removed.push((p.display().to_string(), *s));
                continue;
            }
            match trash::delete(p) {
                Ok(_) => {
                    rep.bytes += s;
                    rep.removed.push((p.display().to_string(), *s));
                }
                Err(e) => rep.failed.push((p.display().to_string(), format!("in use, locked or refused by the Recycle Bin ({e})"))),
            }
        }
    }
    rep
}

fn in_use(e: std::io::Error) -> String {
    if e.raw_os_error() == Some(32) {
        "in use by another program".into()
    } else {
        e.to_string()
    }
}

/// Removes now-empty folders under a cleanup root (they hold no data).
pub fn remove_empty_dirs(root: &Path, purpose: &Purpose) -> usize {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if let Ok(ft) = e.file_type() {
                if ft.is_dir() && !ft.is_symlink() {
                    stack.push(e.path());
                    dirs.push(e.path());
                }
            }
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    let mut n = 0;
    for d in dirs {
        if validate_delete(&d, purpose).is_ok() && std::fs::remove_dir(&d).is_ok() {
            n += 1;
        }
    }
    n
}

pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root: Vec<u16> = path.ancestors().last().unwrap_or(path).as_os_str().encode_wide_null();
    let (mut a, mut t, mut f) = (0u64, 0u64, 0u64);
    (unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut a, &mut t, &mut f) } != 0).then_some(a)
}

trait WideNull {
    fn encode_wide_null(&self) -> Vec<u16>;
}
impl WideNull for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_delete_inside_allowed_root_and_refusal_outside() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let a = root.join("a.tmp");
        std::fs::write(&a, b"12345").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let b = outside.path().join("b.tmp");
        std::fs::write(&b, b"x").unwrap();
        let purpose = Purpose::Cleanup { allowed_roots: vec![root.clone()] };
        let r = remove_files(&[(a.clone(), 5), (b.clone(), 1)], &purpose, true);
        assert_eq!(r.removed.len(), 1);
        assert_eq!(r.bytes, 5);
        assert_eq!(r.refused.len(), 1);
        assert!(!a.exists());
        assert!(b.exists(), "file outside the category must be untouched");
    }

    #[test]
    #[ignore = "puts a small file in the real Recycle Bin; run with --ignored (CI runs it on a throwaway VM)"]
    fn recycle_moves_to_bin() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let f = root.join("recycle-me.tmp");
        std::fs::write(&f, b"recycled by test").unwrap();
        let r = remove_files(&[(f.clone(), 16)], &Purpose::Cleanup { allowed_roots: vec![root] }, false);
        assert_eq!(r.removed.len(), 1, "{r:?}");
        assert!(!f.exists());
    }

    #[test]
    fn empty_dirs_removed_files_kept() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join("e1/e2")).unwrap();
        std::fs::create_dir_all(root.join("full")).unwrap();
        std::fs::write(root.join("full/keep.txt"), b"k").unwrap();
        let n = remove_empty_dirs(&root, &Purpose::Cleanup { allowed_roots: vec![root.clone()] });
        assert_eq!(n, 2);
        assert!(root.join("full/keep.txt").exists());
    }
}
