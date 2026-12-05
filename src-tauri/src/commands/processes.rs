use super::internal;
use crate::state::{AppState, TelemetryCmd};
use mp_actions::{Action, Issued};
use mp_collectors::process as procs;
use mp_core::AppError;
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

fn parse_ct(s: &str) -> Result<u64, AppError> {
    s.parse().map_err(|_| AppError::Invalid("bad process creation time".into()))
}

/// Pages and rules ask for on-demand collectors (e.g. the process list) while they need them.
#[tauri::command]
pub fn demand_collector(state: S, id: String, on: bool) -> Result<(), AppError> {
    if !["processes"].contains(&id.as_str()) {
        return Err(AppError::Invalid(format!("{id} is not an on-demand collector")));
    }
    state.send(TelemetryCmd::Demand(id, if on { 1 } else { -1 }));
    Ok(())
}

#[tauri::command]
pub fn prepare_end_process(state: S, pid: u32, create_time: String, tree: bool) -> Result<Issued, AppError> {
    let ct = parse_ct(&create_time)?;
    let (target, children) = mp_actions::process::preview_end(pid, ct, tree)?;
    let preview = json!({
        "title": if tree { format!("End {} and its child processes?", target.name) } else { format!("End {}?", target.name) },
        "target": target,
        "children": children,
        "warning": "Unsaved work in these programs will be lost.",
    });
    Ok(state.tokens.issue(Action::EndProcess { pid, create_time: ct, name: target.name.clone(), tree }, preview))
}

#[tauri::command]
pub fn prepare_set_priority(state: S, pid: u32, create_time: String, priority: String) -> Result<Issued, AppError> {
    let ct = parse_ct(&create_time)?;
    if mp_actions::process::priority_class(&priority).is_none() {
        return Err(AppError::Invalid(format!("unsupported priority '{priority}'")));
    }
    let p = mp_actions::process::verify(pid, ct)?;
    let current = procs::priority_of(pid).unwrap_or("unknown");
    let preview = json!({
        "title": format!("Change the priority of {}?", p.name),
        "target": { "pid": pid, "name": p.name },
        "from": current,
        "to": priority,
        "note": "Priority lasts until the process exits. Windows decides the final scheduling.",
    });
    Ok(state.tokens.issue(Action::SetPriority { pid, create_time: ct, name: p.name, priority }, preview))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDetails {
    pid: u32,
    name: String,
    exe: Option<String>,
    command_line: Option<String>,
    command_line_note: Option<String>,
    priority: Option<String>,
    description: Option<String>,
    company: Option<String>,
    product: Option<String>,
    version: Option<String>,
    signer: Option<String>,
    signer_note: String,
}

#[tauri::command]
pub async fn get_process_details(pid: u32, create_time: String) -> Result<ProcessDetails, AppError> {
    let ct = parse_ct(&create_time)?;
    tauri::async_runtime::spawn_blocking(move || {
        let p = mp_actions::process::verify(pid, ct)?;
        let exe = procs::open_limited(pid).and_then(|h| {
            let r = procs::exe_path(h);
            unsafe { windows_sys::Win32::Foundation::CloseHandle(h) };
            r
        });
        let cmd = procs::command_line(pid);
        let info = exe.as_deref().map(procs::file_version_info).unwrap_or_default();
        Ok(ProcessDetails {
            pid,
            name: p.name,
            command_line_note: cmd.is_none().then(|| "Not readable without administrator (protected or elevated process)".to_string()),
            command_line: cmd,
            priority: procs::priority_of(pid).map(str::to_string),
            description: info.get("FileDescription").cloned(),
            company: info.get("CompanyName").cloned(),
            product: info.get("ProductName").cloned(),
            version: info.get("FileVersion").cloned(),
            signer: None,
            signer_note: "Signature verification arrives with the Applications module (M5); the publisher above comes from the file's version resource, which is not a signature.".into(),
            exe,
        })
    })
    .await
    .map_err(internal)?
}

/// Opens Explorer at a process's executable.
#[tauri::command]
pub fn reveal_process(pid: u32, create_time: String) -> Result<(), AppError> {
    let ct = parse_ct(&create_time)?;
    mp_actions::process::verify(pid, ct)?;
    let h = procs::open_limited(pid).ok_or_else(|| AppError::PermissionRequired("Requires administrator to read this process's path".into()))?;
    let exe = procs::exe_path(h);
    unsafe { windows_sys::Win32::Foundation::CloseHandle(h) };
    let exe = exe.ok_or_else(|| AppError::PermissionRequired("Requires administrator to read this process's path".into()))?;
    mp_actions::shell::reveal(std::path::Path::new(&exe))
}
