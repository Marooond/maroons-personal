//! Protected-process rules. Used to show a lock in the UI and enforced again
//! by `mp-actions` immediately before any termination.

/// Processes that must never be ended from this app, with the reason shown to the user.
const PROTECTED: &[(&str, &str)] = &[
    ("system idle process", "Not a real process: it represents idle CPU time."),
    ("system", "The Windows kernel. Ending it would crash Windows."),
    ("registry", "Holds the registry in memory for the kernel."),
    ("secure system", "Virtualisation-based security (VBS) process."),
    ("memory compression", "Holds Windows' compressed memory store."),
    ("smss.exe", "Session Manager: starts Windows sessions. Ending it crashes Windows."),
    ("csrss.exe", "Client/Server Runtime: critical; ending it crashes Windows (blue screen)."),
    ("wininit.exe", "Windows start-up process: critical; ending it crashes Windows."),
    ("winlogon.exe", "Handles sign-in and Ctrl+Alt+Del: critical; ending it signs you out or crashes Windows."),
    ("services.exe", "Service Control Manager: critical; ending it crashes Windows."),
    ("lsass.exe", "Local Security Authority: critical; ending it forces a restart."),
    ("lsaiso.exe", "Credential Guard isolated LSA (VBS)."),
    ("dwm.exe", "Desktop Window Manager: draws every window on screen."),
    ("msmpeng.exe", "Microsoft Defender antivirus engine (protected by Windows)."),
    ("mpdefendercoreservice.exe", "Microsoft Defender core service (protected by Windows)."),
];

/// Returns why a process is protected, or `None` if it may be ended (after confirmation).
pub fn reason(name: &str, pid: u32, critical: Option<bool>, self_pid: u32) -> Option<&'static str> {
    if pid == 0 || pid == 4 {
        return Some("Core Windows process (PID 0/4). Ending it is not possible or would crash Windows.");
    }
    if pid == self_pid {
        return Some("This is Maroon's Personal itself. Quit it from the tray menu instead.");
    }
    let lower = name.to_ascii_lowercase();
    if let Some((_, why)) = PROTECTED.iter().find(|(n, _)| *n == lower) {
        return Some(why);
    }
    if critical == Some(true) {
        return Some(if lower == "svchost.exe" {
            "This service host is marked critical by Windows (IsProcessCritical). Ending it would crash Windows."
        } else {
            "Windows marks this process as critical (IsProcessCritical). Ending it would crash Windows."
        });
    }
    None
}

pub fn protected_names() -> impl Iterator<Item = &'static str> {
    PROTECTED.iter().map(|(n, _)| *n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_list_is_protected_case_insensitively() {
        for n in ["System", "Registry", "smss.exe", "CSRSS.EXE", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "dwm.exe", "MsMpEng.exe"] {
            assert!(reason(n, 1234, None, 1).is_some(), "{n} must be protected");
        }
    }

    #[test]
    fn svchost_only_when_critical() {
        assert!(reason("svchost.exe", 900, Some(false), 1).is_none());
        assert!(reason("svchost.exe", 900, None, 1).is_none());
        assert!(reason("svchost.exe", 900, Some(true), 1).is_some());
    }

    #[test]
    fn any_critical_process_and_self_and_pid_0_4() {
        assert!(reason("whatever.exe", 77, Some(true), 1).is_some());
        assert!(reason("notepad.exe", 0, None, 1).is_some());
        assert!(reason("notepad.exe", 4, None, 1).is_some());
        assert!(reason("maroons-personal.exe", 555, None, 555).is_some());
        assert!(reason("notepad.exe", 555, Some(false), 1).is_none());
    }
}
