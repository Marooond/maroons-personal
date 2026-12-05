//! Automation + alerts runtime.
//!
//! * Alerts are evaluated on every telemetry frame (hysteresis, duration, snooze).
//! * Rules run on a 1 s engine thread. File-moving actions only dry-run until
//!   Maroon approves that exact action; "End process" never runs unattended:
//!   it becomes a pending confirmation in the app. There is no command action.

use crate::state::AppState;
use crate::telemetry::FrameHook;
use mp_alerts::AlertRule;
use mp_automation::organize;
use mp_automation::{ActionSpec, Context, Event, Rule};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub id: String,
    pub rule_id: String,
    pub rule_name: String,
    pub kind: String,
    pub message: String,
    pub data: Value,
    pub at: i64,
}

pub struct AutoState {
    pub engine: Mutex<mp_automation::Engine>,
    pub alerts: Mutex<mp_alerts::Engine>,
    pub pending: Mutex<Vec<Pending>>,
    pub tx: Mutex<Option<Sender<Event>>>,
    /// Folders recently changed by our own organise runs (loop guard).
    pub own_changes: Mutex<HashMap<String, Instant>>,
}

impl Default for AutoState {
    fn default() -> Self {
        Self { engine: Default::default(), alerts: Default::default(), pending: Default::default(), tx: Mutex::new(None), own_changes: Default::default() }
    }
}

pub fn rules(state: &AppState) -> Vec<Rule> {
    state.store.get_json::<Vec<Rule>>("automation.rules").ok().flatten().unwrap_or_default()
}

pub fn save_rules(state: &AppState, rules: &[Rule]) -> anyhow::Result<()> {
    state.store.set_json("automation.rules", &rules)
}

pub fn alert_rules(state: &AppState) -> Vec<AlertRule> {
    state.store.get_json::<Vec<AlertRule>>("alerts.rules").ok().flatten().unwrap_or_else(mp_alerts::default_rules)
}

pub fn send(state: &AppState, ev: Event) {
    if let Some(tx) = state.auto.tx.lock().as_ref() {
        let _ = tx.send(ev);
    }
}

fn local_hm(now_ms: i64) -> (u8, u32) {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    match Local.timestamp_millis_opt(now_ms).single() {
        Some(t) => (t.weekday().num_days_from_monday() as u8, t.hour() * 60 + t.minute()),
        None => (0, 0),
    }
}

fn in_quiet_hours(s: &mp_settings::Settings, now_ms: i64) -> bool {
    if !s.notifications.quiet_hours {
        return false;
    }
    let c = mp_automation::Condition::TimeWindow { start: s.notifications.quiet_start.clone(), end: s.notifications.quiet_end.clone() };
    let (wd, m) = local_hm(now_ms);
    mp_automation::condition_holds(&c, &Context { local_weekday: wd, local_minutes: m, ..Default::default() })
}

/// Windows toast, respecting the notification settings. `kind` is "alerts" or "automation".
pub fn notify(app: &AppHandle, state: &AppState, kind: &str, title: &str, body: &str, critical: bool) {
    let s = state.settings();
    let _ = app.emit("in-app-notification", json!({ "kind": kind, "title": title, "body": body, "critical": critical }));
    if !s.notifications.enabled || !s.notifications.toasts || s.notifications.muted_kinds.iter().any(|k| k == kind) {
        return;
    }
    if in_quiet_hours(&s, mp_core::now_ms()) && !critical {
        return;
    }
    use tauri_plugin_notification::NotificationExt;
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        tracing::warn!("toast failed: {e}");
    }
}

/// Frame hook: alerts on every telemetry frame.
pub fn alert_hook(state: Arc<AppState>) -> FrameHook {
    Box::new(move |app, frame| {
        let values: HashMap<String, f64> = frame.metrics.iter().cloned().collect();
        if values.is_empty() {
            return;
        }
        let rules = alert_rules(&state);
        let events = state.auto.alerts.lock().update(&rules, &values, frame.t);
        for e in events {
            if e.fired {
                let sev = if e.severity == mp_alerts::Severity::Critical { "critical" } else { "warning" };
                let _ = state.store.insert_alert(&e.rule_id, e.at, sev, &e.message, e.value);
                notify(app, &state, "alerts", &e.name, &e.message, sev == "critical");
                send(&state, Event::AlertFired(e.rule_id.clone()));
            } else {
                let _ = state.store.resolve_alert(&e.rule_id, e.at);
            }
            let _ = app.emit("alert", &e);
        }
    })
}

fn context(state: &AppState) -> Context {
    let now = mp_core::now_ms();
    let (wd, m) = local_hm(now);
    let latest = state.latest.read();
    let get = |sec: &str, path: &[&str]| -> Option<f64> {
        let mut v = latest.get(sec)?;
        for p in path {
            v = v.get(*p)?;
        }
        v.get("value").and_then(|x| x.as_f64())
    };
    let mut metrics = HashMap::new();
    for (k, sec, path) in [
        ("cpu.total", "cpu", vec!["total"]),
        ("memory.usedPercent", "memory", vec!["usedPercent"]),
        ("memory.commitPercent", "memory", vec!["commitPercent"]),
        ("gpu.maxUtil", "gpu", vec!["maxUtilization"]),
        ("gpu.maxTemp", "gpu", vec!["maxTemperature"]),
        ("disk.active", "disk", vec!["maxActivePercent"]),
        ("network.rx", "network", vec!["rxBps"]),
        ("network.tx", "network", vec!["txBps"]),
        ("power.battery", "power", vec!["percent"]),
    ] {
        if let Some(v) = get(sec, &path) {
            metrics.insert(k.to_string(), v);
        }
    }
    let on_ac = latest.get("power").and_then(|p| p.get("acOnline")).and_then(|v| v.as_bool());
    Context { now_ms: now, local_weekday: wd, local_minutes: m, on_ac, battery: metrics.get("power.battery").copied(), running: vec![], metrics }
}

fn uses_processes(rules: &[Rule]) -> bool {
    rules.iter().any(|r| {
        matches!(r.trigger, mp_automation::Trigger::ProcessStarted { .. } | mp_automation::Trigger::ProcessStopped { .. })
            || r.conditions.iter().any(|c| matches!(c, mp_automation::Condition::ProcessRunning { .. }))
    })
}

pub fn spawn(app: AppHandle, state: Arc<AppState>) {
    let (tx, rx) = channel();
    *state.auto.tx.lock() = Some(tx.clone());
    std::thread::Builder::new().name("automation".into()).spawn(move || run(app, state, rx, tx)).expect("spawn automation");
}

fn run(app: AppHandle, state: Arc<AppState>, rx: Receiver<Event>, tx: Sender<Event>) {
    let _ = tx.send(Event::AppStart);
    let mut last_net: Option<bool> = None;
    let mut last_procs: Option<HashSet<String>> = None;
    let mut last_proc_scan = Instant::now() - Duration::from_secs(60);
    let mut watchers: (Vec<String>, Vec<notify::RecommendedWatcher>) = (vec![], vec![]);
    let pending_folder: Arc<Mutex<HashMap<String, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    loop {
        let mut events: Vec<Event> = rx.try_iter().collect();
        events.push(Event::Tick);
        let rules = rules(&state);
        let mut ctx = context(&state);

        // Network transitions.
        let net = state.latest.read().get("network").and_then(|n| n.get("connected")).and_then(|v| v.as_bool());
        if let (Some(prev), Some(now)) = (last_net, net) {
            if prev != now {
                events.push(if now { Event::NetworkConnected } else { Event::NetworkDisconnected });
            }
        }
        last_net = net.or(last_net);

        // Process start/stop only when a rule needs it (cheap snapshot, names only).
        if uses_processes(&rules) && last_proc_scan.elapsed() >= Duration::from_secs(5) {
            last_proc_scan = Instant::now();
            if let Ok(s) = mp_collectors::process::snapshot() {
                let names: HashSet<String> = s.into_iter().map(|p| p.name.to_ascii_lowercase()).collect();
                if let Some(prev) = &last_procs {
                    for n in names.difference(prev) {
                        events.push(Event::ProcessStarted(n.clone()));
                    }
                    for n in prev.difference(&names) {
                        events.push(Event::ProcessStopped(n.clone()));
                    }
                }
                ctx.running = names.iter().cloned().collect();
                last_procs = Some(names);
            }
        } else if let Some(p) = &last_procs {
            ctx.running = p.iter().cloned().collect();
        }

        // Folder watchers for FolderChanged triggers (debounced 5 s, own changes ignored).
        let folders: Vec<String> = rules
            .iter()
            .filter(|r| r.enabled)
            .filter_map(|r| match &r.trigger {
                mp_automation::Trigger::FolderChanged { path } => Some(path.clone()),
                _ => None,
            })
            .collect();
        if folders != watchers.0 {
            watchers.1.clear();
            for f in &folders {
                let pf = pending_folder.clone();
                let key = f.clone();
                match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                    if res.is_ok() {
                        pf.lock().insert(key.clone(), Instant::now());
                    }
                }) {
                    Ok(mut w) => {
                        use notify::Watcher;
                        if let Err(e) = w.watch(std::path::Path::new(f), notify::RecursiveMode::NonRecursive) {
                            tracing::warn!("cannot watch {f}: {e}");
                        }
                        watchers.1.push(w);
                    }
                    Err(e) => tracing::warn!("watcher failed: {e}"),
                }
            }
            watchers.0 = folders;
        }
        {
            let mut pf = pending_folder.lock();
            let own = state.auto.own_changes.lock();
            let ready: Vec<String> = pf.iter().filter(|(_, t)| t.elapsed() >= Duration::from_secs(5)).map(|(k, _)| k.clone()).collect();
            for k in ready {
                pf.remove(&k);
                let ours = own.get(&k.to_ascii_lowercase()).is_some_and(|t| t.elapsed() < Duration::from_secs(15));
                if !ours {
                    events.push(Event::FolderChanged(k));
                }
            }
        }

        state.auto.engine.lock().kill_switch = state.settings().automations_paused;
        for ev in events {
            let (runs, paused) = state.auto.engine.lock().evaluate(&rules, &ev, &ctx);
            for p in paused {
                let mut rs = self::rules(&state);
                if let Some(r) = rs.iter_mut().find(|r| r.id == p.rule_id) {
                    r.paused_reason = Some(p.reason.clone());
                    notify(&app, &state, "automation", &format!("Rule paused: {}", r.name), &p.reason, false);
                }
                let _ = save_rules(&state, &rs);
            }
            for req in runs {
                if let Some(rule) = rules.iter().find(|r| r.id == req.rule_id) {
                    execute(&app, &state, rule, &req.trigger, false);
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Runs a rule's actions. `force_real` is used once, right after Maroon approves a dry run.
pub fn execute(app: &AppHandle, state: &AppState, rule: &Rule, trigger: &str, force_real: bool) -> i64 {
    let t0 = Instant::now();
    let started = mp_core::now_ms();
    let dry = rule.needs_approval() && !force_real;
    let mut results: Vec<String> = Vec::new();
    let mut files: Vec<Value> = Vec::new();
    let mut ok = true;
    let mut error = None;
    for a in &rule.actions {
        let r: Result<String, String> = match a {
            ActionSpec::Notify { title, body } => {
                notify(app, state, "automation", title, body, false);
                Ok(format!("Notified: {title}"))
            }
            ActionSpec::LaunchUrl { url } => {
                if url.starts_with("https://") || url.starts_with("http://") {
                    crate::commands::apps::shell_open(url, "").map(|_| format!("Opened {url}")).map_err(|e| e.to_string())
                } else {
                    Err("only http(s) links can be opened".into())
                }
            }
            ActionSpec::LaunchApp { path, args } => {
                if std::path::Path::new(path).is_file() {
                    crate::commands::apps::shell_open(path, args).map(|_| format!("Started {path}")).map_err(|e| e.to_string())
                } else {
                    Err(format!("{path} not found"))
                }
            }
            ActionSpec::SwitchProfile { profile_id } => crate::commands::performance::apply_profile_by_id(app, state, profile_id).map(|(s, _)| s).map_err(|e| e.to_string()),
            ActionSpec::OrganizeFiles(spec) => match organize::plan(spec, mp_core::now_ms()) {
                Err(e) => Err(e),
                Ok(plan) if dry => {
                    let n = plan.len();
                    let p = Pending {
                        id: format!("p-{:x}", crate::jobs::rand_u64()),
                        rule_id: rule.id.clone(),
                        rule_name: rule.name.clone(),
                        kind: "approve_files".into(),
                        message: format!("“{}” would {} {n} file(s). Review the preview and approve the first run.", rule.name, if spec.mode == organize::Mode::Move { "move" } else { "copy" }),
                        data: json!({ "plan": plan }),
                        at: mp_core::now_ms(),
                    };
                    add_pending(app, state, p);
                    Ok(format!("Dry run: {n} file(s) would be {}; waiting for your approval", if spec.mode == organize::Mode::Move { "moved" } else { "copied" }))
                }
                Ok(plan) => {
                    state.auto.own_changes.lock().insert(spec.folder.to_ascii_lowercase(), Instant::now());
                    let done = organize::execute(&plan, spec.mode);
                    let moved = done.iter().filter(|d| d.ok).count();
                    let failed = done.len() - moved;
                    files.push(json!({ "folder": spec.folder, "mode": spec.mode, "done": done }));
                    Ok(format!("{} {moved} file(s){}", if spec.mode == organize::Mode::Move { "Moved" } else { "Copied" }, if failed > 0 { format!(", {failed} skipped") } else { String::new() }))
                }
            },
            ActionSpec::EndProcess { name } => {
                let p = Pending {
                    id: format!("p-{:x}", crate::jobs::rand_u64()),
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    kind: "end_process".into(),
                    message: format!("“{}” wants to end {name}. Ending a process always needs your confirmation.", rule.name),
                    data: json!({ "name": name }),
                    at: mp_core::now_ms(),
                };
                add_pending(app, state, p);
                Ok(format!("Asked you to confirm ending {name}"))
            }
            ActionSpec::Log { message } => state.store.log_event("automation.log", message, &json!({ "rule": rule.id }), true).map(|_| format!("Logged: {message}")).map_err(|e| e.to_string()),
            ActionSpec::GenerateReport { kind } => crate::commands::reports::scheduled_report(state, kind).map_err(|e| e.to_string()),
        };
        match r {
            Ok(s) => results.push(s),
            Err(e) => {
                ok = false;
                results.push(format!("Failed: {e}"));
                error.get_or_insert(e);
            }
        }
    }
    let result = results.join(" · ");
    let id = state
        .store
        .insert_run(&rule.id, started, t0.elapsed().as_millis() as i64, trigger, dry, ok, &result, &Value::Array(files), error.as_deref())
        .unwrap_or(0);
    let _ = app.emit("automation-run", json!({ "ruleId": rule.id, "runId": id, "ok": ok, "dryRun": dry }));
    id
}

fn add_pending(app: &AppHandle, state: &AppState, p: Pending) {
    notify(app, state, "automation", &format!("Needs your approval: {}", p.rule_name), &p.message, false);
    let mut list = state.auto.pending.lock();
    list.retain(|x| !(x.rule_id == p.rule_id && x.kind == p.kind));
    list.push(p);
    let _ = app.emit("automation-pending", list.len());
}
