//! Runs collectors at per-tier intervals with error isolation and back-off.

use crate::{Collector, SensorCapability, Tier};
use serde::Serialize;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The window is visible.
    Foreground,
    /// Hidden or minimised: slower intervals, UI-only collectors paused.
    Background,
}

#[derive(Clone, Debug)]
pub struct Intervals {
    pub fast: Duration,
    pub medium: Duration,
    pub slow: Duration,
    pub background_fast: Duration,
    pub background_medium: Duration,
    pub background_slow: Duration,
}

impl Default for Intervals {
    fn default() -> Self {
        Self {
            fast: Duration::from_millis(1000),
            medium: Duration::from_millis(2000),
            slow: Duration::from_secs(30),
            background_fast: Duration::from_secs(5),
            background_medium: Duration::from_secs(10),
            background_slow: Duration::from_secs(120),
        }
    }
}

impl Intervals {
    pub fn for_tier(&self, tier: Tier, mode: Mode) -> Duration {
        match (mode, tier) {
            (Mode::Foreground, Tier::Fast) => self.fast,
            (Mode::Foreground, Tier::Medium) => self.medium,
            (Mode::Foreground, Tier::Slow) => self.slow,
            (Mode::Background, Tier::Fast) => self.background_fast,
            (Mode::Background, Tier::Medium) => self.background_medium,
            (Mode::Background, Tier::Slow) => self.background_slow,
        }
    }
}

/// One batch pushed to the UI per tick.
#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub t: i64,
    /// Collector id -> its typed section (only collectors that ran this tick).
    pub sections: BTreeMap<String, serde_json::Value>,
    /// Collector id -> why it failed this tick.
    pub errors: BTreeMap<String, String>,
    /// Flat live metrics, e.g. `cpu.total` -> 12.5.
    pub metrics: Vec<(String, f64)>,
}

struct Entry {
    collector: Box<dyn Collector>,
    next_due: Instant,
    failures: u32,
    enabled: bool,
    /// Pages/rules currently asking for an on-demand collector.
    demand: u32,
}

impl Entry {
    fn active(&self) -> bool {
        self.enabled && (self.collector.default_enabled() || self.demand > 0)
    }
}

const MAX_BACKOFF: Duration = Duration::from_secs(60);

pub struct Scheduler {
    entries: Vec<Entry>,
}

impl Scheduler {
    pub fn new(collectors: Vec<Box<dyn Collector>>) -> Self {
        let now = Instant::now();
        Self {
            entries: collectors
                .into_iter()
                .map(|c| Entry { collector: c, next_due: now, failures: 0, enabled: true, demand: 0 })
                .collect(),
        }
    }

    /// Capability discovery: run once at startup. A collector that panics here
    /// reports one error row instead of taking the app down.
    pub fn discover(&mut self) -> Vec<SensorCapability> {
        let mut out = Vec::new();
        for e in &mut self.entries {
            let id = e.collector.id();
            match catch_unwind(AssertUnwindSafe(|| e.collector.capabilities())) {
                Ok(caps) => out.extend(caps),
                Err(_) => out.push(SensorCapability::new(
                    id,
                    id,
                    "Collectors",
                    mp_core::DataStatus::Error,
                    id,
                    Some("capability discovery panicked; see log"),
                )),
            }
        }
        out
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        for e in &mut self.entries {
            if e.collector.id() == id {
                e.enabled = enabled;
            }
        }
    }

    /// Adds (+1) or removes (-1) a request for an on-demand collector.
    pub fn demand(&mut self, id: &str, delta: i32, now: Instant) {
        for e in &mut self.entries {
            if e.collector.id() == id {
                let was = e.demand;
                e.demand = (e.demand as i64 + delta as i64).max(0) as u32;
                if was == 0 && e.demand > 0 {
                    e.next_due = now;
                }
            }
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.entries.iter().map(|e| e.collector.id()).collect()
    }

    /// Forces every collector to run on the next tick (e.g. when the window
    /// becomes visible again).
    pub fn wake_all(&mut self, now: Instant) {
        for e in &mut self.entries {
            if e.failures == 0 {
                e.next_due = now;
            }
        }
    }

    /// When the next collector is due, so the run loop can sleep until then.
    pub fn next_due(&self) -> Option<Instant> {
        self.entries.iter().filter(|e| e.active()).map(|e| e.next_due).min()
    }

    /// Runs every due collector once. Returns `None` if nothing was due.
    pub fn tick(&mut self, now: Instant, mode: Mode, intervals: &Intervals) -> Option<Frame> {
        let mut frame = Frame { t: mp_core::now_ms(), ..Default::default() };
        let mut ran = false;
        for e in &mut self.entries {
            if !e.active() || now < e.next_due {
                continue;
            }
            let interval = intervals.for_tier(e.collector.tier(), mode);
            if mode == Mode::Background && !e.collector.needed_in_background() {
                e.next_due = now + interval;
                continue;
            }
            ran = true;
            let id = e.collector.id();
            match catch_unwind(AssertUnwindSafe(|| e.collector.sample())) {
                Ok(Ok(snap)) => {
                    e.failures = 0;
                    e.next_due = now + interval;
                    frame.sections.insert(id.to_string(), snap.data);
                    frame.metrics.extend(snap.metrics);
                }
                Ok(Err(err)) => {
                    e.failures += 1;
                    e.next_due = now + backoff(interval, e.failures);
                    tracing::warn!(collector = id, failures = e.failures, "collector error: {err:#}");
                    frame.errors.insert(id.to_string(), format!("{err:#}"));
                }
                Err(_) => {
                    e.failures += 1;
                    e.next_due = now + backoff(interval, e.failures);
                    tracing::error!(collector = id, "collector panicked");
                    frame.errors.insert(id.to_string(), "collector panicked; see log".into());
                }
            }
        }
        ran.then_some(frame)
    }
}

fn backoff(interval: Duration, failures: u32) -> Duration {
    let factor = 1u32 << failures.min(6);
    (interval * factor).min(MAX_BACKOFF.max(interval))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{FailingCollector, MockCollector, PanickingCollector};

    fn iv() -> Intervals {
        Intervals {
            fast: Duration::from_millis(100),
            medium: Duration::from_millis(200),
            slow: Duration::from_millis(1000),
            background_fast: Duration::from_millis(500),
            background_medium: Duration::from_millis(1000),
            background_slow: Duration::from_millis(5000),
        }
    }

    #[test]
    fn runs_due_collectors_and_respects_intervals() {
        let mut s = Scheduler::new(vec![
            Box::new(MockCollector::new("a", Tier::Fast, vec![1.0, 2.0, 3.0])),
            Box::new(MockCollector::new("b", Tier::Medium, vec![10.0, 20.0])),
        ]);
        let t0 = Instant::now();
        let f = s.tick(t0, Mode::Foreground, &iv()).unwrap();
        assert_eq!(f.sections.len(), 2);
        assert_eq!(f.metrics, vec![("a.v".to_string(), 1.0), ("b.v".to_string(), 10.0)]);
        // 50 ms later nothing is due.
        assert!(s.tick(t0 + Duration::from_millis(50), Mode::Foreground, &iv()).is_none());
        // 100 ms later only the fast one.
        let f = s.tick(t0 + Duration::from_millis(100), Mode::Foreground, &iv()).unwrap();
        assert_eq!(f.sections.keys().collect::<Vec<_>>(), vec!["a"]);
    }

    #[test]
    fn a_failing_collector_does_not_stop_the_others_and_backs_off() {
        let mut s = Scheduler::new(vec![
            Box::new(FailingCollector("bad")),
            Box::new(MockCollector::new("good", Tier::Fast, vec![5.0; 10])),
        ]);
        let t0 = Instant::now();
        let f = s.tick(t0, Mode::Foreground, &iv()).unwrap();
        assert!(f.errors.contains_key("bad"));
        assert!(f.sections.contains_key("good"));
        // After one failure the bad collector waits 2x its interval.
        let f = s.tick(t0 + Duration::from_millis(100), Mode::Foreground, &iv()).unwrap();
        assert!(!f.errors.contains_key("bad"));
        assert!(f.sections.contains_key("good"));
        let f = s.tick(t0 + Duration::from_millis(200), Mode::Foreground, &iv()).unwrap();
        assert!(f.errors.contains_key("bad"));
    }

    #[test]
    fn a_panicking_collector_is_isolated() {
        let mut s = Scheduler::new(vec![
            Box::new(PanickingCollector("boom")),
            Box::new(MockCollector::new("ok", Tier::Fast, vec![1.0])),
        ]);
        let f = s.tick(Instant::now(), Mode::Foreground, &iv()).unwrap();
        assert_eq!(f.errors.get("boom").map(String::as_str), Some("collector panicked; see log"));
        assert!(f.sections.contains_key("ok"));
        let caps = s.discover();
        assert!(caps.iter().any(|c| c.id == "boom" && c.status == mp_core::DataStatus::Error));
    }

    #[test]
    fn background_mode_slows_down_and_pauses_ui_only_collectors() {
        let mut ui_only = MockCollector::new("ui", Tier::Fast, vec![1.0; 10]);
        ui_only.background = false;
        let mut s = Scheduler::new(vec![
            Box::new(ui_only),
            Box::new(MockCollector::new("alerts", Tier::Fast, vec![1.0; 10])),
        ]);
        let t0 = Instant::now();
        let f = s.tick(t0, Mode::Background, &iv()).unwrap();
        assert!(!f.sections.contains_key("ui"));
        assert!(f.sections.contains_key("alerts"));
        // Background fast interval is 500 ms, so nothing at 100 ms.
        assert!(s.tick(t0 + Duration::from_millis(100), Mode::Background, &iv()).is_none());
    }

    #[test]
    fn disabled_collectors_do_not_run() {
        let mut s = Scheduler::new(vec![Box::new(MockCollector::new("a", Tier::Fast, vec![1.0]))]);
        s.set_enabled("a", false);
        assert!(s.tick(Instant::now(), Mode::Foreground, &iv()).is_none());
        assert!(s.next_due().is_none());
    }

    #[test]
    fn on_demand_collectors_run_only_while_requested() {
        let mut m = MockCollector::new("procs", Tier::Fast, vec![1.0; 10]);
        m.on_demand = true;
        let mut s = Scheduler::new(vec![Box::new(m)]);
        let t0 = Instant::now();
        assert!(s.tick(t0, Mode::Foreground, &iv()).is_none());
        s.demand("procs", 1, t0);
        s.demand("procs", 1, t0);
        assert!(s.tick(t0, Mode::Foreground, &iv()).is_some());
        s.demand("procs", -1, t0);
        assert!(s.tick(t0 + Duration::from_millis(100), Mode::Foreground, &iv()).is_some());
        s.demand("procs", -1, t0);
        assert!(s.tick(t0 + Duration::from_millis(200), Mode::Foreground, &iv()).is_none());
        s.demand("procs", -5, t0); // never negative
        assert!(s.next_due().is_none());
    }

    #[test]
    fn backoff_is_capped() {
        assert_eq!(backoff(Duration::from_secs(1), 1), Duration::from_secs(2));
        assert_eq!(backoff(Duration::from_secs(1), 30), Duration::from_secs(60));
        assert_eq!(backoff(Duration::from_secs(120), 3), Duration::from_secs(120));
    }
}
