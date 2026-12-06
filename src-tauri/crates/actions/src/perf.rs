//! Performance modes: the Windows power mode (power slider overlay) and, on
//! Lenovo Legion laptops, the firmware thermal/fan mode through an optional
//! helper.
//!
//! Windows power mode needs no administrator rights. The Legion thermal mode
//! does, so it goes through a small PowerShell helper that the user installs
//! once (one UAC prompt). The helper lives in Program Files (only
//! administrators can change it) and is a scheduled task with no triggers: it
//! runs only when the app starts it and exits when done, so nothing of it runs
//! while the app is closed. See `perf_helper.ps1` for everything it can do.

use mp_core::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

// ---- Windows power mode (overlay) --------------------------------------------------

/// The three Windows 11 power modes (Settings → System → Power).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerMode {
    BestEfficiency,
    Balanced,
    BestPerformance,
}

const OVERLAY_EFFICIENCY: &str = "961cc777-2547-4f9d-8174-7d86181b8a7a";
const OVERLAY_BALANCED: &str = "00000000-0000-0000-0000-000000000000";
const OVERLAY_PERFORMANCE: &str = "ded574b5-45a0-4f42-8737-46345c09c238";
/// "Better performance" on some Windows 10 builds; treated as Balanced.
const OVERLAY_BETTER_PERF: &str = "3af9b8d9-7c97-431d-ad78-34a8bfea439f";

impl PowerMode {
    pub fn guid(self) -> &'static str {
        match self {
            PowerMode::BestEfficiency => OVERLAY_EFFICIENCY,
            PowerMode::Balanced => OVERLAY_BALANCED,
            PowerMode::BestPerformance => OVERLAY_PERFORMANCE,
        }
    }
    pub fn from_guid(g: &str) -> Option<Self> {
        match g.to_ascii_lowercase().as_str() {
            OVERLAY_EFFICIENCY => Some(PowerMode::BestEfficiency),
            OVERLAY_BALANCED | OVERLAY_BETTER_PERF => Some(PowerMode::Balanced),
            OVERLAY_PERFORMANCE => Some(PowerMode::BestPerformance),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PowerMode::BestEfficiency => "Best power efficiency",
            PowerMode::Balanced => "Balanced",
            PowerMode::BestPerformance => "Best performance",
        }
    }
}

#[cfg(windows)]
mod overlay {
    use super::*;
    use crate::power::{guid_to_string, parse_guid};
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type GetFn = unsafe extern "system" fn(*mut GUID) -> u32;
    type SetFn = unsafe extern "system" fn(GUID) -> u32;

    /// powrprof exports the overlay functions Windows Settings uses; they are
    /// not in the SDK import library, so they are looked up at run time.
    fn proc(name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
        let lib: Vec<u16> = "powrprof.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: valid NUL-terminated names; powrprof stays loaded for the process.
        unsafe {
            let h = LoadLibraryW(lib.as_ptr());
            if h.is_null() {
                return None;
            }
            GetProcAddress(h, name.as_ptr())
        }
    }

    pub fn get() -> Result<String, AppError> {
        let f = proc(b"PowerGetEffectiveOverlayScheme\0").ok_or_else(|| AppError::Unsupported("This Windows version has no power mode setting".into()))?;
        // SAFETY: the export has this signature (HRESULT/DWORD fn(GUID*)).
        let f: GetFn = unsafe { std::mem::transmute(f) };
        let mut g: GUID = unsafe { std::mem::zeroed() };
        let rc = unsafe { f(&mut g) };
        if rc != 0 {
            return Err(AppError::Internal(format!("could not read the power mode (error {rc})")));
        }
        Ok(guid_to_string(&g))
    }

    pub fn set(guid: &str) -> Result<(), AppError> {
        let g = parse_guid(guid).ok_or_else(|| AppError::Invalid("bad power mode id".into()))?;
        let f = proc(b"PowerSetActiveOverlayScheme\0").ok_or_else(|| AppError::Unsupported("This Windows version has no power mode setting".into()))?;
        // SAFETY: the export has this signature (DWORD fn(GUID)).
        let f: SetFn = unsafe { std::mem::transmute(f) };
        let rc = unsafe { f(g) };
        if rc != 0 {
            return Err(AppError::Internal(format!("Windows refused the power mode change (error {rc})")));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use overlay::{get as power_mode_guid, set as set_power_mode_guid};

/// The current Windows power mode, if it is one of the three standard ones.
#[cfg(windows)]
pub fn power_mode() -> Result<Option<PowerMode>, AppError> {
    Ok(PowerMode::from_guid(&power_mode_guid()?))
}

#[cfg(windows)]
pub fn set_power_mode(m: PowerMode) -> Result<(), AppError> {
    set_power_mode_guid(m.guid())
}

// ---- Legion thermal mode -------------------------------------------------------------

/// Legion firmware thermal modes (the same as Fn+Q).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThermalMode {
    Quiet,
    Balanced,
    Performance,
}

impl ThermalMode {
    pub fn code(self) -> u32 {
        match self {
            ThermalMode::Quiet => 1,
            ThermalMode::Balanced => 2,
            ThermalMode::Performance => 3,
        }
    }
    pub fn from_code(c: i64) -> Option<Self> {
        match c {
            1 => Some(ThermalMode::Quiet),
            2 => Some(ThermalMode::Balanced),
            3 => Some(ThermalMode::Performance),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ThermalMode::Quiet => "Quiet",
            ThermalMode::Balanced => "Balanced",
            ThermalMode::Performance => "Performance",
        }
    }
}

pub const HELPER_SCRIPT: &str = include_str!("perf_helper.ps1");
pub const TASK_PATH: &str = r"\MaroonsPersonal\";
pub const TASK_NAME: &str = "PerfHelper";

fn program_files() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into())).join("MaroonsPersonal")
}
fn helper_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into())).join(r"MaroonsPersonal\helper")
}
pub fn installed_script() -> PathBuf {
    program_files().join("perf-helper.ps1")
}

/// SHA-256 of the helper script as shipped in this build (upper-case hex, as PowerShell prints it).
pub fn script_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02X}")).collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperState {
    pub installed: bool,
    /// The installed script differs from this build's (an older version).
    pub outdated: bool,
    /// The GameZone interface exists on this PC (a Legion).
    pub supported: bool,
}

/// Whether the GameZone WMI class exists. Reading its definition needs no admin.
pub fn legion_supported() -> bool {
    static CELL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CELL.get_or_init(|| {
        use std::collections::HashMap;
        let Ok(com) = wmi::COMLibrary::new() else { return false };
        let Ok(c) = wmi::WMIConnection::with_namespace_path("root\\WMI", com) else { return false };
        c.raw_query::<HashMap<String, wmi::Variant>>("SELECT * FROM meta_class WHERE __CLASS = 'LENOVO_GAMEZONE_DATA'")
            .map(|r| !r.is_empty())
            .unwrap_or(false)
    })
}

pub fn helper_state() -> HelperState {
    let installed_text = std::fs::read_to_string(installed_script()).ok();
    let installed = installed_text.is_some() && task_exists();
    let outdated = installed_text.map(|t| t.replace("\r\n", "\n").trim_end() != HELPER_SCRIPT.replace("\r\n", "\n").trim_end()).unwrap_or(false);
    HelperState { installed, outdated, supported: legion_supported() }
}

#[cfg(windows)]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

fn system32(exe: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(exe)
}

fn task_exists() -> bool {
    hidden(std::process::Command::new(system32("schtasks.exe")).args(["/query", "/tn", &format!("{TASK_PATH}{TASK_NAME}")]))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The elevated install script. It copies the helper from `src` only if its
/// SHA-256 matches `hash` (so a file swapped between writing and the UAC
/// prompt is refused), locks down the request folder to the user, and
/// registers the trigger-less task that only `user` can start.
pub fn install_script(src: &str, hash: &str, user: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
$src = {src}; $hash = {hash}; $user = {user}
if ((Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash -ne $hash) {{ throw 'Helper file changed before install; nothing was installed' }}
$pf = Join-Path $env:ProgramFiles 'MaroonsPersonal'
New-Item -ItemType Directory -Force -Path $pf | Out-Null
Copy-Item -LiteralPath $src -Destination (Join-Path $pf 'perf-helper.ps1') -Force
$sid = (New-Object Security.Principal.NTAccount($user)).Translate([Security.Principal.SecurityIdentifier]).Value
$dir = Join-Path $env:ProgramData 'MaroonsPersonal\helper'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$acl = New-Object Security.AccessControl.DirectorySecurity
$acl.SetAccessRuleProtection($true, $false)
foreach ($p in @(@('S-1-5-18', 'FullControl'), @('S-1-5-32-544', 'FullControl'), @($sid, 'Modify'))) {{
  $id = New-Object Security.Principal.SecurityIdentifier($p[0])
  $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule($id, $p[1], 'ContainerInherit,ObjectInherit', 'None', 'Allow')))
}}
Set-Acl -LiteralPath $dir -AclObject $acl
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$action = New-ScheduledTaskAction -Execute $ps -Argument ('-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + (Join-Path $pf 'perf-helper.ps1') + '"')
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType S4U -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 35) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskPath '{tp}' -TaskName '{tn}' -Action $action -Principal $principal -Settings $settings -Description "Maroon's Personal performance helper. Runs only when the app starts it; no triggers." -Force | Out-Null
$svc = New-Object -ComObject Schedule.Service; $svc.Connect()
$svc.GetFolder('{tp}').GetTask('{tn}').SetSecurityDescriptor("D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;$sid)", 0)
"#,
        src = ps_quote(src),
        hash = ps_quote(hash),
        user = ps_quote(user),
        tp = TASK_PATH.trim_end_matches('\\'),
        tn = TASK_NAME,
    )
}

pub fn uninstall_script() -> String {
    format!(
        r#"$ErrorActionPreference = 'Continue'
Unregister-ScheduledTask -TaskPath '{tp}\' -TaskName '{tn}' -Confirm:$false -ErrorAction SilentlyContinue
$svc = New-Object -ComObject Schedule.Service; $svc.Connect()
try {{ $svc.GetFolder('\').DeleteFolder('MaroonsPersonal', 0) }} catch {{ }}
Remove-Item -LiteralPath (Join-Path $env:ProgramFiles 'MaroonsPersonal') -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath (Join-Path $env:ProgramData 'MaroonsPersonal') -Recurse -Force -ErrorAction SilentlyContinue
"#,
        tp = TASK_PATH.trim_end_matches('\\'),
        tn = TASK_NAME,
    )
}

/// `-EncodedCommand` takes base64 of UTF-16LE.
pub fn encode_command(script: &str) -> String {
    use base64::Engine;
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(windows)]
fn run_elevated_ps(script: &str) -> Result<(), AppError> {
    let args = format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}", encode_command(script));
    match crate::appctl::run_elevated(&system32(r"WindowsPowerShell\v1.0\powershell.exe"), &args, Duration::from_secs(120))? {
        0 => Ok(()),
        code => Err(AppError::Internal(format!("The administrator step failed (exit code {code}); nothing else was changed"))),
    }
}

/// Installs the helper (shows the UAC prompt). `user` is DOMAIN\name of the signed-in user.
#[cfg(windows)]
pub fn install_helper(user: &str) -> Result<(), AppError> {
    let src = std::env::temp_dir().join(format!("mp-perf-helper-{}.ps1", std::process::id()));
    std::fs::write(&src, HELPER_SCRIPT).map_err(|e| AppError::Internal(e.to_string()))?;
    let hash = script_hash(HELPER_SCRIPT);
    let r = run_elevated_ps(&install_script(&src.display().to_string(), &hash, user));
    let _ = std::fs::remove_file(&src);
    r?;
    if !helper_state().installed {
        return Err(AppError::Internal("The helper was not found after installing".into()));
    }
    Ok(())
}

#[cfg(windows)]
pub fn remove_helper() -> Result<(), AppError> {
    run_elevated_ps(&uninstall_script())?;
    if helper_state().installed {
        return Err(AppError::Internal("The helper is still installed".into()));
    }
    Ok(())
}

fn start_task() -> Result<(), AppError> {
    let o = hidden(std::process::Command::new(system32("schtasks.exe")).args(["/run", "/tn", &format!("{TASK_PATH}{TASK_NAME}")]))
        .output()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    if o.status.success() {
        Ok(())
    } else {
        Err(AppError::Internal(format!("could not start the helper: {}", String::from_utf8_lossy(&o.stderr).trim())))
    }
}

fn write_request(cmd: &str, mode: Option<u32>) -> Result<String, AppError> {
    let id = format!("{:x}-{:x}", std::process::id(), mp_core::now_ms());
    let body = json!({ "id": id, "cmd": cmd, "mode": mode });
    let path = helper_dir().join("request.json");
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, body.to_string()).map_err(|e| AppError::Internal(format!("could not write the helper request: {e}")))?;
    std::fs::rename(&tmp, &path).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(id)
}

/// Sends one request and waits for its answer.
pub fn request(cmd: &str, mode: Option<ThermalMode>, timeout: Duration) -> Result<Value, AppError> {
    if !helper_state().installed {
        return Err(AppError::PermissionRequired("Install the performance helper first (one administrator prompt)".into()));
    }
    let id = write_request(cmd, mode.map(|m| m.code()))?;
    // If a watch is running it picks the request up; otherwise start the task.
    if !watch_fresh() {
        start_task()?;
    }
    let path = helper_dir().join("response.json");
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
                if v["id"] == id {
                    return if v["ok"] == true {
                        Ok(v["data"].clone())
                    } else {
                        Err(AppError::Internal(v["error"].as_str().unwrap_or("helper failed").to_string()))
                    };
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(AppError::Internal("The helper did not answer in time".into()))
}

fn watch_fresh() -> bool {
    std::fs::metadata(helper_dir().join("status.json"))
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().map(|e| e < Duration::from_secs(5)).unwrap_or(false))
        .unwrap_or(false)
}

/// Live status for an open page: refreshes the heartbeat, starts a watch if
/// none is running, and returns the latest status (None until the first one).
/// The helper stops by itself within ~8 s after the heartbeat stops.
pub fn watch_status() -> Result<Option<Value>, AppError> {
    if !helper_state().installed {
        return Ok(None);
    }
    let beat = helper_dir().join("heartbeat");
    std::fs::write(&beat, b"1").map_err(|e| AppError::Internal(e.to_string()))?;
    if !watch_fresh() {
        static LAST_START: parking_lot::Mutex<Option<Instant>> = parking_lot::Mutex::new(None);
        let mut last = LAST_START.lock();
        if last.map(|t| t.elapsed() > Duration::from_secs(6)).unwrap_or(true) {
            write_request("watch", None)?;
            start_task()?;
            *last = Some(Instant::now());
        }
        return Ok(None);
    }
    let text = std::fs::read_to_string(helper_dir().join("status.json")).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
}

/// Stops a running watch now (heartbeat removed → helper exits within 2 s).
pub fn stop_watch() {
    let _ = std::fs::remove_file(helper_dir().join("heartbeat"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_mode_guids_round_trip() {
        for m in [PowerMode::BestEfficiency, PowerMode::Balanced, PowerMode::BestPerformance] {
            assert_eq!(PowerMode::from_guid(m.guid()), Some(m));
        }
        assert_eq!(PowerMode::from_guid("DED574B5-45A0-4F42-8737-46345C09C238"), Some(PowerMode::BestPerformance));
        assert_eq!(PowerMode::from_guid(OVERLAY_BETTER_PERF), Some(PowerMode::Balanced));
        assert_eq!(PowerMode::from_guid("11111111-1111-1111-1111-111111111111"), None);
    }

    #[test]
    fn thermal_modes_are_only_1_to_3() {
        assert_eq!(ThermalMode::from_code(1), Some(ThermalMode::Quiet));
        assert_eq!(ThermalMode::from_code(3), Some(ThermalMode::Performance));
        assert_eq!(ThermalMode::from_code(0), None);
        assert_eq!(ThermalMode::from_code(255), None);
    }

    #[test]
    fn helper_script_allows_only_known_commands_and_modes() {
        assert!(HELPER_SCRIPT.contains("$m -notin 1, 2, 3"));
        assert!(HELPER_SCRIPT.contains("default { throw 'Unknown request' }"));
        assert!(!HELPER_SCRIPT.contains("Invoke-Expression"));
        assert!(!HELPER_SCRIPT.contains("iex "));
    }

    #[test]
    fn install_script_checks_the_hash_and_quotes_inputs() {
        let s = install_script(r"C:\Users\o'neil\AppData\Local\Temp\x.ps1", "ABC", r"PC\o'neil");
        assert!(s.contains(r"$src = 'C:\Users\o''neil\AppData\Local\Temp\x.ps1'"));
        assert!(s.contains(r"$user = 'PC\o''neil'"));
        assert!(s.contains("Get-FileHash -LiteralPath $src -Algorithm SHA256"));
        assert!(s.contains("-LogonType S4U -RunLevel Highest"));
        assert!(!s.contains("New-ScheduledTaskTrigger"), "the task must have no triggers");
    }

    #[test]
    fn encodes_utf16le_base64() {
        assert_eq!(encode_command("dir"), "ZABpAHIA");
        assert_eq!(script_hash("abc"), "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD");
    }

    /// Read-only check on a real PC: `cargo test -p mp-actions perf::tests::reads_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_live_power_mode_and_legion_support() {
        let g = power_mode_guid().expect("power mode readable without admin");
        println!("power mode guid {g} -> {:?}", PowerMode::from_guid(&g));
        println!("legion supported: {}", legion_supported());
        println!("helper: {:?}", helper_state());
    }

    /// Writes the generated install/uninstall scripts for a syntax check:
    /// `cargo test -p mp-actions perf::tests::dump_scripts -- --ignored`
    #[test]
    #[ignore]
    fn dump_scripts() {
        let dir = std::env::temp_dir();
        std::fs::write(dir.join("mp-install.ps1"), install_script(r"C:\x\h.ps1", "ABC", r"PC\user")).unwrap();
        std::fs::write(dir.join("mp-uninstall.ps1"), uninstall_script()).unwrap();
        std::fs::write(dir.join("mp-helper.ps1"), HELPER_SCRIPT).unwrap();
    }

    /// Switches the Windows power mode and puts it back (no admin):
    /// `cargo test -p mp-actions perf::tests::power_mode_round_trip -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn power_mode_round_trip() {
        let before = power_mode_guid().unwrap();
        let target = if PowerMode::from_guid(&before) == Some(PowerMode::Balanced) { PowerMode::BestPerformance } else { PowerMode::Balanced };
        set_power_mode(target).unwrap();
        let during = power_mode().unwrap();
        set_power_mode_guid(&before).unwrap();
        let after = power_mode_guid().unwrap();
        println!("before {before} -> set {target:?} -> read {during:?} -> restored {after}");
        assert_eq!(during, Some(target));
        assert_eq!(after.to_lowercase(), before.to_lowercase());
    }

    /// Installs the helper if needed (UAC prompt), then reads status, writes the
    /// current thermal mode back (no change) and streams a few live readings:
    /// `cargo test -p mp-actions perf::tests::helper_end_to_end -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn helper_end_to_end() {
        let st = helper_state();
        if !st.installed || st.outdated {
            let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap(), std::env::var("USERNAME").unwrap());
            install_helper(&user).unwrap();
        }
        println!("state {:?}", helper_state());
        let s = request("status", None, Duration::from_secs(20)).unwrap();
        println!("status {s}");
        let m = ThermalMode::from_code(s["mode"].as_i64().unwrap()).unwrap();
        let s2 = request("set_mode", Some(m), Duration::from_secs(20)).unwrap();
        println!("set same mode {s2}");
        assert_eq!(s2["mode"], s["mode"]);
        let other = if m == ThermalMode::Balanced { ThermalMode::Quiet } else { ThermalMode::Balanced };
        let s3 = request("set_mode", Some(other), Duration::from_secs(20)).unwrap();
        let s4 = request("set_mode", Some(m), Duration::from_secs(20)).unwrap();
        println!("switched to {other:?}: {s3}; back: {s4}");
        assert_eq!(s3["mode"].as_u64(), Some(other.code() as u64));
        assert_eq!(s4["mode"], s["mode"]);
        let t0 = Instant::now();
        let mut got = 0;
        while t0.elapsed() < Duration::from_secs(14) {
            if let Some(v) = watch_status().unwrap() {
                println!("live {v}");
                got += 1;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        stop_watch();
        assert!(got > 0, "no live readings");
    }
}