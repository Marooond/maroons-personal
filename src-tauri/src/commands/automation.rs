//! Automation Studio and alerts commands.

use super::internal;
use crate::automation::{self as auto, Pending};
use crate::state::AppState;
use mp_actions::{Action, Issued};
use mp_alerts::AlertRule;
use mp_automation::organize::{self, Done};
use mp_automation::{cron::Cron, ActionSpec, Rule, Trigger};
use mp_core::AppError;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

const METRICS: &[&str] = &["cpu.total", "memory.usedPercent", "memory.commitPercent", "gpu.maxUtil", "gpu.maxTemp", "disk.active", "network.rx", "network.tx", "power.battery"];

fn validate(state: &AppState, r: &Rule) -> Result<(), AppError> {
    let bad = |m: String| Err(AppError::Invalid(m));
    if r.name.trim().is_empty() || r.name.len() > 80 {
        return bad("Give the rule a name (up to 80 characters)".into());
    }
    match &r.trigger {
        Trigger::Schedule { cron } => {
            Cron::parse(cron).map_err(AppError::Invalid)?;
        }
        Trigger::Interval { minutes } if *minutes == 0 || *minutes > 10_080 => return bad("Interval must be 1 minute to 7 days".into()),
        Trigger::FolderChanged { path } if !std::path::Path::new(path).is_dir() => return bad(format!("{path} is not a folder")),
        Trigger::Metric { key, for_secs, .. } if !METRICS.contains(&key.as_str()) || *for_secs > 86_400 => return bad("Unknown metric or duration".into()),
        Trigger::ProcessStarted { name } | Trigger::ProcessStopped { name } if name.is_empty() || name.contains(['\\', '/']) => return bad("Use a process name like steam.exe".into()),
        _ => {}
    }
    if r.actions.is_empty() {
        return bad("Add at least one action".into());
    }
    let profiles = super::performance::list_profiles_inner(state);
    for a in &r.actions {
        match a {
            ActionSpec::OrganizeFiles(s) => organize::validate(s).map_err(AppError::Invalid)?,
            ActionSpec::LaunchUrl { url } if !(url.starts_with("https://") || url.starts_with("http://")) => return bad("Links must start with https:// or http://".into()),
            ActionSpec::LaunchApp { path, .. } if !std::path::Path::new(path).is_file() => return bad(format!("{path} not found")),
            ActionSpec::SwitchProfile { profile_id } if !profiles.iter().any(|p| &p.id == profile_id) => return bad("Unknown profile".into()),
            ActionSpec::GenerateReport { kind } if !super::reports::KINDS.iter().any(|k| k.0 == kind) => return bad(format!("unknown report '{kind}'")),
            ActionSpec::EndProcess { name } if mp_collectors::protect::protected_names().any(|p| p.eq_ignore_ascii_case(name)) => {
                return Err(AppError::Refused(format!("{name} is a protected Windows process")))
            }
            _ => {}
        }
    }
    Ok(())
}

#[tauri::command]
pub fn list_rules(state: S) -> Result<Value, AppError> {
    let rules = auto::rules(&state);
    let runs = state.store.runs(None, 500).map_err(internal)?;
    let rows: Vec<Value> = rules
        .iter()
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap_or_default();
            v["needsApproval"] = json!(r.needs_approval());
            v["lastRun"] = runs.iter().find(|x| x["ruleId"] == r.id.as_str()).cloned().unwrap_or(Value::Null);
            v
        })
        .collect();
    Ok(json!({ "rules": rows, "paused": state.settings().automations_paused, "pending": *state.auto.pending.lock() }))
}

#[tauri::command]
pub fn save_rule(state: S, rule: Rule) -> Result<String, AppError> {
    let mut r = rule;
    validate(&state, &r)?;
    let mut list = auto::rules(&state);
    if r.id.is_empty() {
        r.id = format!("rule-{:x}", crate::jobs::rand_u64());
    }
    // An approval only covers the exact file actions it was given for.
    let old = list.iter().find(|x| x.id == r.id).cloned();
    r.approved_hash = old.and_then(|o| o.approved_hash).filter(|h| Some(h.clone()) == r.file_actions_hash());
    r.paused_reason = None;
    r.max_runs_per_hour = r.max_runs_per_hour.clamp(1, 120);
    list.retain(|x| x.id != r.id);
    list.push(r.clone());
    auto::save_rules(&state, &list).map_err(internal)?;
    state.auto.engine.lock().forget(&r.id);
    Ok(r.id)
}

#[tauri::command]
pub fn delete_rule(state: S, id: String) -> Result<(), AppError> {
    let mut list = auto::rules(&state);
    list.retain(|x| x.id != id);
    auto::save_rules(&state, &list).map_err(internal)
}

#[tauri::command]
pub fn set_rule_enabled(state: S, id: String, enabled: bool) -> Result<(), AppError> {
    let mut list = auto::rules(&state);
    let r = list.iter_mut().find(|x| x.id == id).ok_or_else(|| AppError::NotFound("rule not found".into()))?;
    r.enabled = enabled;
    r.paused_reason = None;
    state.auto.engine.lock().forget(&id);
    auto::save_rules(&state, &list).map_err(internal)
}

#[tauri::command]
pub async fn run_rule_now(app: tauri::AppHandle, state: S<'_>, id: String) -> Result<i64, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let r = auto::rules(&st).into_iter().find(|x| x.id == id).ok_or_else(|| AppError::NotFound("rule not found".into()))?;
        Ok(auto::execute(&app, &st, &r, "run now", false))
    })
    .await
    .map_err(internal)?
}

/// Dry run: what the file actions of a rule would do right now. Changes nothing.
#[tauri::command]
pub fn preview_rule(rule: Rule) -> Result<Vec<Value>, AppError> {
    let mut out = Vec::new();
    for a in &rule.actions {
        if let ActionSpec::OrganizeFiles(s) = a {
            let plan = organize::plan(s, mp_core::now_ms()).map_err(AppError::Invalid)?;
            out.push(json!({ "folder": s.folder, "mode": s.mode, "plan": plan }));
        }
    }
    Ok(out)
}

#[tauri::command]
pub fn prepare_approve_rule(state: S, id: String) -> Result<Issued, AppError> {
    let r = auto::rules(&state).into_iter().find(|x| x.id == id).ok_or_else(|| AppError::NotFound("rule not found".into()))?;
    let hash = r.file_actions_hash().ok_or_else(|| AppError::Invalid("This rule does not touch files".into()))?;
    let mut items = Vec::new();
    for a in &r.actions {
        if let ActionSpec::OrganizeFiles(s) = a {
            for p in organize::plan(s, mp_core::now_ms()).map_err(AppError::Invalid)? {
                // "file.pdf → Documents\file.pdf": the part that matters, not the long shared prefix.
                let short = |x: &str, n: usize| {
                    let parts: Vec<&str> = x.split('\\').collect();
                    parts[parts.len().saturating_sub(n)..].join("\\")
                };
                items.push(json!({ "path": format!("{} → {}", short(&p.from, 1), short(&p.to, 2)), "size": p.size }));
            }
        }
    }
    let preview = json!({
        "title": format!("Approve “{}” and run it now?", r.name),
        "files": items,
        "note": "This is the dry-run result for right now. After you approve, the rule runs these same actions automatically when triggered. Changing the rule's file actions needs a new approval. Every run is logged and moves can be undone from History.",
    });
    Ok(state.tokens.issue(Action::Custom { name: "approve_rule".into(), payload: json!({ "id": id, "hash": hash }) }, preview))
}

pub fn execute_approve(app: &tauri::AppHandle, state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let id = payload["id"].as_str().unwrap_or_default();
    let hash = payload["hash"].as_str().unwrap_or_default();
    let mut list = auto::rules(state);
    let r = list.iter_mut().find(|x| x.id == id).ok_or_else(|| AppError::NotFound("rule not found".into()))?;
    if r.file_actions_hash().as_deref() != Some(hash) {
        return Err(AppError::Refused("The rule changed after the preview. Review it again.".into()));
    }
    r.approved_hash = Some(hash.to_string());
    let rule = r.clone();
    auto::save_rules(state, &list).map_err(internal)?;
    state.auto.pending.lock().retain(|p| !(p.rule_id == id && p.kind == "approve_files"));
    let run = auto::execute(app, state, &rule, "approved first run", true);
    Ok((format!("Approved “{}” and ran it", rule.name), json!({ "runId": run })))
}

#[tauri::command]
pub fn get_runs(state: S, rule_id: Option<String>) -> Result<Vec<Value>, AppError> {
    state.store.runs(rule_id.as_deref(), 300).map_err(internal)
}

#[tauri::command]
pub fn prepare_undo_run(state: S, run_id: i64) -> Result<Issued, AppError> {
    let run = state.store.run(run_id).map_err(internal)?.ok_or_else(|| AppError::NotFound("run not found".into()))?;
    let groups = run["files"].as_array().cloned().unwrap_or_default();
    if groups.is_empty() || groups.iter().any(|g| g["undone"].as_bool() == Some(true)) {
        return Err(AppError::Invalid("This run has no file changes to undo, or was already undone".into()));
    }
    let mut items = Vec::new();
    for g in &groups {
        for d in g["done"].as_array().into_iter().flatten().filter(|d| d["ok"].as_bool() == Some(true)) {
            let short = |x: &str, n: usize| {
                let parts: Vec<&str> = x.split('\\').collect();
                parts[parts.len().saturating_sub(n)..].join("\\")
            };
            items.push(json!({ "path": format!("{} → back to {}", short(d["to"].as_str().unwrap_or(""), 2), short(d["from"].as_str().unwrap_or(""), 1)), "size": null }));
        }
    }
    let preview = json!({ "title": format!("Undo run #{run_id}?"), "files": items, "note": "Files are moved back only if they are still where the rule put them and nothing else has taken their original name." });
    Ok(state.tokens.issue(Action::Custom { name: "undo_run".into(), payload: json!({ "runId": run_id }) }, preview))
}

pub fn execute_undo(state: &AppState, payload: &Value) -> Result<(String, Value), AppError> {
    let run_id = payload["runId"].as_i64().unwrap_or(0);
    let run = state.store.run(run_id).map_err(internal)?.ok_or_else(|| AppError::NotFound("run not found".into()))?;
    let mut groups = run["files"].as_array().cloned().unwrap_or_default();
    let (mut ok, mut failed) = (0, 0);
    let mut detail = Vec::new();
    for g in &mut groups {
        let done: Vec<Done> = serde_json::from_value(g["done"].clone()).unwrap_or_default();
        let mode: organize::Mode = serde_json::from_value(g["mode"].clone()).unwrap_or(organize::Mode::Move);
        let res = organize::undo(&done, mode);
        ok += res.iter().filter(|r| r.ok).count();
        failed += res.iter().filter(|r| !r.ok).count();
        detail.extend(res);
        g["undone"] = json!(true);
    }
    state.store.set_run_files(run_id, &Value::Array(groups)).map_err(internal)?;
    Ok((format!("Undid run #{run_id}: {ok} file(s) restored{}", if failed > 0 { format!(", {failed} could not be") } else { String::new() }), json!({ "restored": detail })))
}

#[tauri::command]
pub fn dismiss_pending(state: S, id: String) {
    state.auto.pending.lock().retain(|p| p.id != id);
}

#[tauri::command]
pub fn get_pending(state: S) -> Vec<Pending> {
    state.auto.pending.lock().clone()
}

#[tauri::command]
pub fn set_automations_paused(app: tauri::AppHandle, state: S, paused: bool) -> Result<(), AppError> {
    let mut s = state.settings();
    s.automations_paused = paused;
    state.store.set_json("settings", &s).map_err(internal)?;
    *state.settings.write() = s;
    crate::tray::sync_pause(&app, paused);
    use tauri::Emitter;
    let _ = app.emit("settings-changed", ());
    Ok(())
}

// ---- alerts -------------------------------------------------------------------------------

#[tauri::command]
pub fn list_alert_rules(state: S) -> Value {
    json!({ "rules": auto::alert_rules(&state), "active": state.auto.alerts.lock().active() })
}

#[tauri::command]
pub fn save_alert_rules(state: S, rules: Vec<AlertRule>) -> Result<(), AppError> {
    for r in &rules {
        let ok_dir = match r.op {
            mp_alerts::Op::Above => r.clear_at <= r.threshold,
            mp_alerts::Op::Below => r.clear_at >= r.threshold,
        };
        if !ok_dir {
            return Err(AppError::Invalid(format!("{}: the reset value must be on the safe side of the threshold (hysteresis)", r.name)));
        }
        if r.for_secs > 86_400 {
            return Err(AppError::Invalid(format!("{}: duration too long", r.name)));
        }
    }
    state.store.set_json("alerts.rules", &rules).map_err(internal)
}

#[tauri::command]
pub fn snooze_alert(state: S, id: String, minutes: u32) -> Result<(), AppError> {
    let mut rules = auto::alert_rules(&state);
    let r = rules.iter_mut().find(|r| r.id == id).ok_or_else(|| AppError::NotFound("alert not found".into()))?;
    r.snoozed_until = (minutes > 0).then(|| mp_core::now_ms() + minutes as i64 * 60_000);
    state.store.set_json("alerts.rules", &rules).map_err(internal)
}

#[tauri::command]
pub fn get_alert_history(state: S, limit: Option<usize>) -> Result<Vec<Value>, AppError> {
    state.store.alert_history(limit.unwrap_or(100).min(1000)).map_err(internal)
}
