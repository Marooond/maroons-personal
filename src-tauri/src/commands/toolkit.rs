//! Power Toolkit, part 1 (M10): Right Now, Memory and Quick Actions.
//! Every side effect is prepared here (validated, previewed, token issued) and
//! executed only from `confirm_action`.

use super::internal;
use crate::state::AppState;
use mp_actions::appctl::{self, Root};
use mp_actions::{Action, Issued};
use mp_collectors::activity::{AppGroup, LEAK_MIN_SPAN_MS};
use mp_collectors::process::ProcessCollector;
use mp_core::units::fmt_bytes;
use mp_core::AppError;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

// ---- read-only ------------------------------------------------------------------

#[tauri::command]
pub fn get_leak_watch(state: S) -> Value {
    let a = &state.activity;
    json!({
        "flags": *a.leaks.read(),
        "since": *a.since.read(),
        "tracked": *a.tracked.read(),
        "lastSample": *a.last_sample.read(),
        "minSpanMs": LEAK_MIN_SPAN_MS,
        "intervalMs": crate::activity::INTERVAL.as_millis() as u64,
    })
}

/// How many apps the Memory page charts; matches the rows it shows.
const TREND_APPS: usize = 12;

/// Top apps by memory over the last `hours` (1–48), one point a minute.
#[tauri::command]
pub async fn get_app_usage(state: S<'_>, hours: u32) -> Result<Value, AppError> {
    let hours = hours.clamp(1, 48) as i64;
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let now = mp_core::now_ms();
        let apps = store.app_usage_series(now - hours * 3_600_000, now, TREND_APPS).map_err(internal)?;
        Ok(json!({ "from": now - hours * 3_600_000, "to": now, "apps": apps }))
    })
    .await
    .map_err(internal)?
}

/// The user app (has a window, not protected, not Windows) using the most memory right now.
pub fn heaviest_app() -> Result<Option<AppGroup>, AppError> {
    let mut pc = ProcessCollector::new();
    let rows = pc.collect().map_err(internal)?;
    let groups = pc.groups(&rows);
    Ok(groups.into_iter().filter(|g| g.has_window && !g.is_windows && g.protected_reason.is_none()).max_by_key(|g| g.private_ws))
}

#[tauri::command]
pub async fn get_heaviest_app() -> Result<Option<AppGroup>, AppError> {
    tauri::async_runtime::spawn_blocking(heaviest_app).await.map_err(internal)?
}

/// Opens an allow-listed documentation page (e.g. Microsoft's RAMMap page) in the browser.
#[tauri::command]
pub fn open_help_link(id: String) -> Result<(), AppError> {
    mp_actions::shell::open_link(&id)
}

// ---- prepare (preview + token) --------------------------------------------------

fn member_list(targets: &[mp_actions::process::Target]) -> Value {
    json!(targets.iter().map(|t| json!({ "pid": t.pid, "name": t.name })).collect::<Vec<_>>())
}

#[tauri::command]
pub fn prepare_end_app(state: S, roots: Vec<Root>, name: String) -> Result<Issued, AppError> {
    let targets = appctl::preview_app(&roots)?;
    let preview = json!({
        "title": format!("End {name}?"),
        "target": { "name": name },
        "children": member_list(&targets),
        "childrenLabel": format!("These {} process(es) will be ended:", targets.len()),
        "warning": "Ending an app closes it immediately: anything unsaved in it is lost. Prefer Close when the app has a window.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "end_app".into(), payload: json!({ "roots": roots, "name": name }) }, preview))
}

#[tauri::command]
pub fn prepare_close_app(state: S, roots: Vec<Root>, name: String) -> Result<Issued, AppError> {
    let targets = appctl::preview_app(&roots)?;
    let pids: std::collections::HashSet<u32> = targets.iter().map(|t| t.pid).collect();
    let windows = appctl::windows_of(&pids).len();
    if windows == 0 {
        return Err(AppError::Refused(format!("{name} has no open windows to close. Use End instead (unsaved work is lost).")));
    }
    let preview = json!({
        "title": format!("Close {name}?"),
        "target": { "name": name },
        "note": format!(
            "Asks {name} to close its {windows} window(s), the same as clicking X. It can save first or ask you about unsaved work; \
             nothing is forced. {} process(es) belong to it.",
            targets.len()
        ),
    });
    Ok(state.tokens.issue(Action::Custom { name: "close_app".into(), payload: json!({ "roots": roots, "name": name }) }, preview))
}

#[tauri::command]
pub fn prepare_restart_app(state: S, roots: Vec<Root>, name: String) -> Result<Issued, AppError> {
    let targets = appctl::preview_app(&roots)?;
    if roots.len() != 1 {
        return Err(AppError::Invalid("Restart works on an app with a single top process".into()));
    }
    let exe = targets.iter().find(|t| t.pid == roots[0].pid).and_then(|t| t.exe.clone()).ok_or_else(|| {
        AppError::PermissionRequired("The app's program path can't be read without administrator, so it can't be restarted from here.".into())
    })?;
    let preview = json!({
        "title": format!("Restart {name}?"),
        "target": { "name": name, "exe": exe },
        "note": "Asks the app to close (like clicking X), waits up to 20 seconds for it to exit, then starts it again. \
                 It starts fresh, without the files or arguments it was opened with. If it doesn't close (for example it asks \
                 to save), it is not restarted.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "restart_app".into(), payload: json!({ "roots": roots, "name": name, "exe": exe }) }, preview))
}

#[tauri::command]
pub fn prepare_app_priority(state: S, roots: Vec<Root>, name: String, priority: String) -> Result<Issued, AppError> {
    if mp_actions::process::priority_class(&priority).is_none() {
        return Err(AppError::Invalid(format!("unsupported priority '{priority}'")));
    }
    let targets = appctl::preview_app(&roots)?;
    let members: Vec<Root> = targets.iter().map(|t| Root { pid: t.pid, create_time: t.create_time.clone() }).collect();
    let preview = json!({
        "title": format!("Change the priority of {name}?"),
        "target": { "name": name },
        "from": "current",
        "to": priority,
        "children": member_list(&targets),
        "childrenLabel": format!("Applies to these {} process(es) until they exit:", targets.len()),
        "note": "Lower priority lets other apps go first when the CPU is busy; it doesn't make this app use less memory. \
                 Windows forgets the change when the app restarts.",
    });
    Ok(state.tokens.issue(
        Action::Custom { name: "app_priority".into(), payload: json!({ "members": members, "name": name, "priority": priority }) },
        preview,
    ))
}

#[tauri::command]
pub fn prepare_trim_working_set(state: S, pid: u32, create_time: String) -> Result<Issued, AppError> {
    let ct: u64 = create_time.parse().map_err(|_| AppError::Invalid("bad creation time".into()))?;
    let p = mp_actions::process::verify(pid, ct)?;
    if let Some(why) = mp_collectors::protect::reason(&p.name, pid, None, std::process::id()) {
        return Err(AppError::Refused(format!("{} is protected: {why}", p.name)));
    }
    let preview = json!({
        "title": format!("Trim the working set of {}?", p.name),
        "target": { "name": p.name, "pid": pid },
        "warning": format!(
            "Advanced. Windows moves this app's {} of RAM pages to standby or the page file (EmptyWorkingSet). It does not free \
             memory for long: the app pulls the pages back as soon as it uses them, and it may stutter while it does.",
            fmt_bytes(p.working_set)
        ),
    });
    Ok(state.tokens.issue(Action::Custom { name: "trim_working_set".into(), payload: json!({ "pid": pid, "createTime": create_time, "name": p.name }) }, preview))
}

#[tauri::command]
pub fn prepare_restart_explorer(state: S) -> Result<Issued, AppError> {
    let preview = json!({
        "title": "Restart Windows Explorer?",
        "note": "Explorer draws the taskbar, Start and desktop. Restarting it fixes a frozen taskbar or Start menu. The screen \
                 flickers for a moment and open File Explorer windows close; your apps keep running.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "restart_explorer".into(), payload: json!({}) }, preview))
}

#[tauri::command]
pub fn prepare_flush_dns(state: S) -> Result<Issued, AppError> {
    let preview = json!({
        "title": "Flush the DNS cache?",
        "note": "Windows forgets the addresses it has looked up and asks your DNS server again next time (ipconfig /flushdns). \
                 Harmless; it can fix websites that moved or fail to load. Some Windows versions only allow this as administrator: \
                 if so, Windows asks for permission (UAC) for this one command.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "flush_dns".into(), payload: json!({}) }, preview))
}

// ---- execute (from confirm_action only) -----------------------------------------

fn roots_of(payload: &Value, key: &str) -> Result<Vec<Root>, AppError> {
    serde_json::from_value(payload[key].clone()).map_err(|e| AppError::Invalid(e.to_string()))
}

pub fn execute(name: &str, payload: &Value) -> Result<(String, Value), AppError> {
    let app = payload["name"].as_str().unwrap_or("the app").to_string();
    match name {
        "end_app" => {
            let ended = appctl::end_app(&roots_of(payload, "roots")?)?;
            Ok((format!("Ended {app} ({} process(es))", ended.len()), json!({ "ended": ended })))
        }
        "close_app" => {
            let roots = roots_of(payload, "roots")?;
            let n = appctl::close_app(&roots)?;
            let closed = appctl::wait_exit(&roots, std::time::Duration::from_secs(8));
            let summary = if closed {
                format!("{app} closed")
            } else {
                format!("Asked {app} to close ({n} window(s)); it is still running — it may be asking to save")
            };
            Ok((summary, json!({ "windows": n, "exited": closed })))
        }
        "restart_app" => {
            let exe = payload["exe"].as_str().ok_or_else(|| AppError::Invalid("missing exe".into()))?;
            let msg = appctl::restart_app(&roots_of(payload, "roots")?, exe)?;
            Ok((format!("Restarted {app}"), json!({ "detail": msg })))
        }
        "app_priority" => {
            let pr = payload["priority"].as_str().unwrap_or("");
            let (n, skipped) = appctl::set_app_priority(&roots_of(payload, "members")?, pr)?;
            Ok((format!("Set {app} to {} priority ({n} process(es))", pr.replace('_', " ")), json!({ "changed": n, "skipped": skipped })))
        }
        "trim_working_set" => {
            let pid = payload["pid"].as_u64().unwrap_or(0) as u32;
            let ct: u64 = payload["createTime"].as_str().and_then(|s| s.parse().ok()).ok_or_else(|| AppError::Invalid("bad creation time".into()))?;
            let (before, after) = appctl::trim_working_set(pid, ct)?;
            Ok((
                format!("Trimmed {app}: working set {} → {}", fmt_bytes(before), fmt_bytes(after)),
                json!({ "before": before, "after": after }),
            ))
        }
        "restart_explorer" => Ok((appctl::restart_explorer()?, json!({}))),
        "flush_dns" => Ok((appctl::flush_dns()?, json!({}))),
        other => Err(AppError::Invalid(format!("unknown toolkit action {other}"))),
    }
}
