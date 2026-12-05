//! Startup programs: Run keys, Startup folders and at-logon scheduled tasks.
//! Enabled/disabled state comes from the `StartupApproved` keys that Windows'
//! own Startup apps page writes. Read-only: changes are handed off to Windows.

use crate::win::{from_wide_buf, wide};
use serde::Serialize;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_BINARY,
};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: String,
    /// "user" items can be changed without admin; "machine" items need admin.
    pub scope: &'static str,
    /// None when the enabled state could not be determined.
    pub enabled: Option<bool>,
    /// Startup impact is not measured by this app (Windows measures it with boot tracing).
    pub impact: &'static str,
    pub source: String,
    pub microsoft: bool,
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(root: HKEY, path: &str) -> Option<Key> {
    let w = wide(path);
    let mut h: HKEY = std::ptr::null_mut();
    (unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut h) } == ERROR_SUCCESS).then_some(Key(h))
}

/// All values of a key as (name, string data) or (name, binary data).
fn values(root: HKEY, path: &str) -> Vec<(String, u32, Vec<u8>)> {
    let Some(k) = open(root, path) else { return vec![] };
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 512];
        let mut nlen = name.len() as u32;
        let mut ty = 0u32;
        let mut data = vec![0u8; 8192];
        let mut dlen = data.len() as u32;
        let rc = unsafe { RegEnumValueW(k.0, i, name.as_mut_ptr(), &mut nlen, std::ptr::null(), &mut ty, data.as_mut_ptr(), &mut dlen) };
        if rc != ERROR_SUCCESS {
            break;
        }
        data.truncate(dlen as usize);
        out.push((String::from_utf16_lossy(&name[..nlen as usize]), ty, data));
    }
    out
}

fn reg_text(data: &[u8]) -> String {
    let u: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    from_wide_buf(&u)
}

/// StartupApproved binary: first byte even (02/06) = enabled, odd (03/07) = disabled.
pub fn approved_state(bytes: &[u8]) -> Option<bool> {
    bytes.first().map(|b| b % 2 == 0)
}

fn approved(root: HKEY, sub: &str) -> Vec<(String, bool)> {
    values(root, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{sub}"))
        .into_iter()
        .filter(|(_, ty, _)| *ty == REG_BINARY)
        .filter_map(|(n, _, d)| approved_state(&d).map(|e| (n.to_ascii_lowercase(), e)))
        .collect()
}

fn lookup(list: &[(String, bool)], name: &str) -> bool {
    // No entry means Windows treats it as enabled.
    list.iter().find(|(n, _)| n == &name.to_ascii_lowercase()).map(|(_, e)| *e).unwrap_or(true)
}

fn is_microsoft(cmd: &str) -> bool {
    let c = cmd.to_ascii_lowercase();
    c.contains("\\windows\\") && !c.contains("\\program files")
}

pub fn list() -> Vec<StartupItem> {
    let mut out = Vec::new();
    let run_sources = [
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run", "Registry: HKCU Run", "user", HKEY_CURRENT_USER, "Run"),
        (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run", "Registry: HKLM Run", "machine", HKEY_LOCAL_MACHINE, "Run"),
        (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", "Registry: HKLM Run (32-bit)", "machine", HKEY_LOCAL_MACHINE, "Run32"),
    ];
    for (root, path, loc, scope, aroot, asub) in run_sources {
        let appr = approved(aroot, asub);
        for (name, _ty, data) in values(root, path) {
            let command = reg_text(&data);
            if command.is_empty() {
                continue;
            }
            out.push(StartupItem {
                id: format!("{loc}|{name}"),
                enabled: Some(lookup(&appr, &name)),
                microsoft: is_microsoft(&command),
                name,
                command,
                location: loc.into(),
                scope,
                impact: "Not measured",
                source: format!("Registry {path}"),
            });
        }
    }

    let folders = [
        (std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\Startup")), "Startup folder (you)", "user", HKEY_CURRENT_USER),
        (std::env::var_os("ProgramData").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\StartUp")), "Startup folder (all users)", "machine", HKEY_LOCAL_MACHINE),
    ];
    for (dir, loc, scope, aroot) in folders {
        let Some(dir) = dir else { continue };
        let appr = approved(aroot, "StartupFolder");
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            out.push(StartupItem {
                id: format!("{loc}|{name}"),
                enabled: Some(lookup(&appr, &name)),
                command: e.path().display().to_string(),
                name: name.trim_end_matches(".lnk").to_string(),
                location: loc.into(),
                scope,
                impact: "Not measured",
                source: dir.display().to_string(),
                microsoft: false,
            });
        }
    }

    match logon_tasks() {
        Ok(tasks) => out.extend(tasks),
        Err(e) => tracing::warn!("logon task enumeration failed: {e}"),
    }
    out.sort_by(|a, b| a.microsoft.cmp(&b.microsoft).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Scheduled tasks with an at-logon trigger (Task Scheduler 2.0 COM API).
fn logon_tasks() -> windows::core::Result<Vec<StartupItem>> {
    use windows::core::{Interface, BSTR};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::TaskScheduler::*;

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        svc.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
        let mut out = Vec::new();
        let mut stack = vec![svc.GetFolder(&BSTR::from("\\"))?];
        while let Some(folder) = stack.pop() {
            if let Ok(subs) = folder.GetFolders(0) {
                let n = subs.Count().unwrap_or(0);
                for i in 1..=n {
                    if let Ok(f) = subs.get_Item(&VARIANT::from(i)) {
                        stack.push(f);
                    }
                }
            }
            let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) else { continue };
            let n = tasks.Count().unwrap_or(0);
            for i in 1..=n {
                let Ok(t) = tasks.get_Item(&VARIANT::from(i)) else { continue };
                let Ok(def) = t.Definition() else { continue };
                let Ok(trs) = def.Triggers() else { continue };
                let mut tc = 0i32;
                let _ = trs.Count(&mut tc);
                let mut logon = false;
                for j in 1..=tc {
                    if let Ok(tr) = trs.get_Item(j) {
                        let mut ty = TASK_TRIGGER_TYPE2::default();
                        if tr.Type(&mut ty).is_ok() && ty == TASK_TRIGGER_LOGON {
                            logon = true;
                        }
                    }
                }
                if !logon {
                    continue;
                }
                let path = t.Path().map(|b| b.to_string()).unwrap_or_default();
                let name = t.Name().map(|b| b.to_string()).unwrap_or_default();
                let en = t.Enabled().ok().map(|v| v.as_bool());
                let mut command = String::new();
                if let Ok(acts) = def.Actions() {
                    if let Ok(a) = acts.get_Item(1) {
                        if let Ok(ex) = a.cast::<IExecAction>() {
                            let mut p = BSTR::new();
                            let mut args = BSTR::new();
                            let _ = ex.Path(&mut p);
                            let _ = ex.Arguments(&mut args);
                            command = format!("{} {}", p, args).trim().to_string();
                        }
                    }
                }
                out.push(StartupItem {
                    id: format!("task|{path}"),
                    microsoft: path.starts_with("\\Microsoft\\"),
                    name,
                    command,
                    location: format!("Scheduled task (at logon) {path}"),
                    scope: "machine",
                    enabled: en,
                    impact: "Not measured",
                    source: "Task Scheduler 2.0 (ITaskService)".into(),
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_approved_bytes() {
        assert_eq!(approved_state(&[2, 0, 0, 0]), Some(true));
        assert_eq!(approved_state(&[6, 0, 0, 0]), Some(true));
        assert_eq!(approved_state(&[3, 0, 0, 0, 1, 2]), Some(false));
        assert_eq!(approved_state(&[7]), Some(false));
        assert_eq!(approved_state(&[]), None);
    }
}
