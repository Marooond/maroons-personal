//! Storage: drives, space analyser, duplicate finder, temp cleanup, Recycle Bin.

use super::internal;
use crate::state::AppState;
use mp_actions::cleanup::{self, CategoryPreview};
use mp_actions::paths::{validate_delete, Purpose};
use mp_actions::{Action, Issued};
use mp_collectors::dupes::{self, DupOptions, DupProgress};
use mp_collectors::fsscan::{self, Node, Progress, ScanResult};
use mp_core::AppError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

#[tauri::command]
pub async fn get_drives() -> Result<Vec<mp_collectors::drives::DriveInfo>, AppError> {
    tauri::async_runtime::spawn_blocking(mp_collectors::drives::drives).await.map_err(internal)
}

#[tauri::command]
pub fn get_job(state: S, id: String) -> Result<Value, AppError> {
    let j = state.jobs.get(&id).ok_or_else(|| AppError::NotFound("job not found".into()))?;
    let st = j.state.read().clone();
    Ok(json!({ "id": j.id, "kind": j.kind, "started": j.started, "state": st }))
}

#[tauri::command]
pub fn cancel_job(state: S, id: String) -> bool {
    state.jobs.cancel(&id)
}

fn existing_dir(p: &str) -> Result<PathBuf, AppError> {
    let pb = PathBuf::from(p);
    if !pb.is_absolute() || !pb.is_dir() {
        return Err(AppError::Invalid(format!("{p} is not a folder")));
    }
    Ok(pb)
}

// ---- space analyser -------------------------------------------------------------------

/// Trims a node to `depth` levels for transfer to the UI.
fn trim(n: &Node, depth: usize) -> Node {
    Node {
        children: if depth == 0 { vec![] } else { n.children.iter().map(|c| trim(c, depth - 1)).collect() },
        ..n.clone()
    }
}

#[tauri::command]
pub fn start_space_scan(app: tauri::AppHandle, state: S, path: String) -> Result<String, AppError> {
    let root = existing_dir(&path)?;
    let progress = Arc::new(Progress::default());
    let p2 = progress.clone();
    Ok(state.jobs.spawn(
        app,
        "space-scan",
        move || json!({ "files": p2.files.load(Ordering::Relaxed), "bytes": p2.bytes.load(Ordering::Relaxed), "dirs": p2.dirs.load(Ordering::Relaxed) }),
        move |cancel| {
            let r: ScanResult = fsscan::scan(&root, &cancel, &progress);
            // Two levels go to the UI; drilling deeper rescans that folder (scan_folder_node).
            Ok(json!({
                "root": trim(&r.root, 2),
                "largestFiles": r.largest_files,
                "totalFiles": r.total_files,
                "totalBytes": r.total_bytes,
                "skippedDirs": r.skipped_dirs.len(),
                "skippedSample": r.skipped_dirs.iter().take(20).collect::<Vec<_>>(),
                "reparsePointsSkipped": r.reparse_points_skipped,
                "cloudPlaceholders": r.cloud_placeholders,
                "cloudPlaceholderBytes": r.cloud_placeholder_bytes,
                "durationMs": r.duration_ms,
                "cancelled": r.cancelled,
            }))
        },
    ))
}

/// Drill-down: rescans just this folder and returns two levels.
#[tauri::command]
pub async fn scan_folder_node(path: String) -> Result<Value, AppError> {
    let root = existing_dir(&path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let r = fsscan::scan(&root, &cancel, &Progress::default());
        Ok(json!({ "root": trim(&r.root, 2), "largestFiles": r.largest_files.into_iter().take(50).collect::<Vec<_>>() }))
    })
    .await
    .map_err(internal)?
}

#[tauri::command]
pub fn reveal_path(path: String) -> Result<(), AppError> {
    mp_actions::shell::reveal(Path::new(&path))
}

// ---- duplicates --------------------------------------------------------------------------

#[tauri::command]
pub fn start_duplicate_scan(app: tauri::AppHandle, state: S, roots: Vec<String>, min_size: u64, include_app_folders: bool) -> Result<String, AppError> {
    if roots.is_empty() || roots.len() > 20 {
        return Err(AppError::Invalid("choose 1–20 folders".into()));
    }
    let roots: Vec<PathBuf> = roots.iter().map(|r| existing_dir(r)).collect::<Result<_, _>>()?;
    let mut exclude = dupes::default_excludes();
    if include_app_folders {
        // Even then, Windows and Program Files stay excluded.
        exclude.retain(|e| !e.contains("appdata"));
    }
    let opts = DupOptions { roots, min_size: min_size.max(1), exclude };
    let progress = Arc::new(DupProgress::default());
    let p2 = progress.clone();
    Ok(state.jobs.spawn(
        app,
        "duplicates",
        move || json!({ "stage": p2.stage.load(Ordering::Relaxed), "files": p2.files.load(Ordering::Relaxed), "hashedBytes": p2.hashed.load(Ordering::Relaxed) }),
        move |cancel| Ok(serde_json::to_value(dupes::find(&opts, &cancel, &progress)).map_err(|e| e.to_string())?),
    ))
}

/// Recycle (or permanently delete) files the user picked one by one.
#[tauri::command]
pub fn prepare_delete_files(state: S, paths: Vec<String>, permanent: bool) -> Result<Issued, AppError> {
    if paths.is_empty() || paths.len() > 5000 {
        return Err(AppError::Invalid("select between 1 and 5000 files".into()));
    }
    let mut items = Vec::new();
    let mut total = 0u64;
    for p in &paths {
        let canon = validate_delete(Path::new(p), &Purpose::UserSelected)?;
        let md = std::fs::metadata(&canon)?;
        if !md.is_file() {
            return Err(AppError::Refused(format!("{p} is not a file")));
        }
        total += md.len();
        items.push(json!({ "path": canon.display().to_string().trim_start_matches(r"\\?\"), "size": md.len() }));
    }
    let preview = json!({
        "title": if permanent { format!("Permanently delete {} file(s)?", paths.len()) } else { format!("Move {} file(s) to the Recycle Bin?", paths.len()) },
        "files": items,
        "totalBytes": total,
        "warning": if permanent { "Permanent deletion cannot be undone. The files will not go to the Recycle Bin." } else { "You can restore them from the Recycle Bin." },
    });
    Ok(state.tokens.issue(Action::Custom { name: "delete_files".into(), payload: json!({ "paths": paths, "permanent": permanent }) }, preview))
}

// ---- temp cleanup ------------------------------------------------------------------------

pub struct CleanupPreview {
    pub previews: Vec<CategoryPreview>,
}

#[tauri::command]
pub fn start_cleanup_preview(app: tauri::AppHandle, state: S) -> Result<String, AppError> {
    let st = state.inner().clone();
    let counter = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let c2 = counter.clone();
    let id_cell: Arc<parking_lot::Mutex<Option<String>>> = Arc::new(parking_lot::Mutex::new(None));
    let id_cell2 = id_cell.clone();
    let id = state.jobs.spawn(
        app,
        "cleanup-preview",
        move || json!({ "categoriesDone": c2.load(Ordering::Relaxed) }),
        move |cancel| {
            let running: Vec<String> = mp_collectors::process::snapshot().map(|s| s.into_iter().map(|p| p.name).collect()).unwrap_or_default();
            let mut previews = Vec::new();
            for c in cleanup::categories() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                previews.push(cleanup::preview(&c, &running, &cancel));
                counter.fetch_add(1, Ordering::Relaxed);
            }
            let out = serde_json::to_value(&previews).map_err(|e| e.to_string())?;
            // Keep the exact file lists server-side; execution uses only these.
            for _ in 0..50 {
                if let Some(id) = id_cell2.lock().clone() {
                    st.jobs.blobs.lock().insert(id, Arc::new(CleanupPreview { previews }));
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let rb = cleanup::recycle_bin();
            Ok(json!({ "categories": out, "recycleBin": rb.map(|(b, n)| json!({ "bytes": b, "items": n })) }))
        },
    );
    *id_cell.lock() = Some(id.clone());
    Ok(id)
}

#[tauri::command]
pub fn prepare_cleanup(state: S, preview_id: String, categories: Vec<String>, permanent: bool) -> Result<Issued, AppError> {
    let blob = state.jobs.blobs.lock().get(&preview_id).cloned().ok_or_else(|| AppError::NotFound("The preview expired. Scan again.".into()))?;
    let pv = blob.downcast_ref::<CleanupPreview>().ok_or_else(|| AppError::Internal("bad preview".into()))?;
    let chosen: Vec<&CategoryPreview> = pv.previews.iter().filter(|p| categories.contains(&p.category.id.to_string()) && p.available).collect();
    if chosen.is_empty() {
        return Err(AppError::Invalid("Choose at least one available category".into()));
    }
    let files: u64 = chosen.iter().map(|p| p.files).sum();
    let bytes: u64 = chosen.iter().map(|p| p.bytes).sum();
    let preview = json!({
        "title": if permanent { "Permanently delete these files?" } else { "Move these files to the Recycle Bin?" },
        "categories": chosen.iter().map(|p| json!({ "name": p.category.name, "files": p.files, "bytes": p.bytes, "whatYouLose": p.category.what_you_lose })).collect::<Vec<_>>(),
        "files": files,
        "totalBytes": bytes,
        "warning": if permanent { "Permanent deletion cannot be undone and frees the space immediately." } else { "Recycled files still use disk space until the Recycle Bin is emptied. Files in use are skipped." },
    });
    Ok(state.tokens.issue(Action::Custom { name: "cleanup".into(), payload: json!({ "previewId": preview_id, "categories": categories, "permanent": permanent }) }, preview))
}

pub fn execute_cleanup(state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let preview_id = payload["previewId"].as_str().unwrap_or_default();
    let permanent = payload["permanent"].as_bool().unwrap_or(false);
    let cats: Vec<String> = serde_json::from_value(payload["categories"].clone())?;
    let blob = state.jobs.blobs.lock().remove(preview_id).ok_or_else(|| AppError::NotFound("The preview expired. Scan again.".into()))?;
    let pv = blob.downcast_ref::<CleanupPreview>().ok_or_else(|| AppError::Internal("bad preview".into()))?;
    let rep = cleanup::run(&pv.previews, &cats, permanent);
    let summary = format!(
        "{} {} file(s), {} {}",
        if permanent { "Deleted" } else { "Recycled" },
        rep.removed.len(),
        mp_core::units::fmt_bytes(rep.estimated_bytes),
        if permanent { "freed" } else { "moved to the Recycle Bin (space is freed when the bin is emptied)" }
    );
    Ok((summary, serde_json::to_value(&rep)?))
}

// ---- Recycle Bin -------------------------------------------------------------------------

#[tauri::command]
pub fn get_recycle_bin() -> Option<Value> {
    cleanup::recycle_bin().map(|(b, n)| json!({ "bytes": b, "items": n }))
}

#[tauri::command]
pub fn prepare_empty_recycle_bin(state: S) -> Result<Issued, AppError> {
    let (bytes, items) = cleanup::recycle_bin().ok_or_else(|| AppError::Internal("Could not read the Recycle Bin".into()))?;
    if items == 0 {
        return Err(AppError::Invalid("The Recycle Bin is already empty".into()));
    }
    let preview = json!({
        "title": "Empty the Recycle Bin?",
        "note": format!("{items} item(s), {} on all drives.", mp_core::units::fmt_bytes(bytes)),
        "warning": "Emptying the Recycle Bin permanently deletes everything in it. This cannot be undone.",
        "totalBytes": bytes,
    });
    Ok(state.tokens.issue(Action::Custom { name: "empty_recycle_bin".into(), payload: json!({ "bytes": bytes, "items": items }) }, preview))
}

pub fn execute_empty_bin(payload: &Value) -> Result<(String, Value), AppError> {
    let sys = PathBuf::from(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\");
    let before = mp_actions::files::free_space(&sys);
    cleanup::empty_recycle_bin().map_err(AppError::Internal)?;
    let after = mp_actions::files::free_space(&sys);
    let bytes = payload["bytes"].as_u64().unwrap_or(0);
    Ok((
        format!("Emptied the Recycle Bin ({})", mp_core::units::fmt_bytes(bytes)),
        json!({ "estimatedBytes": bytes, "items": payload["items"], "measuredFreeSpaceChangeOnSystemDrive": before.zip(after).map(|(b, a)| a as i64 - b as i64) }),
    ))
}

pub fn execute_delete_files(payload: &Value) -> Result<(String, Value), AppError> {
    let paths: Vec<String> = serde_json::from_value(payload["paths"].clone())?;
    let permanent = payload["permanent"].as_bool().unwrap_or(false);
    let items: Vec<(PathBuf, u64)> = paths.iter().map(|p| (PathBuf::from(p), 0)).collect();
    let rep = mp_actions::files::remove_files(&items, &Purpose::UserSelected, permanent);
    if rep.removed.is_empty() && !(rep.failed.is_empty() && rep.refused.is_empty()) {
        let why = rep.refused.first().or(rep.failed.first()).map(|(p, e)| format!("{p}: {e}")).unwrap_or_default();
        return Err(AppError::Refused(format!("Nothing was removed. {why}")));
    }
    Ok((
        format!("{} {} file(s) ({})", if permanent { "Deleted" } else { "Recycled" }, rep.removed.len(), mp_core::units::fmt_bytes(rep.bytes)),
        serde_json::to_value(&rep)?,
    ))
}
