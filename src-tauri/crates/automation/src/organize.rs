//! File organiser: plan (dry run) → execute → undo by log. Never overwrites,
//! never follows links, skips in-progress downloads and cloud placeholders.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// Into sub-folders by file type (Images, Documents, …).
    Type,
    /// Into sub-folders by modified date (YYYY-MM).
    Month,
    /// Files matching `pattern` into the `target` sub-folder.
    Pattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Move,
    Copy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeSpec {
    pub folder: String,
    pub by: By,
    pub mode: Mode,
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub target: String,
    /// Leave files younger than this alone (they may still be downloading).
    #[serde(default)]
    pub min_age_hours: u32,
}

impl OrganizeSpec {
    pub fn downloads_by_type(folder: &str) -> Self {
        Self { folder: folder.into(), by: By::Type, mode: Mode::Move, pattern: String::new(), target: String::new(), min_age_hours: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub from: String,
    pub to: String,
    pub size: u64,
}

const CATEGORIES: &[(&str, &[&str])] = &[
    ("Images", &["jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "svg", "tif", "tiff", "raw", "ico", "avif"]),
    ("Videos", &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "flv"]),
    ("Music", &["mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus"]),
    ("Documents", &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "odt", "ods", "odp", "csv", "md", "epub"]),
    ("Archives", &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "iso"]),
    ("Installers", &["exe", "msi", "msix", "appx", "appxbundle", "msixbundle"]),
    ("Code", &["py", "js", "ts", "json", "html", "css", "rs", "c", "cpp", "h", "java", "sh", "ps1", "bat", "xml", "yml", "yaml"]),
];

/// Partial downloads and temp files are never moved.
const IN_PROGRESS: &[&str] = &["crdownload", "part", "partial", "download", "tmp", "opdownload"];

pub fn category(ext: &str) -> &'static str {
    let e = ext.to_ascii_lowercase();
    CATEGORIES.iter().find(|(_, xs)| xs.contains(&e.as_str())).map(|(c, _)| *c).unwrap_or("Other")
}

/// Case-insensitive glob with `*` and `?`.
pub fn glob(pattern: &str, name: &str) -> bool {
    fn m(p: &[u8], n: &[u8]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some(b'*'), _) => m(&p[1..], n) || (!n.is_empty() && m(p, &n[1..])),
            (Some(b'?'), Some(_)) => m(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => m(&p[1..], &n[1..]),
            _ => false,
        }
    }
    m(pattern.as_bytes(), name.as_bytes())
}

fn safe_target(t: &str) -> bool {
    !t.is_empty() && t.len() <= 80 && !t.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) && t != "." && t != ".."
}

pub fn validate(spec: &OrganizeSpec) -> Result<(), String> {
    let f = Path::new(&spec.folder);
    if !f.is_absolute() || !f.is_dir() {
        return Err(format!("{} is not a folder", spec.folder));
    }
    if spec.by == By::Pattern {
        if spec.pattern.trim().is_empty() {
            return Err("enter a pattern such as *.pdf".into());
        }
        if !safe_target(&spec.target) {
            return Err("the target must be a single sub-folder name".into());
        }
    }
    Ok(())
}

/// Builds the dry-run plan: only files directly in the folder.
pub fn plan(spec: &OrganizeSpec, now_ms: i64) -> Result<Vec<PlanItem>, String> {
    use std::os::windows::fs::MetadataExt;
    validate(spec)?;
    let root = PathBuf::from(&spec.folder);
    let mut out = Vec::new();
    let rd = std::fs::read_dir(&root).map_err(|e| e.to_string())?;
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        let attrs = md.file_attributes();
        // hidden, system, reparse, offline / cloud-only placeholders
        if attrs & (0x2 | 0x4 | 0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let ext = Path::new(&name).extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if IN_PROGRESS.contains(&ext.as_str()) || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let modified = (md.last_write_time() as i64 - 116_444_736_000_000_000) / 10_000;
        if spec.min_age_hours > 0 && now_ms - modified < spec.min_age_hours as i64 * 3_600_000 {
            continue;
        }
        let sub = match spec.by {
            By::Type => category(&ext).to_string(),
            By::Month => {
                use chrono::{Datelike, Local, TimeZone};
                match Local.timestamp_millis_opt(modified).single() {
                    Some(t) => format!("{:04}-{:02}", t.year(), t.month()),
                    None => continue,
                }
            }
            By::Pattern => {
                if !glob(spec.pattern.trim(), &name) {
                    continue;
                }
                spec.target.clone()
            }
        };
        out.push(PlanItem { from: e.path().display().to_string(), to: root.join(&sub).join(&name).display().to_string(), size: md.len() });
    }
    out.sort_by(|a, b| a.from.to_lowercase().cmp(&b.from.to_lowercase()));
    Ok(out)
}

/// A free name: "file.txt", "file (1).txt", "file (2).txt"…
pub fn free_name(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 1..10_000 {
        let c = p.with_file_name(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    p.with_file_name(format!("{stem} ({}){ext}", std::process::id()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub from: String,
    pub to: String,
    pub ok: bool,
    pub error: Option<String>,
}

/// Executes a plan. Files that changed since the plan (gone, now a link) are skipped.
pub fn execute(items: &[PlanItem], mode: Mode) -> Vec<Done> {
    let mut out = Vec::new();
    for it in items {
        let from = Path::new(&it.from);
        let r = (|| -> Result<PathBuf, String> {
            let md = std::fs::symlink_metadata(from).map_err(|_| "no longer exists".to_string())?;
            if !md.is_file() {
                return Err("no longer a regular file".into());
            }
            let to = free_name(Path::new(&it.to));
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            match mode {
                Mode::Move => std::fs::rename(from, &to).map_err(|e| if e.raw_os_error() == Some(32) { "in use by another program".into() } else { e.to_string() })?,
                Mode::Copy => {
                    std::fs::copy(from, &to).map_err(|e| e.to_string())?;
                }
            }
            Ok(to)
        })();
        out.push(match r {
            Ok(to) => Done { from: it.from.clone(), to: to.display().to_string(), ok: true, error: None },
            Err(e) => Done { from: it.from.clone(), to: it.to.clone(), ok: false, error: Some(e) },
        });
    }
    out
}

/// Undo by log: moves each file back if it is still where we put it and the
/// original name is free. Copies are undone by removing the copy only if it is unchanged in size.
pub fn undo(done: &[Done], mode: Mode) -> Vec<Done> {
    let mut out = Vec::new();
    for d in done.iter().filter(|d| d.ok).rev() {
        let (to, from) = (Path::new(&d.to), Path::new(&d.from));
        let r: Result<(), String> = match mode {
            Mode::Move if !to.exists() => Err("the moved file is no longer there".into()),
            Mode::Move if from.exists() => Err("a file with the original name exists again".into()),
            Mode::Move => std::fs::rename(to, from).map_err(|e| e.to_string()),
            Mode::Copy => match (std::fs::metadata(to), std::fs::metadata(from)) {
                (Ok(a), Ok(b)) if a.len() == b.len() => std::fs::remove_file(to).map_err(|e| e.to_string()),
                _ => Err("the copy changed or the original is gone; left in place".into()),
            },
        };
        out.push(Done { from: d.to.clone(), to: d.from.clone(), ok: r.is_ok(), error: r.err() });
    }
    // Remove sub-folders the run created that are now empty (remove_dir only removes empty ones).
    let mut dirs: Vec<&Path> = done.iter().filter(|d| d.ok).filter_map(|d| Path::new(&d.to).parent()).collect();
    dirs.sort();
    dirs.dedup();
    for d in dirs {
        let _ = std::fs::remove_dir(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_and_globs() {
        assert_eq!(category("PDF"), "Documents");
        assert_eq!(category("msi"), "Installers");
        assert_eq!(category("weird"), "Other");
        assert!(glob("*.pdf", "Invoice.PDF"));
        assert!(glob("report-??.txt", "report-01.txt"));
        assert!(!glob("*.pdf", "a.pdf.exe"));
    }

    /// Acceptance: "Downloads → sort by type" previews, runs, and undoes correctly.
    #[test]
    fn downloads_by_type_plan_run_undo() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::write(root.join("photo.JPG"), b"img").unwrap();
        std::fs::write(root.join("setup.exe"), b"exe").unwrap();
        std::fs::write(root.join("notes.pdf"), b"pdf").unwrap();
        std::fs::write(root.join("big.zip.crdownload"), b"partial").unwrap();
        std::fs::create_dir_all(root.join("Images")).unwrap();
        std::fs::write(root.join("Images").join("photo.JPG"), b"existing").unwrap();
        let spec = OrganizeSpec::downloads_by_type(&root.display().to_string());

        let p = plan(&spec, 0).unwrap();
        let names: Vec<_> = p.iter().map(|i| Path::new(&i.to).strip_prefix(root).unwrap().display().to_string()).collect();
        assert_eq!(names, vec![r"Documents\notes.pdf", r"Images\photo.JPG", r"Installers\setup.exe"]);
        // The dry run changed nothing.
        assert!(root.join("photo.JPG").exists());

        let done = execute(&p, Mode::Move);
        assert!(done.iter().all(|d| d.ok), "{done:?}");
        assert!(root.join("Images").join("photo (1).JPG").exists(), "never overwrites");
        assert_eq!(std::fs::read(root.join("Images").join("photo.JPG")).unwrap(), b"existing");
        assert!(root.join("big.zip.crdownload").exists(), "in-progress downloads are skipped");

        let u = undo(&done, Mode::Move);
        assert!(u.iter().all(|d| d.ok), "{u:?}");
        for f in ["photo.JPG", "setup.exe", "notes.pdf"] {
            assert!(root.join(f).exists(), "{f} restored");
        }
        assert!(!root.join("Documents").exists(), "emptied folder created by the run is removed");
        assert!(root.join("Images").exists(), "a folder that still holds files is kept");
    }

    #[test]
    fn pattern_mode_validates_target() {
        let d = tempfile::tempdir().unwrap();
        let mut s = OrganizeSpec::downloads_by_type(&d.path().display().to_string());
        s.by = By::Pattern;
        s.pattern = "*.pdf".into();
        s.target = "..\\escape".into();
        assert!(validate(&s).is_err());
        s.target = "PDFs".into();
        assert!(validate(&s).is_ok());
    }
}
