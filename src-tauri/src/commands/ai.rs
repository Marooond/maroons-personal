//! AI Assistant (optional, off by default). Builds a redacted request, shows
//! the exact payload, and sends it only when Maroon clicks Send in the preview.
//! API keys live in Windows Credential Manager; they are never stored in the
//! database, shown, or logged. The assistant cannot execute anything.

use super::internal;
use crate::state::AppState;
use mp_ai::{Intent, Redaction, Request};
use mp_core::AppError;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;
const KEYRING_SERVICE: &str = "MaroonsPersonal";

fn pending() -> &'static Mutex<HashMap<String, Request>> {
    static P: OnceLock<Mutex<HashMap<String, Request>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_entry(provider: &str) -> Result<keyring::Entry, AppError> {
    keyring::Entry::new(KEYRING_SERVICE, &format!("ai-{provider}")).map_err(|e| AppError::Internal(e.to_string()))
}

fn has_key(provider: &str) -> bool {
    key_entry(provider).and_then(|e| e.get_password().map_err(|e| AppError::Internal(e.to_string()))).is_ok()
}

#[tauri::command]
pub async fn ai_status(state: S<'_>) -> Result<Value, AppError> {
    let s = state.settings().ai;
    tauri::async_runtime::spawn_blocking(move || {
        let ollama = if s.provider == "ollama" && s.enabled {
            let url = format!("{}/api/tags", s.base_url.trim_end_matches('/'));
            match ureq::get(&url).timeout(Duration::from_millis(1500)).call() {
                Ok(r) => {
                    let v: Value = r.into_json().unwrap_or_default();
                    let models: Vec<String> = v["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str().map(str::to_string)).collect();
                    json!({ "reachable": true, "models": models })
                }
                Err(_) => json!({ "reachable": false, "models": [] }),
            }
        } else {
            Value::Null
        };
        let configured = s.enabled && !s.model.is_empty() && match s.provider.as_str() {
            "ollama" => ollama["reachable"] == true,
            p => has_key(p),
        };
        Ok(json!({ "enabled": s.enabled, "provider": s.provider, "model": s.model, "hasKey": s.provider != "ollama" && has_key(&s.provider), "ollama": ollama, "configured": configured }))
    })
    .await
    .map_err(internal)?
}

#[tauri::command]
pub fn set_ai_key(provider: String, key: String) -> Result<(), AppError> {
    if !["anthropic", "openai"].contains(&provider.as_str()) {
        return Err(AppError::Invalid("Only cloud providers use a key".into()));
    }
    let k = key.trim();
    if k.len() < 10 || k.len() > 400 || k.chars().any(char::is_whitespace) {
        return Err(AppError::Invalid("That does not look like an API key".into()));
    }
    key_entry(&provider)?.set_password(k).map_err(|e| AppError::Internal(format!("Credential Manager: {e}")))
}

#[tauri::command]
pub fn delete_ai_key(provider: String) -> Result<(), AppError> {
    match key_entry(&provider)?.delete_credential() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(AppError::Internal(e.to_string())),
    }
}

fn identity() -> mp_ai::Identity {
    mp_ai::Identity {
        username: std::env::var("USERNAME").unwrap_or_default(),
        hostname: std::env::var("COMPUTERNAME").unwrap_or_default(),
        home: std::env::var("USERPROFILE").unwrap_or_default(),
        serials: vec![],
    }
}

fn health_context(state: &AppState) -> String {
    let l = state.latest.read().clone();
    // Rounded so the payload is readable (and carries no needless precision).
    let v = |sec: &str, k: &str| -> String {
        match l.get(sec).and_then(|x| x.get(k)).and_then(|x| x.get("value")) {
            Some(Value::Number(n)) => n.as_f64().map(|f| if f.abs() >= 1e6 { mp_core::units::fmt_bytes(f as u64) } else { format!("{f:.1}") }).unwrap_or_default(),
            Some(other) if !other.is_null() => other.to_string(),
            _ => "not available".into(),
        }
    };
    let mut lines = vec![
        format!("CPU: {}% (model {})", v("cpu", "total"), l.get("cpu").and_then(|c| c.get("name")).cloned().unwrap_or_default()),
        format!("Memory used: {}% ; commit {}% of limit ; standby cache {}", v("memory", "usedPercent"), v("memory", "commitPercent"), v("memory", "standby")),
        format!("Busiest GPU: {}% ; GPU temperature {} °C (CPU package temperature is not measurable without a driver)", v("gpu", "maxUtilization"), v("gpu", "maxTemperature")),
        format!("Disk active: {}%", v("disk", "maxActivePercent")),
    ];
    for d in mp_collectors::disk::volumes() {
        lines.push(format!("Drive {} {:.0}% used, {} free of {}", d.root, d.used_percent, mp_core::units::fmt_bytes(d.free), mp_core::units::fmt_bytes(d.total)));
    }
    if let Some(p) = l.get("power").filter(|p| p["hasBattery"] == true) {
        let r1 = |x: &Value| x.as_f64().map(|f| format!("{f:.1}")).unwrap_or_else(|| "not available".into());
        lines.push(format!("Battery {}% ; wear {}% ; on AC: {}", r1(&p["percent"]["value"]), r1(&p["wearPercent"]["value"]), p["acOnline"]));
    }
    if let Ok(snap) = mp_collectors::process::snapshot() {
        let mut top: Vec<_> = snap.iter().filter(|p| p.pid > 4).collect();
        top.sort_by(|a, b| b.private_bytes.cmp(&a.private_bytes));
        lines.push(format!("{} processes. Largest private memory: {}", snap.len(), top.iter().take(6).map(|p| format!("{} {}", p.name, mp_core::units::fmt_bytes(p.private_bytes))).collect::<Vec<_>>().join(", ")));
    }
    if let Ok(a) = state.store.alert_history(10) {
        let recent: Vec<String> = a.iter().filter(|x| x["firedAt"].as_i64().unwrap_or(0) > mp_core::now_ms() - 86_400_000).map(|x| x["message"].as_str().unwrap_or("").to_string()).collect();
        lines.push(format!("Alerts in the last 24 h: {}", if recent.is_empty() { "none".into() } else { recent.join("; ") }));
    }
    lines.join("\n")
}

fn metric_context(state: &AppState, key: &str) -> String {
    let now = mp_core::now_ms();
    let pts = state.store.read_points(mp_store::Tier::S5, key, now - 3_600_000, now).unwrap_or_default();
    let cur = state.ring.lock().get(key, now - 10_000).last().map(|x| x.1);
    let (avg, max) = if pts.is_empty() { (None, None) } else { (Some(pts.iter().map(|p| p.avg).sum::<f64>() / pts.len() as f64), pts.iter().map(|p| p.max).reduce(f64::max)) };
    format!("Metric: {key}\nCurrent value: {cur:?}\nLast hour average: {avg:?}, peak: {max:?}\nMemory facts: standby cache is reusable instantly; commit charge near its limit means real memory pressure.")
}

/// Recent errors and critical events from the System and Application logs (read locally).
fn event_errors() -> String {
    let mut out = String::new();
    for log in ["System", "Application"] {
        let r = std::process::Command::new("wevtutil")
            .args(["qe", log, "/q:*[System[(Level=1 or Level=2) and TimeCreated[timediff(@SystemTime) <= 604800000]]]", "/c:12", "/rd:true", "/f:text"])
            .output();
        let Ok(o) = r else { continue };
        let text = String::from_utf8_lossy(&o.stdout).to_string();
        for block in text.split("Event[").skip(1).take(12) {
            let field = |name: &str| block.lines().find_map(|l| l.trim().strip_prefix(name).map(|v| v.trim().to_string())).unwrap_or_default();
            let desc = block.split("Description:").nth(1).unwrap_or("").trim().lines().next().unwrap_or("").chars().take(300).collect::<String>();
            out.push_str(&format!("[{log}] {} {} (event {}): {desc}\n", field("Date:"), field("Source:"), field("Event ID:")));
        }
    }
    if out.is_empty() {
        "No error or critical events in the last 7 days (or the logs could not be read).".into()
    } else {
        out
    }
}

#[tauri::command]
pub async fn prepare_ai(state: S<'_>, intent: Intent, question: String, metric: Option<String>) -> Result<Value, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let ai = st.settings().ai;
        if !ai.enabled {
            return Err(AppError::Refused("The AI assistant is off. Turn it on in this page's settings first.".into()));
        }
        if ai.model.trim().is_empty() {
            return Err(AppError::Invalid("Choose a model first".into()));
        }
        if question.len() > 4000 {
            return Err(AppError::Invalid("Question is too long".into()));
        }
        let context = match intent {
            Intent::ExplainMetric => metric_context(&st, metric.as_deref().unwrap_or("cpu.total")),
            Intent::InterpretErrors => event_errors(),
            _ => health_context(&st),
        };
        let r = Redaction { usernames: ai.redact_usernames, paths: ai.redact_paths, hostnames: ai.redact_hostnames, ips: ai.redact_ips, macs: ai.redact_macs, serials: ai.redact_serials };
        let id = identity();
        let user = mp_ai::redact(&mp_ai::user_prompt(intent, &question, &context), &r, &id);
        let req = mp_ai::build_request(&ai.provider, &ai.model, &ai.base_url, &mp_ai::system_prompt(), &user).map_err(AppError::Invalid)?;
        let pid = format!("{:x}", crate::jobs::rand_u64());
        let preview = json!({ "id": pid, "url": req.url, "headers": req.headers, "body": req.body, "external": ai.provider != "ollama", "provider": ai.provider });
        pending().lock().insert(pid, req);
        Ok(preview)
    })
    .await
    .map_err(internal)?
}

#[tauri::command]
pub fn cancel_ai(id: String) {
    pending().lock().remove(&id);
}

/// Sends exactly the previewed request (single use).
#[tauri::command]
pub async fn send_ai(state: S<'_>, id: String) -> Result<Value, AppError> {
    let req = pending().lock().remove(&id).ok_or_else(|| AppError::Refused("This preview was already used or cancelled".into()))?;
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut call = ureq::post(&req.url).timeout(Duration::from_secs(90)).set("Content-Type", "application/json");
        match req.provider.as_str() {
            "anthropic" => {
                let k = key_entry("anthropic")?.get_password().map_err(|_| AppError::Invalid("No Anthropic API key saved".into()))?;
                call = call.set("x-api-key", &k).set("anthropic-version", "2023-06-01");
            }
            "openai" => {
                let k = key_entry("openai")?.get_password().map_err(|_| AppError::Invalid("No API key saved".into()))?;
                call = call.set("Authorization", &format!("Bearer {k}"));
            }
            _ => {}
        }
        let sent_chars = req.body.to_string().len();
        let resp = call.send_json(req.body.clone());
        let v: Value = match resp {
            Ok(r) => r.into_json().map_err(|e| AppError::Internal(e.to_string()))?,
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                let _ = st.store.log_event("ai.request", &format!("{} returned HTTP {code}", req.provider), &json!({ "url": req.url, "chars": sent_chars }), false);
                return Err(AppError::Internal(format!("The provider answered HTTP {code}: {}", body.chars().take(300).collect::<String>())));
            }
            Err(e) => return Err(AppError::Unsupported(format!("Could not reach {}: {e}", req.url))),
        };
        let _ = st.store.log_event("ai.request", &format!("Asked {}", req.provider), &json!({ "url": req.url, "chars": sent_chars }), true);
        let text = mp_ai::response_text(&req.provider, &v).ok_or_else(|| AppError::Internal("Unexpected reply format".into()))?;
        let (answer, ids) = mp_ai::split_suggestions(&text);
        let suggestions: Vec<Value> = ids.iter().filter_map(|id| mp_ai::SUGGESTIONS.iter().find(|s| s.0 == *id)).map(|s| json!({ "id": s.0, "label": s.1, "target": s.2 })).collect();
        Ok(json!({ "answer": answer, "suggestions": suggestions }))
    })
    .await
    .map_err(internal)?
}
