//! 5-field cron (minute hour day-of-month month day-of-week) with `*`, lists,
//! ranges and steps. Day of week: 0 or 7 = Sunday. Evaluated in local time.

use crate::Context;

#[derive(Debug, Clone, PartialEq)]
pub struct Cron {
    min: Vec<bool>,
    hour: Vec<bool>,
    dom: Vec<bool>,
    mon: Vec<bool>,
    dow: Vec<bool>,
    dom_star: bool,
    dow_star: bool,
}

fn field(s: &str, lo: u32, hi: u32) -> Result<Vec<bool>, String> {
    let mut v = vec![false; hi as usize + 1];
    for part in s.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, st)) => (r, st.parse::<u32>().map_err(|_| format!("bad step '{st}'"))?),
            None => (part, 1),
        };
        if step == 0 {
            return Err("step cannot be 0".into());
        }
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().map_err(|_| format!("bad value '{a}'"))?, b.parse().map_err(|_| format!("bad value '{b}'"))?)
        } else {
            let x: u32 = range.parse().map_err(|_| format!("bad value '{range}'"))?;
            (x, if part.contains('/') { hi } else { x })
        };
        if a < lo || b > hi || a > b {
            return Err(format!("'{part}' is outside {lo}-{hi}"));
        }
        let mut i = a;
        while i <= b {
            v[i as usize] = true;
            i += step;
        }
    }
    Ok(v)
}

impl Cron {
    pub fn parse(s: &str) -> Result<Self, String> {
        let f: Vec<&str> = s.split_whitespace().collect();
        if f.len() != 5 {
            return Err("cron needs 5 fields: minute hour day month weekday".into());
        }
        let mut dow = field(f[4], 0, 7)?;
        if dow[7] {
            dow[0] = true;
        }
        Ok(Self {
            min: field(f[0], 0, 59)?,
            hour: field(f[1], 0, 23)?,
            dom: field(f[2], 1, 31)?,
            mon: field(f[3], 1, 12)?,
            dow,
            dom_star: f[2] == "*",
            dow_star: f[4] == "*",
        })
    }

    /// `weekday`: 0 = Sunday … 6 = Saturday.
    pub fn matches(&self, minute: u32, hour: u32, day: u32, month: u32, weekday: u32) -> bool {
        let dom_ok = self.dom[day as usize];
        let dow_ok = self.dow[weekday as usize];
        // Standard cron: if both day fields are restricted, either may match.
        let day_ok = match (self.dom_star, self.dow_star) {
            (false, false) => dom_ok || dow_ok,
            _ => dom_ok && dow_ok,
        };
        self.min[minute as usize] && self.hour[hour as usize] && self.mon[month as usize] && day_ok
    }

    pub fn matches_local(&self, ctx: &Context) -> bool {
        use chrono::{Datelike, Local, TimeZone, Timelike};
        let Some(t) = Local.timestamp_millis_opt(ctx.now_ms).single() else { return false };
        self.matches(t.minute(), t.hour(), t.day(), t.month(), t.weekday().num_days_from_sunday())
    }
}

/// Builds cron for the simple UI: daily at HH:MM on chosen weekdays (0=Sun).
pub fn simple(hour: u32, minute: u32, weekdays: &[u32]) -> String {
    let dow = if weekdays.is_empty() || weekdays.len() == 7 {
        "*".to_string()
    } else {
        weekdays.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",")
    };
    format!("{minute} {hour} * * {dow}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches() {
        let c = Cron::parse("30 9 * * 1-5").unwrap();
        assert!(c.matches(30, 9, 15, 6, 1));
        assert!(!c.matches(30, 9, 15, 6, 0));
        assert!(!c.matches(31, 9, 15, 6, 1));
        let every15 = Cron::parse("*/15 * * * *").unwrap();
        assert!(every15.matches(45, 3, 1, 1, 3));
        assert!(!every15.matches(46, 3, 1, 1, 3));
        assert!(Cron::parse("0 0 * * 7").unwrap().matches(0, 0, 1, 1, 0), "7 is Sunday");
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["", "* * * *", "60 * * * *", "* 24 * * *", "*/0 * * * *", "a b c d e", "5-1 * * * *"] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn simple_builder() {
        assert_eq!(simple(18, 5, &[]), "5 18 * * *");
        assert_eq!(simple(9, 0, &[1, 3, 5]), "0 9 * * 1,3,5");
        assert!(Cron::parse(&simple(9, 0, &[1, 3, 5])).is_ok());
    }
}
