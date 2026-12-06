//! Actions on whole apps (groups of processes from Right Now), plus Quick
//! Actions: ask an app to close its windows, end an app's process trees, set
//! every member's priority, trim one process's working set, restart Explorer
//! and flush the DNS cache. Every target is re-verified (PID + creation time)
//! and re-checked against the protection rules right before acting.

use crate::process::{descendants, end, set_priority, verify, Target};
use mp_collectors::process as procs;
use mp_collectors::protect;
use mp_core::AppError;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GW_OWNER, WM_CLOSE};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Root {
    pub pid: u32,
    /// FILETIME as a string (exceeds JS safe integers).
    pub create_time: String,
}

impl Root {
    pub fn ct(&self) -> Result<u64, AppError> {
        self.create_time.parse().map_err(|_| AppError::Invalid("bad creation time".into()))
    }
}

fn internal(e: impl std::fmt::Display) -> AppError {
    AppError::Internal(e.to_string())
}

/// Every live process of the app's trees, with the protection check applied to each.
pub fn preview_app(roots: &[Root]) -> Result<Vec<Target>, AppError> {
    if roots.is_empty() || roots.len() > 64 {
        return Err(AppError::Invalid("expected 1–64 root processes".into()));
    }
    let snap = procs::snapshot().map_err(internal)?;
    let me = std::process::id();
    let mut out = Vec::new();
    for r in roots {
        let ct = r.ct()?;
        let p = verify(r.pid, ct)?;
        let mut tree = vec![p.clone()];
        tree.extend(descendants(&snap, r.pid, ct));
        for t in tree {
            if let Some(why) = protect::reason(&t.name, t.pid, None, me) {
                return Err(AppError::Refused(format!("{} (PID {}) is protected: {why}", t.name, t.pid)));
            }
            let exe = (t.pid == r.pid).then(|| procs::open_limited(t.pid).and_then(|h| {
                let e = procs::exe_path(h);
                unsafe { CloseHandle(h) };
                e
            })).flatten();
            out.push(Target { pid: t.pid, name: t.name, create_time: t.create_time.to_string(), exe });
        }
    }
    Ok(out)
}

/// Ends each root's process tree (children first).
pub fn end_app(roots: &[Root]) -> Result<Vec<String>, AppError> {
    let mut ended = Vec::new();
    for r in roots {
        match end(r.pid, r.ct()?, true) {
            Ok(mut v) => ended.append(&mut v),
            Err(AppError::NotFound(_)) => {} // already gone
            Err(e) => return Err(e),
        }
    }
    Ok(ended)
}

struct Enum {
    pids: HashSet<u32>,
    found: Vec<HWND>,
}

unsafe extern "system" fn collect(hwnd: HWND, l: LPARAM) -> BOOL {
    let st = &mut *(l as *mut Enum);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if st.pids.contains(&pid) && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
        st.found.push(hwnd);
    }
    1
}

/// Visible top-level windows owned by these processes.
pub fn windows_of(pids: &HashSet<u32>) -> Vec<HWND> {
    let mut st = Enum { pids: pids.clone(), found: Vec::new() };
    unsafe { EnumWindows(Some(collect), &mut st as *mut Enum as LPARAM) };
    st.found
}

fn tree_pids(roots: &[Root]) -> Result<HashSet<u32>, AppError> {
    let snap = procs::snapshot().map_err(internal)?;
    let mut pids = HashSet::new();
    for r in roots {
        let ct = r.ct()?;
        if snap.iter().any(|p| p.pid == r.pid && p.create_time == ct) {
            pids.insert(r.pid);
            pids.extend(descendants(&snap, r.pid, ct).into_iter().map(|p| p.pid));
        }
    }
    Ok(pids)
}

/// Asks the app to close, the same as clicking its X: each window gets WM_CLOSE, so the
/// app can save or ask about unsaved work. Returns how many windows were asked.
pub fn close_app(roots: &[Root]) -> Result<usize, AppError> {
    for r in roots {
        let p = verify(r.pid, r.ct()?)?;
        if let Some(why) = protect::reason(&p.name, p.pid, None, std::process::id()) {
            return Err(AppError::Refused(format!("{} is protected: {why}", p.name)));
        }
    }
    let wins = windows_of(&tree_pids(roots)?);
    if wins.is_empty() {
        return Err(AppError::Refused("This app has no open windows to close. Use End instead (unsaved work is lost).".into()));
    }
    for &w in &wins {
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
    }
    Ok(wins.len())
}

/// Whether every root has exited within `timeout`.
pub fn wait_exit(roots: &[Root], timeout: Duration) -> bool {
    let until = Instant::now() + timeout;
    loop {
        let alive = procs::snapshot()
            .map(|s| roots.iter().any(|r| r.ct().is_ok_and(|ct| s.iter().any(|p| p.pid == r.pid && p.create_time == ct))))
            .unwrap_or(true);
        if !alive {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Close (gracefully), wait up to 20 s, then start `exe` again (without its original arguments).
pub fn restart_app(roots: &[Root], exe: &str) -> Result<String, AppError> {
    if !std::path::Path::new(exe).is_file() || !exe.to_ascii_lowercase().ends_with(".exe") {
        return Err(AppError::Invalid("the app's program file is not available".into()));
    }
    let asked = close_app(roots)?;
    if !wait_exit(roots, Duration::from_secs(20)) {
        return Err(AppError::Refused(format!(
            "Asked {asked} window(s) to close, but the app is still running (it may be asking to save). It was not restarted."
        )));
    }
    std::process::Command::new(exe).spawn().map_err(|e| AppError::Internal(format!("closed, but could not start it again: {e}")))?;
    Ok(format!("Closed {asked} window(s) and started {exe} again."))
}

/// Sets the priority of every member; protected members are skipped, not forced.
pub fn set_app_priority(members: &[Root], priority: &str) -> Result<(usize, Vec<String>), AppError> {
    if crate::process::priority_class(priority).is_none() {
        return Err(AppError::Invalid(format!("unsupported priority '{priority}'")));
    }
    let (mut ok, mut skipped) = (0, Vec::new());
    for m in members {
        match set_priority(m.pid, m.ct()?, priority) {
            Ok(_) => ok += 1,
            Err(AppError::NotFound(_)) => {}
            Err(e) => skipped.push(format!("PID {}: {e}", m.pid)),
        }
    }
    if ok == 0 && !skipped.is_empty() {
        return Err(AppError::Refused(skipped.join("; ")));
    }
    Ok((ok, skipped))
}

/// `EmptyWorkingSet` on one process: its pages move to standby/modified (or the page file),
/// so the next time it touches them it may stutter. Returns (before, after) working set.
pub fn trim_working_set(pid: u32, create_time: u64) -> Result<(u64, u64), AppError> {
    let p = verify(pid, create_time)?;
    if let Some(why) = protect::reason(&p.name, pid, None, std::process::id()) {
        return Err(AppError::Refused(format!("{} is protected: {why}", p.name)));
    }
    let h = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return Err(AppError::PermissionRequired(format!("Windows denied access to {}. Requires administrator.", p.name)));
    }
    let r = unsafe { K32EmptyWorkingSet(h) };
    unsafe { CloseHandle(h) };
    if r == 0 {
        return Err(AppError::Internal("EmptyWorkingSet failed".into()));
    }
    let after = verify(pid, create_time).map(|p| p.working_set).unwrap_or(0);
    Ok((p.working_set, after))
}

fn session_explorers() -> Result<Vec<procs::RawProc>, AppError> {
    let me = procs::snapshot().map_err(internal)?;
    let my_session = me.iter().find(|p| p.pid == std::process::id()).map(|p| p.session);
    Ok(me.into_iter().filter(|p| p.name.eq_ignore_ascii_case("explorer.exe") && Some(p.session) == my_session).collect())
}

/// Ends Explorer in this session and makes sure it comes back (Windows usually restarts
/// the shell itself; if not within 4 s, it is started). Open File Explorer windows close.
pub fn restart_explorer() -> Result<String, AppError> {
    let before = session_explorers()?;
    if before.is_empty() {
        std::process::Command::new(windows_dir().join("explorer.exe")).spawn().map_err(internal)?;
        return Ok("Explorer was not running; started it.".into());
    }
    let old: HashSet<(u32, u64)> = before.iter().map(|p| (p.pid, p.create_time)).collect();
    for p in &before {
        match end(p.pid, p.create_time, false) {
            Ok(_) | Err(AppError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let fresh = |until: Instant| loop {
        if session_explorers().is_ok_and(|v| v.iter().any(|p| !old.contains(&(p.pid, p.create_time)))) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if fresh(Instant::now() + Duration::from_secs(4)) {
        return Ok(format!("Restarted Explorer ({} process(es) ended; Windows started the shell again).", before.len()));
    }
    std::process::Command::new(windows_dir().join("explorer.exe")).spawn().map_err(internal)?;
    if fresh(Instant::now() + Duration::from_secs(10)) {
        Ok(format!("Restarted Explorer ({} process(es) ended, then started).", before.len()))
    } else {
        Err(AppError::Internal("Explorer was ended but did not come back. Press Ctrl+Shift+Esc → Run new task → explorer.exe".into()))
    }
}

fn windows_dir() -> std::path::PathBuf {
    std::env::var_os("SystemRoot").map(Into::into).unwrap_or_else(|| "C:\\Windows".into())
}

/// `ipconfig /flushdns` (no admin needed). Returns Windows' own message.
/// Flushes the DNS resolver cache with Windows' own `ipconfig /flushdns`.
///
/// Most Windows 10/11 builds let a standard user do this. Some newer builds
/// require administrator (ipconfig reports "requires elevation", and the
/// dnsapi/CIM equivalents return success without clearing anything), so when
/// the plain run fails and this app isn't elevated, Windows is asked to run
/// that one ipconfig command elevated, which shows the UAC prompt.
pub fn flush_dns() -> Result<String, AppError> {
    use std::os::windows::process::CommandExt;
    let ipconfig = windows_dir().join("System32").join("ipconfig.exe");
    let out = std::process::Command::new(&ipconfig)
        .arg("/flushdns")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(internal)?;
    let text = String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("").to_string();
    if out.status.success() {
        return Ok(if text.is_empty() { "DNS cache flushed.".into() } else { text });
    }
    if mp_collectors::win::is_elevated() {
        return Err(AppError::Internal(format!("ipconfig /flushdns failed: {text}")));
    }
    match run_elevated(&ipconfig, "/flushdns", Duration::from_secs(30))? {
        0 => Ok("DNS cache flushed (with administrator permission).".into()),
        code => Err(AppError::Internal(format!("ipconfig /flushdns failed with exit code {code}"))),
    }
}

/// Runs one program elevated through the UAC prompt and waits for its exit code.
/// Declining the prompt is reported as `Refused`, so nothing is retried.
pub fn run_elevated(exe: &std::path::Path, args: &str, timeout: Duration) -> Result<u32, AppError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide("runas".as_ref());
    let file = wide(exe.as_os_str());
    let params = wide(args.as_ref());
    // SAFETY: every pointer in `info` refers to a NUL-terminated buffer that outlives the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: `info` is fully initialised above.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: plain thread-local error read.
        let err = unsafe { GetLastError() };
        return Err(if err == ERROR_CANCELLED {
            AppError::Refused("You declined the administrator prompt, so nothing was changed.".into())
        } else {
            AppError::Internal(format!("Windows could not start {} as administrator (error {err})", exe.display()))
        });
    }
    if info.hProcess.is_null() {
        return Err(AppError::Internal("Windows started the command but returned no process handle".into()));
    }
    // SAFETY: hProcess is a valid process handle owned by us until CloseHandle.
    unsafe {
        let waited = WaitForSingleObject(info.hProcess, timeout.as_millis().min(u32::MAX as u128) as u32);
        let mut code = 0u32;
        let ok = waited == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        if ok {
            Ok(code)
        } else {
            Err(AppError::Internal(format!("{} did not finish within {} s", exe.display(), timeout.as_secs())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_ping(n: u32) -> (std::process::Child, Root) {
        let child = std::process::Command::new("cmd.exe").args(["/c", &format!("ping -n {n} 127.0.0.1 >nul")]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let pid = child.id();
        let ct = procs::snapshot().unwrap().into_iter().find(|p| p.pid == pid).unwrap().create_time;
        (child, Root { pid, create_time: ct.to_string() })
    }

    #[test]
    fn app_preview_end_and_priority_on_our_own_tree() {
        let (mut child, root) = spawn_ping(30);
        let prev = preview_app(std::slice::from_ref(&root)).unwrap();
        assert!(prev.iter().any(|t| t.name.eq_ignore_ascii_case("ping.exe")));
        let members: Vec<Root> = prev.iter().map(|t| Root { pid: t.pid, create_time: t.create_time.clone() }).collect();
        let (n, skipped) = set_app_priority(&members, "below_normal").unwrap();
        assert!(n >= 2 && skipped.is_empty(), "{n} {skipped:?}");
        // A console app has no windows of its own: closing is refused, nothing happens.
        assert!(matches!(close_app(std::slice::from_ref(&root)), Err(AppError::Refused(_))));
        assert!(end_app(std::slice::from_ref(&root)).unwrap().len() >= 2);
        assert!(wait_exit(std::slice::from_ref(&root), Duration::from_secs(5)));
        let _ = child.wait();
    }

    #[test]
    fn protected_and_stale_roots_are_refused() {
        let snap = procs::snapshot().unwrap();
        let c = snap.iter().find(|p| p.name.eq_ignore_ascii_case("csrss.exe")).unwrap();
        let r = Root { pid: c.pid, create_time: c.create_time.to_string() };
        assert!(matches!(preview_app(std::slice::from_ref(&r)), Err(AppError::Refused(_))));
        assert!(matches!(close_app(std::slice::from_ref(&r)), Err(AppError::Refused(_))));
        assert!(matches!(trim_working_set(c.pid, c.create_time), Err(AppError::Refused(_))));
        let me = std::process::id();
        let mine = snap.iter().find(|p| p.pid == me).unwrap();
        let stale = Root { pid: me, create_time: (mine.create_time + 1).to_string() };
        assert!(matches!(preview_app(&[stale]), Err(AppError::Refused(_))));
        assert!(preview_app(&[]).is_err());
    }

    #[test]
    fn trims_the_working_set_of_our_own_child() {
        let (mut child, root) = spawn_ping(10);
        let (before, after) = trim_working_set(root.pid, root.ct().unwrap()).unwrap();
        assert!(after <= before, "{before} → {after}");
        end(root.pid, root.ct().unwrap(), true).unwrap();
        let _ = child.wait();
    }
}
