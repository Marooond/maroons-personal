//! Uptime, process/thread/handle counts and elevation state.

use crate::pdh::CounterSet;
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

const PROCS: &str = r"\System\Processes";
const THREADS: &str = r"\System\Threads";
const HANDLES: &str = r"\Process(_Total)\Handle Count";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSection {
    pub uptime_secs: Reading<u64>,
    pub processes: Reading<f64>,
    pub threads: Reading<f64>,
    pub handles: Reading<f64>,
    pub elevated: bool,
    pub hostname: String,
}

pub struct SystemCollector {
    set: Option<CounterSet>,
    elevated: bool,
    hostname: String,
}

impl SystemCollector {
    pub fn new() -> Self {
        Self {
            set: CounterSet::new(&[PROCS, THREADS, HANDLES]).ok(),
            elevated: crate::win::is_elevated(),
            hostname: std::env::var("COMPUTERNAME").unwrap_or_default(),
        }
    }
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for SystemCollector {
    fn id(&self) -> &'static str {
        "system"
    }
    fn tier(&self) -> Tier {
        Tier::Medium
    }
    fn needed_in_background(&self) -> bool {
        false
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        vec![
            SensorCapability::new("system.uptime", "Uptime", "System", DataStatus::Live, "Win32:GetTickCount64", None),
            SensorCapability::new("system.processes", "Process count", "System", DataStatus::Live, &format!("PDH:{PROCS}"), None),
        ]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        if let Some(s) = self.set.as_mut() {
            let _ = s.collect();
        }
        let v = |slot: usize, path: &str| match self.set.as_ref().and_then(|s| s.value(slot)) {
            Some(x) => Reading::live(x, None, format!("PDH:{path}")),
            None => Reading::unsupported(format!("PDH:{path}"), "counter not available"),
        };
        let processes = v(0, PROCS);
        let mut metrics = Vec::new();
        if let Some(p) = processes.value {
            metrics.push(("system.processes".to_string(), p));
        }
        let s = SystemSection {
            uptime_secs: Reading::live(unsafe { GetTickCount64() } / 1000, Some("s"), "Win32:GetTickCount64"),
            processes,
            threads: v(1, THREADS),
            handles: v(2, HANDLES),
            elevated: self.elevated,
            hostname: self.hostname.clone(),
        };
        Ok(Snapshot { data: serde_json::to_value(s)?, metrics })
    }
}
