//! Tiered time series: 5 s samples (24 h), 1 min rollups (30 d), 1 h rollups (1 y).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    S5,
    M1,
    H1,
}

impl Tier {
    pub fn table(self) -> &'static str {
        match self {
            Tier::S5 => "samples_5s",
            Tier::M1 => "samples_1m",
            Tier::H1 => "samples_1h",
        }
    }
    pub fn bucket_ms(self) -> i64 {
        match self {
            Tier::S5 => 5_000,
            Tier::M1 => 60_000,
            Tier::H1 => 3_600_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub key: String,
    pub ts: i64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub n: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retention {
    pub s5_ms: i64,
    pub m1_ms: i64,
    pub h1_ms: i64,
    pub events_ms: i64,
}

impl Default for Retention {
    fn default() -> Self {
        let day = 86_400_000;
        Self { s5_ms: day, m1_ms: 30 * day, h1_ms: 365 * day, events_ms: 365 * day }
    }
}

/// Accumulates raw samples into 5 s buckets in memory; `drain_complete`
/// returns finished buckets for one batched write (no write per sample).
#[derive(Default)]
pub struct Aggregator {
    buckets: HashMap<(String, i64), Acc>,
}

#[derive(Clone, Copy)]
struct Acc {
    sum: f64,
    min: f64,
    max: f64,
    n: i64,
}

impl Aggregator {
    pub fn add(&mut self, ts: i64, key: &str, v: f64) {
        if !v.is_finite() {
            return;
        }
        let b = (ts / 5_000) * 5_000;
        let e = self.buckets.entry((key.to_string(), b)).or_insert(Acc { sum: 0.0, min: f64::MAX, max: f64::MIN, n: 0 });
        e.sum += v;
        e.min = e.min.min(v);
        e.max = e.max.max(v);
        e.n += 1;
    }

    /// Buckets whose window ended before `now`.
    pub fn drain_complete(&mut self, now: i64) -> Vec<Point> {
        let current = (now / 5_000) * 5_000;
        let done: Vec<(String, i64)> = self.buckets.keys().filter(|(_, b)| *b < current).cloned().collect();
        let mut out = Vec::with_capacity(done.len());
        for k in done {
            if let Some(a) = self.buckets.remove(&k) {
                out.push(Point { key: k.0, ts: k.1, avg: a.sum / a.n as f64, min: a.min, max: a.max, n: a.n });
            }
        }
        out.sort_by(|a, b| a.ts.cmp(&b.ts).then(a.key.cmp(&b.key)));
        out
    }

    pub fn pending(&self) -> usize {
        self.buckets.len()
    }
}

/// Picks the tier that covers a requested range at a useful resolution.
pub fn tier_for_range(range_ms: i64) -> Tier {
    if range_ms <= 6 * 3_600_000 {
        Tier::S5
    } else if range_ms <= 14 * 86_400_000 {
        Tier::M1
    } else {
        Tier::H1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregates_into_5s_buckets_and_drains_only_complete() {
        let mut a = Aggregator::default();
        a.add(1_000, "cpu", 10.0);
        a.add(2_000, "cpu", 30.0);
        a.add(6_000, "cpu", 50.0);
        a.add(6_500, "cpu", f64::NAN); // ignored
        let done = a.drain_complete(7_000);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].ts, 0);
        assert_eq!(done[0].avg, 20.0);
        assert_eq!((done[0].min, done[0].max, done[0].n), (10.0, 30.0, 2));
        assert_eq!(a.pending(), 1);
        assert_eq!(a.drain_complete(10_000).len(), 1);
    }
    #[test]
    fn tier_choice() {
        assert_eq!(tier_for_range(3_600_000), Tier::S5);
        assert_eq!(tier_for_range(86_400_000), Tier::M1);
        assert_eq!(tier_for_range(30 * 86_400_000), Tier::H1);
    }
}
