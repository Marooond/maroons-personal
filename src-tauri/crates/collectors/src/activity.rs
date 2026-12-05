//! "Right Now": groups processes into apps, writes the headline sentence from
//! templates (never AI), tracks what changed in the last 60 s, and watches for
//! steady private-memory growth (possible leaks). Pure logic, tested with
//! synthetic data; the process collector and the background sampler feed it.

use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

// ---- grouping -------------------------------------------------------------------

/// What grouping needs to know about one process.
#[derive(Clone, Debug)]
pub struct ProcLite<'a> {
    pub pid: u32,
    pub ppid: u32,
    /// FILETIME of creation; a parent must not be younger than its child (PID reuse).
    pub create_time: u64,
    pub name: &'a str,
    pub exe: Option<&'a str>,
    pub is_windows: bool,
    pub has_window: bool,
}

/// Helper processes that belong to whichever app started them.
const HELPERS: &[&str] = &["msedgewebview2.exe", "crashpad_handler.exe", "conhost.exe", "cefsharp.browsersubprocess.exe"];

fn dir_of(exe: &str) -> Option<&str> {
    exe.rfind('\\').map(|i| &exe[..i])
}

/// Whether `child` is part of `parent`'s app.
fn joins(child: &ProcLite, parent: &ProcLite) -> bool {
    if parent.pid <= 4 || child.create_time < parent.create_time {
        return false;
    }
    if child.name.eq_ignore_ascii_case(parent.name) {
        return true; // chrome.exe under chrome.exe
    }
    let cn = child.name.to_ascii_lowercase();
    if !parent.is_windows && HELPERS.contains(&cn.as_str()) {
        return true; // an app's embedded browser or console host
    }
    // A windowless helper installed inside the parent's folder (steamwebhelper under Steam).
    // Never for Windows parents (everything lives under C:\Windows) or for windowed
    // children (a game started by its launcher is its own app).
    if parent.is_windows || child.has_window {
        return false;
    }
    match (child.exe, parent.exe.and_then(dir_of)) {
        (Some(c), Some(pd)) => {
            let c = c.to_ascii_lowercase();
            let pd = pd.to_ascii_lowercase();
            c.len() > pd.len() && c.starts_with(&pd) && c.as_bytes()[pd.len()] == b'\\' && !c.contains("\\steamapps\\")
        }
        _ => false,
    }
}

/// For each process, the index of the top process of its app.
pub fn group_roots(procs: &[ProcLite]) -> Vec<usize> {
    let by_pid: HashMap<u32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let parent = |i: usize| -> Option<usize> {
        let p = &procs[i];
        if p.ppid == p.pid {
            return None;
        }
        by_pid.get(&p.ppid).copied().filter(|&j| joins(p, &procs[j]))
    };
    (0..procs.len())
        .map(|i| {
            let mut cur = i;
            for _ in 0..64 {
                match parent(cur) {
                    Some(j) if j != i => cur = j,
                    _ => break,
                }
            }
            cur
        })
        .collect()
}

/// One process with the measurements the groups add up.
#[derive(Clone, Debug)]
pub struct ProcStats<'a> {
    pub lite: ProcLite<'a>,
    pub key: &'a str,
    pub cpu: Option<f64>,
    /// Private working set: Task Manager's "Memory" column.
    pub private_ws: u64,
    pub private_bytes: u64,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub gpu: Option<f64>,
    pub protected_reason: Option<&'a str>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootRef {
    pub pid: u32,
    pub create_time: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppGroup {
    /// Stable across samples: the top process's exe path (lower case), or `win:<name>` for Windows processes.
    pub id: String,
    pub name: String,
    pub exe: Option<String>,
    pub process_count: u32,
    pub cpu: Option<f64>,
    pub private_ws: u64,
    pub private_bytes: u64,
    pub io_read_bps: Option<f64>,
    pub io_write_bps: Option<f64>,
    pub gpu: Option<f64>,
    /// Process keys (pid:createTime) of every member.
    pub members: Vec<String>,
    /// The top process of each tree in this app (End / Close / priority act on these trees).
    pub roots: Vec<RootRef>,
    pub is_windows: bool,
    pub has_window: bool,
    /// Set when any member is protected: the whole app cannot be ended from here.
    pub protected_reason: Option<String>,
}

fn add_opt(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x + y),
        (x, None) => x,
        (None, y) => y,
    }
}

fn stem(name: &str) -> &str {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

/// Display name for an app: the exe's FileDescription when it is sensible, else the exe name.
fn display_name(root: &ProcLite, describe: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let lower = root.name.to_ascii_lowercase();
    if lower == "svchost.exe" {
        return "Service Host".into();
    }
    if let Some(d) = root.exe.and_then(|e| describe(e)) {
        let d = d.trim();
        if !d.is_empty() && d.len() <= 60 {
            return d.to_string();
        }
    }
    stem(root.name).to_string()
}

/// Groups processes into apps: tree-based (see [`joins`]), then trees with the same
/// top executable merge (two Notepad windows are one app; all Service Hosts are one).
pub fn build_groups(procs: &[ProcStats], describe: &mut dyn FnMut(&str) -> Option<String>) -> Vec<AppGroup> {
    let lites: Vec<ProcLite> = procs.iter().map(|p| p.lite.clone()).collect();
    let roots = group_roots(&lites);
    let mut groups: Vec<AppGroup> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut root_ids: HashMap<usize, String> = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        if p.lite.pid == 0 {
            continue; // System Idle Process is not activity
        }
        let r = roots[i];
        let root = &procs[r].lite;
        let id = root_ids
            .entry(r)
            .or_insert_with(|| match (root.is_windows, root.exe) {
                (true, _) | (false, None) => format!("win:{}", root.name.to_ascii_lowercase()),
                (false, Some(e)) => e.to_ascii_lowercase(),
            })
            .clone();
        let gi = match index.get(&id) {
            Some(&g) => g,
            None => {
                groups.push(AppGroup {
                    id: id.clone(),
                    name: display_name(root, describe),
                    exe: root.exe.map(str::to_string),
                    process_count: 0,
                    cpu: None,
                    private_ws: 0,
                    private_bytes: 0,
                    io_read_bps: None,
                    io_write_bps: None,
                    gpu: None,
                    members: Vec::new(),
                    roots: Vec::new(),
                    is_windows: root.is_windows,
                    has_window: false,
                    protected_reason: None,
                });
                index.insert(id, groups.len() - 1);
                groups.len() - 1
            }
        };
        let g = &mut groups[gi];
        g.process_count += 1;
        g.cpu = add_opt(g.cpu, p.cpu);
        g.private_ws += p.private_ws;
        g.private_bytes += p.private_bytes;
        g.io_read_bps = add_opt(g.io_read_bps, p.read_bps);
        g.io_write_bps = add_opt(g.io_write_bps, p.write_bps);
        g.gpu = add_opt(g.gpu, p.gpu);
        g.has_window |= p.lite.has_window;
        if g.protected_reason.is_none() {
            g.protected_reason = p.protected_reason.map(|r| format!("{} — {r}", p.lite.name));
        }
        g.members.push(p.key.to_string());
        if r == i {
            g.roots.push(RootRef { pid: p.lite.pid, create_time: p.lite.create_time.to_string(), name: p.lite.name.to_string() });
        }
    }
    for g in &mut groups {
        g.cpu = g.cpu.map(|c| c.min(100.0));
        g.gpu = g.gpu.map(|c| c.min(100.0));
    }
    groups.sort_by(|a, b| b.cpu.unwrap_or(0.0).total_cmp(&a.cpu.unwrap_or(0.0)).then(b.private_ws.cmp(&a.private_ws)));
    groups
}

// ---- headline -------------------------------------------------------------------

pub fn fmt_bytes(b: u64) -> String {
    let gb = b as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", b as f64 / 1_048_576.0)
    }
}

pub fn fmt_pct(p: f64) -> String {
    if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Headline {
    pub text: String,
    /// The app the sentence is about (None when nothing stands out).
    pub app_id: Option<String>,
    /// "cpu" | "memory" | "io" | "gpu" | "idle"
    pub resource: &'static str,
}

/// Not apps: never the subject of a memory headline.
fn memory_exempt(g: &AppGroup) -> bool {
    matches!(g.id.as_str(), "win:memory compression" | "win:registry" | "win:system")
}

/// A sentence about what is using the PC most right now. Each resource is scored
/// against the point where it starts to matter (15 % CPU, 30 % of in-use RAM,
/// 20 MB/s I/O, 20 % GPU); nothing at or above 1 → the "nothing working hard" sentence.
pub fn headline(groups: &[AppGroup], in_use: Option<u64>) -> Headline {
    let mut best: Option<(f64, &'static str, &AppGroup)> = None;
    for g in groups {
        let mut scores: Vec<(f64, &'static str)> = Vec::with_capacity(4);
        if let Some(c) = g.cpu {
            scores.push((c / 15.0, "cpu"));
        }
        if let (Some(total), false) = (in_use, memory_exempt(g)) {
            if total > 0 {
                scores.push((g.private_ws as f64 / total as f64 / 0.30, "memory"));
            }
        }
        if g.io_read_bps.is_some() || g.io_write_bps.is_some() {
            let io = g.io_read_bps.unwrap_or(0.0) + g.io_write_bps.unwrap_or(0.0);
            scores.push((io / (20.0 * 1_048_576.0), "io"));
        }
        if let Some(u) = g.gpu {
            scores.push((u / 20.0, "gpu"));
        }
        for (s, res) in scores {
            if best.is_none_or(|(b, _, _)| s > b) {
                best = Some((s, res, g));
            }
        }
    }
    let cpu_clause = |g: &AppGroup| g.cpu.map(|c| format!(" and {} CPU", fmt_pct(c))).unwrap_or_default();
    match best {
        Some((score, res, g)) if score >= 1.0 => {
            let text = match res {
                "cpu" => format!("{} is using {} CPU and {} RAM.", g.name, fmt_pct(g.cpu.unwrap_or(0.0)), fmt_bytes(g.private_ws)),
                "memory" => {
                    let share = g.private_ws as f64 / in_use.unwrap_or(1).max(1) as f64 * 100.0;
                    format!("{} is using {} RAM ({:.0}% of in-use memory){}.", g.name, fmt_bytes(g.private_ws), share, cpu_clause(g))
                }
                "io" => {
                    let (r, w) = (g.io_read_bps.unwrap_or(0.0), g.io_write_bps.unwrap_or(0.0));
                    let verb = if r > 3.0 * w {
                        "reading"
                    } else if w > 3.0 * r {
                        "writing"
                    } else {
                        "reading and writing"
                    };
                    format!("{} is {verb} {}/s (disk and other I/O){}.", g.name, fmt_bytes((r + w) as u64), cpu_clause(g))
                }
                _ => format!("{} is using {} GPU{}.", g.name, fmt_pct(g.gpu.unwrap_or(0.0)), cpu_clause(g)),
            };
            Headline { text, app_id: Some(g.id.clone()), resource: res }
        }
        _ => {
            let total_cpu: f64 = groups.iter().filter_map(|g| g.cpu).sum();
            let mem = in_use.map(|m| format!(", with {} of RAM in use", fmt_bytes(m))).unwrap_or_default();
            let text = if groups.iter().all(|g| g.cpu.is_none()) {
                format!("Measuring… (CPU figures need two samples){mem}.")
            } else {
                format!("Nothing is working your PC hard right now: {} CPU in use across all apps{mem}.", fmt_pct(total_cpu.min(100.0)))
            };
            Headline { text, app_id: None, resource: "idle" }
        }
    }
}

// ---- what changed in the last 60 s ----------------------------------------------

pub const CHANGE_WINDOW_MS: u64 = 60_000;
/// A gap longer than this (page closed, PC asleep) restarts tracking.
const RESET_GAP_MS: u64 = 15_000;
const SPIKE_MIN_CPU: f64 = 20.0;
const SPIKE_MEM_BYTES: u64 = 500 * 1_048_576;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Started,
    Spiked,
    Stopped,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub at_ms: u64,
    pub kind: ChangeKind,
    pub app_id: String,
    pub name: String,
    pub detail: String,
    pub is_windows: bool,
}

struct Hist {
    name: String,
    is_windows: bool,
    first_seen: u64,
    samples: VecDeque<(u64, Option<f64>, u64)>,
    last_cpu_spike: Option<u64>,
    last_mem_spike: Option<u64>,
}

#[derive(Default)]
pub struct Tracker {
    baseline: Option<u64>,
    last: u64,
    hist: HashMap<String, Hist>,
    events: VecDeque<Change>,
}

impl Tracker {
    pub fn update(&mut self, now: u64, groups: &[AppGroup]) {
        let fresh = |g: &AppGroup| Hist {
            name: g.name.clone(),
            is_windows: g.is_windows,
            first_seen: now,
            samples: VecDeque::from([(now, g.cpu, g.private_ws)]),
            last_cpu_spike: None,
            last_mem_spike: None,
        };
        if self.baseline.is_none() || now.saturating_sub(self.last) > RESET_GAP_MS || now < self.last {
            self.baseline = Some(now);
            self.events.clear();
            self.hist = groups.iter().map(|g| (g.id.clone(), fresh(g))).collect();
            self.last = now;
            return;
        }
        self.last = now;
        let mut present = HashSet::with_capacity(groups.len());
        for g in groups {
            present.insert(g.id.as_str());
            let ev = |kind, detail: String| Change { at_ms: now, kind, app_id: g.id.clone(), name: g.name.clone(), detail, is_windows: g.is_windows };
            match self.hist.get_mut(&g.id) {
                None => {
                    let n = g.process_count;
                    self.events.push_back(ev(ChangeKind::Started, if n > 1 { format!("{n} processes") } else { String::new() }));
                    self.hist.insert(g.id.clone(), fresh(g));
                }
                Some(h) => {
                    h.name.clone_from(&g.name);
                    while h.samples.front().is_some_and(|s| now - s.0 > CHANGE_WINDOW_MS) {
                        h.samples.pop_front();
                    }
                    let prev: Vec<f64> = h.samples.iter().filter_map(|s| s.1).collect();
                    if let (Some(c), true) = (g.cpu, prev.len() >= 2) {
                        let avg = prev.iter().sum::<f64>() / prev.len() as f64;
                        let cooled = h.last_cpu_spike.is_none_or(|t| now - t >= 30_000);
                        if c >= SPIKE_MIN_CPU && c >= avg * 2.0 + 10.0 && cooled {
                            h.last_cpu_spike = Some(now);
                            self.events.push_back(ev(ChangeKind::Spiked, format!("CPU {} → {}", fmt_pct(avg), fmt_pct(c))));
                        }
                    }
                    if let Some(&(t0, _, m0)) = h.samples.iter().min_by_key(|s| s.2) {
                        let cooled = h.last_mem_spike.is_none_or(|t| now - t >= CHANGE_WINDOW_MS);
                        if g.private_ws >= m0 + SPIKE_MEM_BYTES && cooled {
                            h.last_mem_spike = Some(now);
                            let secs = (now - t0) / 1000;
                            self.events.push_back(ev(ChangeKind::Spiked, format!("RAM +{} in {secs} s", fmt_bytes(g.private_ws - m0))));
                        }
                    }
                    h.samples.push_back((now, g.cpu, g.private_ws));
                }
            }
        }
        let baseline = self.baseline.unwrap_or(now);
        let gone: Vec<String> = self.hist.keys().filter(|k| !present.contains(k.as_str())).cloned().collect();
        for id in gone {
            if let Some(h) = self.hist.remove(&id) {
                let detail = if h.first_seen > baseline { format!("ran for {} s", (now - h.first_seen) / 1000) } else { String::new() };
                self.events.push_back(Change { at_ms: now, kind: ChangeKind::Stopped, app_id: id, name: h.name, detail, is_windows: h.is_windows });
            }
        }
        while self.events.front().is_some_and(|e| now - e.at_ms > CHANGE_WINDOW_MS) {
            self.events.pop_front();
        }
    }

    /// Newest first.
    pub fn changes(&self) -> Vec<Change> {
        self.events.iter().rev().cloned().collect()
    }

    pub fn watching_since(&self) -> Option<u64> {
        self.baseline
    }
}

// ---- leak watch -----------------------------------------------------------------

/// Minimum observed span before anything is flagged.
pub const LEAK_MIN_SPAN_MS: u64 = 30 * 60_000;
const LEAK_MAX_POINTS: usize = 240; // 4 h at one sample a minute
const LEAK_MIN_GROWTH: u64 = 64 * 1_048_576;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    pub start_bytes: u64,
    pub end_bytes: u64,
    pub span_ms: u64,
    pub bytes_per_hour: f64,
    /// Goodness of the straight-line fit (1 = perfectly steady).
    pub r2: f64,
    /// Share of minute-to-minute steps that did not go down.
    pub rising_share: f64,
}

/// Steady growth: ≥ 30 min observed, grew ≥ 64 MB and ≥ 10 % overall, still growing in
/// the last 30 min, a straight line fits well (R² ≥ 0.85) and ≥ 75 % of steps rose or held.
pub fn assess(points: &[(u64, u64)]) -> Option<Growth> {
    if points.len() < 10 {
        return None;
    }
    let (t0, b0) = points[0];
    let (t1, b1) = *points.last()?;
    let span = t1.checked_sub(t0)?;
    if span < LEAK_MIN_SPAN_MS || b1 <= b0 {
        return None;
    }
    let growth = b1 - b0;
    if growth < LEAK_MIN_GROWTH || growth < b0 / 10 {
        return None;
    }
    let recent = points.iter().find(|p| t1 - p.0 <= LEAK_MIN_SPAN_MS).map(|p| p.1)?;
    if b1 < recent + LEAK_MIN_GROWTH / 4 {
        return None; // plateaued: grew earlier but not in the last 30 minutes
    }
    let n = points.len() as f64;
    let xs: Vec<f64> = points.iter().map(|p| (p.0 - t0) as f64 / 3_600_000.0).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.1 as f64).collect();
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let sxy: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    let syy: f64 = ys.iter().map(|y| (y - my).powi(2)).sum();
    if sxx == 0.0 || syy == 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    let r2 = sxy * sxy / (sxx * syy);
    let rising = points.windows(2).filter(|w| w[1].1 >= w[0].1).count() as f64 / (n - 1.0);
    (slope > 0.0 && r2 >= 0.85 && rising >= 0.75).then_some(Growth {
        start_bytes: b0,
        end_bytes: b1,
        span_ms: span,
        bytes_per_hour: slope,
        r2,
        rising_share: rising,
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakFlag {
    pub key: String,
    pub pid: u32,
    pub create_time: String,
    pub name: String,
    pub exe: Option<String>,
    pub growth: Growth,
    /// [ms, private bytes] once a minute, for the growth chart.
    pub points: Vec<(u64, u64)>,
}

struct Series {
    pid: u32,
    create_time: u64,
    name: String,
    exe: Option<String>,
    points: VecDeque<(u64, u64)>,
}

/// Follows private bytes of every process (one point per sample) and flags steady growth.
/// It only observes; nothing is ever done to a flagged process automatically.
#[derive(Default)]
pub struct LeakWatch {
    series: HashMap<String, Series>,
    since: Option<u64>,
}

/// Not apps, or memory that grows by design.
fn leak_exempt(pid: u32, name: &str) -> bool {
    pid <= 4 || matches!(name, "Memory Compression" | "Registry" | "System")
}

pub struct LeakInput<'a> {
    pub key: &'a str,
    pub pid: u32,
    pub create_time: u64,
    pub name: &'a str,
    pub exe: Option<&'a str>,
    pub private_bytes: u64,
}

impl LeakWatch {
    pub fn observe(&mut self, now: u64, procs: &[LeakInput]) {
        self.since.get_or_insert(now);
        let mut live = HashSet::with_capacity(procs.len());
        for p in procs {
            if leak_exempt(p.pid, p.name) {
                continue;
            }
            live.insert(p.key);
            let s = self.series.entry(p.key.to_string()).or_insert_with(|| Series {
                pid: p.pid,
                create_time: p.create_time,
                name: p.name.to_string(),
                exe: p.exe.map(str::to_string),
                points: VecDeque::new(),
            });
            s.points.push_back((now, p.private_bytes));
            if s.points.len() > LEAK_MAX_POINTS {
                s.points.pop_front();
            }
        }
        self.series.retain(|k, _| live.contains(k.as_str()));
    }

    pub fn flagged(&self) -> Vec<LeakFlag> {
        let mut out: Vec<LeakFlag> = self
            .series
            .iter()
            .filter_map(|(k, s)| {
                let pts: Vec<(u64, u64)> = s.points.iter().copied().collect();
                assess(&pts).map(|growth| LeakFlag {
                    key: k.clone(),
                    pid: s.pid,
                    create_time: s.create_time.to_string(),
                    name: s.name.clone(),
                    exe: s.exe.clone(),
                    growth,
                    points: pts,
                })
            })
            .collect();
        out.sort_by(|a, b| b.growth.bytes_per_hour.total_cmp(&a.growth.bytes_per_hour));
        out
    }

    /// When observation started (flags need 30 minutes of history).
    pub fn since(&self) -> Option<u64> {
        self.since
    }

    pub fn tracked(&self) -> usize {
        self.series.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lite<'a>(pid: u32, ppid: u32, ct: u64, name: &'a str, exe: Option<&'a str>) -> ProcLite<'a> {
        ProcLite { pid, ppid, create_time: ct, name, exe, is_windows: false, has_window: false }
    }

    fn stats<'a>(l: ProcLite<'a>, key: &'a str, cpu: f64, ws_mb: u64) -> ProcStats<'a> {
        ProcStats {
            lite: l,
            key,
            cpu: Some(cpu),
            private_ws: ws_mb * 1_048_576,
            private_bytes: ws_mb * 1_048_576,
            read_bps: Some(0.0),
            write_bps: Some(0.0),
            gpu: None,
            protected_reason: None,
        }
    }

    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
    const STEAM: &str = r"C:\Program Files (x86)\Steam\steam.exe";
    const HELPER: &str = r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe";
    const GAME: &str = r"C:\Program Files (x86)\Steam\steamapps\common\Game\game.exe";

    #[test]
    fn browser_children_roll_up_and_pid_reuse_is_ignored() {
        let mut explorer = lite(100, 4, 1, "explorer.exe", Some(r"C:\Windows\explorer.exe"));
        explorer.is_windows = true;
        let mut browser = lite(200, 100, 10, "chrome.exe", Some(CHROME));
        browser.has_window = true;
        let p = vec![
            explorer,
            browser,
            lite(201, 200, 11, "chrome.exe", Some(CHROME)),
            lite(202, 201, 12, "chrome.exe", Some(CHROME)),
            // Claims parent 200 but was created before it: the real parent died and 200 was reused.
            lite(300, 200, 5, "chrome.exe", Some(CHROME)),
            lite(400, 100, 20, "notepad.exe", Some(r"C:\Windows\System32\notepad.exe")),
        ];
        let r = group_roots(&p);
        assert_eq!(r, vec![0, 1, 1, 1, 4, 5]);
    }

    #[test]
    fn launcher_helpers_join_but_games_stay_separate() {
        let mut steam = lite(10, 1, 1, "steam.exe", Some(STEAM));
        steam.has_window = true;
        let mut game = lite(12, 10, 3, "game.exe", Some(GAME));
        game.has_window = true;
        let windowless_game = lite(13, 10, 4, "server.exe", Some(GAME)); // under steamapps: never joins by folder
        let p = vec![steam, lite(11, 10, 2, "steamwebhelper.exe", Some(HELPER)), game, windowless_game];
        assert_eq!(group_roots(&p), vec![0, 0, 2, 3]);
    }

    #[test]
    fn windows_parents_never_absorb_by_folder_and_same_exe_trees_merge() {
        let mut services = lite(600, 4, 1, "services.exe", Some(r"C:\Windows\System32\services.exe"));
        services.is_windows = true;
        let mut h1 = lite(601, 600, 2, "svchost.exe", Some(r"C:\Windows\System32\svchost.exe"));
        h1.is_windows = true;
        let mut h2 = lite(602, 600, 3, "svchost.exe", None); // path unreadable without admin
        h2.is_windows = true;
        let n1 = lite(700, 1, 4, "notepad.exe", Some(r"C:\Apps\notepad.exe"));
        let n2 = lite(701, 1, 5, "notepad.exe", Some(r"C:\APPS\Notepad.exe"));
        let keys = ["a", "b", "c", "d", "e"];
        let ps: Vec<ProcStats> = [services, h1, h2, n1, n2].into_iter().zip(keys).map(|(l, k)| stats(l, k, 1.0, 10)).collect();
        let g = build_groups(&ps, &mut |_| None);
        let svc = g.iter().find(|g| g.id == "win:svchost.exe").unwrap();
        assert_eq!(svc.process_count, 2);
        assert_eq!(svc.name, "Service Host");
        let np = g.iter().find(|g| g.id == r"c:\apps\notepad.exe").unwrap();
        assert_eq!((np.process_count, np.roots.len()), (2, 2));
        assert_eq!(g.len(), 3);
    }

    #[test]
    fn groups_sum_members_and_use_file_description() {
        let mut b = lite(200, 1, 10, "chrome.exe", Some(CHROME));
        b.has_window = true;
        let ps = vec![
            stats(b, "200:10", 5.0, 300),
            stats(lite(201, 200, 11, "chrome.exe", Some(CHROME)), "201:11", 7.5, 200),
            ProcStats { cpu: None, ..stats(lite(202, 200, 12, "chrome.exe", Some(CHROME)), "202:12", 0.0, 100) },
            ProcStats { protected_reason: None, ..stats(lite(0, 0, 0, "System Idle Process", None), "0:0", 90.0, 0) },
        ];
        let g = build_groups(&ps, &mut |e| (e == CHROME).then(|| "Google Chrome".to_string()));
        assert_eq!(g.len(), 1, "idle process is not activity");
        let c = &g[0];
        assert_eq!(c.name, "Google Chrome");
        assert_eq!(c.process_count, 3);
        assert_eq!(c.cpu, Some(12.5));
        assert_eq!(c.private_ws, 600 * 1_048_576);
        assert!(c.has_window);
        assert_eq!(c.roots, vec![RootRef { pid: 200, create_time: "10".into(), name: "chrome.exe".into() }]);
    }

    fn group(id: &str, name: &str, cpu: Option<f64>, ws: u64) -> AppGroup {
        AppGroup {
            id: id.into(),
            name: name.into(),
            exe: None,
            process_count: 1,
            cpu,
            private_ws: ws,
            private_bytes: ws,
            io_read_bps: Some(0.0),
            io_write_bps: Some(0.0),
            gpu: None,
            members: vec![],
            roots: vec![],
            is_windows: false,
            has_window: true,
            protected_reason: None,
        }
    }

    const GB: u64 = 1_073_741_824;

    #[test]
    fn headline_names_the_memory_hog_with_its_share() {
        let g = vec![group("chrome", "Google Chrome", Some(12.0), 3 * GB + GB / 10), group("x", "Other", Some(1.0), GB / 2)];
        let h = headline(&g, Some(8 * GB + GB / 6));
        assert_eq!(h.text, "Google Chrome is using 3.1 GB RAM (38% of in-use memory) and 12% CPU.");
        assert_eq!((h.app_id.as_deref(), h.resource), (Some("chrome"), "memory"));
    }

    #[test]
    fn headline_prefers_cpu_when_it_dominates_and_reports_idle_honestly() {
        let g = vec![group("game", "Game", Some(64.0), GB), group("chrome", "Google Chrome", Some(2.0), 2 * GB)];
        let h = headline(&g, Some(8 * GB));
        assert_eq!(h.text, "Game is using 64% CPU and 1.0 GB RAM.");
        let quiet = vec![group("a", "A", Some(1.2), GB / 4), group("b", "B", Some(0.5), GB / 4)];
        let h = headline(&quiet, Some(6 * GB));
        assert_eq!(h.text, "Nothing is working your PC hard right now: 1.7% CPU in use across all apps, with 6.0 GB of RAM in use.");
        assert_eq!(h.app_id, None);
        let first = vec![group("a", "A", None, GB / 4)];
        assert!(headline(&first, None).text.starts_with("Measuring"));
    }

    #[test]
    fn headline_describes_io_direction_and_never_blames_memory_compression() {
        let mut copy = group("robocopy", "Robocopy", Some(3.0), 50 << 20);
        copy.io_write_bps = Some(80.0 * 1_048_576.0);
        copy.io_read_bps = Some(1.0 * 1_048_576.0);
        let comp = group("win:memory compression", "Memory Compression", Some(0.0), 3 * GB);
        let h = headline(&[copy, comp], Some(4 * GB));
        assert_eq!(h.text, "Robocopy is writing 81 MB/s (disk and other I/O) and 3.0% CPU.");
    }

    #[test]
    fn tracker_reports_started_spiked_stopped_within_60s() {
        let mut t = Tracker::default();
        let base = vec![group("a", "A", Some(1.0), GB), group("b", "B", Some(2.0), GB)];
        t.update(0, &base);
        assert!(t.changes().is_empty(), "first sample is the baseline");
        t.update(2_000, &base);
        t.update(4_000, &base);
        // C starts, A spikes in CPU, B grows 600 MB.
        let mut next = vec![group("a", "A", Some(45.0), GB), group("b", "B", Some(2.0), GB + 600 * 1_048_576), group("c", "C", Some(1.0), 1)];
        t.update(6_000, &next);
        let kinds: Vec<(ChangeKind, String)> = t.changes().into_iter().map(|c| (c.kind, c.app_id)).collect();
        assert!(kinds.contains(&(ChangeKind::Started, "c".into())));
        assert!(kinds.contains(&(ChangeKind::Spiked, "a".into())));
        assert!(kinds.contains(&(ChangeKind::Spiked, "b".into())));
        // Spikes are not repeated every sample.
        t.update(8_000, &next);
        assert_eq!(t.changes().len(), 3);
        // C stops; it was seen after the baseline, so its run time is known.
        next.pop();
        t.update(16_000, &next);
        let stopped = t.changes().into_iter().find(|c| c.kind == ChangeKind::Stopped).unwrap();
        assert_eq!((stopped.app_id.as_str(), stopped.detail.as_str()), ("c", "ran for 10 s"));
        // Everything older than 60 s ages out.
        t.update(30_000, &next);
        t.update(44_000, &next);
        t.update(58_000, &next);
        t.update(72_000, &next);
        assert_eq!(t.changes().len(), 1, "only the stop at 16 s is still inside the window");
        // A long gap restarts tracking instead of reporting everything as new.
        t.update(200_000, &base);
        assert!(t.changes().is_empty());
        assert_eq!(t.watching_since(), Some(200_000));
    }

    const MB: u64 = 1_048_576;

    #[test]
    fn steady_growth_is_flagged_after_30_minutes_only() {
        let leak: Vec<(u64, u64)> = (0..40).map(|m| (m * 60_000, 200 * MB + m * 5 * MB + (m % 3) * MB)).collect();
        assert!(assess(&leak[..30]).is_none(), "29 minutes is not enough");
        let g = assess(&leak).expect("flagged");
        assert!(g.r2 > 0.95);
        assert!((g.bytes_per_hour / MB as f64 - 300.0).abs() < 10.0, "{}", g.bytes_per_hour / MB as f64);
    }

    #[test]
    fn noise_plateaus_and_sawtooth_are_not_leaks() {
        // Flat with noise.
        let flat: Vec<(u64, u64)> = (0..60).map(|m| (m * 60_000, 500 * MB + (m * 7919 % 13) * MB)).collect();
        assert!(assess(&flat).is_none());
        // Grew in the first 20 minutes, flat for the next 40.
        let plateau: Vec<(u64, u64)> = (0..60).map(|m| (m * 60_000, 200 * MB + m.min(20) * 10 * MB)).collect();
        assert!(assess(&plateau).is_none());
        // Garbage-collected sawtooth: grows then drops back repeatedly.
        let saw: Vec<(u64, u64)> = (0..60).map(|m| (m * 60_000, 300 * MB + (m % 10) * 30 * MB)).collect();
        assert!(assess(&saw).is_none());
        // Small absolute growth in a big process.
        let big: Vec<(u64, u64)> = (0..60).map(|m| (m * 60_000, 4096 * MB + m * MB)).collect();
        assert!(assess(&big).is_none());
    }

    #[test]
    fn leak_watch_tracks_by_key_and_forgets_exited_processes() {
        let mut w = LeakWatch::default();
        for m in 0..40u64 {
            let mut v = vec![LeakInput { key: "9:1", pid: 9, create_time: 1, name: "leaky.exe", exe: None, private_bytes: 100 * MB + m * 4 * MB }];
            v.push(LeakInput { key: "0:0", pid: 0, create_time: 0, name: "System Idle Process", exe: None, private_bytes: m * 100 * MB });
            if m < 20 {
                v.push(LeakInput { key: "5:1", pid: 5, create_time: 1, name: "short.exe", exe: None, private_bytes: m * 50 * MB });
            }
            w.observe(m * 60_000, &v);
        }
        let f = w.flagged();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "leaky.exe");
        assert_eq!(w.tracked(), 1, "exited and exempt processes are not kept");
    }
}
