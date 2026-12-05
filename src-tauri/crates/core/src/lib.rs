//! Shared types for Maroon's Personal: the data truth model (`Reading<T>`),
//! errors, and unit helpers. Every metric that crosses the IPC boundary uses
//! `Reading<T>` so the UI can always show where a number came from.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub mod units;

/// Where a value stands. Mirrors `DataStatus` in `src/lib/reading.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DataStatus {
    /// Sampled this cycle.
    Live,
    /// Last good value, older than 2x the refresh interval.
    Cached,
    /// Hardware or sensor not present on this machine.
    Unavailable,
    /// The OS or driver doesn't expose this value.
    Unsupported,
    /// Needs admin or group membership.
    PermissionRequired,
    /// The collector failed; see `note`.
    Error,
    /// Only in Demo Mode (off by default, watermarked).
    Simulated,
}

/// A single metric value with its provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading<T> {
    pub value: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub status: DataStatus,
    pub source: String,
    pub sampled_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl<T> Reading<T> {
    pub fn live(value: T, unit: Option<&str>, source: impl Into<String>) -> Self {
        Self {
            value: Some(value),
            unit: unit.map(str::to_string),
            status: DataStatus::Live,
            source: source.into(),
            sampled_at: now_ms(),
            note: None,
        }
    }

    fn without_value(status: DataStatus, source: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            value: None,
            unit: None,
            status,
            source: source.into(),
            sampled_at: now_ms(),
            note: Some(note.into()),
        }
    }

    pub fn unavailable(source: impl Into<String>, note: impl Into<String>) -> Self {
        Self::without_value(DataStatus::Unavailable, source, note)
    }
    pub fn unsupported(source: impl Into<String>, note: impl Into<String>) -> Self {
        Self::without_value(DataStatus::Unsupported, source, note)
    }
    pub fn permission_required(source: impl Into<String>, note: impl Into<String>) -> Self {
        Self::without_value(DataStatus::PermissionRequired, source, note)
    }
    pub fn error(source: impl Into<String>, note: impl Into<String>) -> Self {
        Self::without_value(DataStatus::Error, source, note)
    }

    pub fn with_unit(mut self, unit: &str) -> Self {
        self.unit = Some(unit.to_string());
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Re-labels a stale live reading as cached. Readings that never had a
    /// value keep their status.
    pub fn age(mut self, now: i64, refresh_ms: i64) -> Self {
        if self.status == DataStatus::Live && now - self.sampled_at > refresh_ms * 2 {
            self.status = DataStatus::Cached;
        }
        self
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Reading<U> {
        Reading {
            value: self.value.map(f),
            unit: self.unit,
            status: self.status,
            source: self.source,
            sampled_at: self.sampled_at,
            note: self.note,
        }
    }

    pub fn is_live(&self) -> bool {
        self.status == DataStatus::Live
    }
}

/// App-wide error type for commands crossing IPC. Serialised as a tagged
/// object so the UI can show a precise message.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum AppError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("requires administrator: {0}")]
    PermissionRequired(String),
    #[error("refused: {0}")]
    Refused(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Internal(String),
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::PermissionDenied => AppError::PermissionRequired(e.to_string()),
            std::io::ErrorKind::NotFound => AppError::NotFound(e.to_string()),
            _ => AppError::Internal(e.to_string()),
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::Internal(format!("json: {e}"))
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_reading_serialises_camel_case() {
        let r = Reading::live(42.5_f64, Some("%"), "PDH:test");
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["status"], "live");
        assert_eq!(j["value"], 42.5);
        assert_eq!(j["unit"], "%");
        assert!(j["sampledAt"].as_i64().unwrap() > 0);
        assert!(j.get("note").is_none());
    }

    #[test]
    fn unavailable_has_null_value_and_reason() {
        let r: Reading<f64> = Reading::unsupported("WMI:MSAcpi_ThermalZoneTemperature", "requires optional sensor driver");
        let j = serde_json::to_value(&r).unwrap();
        assert!(j["value"].is_null());
        assert_eq!(j["status"], "unsupported");
        assert_eq!(j["note"], "requires optional sensor driver");
    }

    #[test]
    fn permission_required_status_name() {
        let r: Reading<u64> = Reading::permission_required("ETW", "Requires administrator");
        assert_eq!(serde_json::to_value(&r).unwrap()["status"], "permission_required");
    }

    #[test]
    fn aging_turns_live_into_cached_only_after_two_intervals() {
        let mut r = Reading::live(1, None, "x");
        r.sampled_at = 1_000;
        assert_eq!(r.clone().age(2_900, 1_000).status, DataStatus::Live);
        assert_eq!(r.clone().age(3_100, 1_000).status, DataStatus::Cached);
        let e: Reading<i32> = Reading::error("x", "boom");
        assert_eq!(e.age(1_000_000, 1).status, DataStatus::Error);
    }

    #[test]
    fn app_error_serialises_tagged() {
        let e = AppError::PermissionRequired("SMART".into());
        let j = serde_json::to_value(&e).unwrap();
        assert_eq!(j["kind"], "permission_required");
        assert_eq!(j["message"], "SMART");
    }
}
