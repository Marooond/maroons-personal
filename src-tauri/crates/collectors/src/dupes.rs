//! Exact duplicate finder: group by size → partial BLAKE3 (first + last 64 KiB)
//! → full BLAKE3. Read-only. Cloud placeholders are never opened; hard links
//! to the same file are recognised (same volume + file index) and not reported
//! as duplicates. Nothing is ever selected for deletion here.

use crate::fsscan::{filetime_to_ms, is_cloud_placeholder, ATTR_REPARSE};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const PARTIAL: u64 = 64 * 1024;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DupFile {
    pub path: String,
    pub modified: i64,
    pub created: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DupGroup {
    pub size: u64,
    pub hash: String,
    pub files: Vec<DupFile>,
    /// Bytes that removing all but one copy would free.
    pub wasted: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DupResult {
    pub groups: Vec<DupGroup>,
    pub files_scanned: u64,
    pub bytes_hashed: u64,
    pub cloud_placeholders_skipped: u64,
    pub hard_links_ignored: u64,
    pub unreadable: u64,
    pub cancelled: bool,
}

#[derive(Default)]
pub struct DupProgress {
    pub stage: AtomicU64, // 0 listing, 1 partial hash, 2 full hash
    pub files: AtomicU64,
    pub hashed: AtomicU64,
}

#[derive(Clone, Debug)]
pub struct DupOptions {
    pub roots: Vec<PathBuf>,
    pub min_size: u64,
    /// Lower-cased path prefixes never scanned (system and app folders).
    pub exclude: Vec<String>,
}

struct Cand {
    path: PathBuf,
    modified: i64,
    created: i64,
}

fn file_id(f: &File) -> Option<(u32, u64)> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    (unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) } != 0)
        .then(|| (info.dwVolumeSerialNumber, ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64))
}

fn hash_partial(path: &Path, size: u64) -> std::io::Result<([u8; 32], Option<(u32, u64)>)> {
    let mut f = File::open(path)?;
    let id = file_id(&f);
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; PARTIAL as usize];
    let n = f.read(&mut buf)?;
    h.update(&buf[..n]);
    if size > PARTIAL * 2 {
        f.seek(SeekFrom::End(-(PARTIAL as i64)))?;
        let n = f.read(&mut buf)?;
        h.update(&buf[..n]);
    }
    Ok((*h.finalize().as_bytes(), id))
}

fn hash_full(path: &Path, cancel: &AtomicBool, progress: &DupProgress) -> std::io::Result<Option<[u8; 32]>> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        progress.hashed.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(Some(*h.finalize().as_bytes()))
}

pub fn find(opts: &DupOptions, cancel: &AtomicBool, progress: &DupProgress) -> DupResult {
    let mut res = DupResult::default();
    // 1. List candidate files.
    let mut by_size: HashMap<u64, Vec<Cand>> = HashMap::new();
    let mut stack: Vec<PathBuf> = opts.roots.clone();
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            res.cancelled = true;
            return res;
        }
        let low = dir.display().to_string().to_ascii_lowercase();
        if opts.exclude.iter().any(|e| low.starts_with(e)) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            let attrs = md.file_attributes();
            if attrs & ATTR_REPARSE != 0 {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
                continue;
            }
            if is_cloud_placeholder(attrs) {
                res.cloud_placeholders_skipped += 1;
                continue;
            }
            let size = md.file_size();
            if size < opts.min_size.max(1) {
                continue;
            }
            res.files_scanned += 1;
            progress.files.fetch_add(1, Ordering::Relaxed);
            by_size.entry(size).or_default().push(Cand {
                path: e.path(),
                modified: filetime_to_ms(md.last_write_time()),
                created: filetime_to_ms(md.creation_time()),
            });
        }
    }
    by_size.retain(|_, v| v.len() > 1);

    // 2. Partial hash within each size group; drop hard links to the same file.
    progress.stage.store(1, Ordering::Relaxed);
    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<Cand>> = HashMap::new();
    for (size, cands) in by_size {
        let mut seen_ids = std::collections::HashSet::new();
        for c in cands {
            if cancel.load(Ordering::Relaxed) {
                res.cancelled = true;
                return res;
            }
            match hash_partial(&c.path, size) {
                Ok((h, id)) => {
                    if let Some(id) = id {
                        if !seen_ids.insert(id) {
                            res.hard_links_ignored += 1;
                            continue;
                        }
                    }
                    by_partial.entry((size, h)).or_default().push(c);
                }
                Err(_) => res.unreadable += 1,
            }
        }
    }
    by_partial.retain(|_, v| v.len() > 1);

    // 3. Full hash to confirm.
    progress.stage.store(2, Ordering::Relaxed);
    let mut groups: HashMap<(u64, [u8; 32]), Vec<Cand>> = HashMap::new();
    for ((size, _), cands) in by_partial {
        for c in cands {
            match hash_full(&c.path, cancel, progress) {
                Ok(Some(h)) => {
                    res.bytes_hashed += size;
                    groups.entry((size, h)).or_default().push(c);
                }
                Ok(None) => {
                    res.cancelled = true;
                    return res;
                }
                Err(_) => res.unreadable += 1,
            }
        }
    }
    let mut out: Vec<DupGroup> = groups
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|((size, h), v)| DupGroup {
            size,
            hash: blake3::Hash::from(h).to_hex().to_string(),
            wasted: size * (v.len() as u64 - 1),
            files: v.into_iter().map(|c| DupFile { path: c.path.display().to_string(), modified: c.modified, created: c.created }).collect(),
        })
        .collect();
    out.sort_by(|a, b| b.wasted.cmp(&a.wasted));
    for g in &mut out {
        g.files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    res.groups = out;
    res
}

/// Default exclusions: Windows, program and app-data folders.
pub fn default_excludes() -> Vec<String> {
    let mut v = vec![];
    for var in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "LOCALAPPDATA", "APPDATA"] {
        if let Ok(p) = std::env::var(var) {
            v.push(p.to_ascii_lowercase());
        }
    }
    v.push("c:\\$recycle.bin".into());
    v.push("c:\\system volume information".into());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(root: &Path) -> DupOptions {
        DupOptions { roots: vec![root.to_path_buf()], min_size: 1, exclude: vec![] }
    }

    /// Acceptance: exact groups with zero false positives on known data.
    #[test]
    fn finds_exact_groups_without_false_positives() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("x/y")).unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(r.join("a.bin"), &big).unwrap();
        std::fs::write(r.join("x/a-copy.bin"), &big).unwrap();
        std::fs::write(r.join("x/y/a-copy2.bin"), &big).unwrap();
        // Same size and same first/last 64 KiB, different middle: must NOT match.
        let mut tricky = big.clone();
        tricky[150_000] ^= 0xFF;
        std::fs::write(r.join("tricky.bin"), &tricky).unwrap();
        // Same size, different content.
        std::fs::write(r.join("s1.txt"), b"hello world").unwrap();
        std::fs::write(r.join("s2.txt"), b"hello there").unwrap();
        // A true small pair.
        std::fs::write(r.join("p1.txt"), b"same!").unwrap();
        std::fs::write(r.join("x/p2.txt"), b"same!").unwrap();

        let res = find(&opts(r), &AtomicBool::new(false), &DupProgress::default());
        assert_eq!(res.groups.len(), 2, "{:#?}", res.groups);
        let g0 = &res.groups[0];
        assert_eq!(g0.files.len(), 3);
        assert_eq!(g0.wasted, 600_000);
        assert!(g0.files.iter().all(|f| !f.path.ends_with("tricky.bin")));
        assert_eq!(res.groups[1].files.len(), 2);
    }

    #[test]
    fn hard_links_are_not_duplicates() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("orig.bin"), vec![7u8; 4096]).unwrap();
        std::fs::hard_link(d.path().join("orig.bin"), d.path().join("link.bin")).unwrap();
        let res = find(&opts(d.path()), &AtomicBool::new(false), &DupProgress::default());
        assert!(res.groups.is_empty());
        assert_eq!(res.hard_links_ignored, 1);
    }

    #[test]
    fn excluded_folders_are_skipped() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("skip")).unwrap();
        std::fs::write(d.path().join("a.txt"), b"dup").unwrap();
        std::fs::write(d.path().join("skip/b.txt"), b"dup").unwrap();
        let mut o = opts(d.path());
        o.exclude = vec![d.path().join("skip").display().to_string().to_ascii_lowercase()];
        assert!(find(&o, &AtomicBool::new(false), &DupProgress::default()).groups.is_empty());
    }
}
