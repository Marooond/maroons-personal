//! Game session tracking: watches for processes running from a detected game's
//! folder, records play time and system stats per session, and switches the
//! game's chosen profile on start (reverting on exit). Never injects into,
//! hooks, or reads the memory of game processes.

use crate::state::AppState;
use mp_collectors::games::Game;
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct GameState {
    pub games: RwLock<Vec<Game>>,
    pub active: RwLock<HashMap<String, Session>>,
    pub detected_at: RwLock<i64>,
    pub stores: RwLock<Vec<mp_collectors::games::StoreStatus>>,
}

#[derive(Clone, Default)]
pub struct Session {
    pub game_id: String,
    pub name: String,
    pub started: i64,
    pub pids: HashSet<u32>,
    pub samples: u32,
    pub cpu_sum: f64,
    pub cpu_peak: f64,
    pub gpu_sum: f64,
    pub gpu_peak: f64,
    pub gpu_samples: u32,
    pub gpu_temp_peak: Option<f64>,
    pub ram_sum: f64,
    pub game_mem_peak: u64,
    pub profile_applied: bool,
}

pub fn manual_games(state: &AppState) -> Vec<Game> {
    state.store.get_json::<Vec<Game>>("games.manual").ok().flatten().unwrap_or_default()
}

pub fn refresh(state: &AppState) {
    let (mut g, stores) = mp_collectors::games::detect();
    g.extend(manual_games(state));
    *state.games.stores.write() = stores;
    *state.games.games.write() = g;
    *state.games.detected_at.write() = mp_core::now_ms();
}

fn metric(state: &AppState, section: &str, path: &[&str]) -> Option<f64> {
    let l = state.latest.read();
    let mut v = l.get(section)?;
    for p in path {
        v = v.get(*p)?;
    }
    v.get("value")?.as_f64()
}

pub fn spawn(app: AppHandle, state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("games".into())
        .spawn(move || {
            refresh(&state);
            let mut exe_cache: HashMap<String, Option<String>> = HashMap::new();
            let mut last_refresh = Instant::now();
            loop {
                std::thread::sleep(Duration::from_secs(5));
                if last_refresh.elapsed() > Duration::from_secs(600) {
                    refresh(&state);
                    last_refresh = Instant::now();
                }
                let untracked: HashSet<String> = state.store.get_json::<HashMap<String, Value>>("games.settings").ok().flatten().unwrap_or_default().into_iter().filter(|(_, v)| v.get("track").and_then(|t| t.as_bool()) == Some(false)).map(|(k, _)| k).collect();
                let games: Vec<Game> = state.games.games.read().iter().filter(|g| !untracked.contains(&g.id)).cloned().collect();
                if games.is_empty() {
                    continue;
                }
                let Ok(snap) = mp_collectors::process::snapshot() else { continue };
                // Store games match any process under their install folder; manually
                // added games match their exact program only (their folder may be shared).
                let dirs: Vec<(String, String, String)> = games
                    .iter()
                    .filter(|g| !g.id.starts_with("manual:"))
                    .filter_map(|g| {
                        let d = g.install_dir.as_ref()?.to_ascii_lowercase().trim_end_matches('\\').to_string();
                        (d.len() > 3).then(|| (d, g.id.clone(), g.name.clone()))
                    })
                    .collect();
                let exes: Vec<(String, String, String)> =
                    games.iter().filter(|g| g.id.starts_with("manual:") && g.launch.kind == "exe").map(|g| (g.launch.target.to_ascii_lowercase(), g.id.clone(), g.name.clone())).collect();
                let mut running: HashMap<String, (String, HashSet<u32>, u64)> = HashMap::new();
                let mut live = HashSet::new();
                for p in &snap {
                    let key = mp_collectors::process::key(p.pid, p.create_time);
                    live.insert(key.clone());
                    let exe = exe_cache
                        .entry(key)
                        .or_insert_with(|| {
                            mp_collectors::process::open_limited(p.pid).and_then(|h| {
                                let r = mp_collectors::process::exe_path(h);
                                unsafe { windows_sys::Win32::Foundation::CloseHandle(h) };
                                r.map(|s| s.to_ascii_lowercase())
                            })
                        })
                        .clone();
                    let Some(exe) = exe else { continue };
                    // Launchers (Riot Client, Steam itself) are not the game.
                    if exe.contains("riot client") {
                        continue;
                    }
                    let hit = exes.iter().find(|(e, _, _)| *e == exe).or_else(|| dirs.iter().find(|(d, _, _)| exe.starts_with(&format!("{d}\\"))));
                    if let Some((_, id, name)) = hit {
                        let e = running.entry(id.clone()).or_insert_with(|| (name.clone(), HashSet::new(), 0));
                        e.1.insert(p.pid);
                        e.2 += p.working_set;
                    }
                }
                exe_cache.retain(|k, _| live.contains(k));

                let cpu = metric(&state, "cpu", &["total"]);
                let gpu = metric(&state, "gpu", &["maxUtilization"]);
                let gpu_t = metric(&state, "gpu", &["maxTemperature"]);
                let ram = state.latest.read().get("memory").and_then(|m| Some(m.get("total")?.get("value")?.as_f64()? - m.get("available")?.get("value")?.as_f64()?));

                let mut active = state.games.active.write();
                // New sessions.
                for (id, (name, pids, _)) in &running {
                    if !active.contains_key(id) {
                        tracing::info!("game session started: {name}");
                        let mut s = Session { game_id: id.clone(), name: name.clone(), started: mp_core::now_ms(), pids: pids.clone(), ..Default::default() };
                        if let Some(pid) = game_profile(&state, id) {
                            let ok = crate::commands::performance::apply_profile_by_id(&app, &state, &pid).is_ok();
                            s.profile_applied = ok;
                            let _ = state.store.log_event("games.profile", &format!("Applied profile for {name}"), &json!({ "game": id, "profile": pid, "ok": ok }), ok);
                        }
                        active.insert(id.clone(), s);
                        let _ = app.emit("game-session", json!({ "event": "started", "gameId": id, "name": name }));
                    }
                }
                // Update and end sessions.
                let ended: Vec<String> = active.keys().filter(|k| !running.contains_key(*k)).cloned().collect();
                for (id, s) in active.iter_mut() {
                    if let Some((_, pids, mem)) = running.get(id) {
                        s.pids = pids.clone();
                        s.samples += 1;
                        if let Some(c) = cpu {
                            s.cpu_sum += c;
                            s.cpu_peak = s.cpu_peak.max(c);
                        }
                        if let Some(g) = gpu {
                            s.gpu_sum += g;
                            s.gpu_samples += 1;
                            s.gpu_peak = s.gpu_peak.max(g);
                        }
                        if let Some(t) = gpu_t {
                            s.gpu_temp_peak = Some(s.gpu_temp_peak.map_or(t, |p: f64| p.max(t)));
                        }
                        if let Some(r) = ram {
                            s.ram_sum += r;
                        }
                        s.game_mem_peak = s.game_mem_peak.max(*mem);
                    }
                }
                for id in ended {
                    if let Some(s) = active.remove(&id) {
                        finish(&app, &state, s);
                    }
                }
            }
        })
        .expect("spawn games thread");
}

fn game_profile(state: &AppState, id: &str) -> Option<String> {
    state.store.get_json::<HashMap<String, Value>>("games.settings").ok().flatten()?.get(id)?.get("profileId")?.as_str().map(str::to_string)
}

fn finish(app: &AppHandle, state: &AppState, s: Session) {
    let ended = mp_core::now_ms();
    let n = s.samples.max(1) as f64;
    let stats = json!({
        "name": s.name,
        "durationSecs": (ended - s.started) / 1000,
        "avgCpu": (s.samples > 0).then(|| s.cpu_sum / n),
        "peakCpu": s.cpu_peak,
        "avgGpu": (s.gpu_samples > 0).then(|| s.gpu_sum / s.gpu_samples as f64),
        "peakGpu": s.gpu_peak,
        "peakGpuTemp": s.gpu_temp_peak,
        "avgRamUsed": (s.samples > 0).then(|| s.ram_sum / n),
        "peakGameMemory": s.game_mem_peak,
        "fps": null,
        "fpsNote": "FPS needs Intel PresentMon, which is not set up",
        "samples": s.samples,
    });
    if let Err(e) = state.store.insert_game_session(&s.game_id, s.started, ended, &stats) {
        tracing::error!("saving game session failed: {e:#}");
    }
    tracing::info!("game session ended: {} ({} s)", s.name, (ended - s.started) / 1000);
    if s.profile_applied {
        let ok = crate::commands::performance::revert_profile_silently(app, state).is_ok();
        let _ = state.store.log_event("games.profile", &format!("Reverted profile after {}", s.name), &json!({ "game": s.game_id, "ok": ok }), ok);
    }
    let _ = app.emit("game-session", json!({ "event": "ended", "gameId": s.game_id, "name": s.name, "stats": stats }));
}
