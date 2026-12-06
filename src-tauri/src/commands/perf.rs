//! Performance modes (Quiet / Balanced / Performance): the Windows power mode
//! plus, on Lenovo Legion laptops with the helper installed, the firmware
//! thermal/fan mode. What was there before the first change is saved and put
//! back when the app quits (or on the next start, after a crash), so the app
//! has no lasting effect once it is closed.

use super::internal;
use crate::state::AppState;
use mp_actions::perf::{self, PowerMode, ThermalMode};
use mp_actions::{Action, Issued};
use mp_core::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

const RESTORE_KEY: &str = "perf_restore";
const MODE_KEY: &str = "perf_mode";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Quiet,
    Balanced,
    Performance,
}

impl Mode {
    fn power(self) -> PowerMode {
        match self {
            Mode::Quiet => PowerMode::BestEfficiency,
            Mode::Balanced => PowerMode::Balanced,
            Mode::Performance => PowerMode::BestPerformance,
        }
    }
    fn thermal(self) -> ThermalMode {
        match self {
            Mode::Quiet => ThermalMode::Quiet,
            Mode::Balanced => ThermalMode::Balanced,
            Mode::Performance => ThermalMode::Performance,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Quiet => "Quiet",
            Mode::Balanced => "Balanced",
            Mode::Performance => "Performance",
        }
    }
}

/// What to put back: the state before the first mode change.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Restore {
    power_guid: Option<String>,
    thermal: Option<u32>,
}

fn thermal_now() -> Option<u32> {
    perf::request("status", None, Duration::from_secs(10)).ok().and_then(|v| v["mode"].as_u64()).map(|m| m as u32)
}

#[tauri::command]
pub async fn get_perf(state: S<'_>) -> Result<Value, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guid = perf::power_mode_guid().ok();
        let plan = mp_actions::power::active().and_then(|g| mp_actions::power::list().into_iter().find(|s| s.guid == g)).map(|s| s.name);
        let restore: Option<Restore> = st.store.get_json(RESTORE_KEY).map_err(internal)?;
        let mode: Option<Mode> = st.store.get_json(MODE_KEY).map_err(internal)?;
        Ok(json!({
            "powerMode": guid.as_deref().and_then(PowerMode::from_guid),
            "powerModeGuid": guid,
            "powerPlan": plan,
            "helper": perf::helper_state(),
            "mode": mode,
            "restorePending": restore.is_some(),
        }))
    })
    .await
    .map_err(internal)?
}

/// Live fan speeds and temperatures from the helper while the page is open.
#[tauri::command]
pub async fn get_perf_live() -> Result<Option<Value>, AppError> {
    tauri::async_runtime::spawn_blocking(perf::watch_status).await.map_err(internal)?
}

#[tauri::command]
pub fn stop_perf_live() {
    perf::stop_watch();
}

#[tauri::command]
pub async fn prepare_perf_mode(state: S<'_>, mode: Mode) -> Result<Issued, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let helper = perf::helper_state();
        let now = perf::power_mode_guid().ok().as_deref().and_then(PowerMode::from_guid);
        let mut diff = vec![json!({
            "what": "Windows power mode",
            "from": now.map(|p| p.label()).unwrap_or("Custom"),
            "to": mode.power().label(),
            "note": "Settings → System → Power. Applies on the Balanced power plan, the Windows default.",
        })];
        if helper.installed {
            let from = thermal_now().and_then(|c| ThermalMode::from_code(c as i64)).map(|t| t.label()).unwrap_or("Unknown");
            diff.push(json!({ "what": "Legion thermal and fan mode", "from": from, "to": mode.thermal().label(), "note": "The same as Fn+Q." }));
        }
        let note = if helper.supported && !helper.installed {
            "Fan and thermal mode are not included: install the performance helper below to control them."
        } else {
            "What you have now is saved and put back when you quit the app (or the next time it starts, if it crashed)."
        };
        let preview = json!({ "title": format!("Switch to {} mode?", mode.label()), "diff": diff, "note": note });
        Ok(st.tokens.issue(Action::Custom { name: "perf_mode".into(), payload: json!({ "mode": mode }) }, preview))
    })
    .await
    .map_err(internal)?
}

#[tauri::command]
pub fn prepare_perf_restore(state: S) -> Result<Issued, AppError> {
    let preview = json!({
        "title": "Put back your original settings?",
        "note": "Restores the Windows power mode (and the Legion thermal mode, if it was changed) to what they were before the first mode switch.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "perf_restore".into(), payload: json!({}) }, preview))
}

#[tauri::command]
pub fn prepare_perf_helper(state: S, install: bool) -> Result<Issued, AppError> {
    let preview = if install {
        if !perf::legion_supported() {
            return Err(AppError::Unsupported("This PC has no Lenovo Legion fan/thermal interface".into()));
        }
        json!({
            "title": "Install the performance helper?",
            "note": "Windows will ask for administrator permission once. This copies a small, readable PowerShell script to Program Files and registers \
                     a scheduled task with no triggers: it runs only when this app asks (to switch the thermal mode or read fans and temperatures) and \
                     exits straight after, so nothing of it runs while the app is closed. It can do nothing else. You can remove it here at any time.",
        })
    } else {
        json!({
            "title": "Remove the performance helper?",
            "note": "Windows will ask for administrator permission once. This deletes the scheduled task and the helper files.",
        })
    };
    Ok(state.tokens.issue(Action::Custom { name: "perf_helper".into(), payload: json!({ "install": install }) }, preview))
}

fn save_restore_point(state: &AppState) -> Result<(), AppError> {
    if state.store.get_json::<Restore>(RESTORE_KEY).map_err(internal)?.is_some() {
        return Ok(()); // keep the original, not an intermediate mode
    }
    let r = Restore {
        power_guid: perf::power_mode_guid().ok(),
        thermal: if perf::helper_state().installed { thermal_now() } else { None },
    };
    state.store.set_json(RESTORE_KEY, &r).map_err(internal)
}

/// Switches to `mode` (saving the original first, so quitting puts it back).
/// Returns a short description of what changed and the helper's status.
pub fn apply_mode(state: &AppState, mode: Mode) -> Result<(String, Value), AppError> {
    save_restore_point(state)?;
    perf::set_power_mode(mode.power())?;
    let mut done = vec![format!("Windows power mode: {}", mode.power().label())];
    let mut thermal = Value::Null;
    if perf::helper_state().installed {
        let s = perf::request("set_mode", Some(mode.thermal()), Duration::from_secs(15))?;
        if s["mode"].as_u64() != Some(mode.thermal().code() as u64) {
            return Err(AppError::Internal(format!("The laptop reported thermal mode {} after the change", s["mode"])));
        }
        done.push(format!("Legion mode: {}", mode.thermal().label()));
        thermal = s;
    }
    state.store.set_json(MODE_KEY, &mode).map_err(internal)?;
    Ok((done.join(", "), thermal))
}

/// The performance mode as it is now, so a profile can put it back exactly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeSnapshot {
    pub power_guid: Option<String>,
    pub thermal: Option<u32>,
    pub mode: Option<Mode>,
}

pub fn snapshot(state: &AppState) -> ModeSnapshot {
    ModeSnapshot {
        power_guid: perf::power_mode_guid().ok(),
        thermal: if perf::helper_state().installed { thermal_now() } else { None },
        mode: state.store.get_json(MODE_KEY).ok().flatten(),
    }
}

/// A readable name for the current mode (for before/after previews).
pub fn current_label(state: &AppState) -> String {
    if let Some(m) = state.store.get_json::<Mode>(MODE_KEY).ok().flatten() {
        return m.label().into();
    }
    match perf::power_mode() {
        Ok(Some(p)) => format!("Windows: {}", p.label()),
        _ => "Custom".into(),
    }
}

pub fn put_back(state: &AppState, s: &ModeSnapshot) -> Result<(), AppError> {
    let mut errors = Vec::new();
    if let Some(g) = &s.power_guid {
        if let Err(e) = perf::set_power_mode_guid(g) {
            errors.push(e.to_string());
        }
    }
    if let Some(code) = s.thermal.and_then(|c| ThermalMode::from_code(c as i64)) {
        if perf::helper_state().installed {
            if let Err(e) = perf::request("set_mode", Some(code), Duration::from_secs(15)) {
                errors.push(e.to_string());
            }
        }
    }
    match s.mode {
        Some(m) => state.store.set_json(MODE_KEY, &m).map_err(internal)?,
        None => {
            // No mode was chosen before, so this is the original state again.
            state.store.delete_key(MODE_KEY).map_err(internal)?;
            state.store.delete_key(RESTORE_KEY).map_err(internal)?;
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::Internal(errors.join("; ")))
    }
}
pub fn execute(state: &AppState, name: &str, payload: &Value) -> Result<(String, Value), AppError> {
    match name {
        "perf_mode" => {
            let mode: Mode = serde_json::from_value(payload["mode"].clone()).map_err(|e| AppError::Invalid(e.to_string()))?;
            let (done, thermal) = apply_mode(state, mode)?;
            Ok((format!("{} mode on ({done})", mode.label()), json!({ "mode": mode, "status": thermal })))
        }
        "perf_restore" => {
            restore(state)?;
            Ok(("Original settings restored".into(), json!({})))
        }
        "perf_helper" => {
            if payload["install"] == true {
                let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
                perf::install_helper(&user)?;
                Ok(("Performance helper installed".into(), json!({})))
            } else {
                perf::remove_helper()?;
                Ok(("Performance helper removed".into(), json!({})))
            }
        }
        other => Err(AppError::Invalid(format!("unknown action {other}"))),
    }
}

/// Puts back the saved state, if any. Used by Restore, on quit and at start-up.
pub fn restore(state: &AppState) -> Result<bool, AppError> {
    let Some(r) = state.store.get_json::<Restore>(RESTORE_KEY).map_err(internal)? else {
        return Ok(false);
    };
    let mut errors = Vec::new();
    if let Some(g) = &r.power_guid {
        if let Err(e) = perf::set_power_mode_guid(g) {
            errors.push(e.to_string());
        }
    }
    if let Some(code) = r.thermal.and_then(|c| ThermalMode::from_code(c as i64)) {
        if perf::helper_state().installed {
            if let Err(e) = perf::request("set_mode", Some(code), Duration::from_secs(15)) {
                errors.push(e.to_string());
            }
        }
    }
    perf::stop_watch();
    state.store.delete_key(RESTORE_KEY).map_err(internal)?;
    state.store.delete_key(MODE_KEY).map_err(internal)?;
    if errors.is_empty() {
        Ok(true)
    } else {
        Err(AppError::Internal(format!("Some settings could not be restored: {}", errors.join("; "))))
    }
}
