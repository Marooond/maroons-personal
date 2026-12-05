//! Space analyser: a cancellable, read-only folder scan.
//!
//! * Reparse points (junctions, symlinks, OneDrive folders' reparse tags) are not followed.
//! * Cloud placeholders (recall-on-open / recall-on-data-access / offline) are never opened,
//!   so a scan cannot trigger a OneDrive download; their size is counted separately.
//! * Folders Windows refuses to list are counted as skipped, not guessed.

use serde::Serialize;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

pub const ATTR_REPARSE: u32 = 0x400;
pub const ATTR_OFFLINE: u32 = 0x1000;
pub const ATTR_RECALL_ON_OPEN: u32 = 0x40000;
pub const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x400000;
pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;

pub fn is_cloud_placeholder(attrs: u32) -> bool {
    attrs & (ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS) != 0
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub dirs: u64,
    pub children: Vec<Node>,
    /// Size of children that were folded into "other" to bound memory.
    pub other_size: u64,
    pub skipped: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BigFile {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub root: Node,
    pub largest_files: Vec<BigFile>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub skipped_dirs: Vec<String>,
    pub reparse_points_skipped: u64,
    pub cloud_placeholders: u64,
    pub cloud_placeholder_bytes: u64,
    pub duration_ms: u64,
    pub cancelled: bool,
}

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub dirs: AtomicU64,
}

const MAX_CHILDREN: usize = 60;
const MAX_BIG_FILES: usize = 200;

struct Ctx<'a> {
    cancel: &'a AtomicBool,
    progress: &'a Progress,
    big: Vec<BigFile>,
    big_min: u64,
    skipped: Vec<String>,
    reparse: u64,
    cloud: u64,
    cloud_bytes: u64,
}

impl Ctx<'_> {
    fn add_big(&mut self, path: &Path, size: u64, modified: i64) {
        if self.big.len() >= MAX_BIG_FILES && size <= self.big_min {
            return;
        }
        self.big.push(BigFile { path: path.display().to_string(), size, modified });
        if self.big.len() > MAX_BIG_FILES * 2 {
            self.big.sort_by(|a, b| b.size.cmp(&a.size));
            self.big.truncate(MAX_BIG_FILES);
            self.big_min = self.big.last().map(|b| b.size).unwrap_or(0);
        }
    }
}

/// FILETIME (100 ns since 1601) → Unix ms.
pub fn filetime_to_ms(ft: u64) -> i64 {
    (ft as i64 - 116_444_736_000_000_000) / 10_000
}

fn scan_dir(path: &Path, ctx: &mut Ctx) -> Node {
    let mut node = Node {
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string()),
        path: path.display().to_string(),
        ..Default::default()
    };
    ctx.progress.dirs.fetch_add(1, Ordering::Relaxed);
    let rd = match std::fs::read_dir(path) {
        Ok(r) => r,
        Err(_) => {
            node.skipped = true;
            if ctx.skipped.len() < 500 {
                ctx.skipped.push(node.path.clone());
            }
            return node;
        }
    };
    let mut children = Vec::new();
    for entry in rd.flatten() {
        if ctx.cancel.load(Ordering::Relaxed) {
            break;
        }
        // On Windows, DirEntry::metadata uses the data FindNextFile already returned: no extra open.
        let Ok(md) = entry.metadata() else { continue };
        let attrs = md.file_attributes();
        if attrs & ATTR_REPARSE != 0 {
            ctx.reparse += 1;
            continue;
        }
        if md.is_dir() {
            let child = scan_dir(&entry.path(), ctx);
            node.size += child.size;
            node.files += child.files;
            node.dirs += child.dirs + 1;
            children.push(child);
        } else {
            if is_cloud_placeholder(attrs) {
                ctx.cloud += 1;
                ctx.cloud_bytes += md.len();
                continue;
            }
            let size = md.file_size();
            node.size += size;
            node.files += 1;
            ctx.progress.files.fetch_add(1, Ordering::Relaxed);
            ctx.progress.bytes.fetch_add(size, Ordering::Relaxed);
            if size >= 1 << 20 {
                ctx.add_big(&entry.path(), size, filetime_to_ms(md.last_write_time()));
            }
        }
    }
    children.sort_by(|a, b| b.size.cmp(&a.size));
    if children.len() > MAX_CHILDREN {
        node.other_size = children[MAX_CHILDREN..].iter().map(|c| c.size).sum();
        children.truncate(MAX_CHILDREN);
    }
    node.children = children;
    node
}

pub fn scan(root: &Path, cancel: &AtomicBool, progress: &Progress) -> ScanResult {
    let t = Instant::now();
    let mut ctx = Ctx { cancel, progress, big: Vec::new(), big_min: 0, skipped: Vec::new(), reparse: 0, cloud: 0, cloud_bytes: 0 };
    let node = scan_dir(root, &mut ctx);
    ctx.big.sort_by(|a, b| b.size.cmp(&a.size));
    ctx.big.truncate(MAX_BIG_FILES);
    ScanResult {
        total_files: node.files,
        total_bytes: node.size,
        root: node,
        largest_files: ctx.big,
        skipped_dirs: ctx.skipped,
        reparse_points_skipped: ctx.reparse,
        cloud_placeholders: ctx.cloud,
        cloud_placeholder_bytes: ctx.cloud_bytes,
        duration_ms: t.elapsed().as_millis() as u64,
        cancelled: cancel.load(Ordering::Relaxed),
    }
}

/// Size, count and file list of a folder (used for cleanup previews).
pub fn list_files(root: &Path, recurse: bool, min_age_ms: Option<i64>, cancel: &AtomicBool) -> Vec<(PathBuf, u64, i64)> {
    let mut out = Vec::new();
    let now = mp_core::now_ms();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            let attrs = md.file_attributes();
            if attrs & ATTR_REPARSE != 0 || is_cloud_placeholder(attrs) {
                continue;
            }
            if md.is_dir() {
                if recurse {
                    stack.push(e.path());
                }
                continue;
            }
            let modified = filetime_to_ms(md.last_write_time());
            if let Some(age) = min_age_ms {
                if now - modified < age {
                    continue;
                }
            }
            out.push((e.path(), md.file_size(), modified));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_sizes_and_largest_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/big.bin"), vec![0u8; 2 << 20]).unwrap();
        std::fs::write(d.path().join("a/small.txt"), b"hello").unwrap();
        std::fs::write(d.path().join("top.txt"), b"x").unwrap();
        let cancel = AtomicBool::new(false);
        let p = Progress::default();
        let r = scan(d.path(), &cancel, &p);
        assert_eq!(r.total_files, 3);
        assert_eq!(r.total_bytes, (2 << 20) + 6);
        assert_eq!(r.root.children[0].name, "a");
        assert_eq!(r.largest_files.len(), 1);
        assert!(r.largest_files[0].path.ends_with("big.bin"));
        assert!(!r.cancelled);
    }

    #[test]
    fn cancel_stops_early() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..50 {
            std::fs::write(d.path().join(format!("{i}.txt")), b"x").unwrap();
        }
        let cancel = AtomicBool::new(true);
        let r = scan(d.path(), &cancel, &Progress::default());
        assert!(r.cancelled);
        assert!(r.total_files < 50);
    }

    #[test]
    fn placeholder_attribute_detection() {
        assert!(is_cloud_placeholder(ATTR_RECALL_ON_DATA_ACCESS));
        assert!(is_cloud_placeholder(ATTR_OFFLINE | 0x20));
        assert!(!is_cloud_placeholder(0x20));
    }

    #[test]
    fn filetime_conversion() {
        assert_eq!(filetime_to_ms(116_444_736_000_000_000), 0);
    }
}
