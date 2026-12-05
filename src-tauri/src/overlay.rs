//! Game overlay window and opt-in global hotkeys.
//! The overlay is a separate always-on-top, click-through, transparent window.
//! It draws over windowed and borderless games, not exclusive fullscreen.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub const LABEL: &str = "overlay";

pub fn show(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(LABEL) {
        w.show()?;
        return Ok(());
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Maroon's Personal overlay")
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .shadow(false)
        .focused(false)
        .visible(false)
        .inner_size(230.0, 150.0)
        .position(16.0, 16.0)
        .build()?;
    w.set_ignore_cursor_events(true)?;
    w.show()?;
    Ok(())
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.close();
    }
}

pub fn toggle(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some() {
        hide(app);
    } else if let Err(e) = show(app) {
        tracing::warn!("overlay failed to open: {e}");
    }
}

/// (Re)registers the opt-in hotkeys from settings. Nothing is registered by default.
pub fn apply_hotkeys(app: &AppHandle, s: &mp_settings::Settings) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if s.overlay.enabled && !s.overlay.hotkey.is_empty() {
        let r = gs.on_shortcut(s.overlay.hotkey.as_str(), |app, _sc, ev| {
            if ev.state() == ShortcutState::Pressed {
                toggle(app);
            }
        });
        if let Err(e) = r {
            tracing::warn!("overlay hotkey {} not registered: {e}", s.overlay.hotkey);
        }
    }
    if let Some(hk) = s.global_hotkey.as_deref().filter(|h| !h.is_empty()) {
        let r = gs.on_shortcut(hk, |app, _sc, ev| {
            if ev.state() == ShortcutState::Pressed {
                match app.get_webview_window("main") {
                    Some(w) if w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) => {
                        let _ = w.hide();
                    }
                    _ => crate::show_main(app),
                }
            }
        });
        if let Err(e) = r {
            tracing::warn!("show/hide hotkey {hk} not registered: {e}");
        }
    }
}
