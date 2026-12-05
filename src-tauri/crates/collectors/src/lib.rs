//! Data collectors. Each data source is one module behind the [`Collector`]
//! trait. The [`scheduler::Scheduler`] runs them at per-tier intervals and
//! isolates failures so one broken collector never stalls the others.

use mp_core::DataStatus;
use serde::Serialize;

pub mod scheduler;
pub mod activity;
pub mod pressure;
#[cfg(test)]
pub mod mock;

#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod pdh;
#[cfg(windows)]
pub mod cpu;
#[cfg(windows)]
pub mod memory;
#[cfg(windows)]
pub mod network;
#[cfg(windows)]
pub mod disk;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod power;
#[cfg(windows)]
pub mod system;
#[cfg(windows)]
pub mod inventory;
#[cfg(windows)]
pub mod process;
pub mod protect;
#[cfg(windows)]
pub mod startup;
#[cfg(windows)]
pub mod fsscan;
#[cfg(windows)]
pub mod dupes;
#[cfg(windows)]
pub mod netinfo;
#[cfg(windows)]
pub mod drives;
#[cfg(windows)]
pub mod apps;
#[cfg(windows)]
pub mod games;

/// How often a collector runs. The actual intervals come from settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// CPU, RAM, network: 1 s by default.
    Fast,
    /// GPU, disk, drives: 2 s by default.
    Medium,
    /// Battery and other slow-changing data: 30 s by default.
    Slow,
}

/// One row on the Sensor Availability screen.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorCapability {
    pub id: String,
    pub label: String,
    pub group: String,
    pub status: DataStatus,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl SensorCapability {
    pub fn new(id: &str, label: &str, group: &str, status: DataStatus, source: &str, note: Option<&str>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            status,
            source: source.into(),
            note: note.map(str::to_string),
        }
    }
}

/// The result of one sample: a typed section serialised for the UI, plus the
/// scalar metrics that go to history, charts and alerts. Only *live* values are
/// listed in `metrics`; a missing sensor is simply absent there.
pub struct Snapshot {
    pub data: serde_json::Value,
    pub metrics: Vec<(String, f64)>,
}

pub trait Collector: Send {
    /// Stable id, also the key of this collector's section in a frame.
    fn id(&self) -> &'static str;
    fn tier(&self) -> Tier;
    /// Run once at startup for the Sensor Availability screen.
    fn capabilities(&mut self) -> Vec<SensorCapability>;
    fn sample(&mut self) -> anyhow::Result<Snapshot>;
    /// Whether this collector must keep running while the window is hidden
    /// (it feeds alerts or the tray). Others pause in the background.
    fn needed_in_background(&self) -> bool {
        true
    }
    /// Collectors that are expensive or only needed by some pages start
    /// disabled and run while something has asked for them (see `Scheduler::demand`).
    fn default_enabled(&self) -> bool {
        true
    }
}

/// All built-in collectors for this platform.
#[cfg(windows)]
pub fn default_collectors() -> Vec<Box<dyn Collector>> {
    vec![
        Box::new(cpu::CpuCollector::new()),
        Box::new(memory::MemoryCollector::new()),
        Box::new(network::NetworkCollector::new()),
        Box::new(disk::DiskCollector::new()),
        Box::new(gpu::GpuCollector::new()),
        Box::new(power::PowerCollector::new()),
        Box::new(system::SystemCollector::new()),
        Box::new(process::ProcessCollector::new()),
    ]
}
