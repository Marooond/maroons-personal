//! Prints the most recent event-log entries from the live database (read-only).
//! `cargo run -p mp-store --example events [N]`
fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let path = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"MaroonsPersonal\data\maroons.db");
    let c = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut st = c.prepare("SELECT id, ts, kind, summary, ok, substr(details, 1, 160) FROM event_log ORDER BY id DESC LIMIT ?1").unwrap();
    let rows = st
        .query_map([n as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?, r.get::<_, String>(5)?)))
        .unwrap();
    for r in rows.flatten() {
        println!("#{} [{}] ok={} {} | {}", r.0, r.1, r.3, r.2, r.4);
    }
}
