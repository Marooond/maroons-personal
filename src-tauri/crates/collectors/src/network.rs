//! Per-adapter throughput from interface counters (GetIfTable2).

use crate::win::from_wide_buf;
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};

const SRC: &str = "Win32:GetIfTable2";
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_WIFI: u32 = 71;
const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_WWAN: u32 = 243;
const OPER_UP: i32 = 1;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    pub luid: String,
    pub index: u32,
    pub alias: String,
    pub description: String,
    pub kind: &'static str,
    pub mac: String,
    pub connected: bool,
    pub link_speed_bps: u64,
    pub rx_bps: Reading<f64>,
    pub tx_bps: Reading<f64>,
    pub rx_total: u64,
    pub tx_total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSection {
    pub adapters: Vec<Adapter>,
    pub rx_bps: Reading<f64>,
    pub tx_bps: Reading<f64>,
    pub connected: bool,
}

/// Raw row values the collector needs, so the rate maths can be unit-tested.
#[derive(Clone, Debug)]
pub struct RawIf {
    pub luid: u64,
    pub index: u32,
    pub alias: String,
    pub description: String,
    pub if_type: u32,
    pub mac: String,
    pub hardware: bool,
    pub filter: bool,
    pub oper_up: bool,
    pub link_speed: u64,
    pub in_octets: u64,
    pub out_octets: u64,
}

pub fn read_interfaces() -> anyhow::Result<Vec<RawIf>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let rc = unsafe { GetIfTable2(&mut table) };
    if rc != 0 || table.is_null() {
        anyhow::bail!("GetIfTable2 failed with {rc}");
    }
    let mut out = Vec::new();
    unsafe {
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), n);
        for r in rows {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let mac_len = (r.PhysicalAddressLength as usize).min(32);
            let mac = r.PhysicalAddress[..mac_len].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("-");
            out.push(RawIf {
                luid: r.InterfaceLuid.Value,
                index: r.InterfaceIndex,
                alias: from_wide_buf(&r.Alias),
                description: from_wide_buf(&r.Description),
                if_type: r.Type,
                mac,
                hardware: flags & 0x1 != 0,
                filter: flags & 0x2 != 0,
                oper_up: r.OperStatus == OPER_UP,
                link_speed: r.ReceiveLinkSpeed.max(r.TransmitLinkSpeed),
                in_octets: r.InOctets,
                out_octets: r.OutOctets,
            });
        }
        FreeMibTable(table as *const _);
    }
    Ok(out)
}

fn kind(t: u32) -> &'static str {
    match t {
        IF_TYPE_ETHERNET => "ethernet",
        IF_TYPE_WIFI => "wifi",
        IF_TYPE_PPP | IF_TYPE_WWAN => "cellular",
        _ => "other",
    }
}

/// Physical adapters only: hardware, not a filter driver row, not loopback.
pub fn is_physical(r: &RawIf) -> bool {
    r.hardware && !r.filter && r.if_type != IF_TYPE_LOOPBACK
}

pub struct NetworkCollector {
    prev: HashMap<u64, (u64, u64)>,
    prev_at: Option<Instant>,
}

impl NetworkCollector {
    pub fn new() -> Self {
        Self { prev: HashMap::new(), prev_at: None }
    }

    /// Turns raw rows into adapters with rates. Counter wrap or reset (e.g. an
    /// adapter re-enabled) yields no rate rather than a huge spike.
    pub fn compute(&mut self, rows: Vec<RawIf>, now: Instant) -> NetworkSection {
        let dt = self.prev_at.map(|p| now.duration_since(p).as_secs_f64()).filter(|d| *d > 0.05);
        let mut adapters = Vec::new();
        let mut next = HashMap::new();
        let (mut rx_sum, mut tx_sum, mut have_rate) = (0.0, 0.0, false);
        for r in rows.into_iter().filter(is_physical) {
            next.insert(r.luid, (r.in_octets, r.out_octets));
            let rate = match (dt, self.prev.get(&r.luid)) {
                (Some(dt), Some(&(pi, po))) if r.in_octets >= pi && r.out_octets >= po => {
                    Some(((r.in_octets - pi) as f64 / dt, (r.out_octets - po) as f64 / dt))
                }
                _ => None,
            };
            let (rx, tx) = match rate {
                Some((rx, tx)) => {
                    if r.oper_up {
                        rx_sum += rx;
                        tx_sum += tx;
                        have_rate = true;
                    }
                    (Reading::live(rx, Some("B/s"), SRC), Reading::live(tx, Some("B/s"), SRC))
                }
                None => (
                    Reading::unavailable(SRC, "first sample; rate needs two readings"),
                    Reading::unavailable(SRC, "first sample; rate needs two readings"),
                ),
            };
            adapters.push(Adapter {
                luid: format!("{:016X}", r.luid),
                index: r.index,
                alias: r.alias,
                description: r.description,
                kind: kind(r.if_type),
                mac: r.mac,
                connected: r.oper_up,
                link_speed_bps: if r.oper_up { r.link_speed } else { 0 },
                rx_bps: rx,
                tx_bps: tx,
                rx_total: r.in_octets,
                tx_total: r.out_octets,
            });
        }
        adapters.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.alias.cmp(&b.alias)));
        self.prev = next;
        self.prev_at = Some(now);
        let connected = adapters.iter().any(|a| a.connected);
        let (rx_bps, tx_bps) = if have_rate {
            (Reading::live(rx_sum, Some("B/s"), SRC), Reading::live(tx_sum, Some("B/s"), SRC))
        } else if !connected {
            (Reading::live(0.0, Some("B/s"), SRC).with_note("no adapter connected"), Reading::live(0.0, Some("B/s"), SRC).with_note("no adapter connected"))
        } else {
            (Reading::unavailable(SRC, "first sample"), Reading::unavailable(SRC, "first sample"))
        };
        NetworkSection { adapters, rx_bps, tx_bps, connected }
    }
}

impl Default for NetworkCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for NetworkCollector {
    fn id(&self) -> &'static str {
        "network"
    }
    fn tier(&self) -> Tier {
        Tier::Fast
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        let ok = read_interfaces().is_ok();
        vec![
            SensorCapability::new(
                "network.throughput",
                "Per-adapter throughput",
                "Network",
                if ok { DataStatus::Live } else { DataStatus::Error },
                SRC,
                None,
            ),
            SensorCapability::new(
                "network.perProcess",
                "Per-process bandwidth",
                "Network",
                if crate::win::is_elevated() { DataStatus::Unsupported } else { DataStatus::PermissionRequired },
                "ETW:Microsoft-Windows-Kernel-Network",
                Some("Requires administrator (ETW kernel network events). Not estimated."),
            ),
        ]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let rows = read_interfaces()?;
        let s = self.compute(rows, Instant::now());
        let mut metrics = Vec::new();
        if let (Some(rx), Some(tx)) = (s.rx_bps.value, s.tx_bps.value) {
            metrics.push(("network.rx".into(), rx));
            metrics.push(("network.tx".into(), tx));
        }
        for a in &s.adapters {
            if let (Some(rx), Some(tx)) = (a.rx_bps.value, a.tx_bps.value) {
                metrics.push((format!("network.adapter.{}.rx", a.luid), rx));
                metrics.push((format!("network.adapter.{}.tx", a.luid), tx));
            }
        }
        metrics.push(("network.connected".into(), if s.connected { 1.0 } else { 0.0 }));
        Ok(Snapshot { data: serde_json::to_value(s)?, metrics })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn row(luid: u64, inb: u64, outb: u64, up: bool) -> RawIf {
        RawIf {
            luid,
            index: 1,
            alias: format!("if{luid}"),
            description: String::new(),
            if_type: IF_TYPE_WIFI,
            mac: String::new(),
            hardware: true,
            filter: false,
            oper_up: up,
            link_speed: 1_000_000,
            in_octets: inb,
            out_octets: outb,
        }
    }

    #[test]
    fn computes_rates_and_skips_filters_and_resets() {
        let mut c = NetworkCollector::new();
        let t0 = Instant::now();
        let mut f = row(9, 0, 0, true);
        f.filter = true;
        let s = c.compute(vec![row(1, 1000, 500, true), f.clone()], t0);
        assert_eq!(s.adapters.len(), 1);
        assert_eq!(s.rx_bps.status, DataStatus::Unavailable);
        let s = c.compute(vec![row(1, 3000, 1500, true), f], t0 + Duration::from_secs(2));
        assert_eq!(s.rx_bps.value, Some(1000.0));
        assert_eq!(s.tx_bps.value, Some(500.0));
        // Counter reset → no rate, not a negative spike.
        let s = c.compute(vec![row(1, 10, 10, true)], t0 + Duration::from_secs(3));
        assert!(s.adapters[0].rx_bps.value.is_none());
    }

    #[test]
    fn disconnected_shows_zero_not_unknown() {
        let mut c = NetworkCollector::new();
        let s = c.compute(vec![row(1, 0, 0, false)], Instant::now());
        assert!(!s.connected);
        assert_eq!(s.rx_bps.value, Some(0.0));
    }
}
