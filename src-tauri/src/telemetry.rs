//! The single background scheduler thread: runs collectors, feeds the ring
//! buffer and the 5 s aggregator, writes batched history, runs rollups and
//! retention, and pushes one batched `telemetry` event per tick to the UI.

use crate::state::{AppState, TelemetryCmd};
use mp_collectors::scheduler::{Frame, Mode, Scheduler};
use mp_store::{Aggregator, Tier};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT: &str = "telemetry";

/// Called once per frame with the merged metrics (alerts, game sessions, tray).
pub type FrameHook = Box<dyn FnMut(&AppHandle, &Frame) + Send>;

pub fn spawn(app: AppHandle, state: Arc<AppState>, mut hooks: Vec<FrameHook>) {
    let (tx, rx) = channel();
    *state.telemetry_tx.lock() = Some(tx);
    std::thread::Builder::new()
        .name("telemetry".into())
        .spawn(move || run(app, state, rx, &mut hooks))
        .expect("spawn telemetry thread");
}

fn window_visible(app: &AppHandle) -> bool {
    match app.get_webview_window("main") {
        Some(w) => w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false),
        None => false,
    }
}

fn run(app: AppHandle, state: Arc<AppState>, rx: Receiver<TelemetryCmd>, hooks: &mut [FrameHook]) {
    let mut sched = Scheduler::new(mp_collectors::default_collectors());
    let caps = sched.discover();
    tracing::info!("capability discovery: {} sensors", caps.len());
    *state.capabilities.write() = caps;
    for id in &state.settings().sensors.disabled_collectors {
        sched.set_enabled(id, false);
    }

    let mut agg = Aggregator::default();
    let mut intervals = state.settings().intervals();
    let mut mode = Mode::Foreground;
    let mut last_vis_check = Instant::now() - Duration::from_secs(10);
    let mut last_flush = Instant::now();
    let mut last_rollup = Instant::now();
    let mut last_hourly = Instant::now() - Duration::from_secs(3600);
    let mut last_evict = Instant::now();

    loop {
        // Commands from the UI.
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                TelemetryCmd::SetEnabled(id, on) => sched.set_enabled(&id, on),
                TelemetryCmd::Reconfigure => intervals = state.settings().intervals(),
                TelemetryCmd::Demand(id, d) => sched.demand(&id, d, Instant::now()),
            }
        }

        let now = Instant::now();
        if now.duration_since(last_vis_check) >= Duration::from_secs(1) {
            last_vis_check = now;
            let new_mode = if window_visible(&app) { Mode::Foreground } else { Mode::Background };
            if new_mode != mode {
                tracing::info!("telemetry mode → {new_mode:?}");
                if new_mode == Mode::Foreground {
                    sched.wake_all(now);
                }
                mode = new_mode;
            }
        }

        if let Some(frame) = sched.tick(now, mode, &intervals) {
            {
                let mut ring = state.ring.lock();
                for (k, v) in &frame.metrics {
                    ring.push(frame.t, k, *v);
                    agg.add(frame.t, k, *v);
                }
            }
            {
                let mut latest = state.latest.write();
                for (k, v) in &frame.sections {
                    latest.insert(k.clone(), v.clone());
                }
                let mut errs = state.latest_errors.write();
                for k in frame.sections.keys() {
                    errs.remove(k);
                }
                for (k, v) in &frame.errors {
                    errs.insert(k.clone(), serde_json::Value::String(v.clone()));
                }
            }
            for h in hooks.iter_mut() {
                h(&app, &frame);
            }
            if mode == Mode::Foreground {
                if let Err(e) = app.emit(EVENT, &frame) {
                    tracing::warn!("emit telemetry failed: {e}");
                }
            }
        }

        // Batched history writes.
        if now.duration_since(last_flush) >= Duration::from_secs(5) {
            last_flush = now;
            let pts = agg.drain_complete(mp_core::now_ms());
            if let Err(e) = state.store.write_points(Tier::S5, &pts) {
                tracing::error!("history write failed: {e:#}");
            }
        }
        if now.duration_since(last_rollup) >= Duration::from_secs(60) {
            last_rollup = now;
            let t = mp_core::now_ms();
            if let Err(e) = state.store.rollup(Tier::S5, Tier::M1, t - 2 * 3_600_000, t) {
                tracing::error!("1m rollup failed: {e:#}");
            }
        }
        if now.duration_since(last_hourly) >= Duration::from_secs(3600) {
            last_hourly = now;
            maintenance(&state);
        }
        if now.duration_since(last_evict) >= Duration::from_secs(60) {
            last_evict = now;
            state.ring.lock().evict_stale(mp_core::now_ms());
        }

        let wait = sched
            .next_due()
            .map(|d| d.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::from_millis(500))
            .clamp(Duration::from_millis(20), Duration::from_millis(500));
        std::thread::sleep(wait);
    }
}

/// Hourly: roll 1 min into 1 h, prune by retention, VACUUM when worthwhile.
fn maintenance(state: &AppState) {
    let t = mp_core::now_ms();
    let store = &state.store;
    if let Err(e) = store.rollup(Tier::M1, Tier::H1, t - 3 * 3_600_000, t) {
        tracing::error!("1h rollup failed: {e:#}");
    }
    match store.prune(&state.settings().retention(), t) {
        Ok(n) if n > 0 => tracing::info!("retention pruned {n} rows"),
        Ok(_) => {}
        Err(e) => tracing::error!("prune failed: {e:#}"),
    }
    match store.vacuum_if_worthwhile() {
        Ok(true) => tracing::info!("database vacuumed"),
        Ok(false) => {}
        Err(e) => tracing::error!("vacuum failed: {e:#}"),
    }
}
