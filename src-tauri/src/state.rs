//! Shared application state handed to every command.

use mp_settings::Settings;
use mp_collectors::SensorCapability;
use mp_store::{RingBuffer, Store};
use parking_lot::{Mutex, RwLock};
use serde_json::{Map, Value};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub enum TelemetryCmd {
    SetEnabled(String, bool),
    Reconfigure,
    /// +1 / -1 request for an on-demand collector.
    Demand(String, i32),
}

pub struct AppState {
    pub store: Arc<Store>,
    pub settings: RwLock<Settings>,
    pub ring: Mutex<RingBuffer>,
    /// Latest section per collector, merged across ticks (for page loads, tray, alerts).
    pub latest: RwLock<Map<String, Value>>,
    pub latest_errors: RwLock<Map<String, Value>>,
    pub capabilities: RwLock<Vec<SensorCapability>>,
    pub telemetry_tx: Mutex<Option<Sender<TelemetryCmd>>>,
    pub elevated: bool,
    pub previous_crash: Option<String>,
    /// Confirmation tokens for every side-effecting action.
    pub tokens: mp_actions::Tokens,
    pub jobs: Arc<crate::jobs::Jobs>,
    pub games: crate::games::GameState,
    pub auto: crate::automation::AutoState,
    pub activity: crate::activity::ActivityState,
}

impl AppState {
    pub fn send(&self, cmd: TelemetryCmd) {
        if let Some(tx) = self.telemetry_tx.lock().as_ref() {
            let _ = tx.send(cmd);
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }
}
