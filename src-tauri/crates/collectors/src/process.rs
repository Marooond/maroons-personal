//! Process list: one `NtQuerySystemInformation(SystemProcessInformation)` call
//! per sample (documented in winternl.h; full x64 field layout as in the
//! Windows SDK / phnt). Per-process details that need a handle (path, user,
//! elevation, critical flag) are looked up once per (pid, create time) and cached,
//! so PID reuse never mixes two processes up.

use crate::win::{from_wide_buf, wide};
use crate::{Collector, SensorCapability, Snapshot, Tier};
use mp_core::{DataStatus, Reading};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::Instant;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows_sys::Win32::Security::{GetTokenInformation, LookupAccountSidW, TokenElevation, TokenUser, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Threading::{
    GetPriorityClass, IsProcessCritical, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER};

const SRC: &str = "NtQuerySystemInformation(SystemProcessInformation)";
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret_len: *mut u32) -> i32;
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

/// SYSTEM_PROCESS_INFORMATION (x64, 0x100 bytes before the thread array).
#[repr(C)]
struct Spi {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

const _: () = assert!(std::mem::size_of::<Spi>() == 0x100);

#[derive(Clone, Debug)]
pub struct RawProc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub create_time: u64,
    pub cpu_time_100ns: u64,
    pub threads: u32,
    pub handles: u32,
    pub session: u32,
    pub working_set: u64,
    /// Private working set (Task Manager's "Memory" column).
    pub private_ws: u64,
    pub private_bytes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
    pub base_priority: i32,
}

/// One snapshot of every process on the system.
pub fn snapshot() -> anyhow::Result<Vec<RawProc>> {
    let mut size: usize = 1 << 20;
    let buf = loop {
        let mut buf: Vec<u64> = vec![0; size / 8];
        let mut ret: u32 = 0;
        let st = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut ret) };
        if st == STATUS_INFO_LENGTH_MISMATCH {
            size = ret as usize + (256 << 10);
            continue;
        }
        if st < 0 {
            anyhow::bail!("NtQuerySystemInformation failed: 0x{:08X}", st as u32);
        }
        break buf;
    };
    let mut out = Vec::with_capacity(512);
    let base = buf.as_ptr() as *const u8;
    let mut off = 0usize;
    loop {
        let p = unsafe { &*(base.add(off) as *const Spi) };
        let pid = p.unique_process_id as u32;
        let name = if p.image_name.buffer.is_null() || p.image_name.length == 0 {
            if pid == 0 { "System Idle Process".to_string() } else { "System".to_string() }
        } else {
            let s = unsafe { std::slice::from_raw_parts(p.image_name.buffer, p.image_name.length as usize / 2) };
            String::from_utf16_lossy(s)
        };
        out.push(RawProc {
            pid,
            ppid: p.inherited_from_unique_process_id as u32,
            name,
            create_time: p.create_time as u64,
            cpu_time_100ns: (p.user_time + p.kernel_time) as u64,
            threads: p.number_of_threads,
            handles: p.handle_count,
            session: p.session_id,
            working_set: p.working_set_size as u64,
            private_ws: p.working_set_private_size.max(0) as u64,
            private_bytes: p.pagefile_usage as u64,
            read_bytes: p.read_transfer_count as u64,
            write_bytes: p.write_transfer_count as u64,
            other_bytes: p.other_transfer_count as u64,
            base_priority: p.base_priority,
        });
        if p.next_entry_offset == 0 {
            break;
        }
        off += p.next_entry_offset as usize;
    }
    Ok(out)
}

/// Process key that survives PID reuse.
pub fn key(pid: u32, create_time: u64) -> String {
    format!("{pid}:{create_time}")
}

/// PIDs that own a visible, unowned, titled top-level window ("apps").
pub fn window_owners() -> HashSet<u32> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let set = &mut *(lp as *mut HashSet<u32>);
        if IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() && GetWindowTextLengthW(hwnd) > 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            set.insert(pid);
        }
        1
    }
    let mut set: HashSet<u32> = HashSet::new();
    unsafe { EnumWindows(Some(cb), &mut set as *mut _ as LPARAM) };
    set
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcExtra {
    pub exe: Option<String>,
    pub user: Option<String>,
    pub elevated: Option<bool>,
    pub critical: Option<bool>,
    /// True when Windows refused a limited-information handle (protected process).
    pub access_denied: bool,
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn open_limited(pid: u32) -> Option<HANDLE> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!h.is_null()).then_some(h)
}

pub fn exe_path(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    (unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) } != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Full program path of a process, when Windows allows a limited-information handle.
pub fn exe_of(pid: u32) -> Option<String> {
    let h = Handle(open_limited(pid)?);
    exe_path(h.0)
}

fn token_info(h: HANDLE, users: &mut HashMap<Vec<u8>, String>) -> (Option<String>, Option<bool>) {
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(h, TOKEN_QUERY, &mut tok) == 0 {
            return (None, None);
        }
        let tok = Handle(tok);
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let elevated = (GetTokenInformation(tok.0, TokenElevation, (&mut elev as *mut TOKEN_ELEVATION).cast(), 4, &mut len) != 0)
            .then_some(elev.TokenIsElevated != 0);
        let mut buf = [0u64; 64];
        let user = if GetTokenInformation(tok.0, TokenUser, buf.as_mut_ptr().cast(), 512, &mut len) != 0 {
            let tu = &*(buf.as_ptr() as *const TOKEN_USER);
            let sid = tu.User.Sid;
            // Cache by raw SID bytes (first 68 bytes cover any SID).
            let sid_bytes = std::slice::from_raw_parts(sid as *const u8, 68).to_vec();
            if let Some(u) = users.get(&sid_bytes) {
                Some(u.clone())
            } else {
                let mut name = [0u16; 256];
                let mut dom = [0u16; 256];
                let (mut nl, mut dl) = (256u32, 256u32);
                let mut use_ = 0;
                let r = (LookupAccountSidW(std::ptr::null(), sid, name.as_mut_ptr(), &mut nl, dom.as_mut_ptr(), &mut dl, &mut use_) != 0).then(|| {
                    let d = from_wide_buf(&dom);
                    let n = from_wide_buf(&name);
                    if d.is_empty() { n } else { format!("{d}\\{n}") }
                });
                if let Some(u) = &r {
                    users.insert(sid_bytes, u.clone());
                }
                r
            }
        } else {
            None
        };
        (user, elevated)
    }
}

pub fn extra(pid: u32, users: &mut HashMap<Vec<u8>, String>) -> ProcExtra {
    if pid == 0 || pid == 4 {
        return ProcExtra { critical: Some(true), access_denied: true, ..Default::default() };
    }
    let Some(h) = open_limited(pid) else {
        return ProcExtra { access_denied: true, ..Default::default() };
    };
    let h = Handle(h);
    let (user, elevated) = token_info(h.0, users);
    let mut crit: BOOL = 0;
    let critical = (unsafe { IsProcessCritical(h.0, &mut crit) } != 0).then_some(crit != 0);
    ProcExtra { exe: exe_path(h.0), user, elevated, critical, access_denied: false }
}

pub fn priority_name(class: u32) -> &'static str {
    match class {
        0x40 => "idle",
        0x4000 => "below_normal",
        0x20 => "normal",
        0x8000 => "above_normal",
        0x80 => "high",
        0x100 => "realtime",
        _ => "unknown",
    }
}

pub fn priority_of(pid: u32) -> Option<&'static str> {
    let h = Handle(open_limited(pid)?);
    let c = unsafe { GetPriorityClass(h.0) };
    (c != 0).then(|| priority_name(c))
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProcRow {
    pub key: String,
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    /// FILETIME as a string (exceeds JS safe integers).
    pub create_time: String,
    pub threads: u32,
    pub handles: u32,
    pub session: u32,
    pub cpu: Option<f64>,
    pub working_set: u64,
    /// Private working set (Task Manager's "Memory" column).
    pub private_ws: u64,
    pub private_bytes: u64,
    pub io_read_bps: Option<f64>,
    pub io_write_bps: Option<f64>,
    pub gpu: Option<f64>,
    pub exe: Option<String>,
    pub user: Option<String>,
    pub elevated: Option<bool>,
    pub critical: Option<bool>,
    pub access_denied: bool,
    pub has_window: bool,
    pub is_windows: bool,
    pub mine: bool,
    pub protected_reason: Option<String>,
    #[serde(skip)]
    pub create_time_raw: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSection {
    pub processes: Reading<Vec<ProcRow>>,
    pub current_user: Option<String>,
    pub self_pid: u32,
    /// Processes grouped into apps (Right Now / Memory).
    pub apps: Vec<crate::activity::AppGroup>,
    pub headline: crate::activity::Headline,
    /// What started, spiked or stopped in the last 60 s (newest first).
    pub changes: Vec<crate::activity::Change>,
    pub watching_since: Option<u64>,
    /// Physical memory in use (total − available), the base for "% of in-use memory".
    pub in_use: Option<u64>,
}

/// Groups rows into apps; FileDescription lookups are cached per exe path.
pub fn group_rows(rows: &[ProcRow], names: &mut HashMap<String, Option<String>>) -> Vec<crate::activity::AppGroup> {
    use crate::activity::{build_groups, ProcLite, ProcStats};
    let stats: Vec<ProcStats> = rows
        .iter()
        .map(|r| ProcStats {
            lite: ProcLite {
                pid: r.pid,
                ppid: r.ppid,
                create_time: r.create_time_raw,
                name: &r.name,
                exe: r.exe.as_deref(),
                is_windows: r.is_windows,
                has_window: r.has_window,
            },
            key: &r.key,
            cpu: r.cpu,
            private_ws: r.private_ws,
            private_bytes: r.private_bytes,
            read_bps: r.io_read_bps,
            write_bps: r.io_write_bps,
            gpu: r.gpu,
            protected_reason: r.protected_reason.as_deref(),
        })
        .collect();
    build_groups(&stats, &mut |exe: &str| {
        names
            .entry(exe.to_ascii_lowercase())
            .or_insert_with(|| file_version_info(exe).remove("FileDescription"))
            .clone()
    })
}

/// Rates from two snapshots; pure for tests.
pub fn cpu_percent(prev_100ns: u64, now_100ns: u64, dt_secs: f64, ncpu: usize) -> Option<f64> {
    if dt_secs <= 0.0 || now_100ns < prev_100ns {
        return None;
    }
    let used = (now_100ns - prev_100ns) as f64 / 1e7;
    Some((used / (dt_secs * ncpu as f64) * 100.0).clamp(0.0, 100.0))
}

struct Prev {
    cpu: u64,
    read: u64,
    write: u64,
}

pub struct ProcessCollector {
    prev: HashMap<String, Prev>,
    prev_at: Option<Instant>,
    extras: HashMap<String, ProcExtra>,
    users: HashMap<Vec<u8>, String>,
    ncpu: usize,
    current_user: Option<String>,
    windows_dir: String,
    names: HashMap<String, Option<String>>,
    tracker: crate::activity::Tracker,
}

impl ProcessCollector {
    pub fn new() -> Self {
        let mut users = HashMap::new();
        let me = std::process::id();
        let current_user = open_limited(me).and_then(|h| {
            let h = Handle(h);
            token_info(h.0, &mut users).0
        });
        let windows_dir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_ascii_lowercase();
        Self {
            prev: HashMap::new(),
            prev_at: None,
            extras: HashMap::new(),
            users,
            ncpu: crate::win::logical_processors(),
            current_user,
            windows_dir,
            names: HashMap::new(),
            tracker: Default::default(),
        }
    }

    pub fn current_user(&self) -> Option<&str> {
        self.current_user.as_deref()
    }

    /// One pass over every process: rates since the previous call, cached details.
    pub fn collect(&mut self) -> anyhow::Result<Vec<ProcRow>> {
        let raw = snapshot()?;
        let now = Instant::now();
        let dt = self.prev_at.map(|p| now.duration_since(p).as_secs_f64());
        let owners = window_owners();
        let gpu = crate::gpu::per_process_gpu().read().clone();
        let self_pid = std::process::id();
        let mut next = HashMap::with_capacity(raw.len());
        let mut live_keys = HashSet::with_capacity(raw.len());
        let mut rows = Vec::with_capacity(raw.len());
        for p in raw {
            let k = key(p.pid, p.create_time);
            live_keys.insert(k.clone());
            let ex = match self.extras.get(&k) {
                Some(e) => e.clone(),
                None => {
                    let e = extra(p.pid, &mut self.users);
                    self.extras.insert(k.clone(), e.clone());
                    e
                }
            };
            let (cpu, rd, wr) = match (dt, self.prev.get(&k)) {
                (Some(dt), Some(pr)) => (
                    if p.pid == 0 { None } else { cpu_percent(pr.cpu, p.cpu_time_100ns, dt, self.ncpu) },
                    (p.read_bytes >= pr.read).then(|| (p.read_bytes - pr.read) as f64 / dt),
                    (p.write_bytes >= pr.write).then(|| (p.write_bytes - pr.write) as f64 / dt),
                ),
                _ => (None, None, None),
            };
            next.insert(k.clone(), Prev { cpu: p.cpu_time_100ns, read: p.read_bytes, write: p.write_bytes });
            let exe_l = ex.exe.as_deref().map(str::to_ascii_lowercase);
            let is_windows = p.pid <= 4 || p.session == 0 && ex.exe.is_none() || exe_l.as_deref().is_some_and(|e| e.starts_with(&self.windows_dir));
            let protected_reason = crate::protect::reason(&p.name, p.pid, ex.critical, self_pid).map(str::to_string);
            rows.push(ProcRow {
                key: k,
                pid: p.pid,
                ppid: p.ppid,
                name: p.name,
                create_time: p.create_time.to_string(),
                create_time_raw: p.create_time,
                threads: p.threads,
                handles: p.handles,
                session: p.session,
                cpu,
                working_set: p.working_set,
                private_ws: p.private_ws,
                private_bytes: p.private_bytes,
                io_read_bps: rd,
                io_write_bps: wr,
                gpu: gpu.get(&p.pid).copied(),
                mine: ex.user.is_some() && ex.user == self.current_user,
                exe: ex.exe,
                user: ex.user,
                elevated: ex.elevated,
                critical: ex.critical,
                access_denied: ex.access_denied,
                has_window: owners.contains(&p.pid),
                is_windows,
                protected_reason,
            });
        }
        self.extras.retain(|k, _| live_keys.contains(k));
        self.prev = next;
        self.prev_at = Some(now);
        Ok(rows)
    }

    /// Rows grouped into apps (uses this collector's name cache).
    pub fn groups(&mut self, rows: &[ProcRow]) -> Vec<crate::activity::AppGroup> {
        group_rows(rows, &mut self.names)
    }
}

impl Default for ProcessCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for ProcessCollector {
    fn id(&self) -> &'static str {
        "processes"
    }
    fn tier(&self) -> Tier {
        Tier::Medium
    }
    fn default_enabled(&self) -> bool {
        false // runs only while a page or rule asks for it
    }
    fn needed_in_background(&self) -> bool {
        true // only enabled on demand, so keep running for rules that asked
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        vec![
            SensorCapability::new("processes.list", "Process list, CPU, memory, I/O", "Processes", DataStatus::Live, SRC, None),
            SensorCapability::new(
                "processes.io",
                "Per-process disk I/O",
                "Processes",
                DataStatus::Live,
                SRC,
                Some("I/O transfer counters count all devices (disk, network, other), like Task Manager's I/O columns, not disk only."),
            ),
            SensorCapability::new("processes.gpu", "Per-process GPU", "Processes", DataStatus::Live, "PDH:\\GPU Engine(*)", Some("Shared from the GPU collector")),
        ]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let rows = self.collect()?;
        let apps = self.groups(&rows);
        let in_use = crate::memory::global_status().map(|m| m.ullTotalPhys.saturating_sub(m.ullAvailPhys));
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.tracker.update(now_ms, &apps);
        let headline = crate::activity::headline(&apps, in_use);
        let metrics = vec![("processes.count".to_string(), rows.len() as f64)];
        let section = ProcessSection {
            processes: Reading::live(rows, None, SRC),
            current_user: self.current_user.clone(),
            self_pid: std::process::id(),
            apps,
            headline,
            changes: self.tracker.changes(),
            watching_since: self.tracker.watching_since(),
            in_use,
        };
        Ok(Snapshot { data: serde_json::to_value(section)?, metrics })
    }
}

/// Command line via NtQueryInformationProcess(ProcessCommandLineInformation),
/// which works with a limited-information handle on Windows 8.1+.
pub fn command_line(pid: u32) -> Option<String> {
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(h: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    }
    let h = Handle(open_limited(pid)?);
    let mut buf: Vec<u64> = vec![0; 8192];
    let mut ret = 0u32;
    let st = unsafe { NtQueryInformationProcess(h.0, 60, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut ret) };
    if st < 0 {
        return None;
    }
    let us = unsafe { &*(buf.as_ptr() as *const UnicodeString) };
    if us.buffer.is_null() {
        return None;
    }
    let s = unsafe { std::slice::from_raw_parts(us.buffer, us.length as usize / 2) };
    Some(String::from_utf16_lossy(s))
}

/// File description / company / version from the executable's version resource.
pub fn file_version_info(path: &str) -> HashMap<String, String> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let mut out = HashMap::new();
    let w = wide(path);
    unsafe {
        let mut dummy = 0;
        let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut dummy);
        if size == 0 {
            return out;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(w.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return out;
        }
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = wide("\\VarFileInfo\\Translation");
        let lang = if VerQueryValueW(data.as_ptr().cast(), tr.as_ptr(), &mut ptr, &mut len) != 0 && len >= 4 {
            let p = ptr as *const u16;
            format!("{:04x}{:04x}", *p, *p.add(1))
        } else {
            "040904b0".into()
        };
        for field in ["FileDescription", "CompanyName", "ProductName", "FileVersion"] {
            let q = wide(&format!("\\StringFileInfo\\{lang}\\{field}"));
            if VerQueryValueW(data.as_ptr().cast(), q.as_ptr(), &mut ptr, &mut len) != 0 && len > 0 {
                let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let v = from_wide_buf(s);
                if !v.trim().is_empty() {
                    out.insert(field.to_string(), v.trim().to_string());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percent_maths() {
        // 0.5 s of CPU over 1 s on 2 logical CPUs = 25%.
        assert_eq!(cpu_percent(0, 5_000_000, 1.0, 2), Some(25.0));
        assert_eq!(cpu_percent(10, 5, 1.0, 2), None);
        assert_eq!(cpu_percent(0, 1, 0.0, 2), None);
    }

    #[test]
    fn snapshot_contains_this_process_and_system() {
        let s = snapshot().unwrap();
        let me = std::process::id();
        assert!(s.iter().any(|p| p.pid == me));
        assert!(s.iter().any(|p| p.pid == 4 && p.name == "System"));
        assert!(s.len() > 20);
        let mine = s.iter().find(|p| p.pid == me).unwrap();
        assert!(mine.working_set > 0 && mine.create_time > 0);
    }
}
