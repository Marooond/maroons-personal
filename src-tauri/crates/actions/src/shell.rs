//! Hand-offs to Windows: Settings pages, Explorer, URLs. Only allow-listed
//! targets can be opened, so a caller can't turn this into "run anything".

use mp_core::AppError;
use std::path::Path;

/// Windows Settings pages this app hands off to.
pub const SETTINGS_PAGES: &[&str] = &[
    "ms-settings:powersleep",
    "ms-settings:startupapps",
    "ms-settings:appsfeatures",
    "ms-settings:storagesense",
    "ms-settings:network-status",
    "ms-settings:network-wifi",
    "ms-settings:windowsupdate",
    "ms-settings:windowsdefender",
    "ms-settings:display",
    "ms-settings:batterysaver",
    "ms-settings:privacy",
    "ms-settings:troubleshoot",
    "ms-settings:recovery",
    "ms-settings:about",
];

pub fn open_settings(page: &str) -> Result<(), AppError> {
    if !SETTINGS_PAGES.contains(&page) {
        return Err(AppError::Invalid(format!("'{page}' is not an allowed Settings page")));
    }
    std::process::Command::new("explorer.exe").arg(page).spawn().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

/// Opens Explorer with the file selected (or the folder itself).
pub fn reveal(path: &Path) -> Result<(), AppError> {
    if !path.exists() {
        return Err(AppError::NotFound(path.display().to_string()));
    }
    let mut c = std::process::Command::new("explorer.exe");
    if path.is_file() {
        c.arg(format!("/select,{}", path.display()));
    } else {
        c.arg(path);
    }
    c.spawn().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

/// Web pages the app may open in the default browser (documentation for hand-offs).
pub const LINKS: &[(&str, &str)] = &[("rammap", "https://learn.microsoft.com/sysinternals/downloads/rammap")];

pub fn open_link(id: &str) -> Result<(), AppError> {
    let (_, url) = LINKS.iter().find(|(k, _)| *k == id).ok_or_else(|| AppError::Invalid(format!("unknown link {id}")))?;
    std::process::Command::new("explorer.exe").arg(url).spawn().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

/// Built-in Windows tools this app may open (task scheduler, device manager…).
pub const TOOLS: &[(&str, &str)] = &[
    ("taskschd", "taskschd.msc"),
    ("devmgmt", "devmgmt.msc"),
    ("eventvwr", "eventvwr.msc"),
    ("resmon", "resmon.exe"),
    ("perfmon", "perfmon.exe"),
    ("taskmgr", "taskmgr.exe"),
];

pub fn open_tool(id: &str) -> Result<(), AppError> {
    let (_, cmd) = TOOLS.iter().find(|(k, _)| *k == id).ok_or_else(|| AppError::Invalid(format!("unknown tool {id}")))?;
    let r = if cmd.ends_with(".msc") {
        std::process::Command::new("mmc.exe").arg(cmd).spawn()
    } else {
        std::process::Command::new(cmd).spawn()
    };
    r.map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_allow_listed_settings_pages() {
        assert!(open_settings("calc.exe").is_err());
        assert!(open_settings("ms-settings:../../x").is_err());
        assert!(open_tool("cmd").is_err());
    }
}
