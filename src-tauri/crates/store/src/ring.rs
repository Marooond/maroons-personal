//! In-memory ring buffer of raw samples (last 10 minutes) for live charts.

use std::collections::{HashMap, VecDeque};

pub struct RingBuffer {
    window_ms: i64,
    series: HashMap<String, VecDeque<(i64, f64)>>,
}

impl RingBuffer {
    pub fn new(window_ms: i64) -> Self {
        Self { window_ms, series: HashMap::new() }
    }

    pub fn push(&mut self, ts: i64, key: &str, v: f64) {
        let q = match self.series.get_mut(key) {
            Some(q) => q,
            None => self.series.entry(key.to_string()).or_default(),
        };
        q.push_back((ts, v));
        let cutoff = ts - self.window_ms;
        while q.front().is_some_and(|(t, _)| *t < cutoff) {
            q.pop_front();
        }
    }

    pub fn get(&self, key: &str, since: i64) -> Vec<(i64, f64)> {
        self.series.get(key).map(|q| q.iter().filter(|(t, _)| *t >= since).copied().collect()).unwrap_or_default()
    }

    /// Drops series that have not been updated within the window (e.g. a
    /// process or adapter that went away).
    pub fn evict_stale(&mut self, now: i64) {
        let cutoff = now - self.window_ms;
        self.series.retain(|_, q| q.back().is_some_and(|(t, _)| *t >= cutoff));
    }

    pub fn len(&self) -> usize {
        self.series.values().map(VecDeque::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_only_the_window() {
        let mut r = RingBuffer::new(10_000);
        for i in 0..30 {
            r.push(i * 1000, "a", i as f64);
        }
        let v = r.get("a", 0);
        assert_eq!(v.first().unwrap().0, 19_000);
        assert_eq!(v.len(), 11);
        assert_eq!(r.get("a", 25_000).len(), 5);
        assert!(r.get("missing", 0).is_empty());
        r.evict_stale(100_000);
        assert!(r.is_empty());
    }
}
