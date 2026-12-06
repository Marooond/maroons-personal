//! Dual GPU: which GPU each display is wired to, which apps are using each GPU
//! right now, and the per-app GPU preference (Windows Settings → Display →
//! Graphics). Changing a preference goes through prepare → confirm like every
//! other action; it is per user, needs no administrator, and applies the next
//! time that app starts.

use super::internal;
use crate::state::AppState;
use mp_actions::gpu_pref::{self, Change, GpuPref};
use mp_actions::{Action, Issued};
use mp_collectors::gpu;
use mp_core::AppError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

/// Apps that work fine on the power-saving GPU and only take time and VRAM
/// from games when they sit on the dedicated one (lower-case exe names).
pub const BACKGROUND_APPS: &[(&str, &str)] = &[
    ("chrome.exe", "Google Chrome"),
    ("msedge.exe", "Microsoft Edge"),
    ("firefox.exe", "Firefox"),
    ("brave.exe", "Brave"),
    ("opera.exe", "Opera"),
    ("vivaldi.exe", "Vivaldi"),
    ("discord.exe", "Discord"),
    ("spotify.exe", "Spotify"),
    ("slack.exe", "Slack"),
    ("ms-teams.exe", "Microsoft Teams"),
    ("whatsapp.exe", "WhatsApp"),
    ("wallpaper64.exe", "Wallpaper Engine"),
    ("wallpaper32.exe", "Wallpaper Engine"),
    ("steamwebhelper.exe", "Steam (store and overlay pages)"),
    ("epicgameslauncher.exe", "Epic Games Launcher"),
    ("eadesktop.exe", "EA app"),
    ("battle.net.exe", "Battle.net"),
];

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase()
}

fn pref_label(p: GpuPref, names: &(Option<String>, Option<String>)) -> String {
    match p {
        GpuPref::Auto => "Let Windows decide".into(),
        GpuPref::PowerSaving => names.0.clone().map(|n| format!("Power saving ({n})")).unwrap_or_else(|| "Power saving".into()),
        GpuPref::HighPerformance => names.1.clone().map(|n| format!("High performance ({n})")).unwrap_or_else(|| "High performance".into()),
    }
}

/// Adapter names for the power-saving and high-performance slots.
fn slot_names(adapters: &[gpu::AdapterInfo]) -> (Option<String>, Option<String>) {
    let (ps, hp) = gpu::preference_luids();
    let name = |l: &Option<String>| l.as_ref().and_then(|l| adapters.iter().find(|a| &a.luid == l)).map(|a| a.name.clone());
    (name(&ps), name(&hp))
}

/// Everything the Dual GPU page shows, in one read-only call.
#[tauri::command]
pub async fn get_dual_gpu() -> Result<Value, AppError> {
    tauri::async_runtime::spawn_blocking(|| {
        let adapters = gpu::adapters();
        let (ps, hp) = gpu::preference_luids();
        let displays = mp_collectors::inventory::displays();

        // Per-process use of each GPU, grouped by program.
        let usage = gpu::per_process_adapter_gpu().read().clone();
        let procs = mp_collectors::process::snapshot().map_err(internal)?;
        let names: HashMap<u32, String> = procs.into_iter().map(|p| (p.pid, p.name)).collect();
        let mut exes: HashMap<u32, Option<String>> = HashMap::new();
        // (luid, program key) -> (name, exe, total %, pids)
        let mut groups: HashMap<(String, String), (String, Option<String>, f64, Vec<u32>)> = HashMap::new();
        for ((pid, luid), v) in usage {
            if v < 0.1 || pid <= 4 {
                continue;
            }
            let Some(name) = names.get(&pid) else { continue };
            let exe = exes.entry(pid).or_insert_with(|| mp_collectors::process::exe_of(pid)).clone();
            let key = exe.clone().unwrap_or_else(|| name.to_ascii_lowercase()).to_ascii_lowercase();
            let g = groups.entry((luid, key)).or_insert_with(|| (name.clone(), exe.clone(), 0.0, Vec::new()));
            g.2 = (g.2 + v).min(100.0);
            g.3.push(pid);
        }
        let prefs = gpu_pref::read_all()?;
        let pref_of = |exe: &Option<String>| exe.as_ref().and_then(|e| prefs.iter().find(|p| p.app.eq_ignore_ascii_case(e))).map(|p| p.pref);
        let mut apps: Vec<Value> = groups
            .into_iter()
            .map(|((luid, _), (name, exe, util, pids))| {
                let file = exe.as_deref().map(file_name).unwrap_or_else(|| name.to_ascii_lowercase());
                let background = BACKGROUND_APPS.iter().find(|(n, _)| *n == file).map(|(_, label)| *label);
                let windows = exe.as_deref().map(|e| e.to_ascii_lowercase().starts_with(r"c:\windows\")).unwrap_or(false);
                json!({
                    "luid": luid,
                    "name": name,
                    "exe": exe,
                    "util": util,
                    "pids": pids,
                    "background": background,
                    "isWindows": windows,
                    "pref": pref_of(&exe),
                })
            })
            .collect();
        apps.sort_by(|a, b| b["util"].as_f64().unwrap_or(0.0).total_cmp(&a["util"].as_f64().unwrap_or(0.0)));

        Ok(json!({
            "adapters": adapters.iter().map(|a| json!({
                "luid": a.luid,
                "name": a.name,
                "vendor": a.vendor,
                "dedicatedTotal": a.dedicated_total,
                "slot": if Some(&a.luid) == hp.as_ref() { "highPerformance" } else if Some(&a.luid) == ps.as_ref() { "powerSaving" } else { "other" },
            })).collect::<Vec<_>>(),
            "displays": displays,
            "apps": apps,
            "prefs": prefs,
            "sampledAt": mp_core::now_ms(),
        }))
    })
    .await
    .map_err(internal)?
}

/// Prepares one or more per-app GPU preference changes (preview + token).
#[tauri::command]
pub fn prepare_gpu_prefs(state: S, changes: Vec<Change>) -> Result<Issued, AppError> {
    if changes.is_empty() || changes.len() > 100 {
        return Err(AppError::Invalid("Choose between 1 and 100 apps".into()));
    }
    for c in &changes {
        if !gpu_pref::valid_app(&c.app) {
            return Err(AppError::Invalid(format!("'{}' is not a program path or packaged app", c.app)));
        }
    }
    let adapters = gpu::adapters();
    let names = slot_names(&adapters);
    let current = gpu_pref::read_all()?;
    let diff: Vec<Value> = changes
        .iter()
        .map(|c| {
            let now = current.iter().find(|e| e.app.eq_ignore_ascii_case(&c.app)).map(|e| e.pref).unwrap_or(GpuPref::Auto);
            json!({
                "what": c.app.rsplit('\\').next().unwrap_or(&c.app),
                "note": c.app,
                "from": pref_label(now, &names),
                "to": pref_label(c.pref, &names),
            })
        })
        .collect();
    let preview = json!({
        "title": if changes.len() == 1 { "Change which GPU this app uses?".to_string() } else { format!("Change which GPU {} apps use?", changes.len()) },
        "diff": diff,
        "note": "The same setting as Windows Settings → Display → Graphics, saved for your account only (no administrator needed). \
                 It applies the next time each app starts, so restart apps that are open. A few apps choose a GPU themselves and \
                 may ignore it; you can change it back here at any time.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "gpu_prefs".into(), payload: json!({ "changes": changes }) }, preview))
}

pub fn execute(payload: &Value) -> Result<(String, Value), AppError> {
    let changes: Vec<Change> = serde_json::from_value(payload["changes"].clone()).map_err(|e| AppError::Invalid(e.to_string()))?;
    let before = gpu_pref::apply(&changes)?;
    let n = changes.len();
    Ok((
        format!("Updated the GPU preference for {n} app{}; restart {} to apply it", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }),
        json!({ "previous": before.into_iter().map(|(app, raw)| json!({ "app": app, "raw": raw })).collect::<Vec<_>>() }),
    ))
}
