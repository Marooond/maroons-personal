//! A small PDF 1.4 writer: A4 pages, standard Helvetica fonts (WinAnsi), and
//! vector drawing. Charts are vector paths, so they stay sharp at any zoom or DPI.

use crate::{local_time, Block, Report};

const W: f64 = 595.28;
const H: f64 = 841.89;
const M: f64 = 40.0;

struct Page {
    ops: String,
}

pub struct Doc {
    pages: Vec<Page>,
    y: f64,
    footer: String,
}

/// Encodes text for a PDF literal string in WinAnsiEncoding.
fn pdf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        let b: Option<u8> = match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                Some(c as u8)
            }
            ' '..='~' => Some(c as u8),
            '°' => Some(0xB0),
            '×' => Some(0xD7),
            '·' => Some(0xB7),
            '–' => Some(0x96),
            '—' => Some(0x97),
            '…' => Some(0x85),
            '→' => {
                out.push_str("->");
                None
            }
            '↑' => Some(b'^'),
            '↓' => Some(b'v'),
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => Some(c as u32 as u8),
            _ => Some(b'?'),
        };
        if let Some(b) = b {
            if b < 0x80 {
                out.push(b as char);
            } else {
                out.push_str(&format!("\\{:03o}", b));
            }
        }
    }
    out
}

/// Approximate Helvetica width (points per 1 pt of font size) for truncation.
fn approx_width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.52
}

fn fit(s: &str, size: f64, max: f64) -> String {
    if approx_width(s, size) <= max {
        return s.to_string();
    }
    let n = ((max / (size * 0.52)) as usize).saturating_sub(1);
    let t: String = s.chars().take(n).collect();
    format!("{t}…")
}

impl Doc {
    pub fn new(footer: String) -> Self {
        let mut d = Self { pages: vec![], y: 0.0, footer };
        d.new_page();
        d
    }

    fn page(&mut self) -> &mut String {
        &mut self.pages.last_mut().expect("page").ops
    }

    pub fn new_page(&mut self) {
        self.pages.push(Page { ops: String::new() });
        self.y = H - M;
    }

    pub fn ensure(&mut self, h: f64) {
        if self.y - h < M + 20.0 {
            self.new_page();
        }
    }

    pub fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, gray: f64, s: &str) {
        let f = if bold { "F2" } else { "F1" };
        let op = format!("BT {gray:.2} g /{f} {size:.1} Tf {x:.2} {y:.2} Td ({}) Tj ET\n", pdf_text(s));
        self.page().push_str(&op);
    }

    fn line_op(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, gray: f64, w: f64) {
        let op = format!("{gray:.2} G {w:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S\n");
        self.page().push_str(&op);
    }

    pub fn heading(&mut self, s: &str) {
        self.ensure(30.0);
        self.y -= 18.0;
        self.text(M, self.y, 13.0, true, 0.1, s);
        self.y -= 8.0;
    }

    pub fn para(&mut self, s: &str, size: f64) {
        // Simple word wrap.
        let max = W - 2.0 * M;
        let mut line = String::new();
        for word in s.split_whitespace() {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if approx_width(&cand, size) > max && !line.is_empty() {
                self.ensure(size + 4.0);
                self.y -= size + 3.0;
                self.text(M, self.y, size, false, 0.25, &line);
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        if !line.is_empty() {
            self.ensure(size + 4.0);
            self.y -= size + 3.0;
            self.text(M, self.y, size, false, 0.25, &line);
        }
    }

    pub fn table(&mut self, columns: &[String], rows: &[Vec<String>]) {
        let n = columns.len().max(1);
        let cw = (W - 2.0 * M) / n as f64;
        let row_h = 14.0;
        let header = |d: &mut Doc| {
            d.ensure(row_h * 2.0);
            d.y -= row_h;
            for (i, c) in columns.iter().enumerate() {
                d.text(M + i as f64 * cw, d.y, 8.5, true, 0.2, &fit(c, 8.5, cw - 4.0));
            }
            d.line_op(M, d.y - 3.0, W - M, d.y - 3.0, 0.6, 0.5);
        };
        header(self);
        for r in rows {
            if self.y - row_h < M + 20.0 {
                self.new_page();
                header(self);
            }
            self.y -= row_h;
            for (i, v) in r.iter().enumerate().take(n) {
                self.text(M + i as f64 * cw, self.y, 8.5, false, 0.15, &fit(v, 8.5, cw - 4.0));
            }
        }
        self.y -= 6.0;
    }

    /// Vector line chart.
    pub fn chart(&mut self, unit: &str, series: &[crate::Series]) {
        let h = 150.0;
        self.ensure(h + 44.0);
        // Legend row first, then the plot area below it (never over the heading).
        let legend_y = self.y - 12.0;
        let (x0, y0, w) = (M + 36.0, self.y - 22.0 - h, W - 2.0 * M - 40.0);
        let pts: Vec<&(i64, f64)> = series.iter().flat_map(|s| s.points.iter()).collect();
        if pts.is_empty() {
            self.para("No data recorded for this range.", 9.0);
            return;
        }
        let tmin = pts.iter().map(|p| p.0).min().unwrap_or(0);
        let tmax = pts.iter().map(|p| p.0).max().unwrap_or(1).max(tmin + 1);
        let vmax = pts.iter().map(|p| p.1).fold(0.0_f64, f64::max).max(if unit == "%" { 100.0 } else { 1.0 });
        // Axes and grid.
        for i in 0..=4 {
            let gy = y0 + h * i as f64 / 4.0;
            self.line_op(x0, gy, x0 + w, gy, 0.85, 0.4);
            let label = format!("{:.0}{unit}", vmax * i as f64 / 4.0);
            self.text(M, gy - 3.0, 7.0, false, 0.4, &fit(&label, 7.0, 34.0));
        }
        self.text(x0, y0 - 11.0, 7.0, false, 0.4, &local_time(tmin));
        let end = local_time(tmax);
        self.text(x0 + w - approx_width(&end, 7.0), y0 - 11.0, 7.0, false, 0.4, &end);
        let colors = [(0.05, 0.45, 0.56), (0.11, 0.31, 0.85), (0.70, 0.15, 0.24), (0.02, 0.47, 0.34)];
        let mut legend_x = x0;
        for (si, s) in series.iter().enumerate() {
            let (r, g, b) = colors[si % colors.len()];
            let mut op = format!("{r:.2} {g:.2} {b:.2} RG 1.1 w 1 J 1 j ");
            let mut first = true;
            let mut last_t: Option<i64> = None;
            let gap = (tmax - tmin) / 50;
            for (t, v) in &s.points {
                let px = x0 + (t - tmin) as f64 / (tmax - tmin) as f64 * w;
                let py = y0 + (v / vmax).clamp(0.0, 1.0) * h;
                // Break the line where data is missing (app was not running).
                let jump = last_t.is_some_and(|lt| t - lt > gap.max(1) * 3);
                op += &format!("{px:.2} {py:.2} {} ", if first || jump { "m" } else { "l" });
                first = false;
                last_t = Some(*t);
            }
            op += "S\n";
            self.page().push_str(&op);
            let lop = format!("{r:.2} {g:.2} {b:.2} rg {legend_x:.2} {:.2} 8 3 re f\n", legend_y + 1.0);
            self.page().push_str(&lop);
            self.text(legend_x + 11.0, legend_y, 7.5, false, 0.2, &s.label);
            legend_x += 11.0 + approx_width(&s.label, 7.5) + 14.0;
        }
        self.y = y0 - 22.0;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let n = self.pages.len();
        let footer = self.footer.clone();
        for (i, p) in self.pages.iter_mut().enumerate() {
            p.ops += &format!("BT 0.50 g /F1 7.0 Tf {M:.2} 22.00 Td ({}) Tj ET\n", pdf_text(&format!("{footer} · page {} of {n}", i + 1)));
        }
        let mut objs: Vec<String> = Vec::new();
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into()); // 1
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "))); // 2
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into()); // 3
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into()); // 4
        for (i, p) in self.pages.iter().enumerate() {
            let content = 6 + i * 2;
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content} 0 R >>"));
            objs.push(format!("<< /Length {} >>\nstream\n{}endstream", p.ops.len(), p.ops));
        }
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }
}

pub fn to_pdf(r: &Report) -> Vec<u8> {
    let mut d = Doc::new(format!("Maroon's Personal · {} · {}", r.title, local_time(r.generated_at)));
    d.y -= 10.0;
    let y = d.y;
    d.text(M, y, 20.0, true, 0.05, &r.title);
    d.y -= 18.0;
    let mut sub = format!("Machine: {} · Generated {}", r.machine, local_time(r.generated_at));
    if let (Some(a), Some(b)) = (r.range_from, r.range_to) {
        sub += &format!(" · Range {} to {}", local_time(a), local_time(b));
    }
    let y = d.y;
    d.text(M, y, 9.0, false, 0.35, &sub);
    d.y -= 10.0;
    for b in &r.blocks {
        match b {
            Block::Kv { title, rows } => {
                d.heading(title);
                let cols = vec!["Item".to_string(), "Value".to_string()];
                let rows: Vec<Vec<String>> = rows.iter().map(|(k, v)| vec![k.clone(), v.clone()]).collect();
                d.table(&cols, &rows);
            }
            Block::Table { title, columns, rows } => {
                d.heading(title);
                d.table(columns, rows);
            }
            Block::Chart { title, unit, series } => {
                // Keep the heading on the same page as its chart.
                d.ensure(230.0);
                d.heading(title);
                d.chart(unit, series);
            }
            Block::Note { text } => d.para(text, 8.5),
        }
    }
    d.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Series;

    #[test]
    fn writes_a_valid_multi_page_pdf() {
        let rows: Vec<Vec<String>> = (0..120).map(|i| vec![format!("Row {i}"), "42 °C".into(), "C:\\Users (x)".into()]).collect();
        let r = Report {
            kind: "t".into(),
            title: "Test report".into(),
            machine: "[redacted]".into(),
            generated_at: 1_700_000_000_000,
            range_from: Some(1_699_000_000_000),
            range_to: Some(1_700_000_000_000),
            blocks: vec![
                Block::Chart { title: "CPU".into(), unit: "%".into(), series: vec![Series { label: "avg".into(), points: (0..100).map(|i| (1_699_000_000_000 + i * 60_000, (i % 50) as f64)).collect() }] },
                Block::Table { title: "Big".into(), columns: vec!["A".into(), "B".into(), "C".into()], rows },
            ],
        };
        let pdf = to_pdf(&r);
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.trim_end().ends_with("%%EOF"));
        let pages = s.matches("/Type /Page ").count();
        assert!(pages >= 2, "long tables continue on new pages ({pages})");
        assert!(s.contains("\\260"), "degree sign encoded in WinAnsi");
        assert!(s.contains("\\(x\\)"), "parentheses escaped");
        // xref offsets point at objects.
        let xref_pos: usize = s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(pdf[xref_pos..].starts_with(b"xref"), "startxref must be the byte offset of the xref table");
    }
}
