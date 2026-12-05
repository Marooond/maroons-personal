//! Single-use, short-lived confirmation tokens.

use mp_core::AppError;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const TOKEN_TTL: Duration = Duration::from_secs(120);

/// Every side-effecting operation the app can perform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    EndProcess { pid: u32, create_time: u64, name: String, tree: bool },
    SetPriority { pid: u32, create_time: u64, name: String, priority: String },
    SetPowerScheme { guid: String, name: String },
    /// Opaque payload for actions whose executor lives in the app crate
    /// (profiles, cleanup, file moves); the token still guarantees confirmation.
    Custom { name: String, payload: serde_json::Value },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issued {
    pub token: String,
    pub expires_in_secs: u64,
    /// What the confirmation dialog shows.
    pub preview: serde_json::Value,
}

struct Pending {
    action: Action,
    expires: Instant,
}

#[derive(Default)]
pub struct Tokens {
    map: Mutex<HashMap<String, Pending>>,
}

impl Tokens {
    pub fn issue(&self, action: Action, preview: serde_json::Value) -> Issued {
        self.issue_at(action, preview, Instant::now())
    }

    pub fn issue_at(&self, action: Action, preview: serde_json::Value, now: Instant) -> Issued {
        let token = format!("{:032x}", rand::random::<u128>());
        let mut m = self.map.lock();
        m.retain(|_, p| p.expires > now);
        m.insert(token.clone(), Pending { action, expires: now + TOKEN_TTL });
        Issued { token, expires_in_secs: TOKEN_TTL.as_secs(), preview }
    }

    /// Consumes a token. It can never be used twice, and expires after two minutes.
    pub fn redeem(&self, token: &str) -> Result<Action, AppError> {
        self.redeem_at(token, Instant::now())
    }

    pub fn redeem_at(&self, token: &str, now: Instant) -> Result<Action, AppError> {
        let p = self.map.lock().remove(token).ok_or_else(|| AppError::Refused("Unknown or already-used confirmation. Nothing was done.".into()))?;
        if p.expires <= now {
            return Err(AppError::Refused("This confirmation expired. Nothing was done; please try again.".into()));
        }
        Ok(p.action)
    }

    /// Cancels a pending confirmation (dialog dismissed).
    pub fn cancel(&self, token: &str) {
        self.map.lock().remove(token);
    }

    pub fn pending(&self) -> usize {
        self.map.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act() -> Action {
        Action::EndProcess { pid: 1, create_time: 2, name: "x".into(), tree: false }
    }

    #[test]
    fn token_is_single_use() {
        let t = Tokens::default();
        let i = t.issue(act(), serde_json::json!({}));
        assert_eq!(t.redeem(&i.token).unwrap(), act());
        assert!(matches!(t.redeem(&i.token), Err(AppError::Refused(_))));
    }

    #[test]
    fn token_expires() {
        let t = Tokens::default();
        let now = Instant::now();
        let i = t.issue_at(act(), serde_json::json!({}), now);
        assert!(t.redeem_at(&i.token, now + TOKEN_TTL + Duration::from_secs(1)).is_err());
    }

    #[test]
    fn unknown_and_cancelled_tokens_are_refused() {
        let t = Tokens::default();
        assert!(t.redeem("deadbeef").is_err());
        let i = t.issue(act(), serde_json::json!({}));
        t.cancel(&i.token);
        assert!(t.redeem(&i.token).is_err());
    }

    #[test]
    fn tokens_are_unguessable_and_distinct() {
        let t = Tokens::default();
        let a = t.issue(act(), serde_json::json!({})).token;
        let b = t.issue(act(), serde_json::json!({})).token;
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
    }
}
