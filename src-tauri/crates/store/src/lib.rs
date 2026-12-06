//! Persistence: SQLite (WAL) with versioned migrations, a 10-minute in-memory
//! ring buffer for live charts, tiered metric history with rollups and
//! retention, an event log, and backup/restore.

pub mod migrations;
pub mod ring;
pub mod series;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use ring::RingBuffer;
pub use series::{Aggregator, Point, Retention, Tier};

/// Per-app usage rows older than this are pruned.
pub const APP_USAGE_KEEP_MS: i64 = 2 * 86_400_000;

pub struct Store {
    conn: Mutex<Connection>,
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: i64,
    pub ts: i64,
    pub kind: String,
    pub summary: String,
    pub details: serde_json::Value,
    pub ok: bool,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn, path.to_path_buf())
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, PathBuf::from(":memory:"))
    }

    fn init(conn: Connection, path: PathBuf) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrations::migrate(&conn)?;
        Ok(Self { conn: Mutex::new(conn), path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runs a closure with the connection (for crates that own their tables).
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&self.conn.lock())
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.lock().pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    // ---- key/value JSON settings -------------------------------------------------

    pub fn get_json<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Result<Option<T>> {
        let c = self.conn.lock();
        let v: Option<String> = c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        Ok(match v {
            Some(s) => Some(serde_json::from_str(&s)?),
            None => None,
        })
    }

    pub fn set_json<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let s = serde_json::to_string(value)?;
        self.conn.lock().execute(
            "INSERT INTO kv(key, value, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, s, mp_core::now_ms()],
        )?;
        Ok(())
    }

    pub fn delete_key(&self, key: &str) -> Result<()> {
        self.conn.lock().execute("DELETE FROM kv WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>> {
        let c = self.conn.lock();
        let mut st = c.prepare("SELECT key FROM kv WHERE key LIKE ?1 || '%' ORDER BY key")?;
        let rows = st.query_map([prefix], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    // ---- event log --------------------------------------------------------------

    pub fn log_event(&self, kind: &str, summary: &str, details: &serde_json::Value, ok: bool) -> Result<i64> {
        let c = self.conn.lock();
        c.execute(
            "INSERT INTO event_log(ts, kind, summary, details, ok) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![mp_core::now_ms(), kind, summary, details.to_string(), ok],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn events(&self, kind_prefix: Option<&str>, limit: usize) -> Result<Vec<LogEntry>> {
        let c = self.conn.lock();
        let mut st = c.prepare(
            "SELECT id, ts, kind, summary, details, ok FROM event_log
             WHERE (?1 IS NULL OR kind LIKE ?1 || '%') ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![kind_prefix, limit as i64], |r| {
                let d: String = r.get(4)?;
                Ok(LogEntry {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    kind: r.get(2)?,
                    summary: r.get(3)?,
                    details: serde_json::from_str(&d).unwrap_or(serde_json::Value::Null),
                    ok: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn event(&self, id: i64) -> Result<Option<LogEntry>> {
        use rusqlite::OptionalExtension;
        let c = self.conn.lock();
        let row = c
            .query_row("SELECT id, ts, kind, summary, details, ok FROM event_log WHERE id = ?1", params![id], |r| {
                let d: String = r.get(4)?;
                Ok(LogEntry { id: r.get(0)?, ts: r.get(1)?, kind: r.get(2)?, summary: r.get(3)?, details: serde_json::from_str(&d).unwrap_or(serde_json::Value::Null), ok: r.get(5)? })
            })
            .optional()?;
        Ok(row)
    }

    // ---- automation runs and alerts -------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub fn insert_run(&self, rule_id: &str, started: i64, duration_ms: i64, trigger: &str, dry_run: bool, ok: bool, result: &str, files: &serde_json::Value, error: Option<&str>) -> Result<i64> {
        let c = self.conn.lock();
        c.execute(
            "INSERT INTO automation_runs(rule_id, started_at, duration_ms, trigger, dry_run, ok, result, files, error) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![rule_id, started, duration_ms, trigger, dry_run, ok, result, files.to_string(), error],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn runs(&self, rule_id: Option<&str>, limit: usize) -> Result<Vec<serde_json::Value>> {
        let c = self.conn.lock();
        let mut st = c.prepare(
            "SELECT id, rule_id, started_at, duration_ms, trigger, dry_run, ok, result, files, error FROM automation_runs
             WHERE (?1 IS NULL OR rule_id = ?1) ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![rule_id, limit as i64], |r| {
                let files: String = r.get(8)?;
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?, "ruleId": r.get::<_, String>(1)?, "startedAt": r.get::<_, i64>(2)?,
                    "durationMs": r.get::<_, i64>(3)?, "trigger": r.get::<_, String>(4)?, "dryRun": r.get::<_, bool>(5)?,
                    "ok": r.get::<_, bool>(6)?, "result": r.get::<_, String>(7)?,
                    "files": serde_json::from_str::<serde_json::Value>(&files).unwrap_or_default(), "error": r.get::<_, Option<String>>(9)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn run(&self, id: i64) -> Result<Option<serde_json::Value>> {
        Ok(self.runs(None, 100_000)?.into_iter().find(|r| r["id"].as_i64() == Some(id)))
    }

    pub fn set_run_files(&self, id: i64, files: &serde_json::Value) -> Result<()> {
        self.conn.lock().execute("UPDATE automation_runs SET files = ?2 WHERE id = ?1", params![id, files.to_string()])?;
        Ok(())
    }

    pub fn insert_alert(&self, rule_id: &str, fired_at: i64, severity: &str, message: &str, value: f64) -> Result<i64> {
        let c = self.conn.lock();
        c.execute("INSERT INTO alert_history(rule_id, fired_at, severity, message, value) VALUES(?1,?2,?3,?4,?5)", params![rule_id, fired_at, severity, message, value])?;
        Ok(c.last_insert_rowid())
    }

    pub fn resolve_alert(&self, rule_id: &str, at: i64) -> Result<()> {
        self.conn.lock().execute("UPDATE alert_history SET resolved_at = ?2 WHERE rule_id = ?1 AND resolved_at IS NULL", params![rule_id, at])?;
        Ok(())
    }

    pub fn alert_history(&self, limit: usize) -> Result<Vec<serde_json::Value>> {
        let c = self.conn.lock();
        let mut st = c.prepare("SELECT id, rule_id, fired_at, resolved_at, severity, message, value FROM alert_history ORDER BY id DESC LIMIT ?1")?;
        let rows = st
            .query_map(params![limit as i64], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?, "ruleId": r.get::<_, String>(1)?, "firedAt": r.get::<_, i64>(2)?,
                    "resolvedAt": r.get::<_, Option<i64>>(3)?, "severity": r.get::<_, String>(4)?, "message": r.get::<_, String>(5)?,
                    "value": r.get::<_, Option<f64>>(6)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ---- game sessions --------------------------------------------------------------

    pub fn insert_game_session(&self, game_id: &str, started: i64, ended: i64, stats: &serde_json::Value) -> Result<i64> {
        let c = self.conn.lock();
        c.execute(
            "INSERT INTO game_sessions(game_id, started_at, ended_at, stats) VALUES(?1, ?2, ?3, ?4)",
            params![game_id, started, ended, stats.to_string()],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Most recent sessions first; all games when `game_id` is None.
    pub fn game_sessions(&self, game_id: Option<&str>, limit: usize) -> Result<Vec<serde_json::Value>> {
        let c = self.conn.lock();
        let mut st = c.prepare(
            "SELECT id, game_id, started_at, ended_at, stats FROM game_sessions
             WHERE (?1 IS NULL OR game_id = ?1) ORDER BY started_at DESC LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![game_id, limit as i64], |r| {
                let s: String = r.get(4)?;
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?, "gameId": r.get::<_, String>(1)?, "startedAt": r.get::<_, i64>(2)?,
                    "endedAt": r.get::<_, Option<i64>>(3)?, "stats": serde_json::from_str::<serde_json::Value>(&s).unwrap_or_default(),
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ---- per-app usage ------------------------------------------------------------

    /// One row per app for minute `ts`: (app id, display name, private working set, CPU %).
    pub fn insert_app_usage(&self, ts: i64, rows: &[(String, String, u64, Option<f64>)]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut c = self.conn.lock();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO app_usage(ts, app_id, name, mem, cpu) VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(app_id, ts) DO UPDATE SET name = excluded.name, mem = excluded.mem, cpu = excluded.cpu",
            )?;
            for (id, name, mem, cpu) in rows {
                st.execute(params![ts, id, name, *mem as i64, cpu])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The `top` apps by peak memory in [from, to], each with its points `[ts, mem, cpu]`.
    pub fn app_usage_series(&self, from: i64, to: i64, top: usize) -> Result<Vec<serde_json::Value>> {
        let c = self.conn.lock();
        let mut st = c.prepare(
            "SELECT app_id, MAX(mem) AS peak, (SELECT name FROM app_usage b WHERE b.app_id = a.app_id ORDER BY ts DESC LIMIT 1)
             FROM app_usage a WHERE ts >= ?1 AND ts <= ?2 GROUP BY app_id ORDER BY peak DESC LIMIT ?3",
        )?;
        let apps = st
            .query_map(params![from, to, top as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut pts = c.prepare_cached("SELECT ts, mem, cpu FROM app_usage WHERE app_id = ?1 AND ts >= ?2 AND ts <= ?3 ORDER BY ts")?;
        let mut out = Vec::with_capacity(apps.len());
        for (id, peak, name) in apps {
            let points = pts
                .query_map(params![id, from, to], |r| {
                    Ok(serde_json::json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<f64>>(2)?]))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            out.push(serde_json::json!({ "appId": id, "name": name, "peak": peak, "points": points }));
        }
        Ok(out)
    }

    // ---- metric history -----------------------------------------------------------

    pub fn write_points(&self, tier: Tier, points: &[Point]) -> Result<()> {
        if points.is_empty() {
            return Ok(());
        }
        let mut c = self.conn.lock();
        let tx = c.transaction()?;
        {
            let mut key_st = tx.prepare_cached("INSERT OR IGNORE INTO metric_keys(key) VALUES(?1)")?;
            let mut id_st = tx.prepare_cached("SELECT id FROM metric_keys WHERE key = ?1")?;
            let sql = format!(
                "INSERT INTO {}(key_id, ts, avg, min, max, n) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(key_id, ts) DO UPDATE SET avg = excluded.avg, min = excluded.min, max = excluded.max, n = excluded.n",
                tier.table()
            );
            let mut ins = tx.prepare_cached(&sql)?;
            for p in points {
                key_st.execute([&p.key])?;
                let id: i64 = id_st.query_row([&p.key], |r| r.get(0))?;
                ins.execute(params![id, p.ts, p.avg, p.min, p.max, p.n])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn read_points(&self, tier: Tier, key: &str, from: i64, to: i64) -> Result<Vec<Point>> {
        let c = self.conn.lock();
        let sql = format!(
            "SELECT s.ts, s.avg, s.min, s.max, s.n FROM {} s JOIN metric_keys k ON k.id = s.key_id
             WHERE k.key = ?1 AND s.ts >= ?2 AND s.ts <= ?3 ORDER BY s.ts",
            tier.table()
        );
        let mut st = c.prepare_cached(&sql)?;
        let rows = st
            .query_map(params![key, from, to], |r| {
                Ok(Point { key: key.to_string(), ts: r.get(0)?, avg: r.get(1)?, min: r.get(2)?, max: r.get(3)?, n: r.get(4)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn metric_keys(&self) -> Result<Vec<String>> {
        let c = self.conn.lock();
        let mut st = c.prepare("SELECT key FROM metric_keys ORDER BY key")?;
        let rows = st.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    /// Rolls complete buckets of `from` into `to` (weighted by sample count).
    /// Idempotent: re-running recomputes the same buckets.
    pub fn rollup(&self, from: Tier, to: Tier, since: i64, until: i64) -> Result<usize> {
        let bucket = to.bucket_ms();
        let c = self.conn.lock();
        let sql = format!(
            "INSERT INTO {to}(key_id, ts, avg, min, max, n)
             SELECT key_id, (ts / ?1) * ?1 AS b, SUM(avg * n) / SUM(n), MIN(min), MAX(max), SUM(n)
             FROM {from} WHERE ts >= ?2 AND ts < ?3 GROUP BY key_id, b
             ON CONFLICT(key_id, ts) DO UPDATE SET avg = excluded.avg, min = excluded.min, max = excluded.max, n = excluded.n",
            to = to.table(),
            from = from.table()
        );
        let since = (since / bucket) * bucket;
        let until = (until / bucket) * bucket; // only complete buckets
        Ok(c.execute(&sql, params![bucket, since, until])?)
    }

    pub fn prune(&self, retention: &Retention, now: i64) -> Result<usize> {
        let c = self.conn.lock();
        let mut n = 0;
        for (tier, keep) in [(Tier::S5, retention.s5_ms), (Tier::M1, retention.m1_ms), (Tier::H1, retention.h1_ms)] {
            n += c.execute(&format!("DELETE FROM {} WHERE ts < ?1", tier.table()), [now - keep])?;
        }
        let keep_events = now - retention.events_ms;
        n += c.execute("DELETE FROM event_log WHERE ts < ?1", [keep_events])?;
        // Per-app usage only feeds the 1 h / 24 h trends: keep two days.
        n += c.execute("DELETE FROM app_usage WHERE ts < ?1", [now - APP_USAGE_KEEP_MS])?;
        Ok(n)
    }

    /// VACUUM only when at least 20% of pages are free (and > 8 MB), so we
    /// don't rewrite the file every night for nothing.
    pub fn vacuum_if_worthwhile(&self) -> Result<bool> {
        let c = self.conn.lock();
        let free: i64 = c.pragma_query_value(None, "freelist_count", |r| r.get(0))?;
        let total: i64 = c.pragma_query_value(None, "page_count", |r| r.get(0))?;
        let page: i64 = c.pragma_query_value(None, "page_size", |r| r.get(0))?;
        if total > 0 && free * 5 >= total && free * page > 8 * 1024 * 1024 {
            c.execute_batch("VACUUM")?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn size_bytes(&self) -> Result<u64> {
        let c = self.conn.lock();
        let total: i64 = c.pragma_query_value(None, "page_count", |r| r.get(0))?;
        let page: i64 = c.pragma_query_value(None, "page_size", |r| r.get(0))?;
        Ok((total * page) as u64)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.conn.lock().execute_batch(
            "DELETE FROM samples_5s; DELETE FROM samples_1m; DELETE FROM samples_1h; DELETE FROM metric_keys; DELETE FROM app_usage;",
        )?;
        Ok(())
    }

    // ---- backup / restore -----------------------------------------------------------

    /// Online backup to `dest` (SQLite backup API; safe while the app runs).
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        let c = self.conn.lock();
        c.backup(rusqlite::MAIN_DB, dest, None).with_context(|| format!("backup to {}", dest.display()))?;
        Ok(())
    }

    /// Replaces the live database with `src`. The source is opened and its
    /// schema version checked first so a foreign file can't be restored.
    pub fn restore_from(&self, src: &Path) -> Result<()> {
        {
            let probe = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let ok: i64 = probe
                .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='kv'", [], |r| r.get(0))
                .context("not a Maroon's Personal backup")?;
            if ok != 1 {
                anyhow::bail!("not a Maroon's Personal backup (no settings table)");
            }
            let v: i64 = probe.pragma_query_value(None, "user_version", |r| r.get(0))?;
            if v > migrations::LATEST {
                anyhow::bail!("backup is from a newer app version (schema {v} > {})", migrations::LATEST);
            }
        }
        let mut c = self.conn.lock();
        c.restore(rusqlite::MAIN_DB, src, None::<fn(rusqlite::backup::Progress)>)?;
        migrations::migrate(&c)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.get_json::<serde_json::Value>("x").unwrap(), None);
        s.set_json("x", &serde_json::json!({"theme": "dark"})).unwrap();
        s.set_json("x", &serde_json::json!({"theme": "light"})).unwrap();
        assert_eq!(s.get_json::<serde_json::Value>("x").unwrap().unwrap()["theme"], "light");
    }

    #[test]
    fn migrations_reach_latest() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), migrations::LATEST);
    }

    #[test]
    fn rollup_is_count_weighted_and_only_complete_buckets() {
        let s = Store::open_in_memory().unwrap();
        let p = |ts, avg, n| Point { key: "cpu.total".into(), ts, avg, min: avg, max: avg, n };
        // minute 0: two 5 s points (avg 10 with n=1, avg 40 with n=2) → (10 + 80) / 3 = 30
        // minute 1 is incomplete when we roll up at 90 s.
        s.write_points(Tier::S5, &[p(0, 10.0, 1), p(5_000, 40.0, 2), p(60_000, 99.0, 1)]).unwrap();
        s.rollup(Tier::S5, Tier::M1, 0, 90_000).unwrap();
        let m = s.read_points(Tier::M1, "cpu.total", 0, 1_000_000).unwrap();
        assert_eq!(m.len(), 1);
        assert!((m[0].avg - 30.0).abs() < 1e-9);
        assert_eq!(m[0].min, 10.0);
        assert_eq!(m[0].max, 40.0);
        assert_eq!(m[0].n, 3);
        // Running again is idempotent.
        s.rollup(Tier::S5, Tier::M1, 0, 90_000).unwrap();
        assert_eq!(s.read_points(Tier::M1, "cpu.total", 0, 1_000_000).unwrap().len(), 1);
    }

    #[test]
    fn app_usage_top_apps_and_pruning() {
        let s = Store::open_in_memory().unwrap();
        let min = 60_000;
        let now = 10 * 86_400_000;
        let r = |id: &str, mem: u64| (id.to_string(), id.to_uppercase(), mem, Some(1.5));
        s.insert_app_usage(now - 3 * 86_400_000, &[r("old", 9_000)]).unwrap();
        s.insert_app_usage(now - 2 * min, &[r("a", 100), r("b", 500), r("c", 50)]).unwrap();
        s.insert_app_usage(now - min, &[r("a", 700), r("b", 400)]).unwrap();
        // Re-inserting the same minute replaces it rather than duplicating.
        s.insert_app_usage(now - min, &[r("a", 600)]).unwrap();
        let top = s.app_usage_series(now - 3_600_000, now, 2).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0]["appId"], "a");
        assert_eq!(top[0]["peak"], 600);
        assert_eq!(top[0]["points"].as_array().unwrap().len(), 2);
        assert_eq!(top[1]["appId"], "b");
        s.prune(&Retention::default(), now).unwrap();
        assert!(s.app_usage_series(0, now, 10).unwrap().iter().all(|a| a["appId"] != "old"));
    }

    #[test]
    fn prune_respects_retention_per_tier() {
        let s = Store::open_in_memory().unwrap();
        let day = 86_400_000;
        let now = 400 * day;
        let p = |ts| Point { key: "k".into(), ts, avg: 1.0, min: 1.0, max: 1.0, n: 1 };
        s.write_points(Tier::S5, &[p(now - 2 * day), p(now - 1000)]).unwrap();
        s.write_points(Tier::M1, &[p(now - 31 * day), p(now - day)]).unwrap();
        s.write_points(Tier::H1, &[p(now - 366 * day), p(now - 300 * day)]).unwrap();
        s.prune(&Retention::default(), now).unwrap();
        assert_eq!(s.read_points(Tier::S5, "k", 0, now).unwrap().len(), 1);
        assert_eq!(s.read_points(Tier::M1, "k", 0, now).unwrap().len(), 1);
        assert_eq!(s.read_points(Tier::H1, "k", 0, now).unwrap().len(), 1);
    }

    #[test]
    fn events_are_logged_and_filtered() {
        let s = Store::open_in_memory().unwrap();
        s.log_event("action.kill", "Ended notepad.exe", &serde_json::json!({"pid": 1}), true).unwrap();
        s.log_event("cleanup.run", "Removed 3 files", &serde_json::json!({}), true).unwrap();
        assert_eq!(s.events(Some("action."), 10).unwrap().len(), 1);
        assert_eq!(s.events(None, 10).unwrap().len(), 2);
    }

    #[test]
    fn backup_and_restore_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let live = Store::open(&dir.path().join("live.db")).unwrap();
        live.set_json("settings", &serde_json::json!({"accent": "maroon"})).unwrap();
        let bak = dir.path().join("backup.db");
        live.backup_to(&bak).unwrap();
        live.set_json("settings", &serde_json::json!({"accent": "cyan"})).unwrap();
        live.restore_from(&bak).unwrap();
        assert_eq!(live.get_json::<serde_json::Value>("settings").unwrap().unwrap()["accent"], "maroon");
    }

    #[test]
    fn restore_rejects_foreign_database() {
        let dir = tempfile::tempdir().unwrap();
        let live = Store::open(&dir.path().join("live.db")).unwrap();
        let other = dir.path().join("other.db");
        Connection::open(&other).unwrap().execute_batch("CREATE TABLE x(a)").unwrap();
        assert!(live.restore_from(&other).is_err());
    }
}
