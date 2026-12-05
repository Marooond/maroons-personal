//! AC/battery state (GetSystemPowerStatus) and battery health (WMI root\WMI).

use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use std::collections::HashMap;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use wmi::{Variant, WMIConnection};

const GSPS: &str = "Win32:GetSystemPowerStatus";

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PowerSection {
    pub has_battery: bool,
    pub ac_online: Option<bool>,
    pub percent: Option<Reading<f64>>,
    pub seconds_remaining: Option<Reading<u64>>,
    pub charging: Option<bool>,
    pub battery_saver: bool,
    /// Positive while charging, negative while discharging.
    pub rate_w: Option<Reading<f64>>,
    pub design_capacity_mwh: Option<Reading<f64>>,
    pub full_charge_capacity_mwh: Option<Reading<f64>>,
    pub wear_percent: Option<Reading<f64>>,
    pub cycle_count: Option<Reading<f64>>,
}

pub fn power_status() -> Option<SYSTEM_POWER_STATUS> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    (unsafe { GetSystemPowerStatus(&mut s) } != 0).then_some(s)
}

pub fn has_battery() -> bool {
    power_status().map(|s| s.BatteryFlag != 128 && s.BatteryFlag != 255).unwrap_or(false)
}

fn num(v: &Variant) -> Option<f64> {
    match v {
        Variant::UI1(x) => Some(*x as f64),
        Variant::UI2(x) => Some(*x as f64),
        Variant::UI4(x) => Some(*x as f64),
        Variant::UI8(x) => Some(*x as f64),
        Variant::I1(x) => Some(*x as f64),
        Variant::I2(x) => Some(*x as f64),
        Variant::I4(x) => Some(*x as f64),
        Variant::I8(x) => Some(*x as f64),
        Variant::R4(x) => Some(*x as f64),
        Variant::R8(x) => Some(*x),
        Variant::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn wmi_first(conn: &WMIConnection, q: &str, field: &str) -> Result<Option<f64>, String> {
    let rows: Vec<HashMap<String, Variant>> = conn.raw_query(q).map_err(|e| e.to_string())?;
    Ok(rows.first().and_then(|r| r.get(field)).and_then(num))
}

struct Health {
    design: Reading<f64>,
    full: Reading<f64>,
    cycles: Reading<f64>,
    rate: Reading<f64>,
}

fn reading_from(res: Result<Option<f64>, String>, src: &str, unit: &str) -> Reading<f64> {
    match res {
        Ok(Some(v)) if v > 0.0 => Reading::live(v, Some(unit), src),
        Ok(_) => Reading::unsupported(src, "not reported by this battery's firmware"),
        Err(e) if e.contains("ACCESS") || e.contains("0x80041003") => Reading::permission_required(src, "Requires administrator"),
        Err(e) => Reading::unsupported(src, e),
    }
}

fn battery_health() -> Option<Health> {
    let com = wmi::COMLibrary::new().ok()?;
    let conn = WMIConnection::with_namespace_path("ROOT\\WMI", com).ok()?;
    let design = reading_from(
        wmi_first(&conn, "SELECT DesignedCapacity FROM BatteryStaticData", "DesignedCapacity"),
        "WMI:root\\WMI BatteryStaticData",
        "mWh",
    );
    let full = reading_from(
        wmi_first(&conn, "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity", "FullChargedCapacity"),
        "WMI:root\\WMI BatteryFullChargedCapacity",
        "mWh",
    );
    let cycles = match wmi_first(&conn, "SELECT CycleCount FROM BatteryCycleCount", "CycleCount") {
        Ok(Some(v)) if v > 0.0 => Reading::live(v, None, "WMI:root\\WMI BatteryCycleCount"),
        Ok(_) => Reading::unsupported("WMI:root\\WMI BatteryCycleCount", "cycle count not reported by this battery"),
        Err(e) => Reading::unsupported("WMI:root\\WMI BatteryCycleCount", e),
    };
    let rows: Result<Vec<HashMap<String, Variant>>, _> =
        conn.raw_query("SELECT ChargeRate, DischargeRate, Charging, Discharging FROM BatteryStatus");
    let rate = match rows {
        Ok(rows) => match rows.first() {
            Some(r) => {
                let c = r.get("ChargeRate").and_then(num).unwrap_or(0.0);
                let d = r.get("DischargeRate").and_then(num).unwrap_or(0.0);
                let w = if c > 0.0 { c / 1000.0 } else { -d / 1000.0 };
                Reading::live(w, Some("W"), "WMI:root\\WMI BatteryStatus")
            }
            None => Reading::unsupported("WMI:root\\WMI BatteryStatus", "no BatteryStatus instance"),
        },
        Err(e) => Reading::unsupported("WMI:root\\WMI BatteryStatus", e.to_string()),
    };
    Some(Health { design, full, cycles, rate })
}

pub struct PowerCollector {
    battery: bool,
}

impl PowerCollector {
    pub fn new() -> Self {
        Self { battery: has_battery() }
    }
}

impl Default for PowerCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for PowerCollector {
    fn id(&self) -> &'static str {
        "power"
    }
    fn tier(&self) -> Tier {
        Tier::Slow
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        if !self.battery {
            return vec![SensorCapability::new("power.battery", "Battery", "Power", DataStatus::Unavailable, GSPS, Some("No battery (desktop PC)"))];
        }
        let h = battery_health();
        let st = |r: Option<&Reading<f64>>| r.map(|r| (r.status, r.note.clone())).unwrap_or((DataStatus::Unsupported, Some("WMI unavailable".into())));
        let mut v = vec![SensorCapability::new("power.battery", "Battery charge and AC state", "Power", DataStatus::Live, GSPS, None)];
        for (id, label, r, src) in [
            ("power.design", "Battery design capacity", h.as_ref().map(|h| &h.design), "WMI:BatteryStaticData"),
            ("power.full", "Battery full-charge capacity", h.as_ref().map(|h| &h.full), "WMI:BatteryFullChargedCapacity"),
            ("power.cycles", "Battery cycle count", h.as_ref().map(|h| &h.cycles), "WMI:BatteryCycleCount"),
            ("power.rate", "Charge / discharge rate", h.as_ref().map(|h| &h.rate), "WMI:BatteryStatus"),
        ] {
            let (s, n) = st(r);
            v.push(SensorCapability::new(id, label, "Power", if s == DataStatus::Live { DataStatus::Live } else { s }, src, n.as_deref()));
        }
        v
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let s = power_status().ok_or_else(|| anyhow::anyhow!("GetSystemPowerStatus failed"))?;
        let mut metrics = Vec::new();
        let ac = match s.ACLineStatus {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        if let Some(a) = ac {
            metrics.push(("power.ac".into(), if a { 1.0 } else { 0.0 }));
        }
        let battery = s.BatteryFlag != 128 && s.BatteryFlag != 255;
        let mut sec = PowerSection { has_battery: battery, ac_online: ac, battery_saver: s.SystemStatusFlag == 1, ..Default::default() };
        if battery {
            if s.BatteryLifePercent <= 100 {
                let p = s.BatteryLifePercent as f64;
                metrics.push(("power.battery".into(), p));
                sec.percent = Some(Reading::live(p, Some("%"), GSPS));
            }
            sec.seconds_remaining = Some(if s.BatteryLifeTime != u32::MAX {
                Reading::live(s.BatteryLifeTime as u64, Some("s"), GSPS)
            } else {
                Reading::unavailable(GSPS, if ac == Some(true) { "on AC power" } else { "Windows is still estimating" })
            });
            sec.charging = Some(s.BatteryFlag & 8 != 0);
            if let Some(h) = battery_health() {
                if let (Some(d), Some(f)) = (h.design.value, h.full.value) {
                    let wear = ((1.0 - f / d) * 100.0).max(0.0);
                    sec.wear_percent = Some(Reading::live(wear, Some("%"), "WMI: 1 − FullCharged/Designed"));
                }
                sec.design_capacity_mwh = Some(h.design);
                sec.full_charge_capacity_mwh = Some(h.full);
                sec.cycle_count = Some(h.cycles);
                sec.rate_w = Some(h.rate);
            }
        }
        Ok(Snapshot { data: serde_json::to_value(sec)?, metrics })
    }
}
