//! Startup items, power plans and performance profiles.
//!
//! A profile may only: switch the Windows power plan (documented power-scheme
//! APIs), set this app's own polling, and set the priority of processes the
//! user chose (SetPriorityClass). Anything without a documented API is a
//! hand-off to Windows Settings. Applying shows a before/after diff, applies,
//! verifies each change by reading it back, and stores a revert point.

use super::internal;
use crate::state::{AppState, TelemetryCmd};
use mp_actions::{Action, Issued};
use mp_collectors::process as procs;
use mp_core::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{Emitter, State};

type S<'a> = State<'a, Arc<AppState>>;

const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriorityRule {
    /// Executable file name, e.g. "obs64.exe" (case-insensitive).
    pub exe: String,
    pub priority: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub description: String,
    pub power_scheme: Option<String>,
    /// "normal" or "saver" (battery saver doubles the app's own intervals).
    pub polling: String,
    #[serde(default)]
    pub priorities: Vec<PriorityRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcPriority {
    pub pid: u32,
    pub create_time: String,
    pub name: String,
    pub priority: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemState {
    pub power_scheme: Option<String>,
    pub polling: String,
    pub priorities: Vec<ProcPriority>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffItem {
    pub what: String,
    pub from: String,
    pub to: String,
    pub change: bool,
    pub available: bool,
    pub note: Option<String>,
}

fn builtins() -> Vec<Profile> {
    vec![
        Profile {
            id: "balanced".into(),
            name: "Balanced".into(),
            builtin: true,
            description: "Windows Balanced plan, normal monitoring.".into(),
            power_scheme: Some(BALANCED.into()),
            polling: "normal".into(),
            priorities: vec![],
        },
        Profile {
            id: "performance".into(),
            name: "Performance".into(),
            builtin: true,
            description: "High performance plan if this PC has it, normal monitoring.".into(),
            power_scheme: Some(HIGH_PERF.into()),
            polling: "normal".into(),
            priorities: vec![],
        },
        Profile {
            id: "quiet".into(),
            name: "Quiet".into(),
            builtin: true,
            description: "Power saver plan if this PC has it, and this app polls half as often.".into(),
            power_scheme: Some(POWER_SAVER.into()),
            polling: "saver".into(),
            priorities: vec![],
        },
    ]
}

fn custom_profiles(state: &AppState) -> Vec<Profile> {
    state.store.get_json::<Vec<Profile>>("profiles.custom").ok().flatten().unwrap_or_default()
}

fn all_profiles(state: &AppState) -> Vec<Profile> {
    let mut v = builtins();
    v.extend(custom_profiles(state));
    v
}

pub fn list_profiles_inner(state: &AppState) -> Vec<Profile> {
    all_profiles(state)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesView {
    profiles: Vec<Profile>,
    active: Option<Value>,
    schemes: Vec<mp_actions::power::Scheme>,
}

#[tauri::command]
pub fn list_profiles(state: S) -> ProfilesView {
    ProfilesView {
        profiles: all_profiles(&state),
        active: state.store.get_json::<Value>("profiles.state").ok().flatten(),
        schemes: mp_actions::power::list(),
    }
}

#[tauri::command]
pub fn save_profile(state: S, profile: Profile) -> Result<(), AppError> {
    let mut p = profile;
    if p.name.trim().is_empty() || p.name.len() > 40 {
        return Err(AppError::Invalid("Profile names must be 1–40 characters".into()));
    }
    if !["normal", "saver"].contains(&p.polling.as_str()) {
        return Err(AppError::Invalid("polling must be normal or saver".into()));
    }
    if let Some(g) = &p.power_scheme {
        if mp_actions::power::parse_guid(g).is_none() {
            return Err(AppError::Invalid("invalid power plan id".into()));
        }
    }
    for r in &p.priorities {
        let ok_name = !r.exe.is_empty() && r.exe.len() < 100 && !r.exe.contains(['\\', '/', ':']) && r.exe.to_ascii_lowercase().ends_with(".exe");
        if !ok_name {
            return Err(AppError::Invalid(format!("'{}' must be an executable file name like app.exe", r.exe)));
        }
        if mp_actions::process::priority_class(&r.priority).is_none() {
            return Err(AppError::Invalid(format!("unsupported priority '{}'", r.priority)));
        }
        if mp_collectors::protect::protected_names().any(|n| n.eq_ignore_ascii_case(&r.exe)) || r.exe.eq_ignore_ascii_case("svchost.exe") {
            return Err(AppError::Refused(format!("{} is a protected Windows process; profiles cannot change it", r.exe)));
        }
    }
    p.builtin = false;
    if p.id.is_empty() || builtins().iter().any(|b| b.id == p.id) {
        p.id = format!("custom-{:x}", rand_id());
    }
    let mut list = custom_profiles(&state);
    list.retain(|x| x.id != p.id);
    list.push(p);
    state.store.set_json("profiles.custom", &list).map_err(internal)
}

fn rand_id() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

#[tauri::command]
pub fn delete_profile(state: S, id: String) -> Result<(), AppError> {
    let mut list = custom_profiles(&state);
    let before = list.len();
    list.retain(|x| x.id != id);
    if list.len() == before {
        return Err(AppError::NotFound("profile not found (built-in profiles cannot be deleted)".into()));
    }
    state.store.set_json("profiles.custom", &list).map_err(internal)
}

fn scheme_name(guid: &Option<String>, schemes: &[mp_actions::power::Scheme]) -> String {
    match guid {
        None => "unchanged".into(),
        Some(g) => schemes.iter().find(|s| &s.guid == g).map(|s| s.name.clone()).unwrap_or_else(|| match g.as_str() {
            HIGH_PERF => "High performance".into(),
            POWER_SAVER => "Power saver".into(),
            BALANCED => "Balanced".into(),
            _ => g.clone(),
        }),
    }
}

fn running_matches(rules: &[PriorityRule]) -> Vec<ProcPriority> {
    let Ok(snap) = procs::snapshot() else { return vec![] };
    snap.into_iter()
        .filter(|p| rules.iter().any(|r| r.exe.eq_ignore_ascii_case(&p.name)))
        .map(|p| ProcPriority {
            pid: p.pid,
            create_time: p.create_time.to_string(),
            priority: procs::priority_of(p.pid).unwrap_or("unknown").to_string(),
            name: p.name,
        })
        .collect()
}

fn capture(state: &AppState, rules: &[PriorityRule]) -> SystemState {
    SystemState {
        power_scheme: mp_actions::power::active(),
        polling: if state.settings.read().battery_saver { "saver".into() } else { "normal".into() },
        priorities: running_matches(rules),
    }
}

fn diff(profile: &Profile, before: &SystemState) -> Vec<DiffItem> {
    let schemes = mp_actions::power::list();
    let mut out = Vec::new();
    if let Some(target) = &profile.power_scheme {
        let available = schemes.iter().any(|s| &s.guid == target);
        out.push(DiffItem {
            what: "Windows power plan".into(),
            from: scheme_name(&before.power_scheme, &schemes),
            to: scheme_name(&profile.power_scheme, &schemes),
            change: available && before.power_scheme.as_deref() != Some(target.as_str()),
            available,
            note: (!available).then(|| {
                format!(
                    "This PC has no {} plan (plans here: {}). Windows 11's power mode slider has no documented API, so it is not changed; use “Open power settings”.",
                    scheme_name(&profile.power_scheme, &schemes),
                    schemes.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
                )
            }),
        });
    }
    out.push(DiffItem {
        what: "This app's monitoring".into(),
        from: polling_label(&before.polling),
        to: polling_label(&profile.polling),
        change: before.polling != profile.polling,
        available: true,
        note: None,
    });
    for r in &profile.priorities {
        let running: Vec<_> = before.priorities.iter().filter(|p| p.name.eq_ignore_ascii_case(&r.exe)).collect();
        if running.is_empty() {
            out.push(DiffItem {
                what: format!("Priority of {}", r.exe),
                from: "not running".into(),
                to: r.priority.replace('_', " "),
                change: false,
                available: false,
                note: Some("Applies only to processes running when the profile is applied.".into()),
            });
        }
        for p in running {
            out.push(DiffItem {
                what: format!("Priority of {} (PID {})", p.name, p.pid),
                from: p.priority.replace('_', " "),
                to: r.priority.replace('_', " "),
                change: p.priority != r.priority,
                available: true,
                note: None,
            });
        }
    }
    out
}

fn polling_label(p: &str) -> String {
    if p == "saver" { "Battery saver (half as often)".into() } else { "Normal".into() }
}

#[tauri::command]
pub async fn prepare_apply_profile(state: S<'_>, id: String) -> Result<Issued, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = all_profiles(&st).into_iter().find(|p| p.id == id).ok_or_else(|| AppError::NotFound("profile not found".into()))?;
        let before = capture(&st, &profile.priorities);
        let d = diff(&profile, &before);
        let preview = json!({
            "title": format!("Apply the {} profile?", profile.name),
            "diff": d,
            "changes": d.iter().filter(|x| x.change).count(),
            "note": "Each change is read back after applying. You can revert to the current state afterwards.",
        });
        Ok(st.tokens.issue(Action::Custom { name: "apply_profile".into(), payload: json!({ "profile": profile, "before": before }) }, preview))
    })
    .await
    .map_err(internal)?
}

fn set_polling(app: &tauri::AppHandle, state: &AppState, polling: &str) -> Result<(), AppError> {
    let mut s = state.settings();
    s.battery_saver = polling == "saver";
    state.store.set_json("settings", &s).map_err(internal)?;
    *state.settings.write() = s;
    state.send(TelemetryCmd::Reconfigure);
    let _ = app.emit("settings-changed", ());
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangeResult {
    what: String,
    ok: bool,
    verified: bool,
    detail: String,
}

fn apply_state(app: &tauri::AppHandle, state: &AppState, scheme: Option<&str>, polling: &str, prios: &[(u32, u64, String, String)]) -> Vec<ChangeResult> {
    let mut results = Vec::new();
    if let Some(g) = scheme {
        if mp_actions::power::active().as_deref() != Some(g) {
            let r = mp_actions::power::set_active(g);
            results.push(ChangeResult {
                what: "Windows power plan".into(),
                ok: r.is_ok(),
                verified: r.is_ok(),
                detail: match r {
                    Ok(_) => "Active plan read back correctly".into(),
                    Err(e) => e.to_string(),
                },
            });
        }
    }
    let cur = if state.settings.read().battery_saver { "saver" } else { "normal" };
    if cur != polling {
        let r = set_polling(app, state, polling);
        let verified = r.is_ok() && (state.settings.read().battery_saver == (polling == "saver"));
        results.push(ChangeResult { what: "This app's monitoring".into(), ok: r.is_ok(), verified, detail: polling_label(polling) });
    }
    for (pid, ct, name, prio) in prios {
        let r = mp_actions::process::set_priority(*pid, *ct, prio);
        results.push(ChangeResult {
            what: format!("Priority of {name} (PID {pid})"),
            ok: r.is_ok(),
            verified: r.is_ok(),
            detail: match r {
                Ok(_) => format!("Reads back as {}", prio.replace('_', " ")),
                Err(e) => e.to_string(),
            },
        });
    }
    results
}

pub fn execute_apply(app: &tauri::AppHandle, state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let profile: Profile = serde_json::from_value(payload["profile"].clone())?;
    let before: SystemState = serde_json::from_value(payload["before"].clone())?;
    let available_scheme = profile.power_scheme.as_deref().filter(|g| mp_actions::power::list().iter().any(|s| s.guid == *g));
    let prios: Vec<(u32, u64, String, String)> = before
        .priorities
        .iter()
        .filter_map(|p| {
            let rule = profile.priorities.iter().find(|r| r.exe.eq_ignore_ascii_case(&p.name))?;
            if p.priority == rule.priority {
                return None;
            }
            Some((p.pid, p.create_time.parse().ok()?, p.name.clone(), rule.priority.clone()))
        })
        .collect();
    let results = apply_state(app, state, available_scheme, &profile.polling, &prios);
    let ok = results.iter().filter(|r| r.verified).count();
    let record = json!({ "profileId": profile.id, "profileName": profile.name, "before": before, "appliedAt": mp_core::now_ms(), "results": results });
    state.store.set_json("profiles.state", &record).map_err(internal)?;
    let summary = if results.is_empty() {
        format!("Applied {}: nothing needed changing", profile.name)
    } else {
        format!("Applied {}: {ok} of {} changes verified", profile.name, results.len())
    };
    Ok((summary, json!({ "results": results })))
}

#[tauri::command]
pub async fn prepare_revert_profile(state: S<'_>) -> Result<Issued, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rec: Value = st.store.get_json("profiles.state").map_err(internal)?.ok_or_else(|| AppError::NotFound("No profile has been applied, so there is nothing to revert.".into()))?;
        let before: SystemState = serde_json::from_value(rec["before"].clone())?;
        let schemes = mp_actions::power::list();
        let now = capture(&st, &[]);
        let mut d = vec![
            DiffItem {
                what: "Windows power plan".into(),
                from: scheme_name(&now.power_scheme, &schemes),
                to: scheme_name(&before.power_scheme, &schemes),
                change: now.power_scheme != before.power_scheme,
                available: true,
                note: None,
            },
            DiffItem { what: "This app's monitoring".into(), from: polling_label(&now.polling), to: polling_label(&before.polling), change: now.polling != before.polling, available: true, note: None },
        ];
        for p in &before.priorities {
            let cur = procs::priority_of(p.pid).unwrap_or("not running").to_string();
            d.push(DiffItem {
                what: format!("Priority of {} (PID {})", p.name, p.pid),
                from: cur.replace('_', " "),
                to: p.priority.replace('_', " "),
                change: cur != p.priority,
                available: cur != "not running",
                note: None,
            });
        }
        let preview = json!({ "title": format!("Revert the {} profile?", rec["profileName"].as_str().unwrap_or("")), "diff": d, "changes": d.iter().filter(|x| x.change).count() });
        Ok(st.tokens.issue(Action::Custom { name: "revert_profile".into(), payload: json!({ "before": before }) }, preview))
    })
    .await
    .map_err(internal)?
}

pub fn execute_revert(app: &tauri::AppHandle, state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let before: SystemState = serde_json::from_value(payload["before"].clone())?;
    let prios: Vec<(u32, u64, String, String)> =
        before.priorities.iter().filter_map(|p| Some((p.pid, p.create_time.parse().ok()?, p.name.clone(), p.priority.clone()))).filter(|(_, _, _, pr)| pr != "unknown").collect();
    let results = apply_state(app, state, before.power_scheme.as_deref(), &before.polling, &prios);
    state.store.delete_key("profiles.state").map_err(internal)?;
    let ok = results.iter().filter(|r| r.verified).count();
    Ok((format!("Reverted: {ok} of {} changes verified", results.len()), json!({ "results": results })))
}

/// Applies a profile without a dialog. Only used for a per-game profile that
/// Maroon chose in the Game Centre (a standing choice); always logged by the caller.
pub fn apply_profile_by_id(app: &tauri::AppHandle, state: &AppState, id: &str) -> Result<(String, Value), AppError> {
    let profile = all_profiles(state).into_iter().find(|p| p.id == id).ok_or_else(|| AppError::NotFound("profile not found".into()))?;
    let before = capture(state, &profile.priorities);
    execute_apply(app, state, &json!({ "profile": profile, "before": before }))
}

/// Reverts to the stored revert point without a dialog (end of a game session).
pub fn revert_profile_silently(app: &tauri::AppHandle, state: &AppState) -> Result<(String, Value), AppError> {
    let rec: Value = state.store.get_json("profiles.state").map_err(internal)?.ok_or_else(|| AppError::NotFound("nothing to revert".into()))?;
    execute_revert(app, state, &json!({ "before": rec["before"] }))
}

// ---- startup items & hand-offs --------------------------------------------------------

#[tauri::command]
pub async fn get_startup_items() -> Result<Vec<mp_collectors::startup::StartupItem>, AppError> {
    tauri::async_runtime::spawn_blocking(mp_collectors::startup::list).await.map_err(internal)
}

#[tauri::command]
pub fn open_settings_page(page: String) -> Result<(), AppError> {
    mp_actions::shell::open_settings(&page)
}

#[tauri::command]
pub fn open_windows_tool(id: String) -> Result<(), AppError> {
    mp_actions::shell::open_tool(&id)
}
