//! CPU utilisation, per-core load, effective clock and ACPI thermal zones (PDH).

use crate::pdh::CounterSet;
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;

const UTIL_TOTAL: &str = r"\Processor Information(_Total)\% Processor Utility";
const TIME_TOTAL: &str = r"\Processor Information(_Total)\% Processor Time";
const UTIL_CORES: &str = r"\Processor Information(*)\% Processor Utility";
const FREQ_BASE: &str = r"\Processor Information(_Total)\Processor Frequency";
const PERF_PCT: &str = r"\Processor Information(_Total)\% Processor Performance";
const QUEUE: &str = r"\System\Processor Queue Length";
const CTX: &str = r"\System\Context Switches/sec";
const THERMAL: &str = r"\Thermal Zone Information(*)\Temperature";

const S_UTIL: usize = 0;
const S_TIME: usize = 1;
const S_CORES: usize = 2;
const S_BASE: usize = 3;
const S_PERF: usize = 4;
const S_QUEUE: usize = 5;
const S_CTX: usize = 6;
const S_THERMAL: usize = 7;

pub const CPU_TEMP_NOTE: &str =
    "Requires optional sensor driver. CPU package temperature is not exposed by Windows to user-mode apps.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalZone {
    pub name: String,
    pub celsius: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuSection {
    pub name: Option<String>,
    pub logical: usize,
    pub total: Reading<f64>,
    pub per_core: Reading<Vec<f64>>,
    pub frequency_mhz: Reading<f64>,
    pub base_mhz: Reading<f64>,
    pub package_temp: Reading<f64>,
    pub thermal_zones: Reading<Vec<ThermalZone>>,
    pub queue_length: Reading<f64>,
    pub context_switches: Reading<f64>,
}

pub struct CpuCollector {
    set: Option<CounterSet>,
    name: Option<String>,
    logical: usize,
}

impl CpuCollector {
    pub fn new() -> Self {
        let set = CounterSet::new(&[UTIL_TOTAL, TIME_TOTAL, UTIL_CORES, FREQ_BASE, PERF_PCT, QUEUE, CTX, THERMAL])
            .map_err(|e| tracing::error!("PDH query for CPU failed: {e}"))
            .ok();
        Self { set, name: crate::win::cpu_name(), logical: crate::win::logical_processors() }
    }

    fn total_source(set: &CounterSet) -> (&'static str, Option<f64>) {
        if set.available(S_UTIL) {
            if let Some(v) = set.value(S_UTIL) {
                return (UTIL_TOTAL, Some(v));
            }
        }
        (TIME_TOTAL, set.value(S_TIME))
    }
}

impl Default for CpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses "0,12" → (0, 12). `_Total` instances return None.
fn parse_core(name: &str) -> Option<(u32, u32)> {
    let (g, n) = name.split_once(',')?;
    Some((g.parse().ok()?, n.parse().ok()?))
}

impl Collector for CpuCollector {
    fn id(&self) -> &'static str {
        "cpu"
    }
    fn tier(&self) -> Tier {
        Tier::Fast
    }

    fn capabilities(&mut self) -> Vec<SensorCapability> {
        let mut v = Vec::new();
        let g = "CPU";
        match &self.set {
            None => v.push(SensorCapability::new("cpu.total", "CPU utilisation", g, DataStatus::Error, "PDH", Some("PDH query could not be opened"))),
            Some(s) => {
                let total_ok = s.available(S_UTIL) || s.available(S_TIME);
                v.push(SensorCapability::new(
                    "cpu.total",
                    "CPU utilisation",
                    g,
                    if total_ok { DataStatus::Live } else { DataStatus::Unsupported },
                    &format!("PDH:{}", if s.available(S_UTIL) { UTIL_TOTAL } else { TIME_TOTAL }),
                    None,
                ));
                v.push(cap(s, S_CORES, "cpu.cores", "Per-core utilisation", UTIL_CORES));
                v.push(cap(s, S_PERF, "cpu.freq", "Effective clock", PERF_PCT));
                v.push(cap(s, S_QUEUE, "cpu.queue", "Processor queue length", QUEUE));
                let tz = s.available(S_THERMAL) && s.array(S_THERMAL).map(|a| !a.is_empty()).unwrap_or(false);
                v.push(SensorCapability::new(
                    "cpu.thermalZone",
                    "ACPI thermal zone temperature",
                    g,
                    if tz { DataStatus::Live } else { DataStatus::Unsupported },
                    &format!("PDH:{THERMAL}"),
                    Some(if tz {
                        "Firmware thermal zone, not the CPU die. Often lags or reads a fixed value."
                    } else {
                        "This PC's firmware exposes no ACPI thermal zone to Windows."
                    }),
                ));
            }
        }
        v.push(SensorCapability::new(
            "cpu.packageTemp",
            "CPU package temperature",
            g,
            DataStatus::Unsupported,
            "none (needs kernel driver)",
            Some(CPU_TEMP_NOTE),
        ));
        v
    }

    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let set = self.set.as_mut().ok_or_else(|| anyhow::anyhow!("PDH query unavailable"))?;
        set.collect()?;
        let set = &*set;
        let mut metrics = Vec::new();

        let (src, total) = Self::total_source(set);
        let total = match total {
            Some(v) => {
                let v = v.clamp(0.0, 100.0);
                metrics.push(("cpu.total".into(), v));
                Reading::live(v, Some("%"), format!("PDH:{src}"))
            }
            None => Reading::error(format!("PDH:{src}"), "no sample yet"),
        };

        let per_core = match set.array(S_CORES) {
            Some(arr) => {
                let mut cores: Vec<((u32, u32), f64)> =
                    arr.into_iter().filter_map(|(n, v)| parse_core(&n).map(|k| (k, v.clamp(0.0, 100.0)))).collect();
                cores.sort_by_key(|(k, _)| *k);
                Reading::live(cores.into_iter().map(|(_, v)| v).collect(), Some("%"), format!("PDH:{UTIL_CORES}"))
            }
            None => Reading::unsupported(format!("PDH:{UTIL_CORES}"), "per-core counters not available"),
        };

        let base = set.value(S_BASE);
        let base_mhz = match base {
            Some(b) if b > 0.0 => Reading::live(b, Some("MHz"), format!("PDH:{FREQ_BASE}")),
            _ => Reading::unsupported(format!("PDH:{FREQ_BASE}"), "base frequency counter not available"),
        };
        let frequency_mhz = match (base, set.value(S_PERF)) {
            (Some(b), Some(p)) if b > 0.0 => {
                let mhz = b * p / 100.0;
                metrics.push(("cpu.freq".into(), mhz));
                Reading::live(mhz, Some("MHz"), format!("PDH:{FREQ_BASE} × {PERF_PCT}"))
            }
            _ => Reading::unsupported(format!("PDH:{PERF_PCT}"), "effective clock counter not available"),
        };

        let thermal_zones = match set.array(S_THERMAL) {
            Some(a) if !a.is_empty() => {
                let zones: Vec<ThermalZone> = a
                    .into_iter()
                    // PDH reports Kelvin.
                    .map(|(name, k)| ThermalZone { name, celsius: k - 273.15 })
                    .filter(|z| z.celsius > -50.0 && z.celsius < 150.0)
                    .collect();
                if let Some(max) = zones.iter().map(|z| z.celsius).reduce(f64::max) {
                    metrics.push(("cpu.thermalZone".into(), max));
                }
                Reading::live(zones, Some("°C"), format!("PDH:{THERMAL}"))
                    .with_note("ACPI thermal zone reported by firmware; not the CPU die temperature")
            }
            _ => Reading::unsupported(format!("PDH:{THERMAL}"), "No ACPI thermal zone exposed on this PC"),
        };

        let queue_length = opt(set.value(S_QUEUE), None, QUEUE);
        let context_switches = opt(set.value(S_CTX), Some("/s"), CTX);

        let section = CpuSection {
            name: self.name.clone(),
            logical: self.logical,
            total,
            per_core,
            frequency_mhz,
            base_mhz,
            package_temp: Reading::unsupported("none (needs kernel driver)", CPU_TEMP_NOTE),
            thermal_zones,
            queue_length,
            context_switches,
        };
        Ok(Snapshot { data: serde_json::to_value(section)?, metrics })
    }
}

fn cap(s: &CounterSet, slot: usize, id: &str, label: &str, path: &str) -> SensorCapability {
    if s.available(slot) {
        SensorCapability::new(id, label, "CPU", DataStatus::Live, &format!("PDH:{path}"), None)
    } else {
        let note = s.add_error(slot).map(|e| e.to_string());
        SensorCapability::new(id, label, "CPU", DataStatus::Unsupported, &format!("PDH:{path}"), note.as_deref())
    }
}

pub(crate) fn opt(v: Option<f64>, unit: Option<&str>, path: &str) -> Reading<f64> {
    match v {
        Some(v) => Reading::live(v, unit, format!("PDH:{path}")),
        None => Reading::unsupported(format!("PDH:{path}"), "counter not available"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_core;
    #[test]
    fn parses_core_instances() {
        assert_eq!(parse_core("0,7"), Some((0, 7)));
        assert_eq!(parse_core("1,0"), Some((1, 0)));
        assert_eq!(parse_core("_Total"), None);
        assert_eq!(parse_core("0,_Total"), None);
    }
}
