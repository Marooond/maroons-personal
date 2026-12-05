//! Versioned schema migrations, tracked with `PRAGMA user_version`.
//! Never edit a shipped migration; add a new one.

use anyhow::Result;
use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[
    // 1: core tables
    r#"
    CREATE TABLE kv (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE metric_keys (
        id INTEGER PRIMARY KEY,
        key TEXT NOT NULL UNIQUE
    );
    CREATE TABLE samples_5s (
        key_id INTEGER NOT NULL, ts INTEGER NOT NULL,
        avg REAL NOT NULL, min REAL NOT NULL, max REAL NOT NULL, n INTEGER NOT NULL,
        PRIMARY KEY (key_id, ts)
    ) WITHOUT ROWID;
    CREATE TABLE samples_1m (
        key_id INTEGER NOT NULL, ts INTEGER NOT NULL,
        avg REAL NOT NULL, min REAL NOT NULL, max REAL NOT NULL, n INTEGER NOT NULL,
        PRIMARY KEY (key_id, ts)
    ) WITHOUT ROWID;
    CREATE TABLE samples_1h (
        key_id INTEGER NOT NULL, ts INTEGER NOT NULL,
        avg REAL NOT NULL, min REAL NOT NULL, max REAL NOT NULL, n INTEGER NOT NULL,
        PRIMARY KEY (key_id, ts)
    ) WITHOUT ROWID;
    CREATE INDEX samples_5s_ts ON samples_5s(ts);
    CREATE INDEX samples_1m_ts ON samples_1m(ts);
    CREATE INDEX samples_1h_ts ON samples_1h(ts);
    CREATE TABLE event_log (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        kind TEXT NOT NULL,
        summary TEXT NOT NULL,
        details TEXT NOT NULL,
        ok INTEGER NOT NULL
    );
    CREATE INDEX event_log_kind ON event_log(kind, ts);
    "#,
    // 2: alerts, automation, games
    r#"
    CREATE TABLE alert_history (
        id INTEGER PRIMARY KEY,
        rule_id TEXT NOT NULL,
        fired_at INTEGER NOT NULL,
        resolved_at INTEGER,
        severity TEXT NOT NULL,
        message TEXT NOT NULL,
        value REAL
    );
    CREATE INDEX alert_history_time ON alert_history(fired_at);
    CREATE TABLE automation_runs (
        id INTEGER PRIMARY KEY,
        rule_id TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        duration_ms INTEGER NOT NULL,
        trigger TEXT NOT NULL,
        dry_run INTEGER NOT NULL,
        ok INTEGER NOT NULL,
        result TEXT NOT NULL,
        files TEXT NOT NULL,
        error TEXT
    );
    CREATE INDEX automation_runs_rule ON automation_runs(rule_id, started_at);
    CREATE TABLE game_sessions (
        id INTEGER PRIMARY KEY,
        game_id TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at INTEGER,
        stats TEXT NOT NULL
    );
    CREATE INDEX game_sessions_game ON game_sessions(game_id, started_at);
    "#,
    // v3: per-app memory/CPU once a minute (top apps only) for Memory page trends.
    r#"
    CREATE TABLE app_usage (
        ts INTEGER NOT NULL,
        app_id TEXT NOT NULL,
        name TEXT NOT NULL,
        mem INTEGER NOT NULL,
        cpu REAL,
        PRIMARY KEY (app_id, ts)
    ) WITHOUT ROWID;
    CREATE INDEX app_usage_time ON app_usage(ts);
    "#,
];

pub const LATEST: i64 = MIGRATIONS.len() as i64;

pub fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let v = i as i64 + 1;
        conn.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {v}; COMMIT;"))
            .map_err(|e| anyhow::anyhow!("migration {v} failed: {e}"))?;
        tracing::info!("database migrated to schema {v}");
    }
    Ok(())
}
