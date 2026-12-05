//! Drives for the Storage page: volume capacity joined to its physical disk
//! (media, bus, health from the Storage WMI namespace) and BitLocker state
//! (Shell property System.Volume.BitLockerProtection, readable without admin).

use crate::disk::volumes;
use mp_core::Reading;
use serde::Serialize;
use std::collections::HashMap;
use wmi::{COMLibrary, Variant, WMIConnection};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub root: String,
    pub label: String,
    pub file_system: String,
    pub drive_type: String,
    pub total: u64,
    pub free: u64,
    pub used_percent: f64,
    pub model: Option<String>,
    pub media: Option<String>,
    pub bus: Option<String>,
    pub health: Reading<String>,
    pub smart: Reading<String>,
    pub bitlocker: Reading<String>,
}

fn s(r: &HashMap<String, Variant>, k: &str) -> Option<String> {
    match r.get(k)? {
        Variant::String(s) => Some(s.trim().to_string()),
        Variant::UI2(c) => Some(char::from_u32(*c as u32)?.to_string()),
        Variant::UI1(c) => Some((*c as char).to_string()),
        Variant::I2(c) => Some(char::from_u32(*c as u32)?.to_string()),
        _ => None,
    }
}

fn n(r: &HashMap<String, Variant>, k: &str) -> Option<f64> {
    match r.get(k)? {
        Variant::UI1(x) => Some(*x as f64),
        Variant::UI2(x) => Some(*x as f64),
        Variant::UI4(x) => Some(*x as f64),
        Variant::UI8(x) => Some(*x as f64),
        Variant::I2(x) => Some(*x as f64),
        Variant::I4(x) => Some(*x as f64),
        Variant::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn bitlocker(root: &str) -> Reading<String> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToInt32;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
    const SRC: &str = "Shell property System.Volume.BitLockerProtection";
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut key = PROPERTYKEY::default();
        if PSGetPropertyKeyFromName(&HSTRING::from("System.Volume.BitLockerProtection"), &mut key).is_err() {
            return Reading::unsupported(SRC, "Property not known to this Windows version");
        }
        let item: IShellItem2 = match SHCreateItemFromParsingName(&HSTRING::from(root), None) {
            Ok(i) => i,
            Err(e) => return Reading::error(SRC, e.to_string()),
        };
        let v = match item.GetProperty(&key) {
            Ok(pv) => PropVariantToInt32(&pv),
            Err(e) => return Reading::unsupported(SRC, format!("Not reported for this volume ({e})")),
        };
        match v {
            Ok(code) => {
                let text = match code {
                    1 => "On",
                    2 => "Off",
                    3 => "Encrypting",
                    4 => "Decrypting",
                    5 => "Suspended",
                    6 => "On (locked)",
                    0 => "Off or not available on this edition",
                    _ => "Unknown",
                };
                Reading::live(text.to_string(), None, SRC).with_note(format!("Shell reports code {code}"))
            }
            Err(_) => Reading::unsupported(SRC, "No BitLocker state reported for this volume"),
        }
    }
}

pub fn drives() -> Vec<DriveInfo> {
    let vols = volumes();
    // letter → disk number; disk number → physical disk row
    let mut letter_disk: HashMap<String, String> = HashMap::new();
    let mut disks: HashMap<String, HashMap<String, Variant>> = HashMap::new();
    let mut rel_denied = true;
    if let Ok(com) = COMLibrary::new() {
        if let Ok(c) = WMIConnection::with_namespace_path("ROOT\\Microsoft\\Windows\\Storage", com) {
            if let Ok(rows) = c.raw_query::<HashMap<String, Variant>>("SELECT DriveLetter, DiskNumber FROM MSFT_Partition") {
                for r in rows {
                    if let (Some(l), Some(d)) = (s(&r, "DriveLetter"), n(&r, "DiskNumber")) {
                        if !l.is_empty() && l != "\0" {
                            letter_disk.insert(l.to_ascii_uppercase(), (d as u32).to_string());
                        }
                    }
                }
            }
            if let Ok(rows) = c.raw_query::<HashMap<String, Variant>>("SELECT DeviceId, FriendlyName, MediaType, BusType, HealthStatus FROM MSFT_PhysicalDisk") {
                for r in rows {
                    if let Some(id) = s(&r, "DeviceId") {
                        disks.insert(id, r);
                    }
                }
            }
            rel_denied = c.raw_query::<HashMap<String, Variant>>("SELECT DeviceId FROM MSFT_StorageReliabilityCounter").is_err();
        }
    }
    vols.into_iter()
        .map(|v| {
            let letter = v.root[..1].to_ascii_uppercase();
            let disk = letter_disk.get(&letter).and_then(|d| disks.get(d));
            let bus = disk.and_then(|d| n(d, "BusType")).map(|b| crate::inventory::bus_type(b).to_string());
            let media = disk.and_then(|d| n(d, "MediaType")).map(|m| crate::inventory::media_type(m, bus.as_deref().unwrap_or("")).to_string());
            const PD: &str = "WMI:MSFT_PhysicalDisk.HealthStatus";
            DriveInfo {
                health: match disk.and_then(|d| n(d, "HealthStatus")) {
                    Some(h) => Reading::live(crate::inventory::health(h).to_string(), None, PD),
                    None => Reading::unavailable(PD, "No physical disk matched this volume"),
                },
                smart: if rel_denied {
                    Reading::permission_required("WMI:MSFT_StorageReliabilityCounter", "SMART / wear counters require administrator")
                } else {
                    Reading::live("Readable".to_string(), None, "WMI:MSFT_StorageReliabilityCounter").with_note("See Hardware → Inventory → Storage for counters")
                },
                model: disk.and_then(|d| s(d, "FriendlyName")),
                bitlocker: bitlocker(&v.root),
                media,
                bus,
                root: v.root,
                label: v.label,
                file_system: v.file_system,
                drive_type: v.drive_type.to_string(),
                total: v.total,
                free: v.free,
                used_percent: v.used_percent,
            }
        })
        .collect()
}
