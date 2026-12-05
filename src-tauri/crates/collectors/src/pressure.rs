//! Memory pressure from real signals: available memory (which includes the
//! standby cache Windows hands back instantly), commit charge vs limit, hard
//! page faults and the compression store. The verdict is a short headline plus
//! the evidence behind it, never a score. Standby/cache is treated as good.

use crate::activity::fmt_bytes;
use serde::Serialize;

#[derive(Clone, Debug, Default)]
pub struct PressureInput {
    pub total: u64,
    pub available: u64,
    pub standby: Option<u64>,
    pub free: Option<u64>,
    pub commit_total: Option<u64>,
    pub commit_limit: Option<u64>,
    /// Hard faults (pages read from disk per second), averaged over ~30 s.
    pub hard_faults_avg: Option<f64>,
    /// RAM held by the Memory Compression store.
    pub compressed: Option<u64>,
    /// Change of the compression store over the last minute.
    pub compressed_delta: Option<i64>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Enough,
    Tight,
    Short,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub label: String,
    pub detail: String,
    /// false when this signal points at a shortage.
    pub ok: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pressure {
    pub level: Level,
    pub headline: String,
    pub evidence: Vec<Evidence>,
    /// "Used" the way tools that count cache as used report it: (total − free) / total.
    pub cache_counted_as_used_percent: Option<f64>,
}

/// Paging this heavy, together with little available memory, means apps are waiting on disk.
const HEAVY_FAULTS: f64 = 500.0;

pub fn assess(i: &PressureInput) -> Pressure {
    let total = i.total.max(1);
    let avail_share = i.available as f64 / total as f64;
    let commit_share = match (i.commit_total, i.commit_limit) {
        (Some(t), Some(l)) if l > 0 => Some(t as f64 / l as f64),
        _ => None,
    };
    let faults = i.hard_faults_avg;
    let low_avail = avail_share < 0.08 || i.available < 700 * 1_048_576;
    let heavy_paging = faults.is_some_and(|f| f >= HEAVY_FAULTS);

    let short = (low_avail && (heavy_paging || commit_share.is_some_and(|c| c >= 0.90))) || commit_share.is_some_and(|c| c >= 0.95);
    let tight = !short && (avail_share < 0.15 || commit_share.is_some_and(|c| c >= 0.85) || (avail_share < 0.25 && heavy_paging));
    let level = if short {
        Level::Short
    } else if tight {
        Level::Tight
    } else {
        Level::Enough
    };

    let mut evidence = Vec::new();
    let cache = i.standby.map(|s| format!(", including {} of cache that Windows hands back to apps instantly", fmt_bytes(s))).unwrap_or_default();
    evidence.push(Evidence {
        label: "Available".into(),
        detail: format!("{} of {} ({:.0}%){cache}", fmt_bytes(i.available), fmt_bytes(i.total), avail_share * 100.0),
        ok: avail_share >= 0.15,
    });
    if let (Some(t), Some(l), Some(c)) = (i.commit_total, i.commit_limit, commit_share) {
        evidence.push(Evidence {
            label: "Committed".into(),
            detail: format!(
                "{} of a {} limit ({:.0}%){}",
                fmt_bytes(t),
                fmt_bytes(l),
                c * 100.0,
                if c >= 0.85 { " — near the limit, apps may fail to get memory" } else { "" }
            ),
            ok: c < 0.85,
        });
    }
    if let Some(f) = faults {
        let how = if f >= HEAVY_FAULTS {
            "heavy: apps are waiting on the disk"
        } else if f >= 100.0 {
            "some reading from disk (normal when apps start)"
        } else {
            "low"
        };
        evidence.push(Evidence { label: "Hard page faults".into(), detail: format!("{f:.0} pages/s (30 s average) — {how}"), ok: !(heavy_paging && avail_share < 0.25) });
    }
    if let Some(c) = i.compressed {
        let trend = match i.compressed_delta {
            Some(d) if d > 64 * 1_048_576 => format!(", growing (+{} in the last minute)", fmt_bytes(d as u64)),
            _ => String::new(),
        };
        evidence.push(Evidence {
            label: "Compression store".into(),
            detail: format!("{} of RAM holds compressed pages{trend}", fmt_bytes(c)),
            ok: !(i.compressed_delta.is_some_and(|d| d > 256 * 1_048_576) && avail_share < 0.15),
        });
    }

    let headline = match level {
        Level::Enough => "Your PC has enough memory".to_string(),
        Level::Tight => "Memory is getting tight".to_string(),
        Level::Short => "Your PC is short of memory".to_string(),
    };
    Pressure {
        level,
        headline,
        evidence,
        cache_counted_as_used_percent: i.free.map(|f| (i.total.saturating_sub(f)) as f64 / total as f64 * 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_073_741_824;
    const MB: u64 = 1_048_576;

    #[test]
    fn ninety_five_percent_used_but_mostly_cache_is_fine() {
        // 16 GB PC: only 0.8 GB free, but 9 GB of it is standby cache → 9.8 GB available.
        let p = assess(&PressureInput {
            total: 16 * GB,
            available: 9 * GB + 800 * MB,
            standby: Some(9 * GB),
            free: Some(800 * MB),
            commit_total: Some(8 * GB),
            commit_limit: Some(24 * GB),
            hard_faults_avg: Some(12.0),
            compressed: Some(300 * MB),
            compressed_delta: Some(0),
        });
        assert_eq!(p.level, Level::Enough);
        assert_eq!(p.headline, "Your PC has enough memory");
        assert!(p.cache_counted_as_used_percent.unwrap() > 94.0);
        assert!(p.evidence[0].detail.contains("9.0 GB of cache"));
        assert!(p.evidence.iter().all(|e| e.ok));
    }

    #[test]
    fn low_available_with_heavy_paging_is_short() {
        let p = assess(&PressureInput {
            total: 8 * GB,
            available: 400 * MB,
            standby: Some(100 * MB),
            free: Some(50 * MB),
            commit_total: Some(11 * GB),
            commit_limit: Some(12 * GB),
            hard_faults_avg: Some(2400.0),
            compressed: Some(GB),
            compressed_delta: Some(300 * MB as i64),
        });
        assert_eq!(p.level, Level::Short);
        assert_eq!(p.headline, "Your PC is short of memory");
        assert!(p.evidence.iter().filter(|e| !e.ok).count() >= 3);
    }

    #[test]
    fn near_commit_limit_is_tight_even_with_ram_available() {
        let p = assess(&PressureInput {
            total: 16 * GB,
            available: 4 * GB,
            commit_total: Some(22 * GB),
            commit_limit: Some(25 * GB),
            hard_faults_avg: Some(20.0),
            ..Default::default()
        });
        assert_eq!(p.level, Level::Tight);
        assert!(!p.evidence[1].ok);
        // App start-up reads (moderate faults) with plenty available stay "enough".
        let p = assess(&PressureInput { total: 16 * GB, available: 8 * GB, hard_faults_avg: Some(900.0), ..Default::default() });
        assert_eq!(p.level, Level::Enough);
    }
}
