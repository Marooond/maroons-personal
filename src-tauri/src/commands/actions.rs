//! The single execution path for confirmed actions. The UI receives a token
//! from a `prepare_*` command, shows the preview in a confirmation dialog, and
//! only then calls `confirm_action`. Every execution is written to the event log.

use super::internal;
use crate::state::AppState;
use mp_actions::Action;
use mp_core::AppError;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    pub summary: String,
    pub details: Value,
    pub log_id: Option<i64>,
}

#[tauri::command]
pub async fn confirm_action(app: tauri::AppHandle, state: State<'_, Arc<AppState>>, token: String) -> Result<ActionResult, AppError> {
    let action = state.tokens.redeem(&token)?;
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute(&app, &st, action)).await.map_err(internal)?
}

#[tauri::command]
pub fn cancel_action(state: State<'_, Arc<AppState>>, token: String) {
    state.tokens.cancel(&token);
}

fn log(state: &AppState, kind: &str, summary: &str, details: &Value, ok: bool) -> Option<i64> {
    state.store.log_event(kind, summary, details, ok).map_err(|e| tracing::error!("event log write failed: {e:#}")).ok()
}

fn execute(app: &tauri::AppHandle, state: &AppState, action: Action) -> Result<ActionResult, AppError> {
    let (kind, result): (&str, Result<(String, Value), AppError>) = match &action {
        Action::EndProcess { pid, create_time, name, tree } => (
            "action.end_process",
            mp_actions::process::end(*pid, *create_time, *tree).map(|ended| {
                (format!("Ended {}{}", name, if *tree { " and its child processes" } else { "" }), json!({ "pid": pid, "ended": ended }))
            }),
        ),
        Action::SetPriority { pid, create_time, name, priority } => (
            "action.set_priority",
            mp_actions::process::set_priority(*pid, *create_time, priority)
                .map(|_| (format!("Set {name} priority to {}", priority.replace('_', " ")), json!({ "pid": pid, "priority": priority, "verified": true }))),
        ),
        Action::SetPowerScheme { guid, name } => (
            "action.power_scheme",
            mp_actions::power::set_active(guid).map(|_| (format!("Switched power plan to {name}"), json!({ "guid": guid, "verified": true }))),
        ),
        Action::Custom { name, payload } => match name.as_str() {
            "apply_profile" => ("action.apply_profile", super::performance::execute_apply(app, state, payload)),
            "revert_profile" => ("action.revert_profile", super::performance::execute_revert(app, state, payload)),
            "cleanup" => ("cleanup.run", super::storage::execute_cleanup(state, payload)),
            "delete_files" => ("files.delete", super::storage::execute_delete_files(payload)),
            "empty_recycle_bin" => ("cleanup.empty_recycle_bin", super::storage::execute_empty_bin(payload)),
            "undo_removal" => ("cleanup.undo", super::storage::execute_undo_removal(state, payload)),
            "safety_net" => ("cleanup.safety_net", super::storage::execute_safety_net(payload)),
            "uninstall_app" => ("apps.uninstall_handoff", super::apps::execute_uninstall(payload)),
            "approve_rule" => ("automation.approve", super::automation::execute_approve(app, state, payload)),
            "undo_run" => ("automation.undo", super::automation::execute_undo(state, payload)),
            "restore" => ("data.restore", super::data::execute_restore(app, state, payload)),
            "import_settings" => ("data.import", super::data::execute_import(app, state, payload)),
            "clear_history" => ("data.clear_history", super::data::execute_clear(state)),
            "end_app" | "close_app" | "restart_app" | "app_priority" | "trim_working_set" | "restart_explorer" | "flush_dns" => {
                let kind = match name.as_str() {
                    "end_app" => "toolkit.end_app",
                    "close_app" => "toolkit.close_app",
                    "restart_app" => "toolkit.restart_app",
                    "app_priority" => "toolkit.app_priority",
                    "trim_working_set" => "toolkit.trim_working_set",
                    "restart_explorer" => "toolkit.restart_explorer",
                    _ => "toolkit.flush_dns",
                };
                (kind, super::toolkit::execute(name, payload))
            }
            "gpu_prefs" => ("gpu.prefs", super::gpu::execute(payload)),
            "perf_mode" | "perf_restore" | "perf_helper" => (if name == "perf_helper" { "perf.helper" } else { "perf.mode" }, super::perf::execute(state, name, payload)),
            other => ("action.unknown", Err(AppError::Invalid(format!("unknown action {other}")))),
        },
    };
    match result {
        Ok((summary, details)) => {
            let log_id = log(state, kind, &summary, &json!({ "action": action, "result": details }), true);
            Ok(ActionResult { ok: true, summary, details, log_id })
        }
        Err(e) => {
            log(state, kind, &format!("Failed: {e}"), &json!({ "action": action, "error": e }), false);
            Err(e)
        }
    }
}
