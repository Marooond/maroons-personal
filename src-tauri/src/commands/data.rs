//! Settings → Data: backup, restore, settings export/import, clear history.

use super::internal;
use crate::state::AppState;
use mp_actions::{Action, Issued};
use mp_core::AppError;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, State};

type S<'a> = State<'a, Arc<AppState>>;

/// kv keys that make up "settings" for export/import (never secrets: API keys live in Credential Manager).
const EXPORT_KEYS: &[&str] = &["settings", "profiles.custom", "automation.rules", "alerts.rules", "games.manual", "games.settings"];

#[tauri::command]
pub async fn backup_now(state: S<'_>, path: String) -> Result<String, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let p = super::reports::check_output(&path, "db")?;
        if p.exists() {
            std::fs::remove_file(&p)?; // the save dialog already asked about replacing it
        }
        st.store.backup_to(&p).map_err(internal)?;
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let _ = st.store.log_event("data.backup", &format!("Backed up the database ({})", mp_core::units::fmt_bytes(size)), &json!({ "path": p }), true);
        Ok(p.display().to_string())
    })
    .await
    .map_err(internal)?
}

#[tauri::command]
pub fn prepare_restore(state: S, path: String) -> Result<Issued, AppError> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(AppError::NotFound(format!("{path} not found")));
    }
    let preview = json!({
        "title": "Restore from this backup?",
        "target": { "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "exe": path },
        "note": "Your current settings, rules and history are replaced by the backup's. A safety copy of the current database is saved first in the app's data folder.",
        "warning": "Anything recorded since the backup was made will be replaced.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "restore".into(), payload: json!({ "path": path }) }, preview))
}

pub fn execute_restore(app: &tauri::AppHandle, state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let src = PathBuf::from(payload["path"].as_str().unwrap_or_default());
    let safety = crate::logging::app_dir().join("data").join(format!("pre-restore-{}.db", mp_core::now_ms()));
    state.store.backup_to(&safety).map_err(internal)?;
    state.store.restore_from(&src).map_err(|e| AppError::Invalid(format!("{e:#}")))?;
    reload_settings(app, state);
    Ok(("Restored from backup".into(), json!({ "from": src, "safetyCopy": safety })))
}

fn reload_settings(app: &tauri::AppHandle, state: &AppState) {
    let s: mp_settings::Settings = state.store.get_json("settings").ok().flatten().and_then(|s: mp_settings::Settings| s.sanitized().ok()).unwrap_or_default();
    *state.settings.write() = s.clone();
    state.send(crate::state::TelemetryCmd::Reconfigure);
    crate::overlay::apply_hotkeys(app, &s);
    let _ = app.emit("settings-changed", ());
}

#[tauri::command]
pub fn export_settings(state: S, path: String) -> Result<String, AppError> {
    let p = super::reports::check_output(&path, "json")?;
    let mut m = Map::new();
    for k in EXPORT_KEYS {
        if let Some(v) = state.store.get_json::<Value>(k).map_err(internal)? {
            m.insert((*k).into(), v);
        }
    }
    let layouts = state.store.keys_with_prefix("layout:").map_err(internal)?;
    for k in layouts {
        if let Some(v) = state.store.get_json::<Value>(&k).map_err(internal)? {
            m.insert(k, v);
        }
    }
    let doc = json!({ "app": "Maroon's Personal", "format": 1, "exportedAt": mp_core::now_ms(), "data": m });
    std::fs::write(&p, serde_json::to_vec_pretty(&doc)?)?;
    Ok(p.display().to_string())
}

#[tauri::command]
pub fn prepare_import_settings(state: S, path: String) -> Result<Issued, AppError> {
    let text = std::fs::read_to_string(&path)?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| AppError::Invalid(format!("Not a settings export: {e}")))?;
    if doc["app"] != "Maroon's Personal" || doc["format"] != 1 {
        return Err(AppError::Invalid("This file is not a Maroon's Personal settings export".into()));
    }
    let data = doc["data"].as_object().cloned().unwrap_or_default();
    // Validate before offering: settings must sanitise, keys must be known.
    if let Some(s) = data.get("settings") {
        serde_json::from_value::<mp_settings::Settings>(s.clone()).map_err(|e| AppError::Invalid(e.to_string()))?.sanitized().map_err(AppError::Invalid)?;
    }
    let keys: Vec<String> = data.keys().filter(|k| EXPORT_KEYS.contains(&k.as_str()) || k.starts_with("layout:")).cloned().collect();
    let preview = json!({ "title": "Import these settings?", "note": format!("Replaces: {}.", keys.join(", ")), "warning": "History is not affected." });
    Ok(state.tokens.issue(Action::Custom { name: "import_settings".into(), payload: json!({ "data": data, "keys": keys }) }, preview))
}

pub fn execute_import(app: &tauri::AppHandle, state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let keys: Vec<String> = serde_json::from_value(payload["keys"].clone())?;
    for k in &keys {
        state.store.set_json(k, &payload["data"][k]).map_err(internal)?;
    }
    reload_settings(app, state);
    Ok((format!("Imported {} item(s)", keys.len()), json!({ "keys": keys })))
}

#[tauri::command]
pub fn prepare_clear_history(state: S) -> Result<Issued, AppError> {
    let preview = json!({
        "title": "Clear all history?",
        "note": "Deletes recorded metrics, alert history, automation run history, game sessions and the action log. Settings, profiles and rules are kept.",
        "warning": "This cannot be undone. Make a backup first if you might want it later.",
    });
    let _ = &state;
    Ok(state.tokens.issue(Action::Custom { name: "clear_history".into(), payload: json!({}) }, preview))
}

pub fn execute_clear(state: &AppState) -> Result<(String, Value), AppError> {
    state.store.clear_history().map_err(internal)?;
    state
        .store
        .with(|c| Ok(c.execute_batch("DELETE FROM alert_history; DELETE FROM automation_runs; DELETE FROM game_sessions; DELETE FROM event_log;")?))
        .map_err(internal)?;
    state.ring.lock().evict_stale(i64::MAX);
    Ok(("Cleared all history".into(), json!({})))
}
