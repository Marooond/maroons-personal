//! Applications: list, open folder, desktop shortcut, and uninstall hand-off.
//! Uninstall only ever launches the app's own UninstallString unchanged (the
//! vendor uninstaller UI) or opens Windows Settings. Never silent.

use super::internal;
use crate::state::AppState;
use mp_actions::{Action, Issued};
use mp_collectors::apps::{self, InstalledApp};
use mp_core::AppError;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

fn cache() -> &'static Mutex<Vec<InstalledApp>> {
    static C: OnceLock<Mutex<Vec<InstalledApp>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Vec::new()))
}

#[tauri::command]
pub async fn get_apps() -> Result<Value, AppError> {
    tauri::async_runtime::spawn_blocking(|| {
        let (list, store_err) = apps::list();
        let startup: Vec<String> = mp_collectors::startup::list().into_iter().map(|s| s.command.to_ascii_lowercase()).collect();
        let rows: Vec<Value> = list
            .iter()
            .map(|a| {
                let starts = a.install_location.as_deref().map(|l| l.to_ascii_lowercase()).filter(|l| l.len() > 3).is_some_and(|l| startup.iter().any(|c| c.contains(&l)));
                let mut v = serde_json::to_value(a).unwrap_or_default();
                v["runsAtStartup"] = json!(starts);
                v
            })
            .collect();
        *cache().lock() = list;
        Ok(json!({ "apps": rows, "storeError": store_err }))
    })
    .await
    .map_err(internal)?
}

fn find(id: &str) -> Result<InstalledApp, AppError> {
    if let Some(a) = cache().lock().iter().find(|a| a.id == id) {
        return Ok(a.clone());
    }
    apps::list().0.into_iter().find(|a| a.id == id).ok_or_else(|| AppError::NotFound("That app is no longer installed".into()))
}

#[tauri::command]
pub fn open_app_folder(id: String) -> Result<(), AppError> {
    let a = find(&id)?;
    let loc = a.install_location.ok_or_else(|| AppError::NotFound("This app does not report an install folder".into()))?;
    mp_actions::shell::reveal(Path::new(&loc))
}

#[tauri::command]
pub fn create_desktop_shortcut(id: String) -> Result<String, AppError> {
    let a = find(&id)?;
    let (target, args) = match (&a.icon_exe, &a.app_user_model_id) {
        (Some(exe), _) if Path::new(exe).is_file() => (exe.clone(), String::new()),
        (_, Some(aumid)) => ("explorer.exe".to_string(), format!("shell:AppsFolder\\{aumid}")),
        _ => return Err(AppError::Unsupported("This app does not say which program to start, so no shortcut can be made".into())),
    };
    let desktop = desktop_dir().ok_or_else(|| AppError::Internal("Desktop folder not found".into()))?;
    let safe: String = a.name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let lnk = desktop.join(format!("{safe}.lnk"));
    if lnk.exists() {
        return Err(AppError::Refused(format!("A shortcut named {safe}.lnk already exists on the Desktop; it was left as is")));
    }
    write_shortcut(&lnk, &target, &args).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(lnk.display().to_string())
}

fn desktop_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    unsafe {
        if SHGetKnownFolderPath(&FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut p) != 0 || p.is_null() {
            return None;
        }
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p.cast());
        Some(PathBuf::from(s))
    }
}

fn write_shortcut(lnk: &Path, target: &str, args: &str) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        if !args.is_empty() {
            link.SetArguments(&HSTRING::from(args))?;
        }
        if let Some(dir) = Path::new(target).parent().filter(|d| d.is_dir()) {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        let pf: IPersistFile = link.cast()?;
        pf.Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

#[tauri::command]
pub fn prepare_uninstall(state: S, id: String) -> Result<Issued, AppError> {
    let a = find(&id)?;
    if !a.can_uninstall {
        return Err(AppError::Refused(format!("{} cannot be uninstalled from here (Windows marks it as not removable)", a.name)));
    }
    let preview = if a.id.starts_with("msix:") {
        json!({
            "title": format!("Uninstall {}?", a.name),
            "target": { "name": a.name },
            "note": "This opens Windows Settings → Installed apps, where you uninstall it with Windows' own button. Nothing is removed by this app.",
        })
    } else {
        json!({
            "title": format!("Uninstall {}?", a.name),
            "target": { "name": a.name },
            "note": format!("This starts {}'s own uninstaller ({}). Follow its steps; you can still cancel there. Nothing is removed silently.", a.publisher.as_deref().unwrap_or("the vendor"), a.uninstall_kind),
            "warning": "Windows may ask for administrator permission for the uninstaller.",
        })
    };
    Ok(state.tokens.issue(Action::Custom { name: "uninstall_app".into(), payload: json!({ "id": a.id, "name": a.name }) }, preview))
}

/// Re-reads the UninstallString fresh from the registry by id and launches it unchanged.
pub fn execute_uninstall(payload: &Value) -> Result<(String, Value), AppError> {
    let id = payload["id"].as_str().unwrap_or_default();
    let name = payload["name"].as_str().unwrap_or_default().to_string();
    if id.starts_with("msix:") {
        mp_actions::shell::open_settings("ms-settings:appsfeatures")?;
        return Ok((format!("Opened Windows Settings to uninstall {name}"), json!({ "handoff": "ms-settings:appsfeatures" })));
    }
    let fresh = apps::registry_apps().into_iter().find(|a| a.id == id).ok_or_else(|| AppError::NotFound(format!("{name} is no longer installed")))?;
    let cmd = fresh.uninstall_string.ok_or_else(|| AppError::Refused("No uninstaller is registered for this app".into()))?;
    let (file, params) = apps::split_command(&cmd).ok_or_else(|| AppError::Invalid("unreadable uninstall command".into()))?;
    shell_execute(&file, &params)?;
    Ok((format!("Started the uninstaller for {name}"), json!({ "command": cmd, "handoff": "vendor uninstaller" })))
}

fn shell_execute(file: &str, params: &str) -> Result<(), AppError> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verb, f, p) = (w("open"), w(file), w(params));
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), f.as_ptr(), if params.is_empty() { std::ptr::null() } else { p.as_ptr() }, std::ptr::null(), SW_SHOWNORMAL) };
    if (r as isize) <= 32 {
        return Err(AppError::Internal(format!("Windows could not start the uninstaller (code {})", r as isize)));
    }
    Ok(())
}

pub fn shell_open(file: &str, params: &str) -> Result<(), AppError> {
    shell_execute(file, params)
}
