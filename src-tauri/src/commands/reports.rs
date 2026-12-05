//! Reports: build from stored data, preview in the app, export CSV/PDF to a
//! path Maroon picks, or write on a schedule (automation).

use super::internal;
use crate::state::AppState;
use mp_core::AppError;
use mp_reports::{Block, Report, Series};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

pub const KINDS: &[(&str, &str)] = &[
    ("performance", "Performance"),
    ("hardware", "Hardware summary"),
    ("storage", "Storage"),
    ("network", "Network usage"),
    ("games", "Game sessions"),
    ("automation", "Automation history"),
    ("health", "System health"),
];

fn stats(points: &[(i64, f64)]) -> Option<(f64, f64, f64)> {
    if points.is_empty() {
        return None;
    }
    let min = points.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let max = points.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    Some((points.iter().map(|p| p.1).sum::<f64>() / points.len() as f64, min, max))
}

fn series(state: &AppState, key: &str, from: i64, to: i64, scale: f64) -> Vec<(i64, f64)> {
    let tier = mp_store::series::tier_for_range(to - from);
    state.store.read_points(tier, key, from, to).unwrap_or_default().into_iter().map(|p| (p.ts, p.avg * scale)).collect()
}

fn s(v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "Yes" } else { "No" }.into(),
        other => other.to_string(),
    }
}

fn gb(v: &Value) -> String {
    v.as_f64().map(|b| mp_core::units::fmt_bytes(b as u64)).unwrap_or_else(|| "—".into())
}

pub fn build(state: &AppState, kind: &str, range_ms: i64, redact: bool) -> Result<Report, AppError> {
    let title = KINDS.iter().find(|k| k.0 == kind).map(|k| k.1).ok_or_else(|| AppError::Invalid(format!("unknown report '{kind}'")))?;
    let to = mp_core::now_ms();
    let from = to - range_ms.clamp(3_600_000, 366 * 86_400_000);
    let ranged = matches!(kind, "performance" | "network" | "games" | "automation" | "health");
    let mut blocks = Vec::new();
    match kind {
        "performance" => {
            let pct = [("cpu.total", "CPU"), ("memory.usedPercent", "Memory used"), ("gpu.maxUtil", "GPU (busiest)"), ("disk.active", "Disk active")];
            let mut rows = Vec::new();
            let mut ser = Vec::new();
            for (k, label) in pct {
                let pts = series(state, k, from, to, 1.0);
                if let Some((a, mn, mx)) = stats(&pts) {
                    rows.push((format!("{label} average / min / max"), format!("{a:.1} / {mn:.1} / {mx:.1} %")));
                }
                ser.push(Series { label: label.into(), points: pts });
            }
            let temp = series(state, "gpu.maxTemp", from, to, 1.0);
            if let Some((a, _, mx)) = stats(&temp) {
                rows.push(("GPU temperature average / max".into(), format!("{a:.0} / {mx:.0} °C")));
            }
            let rx = series(state, "network.rx", from, to, 1.0 / 1024.0);
            let tx = series(state, "network.tx", from, to, 1.0 / 1024.0);
            blocks.push(Block::Kv { title: "Summary".into(), rows });
            blocks.push(Block::Chart { title: "Utilisation".into(), unit: "%".into(), series: ser });
            blocks.push(Block::Chart { title: "GPU temperature".into(), unit: "°C".into(), series: vec![Series { label: "Busiest GPU".into(), points: temp }] });
            blocks.push(Block::Chart { title: "Network".into(), unit: " KB/s".into(), series: vec![Series { label: "Download".into(), points: rx }, Series { label: "Upload".into(), points: tx }] });
            blocks.push(Block::Note { text: "Values are averages per interval (5 s for ranges up to 6 h, 1 min up to 14 days, 1 h beyond), recorded only while Maroon's Personal was running. CPU package temperature is not measured.".into() });
        }
        "hardware" => {
            let inv = serde_json::to_value(mp_collectors::inventory::collect())?;
            let v = |sec: &str| inv[sec]["value"].clone();
            let cpu = v("cpu");
            let board = v("board");
            let os = v("os");
            blocks.push(Block::Kv {
                title: "System".into(),
                rows: vec![
                    ("Model".into(), format!("{} {}", s(&board["systemManufacturer"]), s(&board["systemModel"]))),
                    ("BIOS".into(), format!("{} ({})", s(&board["biosVersion"]), s(&board["biosDate"]))),
                    ("Windows".into(), format!("{} {}", s(&os["caption"]), s(&os["version"]))),
                    ("Processor".into(), s(&cpu["name"])),
                    ("Cores / threads".into(), format!("{} / {}", s(&cpu["cores"]), s(&cpu["threads"]))),
                ],
            });
            let rows = |sec: &str, f: &dyn Fn(&Value) -> Vec<String>| v(sec).as_array().map(|a| a.iter().map(f).collect::<Vec<_>>()).unwrap_or_default();
            blocks.push(Block::Table { title: "Graphics".into(), columns: vec!["Adapter".into(), "VRAM".into(), "Driver".into()], rows: rows("gpus", &|g| vec![s(&g["name"]), gb(&g["dedicatedVram"]), s(&g["driverVersion"])]) });
            blocks.push(Block::Table {
                title: "Memory modules".into(),
                columns: vec!["Slot".into(), "Size".into(), "Type".into(), "Speed".into(), "Part".into()],
                rows: rows("memory", &|m| vec![format!("{} {}", s(&m["bank"]), s(&m["slot"])), gb(&m["capacity"]), s(&m["kind"]), format!("{} MT/s", s(&m["configuredSpeedMts"])), s(&m["partNumber"])]),
            });
            blocks.push(Block::Table {
                title: "Storage devices".into(),
                columns: vec!["Model".into(), "Type".into(), "Size".into(), "Health".into()],
                rows: rows("storage", &|d| vec![s(&d["model"]), format!("{} {}", s(&d["media"]), s(&d["bus"])), gb(&d["size"]), s(&d["health"])]),
            });
            blocks.push(Block::Table {
                title: "Displays".into(),
                columns: vec!["Display".into(), "Resolution".into(), "Refresh".into(), "HDR".into()],
                rows: rows("displays", &|d| vec![s(&d["name"]), format!("{} x {}", s(&d["width"]), s(&d["height"])), format!("{} Hz", s(&d["refreshHz"])), s(&d["hdrSupported"])]),
            });
        }
        "storage" => {
            let drives = mp_collectors::drives::drives();
            blocks.push(Block::Table {
                title: "Drives".into(),
                columns: vec!["Drive".into(), "Size".into(), "Free".into(), "Used".into(), "Type".into(), "Health".into()],
                rows: drives
                    .iter()
                    .map(|d| vec![format!("{} {}", d.root, d.label), mp_core::units::fmt_bytes(d.total), mp_core::units::fmt_bytes(d.free), format!("{:.0} %", d.used_percent), d.media.clone().unwrap_or_default(), d.health.value.clone().unwrap_or_else(|| "N/A".into())])
                    .collect(),
            });
            let ev = state.store.events(Some("cleanup."), 50).map_err(internal)?;
            blocks.push(Block::Table {
                title: "Cleanup runs".into(),
                columns: vec!["When".into(), "Result".into()],
                rows: ev.iter().map(|e| vec![mp_reports::local_time(e.ts), e.summary.clone()]).collect(),
            });
        }
        "network" => {
            let bw = super::network::bandwidth(state)?;
            let mut rows = Vec::new();
            for a in bw["adapters"].as_array().into_iter().flatten() {
                for d in a["daily"].as_array().into_iter().flatten() {
                    let t = d[0].as_i64().unwrap_or(0);
                    if t >= from - 86_400_000 {
                        rows.push(vec![s(&a["name"]), mp_reports::local_time(t)[..10].to_string(), gb(&d[1]), gb(&d[2])]);
                    }
                }
            }
            blocks.push(Block::Table { title: "Daily traffic".into(), columns: vec!["Adapter".into(), "Day".into(), "Downloaded".into(), "Uploaded".into()], rows });
            blocks.push(Block::Chart {
                title: "Throughput".into(),
                unit: " KB/s".into(),
                series: vec![Series { label: "Download".into(), points: series(state, "network.rx", from, to, 1.0 / 1024.0) }, Series { label: "Upload".into(), points: series(state, "network.tx", from, to, 1.0 / 1024.0) }],
            });
            blocks.push(Block::Note { text: bw["note"].as_str().unwrap_or("").into() });
        }
        "games" => {
            let sessions = state.store.game_sessions(None, 2000).map_err(internal)?;
            let rows = sessions
                .iter()
                .filter(|x| x["startedAt"].as_i64().unwrap_or(0) >= from)
                .map(|x| {
                    let st = &x["stats"];
                    vec![s(&st["name"]), mp_reports::local_time(x["startedAt"].as_i64().unwrap_or(0)), format!("{} min", st["durationSecs"].as_i64().unwrap_or(0) / 60), format!("{:.0} / {:.0} %", st["avgCpu"].as_f64().unwrap_or(0.0), st["peakCpu"].as_f64().unwrap_or(0.0)), format!("{:.0} / {:.0} %", st["avgGpu"].as_f64().unwrap_or(0.0), st["peakGpu"].as_f64().unwrap_or(0.0)), st["peakGpuTemp"].as_f64().map(|t| format!("{t:.0} °C")).unwrap_or_else(|| "N/A".into())]
                })
                .collect();
            blocks.push(Block::Table { title: "Sessions".into(), columns: vec!["Game".into(), "Started".into(), "Played".into(), "CPU avg/peak".into(), "GPU avg/peak".into(), "GPU temp peak".into()], rows });
            blocks.push(Block::Note { text: "FPS is not recorded (needs Intel PresentMon).".into() });
        }
        "automation" => {
            let names: std::collections::HashMap<String, String> = crate::automation::rules(state).into_iter().map(|r| (r.id, r.name)).collect();
            let runs = state.store.runs(None, 5000).map_err(internal)?;
            let rows = runs
                .iter()
                .filter(|r| r["startedAt"].as_i64().unwrap_or(0) >= from)
                .map(|r| vec![mp_reports::local_time(r["startedAt"].as_i64().unwrap_or(0)), names.get(r["ruleId"].as_str().unwrap_or("")).cloned().unwrap_or_else(|| s(&r["ruleId"])), s(&r["trigger"]), if r["dryRun"] == true { "dry run".into() } else if r["ok"] == true { "ok".into() } else { "failed".into() }, s(&r["result"])])
                .collect();
            blocks.push(Block::Table { title: "Runs".into(), columns: vec!["When".into(), "Rule".into(), "Trigger".into(), "Status".into(), "Result".into()], rows });
        }
        "health" => {
            let latest = state.latest.read().clone();
            let val = |sec: &str, k: &str| latest.get(sec).and_then(|x| x.get(k)).and_then(|x| x.get("value")).cloned().unwrap_or(Value::Null);
            let mut rows = vec![
                ("CPU now".into(), val("cpu", "total").as_f64().map(|v| format!("{v:.0} %")).unwrap_or_else(|| "N/A".into())),
                ("Memory used".into(), val("memory", "usedPercent").as_f64().map(|v| format!("{v:.0} %")).unwrap_or_else(|| "N/A".into())),
                ("Commit charge of limit".into(), val("memory", "commitPercent").as_f64().map(|v| format!("{v:.0} % (warn at 85 %)")).unwrap_or_else(|| "N/A".into())),
                ("GPU temperature".into(), val("gpu", "maxTemperature").as_f64().map(|v| format!("{v:.0} °C")).unwrap_or_else(|| "N/A (GPU idle or not exposed)".into())),
                ("CPU package temperature".into(), "N/A: requires optional sensor driver".into()),
            ];
            if let Some(p) = latest.get("power").filter(|p| p["hasBattery"] == true) {
                rows.push(("Battery wear".into(), p["wearPercent"]["value"].as_f64().map(|w| format!("{w:.1} %")).unwrap_or_else(|| "N/A".into())));
            }
            for d in mp_collectors::disk::volumes() {
                rows.push((format!("{} used", d.root), format!("{:.0} % ({} free) (warn at 90 %)", d.used_percent, mp_core::units::fmt_bytes(d.free))));
            }
            blocks.push(Block::Kv { title: "Checks (evidence, no score)".into(), rows });
            let alerts = state.store.alert_history(500).map_err(internal)?;
            blocks.push(Block::Table {
                title: "Alerts in range".into(),
                columns: vec!["When".into(), "Severity".into(), "Message".into()],
                rows: alerts.iter().filter(|a| a["firedAt"].as_i64().unwrap_or(0) >= from).map(|a| vec![mp_reports::local_time(a["firedAt"].as_i64().unwrap_or(0)), s(&a["severity"]), s(&a["message"])]).collect(),
            });
            let caps = state.capabilities.read().clone();
            let count = |st: mp_core::DataStatus| caps.iter().filter(|c| c.status == st).count().to_string();
            blocks.push(Block::Kv {
                title: "Sensor availability".into(),
                rows: vec![
                    ("Available".into(), count(mp_core::DataStatus::Live)),
                    ("Not supported / not present".into(), (caps.iter().filter(|c| matches!(c.status, mp_core::DataStatus::Unsupported | mp_core::DataStatus::Unavailable)).count()).to_string()),
                    ("Needs administrator".into(), count(mp_core::DataStatus::PermissionRequired)),
                ],
            });
        }
        _ => unreachable!(),
    }
    Ok(Report {
        kind: kind.into(),
        title: title.into(),
        machine: if redact { "[redacted]".into() } else { std::env::var("COMPUTERNAME").unwrap_or_default() },
        generated_at: to,
        range_from: ranged.then_some(from),
        range_to: ranged.then_some(to),
        blocks,
    })
}

#[tauri::command]
pub async fn build_report(state: S<'_>, kind: String, range_ms: i64, redact: bool) -> Result<Report, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || build(&st, &kind, range_ms, redact)).await.map_err(internal)?
}

/// Validates a path chosen in the save dialog.
pub fn check_output(path: &str, ext: &str) -> Result<PathBuf, AppError> {
    let p = PathBuf::from(path);
    if !p.is_absolute() || !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return Err(AppError::Invalid(format!("Choose a .{ext} file name")));
    }
    let parent = p.parent().filter(|d| d.is_dir()).ok_or_else(|| AppError::Invalid("That folder does not exist".into()))?;
    let canon = std::fs::canonicalize(parent)?;
    let n = mp_actions::paths::norm(&canon);
    if mp_actions::paths::protected_roots().iter().any(|r| mp_actions::paths::is_under(&n, r)) {
        return Err(AppError::Refused("Reports cannot be saved inside Windows or Program Files folders".into()));
    }
    Ok(p)
}

#[tauri::command]
pub async fn export_report(state: S<'_>, kind: String, range_ms: i64, redact: bool, format: String, path: String) -> Result<String, AppError> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let r = build(&st, &kind, range_ms, redact)?;
        let p = check_output(&path, if format == "pdf" { "pdf" } else { "csv" })?;
        let bytes = if format == "pdf" { mp_reports::pdf::to_pdf(&r) } else { mp_reports::to_csv(&r).into_bytes() };
        std::fs::write(&p, bytes)?;
        let _ = st.store.log_event("reports.export", &format!("Exported {} ({format})", r.title), &serde_json::json!({ "path": p }), true);
        Ok(p.display().to_string())
    })
    .await
    .map_err(internal)?
}

pub fn reports_dir() -> Option<PathBuf> {
    let docs = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"))?;
    Some(docs.join("Maroon's Personal Reports"))
}

/// Automation action: writes a PDF of the last 7 days to Documents\Maroon's Personal Reports.
pub fn scheduled_report(state: &AppState, kind: &str) -> anyhow::Result<String> {
    let r = build(state, kind, 7 * 86_400_000, false).map_err(|e| anyhow::anyhow!("{e}"))?;
    let dir = reports_dir().ok_or_else(|| anyhow::anyhow!("Documents folder not found"))?;
    std::fs::create_dir_all(&dir)?;
    let name = format!("{}-{}.pdf", kind, mp_reports::local_time(r.generated_at).replace([' ', ':'], "-"));
    let p = dir.join(name);
    std::fs::write(&p, mp_reports::pdf::to_pdf(&r))?;
    Ok(format!("Saved {} report to {}", r.title, p.display()))
}

#[tauri::command]
pub fn open_reports_folder() -> Result<(), AppError> {
    let d = reports_dir().ok_or_else(|| AppError::NotFound("Documents folder not found".into()))?;
    std::fs::create_dir_all(&d)?;
    mp_actions::shell::reveal(Path::new(&d))
}
