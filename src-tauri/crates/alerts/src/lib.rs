//! Threshold alerts with hysteresis, minimum duration, de-duplication and snooze.
//! Pure logic: feed it metric values with timestamps; it returns transitions.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertRule {
    pub id: String,
    pub name: String,
    /// Metric key, e.g. `cpu.total`, `gpu.maxTemp`, `disk.volume.C.usedPercent`.
    pub metric: String,
    pub op: Op,
    pub threshold: f64,
    /// Hysteresis: once firing, it resolves only past this value.
    pub clear_at: f64,
    /// Condition must hold this long before firing.
    pub for_secs: u64,
    pub severity: Severity,
    pub enabled: bool,
    #[serde(default)]
    pub snoozed_until: Option<i64>,
    #[serde(default)]
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertEvent {
    pub rule_id: String,
    pub name: String,
    pub fired: bool,
    pub value: f64,
    pub severity: Severity,
    pub at: i64,
    pub message: String,
}

#[derive(Default, Debug, Clone)]
struct State {
    pending_since: Option<i64>,
    active: bool,
}

#[derive(Default)]
pub struct Engine {
    states: HashMap<String, State>,
}

fn breaches(op: Op, v: f64, t: f64) -> bool {
    match op {
        Op::Above => v > t,
        Op::Below => v < t,
    }
}

fn cleared(op: Op, v: f64, clear: f64) -> bool {
    match op {
        Op::Above => v <= clear,
        Op::Below => v >= clear,
    }
}

impl Engine {
    /// Updates every enabled rule whose metric is present in `values`.
    pub fn update(&mut self, rules: &[AlertRule], values: &HashMap<String, f64>, now_ms: i64) -> Vec<AlertEvent> {
        let mut out = Vec::new();
        for r in rules.iter().filter(|r| r.enabled) {
            let Some(&v) = values.get(&r.metric) else { continue };
            let st = self.states.entry(r.id.clone()).or_default();
            if st.active {
                if cleared(r.op, v, r.clear_at) {
                    st.active = false;
                    st.pending_since = None;
                    out.push(AlertEvent { rule_id: r.id.clone(), name: r.name.clone(), fired: false, value: v, severity: r.severity, at: now_ms, message: format!("{} is back to normal ({v:.0}{})", r.name, r.unit) });
                }
                continue;
            }
            if breaches(r.op, v, r.threshold) {
                let since = *st.pending_since.get_or_insert(now_ms);
                if now_ms - since >= r.for_secs as i64 * 1000 {
                    st.active = true;
                    let snoozed = r.snoozed_until.is_some_and(|u| now_ms < u);
                    if !snoozed {
                        let dir = if r.op == Op::Above { "above" } else { "below" };
                        let dur = if r.for_secs > 0 { format!(" for {} s", r.for_secs) } else { String::new() };
                        out.push(AlertEvent {
                            rule_id: r.id.clone(),
                            name: r.name.clone(),
                            fired: true,
                            value: v,
                            severity: r.severity,
                            at: now_ms,
                            message: format!("{}: {v:.0}{} ({dir} {}{}{dur})", r.name, r.unit, r.threshold, r.unit),
                        });
                    }
                }
            } else {
                st.pending_since = None;
            }
        }
        out
    }

    pub fn active(&self) -> Vec<String> {
        self.states.iter().filter(|(_, s)| s.active).map(|(k, _)| k.clone()).collect()
    }

    pub fn reset(&mut self, id: &str) {
        self.states.remove(id);
    }
}

pub fn default_rules() -> Vec<AlertRule> {
    let r = |id: &str, name: &str, metric: &str, op: Op, t: f64, clear: f64, secs: u64, sev: Severity, unit: &str| AlertRule {
        id: id.into(),
        name: name.into(),
        metric: metric.into(),
        op,
        threshold: t,
        clear_at: clear,
        for_secs: secs,
        severity: sev,
        enabled: true,
        snoozed_until: None,
        unit: unit.into(),
    };
    vec![
        r("cpu-high", "CPU usage high", "cpu.total", Op::Above, 95.0, 85.0, 60, Severity::Warning, "%"),
        r("ram-high", "Memory almost full", "memory.usedPercent", Op::Above, 92.0, 85.0, 60, Severity::Warning, "%"),
        r("commit-high", "Commit charge near limit", "memory.commitPercent", Op::Above, 90.0, 85.0, 60, Severity::Critical, "%"),
        r("gpu-hot", "GPU temperature high", "gpu.maxTemp", Op::Above, 85.0, 80.0, 30, Severity::Warning, " °C"),
        r("c-full", "Drive C: almost full", "disk.volume.C.usedPercent", Op::Above, 95.0, 93.0, 0, Severity::Critical, "%"),
        r("battery-low", "Battery low", "power.battery", Op::Below, 15.0, 20.0, 0, Severity::Warning, "%"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> AlertRule {
        default_rules().into_iter().find(|r| r.id == "gpu-hot").unwrap()
    }
    fn vals(v: f64) -> HashMap<String, f64> {
        HashMap::from([("gpu.maxTemp".to_string(), v)])
    }

    #[test]
    fn fires_only_after_minimum_duration() {
        let mut e = Engine::default();
        let r = [rule()];
        assert!(e.update(&r, &vals(90.0), 0).is_empty());
        assert!(e.update(&r, &vals(90.0), 29_000).is_empty());
        let ev = e.update(&r, &vals(91.0), 30_000);
        assert_eq!(ev.len(), 1);
        assert!(ev[0].fired);
    }

    #[test]
    fn a_dip_restarts_the_timer() {
        let mut e = Engine::default();
        let r = [rule()];
        e.update(&r, &vals(90.0), 0);
        e.update(&r, &vals(70.0), 10_000);
        assert!(e.update(&r, &vals(90.0), 31_000).is_empty());
        assert_eq!(e.update(&r, &vals(90.0), 61_000).len(), 1);
    }

    #[test]
    fn deduplicates_and_uses_hysteresis() {
        let mut e = Engine::default();
        let r = [AlertRule { for_secs: 0, ..rule() }];
        assert_eq!(e.update(&r, &vals(90.0), 0).len(), 1);
        assert!(e.update(&r, &vals(95.0), 1_000).is_empty(), "no repeat while active");
        assert!(e.update(&r, &vals(82.0), 2_000).is_empty(), "still above clear_at (80)");
        let ev = e.update(&r, &vals(79.0), 3_000);
        assert_eq!(ev.len(), 1);
        assert!(!ev[0].fired);
        assert_eq!(e.update(&r, &vals(90.0), 4_000).len(), 1, "can fire again after resolving");
    }

    #[test]
    fn snooze_suppresses_notification_but_tracks_state() {
        let mut e = Engine::default();
        let r = [AlertRule { for_secs: 0, snoozed_until: Some(10_000), ..rule() }];
        assert!(e.update(&r, &vals(90.0), 0).is_empty());
        assert_eq!(e.active(), vec!["gpu-hot".to_string()]);
    }

    #[test]
    fn below_rules_work() {
        let mut e = Engine::default();
        let r: Vec<_> = default_rules().into_iter().filter(|r| r.id == "battery-low").collect();
        let v = |x: f64| HashMap::from([("power.battery".to_string(), x)]);
        assert_eq!(e.update(&r, &v(12.0), 0).len(), 1);
        assert!(e.update(&r, &v(18.0), 1).is_empty());
        assert_eq!(e.update(&r, &v(21.0), 2).len(), 1);
    }
}
