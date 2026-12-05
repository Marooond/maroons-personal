//! Unit helpers. Values cross IPC in base units (bytes, bytes/s, °C, Hz, %).
//! Formatting for display happens in the frontend; these are for logs and
//! report text generated in Rust.

pub fn c_to_f(c: f64) -> f64 {
    c * 9.0 / 5.0 + 32.0
}

/// Formats a byte count with binary prefixes, e.g. `1.5 GiB` shown as `1.5 GB`
/// (Windows convention: binary maths, decimal-looking labels).
pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1536), "1.5 KB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert!((c_to_f(100.0) - 212.0).abs() < 1e-9);
    }
}
