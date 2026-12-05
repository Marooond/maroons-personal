//! Game Centre: detection, launch, manual games, sessions, per-game profiles, overlay.

use super::internal;
use crate::state::AppState;
use base64::Engine;
use mp_collectors::games::{Game, Launch};
use mp_core::AppError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

#[tauri::command]
pub async fn get_games(state: S<'_>, refresh: bool) -> Result<Value, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if refresh || st.games.games.read().is_empty() {
            crate::games::refresh(&st);
        }
        let games = st.games.games.read().clone();
        let settings: HashMap<String, Value> = st.store.get_json("games.settings").ok().flatten().unwrap_or_default();
        let sessions = st.store.game_sessions(None, 2000).map_err(internal)?;
        let mut totals: HashMap<String, (i64, i64, usize)> = HashMap::new();
        for s in &sessions {
            let id = s["gameId"].as_str().unwrap_or_default().to_string();
            let e = totals.entry(id).or_insert((0, 0, 0));
            e.0 += s["stats"]["durationSecs"].as_i64().unwrap_or(0);
            e.1 = e.1.max(s["startedAt"].as_i64().unwrap_or(0));
            e.2 += 1;
        }
        let active: Vec<String> = st.games.active.read().keys().cloned().collect();
        let rows: Vec<Value> = games
            .iter()
            .map(|g| {
                let t = totals.get(&g.id).copied().unwrap_or((0, 0, 0));
                let mut v = serde_json::to_value(g).unwrap_or_default();
                v["playSecs"] = json!(t.0);
                v["lastSession"] = json!((t.1 > 0).then_some(t.1));
                v["sessions"] = json!(t.2);
                v["running"] = json!(active.contains(&g.id));
                v["profileId"] = settings.get(&g.id).and_then(|s| s.get("profileId")).cloned().unwrap_or(Value::Null);
                v["track"] = settings.get(&g.id).and_then(|s| s.get("track")).cloned().unwrap_or(json!(true));
                v["hasArt"] = json!(g.art_path.is_some());
                v
            })
            .collect();
        let stores = st.games.stores.read().clone();
        Ok(json!({ "games": rows, "stores": stores, "presentMon": presentmon_status() }))
    })
    .await
    .map_err(internal)?
}

/// Local cover art only (store caches), as a data URL.
#[tauri::command]
pub fn get_game_art(state: S, id: String) -> Result<Option<String>, AppError> {
    let g = state.games.games.read().iter().find(|g| g.id == id).cloned();
    let Some(path) = g.and_then(|g| g.art_path) else { return Ok(None) };
    let bytes = std::fs::read(&path)?;
    if bytes.len() > 4 << 20 {
        return Ok(None);
    }
    let mime = if path.to_ascii_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" };
    Ok(Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
}

const ALLOWED_SCHEMES: &[&str] = &["steam://rungameid/", "com.epicgames.launcher://apps/", "uplay://launch/"];

#[tauri::command]
pub fn launch_game(state: S, id: String) -> Result<(), AppError> {
    let g = state.games.games.read().iter().find(|g| g.id == id).cloned().ok_or_else(|| AppError::NotFound("game not found".into()))?;
    match g.launch.kind.as_str() {
        "url" => {
            if !ALLOWED_SCHEMES.iter().any(|s| g.launch.target.starts_with(s)) {
                return Err(AppError::Refused("unexpected launch URL".into()));
            }
            super::apps::shell_open(&g.launch.target, "")?;
        }
        "exe" => {
            if !Path::new(&g.launch.target).is_file() {
                return Err(AppError::NotFound(format!("{} is missing", g.launch.target)));
            }
            super::apps::shell_open(&g.launch.target, &g.launch.args)?;
        }
        "aumid" => {
            if g.launch.target.contains(['"', ' ', '&', '|']) {
                return Err(AppError::Refused("unexpected app id".into()));
            }
            super::apps::shell_open("explorer.exe", &format!("shell:AppsFolder\\{}", g.launch.target))?;
        }
        _ => return Err(AppError::Invalid("unknown launch type".into())),
    }
    let _ = state.store.log_event("games.launch", &format!("Launched {}", g.name), &json!({ "id": g.id, "via": g.launch }), true);
    Ok(())
}

#[tauri::command]
pub fn add_manual_game(state: S, name: String, exe: String, args: String) -> Result<(), AppError> {
    let name = name.trim().to_string();
    if name.is_empty() || name.len() > 80 {
        return Err(AppError::Invalid("Name must be 1–80 characters".into()));
    }
    let p = Path::new(&exe);
    if !p.is_absolute() || !p.is_file() || !exe.to_ascii_lowercase().ends_with(".exe") {
        return Err(AppError::Invalid("Choose an existing .exe file".into()));
    }
    if args.len() > 500 {
        return Err(AppError::Invalid("Arguments are too long".into()));
    }
    let mut list = crate::games::manual_games(&state);
    let id = format!("manual:{:x}", crate::jobs::rand_u64());
    list.push(Game {
        id,
        name,
        store: "Added manually".into(),
        install_dir: None,
        launch: Launch { kind: "exe".into(), target: exe, args },
        art_path: None,
        size_bytes: None,
        last_played: None,
    });
    state.store.set_json("games.manual", &list).map_err(internal)?;
    crate::games::refresh(&state);
    Ok(())
}

#[tauri::command]
pub fn remove_manual_game(state: S, id: String) -> Result<(), AppError> {
    let mut list = crate::games::manual_games(&state);
    let n = list.len();
    list.retain(|g| g.id != id);
    if list.len() == n {
        return Err(AppError::NotFound("only manually added games can be removed from the list".into()));
    }
    state.store.set_json("games.manual", &list).map_err(internal)?;
    crate::games::refresh(&state);
    Ok(())
}

#[tauri::command]
pub fn set_game_profile(state: S, id: String, profile_id: Option<String>) -> Result<(), AppError> {
    let mut m: HashMap<String, Value> = state.store.get_json("games.settings").map_err(internal)?.unwrap_or_default();
    let e = m.entry(id).or_insert_with(|| json!({}));
    e["profileId"] = profile_id.map(Value::String).unwrap_or(Value::Null);
    state.store.set_json("games.settings", &m).map_err(internal)
}

/// Some Steam entries are tools (e.g. Wallpaper Engine) that run all day; let Maroon stop tracking them.
#[tauri::command]
pub fn set_game_tracking(state: S, id: String, track: bool) -> Result<(), AppError> {
    let mut m: HashMap<String, Value> = state.store.get_json("games.settings").map_err(internal)?.unwrap_or_default();
    let e = m.entry(id).or_insert_with(|| json!({}));
    e["track"] = json!(track);
    state.store.set_json("games.settings", &m).map_err(internal)
}

#[tauri::command]
pub fn get_game_sessions(state: S, id: Option<String>) -> Result<Vec<Value>, AppError> {
    state.store.game_sessions(id.as_deref(), 200).map_err(internal)
}

/// Intel PresentMon is needed for FPS; report whether it is present.
pub fn presentmon_status() -> Value {
    let candidates = [r"C:\Program Files\Intel\PresentMon\PresentMonApplication\PresentMon.exe", r"C:\Program Files\Intel\PresentMon\PresentMon.exe"];
    let found = candidates.iter().find(|p| Path::new(p).is_file()).map(|s| s.to_string()).or_else(|| {
        std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join("PresentMon.exe")).find(|p| p.is_file()).map(|p| p.display().to_string()))
    });
    json!({
        "installed": found.is_some(),
        "path": found,
        "inPerformanceLogUsers": in_perf_log_users(),
        "note": "FPS and frame times need Intel PresentMon (ETW). Without it, FPS shows N/A.",
    })
}

fn in_perf_log_users() -> bool {
    // BUILTIN\Performance Log Users (S-1-5-32-559) lets PresentMon trace without admin.
    std::process::Command::new("whoami").arg("/groups").output().map(|o| String::from_utf8_lossy(&o.stdout).contains("S-1-5-32-559")).unwrap_or(false)
}

// ---- overlay ------------------------------------------------------------------------------

/// Async on purpose: creating a window from a synchronous command can misbehave on Windows.
#[tauri::command]
pub async fn set_overlay_visible(app: tauri::AppHandle, visible: bool) -> Result<(), AppError> {
    if visible {
        crate::overlay::show(&app).map_err(internal)
    } else {
        crate::overlay::hide(&app);
        Ok(())
    }
}
