use super::internal;
use mp_settings::Settings;
use crate::state::{AppState, TelemetryCmd};
use mp_collectors::SensorCapability;
use mp_core::AppError;
use mp_store::series::tier_for_range;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

#[tauri::command]
pub fn get_settings(state: S) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn set_settings(app: tauri::AppHandle, state: S, settings: Settings) -> Result<Settings, AppError> {
    let new = settings.sanitized().map_err(AppError::Invalid)?;
    let old = state.settings();
    state.store.set_json("settings", &new).map_err(internal)?;
    *state.settings.write() = new.clone();
    if old.intervals != new.intervals || old.battery_saver != new.battery_saver {
        state.send(TelemetryCmd::Reconfigure);
    }
    if old.sensors.disabled_collectors != new.sensors.disabled_collectors {
        for id in &old.sensors.disabled_collectors {
            state.send(TelemetryCmd::SetEnabled(id.clone(), true));
        }
        for id in &new.sensors.disabled_collectors {
            state.send(TelemetryCmd::SetEnabled(id.clone(), false));
        }
    }
    if old.overlay != new.overlay || old.global_hotkey != new.global_hotkey {
        crate::overlay::apply_hotkeys(&app, &new);
        if !new.overlay.enabled {
            crate::overlay::hide(&app);
        }
    }
    if old.launch_at_login != new.launch_at_login {
        use tauri_plugin_autostart::ManagerExt;
        let al = app.autolaunch();
        let r = if new.launch_at_login { al.enable() } else { al.disable() };
        if let Err(e) = r {
            tracing::warn!("autostart change failed: {e}");
        }
    }
    Ok(new)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latest {
    sections: Map<String, Value>,
    errors: Map<String, Value>,
    t: i64,
}

/// Latest merged telemetry so a page that just mounted can render at once.
#[tauri::command]
pub fn get_latest(state: S) -> Latest {
    Latest { sections: state.latest.read().clone(), errors: state.latest_errors.read().clone(), t: mp_core::now_ms() }
}

#[tauri::command]
pub fn get_capabilities(state: S) -> Vec<SensorCapability> {
    state.capabilities.read().clone()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    /// "raw" (ring buffer), "s5", "m1" or "h1".
    resolution: String,
    /// key → [ts, avg, min, max] rows.
    series: BTreeMap<String, Vec<[f64; 4]>>,
}

const RING_WINDOW_MS: i64 = 10 * 60 * 1000;

#[tauri::command]
pub fn get_history(state: S, keys: Vec<String>, range_ms: i64) -> Result<History, AppError> {
    if keys.len() > 64 {
        return Err(AppError::Invalid("too many keys".into()));
    }
    if !(1_000..=400 * 86_400_000).contains(&range_ms) {
        return Err(AppError::Invalid("range out of bounds".into()));
    }
    let now = mp_core::now_ms();
    let from = now - range_ms;
    let mut series = BTreeMap::new();
    if range_ms <= RING_WINDOW_MS {
        let ring = state.ring.lock();
        for k in keys {
            let rows = ring.get(&k, from).into_iter().map(|(t, v)| [t as f64, v, v, v]).collect();
            series.insert(k, rows);
        }
        return Ok(History { resolution: "raw".into(), series });
    }
    let tier = tier_for_range(range_ms);
    for k in keys {
        let pts = state.store.read_points(tier, &k, from, now).map_err(internal)?;
        series.insert(k, pts.into_iter().map(|p| [p.ts as f64, p.avg, p.min, p.max]).collect());
    }
    let resolution = match tier {
        mp_store::Tier::S5 => "s5",
        mp_store::Tier::M1 => "m1",
        mp_store::Tier::H1 => "h1",
    };
    Ok(History { resolution: resolution.into(), series })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    elevated: bool,
    data_dir: String,
    log_dir: String,
    db_size: u64,
    schema_version: i64,
    previous_crash: Option<String>,
    hostname: String,
    username: String,
    home_dir: String,
}

#[tauri::command]
pub fn get_app_info(app: tauri::AppHandle, state: S) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        elevated: state.elevated,
        data_dir: crate::logging::app_dir().display().to_string(),
        log_dir: crate::logging::log_dir().display().to_string(),
        db_size: state.store.size_bytes().unwrap_or(0),
        schema_version: state.store.schema_version().unwrap_or(0),
        previous_crash: state.previous_crash.clone(),
        hostname: std::env::var("COMPUTERNAME").unwrap_or_default(),
        username: std::env::var("USERNAME").unwrap_or_default(),
        home_dir: std::env::var("USERPROFILE").unwrap_or_default(),
    }
}

/// Frontend errors are forwarded into the same rolling log.
#[tauri::command]
pub fn log_frontend(level: String, message: String, context: Option<String>) {
    let message: String = message.chars().take(4000).collect();
    let context = context.map(|c| c.chars().take(8000).collect::<String>()).unwrap_or_default();
    match level.as_str() {
        "error" => tracing::error!(target: "frontend", "{message} {context}"),
        "warn" => tracing::warn!(target: "frontend", "{message} {context}"),
        _ => tracing::info!(target: "frontend", "{message} {context}"),
    }
}

#[tauri::command]
pub fn open_log_folder() -> Result<(), AppError> {
    let d = crate::logging::log_dir();
    std::fs::create_dir_all(&d)?;
    super::reveal(&d, false)
}

#[tauri::command]
pub fn open_data_folder() -> Result<(), AppError> {
    super::reveal(&crate::logging::app_dir(), false)
}

#[tauri::command]
pub fn set_collector_enabled(state: S, id: String, enabled: bool) {
    state.send(TelemetryCmd::SetEnabled(id, enabled));
}

// ---- dashboard layouts --------------------------------------------------------------

fn valid_layout_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_alphanumeric() || " -_".contains(c))
}

#[tauri::command]
pub fn list_layouts(state: S) -> Result<Vec<String>, AppError> {
    Ok(state
        .store
        .keys_with_prefix("layout:")
        .map_err(internal)?
        .into_iter()
        .map(|k| k.trim_start_matches("layout:").to_string())
        .collect())
}

#[tauri::command]
pub fn get_layout(state: S, name: String) -> Result<Option<Value>, AppError> {
    if !valid_layout_name(&name) {
        return Err(AppError::Invalid("bad layout name".into()));
    }
    state.store.get_json(&format!("layout:{name}")).map_err(internal)
}

#[tauri::command]
pub fn save_layout(state: S, name: String, layout: Value) -> Result<(), AppError> {
    if !valid_layout_name(&name) {
        return Err(AppError::Invalid("Layout names use letters, numbers, spaces, - and _ (max 40)".into()));
    }
    if !layout.is_object() || layout.to_string().len() > 64_000 {
        return Err(AppError::Invalid("layout must be a small JSON object".into()));
    }
    state.store.set_json(&format!("layout:{name}"), &layout).map_err(internal)
}

#[tauri::command]
pub fn delete_layout(state: S, name: String) -> Result<(), AppError> {
    if !valid_layout_name(&name) || name == "default" {
        return Err(AppError::Invalid("cannot delete this layout".into()));
    }
    state.store.delete_key(&format!("layout:{name}")).map_err(internal)
}

#[tauri::command]
pub fn get_events(state: S, kind_prefix: Option<String>, limit: Option<usize>) -> Result<Vec<mp_store::LogEntry>, AppError> {
    state.store.events(kind_prefix.as_deref(), limit.unwrap_or(200).min(2000)).map_err(internal)
}
