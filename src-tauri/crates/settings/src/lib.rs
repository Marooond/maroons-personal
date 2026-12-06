//! App settings, stored as one JSON document in SQLite (`kv` key "settings").
//! Every field has a default so older saved settings load after upgrades.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: String,
    pub accent: String,
    pub custom_accent: String,
    pub density: String,
    pub font_scale: f64,
    pub reduce_motion: bool,
    pub sidebar_collapsed: bool,

    pub launch_at_login: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    /// Set after the one-time "still running in the tray" notice has been shown.
    pub tray_hint_shown: bool,
    pub restore_last_page: bool,
    pub last_page: String,

    pub intervals: IntervalSettings,
    pub battery_saver: bool,

    pub notifications: NotificationSettings,
    pub sensors: SensorSettings,
    pub retention: RetentionSettings,
    pub ai: AiSettings,
    pub global_hotkey: Option<String>,
    pub overlay: OverlaySettings,
    /// Global kill switch for automation rules.
    pub automations_paused: bool,
    pub allow_run_command: bool,
    pub demo_mode: bool,
    pub overview_layout: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettings {
    /// Opt-in: the overlay hotkey is registered only when enabled.
    pub enabled: bool,
    pub hotkey: String,
    pub metrics: Vec<String>,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self { enabled: false, hotkey: "Ctrl+Shift+O".into(), metrics: vec!["cpu".into(), "gpu".into(), "gpuTemp".into(), "ram".into()] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct IntervalSettings {
    pub fast_ms: u64,
    pub medium_ms: u64,
    pub slow_ms: u64,
    pub background_fast_ms: u64,
    pub background_medium_ms: u64,
    pub background_slow_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationSettings {
    pub enabled: bool,
    pub toasts: bool,
    pub quiet_hours: bool,
    pub quiet_start: String,
    pub quiet_end: String,
    pub muted_kinds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SensorSettings {
    pub disabled_collectors: Vec<String>,
    pub temperature_unit: String,
    pub sensor_driver_consent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RetentionSettings {
    pub raw_hours: u32,
    pub minute_days: u32,
    pub hour_days: u32,
    pub event_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSettings {
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub remember_consent: bool,
    pub redact_usernames: bool,
    pub redact_paths: bool,
    pub redact_hostnames: bool,
    pub redact_ips: bool,
    pub redact_macs: bool,
    pub redact_serials: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent: "cyan".into(),
            custom_accent: "#22D3EE".into(),
            density: "comfortable".into(),
            font_scale: 1.0,
            reduce_motion: false,
            sidebar_collapsed: false,
            launch_at_login: false,
            start_minimized: false,
            close_to_tray: true,
            tray_hint_shown: false,
            restore_last_page: true,
            last_page: "/".into(),
            intervals: IntervalSettings::default(),
            battery_saver: false,
            notifications: NotificationSettings::default(),
            sensors: SensorSettings::default(),
            retention: RetentionSettings::default(),
            ai: AiSettings::default(),
            global_hotkey: None,
            overlay: OverlaySettings::default(),
            automations_paused: false,
            allow_run_command: false,
            demo_mode: false,
            overview_layout: "default".into(),
        }
    }
}

impl Default for IntervalSettings {
    fn default() -> Self {
        Self {
            fast_ms: 1000,
            medium_ms: 2000,
            slow_ms: 30_000,
            background_fast_ms: 5000,
            background_medium_ms: 10_000,
            background_slow_ms: 120_000,
        }
    }
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            toasts: true,
            quiet_hours: false,
            quiet_start: "22:00".into(),
            quiet_end: "07:00".into(),
            muted_kinds: vec![],
        }
    }
}

impl Default for SensorSettings {
    fn default() -> Self {
        Self { disabled_collectors: vec![], temperature_unit: "c".into(), sensor_driver_consent: false }
    }
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self { raw_hours: 24, minute_days: 30, hour_days: 365, event_days: 365 }
    }
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "ollama".into(),
            model: String::new(),
            base_url: "http://127.0.0.1:11434".into(),
            remember_consent: false,
            redact_usernames: true,
            redact_paths: true,
            redact_hostnames: true,
            redact_ips: true,
            redact_macs: true,
            redact_serials: true,
        }
    }
}

const THEMES: &[&str] = &["dark", "light", "system"];
const ACCENTS: &[&str] = &["cyan", "maroon", "violet", "emerald", "custom"];

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

impl Settings {
    /// Validates and clamps values coming from the UI or an imported file.
    pub fn sanitized(mut self) -> Result<Self, String> {
        if !THEMES.contains(&self.theme.as_str()) {
            return Err(format!("unknown theme '{}'", self.theme));
        }
        if !ACCENTS.contains(&self.accent.as_str()) {
            return Err(format!("unknown accent '{}'", self.accent));
        }
        if !is_hex_color(&self.custom_accent) {
            return Err("custom accent must be a #RRGGBB colour".into());
        }
        if !["comfortable", "compact"].contains(&self.density.as_str()) {
            self.density = "comfortable".into();
        }
        if !["c", "f"].contains(&self.sensors.temperature_unit.as_str()) {
            self.sensors.temperature_unit = "c".into();
        }
        if !["ollama", "anthropic", "openai"].contains(&self.ai.provider.as_str()) {
            return Err(format!("unknown AI provider '{}'", self.ai.provider));
        }
        self.font_scale = self.font_scale.clamp(0.85, 1.4);
        let iv = &mut self.intervals;
        iv.fast_ms = iv.fast_ms.clamp(250, 10_000);
        iv.medium_ms = iv.medium_ms.clamp(500, 30_000);
        iv.slow_ms = iv.slow_ms.clamp(5_000, 600_000);
        iv.background_fast_ms = iv.background_fast_ms.clamp(1_000, 60_000);
        iv.background_medium_ms = iv.background_medium_ms.clamp(1_000, 120_000);
        iv.background_slow_ms = iv.background_slow_ms.clamp(10_000, 3_600_000);
        let r = &mut self.retention;
        r.raw_hours = r.raw_hours.clamp(1, 168);
        r.minute_days = r.minute_days.clamp(1, 365);
        r.hour_days = r.hour_days.clamp(7, 3650);
        r.event_days = r.event_days.clamp(7, 3650);
        if !self.last_page.starts_with('/') {
            self.last_page = "/".into();
        }
        let valid_hotkey = |h: &str| h.len() <= 40 && h.split('+').count() >= 2 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '+');
        if !self.overlay.hotkey.is_empty() && !valid_hotkey(&self.overlay.hotkey) {
            return Err(format!("'{}' is not a valid hotkey (e.g. Ctrl+Shift+O)", self.overlay.hotkey));
        }
        if let Some(h) = &self.global_hotkey {
            if !h.is_empty() && !valid_hotkey(h) {
                return Err(format!("'{h}' is not a valid hotkey"));
            }
        }
        self.overlay.metrics.retain(|m| ["cpu", "gpu", "gpuTemp", "ram", "net", "fps"].contains(&m.as_str()));
        Ok(self)
    }

    pub fn intervals(&self) -> mp_collectors::scheduler::Intervals {
        use std::time::Duration;
        let iv = &self.intervals;
        // Battery saver doubles every interval.
        let f = if self.battery_saver { 2 } else { 1 };
        mp_collectors::scheduler::Intervals {
            fast: Duration::from_millis(iv.fast_ms * f),
            medium: Duration::from_millis(iv.medium_ms * f),
            slow: Duration::from_millis(iv.slow_ms * f),
            background_fast: Duration::from_millis(iv.background_fast_ms * f),
            background_medium: Duration::from_millis(iv.background_medium_ms * f),
            background_slow: Duration::from_millis(iv.background_slow_ms * f),
        }
    }

    pub fn retention(&self) -> mp_store::Retention {
        let h = 3_600_000i64;
        let d = 24 * h;
        let r = &self.retention;
        mp_store::Retention {
            s5_ms: r.raw_hours as i64 * h,
            m1_ms: r.minute_days as i64 * d,
            h1_ms: r.hour_days as i64 * d,
            events_ms: r.event_days as i64 * d,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_take_defaults() {
        let s: Settings = serde_json::from_str(r#"{"theme":"light"}"#).unwrap();
        assert_eq!(s.theme, "light");
        assert_eq!(s.accent, "cyan");
        assert_eq!(s.intervals.fast_ms, 1000);
        assert!(!s.ai.enabled);
        assert!(s.ai.redact_ips);
    }

    #[test]
    fn sanitize_rejects_bad_values_and_clamps() {
        let mut s = Settings { theme: "neon".into(), ..Default::default() };
        assert!(s.clone().sanitized().is_err());
        s.theme = "dark".into();
        s.custom_accent = "red".into();
        assert!(s.clone().sanitized().is_err());
        s.custom_accent = "#B3263E".into();
        s.intervals.fast_ms = 1;
        s.font_scale = 9.0;
        let s = s.sanitized().unwrap();
        assert_eq!(s.intervals.fast_ms, 250);
        assert_eq!(s.font_scale, 1.4);
    }

    #[test]
    fn battery_saver_doubles_intervals() {
        let s = Settings { battery_saver: true, ..Default::default() };
        assert_eq!(s.intervals().fast.as_millis(), 2000);
    }
}
