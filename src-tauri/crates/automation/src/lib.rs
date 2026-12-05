//! Automation rules: When [trigger] If [conditions] Then [actions].
//! Pure logic (no Windows calls): trigger matching, conditions, cron, rate
//! limits, loop detection, and the file-organiser planner with undo.

pub mod cron;
pub mod organize;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Schedule { cron: String },
    Interval { minutes: u64 },
    AppStart,
    ProcessStarted { name: String },
    ProcessStopped { name: String },
    FolderChanged { path: String },
    Metric { key: String, op: Cmp, value: f64, for_secs: u64 },
    BatteryBelow { percent: f64 },
    NetworkConnected,
    NetworkDisconnected,
    AlertFired { alert_id: Option<String> },
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cmp {
    Above,
    Below,
}

impl Cmp {
    pub fn test(self, v: f64, t: f64) -> bool {
        match self {
            Cmp::Above => v > t,
            Cmp::Below => v < t,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    TimeWindow { start: String, end: String },
    OnAc,
    OnBattery,
    ProcessRunning { name: String },
    Metric { key: String, op: Cmp, value: f64 },
    DaysOfWeek { days: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionSpec {
    Notify { title: String, body: String },
    LaunchUrl { url: String },
    LaunchApp { path: String, #[serde(default)] args: String },
    SwitchProfile { profile_id: String },
    OrganizeFiles(organize::OrganizeSpec),
    EndProcess { name: String },
    Log { message: String },
    GenerateReport { kind: String },
}

impl ActionSpec {
    /// Actions that move, copy or overwrite files need a dry run and a first-run approval.
    pub fn touches_files(&self) -> bool {
        matches!(self, ActionSpec::OrganizeFiles(_))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    pub actions: Vec<ActionSpec>,
    /// At most this many runs per hour.
    #[serde(default = "default_rate")]
    pub max_runs_per_hour: u32,
    /// Hash of the file-touching actions Maroon approved after reviewing a dry run.
    #[serde(default)]
    pub approved_hash: Option<String>,
    #[serde(default)]
    pub paused_reason: Option<String>,
}

fn default_rate() -> u32 {
    12
}

impl Rule {
    pub fn file_actions_hash(&self) -> Option<String> {
        let fa: Vec<&ActionSpec> = self.actions.iter().filter(|a| a.touches_files()).collect();
        if fa.is_empty() {
            return None;
        }
        Some(blake3::hash(serde_json::to_string(&fa).unwrap_or_default().as_bytes()).to_hex()[..16].to_string())
    }

    /// File-touching rules run for real only after Maroon approved exactly these actions.
    pub fn needs_approval(&self) -> bool {
        match self.file_actions_hash() {
            None => false,
            Some(h) => self.approved_hash.as_deref() != Some(h.as_str()),
        }
    }
}

/// Something that happened, fed to the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Tick,
    AppStart,
    ProcessStarted(String),
    ProcessStopped(String),
    FolderChanged(String),
    NetworkConnected,
    NetworkDisconnected,
    AlertFired(String),
    Manual(String),
}

/// What the world looks like right now (for conditions and metric triggers).
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub now_ms: i64,
    /// Local time: (weekday 0=Mon..6=Sun, minutes since midnight).
    pub local_weekday: u8,
    pub local_minutes: u32,
    pub on_ac: Option<bool>,
    pub battery: Option<f64>,
    pub running: Vec<String>,
    pub metrics: HashMap<String, f64>,
}

fn hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn condition_holds(c: &Condition, ctx: &Context) -> bool {
    match c {
        Condition::TimeWindow { start, end } => match (hhmm(start), hhmm(end)) {
            (Some(s), Some(e)) if s <= e => (s..e).contains(&ctx.local_minutes),
            (Some(s), Some(e)) => ctx.local_minutes >= s || ctx.local_minutes < e, // crosses midnight
            _ => false,
        },
        Condition::OnAc => ctx.on_ac == Some(true),
        Condition::OnBattery => ctx.on_ac == Some(false),
        Condition::ProcessRunning { name } => ctx.running.iter().any(|r| r.eq_ignore_ascii_case(name)),
        Condition::Metric { key, op, value } => ctx.metrics.get(key).is_some_and(|v| op.test(*v, *value)),
        Condition::DaysOfWeek { days } => days.contains(&ctx.local_weekday),
    }
}

#[derive(Default)]
struct RuleState {
    last_tick_minute: Option<i64>,
    last_interval_run: Option<i64>,
    metric_since: Option<i64>,
    metric_fired: bool,
    battery_fired: bool,
    runs: VecDeque<i64>,
    recent_triggers: VecDeque<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub rule_id: String,
    pub trigger: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paused {
    pub rule_id: String,
    pub reason: String,
}

#[derive(Default)]
pub struct Engine {
    states: HashMap<String, RuleState>,
    pub kill_switch: bool,
}

pub const LOOP_WINDOW_MS: i64 = 10_000;
pub const LOOP_MAX: usize = 4;

impl Engine {
    /// Returns the rules to run for this event, plus rules auto-paused by loop detection.
    pub fn evaluate(&mut self, rules: &[Rule], ev: &Event, ctx: &Context) -> (Vec<RunRequest>, Vec<Paused>) {
        let mut runs = Vec::new();
        let mut paused = Vec::new();
        if self.kill_switch {
            return (runs, paused);
        }
        for r in rules.iter().filter(|r| r.enabled && r.paused_reason.is_none()) {
            let st = self.states.entry(r.id.clone()).or_default();
            let fired: Option<String> = match (&r.trigger, ev) {
                (Trigger::Schedule { cron }, Event::Tick) => {
                    let minute = ctx.now_ms / 60_000;
                    match cron::Cron::parse(cron) {
                        Ok(c) if st.last_tick_minute != Some(minute) && c.matches_local(ctx) => {
                            st.last_tick_minute = Some(minute);
                            Some(format!("schedule ({cron})"))
                        }
                        _ => None,
                    }
                }
                (Trigger::Interval { minutes }, Event::Tick) if *minutes > 0 => match st.last_interval_run {
                    // The first interval starts at the first tick.
                    None => {
                        st.last_interval_run = Some(ctx.now_ms);
                        None
                    }
                    Some(t) if ctx.now_ms - t >= *minutes as i64 * 60_000 => {
                        st.last_interval_run = Some(ctx.now_ms);
                        Some(format!("every {minutes} min"))
                    }
                    Some(_) => None,
                },
                (Trigger::AppStart, Event::AppStart) => Some("app started".into()),
                (Trigger::ProcessStarted { name }, Event::ProcessStarted(p)) if p.eq_ignore_ascii_case(name) => Some(format!("{p} started")),
                (Trigger::ProcessStopped { name }, Event::ProcessStopped(p)) if p.eq_ignore_ascii_case(name) => Some(format!("{p} stopped")),
                (Trigger::FolderChanged { path }, Event::FolderChanged(p)) if p.eq_ignore_ascii_case(path) => Some(format!("{p} changed")),
                (Trigger::NetworkConnected, Event::NetworkConnected) => Some("network connected".into()),
                (Trigger::NetworkDisconnected, Event::NetworkDisconnected) => Some("network disconnected".into()),
                (Trigger::AlertFired { alert_id }, Event::AlertFired(a)) if alert_id.as_ref().is_none_or(|x| x == a) => Some(format!("alert {a}")),
                (Trigger::Manual, Event::Manual(id)) if *id == r.id => Some("run now".into()),
                (Trigger::Metric { key, op, value, for_secs }, Event::Tick) => match ctx.metrics.get(key) {
                    Some(v) if op.test(*v, *value) => {
                        let since = *st.metric_since.get_or_insert(ctx.now_ms);
                        if !st.metric_fired && ctx.now_ms - since >= *for_secs as i64 * 1000 {
                            st.metric_fired = true;
                            Some(format!("{key} {} {value} for {for_secs} s", if *op == Cmp::Above { "above" } else { "below" }))
                        } else {
                            None
                        }
                    }
                    Some(_) => {
                        st.metric_since = None;
                        st.metric_fired = false;
                        None
                    }
                    None => None,
                },
                (Trigger::BatteryBelow { percent }, Event::Tick) => match (ctx.battery, ctx.on_ac) {
                    (Some(b), Some(false)) if b < *percent => {
                        if st.battery_fired {
                            None
                        } else {
                            st.battery_fired = true;
                            Some(format!("battery below {percent}%"))
                        }
                    }
                    (Some(b), _) if b >= *percent + 2.0 => {
                        st.battery_fired = false;
                        None
                    }
                    _ => None,
                },
                _ => None,
            };
            let Some(trigger) = fired else { continue };
            // Loop detection: the same rule triggered too often in a short window.
            st.recent_triggers.push_back(ctx.now_ms);
            while st.recent_triggers.front().is_some_and(|t| ctx.now_ms - t > LOOP_WINDOW_MS) {
                st.recent_triggers.pop_front();
            }
            if st.recent_triggers.len() > LOOP_MAX {
                paused.push(Paused { rule_id: r.id.clone(), reason: format!("Paused: triggered {} times in {} s (possible loop)", st.recent_triggers.len(), LOOP_WINDOW_MS / 1000) });
                continue;
            }
            if !r.conditions.iter().all(|c| condition_holds(c, ctx)) {
                continue;
            }
            // Rate limit: at most N runs per rolling hour.
            while st.runs.front().is_some_and(|t| ctx.now_ms - t > 3_600_000) {
                st.runs.pop_front();
            }
            if st.runs.len() as u32 >= r.max_runs_per_hour.max(1) {
                continue;
            }
            st.runs.push_back(ctx.now_ms);
            runs.push(RunRequest { rule_id: r.id.clone(), trigger });
        }
        (runs, paused)
    }

    pub fn forget(&mut self, rule_id: &str) {
        self.states.remove(rule_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(trigger: Trigger) -> Rule {
        Rule {
            id: "r1".into(),
            name: "test".into(),
            enabled: true,
            trigger,
            conditions: vec![],
            actions: vec![ActionSpec::Log { message: "hi".into() }],
            max_runs_per_hour: 3,
            approved_hash: None,
            paused_reason: None,
        }
    }

    fn ctx(now: i64) -> Context {
        Context { now_ms: now, local_weekday: 0, local_minutes: 600, ..Default::default() }
    }

    #[test]
    fn process_trigger_and_conditions() {
        let mut r = rule(Trigger::ProcessStarted { name: "steam.exe".into() });
        r.conditions = vec![Condition::OnAc];
        let mut e = Engine::default();
        let mut c = ctx(0);
        c.on_ac = Some(false);
        assert!(e.evaluate(&[r.clone()], &Event::ProcessStarted("Steam.exe".into()), &c).0.is_empty());
        c.on_ac = Some(true);
        assert_eq!(e.evaluate(&[r], &Event::ProcessStarted("Steam.exe".into()), &c).0.len(), 1);
    }

    #[test]
    fn rate_limit_per_hour() {
        let r = rule(Trigger::FolderChanged { path: "C:\\x".into() });
        let mut e = Engine::default();
        let mut n = 0;
        for i in 0..6 {
            n += e.evaluate(&[r.clone()], &Event::FolderChanged("C:\\x".into()), &ctx(i * 60_000)).0.len();
        }
        assert_eq!(n, 3);
        assert_eq!(e.evaluate(&[r], &Event::FolderChanged("C:\\x".into()), &ctx(3_700_000)).0.len(), 1);
    }

    #[test]
    fn loop_detection_pauses_the_rule() {
        let mut r = rule(Trigger::FolderChanged { path: "C:\\x".into() });
        r.max_runs_per_hour = 100;
        let mut e = Engine::default();
        let mut paused = vec![];
        for i in 0..6 {
            paused.extend(e.evaluate(&[r.clone()], &Event::FolderChanged("C:\\x".into()), &ctx(i * 1000)).1);
        }
        assert_eq!(paused.len(), 2);
        assert!(paused[0].reason.contains("possible loop"));
    }

    #[test]
    fn kill_switch_stops_everything() {
        let mut e = Engine { kill_switch: true, ..Default::default() };
        assert!(e.evaluate(&[rule(Trigger::AppStart)], &Event::AppStart, &ctx(0)).0.is_empty());
    }

    #[test]
    fn metric_trigger_needs_duration_and_rearms() {
        let r = rule(Trigger::Metric { key: "cpu.total".into(), op: Cmp::Above, value: 90.0, for_secs: 30 });
        let mut e = Engine::default();
        let at = |t: i64, v: f64| {
            let mut c = ctx(t);
            c.metrics.insert("cpu.total".into(), v);
            c
        };
        assert!(e.evaluate(&[r.clone()], &Event::Tick, &at(0, 95.0)).0.is_empty());
        assert_eq!(e.evaluate(&[r.clone()], &Event::Tick, &at(30_000, 95.0)).0.len(), 1);
        assert!(e.evaluate(&[r.clone()], &Event::Tick, &at(40_000, 95.0)).0.is_empty(), "fires once per breach");
        e.evaluate(&[r.clone()], &Event::Tick, &at(50_000, 10.0));
        e.evaluate(&[r.clone()], &Event::Tick, &at(60_000, 95.0));
        assert_eq!(e.evaluate(&[r], &Event::Tick, &at(90_000, 95.0)).0.len(), 1);
    }

    #[test]
    fn time_window_across_midnight_and_days() {
        let c = |m: u32, d: u8| Context { local_minutes: m, local_weekday: d, ..Default::default() };
        let w = Condition::TimeWindow { start: "22:00".into(), end: "07:00".into() };
        assert!(condition_holds(&w, &c(23 * 60, 0)));
        assert!(condition_holds(&w, &c(60, 0)));
        assert!(!condition_holds(&w, &c(12 * 60, 0)));
        assert!(condition_holds(&Condition::DaysOfWeek { days: vec![5, 6] }, &c(0, 6)));
    }

    #[test]
    fn file_rules_need_approval_of_exact_actions() {
        let mut r = rule(Trigger::Manual);
        r.actions = vec![ActionSpec::OrganizeFiles(organize::OrganizeSpec::downloads_by_type("C:\\Users\\m\\Downloads"))];
        assert!(r.needs_approval());
        r.approved_hash = r.file_actions_hash();
        assert!(!r.needs_approval());
        if let ActionSpec::OrganizeFiles(s) = &mut r.actions[0] {
            s.min_age_hours = 1;
        }
        assert!(r.needs_approval(), "changing the action needs a new approval");
    }
}
