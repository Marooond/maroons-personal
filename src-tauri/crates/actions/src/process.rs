//! Process actions: end task / end tree, set priority. Every call re-verifies
//! that the PID still belongs to the same process (creation time) and
//! re-checks the protection rules immediately before acting.

use mp_collectors::process::{self as procs, RawProc};
use mp_collectors::protect;
use mp_core::AppError;
use serde::Serialize;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, STILL_ACTIVE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess, SetPriorityClass, TerminateProcess, ABOVE_NORMAL_PRIORITY_CLASS,
    BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
};

struct H(HANDLE);
impl Drop for H {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub pid: u32,
    pub name: String,
    pub create_time: String,
    pub exe: Option<String>,
}

fn open(pid: u32, access: u32) -> Result<H, AppError> {
    let h = unsafe { OpenProcess(access, 0, pid) };
    if h.is_null() {
        let e = unsafe { GetLastError() };
        return Err(if e == ERROR_ACCESS_DENIED {
            AppError::PermissionRequired("Windows denied access to this process. Ending it requires administrator.".into())
        } else {
            AppError::NotFound(format!("Process {pid} is no longer running."))
        });
    }
    Ok(H(h))
}

fn creation_time(h: &H) -> Option<u64> {
    let mut c = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut e, mut k, mut u) = (c, c, c);
    (unsafe { GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) } != 0).then(|| ((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64)
}

/// Whether the process behind `h` has an exit code within `ms` milliseconds.
fn exited_within(h: &H, ms: u64) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(h.0, &mut code) } != 0 && code != STILL_ACTIVE as u32 {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Finds the process in a fresh snapshot and checks it is the same one (PID reuse guard).
pub fn verify(pid: u32, create_time: u64) -> Result<RawProc, AppError> {
    let snap = procs::snapshot().map_err(|e| AppError::Internal(e.to_string()))?;
    let p = snap.into_iter().find(|p| p.pid == pid).ok_or_else(|| AppError::NotFound(format!("Process {pid} is no longer running.")))?;
    if p.create_time != create_time {
        return Err(AppError::Refused(format!(
            "PID {pid} now belongs to a different process ({}). The original has exited. Nothing was done.",
            p.name
        )));
    }
    Ok(p)
}

fn is_critical(pid: u32) -> Option<bool> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut c = 0;
    (unsafe { IsProcessCritical(h.0, &mut c) } != 0).then_some(c != 0)
}

/// The protection gate. Pure inputs so the golden tests can drive it.
pub fn authorize_end(name: &str, pid: u32, critical: Option<bool>, self_pid: u32) -> Result<(), AppError> {
    match protect::reason(name, pid, critical, self_pid) {
        Some(why) => Err(AppError::Refused(format!("{name} is protected: {why}"))),
        None => Ok(()),
    }
}

/// Descendants of `pid` (children created after their parent, to avoid PID-reuse confusion), deepest first.
pub fn descendants(all: &[RawProc], pid: u32, create_time: u64) -> Vec<RawProc> {
    let mut out = Vec::new();
    let mut frontier = vec![(pid, create_time)];
    while let Some((p, ct)) = frontier.pop() {
        for c in all.iter().filter(|c| c.ppid == p && c.create_time >= ct && c.pid != p) {
            if out.iter().any(|x: &RawProc| x.pid == c.pid) {
                continue;
            }
            out.push(c.clone());
            frontier.push((c.pid, c.create_time));
        }
    }
    out.reverse();
    out
}

/// What End task / End tree would close, for the confirmation dialog.
pub fn preview_end(pid: u32, create_time: u64, tree: bool) -> Result<(Target, Vec<Target>), AppError> {
    let p = verify(pid, create_time)?;
    authorize_end(&p.name, pid, is_critical(pid), std::process::id())?;
    let exe = procs::open_limited(pid).and_then(|h| {
        let h = H(h);
        procs::exe_path(h.0)
    });
    let target = Target { pid, name: p.name.clone(), create_time: p.create_time.to_string(), exe };
    let mut children = Vec::new();
    if tree {
        let snap = procs::snapshot().map_err(|e| AppError::Internal(e.to_string()))?;
        for c in descendants(&snap, pid, create_time) {
            if let Some(why) = protect::reason(&c.name, c.pid, is_critical(c.pid), std::process::id()) {
                return Err(AppError::Refused(format!("The tree includes protected process {} (PID {}): {why}", c.name, c.pid)));
            }
            children.push(Target { pid: c.pid, name: c.name, create_time: c.create_time.to_string(), exe: None });
        }
    }
    Ok((target, children))
}

fn terminate_one(pid: u32, create_time: u64) -> Result<String, AppError> {
    let p = verify(pid, create_time)?;
    authorize_end(&p.name, pid, is_critical(pid), std::process::id())?;
    let h = open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)?;
    // Re-check identity on the handle we will actually use.
    if creation_time(&h) != Some(create_time) {
        return Err(AppError::Refused(format!("PID {pid} changed owner before it could be ended. Nothing was done.")));
    }
    if unsafe { TerminateProcess(h.0, 1) } == 0 {
        let e = unsafe { GetLastError() };
        // A process that is already exiting (e.g. `cmd` after its children were ended)
        // refuses TerminateProcess with ACCESS_DENIED. If it finishes exiting, it ended.
        if e == ERROR_ACCESS_DENIED && exited_within(&h, 1000) {
            return Ok(p.name);
        }
        return Err(if e == ERROR_ACCESS_DENIED {
            AppError::PermissionRequired(format!("Windows refused to end {} (PID {pid}). Requires administrator.", p.name))
        } else {
            AppError::Internal(format!("TerminateProcess failed with error {e}"))
        });
    }
    Ok(p.name)
}

/// Ends a process (and optionally its tree, children first). Returns what was ended.
pub fn end(pid: u32, create_time: u64, tree: bool) -> Result<Vec<String>, AppError> {
    let mut ended = Vec::new();
    if tree {
        let snap = procs::snapshot().map_err(|e| AppError::Internal(e.to_string()))?;
        for c in descendants(&snap, pid, create_time) {
            match terminate_one(c.pid, c.create_time) {
                Ok(n) => ended.push(format!("{n} ({})", c.pid)),
                Err(AppError::NotFound(_)) => {} // already exited with its parent
                Err(e) => return Err(e),
            }
        }
    }
    match terminate_one(pid, create_time) {
        Ok(n) => ended.push(format!("{n} ({pid})")),
        // Ending the children can make the parent exit by itself (e.g. `cmd /c`).
        Err(AppError::NotFound(_)) if tree && !ended.is_empty() => ended.push(format!("PID {pid} (exited when its children ended)")),
        Err(e) => return Err(e),
    }
    Ok(ended)
}

pub fn priority_class(name: &str) -> Option<u32> {
    Some(match name {
        "idle" => IDLE_PRIORITY_CLASS,
        "below_normal" => BELOW_NORMAL_PRIORITY_CLASS,
        "normal" => NORMAL_PRIORITY_CLASS,
        "above_normal" => ABOVE_NORMAL_PRIORITY_CLASS,
        "high" => HIGH_PRIORITY_CLASS,
        // Realtime is deliberately not offered: it can starve the system.
        _ => return None,
    })
}

pub fn set_priority(pid: u32, create_time: u64, priority: &str) -> Result<String, AppError> {
    let class = priority_class(priority).ok_or_else(|| AppError::Invalid(format!("unsupported priority '{priority}'")))?;
    let p = verify(pid, create_time)?;
    if protect::reason(&p.name, pid, is_critical(pid), std::process::id()).is_some() {
        return Err(AppError::Refused(format!("{} is a protected Windows process; its priority is left alone.", p.name)));
    }
    let h = open(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION)?;
    if creation_time(&h) != Some(create_time) {
        return Err(AppError::Refused("Process changed before the priority could be set.".into()));
    }
    if unsafe { SetPriorityClass(h.0, class) } == 0 {
        return Err(AppError::PermissionRequired(format!("Windows refused to change the priority of {}. Requires administrator.", p.name)));
    }
    // Verify by reading back.
    match procs::priority_of(pid) {
        Some(now) if now == priority => Ok(p.name),
        Some(now) => Err(AppError::Internal(format!("Priority reads back as {now}, not {priority}"))),
        None => Ok(p.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(pid: u32, ppid: u32, ct: u64, name: &str) -> RawProc {
        RawProc {
            pid,
            ppid,
            name: name.into(),
            create_time: ct,
            cpu_time_100ns: 0,
            threads: 1,
            handles: 1,
            session: 1,
            working_set: 0,
            private_ws: 0,
            private_bytes: 0,
            read_bytes: 0,
            write_bytes: 0,
            other_bytes: 0,
            base_priority: 8,
        }
    }

    /// Golden safety test: the app cannot end a protected process.
    #[test]
    fn golden_cannot_end_protected_processes() {
        for n in ["System", "Registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "dwm.exe", "MsMpEng.exe"] {
            assert!(matches!(authorize_end(n, 1000, None, 1), Err(AppError::Refused(_))), "{n}");
        }
        assert!(authorize_end("svchost.exe", 1000, Some(true), 1).is_err());
        assert!(authorize_end("anything.exe", 1000, Some(true), 1).is_err());
        assert!(authorize_end("notepad.exe", 4, None, 1).is_err());
        assert!(authorize_end("maroons-personal.exe", 42, None, 42).is_err());
        assert!(authorize_end("notepad.exe", 1000, Some(false), 1).is_ok());
    }

    /// Golden safety test: ending the real csrss.exe is refused before any handle is opened.
    #[test]
    fn golden_real_csrss_is_refused() {
        let snap = procs::snapshot().unwrap();
        let c = snap.iter().find(|p| p.name.eq_ignore_ascii_case("csrss.exe")).expect("csrss running");
        let r = end(c.pid, c.create_time, false);
        assert!(matches!(r, Err(AppError::Refused(_))), "{r:?}");
        assert!(procs::snapshot().unwrap().iter().any(|p| p.pid == c.pid), "csrss must still be running");
    }

    #[test]
    fn stale_create_time_is_refused() {
        let me = std::process::id();
        let snap = procs::snapshot().unwrap();
        let p = snap.iter().find(|p| p.pid == me).unwrap();
        assert!(matches!(verify(me, p.create_time + 1), Err(AppError::Refused(_))));
        assert!(verify(me, p.create_time).is_ok());
    }

    #[test]
    fn descendants_deepest_first_and_reuse_safe() {
        let all = vec![raw(1, 0, 10, "root"), raw(2, 1, 20, "child"), raw(3, 2, 30, "grandchild"), raw(4, 1, 5, "older-reused-pid")];
        let d = descendants(&all, 1, 10);
        let pids: Vec<u32> = d.iter().map(|p| p.pid).collect();
        assert_eq!(pids, vec![3, 2]);
    }

    /// End-to-end on a process this test spawned itself.
    #[test]
    fn ends_a_process_we_spawned() {
        let mut child = std::process::Command::new("cmd.exe").args(["/c", "ping -n 30 127.0.0.1 >nul"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let pid = child.id();
        let ct = procs::snapshot().unwrap().into_iter().find(|p| p.pid == pid).unwrap().create_time;
        let (t, kids) = preview_end(pid, ct, true).unwrap();
        assert_eq!(t.name.to_ascii_lowercase(), "cmd.exe");
        assert!(kids.iter().any(|k| k.name.eq_ignore_ascii_case("ping.exe")));
        let ended = end(pid, ct, true).unwrap();
        assert!(ended.len() >= 2, "{ended:?}");
        let status = child.wait().unwrap();
        assert!(!status.success());
    }

    #[test]
    fn priority_set_and_read_back_on_own_child() {
        let mut child = std::process::Command::new("cmd.exe").args(["/c", "ping -n 10 127.0.0.1 >nul"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let pid = child.id();
        let ct = procs::snapshot().unwrap().into_iter().find(|p| p.pid == pid).unwrap().create_time;
        set_priority(pid, ct, "below_normal").unwrap();
        assert_eq!(procs::priority_of(pid), Some("below_normal"));
        assert!(set_priority(pid, ct, "realtime").is_err());
        end(pid, ct, true).unwrap();
        let _ = child.wait();
    }
}
