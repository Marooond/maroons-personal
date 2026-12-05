//! Background activity sampler: once a minute (also while the window is hidden)
//! it records per-app memory/CPU for the Memory page's 1 h / 24 h trends and
//! feeds Leak watch. It only observes; nothing is ever done to a flagged process.

use crate::state::AppState;
use mp_collectors::activity::{LeakFlag, LeakInput, LeakWatch};
use mp_collectors::process::ProcessCollector;
use parking_lot::RwLock;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

pub const INTERVAL: Duration = Duration::from_secs(60);
const TOP_APPS: usize = 20;

#[derive(Default)]
pub struct ActivityState {
    pub leaks: RwLock<Vec<LeakFlag>>,
    pub since: RwLock<Option<u64>>,
    pub tracked: RwLock<usize>,
    pub last_sample: RwLock<Option<u64>>,
}

pub fn spawn(state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("activity".into())
        .spawn(move || {
            let mut pc = ProcessCollector::new();
            let mut watch = LeakWatch::default();
            let mut logged: HashSet<String> = HashSet::new();
            let _ = pc.collect(); // primes CPU deltas for the first minute
            loop {
                std::thread::sleep(INTERVAL);
                let rows = match pc.collect() {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!("activity sample failed: {e:#}");
                        continue;
                    }
                };
                let now = mp_core::now_ms();
                let inputs: Vec<LeakInput> = rows
                    .iter()
                    .map(|r| LeakInput {
                        key: &r.key,
                        pid: r.pid,
                        create_time: r.create_time_raw,
                        name: &r.name,
                        exe: r.exe.as_deref(),
                        private_bytes: r.private_bytes,
                    })
                    .collect();
                watch.observe(now as u64, &inputs);
                let flags = watch.flagged();
                for f in &flags {
                    if logged.insert(f.key.clone()) {
                        let _ = state.store.log_event(
                            "leakwatch.flag",
                            &format!("Possible memory leak: {} (PID {})", f.name, f.pid),
                            &serde_json::to_value(&f.growth).unwrap_or_default(),
                            true,
                        );
                    }
                }
                logged.retain(|k| flags.iter().any(|f| &f.key == k) || rows.iter().any(|r| &r.key == k));

                let mut groups = pc.groups(&rows);
                groups.sort_by(|a, b| b.private_ws.cmp(&a.private_ws));
                let top: Vec<(String, String, u64, Option<f64>)> =
                    groups.iter().take(TOP_APPS).map(|g| (g.id.clone(), g.name.clone(), g.private_ws, g.cpu)).collect();
                if let Err(e) = state.store.insert_app_usage((now / 60_000) * 60_000, &top) {
                    tracing::error!("app usage write failed: {e:#}");
                }

                let a = &state.activity;
                *a.leaks.write() = flags;
                *a.since.write() = watch.since();
                *a.tracked.write() = watch.tracked();
                *a.last_sample.write() = Some(now as u64);
            }
        })
        .expect("spawn activity thread");
}
