//! Physical disk activity (PDH) and volume capacity (GetDiskFreeSpaceExW).

use crate::pdh::CounterSet;
use crate::win::{from_wide_buf, wide};
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use std::collections::BTreeMap;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{GetErrorMode, SetErrorMode};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE};

const IDLE: &str = r"\PhysicalDisk(*)\% Idle Time";
const READ: &str = r"\PhysicalDisk(*)\Disk Read Bytes/sec";
const WRITE: &str = r"\PhysicalDisk(*)\Disk Write Bytes/sec";
const QUEUE: &str = r"\PhysicalDisk(*)\Current Disk Queue Length";
const LATENCY: &str = r"\PhysicalDisk(*)\Avg. Disk sec/Transfer";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskActivity {
    pub instance: String,
    pub active_percent: f64,
    pub read_bps: f64,
    pub write_bps: f64,
    pub queue: f64,
    pub latency_ms: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub root: String,
    pub label: String,
    pub file_system: String,
    pub drive_type: &'static str,
    pub total: u64,
    pub free: u64,
    pub used_percent: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSection {
    pub disks: Reading<Vec<PhysicalDiskActivity>>,
    pub total_read_bps: Reading<f64>,
    pub total_write_bps: Reading<f64>,
    pub max_active_percent: Reading<f64>,
    pub volumes: Reading<Vec<Volume>>,
}

pub struct DiskCollector {
    set: Option<CounterSet>,
}

impl DiskCollector {
    pub fn new() -> Self {
        Self { set: CounterSet::new(&[IDLE, READ, WRITE, QUEUE, LATENCY]).ok() }
    }
}

impl Default for DiskCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn drive_type_name(t: u32) -> &'static str {
    match t {
        DRIVE_FIXED => "fixed",
        DRIVE_REMOVABLE => "removable",
        DRIVE_REMOTE => "network",
        DRIVE_CDROM => "optical",
        DRIVE_RAMDISK => "ramdisk",
        _ => "unknown",
    }
}

/// Lists mounted drive letters with capacity. Network drives are skipped here
/// because a disconnected share can block for many seconds (see LIMITATIONS.md).
pub fn volumes() -> Vec<Volume> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    // Suppress "insert a disk" dialogs for empty card readers / optical drives.
    let old = unsafe { GetErrorMode() };
    unsafe { SetErrorMode(old | 0x0001 | 0x8000) };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        let dt = unsafe { GetDriveTypeW(w.as_ptr()) };
        if dt == DRIVE_REMOTE || dt == DRIVE_CDROM {
            continue;
        }
        let mut label = [0u16; 261];
        let mut fs = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        };
        if ok == 0 {
            continue; // no media
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
            continue;
        }
        let used_percent = if total > 0 { (total - free) as f64 / total as f64 * 100.0 } else { 0.0 };
        out.push(Volume {
            root,
            label: from_wide_buf(&label),
            file_system: from_wide_buf(&fs),
            drive_type: drive_type_name(dt),
            total,
            free,
            used_percent,
        });
    }
    unsafe { SetErrorMode(old) };
    out
}

impl Collector for DiskCollector {
    fn id(&self) -> &'static str {
        "disk"
    }
    fn tier(&self) -> Tier {
        Tier::Medium
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        let ok = self.set.as_ref().map(|s| s.available(0)).unwrap_or(false);
        vec![
            SensorCapability::new(
                "disk.activity",
                "Disk activity, throughput, queue",
                "Storage",
                if ok { DataStatus::Live } else { DataStatus::Unsupported },
                "PDH:\\PhysicalDisk(*)\\*",
                None,
            ),
            SensorCapability::new("disk.capacity", "Volume capacity", "Storage", DataStatus::Live, "Win32:GetDiskFreeSpaceExW", None),
        ]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let mut metrics = Vec::new();
        let vols = volumes();
        for v in &vols {
            metrics.push((format!("disk.volume.{}.usedPercent", &v.root[..1]), v.used_percent));
        }

        let collected = self.set.as_mut().map(|s| s.collect().is_ok()).unwrap_or(false);
        let (disks, rd, wr, mx) = match self.set.as_ref() {
            Some(set) if collected => {
                let mut map: BTreeMap<String, PhysicalDiskActivity> = BTreeMap::new();
                let mut fill = |slot: usize, f: &dyn Fn(&mut PhysicalDiskActivity, f64)| {
                    for (name, v) in set.array(slot).unwrap_or_default() {
                        if name == "_Total" {
                            continue;
                        }
                        let e = map.entry(name.clone()).or_insert_with(|| PhysicalDiskActivity {
                            instance: name,
                            active_percent: 0.0,
                            read_bps: 0.0,
                            write_bps: 0.0,
                            queue: 0.0,
                            latency_ms: 0.0,
                        });
                        f(e, v);
                    }
                };
                fill(0, &|e, v| e.active_percent = (100.0 - v).clamp(0.0, 100.0));
                fill(1, &|e, v| e.read_bps = v);
                fill(2, &|e, v| e.write_bps = v);
                fill(3, &|e, v| e.queue = v);
                fill(4, &|e, v| e.latency_ms = v * 1000.0);
                let list: Vec<_> = map.into_values().collect();
                let rd: f64 = list.iter().map(|d| d.read_bps).sum();
                let wr: f64 = list.iter().map(|d| d.write_bps).sum();
                let mx = list.iter().map(|d| d.active_percent).fold(0.0, f64::max);
                metrics.push(("disk.read".into(), rd));
                metrics.push(("disk.write".into(), wr));
                metrics.push(("disk.active".into(), mx));
                let src = "PDH:\\PhysicalDisk(*)";
                (
                    Reading::live(list, None, src),
                    Reading::live(rd, Some("B/s"), format!("PDH:{READ}")),
                    Reading::live(wr, Some("B/s"), format!("PDH:{WRITE}")),
                    Reading::live(mx, Some("%"), format!("PDH:{IDLE}")),
                )
            }
            _ => (
                Reading::unsupported("PDH:\\PhysicalDisk(*)", "PhysicalDisk counters not available"),
                Reading::unsupported(format!("PDH:{READ}"), "not available"),
                Reading::unsupported(format!("PDH:{WRITE}"), "not available"),
                Reading::unsupported(format!("PDH:{IDLE}"), "not available"),
            ),
        };
        let s = DiskSection {
            disks,
            total_read_bps: rd,
            total_write_bps: wr,
            max_active_percent: mx,
            volumes: Reading::live(vols, None, "Win32:GetDiskFreeSpaceExW"),
        };
        Ok(Snapshot { data: serde_json::to_value(s)?, metrics })
    }
}
