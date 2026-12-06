//! GPU adapters (DXGI), vendor-neutral utilisation and VRAM (PDH GPU Engine /
//! GPU Adapter Memory), and NVIDIA sensors via NVML.
//!
//! NVML is only queried while the NVIDIA adapter is active (some process has
//! non-zero engine load on it recently). Querying a sleeping Optimus GPU wakes
//! it up and drains the battery; in that state its sensors report
//! `unavailable` with that reason rather than a stale or invented value.

use crate::pdh::CounterSet;
use crate::win::from_wide_buf;
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use parking_lot::RwLock;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const ENGINE: &str = r"\GPU Engine(*)\Utilization Percentage";
const DEDICATED: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";
const SHARED: &str = r"\GPU Adapter Memory(*)\Shared Usage";
const NVML_SRC: &str = "NVML";
const ACTIVE_WINDOW: Duration = Duration::from_secs(10);

/// Latest per-process GPU utilisation (max over engine types), shared with
/// the process collector so it does not need its own PDH query.
pub fn per_process_gpu() -> &'static RwLock<HashMap<u32, f64>> {
    static CELL: OnceLock<RwLock<HashMap<u32, f64>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Latest per-process utilisation split by GPU: `(pid, adapter luid) -> %`
/// (busiest engine type of that process on that GPU).
pub fn per_process_adapter_gpu() -> &'static RwLock<HashMap<(u32, String), f64>> {
    static CELL: OnceLock<RwLock<HashMap<(u32, String), f64>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Per process and adapter: the busiest engine type (summed over engines of that type).
pub fn by_process_adapter(rows: &[(String, f64)]) -> HashMap<(u32, String), f64> {
    let mut by_eng: HashMap<(u32, String, String), f64> = HashMap::new();
    for (name, v) in rows {
        if let Some((pid, luid, eng)) = parse_engine(name) {
            *by_eng.entry((pid, luid, eng)).or_insert(0.0) += v;
        }
    }
    let mut out: HashMap<(u32, String), f64> = HashMap::new();
    for ((pid, luid, _), v) in by_eng {
        let e = out.entry((pid, luid)).or_insert(0.0);
        *e = e.max(v.clamp(0.0, 100.0));
    }
    out
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInfo {
    pub luid: String,
    pub name: String,
    pub vendor: &'static str,
    pub vendor_id: u32,
    pub dedicated_total: u64,
    pub shared_total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuReading {
    pub luid: String,
    pub name: String,
    pub vendor: &'static str,
    pub utilization: Reading<f64>,
    pub engines: Reading<BTreeMap<String, f64>>,
    pub dedicated_used: Reading<u64>,
    pub dedicated_total: Reading<u64>,
    pub shared_used: Reading<u64>,
    pub temperature: Reading<f64>,
    pub power_w: Reading<f64>,
    pub clock_mhz: Reading<f64>,
    pub memory_clock_mhz: Reading<f64>,
    pub fan_percent: Reading<f64>,
    pub active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSection {
    pub adapters: Vec<GpuReading>,
    /// Highest utilisation across hardware adapters (for the status bar).
    pub max_utilization: Reading<f64>,
    pub max_temperature: Reading<f64>,
}

fn vendor(id: u32) -> &'static str {
    match id {
        0x10DE => "NVIDIA",
        0x1002 | 0x1022 => "AMD",
        0x8086 => "Intel",
        0x1414 => "Microsoft",
        0x5143 => "Qualcomm",
        _ => "Unknown",
    }
}

/// Hardware adapters via DXGI. Software adapters (Microsoft Basic Render) are skipped.
pub fn adapters() -> Vec<AdapterInfo> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    let mut out = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    let mut i = 0;
    while let Ok(a) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & 2 != 0 || d.VendorId == 0x1414 {
            continue; // software adapter
        }
        let luid = format!("luid_0x{:08X}_0x{:08X}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart);
        if out.iter().any(|x: &AdapterInfo| x.luid == luid) {
            continue;
        }
        out.push(AdapterInfo {
            luid,
            name: from_wide_buf(&d.Description),
            vendor: vendor(d.VendorId),
            vendor_id: d.VendorId,
            dedicated_total: d.DedicatedVideoMemory as u64,
            shared_total: d.SharedSystemMemory as u64,
        });
    }
    out
}

/// The adapters Windows picks for "Power saving" and "High performance"
/// (DXGI 1.6 `EnumAdapterByGpuPreference`, the same mapping the per-app
/// graphics preference uses). Cached: the answer only changes when GPUs are
/// added or removed, and enumerating does not wake a sleeping GPU.
pub fn preference_luids() -> (Option<String>, Option<String>) {
    static CELL: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
    CELL.get_or_init(|| {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_GPU_PREFERENCE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
        };
        let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory6>() }) else {
            return (None, None);
        };
        let pick = |p: DXGI_GPU_PREFERENCE| -> Option<String> {
            for i in 0..8 {
                let a: IDXGIAdapter1 = unsafe { f.EnumAdapterByGpuPreference(i, p) }.ok()?;
                let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
                if d.Flags & 2 != 0 || d.VendorId == 0x1414 {
                    continue; // software adapter
                }
                return Some(format!("luid_0x{:08X}_0x{:08X}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart));
            }
            None
        };
        (pick(DXGI_GPU_PREFERENCE_MINIMUM_POWER), pick(DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE))
    })
    .clone()
}

/// Parses `pid_1234_luid_0x00000000_0x0000D1B4_phys_0_eng_0_engtype_3D`.
pub fn parse_engine(name: &str) -> Option<(u32, String, String)> {
    let pid = name.strip_prefix("pid_")?.split('_').next()?.parse().ok()?;
    let l = name.find("luid_")?;
    let rest = &name[l..];
    let end = rest.find("_phys")?;
    let luid = rest[..end].to_ascii_uppercase().replace("LUID_0X", "luid_0x").replace("_0X", "_0x");
    let engtype = name.split("engtype_").nth(1).unwrap_or("Other").to_string();
    let engtype = if engtype.is_empty() { "Other".into() } else { engtype };
    Some((pid, luid, engtype))
}

fn norm_luid(s: &str) -> String {
    let start = s.find("luid_").unwrap_or(0);
    let rest = &s[start..];
    let end = rest.find("_phys").unwrap_or(rest.len());
    rest[..end].to_ascii_uppercase().replace("LUID_0X", "luid_0x").replace("_0X", "_0x")
}

/// Per-adapter engine utilisation: sum over processes per engine type, then
/// the adapter figure is the busiest engine type (the Task Manager method).
pub fn aggregate_engines(rows: &[(String, f64)]) -> (HashMap<String, BTreeMap<String, f64>>, HashMap<u32, f64>) {
    let mut by_adapter: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
    let mut by_pid_eng: HashMap<(u32, String), f64> = HashMap::new();
    for (name, v) in rows {
        if let Some((pid, luid, eng)) = parse_engine(name) {
            *by_adapter.entry(luid).or_default().entry(eng.clone()).or_insert(0.0) += v;
            *by_pid_eng.entry((pid, eng)).or_insert(0.0) += v;
        }
    }
    for engines in by_adapter.values_mut() {
        for v in engines.values_mut() {
            *v = v.clamp(0.0, 100.0);
        }
    }
    let mut by_pid: HashMap<u32, f64> = HashMap::new();
    for ((pid, _), v) in by_pid_eng {
        let e = by_pid.entry(pid).or_insert(0.0);
        *e = e.max(v.clamp(0.0, 100.0));
    }
    (by_adapter, by_pid)
}

pub struct GpuCollector {
    set: Option<CounterSet>,
    adapters: Vec<AdapterInfo>,
    nvml: Option<nvml_wrapper::Nvml>,
    nvml_error: Option<String>,
    last_active: HashMap<String, Instant>,
}

impl GpuCollector {
    pub fn new() -> Self {
        let adapters = adapters();
        let has_nvidia = adapters.iter().any(|a| a.vendor_id == 0x10DE);
        let (nvml, nvml_error) = if has_nvidia {
            match nvml_wrapper::Nvml::init() {
                Ok(n) => (Some(n), None),
                Err(e) => (None, Some(format!("NVML could not be loaded: {e}"))),
            }
        } else {
            (None, None)
        };
        Self {
            set: CounterSet::new(&[ENGINE, DEDICATED, SHARED]).ok(),
            adapters,
            nvml,
            nvml_error,
            last_active: HashMap::new(),
        }
    }

    fn sensor_note(&self, a: &AdapterInfo) -> String {
        match a.vendor_id {
            0x10DE => self.nvml_error.clone().unwrap_or_else(|| "NVML not available".into()),
            0x1002 | 0x1022 => "AMD exposes no documented user-mode sensor API that this app integrates (ADLX not bundled)".into(),
            0x8086 => "Intel exposes no documented user-mode GPU temperature API".into(),
            _ => "No documented sensor API for this vendor".into(),
        }
    }
}

impl Default for GpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

struct NvSensors {
    temp: Reading<f64>,
    power: Reading<f64>,
    clock: Reading<f64>,
    mem_clock: Reading<f64>,
    fan: Reading<f64>,
}

fn nv_read(nvml: &nvml_wrapper::Nvml, name: &str) -> Option<NvSensors> {
    use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
    let count = nvml.device_count().ok()?;
    for i in 0..count {
        let Ok(d) = nvml.device_by_index(i) else { continue };
        let dn = d.name().unwrap_or_default();
        if !(name.contains(&dn) || dn.contains(name) || count == 1) {
            continue;
        }
        let f = |r: Result<f64, nvml_wrapper::error::NvmlError>, unit: &str, what: &str| match r {
            Ok(v) => Reading::live(v, Some(unit), NVML_SRC),
            Err(nvml_wrapper::error::NvmlError::NotSupported) => {
                Reading::unsupported(NVML_SRC, format!("{what} not reported by this GPU/driver"))
            }
            Err(nvml_wrapper::error::NvmlError::NoPermission) => {
                Reading::permission_required(NVML_SRC, format!("{what}: requires administrator"))
            }
            Err(e) => Reading::error(NVML_SRC, format!("{what}: {e}")),
        };
        return Some(NvSensors {
            temp: f(d.temperature(TemperatureSensor::Gpu).map(|v| v as f64), "°C", "Temperature"),
            power: f(d.power_usage().map(|mw| mw as f64 / 1000.0), "W", "Power draw"),
            clock: f(d.clock_info(Clock::Graphics).map(|v| v as f64), "MHz", "Core clock"),
            mem_clock: f(d.clock_info(Clock::Memory).map(|v| v as f64), "MHz", "Memory clock"),
            // Laptop GPUs usually have no NVML-visible fan (the embedded controller
            // drives the fans), so any non-permission failure means "not reported".
            fan: match d.fan_speed(0) {
                Ok(v) => Reading::live(v as f64, Some("%"), NVML_SRC),
                Err(nvml_wrapper::error::NvmlError::NoPermission) => Reading::permission_required(NVML_SRC, "Fan speed: requires administrator"),
                Err(e) => Reading::unsupported(NVML_SRC, format!("Fan speed not reported by this GPU ({e}); laptop fans are usually controlled by the embedded controller")),
            },
        });
    }
    None
}

impl Collector for GpuCollector {
    fn id(&self) -> &'static str {
        "gpu"
    }
    fn tier(&self) -> Tier {
        Tier::Medium
    }

    fn capabilities(&mut self) -> Vec<SensorCapability> {
        let g = "GPU";
        let mut v = Vec::new();
        let engines_ok = self.set.as_ref().map(|s| s.available(0)).unwrap_or(false);
        if self.adapters.is_empty() {
            v.push(SensorCapability::new("gpu", "GPU adapters", g, DataStatus::Unavailable, "DXGI", Some("No hardware GPU adapter found")));
        }
        for a in &self.adapters {
            let id = |s: &str| format!("gpu.{}.{s}", a.luid);
            v.push(SensorCapability::new(
                &id("util"),
                &format!("{}: utilisation", a.name),
                g,
                if engines_ok { DataStatus::Live } else { DataStatus::Unsupported },
                &format!("PDH:{ENGINE}"),
                None,
            ));
            v.push(SensorCapability::new(&id("vram"), &format!("{}: VRAM usage", a.name), g, DataStatus::Live, &format!("PDH:{DEDICATED} + DXGI"), None));
            let nv = a.vendor_id == 0x10DE && self.nvml.is_some();
            let missing_note = self.sensor_note(a);
            for (s, label) in [("temp", "temperature"), ("power", "power draw"), ("clock", "core clock"), ("fan", "fan speed")] {
                v.push(SensorCapability::new(
                    &id(s),
                    &format!("{}: {label}", a.name),
                    g,
                    if nv { DataStatus::Live } else { DataStatus::Unsupported },
                    if nv { NVML_SRC } else { "none" },
                    if nv {
                        Some("Read only while the GPU is active, so polling never wakes a sleeping GPU")
                    } else {
                        Some(missing_note.as_str())
                    },
                ));
            }
        }
        v
    }

    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let mut metrics = Vec::new();
        let now = Instant::now();
        let collected = self.set.as_mut().map(|s| s.collect().is_ok()).unwrap_or(false);
        let (engines, dedicated, shared) = match self.set.as_ref() {
            Some(s) if collected => (s.array(0), s.array(1), s.array(2)),
            _ => (None, None, None),
        };
        let (by_adapter, by_pid) = engines.as_deref().map(aggregate_engines).unwrap_or_default();
        *per_process_gpu().write() = by_pid;
        *per_process_adapter_gpu().write() = engines.as_deref().map(by_process_adapter).unwrap_or_default();
        let mem = |rows: &Option<Vec<(String, f64)>>| -> HashMap<String, u64> {
            let mut m = HashMap::new();
            for (n, v) in rows.iter().flatten() {
                *m.entry(norm_luid(n)).or_insert(0) += *v as u64;
            }
            m
        };
        let ded = mem(&dedicated);
        let sh = mem(&shared);

        let mut out = Vec::new();
        let adapters = self.adapters.clone();
        for a in &adapters {
            let engs = by_adapter.get(&a.luid).cloned();
            let util = engs.as_ref().map(|e| e.values().copied().fold(0.0, f64::max));
            if util.unwrap_or(0.0) > 0.5 {
                self.last_active.insert(a.luid.clone(), now);
            }
            let active = self.last_active.get(&a.luid).map(|t| now.duration_since(*t) < ACTIVE_WINDOW).unwrap_or(false);
            let utilization = match (&engines, util) {
                (Some(_), Some(u)) => Reading::live(u, Some("%"), format!("PDH:{ENGINE}")),
                (Some(_), None) => Reading::live(0.0, Some("%"), format!("PDH:{ENGINE}")).with_note("no process is using this GPU"),
                (None, _) => Reading::unsupported(format!("PDH:{ENGINE}"), "GPU Engine counters not available"),
            };
            if let Some(u) = utilization.value {
                metrics.push((format!("gpu.{}.util", a.luid), u));
            }
            let used = ded.get(&a.luid).copied();
            if let Some(u) = used {
                metrics.push((format!("gpu.{}.vram", a.luid), u as f64));
            }
            let sensor_missing = |what: &str| Reading::<f64>::unsupported("none", format!("{what}: {}", self.sensor_note(a)));
            let (temp, power, clock, mem_clock, fan) = if a.vendor_id == 0x10DE && self.nvml.is_some() {
                if active {
                    match nv_read(self.nvml.as_ref().unwrap(), &a.name) {
                        Some(s) => (s.temp, s.power, s.clock, s.mem_clock, s.fan),
                        None => {
                            let e = || Reading::error(NVML_SRC, "NVML device not found for this adapter");
                            (e(), e(), e(), e(), e())
                        }
                    }
                } else {
                    let idle = || {
                        Reading::unavailable(
                            NVML_SRC,
                            "GPU idle/asleep. Sensors are read only while it is active, so polling never wakes it.",
                        )
                    };
                    (idle(), idle(), idle(), idle(), idle())
                }
            } else {
                (
                    sensor_missing("Temperature"),
                    sensor_missing("Power draw"),
                    sensor_missing("Core clock"),
                    sensor_missing("Memory clock"),
                    sensor_missing("Fan speed"),
                )
            };
            if let Some(t) = temp.value {
                metrics.push((format!("gpu.{}.temp", a.luid), t));
            }
            if let Some(p) = power.value {
                metrics.push((format!("gpu.{}.power", a.luid), p));
            }
            out.push(GpuReading {
                luid: a.luid.clone(),
                name: a.name.clone(),
                vendor: a.vendor,
                utilization,
                engines: match engs {
                    Some(e) => Reading::live(e, Some("%"), format!("PDH:{ENGINE}")),
                    None => Reading::live(BTreeMap::new(), Some("%"), format!("PDH:{ENGINE}")),
                },
                dedicated_used: match used {
                    Some(u) => Reading::live(u, Some("B"), format!("PDH:{DEDICATED}")),
                    None => Reading::unavailable(format!("PDH:{DEDICATED}"), "no counter instance for this adapter"),
                },
                dedicated_total: Reading::live(a.dedicated_total, Some("B"), "DXGI:DXGI_ADAPTER_DESC1"),
                shared_used: match sh.get(&a.luid) {
                    Some(u) => Reading::live(*u, Some("B"), format!("PDH:{SHARED}")),
                    None => Reading::unavailable(format!("PDH:{SHARED}"), "no counter instance for this adapter"),
                },
                temperature: temp,
                power_w: power,
                clock_mhz: clock,
                memory_clock_mhz: mem_clock,
                fan_percent: fan,
                active,
            });
        }
        let max_u = out.iter().filter_map(|g| g.utilization.value).reduce(f64::max);
        let max_t = out.iter().filter_map(|g| g.temperature.value).reduce(f64::max);
        if let Some(u) = max_u {
            metrics.push(("gpu.maxUtil".into(), u));
        }
        if let Some(t) = max_t {
            metrics.push(("gpu.maxTemp".into(), t));
        }
        let section = GpuSection {
            max_utilization: match max_u {
                Some(u) => Reading::live(u, Some("%"), format!("PDH:{ENGINE}")),
                None => Reading::unavailable(format!("PDH:{ENGINE}"), "no GPU utilisation available"),
            },
            max_temperature: match max_t {
                Some(t) => Reading::live(t, Some("°C"), NVML_SRC),
                None => {
                    let why = if out.iter().any(|g| g.temperature.status == DataStatus::Unavailable) {
                        "GPU idle/asleep; temperature is read only while it is active"
                    } else {
                        "No GPU temperature sensor exposed"
                    };
                    Reading::unavailable("NVML", why)
                }
            },
            adapters: out,
        };
        Ok(Snapshot { data: serde_json::to_value(section)?, metrics })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engine_instance_names() {
        let (pid, luid, eng) = parse_engine("pid_1234_luid_0x00000000_0x0000d1b4_phys_0_eng_0_engtype_3D").unwrap();
        assert_eq!(pid, 1234);
        assert_eq!(luid, "luid_0x00000000_0x0000D1B4");
        assert_eq!(eng, "3D");
        assert!(parse_engine("_Total").is_none());
    }

    #[test]
    fn aggregates_like_task_manager() {
        let rows = vec![
            ("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D".to_string(), 30.0),
            ("pid_2_luid_0x0_0xA_phys_0_eng_0_engtype_3D".to_string(), 25.0),
            ("pid_2_luid_0x0_0xA_phys_0_eng_5_engtype_VideoDecode".to_string(), 70.0),
        ];
        let (a, p) = aggregate_engines(&rows);
        let e = &a["luid_0x0_0xA"];
        assert_eq!(e["3D"], 55.0);
        assert_eq!(e["VideoDecode"], 70.0);
        assert_eq!(p[&1], 30.0);
        assert_eq!(p[&2], 70.0);
    }

    #[test]
    fn splits_a_process_across_gpus() {
        let rows = vec![
            ("pid_7_luid_0x0_0xA_phys_0_eng_0_engtype_3D".to_string(), 12.0),
            ("pid_7_luid_0x0_0xA_phys_0_eng_1_engtype_3D".to_string(), 3.0),
            ("pid_7_luid_0x0_0xB_phys_0_eng_0_engtype_3D".to_string(), 40.0),
            ("pid_7_luid_0x0_0xB_phys_0_eng_4_engtype_Copy".to_string(), 5.0),
        ];
        let m = by_process_adapter(&rows);
        assert_eq!(m[&(7, "luid_0x0_0xA".to_string())], 15.0);
        assert_eq!(m[&(7, "luid_0x0_0xB".to_string())], 40.0);
    }
}
