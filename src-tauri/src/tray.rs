//! System tray: live stats tooltip, open, quick profile switch, pause automations, quit.

use crate::telemetry::FrameHook;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub const TRAY_ID: &str = "main-tray";

static PAUSE_ITEM: OnceLock<CheckMenuItem<Wry>> = OnceLock::new();

pub fn create(app: &AppHandle, paused: bool) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Maroon's Personal", true, None::<&str>)?;
    let p_bal = MenuItem::with_id(app, "profile:balanced", "Balanced", true, None::<&str>)?;
    let p_perf = MenuItem::with_id(app, "profile:performance", "Performance", true, None::<&str>)?;
    let p_quiet = MenuItem::with_id(app, "profile:quiet", "Quiet", true, None::<&str>)?;
    let profiles = Submenu::with_items(app, "Switch profile…", true, &[&p_bal, &p_perf, &p_quiet])?;
    // Quick actions open the app's own confirmation dialog; nothing runs from the menu directly.
    let q = |id: &str, label: &str| MenuItem::with_id(app, format!("quick:{id}"), label, true, None::<&str>);
    let (q1, q2, q3, q4, q5) = (
        q("clean", "Clean safe junk…")?,
        q("bin", "Empty Recycle Bin…")?,
        q("heaviest", "Close heaviest app…")?,
        q("explorer", "Restart Explorer…")?,
        q("dns", "Flush DNS…")?,
    );
    let quick = Submenu::with_items(app, "Quick actions", true, &[&q1, &q2, &q3, &q4, &q5])?;
    let pause = CheckMenuItem::with_id(app, "pause", "Pause automations", true, paused, None::<&str>)?;
    let _ = PAUSE_ITEM.set(pause.clone());
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quick, &profiles, &pause, &PredefinedMenuItem::separator(app)?, &quit])?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("Maroon's Personal")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| {
            let id = ev.id().as_ref().to_string();
            match id.as_str() {
                "open" => crate::show_main(app),
                "quit" => {
                    tracing::info!("quit from tray");
                    app.exit(0);
                }
                "pause" => {
                    let st = app.state::<std::sync::Arc<crate::state::AppState>>();
                    let now = !st.settings().automations_paused;
                    let _ = crate::commands::automation::set_automations_paused(app.clone(), st, now);
                }
                p if p.starts_with("profile:") => {
                    // Profiles always show their before/after diff, so this opens the app's dialog.
                    crate::show_main(app);
                    let _ = app.emit("tray-profile", p.trim_start_matches("profile:"));
                }
                q if q.starts_with("quick:") => {
                    crate::show_main(app);
                    let _ = app.emit("tray-quick", q.trim_start_matches("quick:"));
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                crate::show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn sync_pause(_app: &AppHandle, paused: bool) {
    if let Some(i) = PAUSE_ITEM.get() {
        let _ = i.set_checked(paused);
    }
}

/// Updates the tray tooltip with live stats at most every 5 s.
pub fn tooltip_hook() -> FrameHook {
    let mut last = Instant::now() - Duration::from_secs(60);
    let mut cpu: Option<f64> = None;
    let mut ram: Option<f64> = None;
    let mut gpu: Option<f64> = None;
    Box::new(move |app, frame| {
        for (k, v) in &frame.metrics {
            match k.as_str() {
                "cpu.total" => cpu = Some(*v),
                "memory.usedPercent" => ram = Some(*v),
                "gpu.maxUtil" => gpu = Some(*v),
                _ => {}
            }
        }
        if last.elapsed() < Duration::from_secs(5) {
            return;
        }
        last = Instant::now();
        let f = |v: Option<f64>| v.map(|x| format!("{x:.0}%")).unwrap_or_else(|| "N/A".into());
        let text = format!("Maroon's Personal\nCPU {} · RAM {} · GPU {}", f(cpu), f(ram), f(gpu));
        if let Some(t) = app.tray_by_id(TRAY_ID) {
            let _ = t.set_tooltip(Some(text));
        }
    })
}
