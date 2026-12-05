//! Physical memory, commit and paging activity.
//! Sources: GlobalMemoryStatusEx, GetPerformanceInfo and PDH `\Memory\*`.

use crate::cpu::opt;
use crate::pdh::CounterSet;
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const STANDBY_CORE: &str = r"\Memory\Standby Cache Core Bytes";
const STANDBY_NORMAL: &str = r"\Memory\Standby Cache Normal Priority Bytes";
const STANDBY_RESERVE: &str = r"\Memory\Standby Cache Reserve Bytes";
const MODIFIED: &str = r"\Memory\Modified Page List Bytes";
const FREE_ZERO: &str = r"\Memory\Free & Zero Page List Bytes";
const PAGE_FAULTS: &str = r"\Memory\Page Faults/sec";
const PAGES_INPUT: &str = r"\Memory\Pages Input/sec";
const PAGE_READS: &str = r"\Memory\Page Reads/sec";
const CACHE_BYTES: &str = r"\Memory\Cache Bytes";
const POOL_NP: &str = r"\Memory\Pool Nonpaged Bytes";
const POOL_P: &str = r"\Memory\Pool Paged Bytes";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySection {
    pub total: Reading<u64>,
    pub available: Reading<u64>,
    pub in_use: Reading<u64>,
    pub used_percent: Reading<f64>,
    pub standby: Reading<u64>,
    pub modified: Reading<u64>,
    pub free: Reading<u64>,
    pub commit_total: Reading<u64>,
    pub commit_limit: Reading<u64>,
    pub commit_percent: Reading<f64>,
    pub system_cache: Reading<u64>,
    pub paged_pool: Reading<u64>,
    pub nonpaged_pool: Reading<u64>,
    pub page_faults: Reading<f64>,
    /// Hard faults: pages read from disk per second.
    pub pages_input: Reading<f64>,
    pub page_reads: Reading<f64>,
    /// RAM held by the Memory Compression store (that process's working set).
    pub compressed: Reading<u64>,
    pub pressure: crate::pressure::Pressure,
}

pub struct MemoryCollector {
    set: Option<CounterSet>,
    faults: std::collections::VecDeque<f64>,
    compressed: Option<u64>,
    compressed_hist: std::collections::VecDeque<(std::time::Instant, u64)>,
    compressed_at: Option<std::time::Instant>,
}

/// Working set of the "Memory Compression" process = RAM holding compressed pages.
fn compression_store() -> Option<u64> {
    crate::process::snapshot().ok()?.into_iter().find(|p| p.name == "Memory Compression").map(|p| p.working_set)
}

impl MemoryCollector {
    pub fn new() -> Self {
        let set = CounterSet::new(&[
            STANDBY_CORE, STANDBY_NORMAL, STANDBY_RESERVE, MODIFIED, FREE_ZERO, PAGE_FAULTS, PAGES_INPUT, PAGE_READS,
            CACHE_BYTES, POOL_NP, POOL_P,
        ])
        .ok();
        Self { set, faults: Default::default(), compressed: None, compressed_hist: Default::default(), compressed_at: None }
    }
}

impl Default for MemoryCollector {
    fn default() -> Self {
        Self::new()
    }
}

pub fn global_status() -> Option<MEMORYSTATUSEX> {
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m)
}

pub fn perf_info() -> Option<PERFORMANCE_INFORMATION> {
    let mut p: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    p.cb = size;
    (unsafe { GetPerformanceInfo(&mut p, size) } != 0).then_some(p)
}

const GMS: &str = "Win32:GlobalMemoryStatusEx";
const GPI: &str = "Win32:GetPerformanceInfo";

impl Collector for MemoryCollector {
    fn id(&self) -> &'static str {
        "memory"
    }
    fn tier(&self) -> Tier {
        Tier::Fast
    }

    fn capabilities(&mut self) -> Vec<SensorCapability> {
        let g = "Memory";
        let mut v = vec![
            SensorCapability::new("memory.used", "Physical memory in use", g, DataStatus::Live, GMS, None),
            SensorCapability::new("memory.commit", "Commit charge / limit", g, DataStatus::Live, GPI, None),
        ];
        let pdh = self.set.as_ref().map(|s| s.available(1)).unwrap_or(false);
        v.push(SensorCapability::new(
            "memory.lists",
            "Standby / modified / free lists",
            g,
            if pdh { DataStatus::Live } else { DataStatus::Unsupported },
            "PDH:\\Memory\\*",
            None,
        ));
        v
    }

    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let m = global_status().ok_or_else(|| anyhow::anyhow!("GlobalMemoryStatusEx failed"))?;
        let p = perf_info();
        if let Some(s) = self.set.as_mut() {
            let _ = s.collect();
        }
        let set = self.set.as_ref();
        let pdh = |slot: usize| set.and_then(|s| s.value(slot));
        let mut metrics = Vec::new();

        let total = m.ullTotalPhys;
        let avail = m.ullAvailPhys;
        let used_pct = if total > 0 { (total - avail) as f64 / total as f64 * 100.0 } else { 0.0 };

        let standby = match (pdh(0), pdh(1), pdh(2)) {
            (Some(a), Some(b), Some(c)) => Some((a + b + c) as u64),
            _ => None,
        };
        let modified = pdh(3).map(|v| v as u64);
        let free = pdh(4).map(|v| v as u64);
        // In use = everything not available (standby + free) and not waiting to be written (modified).
        let in_use = match modified {
            Some(md) => total.saturating_sub(avail).saturating_sub(md),
            None => total.saturating_sub(avail),
        };

        metrics.push(("memory.usedPercent".into(), used_pct));
        metrics.push(("memory.used".into(), (total - avail) as f64));
        metrics.push(("memory.available".into(), avail as f64));

        let bytes = |v: Option<u64>, path: &str| match v {
            Some(v) => Reading::live(v, Some("B"), format!("PDH:{path}")),
            None => Reading::unsupported(format!("PDH:{path}"), "counter not available"),
        };

        let (commit_total, commit_limit, commit_pct, cache) = match p {
            Some(p) => {
                let page = p.PageSize as u64;
                let ct = p.CommitTotal as u64 * page;
                let cl = p.CommitLimit as u64 * page;
                let pct = if cl > 0 { ct as f64 / cl as f64 * 100.0 } else { 0.0 };
                metrics.push(("memory.commitPercent".into(), pct));
                (
                    Reading::live(ct, Some("B"), GPI),
                    Reading::live(cl, Some("B"), GPI),
                    Reading::live(pct, Some("%"), GPI),
                    Reading::live(p.SystemCache as u64 * page, Some("B"), GPI),
                )
            }
            None => (
                Reading::error(GPI, "call failed"),
                Reading::error(GPI, "call failed"),
                Reading::error(GPI, "call failed"),
                Reading::error(GPI, "call failed"),
            ),
        };

        if let Some(v) = pdh(6) {
            metrics.push(("memory.hardFaults".into(), v));
        }

        // Compression store: one process snapshot every 5 s is enough.
        let now = std::time::Instant::now();
        if self.compressed_at.is_none_or(|t| now.duration_since(t).as_secs() >= 5) {
            self.compressed_at = Some(now);
            self.compressed = compression_store();
            if let Some(c) = self.compressed {
                self.compressed_hist.push_back((now, c));
                while self.compressed_hist.front().is_some_and(|(t, _)| now.duration_since(*t).as_secs() > 60) {
                    self.compressed_hist.pop_front();
                }
            }
        }
        if let Some(f) = pdh(6) {
            self.faults.push_back(f);
            if self.faults.len() > 30 {
                self.faults.pop_front();
            }
        }
        let (commit_t, commit_l) = match p {
            Some(p) => (Some(p.CommitTotal as u64 * p.PageSize as u64), Some(p.CommitLimit as u64 * p.PageSize as u64)),
            None => (None, None),
        };
        let pressure = crate::pressure::assess(&crate::pressure::PressureInput {
            total,
            available: avail,
            standby,
            free,
            commit_total: commit_t,
            commit_limit: commit_l,
            hard_faults_avg: (!self.faults.is_empty()).then(|| self.faults.iter().sum::<f64>() / self.faults.len() as f64),
            compressed: self.compressed,
            compressed_delta: match (self.compressed_hist.front(), self.compressed) {
                (Some((_, first)), Some(c)) => Some(c as i64 - *first as i64),
                _ => None,
            },
        });
        let compressed = match self.compressed {
            Some(c) => Reading::live(c, Some("B"), "NtQuerySystemInformation: Memory Compression working set"),
            None => Reading::unavailable("NtQuerySystemInformation", "Memory Compression process not found (compression may be off)"),
        };

        let section = MemorySection {
            total: Reading::live(total, Some("B"), GMS),
            available: Reading::live(avail, Some("B"), GMS),
            in_use: Reading::live(in_use, Some("B"), if modified.is_some() { "GlobalMemoryStatusEx − PDH Modified" } else { GMS }),
            used_percent: Reading::live(used_pct, Some("%"), GMS),
            standby: bytes(standby, r"\Memory\Standby Cache * Bytes"),
            modified: bytes(modified, MODIFIED),
            free: bytes(free, FREE_ZERO),
            commit_total,
            commit_limit,
            commit_percent: commit_pct,
            system_cache: cache,
            paged_pool: bytes(pdh(10).map(|v| v as u64), POOL_P),
            nonpaged_pool: bytes(pdh(9).map(|v| v as u64), POOL_NP),
            page_faults: opt(pdh(5), Some("/s"), PAGE_FAULTS),
            pages_input: opt(pdh(6), Some("/s"), PAGES_INPUT),
            page_reads: opt(pdh(7), Some("/s"), PAGE_READS),
            compressed,
            pressure,
        };
        Ok(Snapshot { data: serde_json::to_value(section)?, metrics })
    }
}
