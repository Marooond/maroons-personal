//! Report model with CSV and PDF renderers. One model drives the in-app
//! preview, the CSV export and the PDF export so all three always agree.

pub mod pdf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    /// Label / value pairs.
    Kv { title: String, rows: Vec<(String, String)> },
    Table { title: String, columns: Vec<String>, rows: Vec<Vec<String>> },
    /// Time series: x = Unix ms. Each series has a label, unit and points.
    Chart { title: String, unit: String, series: Vec<Series> },
    Note { text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Series {
    pub label: String,
    pub points: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub kind: String,
    pub title: String,
    pub machine: String,
    pub generated_at: i64,
    pub range_from: Option<i64>,
    pub range_to: Option<i64>,
    pub blocks: Vec<Block>,
}

pub fn local_time(ms: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_millis_opt(ms).single().map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn iso(ms: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_millis_opt(ms).single().map(|t| t.format("%Y-%m-%dT%H:%M:%S%:z").to_string()).unwrap_or_default()
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) || s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() {
        // Quote, and neutralise spreadsheet formula injection for text cells.
        let s = if s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() { format!("'{s}") } else { s.to_string() };
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_line(fields: &[String]) -> String {
    fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",") + "\r\n"
}

/// CSV in long ("tidy") format so every block fits one schema:
/// `section,item,timestamp,label,value,unit`. Documented in docs/REPORTS.md.
/// UTF-8 with BOM and CRLF line endings so Excel opens it correctly.
pub fn to_csv(r: &Report) -> String {
    let mut out = String::from("\u{feff}");
    out += &csv_line(&["section".into(), "item".into(), "timestamp".into(), "label".into(), "value".into(), "unit".into()]);
    out += &csv_line(&["report".into(), "title".into(), iso(r.generated_at), "".into(), r.title.clone(), "".into()]);
    out += &csv_line(&["report".into(), "machine".into(), "".into(), "".into(), r.machine.clone(), "".into()]);
    if let (Some(a), Some(b)) = (r.range_from, r.range_to) {
        out += &csv_line(&["report".into(), "range".into(), iso(a), "to".into(), iso(b), "".into()]);
    }
    for b in &r.blocks {
        match b {
            Block::Kv { title, rows } => {
                for (k, v) in rows {
                    out += &csv_line(&[title.clone(), k.clone(), "".into(), "".into(), v.clone(), "".into()]);
                }
            }
            Block::Table { title, columns, rows } => {
                for (i, row) in rows.iter().enumerate() {
                    for (c, v) in columns.iter().zip(row) {
                        out += &csv_line(&[title.clone(), format!("row {}", i + 1), "".into(), c.clone(), v.clone(), "".into()]);
                    }
                }
            }
            Block::Chart { title, unit, series } => {
                for s in series {
                    for (t, v) in &s.points {
                        out += &csv_line(&[title.clone(), s.label.clone(), iso(*t), "".into(), format!("{v}"), unit.clone()]);
                    }
                }
            }
            Block::Note { text } => out += &csv_line(&["note".into(), "".into(), "".into(), "".into(), text.clone(), "".into()]),
        }
    }
    out
}

/// Minimal CSV parser (RFC 4180) used by tests to prove the export re-imports cleanly.
pub fn parse_csv(s: &str) -> Vec<Vec<String>> {
    let s = s.trim_start_matches('\u{feff}');
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut f = String::new();
    let mut q = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match (q, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                f.push('"');
                chars.next();
            }
            (true, '"') => q = false,
            (true, c) => f.push(c),
            (false, '"') => q = true,
            (false, ',') => row.push(std::mem::take(&mut f)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut f));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => f.push(c),
        }
    }
    if !f.is_empty() || !row.is_empty() {
        row.push(f);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        Report {
            kind: "performance".into(),
            title: "Performance".into(),
            machine: "MAROON".into(),
            generated_at: 1_700_000_000_000,
            range_from: Some(1_699_990_000_000),
            range_to: Some(1_700_000_000_000),
            blocks: vec![
                Block::Kv { title: "Summary".into(), rows: vec![("CPU average".into(), "12.5 %".into()), ("Note, with comma".into(), "say \"hi\"".into())] },
                Block::Table { title: "Drives".into(), columns: vec!["Drive".into(), "Free".into()], rows: vec![vec!["C:".into(), "402 GB".into()]] },
                Block::Chart { title: "CPU".into(), unit: "%".into(), series: vec![Series { label: "avg".into(), points: vec![(1_699_990_000_000, 10.0), (1_699_995_000_000, 15.5)] }] },
                Block::Note { text: "=HYPERLINK(\"x\")".into() },
            ],
        }
    }

    /// Acceptance: an exported CSV re-imports cleanly (same column count on every row, quotes intact).
    #[test]
    fn csv_round_trips() {
        let csv = to_csv(&sample());
        assert!(csv.starts_with('\u{feff}'), "BOM so Excel detects UTF-8");
        assert!(csv.contains("\r\n"));
        let rows = parse_csv(&csv);
        assert!(rows.iter().all(|r| r.len() == 6), "{rows:?}");
        assert!(rows.iter().any(|r| r[1] == "Note, with comma" && r[4] == "say \"hi\""));
        assert!(rows.iter().any(|r| r[0] == "CPU" && r[4] == "15.5" && r[5] == "%"));
        // Formula injection neutralised.
        assert!(rows.iter().any(|r| r[4].starts_with("'=HYPERLINK")));
    }
}
