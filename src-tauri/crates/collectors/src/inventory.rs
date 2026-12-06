//! Hardware inventory, gathered on demand (not on the live scheduler).
//! Sources: WMI (CIMV2, Storage, WMI namespaces), DXGI, QueryDisplayConfig.

use crate::gpu::{adapters, AdapterInfo};
use crate::win::from_wide_buf;
use mp_core::Reading;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use wmi::{COMLibrary, Variant, WMIConnection};

type Row = HashMap<String, Variant>;

fn s(r: &Row, k: &str) -> Option<String> {
    match r.get(k)? {
        Variant::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Variant::Array(a) => {
            // WmiMonitorID returns names as arrays of u16 code units.
            let units: Vec<u16> = a
                .iter()
                .filter_map(|v| match v {
                    Variant::UI2(x) => Some(*x),
                    Variant::UI1(x) => Some(*x as u16),
                    Variant::I4(x) => Some(*x as u16),
                    _ => None,
                })
                .take_while(|c| *c != 0)
                .collect();
            Some(String::from_utf16_lossy(&units)).filter(|s| !s.is_empty())
        }
        _ => None,
    }
}

fn n(r: &Row, k: &str) -> Option<f64> {
    match r.get(k)? {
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
        Variant::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Variant::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// WMI datetime "20240115000000.000000+000" → "2024-01-15".
fn wmi_date(r: &Row, k: &str) -> Option<String> {
    let v = s(r, k)?;
    (v.len() >= 8).then(|| format!("{}-{}-{}", &v[0..4], &v[4..6], &v[6..8]))
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub cores: Option<u32>,
    pub threads: Option<u32>,
    pub base_mhz: Option<u32>,
    pub l2_kb: Option<u32>,
    pub l3_kb: Option<u32>,
    pub socket: Option<String>,
    pub virtualization: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub luid: Option<String>,
    pub dedicated_vram: Option<u64>,
    pub shared_memory: Option<u64>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BoardInfo {
    pub system_manufacturer: Option<String>,
    pub system_model: Option<String>,
    pub board_manufacturer: Option<String>,
    pub board_product: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryModule {
    pub slot: Option<String>,
    pub bank: Option<String>,
    pub capacity: Option<u64>,
    pub speed_mts: Option<u32>,
    pub configured_speed_mts: Option<u32>,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
    pub kind: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDevice {
    pub model: Option<String>,
    pub bus: String,
    pub media: String,
    pub size: Option<u64>,
    pub health: String,
    pub firmware: Option<String>,
    /// SMART-style counters (temperature, wear) need admin via MSFT_StorageReliabilityCounter.
    pub reliability: Reading<BTreeMap<String, f64>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub refresh_hz: Option<f64>,
    pub hdr_supported: Option<bool>,
    pub hdr_enabled: Option<bool>,
    pub bits_per_channel: Option<u32>,
    pub connection: String,
    /// The GPU this display is physically wired to, in the GPU collector's LUID format.
    pub adapter_luid: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceClass {
    pub class: String,
    pub devices: Vec<PnpDevice>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PnpDevice {
    pub name: String,
    pub manufacturer: Option<String>,
    pub status: Option<String>,
    pub problem: bool,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    pub caption: Option<String>,
    pub version: Option<String>,
    pub build: Option<String>,
    pub install_date: Option<String>,
    pub last_boot: Option<String>,
    pub architecture: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub collected_at: i64,
    pub os: Reading<OsInfo>,
    pub cpu: Reading<CpuInfo>,
    pub gpus: Reading<Vec<GpuInfo>>,
    pub board: Reading<BoardInfo>,
    pub memory: Reading<Vec<MemoryModule>>,
    pub storage: Reading<Vec<StorageDevice>>,
    pub displays: Reading<Vec<DisplayInfo>>,
    pub peripherals: Reading<Vec<DeviceClass>>,
}

fn q(conn: &WMIConnection, query: &str) -> Result<Vec<Row>, String> {
    conn.raw_query(query).map_err(|e| e.to_string())
}

fn wmi_reading<T>(res: Result<T, String>, src: &str) -> Reading<T> {
    match res {
        Ok(v) => Reading::live(v, None, src),
        Err(e) if e.contains("0x80041003") || e.to_ascii_lowercase().contains("access") => {
            Reading::permission_required(src, "Requires administrator")
        }
        Err(e) => Reading::error(src, e),
    }
}

fn mem_type(code: f64) -> &'static str {
    match code as u32 {
        20 => "DDR",
        21 => "DDR2",
        24 => "DDR3",
        26 => "DDR4",
        27 => "LPDDR",
        28 => "LPDDR2",
        29 => "LPDDR3",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => "Unknown",
    }
}

pub(crate) fn bus_type(code: f64) -> &'static str {
    match code as u32 {
        1 => "SCSI",
        3 => "ATA",
        7 => "USB",
        8 => "RAID",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        17 => "NVMe",
        _ => "Other",
    }
}

pub(crate) fn media_type(code: f64, bus: &str) -> &'static str {
    match code as u32 {
        3 => "HDD",
        4 if bus == "NVMe" => "NVMe SSD",
        4 => "SSD",
        5 => "SCM",
        _ if bus == "NVMe" => "NVMe SSD",
        _ => "Unspecified",
    }
}

pub(crate) fn health(code: f64) -> &'static str {
    match code as u32 {
        0 => "Healthy",
        1 => "Warning",
        2 => "Unhealthy",
        _ => "Unknown",
    }
}

pub fn collect() -> Inventory {
    let now = mp_core::now_ms();
    let com = match COMLibrary::new() {
        Ok(c) => c,
        Err(e) => {
            let err = format!("COM init failed: {e}");
            return Inventory {
                collected_at: now,
                os: Reading::error("WMI", err.clone()),
                cpu: Reading::error("WMI", err.clone()),
                gpus: Reading::error("WMI", err.clone()),
                board: Reading::error("WMI", err.clone()),
                memory: Reading::error("WMI", err.clone()),
                storage: Reading::error("WMI", err.clone()),
                displays: displays(),
                peripherals: Reading::error("WMI", err),
            };
        }
    };
    let cim = WMIConnection::new(com);
    let storage_ns = WMIConnection::with_namespace_path("ROOT\\Microsoft\\Windows\\Storage", com);

    let cim_err = |e: &wmi::WMIError| format!("WMI connect failed: {e}");

    let os = match &cim {
        Ok(c) => wmi_reading(
            q(c, "SELECT Caption, Version, BuildNumber, InstallDate, LastBootUpTime, OSArchitecture FROM Win32_OperatingSystem").map(|rows| {
                let r = rows.first().cloned().unwrap_or_default();
                OsInfo {
                    caption: s(&r, "Caption"),
                    version: s(&r, "Version"),
                    build: s(&r, "BuildNumber"),
                    install_date: wmi_date(&r, "InstallDate"),
                    last_boot: s(&r, "LastBootUpTime"),
                    architecture: s(&r, "OSArchitecture"),
                }
            }),
            "WMI:Win32_OperatingSystem",
        ),
        Err(e) => Reading::error("WMI", cim_err(e)),
    };

    let cpu = match &cim {
        Ok(c) => wmi_reading(
            q(c, "SELECT Name, Manufacturer, NumberOfCores, NumberOfLogicalProcessors, MaxClockSpeed, L2CacheSize, L3CacheSize, SocketDesignation, VirtualizationFirmwareEnabled FROM Win32_Processor").map(|rows| {
                let r = rows.first().cloned().unwrap_or_default();
                CpuInfo {
                    name: s(&r, "Name"),
                    manufacturer: s(&r, "Manufacturer"),
                    cores: n(&r, "NumberOfCores").map(|v| v as u32),
                    threads: n(&r, "NumberOfLogicalProcessors").map(|v| v as u32),
                    base_mhz: n(&r, "MaxClockSpeed").map(|v| v as u32),
                    l2_kb: n(&r, "L2CacheSize").map(|v| v as u32),
                    l3_kb: n(&r, "L3CacheSize").map(|v| v as u32),
                    socket: s(&r, "SocketDesignation"),
                    virtualization: n(&r, "VirtualizationFirmwareEnabled").map(|v| v != 0.0),
                }
            }),
            "WMI:Win32_Processor",
        ),
        Err(e) => Reading::error("WMI", cim_err(e)),
    };

    // Win32_VideoController can take >10 s on some PCs, so GPU details come from
    // DXGI plus the display-adapter driver keys in the registry instead.
    let gpus = Reading::live(gpu_info(&adapters()), None, "DXGI + registry (display adapter class key)");

    let board = match &cim {
        Ok(c) => {
            let cs = q(c, "SELECT Manufacturer, Model FROM Win32_ComputerSystem");
            let bb = q(c, "SELECT Manufacturer, Product FROM Win32_BaseBoard");
            let bios = q(c, "SELECT Manufacturer, SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS");
            wmi_reading(
                cs.and_then(|cs| Ok((cs, bb?, bios?))).map(|(cs, bb, bios)| {
                    let cs = cs.first().cloned().unwrap_or_default();
                    let bb = bb.first().cloned().unwrap_or_default();
                    let bi = bios.first().cloned().unwrap_or_default();
                    BoardInfo {
                        system_manufacturer: s(&cs, "Manufacturer"),
                        system_model: s(&cs, "Model"),
                        board_manufacturer: s(&bb, "Manufacturer"),
                        board_product: s(&bb, "Product"),
                        bios_vendor: s(&bi, "Manufacturer"),
                        bios_version: s(&bi, "SMBIOSBIOSVersion"),
                        bios_date: wmi_date(&bi, "ReleaseDate"),
                    }
                }),
                "WMI:Win32_ComputerSystem + Win32_BaseBoard + Win32_BIOS",
            )
        }
        Err(e) => Reading::error("WMI", cim_err(e)),
    };

    let memory = match &cim {
        Ok(c) => wmi_reading(
            q(c, "SELECT BankLabel, DeviceLocator, Capacity, Speed, ConfiguredClockSpeed, Manufacturer, PartNumber, SMBIOSMemoryType FROM Win32_PhysicalMemory").map(|rows| {
                rows.iter()
                    .map(|r| MemoryModule {
                        slot: s(r, "DeviceLocator"),
                        bank: s(r, "BankLabel"),
                        capacity: n(r, "Capacity").map(|v| v as u64),
                        speed_mts: n(r, "Speed").map(|v| v as u32),
                        configured_speed_mts: n(r, "ConfiguredClockSpeed").map(|v| v as u32),
                        manufacturer: s(r, "Manufacturer"),
                        part_number: s(r, "PartNumber"),
                        kind: n(r, "SMBIOSMemoryType").map(|v| mem_type(v).to_string()),
                    })
                    .collect()
            }),
            "WMI:Win32_PhysicalMemory",
        ),
        Err(e) => Reading::error("WMI", cim_err(e)),
    };

    let storage = match &storage_ns {
        Ok(c) => {
            let rel = q(c, "SELECT DeviceId, Temperature, Wear, ReadErrorsTotal, WriteErrorsTotal, PowerOnHours FROM MSFT_StorageReliabilityCounter");
            wmi_reading(
                q(c, "SELECT DeviceId, FriendlyName, MediaType, BusType, Size, HealthStatus, FirmwareVersion FROM MSFT_PhysicalDisk").map(|rows| {
                    rows.iter()
                        .map(|r| {
                            let bus = bus_type(n(r, "BusType").unwrap_or(0.0));
                            let id = s(r, "DeviceId");
                            let reliability = match &rel {
                                Ok(rr) => {
                                    let mut m = BTreeMap::new();
                                    if let Some(x) = rr.iter().find(|x| s(x, "DeviceId") == id) {
                                        for k in ["Temperature", "Wear", "ReadErrorsTotal", "WriteErrorsTotal", "PowerOnHours"] {
                                            if let Some(v) = n(x, k) {
                                                m.insert(k.to_string(), v);
                                            }
                                        }
                                    }
                                    if m.is_empty() {
                                        Reading::unsupported("WMI:MSFT_StorageReliabilityCounter", "Drive reports no reliability counters")
                                    } else {
                                        Reading::live(m, None, "WMI:MSFT_StorageReliabilityCounter")
                                    }
                                }
                                Err(_) => Reading::permission_required(
                                    "WMI:MSFT_StorageReliabilityCounter",
                                    "Requires administrator (SMART/reliability counters)",
                                ),
                            };
                            StorageDevice {
                                model: s(r, "FriendlyName"),
                                media: media_type(n(r, "MediaType").unwrap_or(0.0), bus).to_string(),
                                bus: bus.to_string(),
                                size: n(r, "Size").map(|v| v as u64),
                                health: health(n(r, "HealthStatus").unwrap_or(99.0)).to_string(),
                                firmware: s(r, "FirmwareVersion"),
                                reliability,
                            }
                        })
                        .collect()
                }),
                "WMI:root\\Microsoft\\Windows\\Storage MSFT_PhysicalDisk",
            )
        }
        Err(e) => Reading::error("WMI:Storage", format!("{e}")),
    };

    Inventory { collected_at: now, os, cpu, gpus, board, memory, storage, displays: displays(), peripherals: peripherals() }
}

const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

fn gpu_info(dx: &[AdapterInfo]) -> Vec<GpuInfo> {
    use crate::win::reg_string;
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let mut keys = Vec::new();
    for i in 0..32 {
        let k = format!(r"{DISPLAY_CLASS}\{i:04}");
        if let Some(desc) = reg_string(HKEY_LOCAL_MACHINE, &k, "DriverDesc") {
            keys.push((desc, k));
        }
    }
    dx.iter()
        .map(|a| {
            let key = keys.iter().find(|(d, _)| d == &a.name).map(|(_, k)| k.clone());
            let get = |v: &str| key.as_ref().and_then(|k| reg_string(HKEY_LOCAL_MACHINE, k, v));
            // DriverDate is stored as "M-D-YYYY".
            let date = get("DriverDate").and_then(|d| {
                let p: Vec<&str> = d.split('-').collect();
                (p.len() == 3).then(|| format!("{}-{:0>2}-{:0>2}", p[2], p[0], p[1]))
            });
            GpuInfo {
                name: a.name.clone(),
                vendor: a.vendor.to_string(),
                luid: Some(a.luid.clone()),
                dedicated_vram: Some(a.dedicated_total),
                shared_memory: Some(a.shared_total),
                driver_version: get("DriverVersion"),
                driver_date: date,
            }
        })
        .collect()
}

/// Present PnP devices grouped by class. Names come from the device's `Enum`
/// registry key, not from SetupDi/WMI property queries: those wake a sleeping
/// Optimus dGPU and take ~5 s per property on this kind of laptop.
pub fn peripherals() -> Reading<Vec<DeviceClass>> {
    use crate::win::reg_string;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    const SRC: &str = "SetupDi enumeration + registry Enum keys";
    const DIGCF_PRESENT_: u32 = 0x2;
    const DIGCF_ALLCLASSES_: u32 = 0x4;
    const DN_HAS_PROBLEM_: u32 = 0x400;

    // "@oem29.inf,%nvidia_dev%;NVIDIA GeForce RTX 4060" ? "NVIDIA GeForce RTX 4060"
    fn clean(s: String) -> String {
        match s.rsplit_once(';') {
            Some((_, name)) if s.starts_with('@') => name.to_string(),
            _ => s,
        }
    }

    unsafe {
        let set = SetupDiGetClassDevsW(std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT_ | DIGCF_ALLCLASSES_);
        if set as isize == -1 {
            return Reading::error(SRC, "SetupDiGetClassDevs failed");
        }
        let mut by: BTreeMap<String, Vec<PnpDevice>> = BTreeMap::new();
        let mut class_names: HashMap<[u8; 16], String> = HashMap::new();
        let mut i = 0;
        loop {
            let mut d: SP_DEVINFO_DATA = std::mem::zeroed();
            d.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, i, &mut d) == 0 {
                break;
            }
            i += 1;
            let mut idbuf = [0u16; 400];
            if CM_Get_Device_IDW(d.DevInst, idbuf.as_mut_ptr(), idbuf.len() as u32, 0) != 0 {
                continue;
            }
            let key = format!(r"SYSTEM\CurrentControlSet\Enum\{}", from_wide_buf(&idbuf));
            let name = reg_string(HKEY_LOCAL_MACHINE, &key, "FriendlyName")
                .or_else(|| reg_string(HKEY_LOCAL_MACHINE, &key, "DeviceDesc"))
                .map(clean)
                .unwrap_or_else(|| "(unnamed device)".into());
            let manufacturer = reg_string(HKEY_LOCAL_MACHINE, &key, "Mfg").map(clean);
            let gkey: [u8; 16] = std::mem::transmute(d.ClassGuid);
            let class = class_names
                .entry(gkey)
                .or_insert_with(|| {
                    let mut cb = [0u16; 64];
                    let mut req = 0u32;
                    if SetupDiClassNameFromGuidW(&d.ClassGuid, cb.as_mut_ptr(), cb.len() as u32, &mut req) != 0 {
                        from_wide_buf(&cb)
                    } else {
                        "Other".into()
                    }
                })
                .clone();
            let (mut status, mut problem) = (0u32, 0u32);
            let has_problem = CM_Get_DevNode_Status(&mut status, &mut problem, d.DevInst, 0) == 0 && status & DN_HAS_PROBLEM_ != 0;
            by.entry(if class.is_empty() { "Other".into() } else { class }).or_default().push(PnpDevice {
                name,
                manufacturer,
                status: Some(if has_problem { format!("Problem (code {problem})") } else { "OK".into() }),
                problem: has_problem,
            });
        }
        SetupDiDestroyDeviceInfoList(set);
        Reading::live(
            by.into_iter()
                .map(|(class, mut devices)| {
                    devices.sort_by(|a, b| a.name.cmp(&b.name));
                    DeviceClass { class, devices }
                })
                .collect(),
            None,
            SRC,
        )
    }
}
/// Active displays with resolution, refresh rate and HDR state (QueryDisplayConfig).
pub fn displays() -> Reading<Vec<DisplayInfo>> {
    use windows_sys::Win32::Devices::Display::*;
    const SRC: &str = "Win32:QueryDisplayConfig";
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return Reading::error(SRC, "GetDisplayConfigBufferSizes failed");
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); np as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return Reading::error(SRC, "QueryDisplayConfig failed");
        }
        paths.truncate(np as usize);
        let mut out = Vec::new();
        for p in &paths {
            let mut name: DISPLAYCONFIG_TARGET_DEVICE_NAME = std::mem::zeroed();
            name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            name.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            name.header.adapterId = p.targetInfo.adapterId;
            name.header.id = p.targetInfo.id;
            let friendly = if DisplayConfigGetDeviceInfo(&mut name.header) == 0 {
                from_wide_buf(&name.monitorFriendlyDeviceName)
            } else {
                String::new()
            };
            let connection = match name.outputTechnology {
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED => "Internal",
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => "DisplayPort",
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => "Miracast",
                _ => "Other",
            };

            let mut adv: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = std::mem::zeroed();
            adv.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            adv.header.size = std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            adv.header.adapterId = p.targetInfo.adapterId;
            adv.header.id = p.targetInfo.id;
            let (hdr_s, hdr_e, bpc) = if DisplayConfigGetDeviceInfo(&mut adv.header) == 0 {
                let v = adv.Anonymous.value;
                (Some(v & 1 != 0), Some(v & 2 != 0), Some(adv.bitsPerColorChannel))
            } else {
                (None, None, None)
            };

            let rr = p.targetInfo.refreshRate;
            let refresh = (rr.Denominator != 0).then(|| (rr.Numerator as f64 / rr.Denominator as f64 * 100.0).round() / 100.0);
            let idx = p.sourceInfo.Anonymous.modeInfoIdx as usize;
            let (w, h) = match modes.get(idx) {
                Some(m) if m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE => {
                    let sm = m.Anonymous.sourceMode;
                    (Some(sm.width), Some(sm.height))
                }
                _ => (None, None),
            };
            out.push(DisplayInfo {
                name: if !friendly.is_empty() {
                    friendly
                } else if connection == "Internal" {
                    "Built-in display".to_string()
                } else {
                    format!("Display {}", out.len() + 1)
                },
                width: w,
                height: h,
                refresh_hz: refresh,
                hdr_supported: hdr_s,
                hdr_enabled: hdr_e,
                bits_per_channel: bpc,
                connection: connection.into(),
                adapter_luid: format!("luid_0x{:08X}_0x{:08X}", p.targetInfo.adapterId.HighPart as u32, p.targetInfo.adapterId.LowPart),
            });
        }
        Reading::live(out, None, SRC)
    }
}
