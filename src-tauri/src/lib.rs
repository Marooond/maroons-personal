mod activity;
mod automation;
mod commands;
mod games;
mod jobs;
mod logging;
mod overlay;
mod state;
mod telemetry;
mod tray;

use parking_lot::{Mutex, RwLock};
use state::AppState;
use std::sync::Arc;
use tauri::{Emitter, Manager, WindowEvent};

/// The first time the window is hidden to the tray, say so: the app is still
/// running, and how to stop it completely. Shown once, then remembered.
fn tray_hint_once(app: &tauri::AppHandle, state: &AppState) {
    let mut s = state.settings();
    if s.tray_hint_shown {
        return;
    }
    s.tray_hint_shown = true;
    if let Err(e) = state.store.set_json("settings", &s) {
        tracing::warn!("could not save tray hint flag: {e:#}");
        return;
    }
    *state.settings.write() = s;
    let _ = app.emit("settings-changed", ());
    use tauri_plugin_notification::NotificationExt;
    let _ = app
        .notification()
        .builder()
        .title("Still running in the tray")
        .body("Maroon's Personal keeps monitoring from the tray. To stop it completely, right-click the tray icon and choose Quit. Change this in Settings → Startup.")
        .show();
}

pub fn run() {
    logging::init();
    tracing::info!("Maroon's Personal {} starting", env!("CARGO_PKG_VERSION"));

    let db_path = logging::app_dir().join("data").join("maroons.db");
    let store = match mp_store::Store::open(&db_path) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            tracing::error!("database open failed ({e:#}); using in-memory store for this session");
            Arc::new(mp_store::Store::open_in_memory().expect("in-memory store"))
        }
    };
    let settings: mp_settings::Settings = store
        .get_json("settings")
        .ok()
        .flatten()
        .and_then(|s: mp_settings::Settings| s.sanitized().ok())
        .unwrap_or_default();

    let previous_crash = std::fs::read_to_string(logging::crash_marker()).ok();
    if previous_crash.is_some() {
        let _ = std::fs::remove_file(logging::crash_marker());
    }

    let start_minimized = settings.start_minimized || std::env::args().any(|a| a == "--minimized");
    let state = Arc::new(AppState {
        store,
        settings: RwLock::new(settings),
        ring: Mutex::new(mp_store::RingBuffer::new(10 * 60 * 1000)),
        latest: RwLock::new(Default::default()),
        latest_errors: RwLock::new(Default::default()),
        capabilities: RwLock::new(Vec::new()),
        telemetry_tx: Mutex::new(None),
        elevated: mp_collectors::win::is_elevated(),
        previous_crash,
        tokens: mp_actions::Tokens::default(),
        jobs: Arc::new(jobs::Jobs::default()),
        games: Default::default(),
        auto: Default::default(),
        activity: Default::default(),
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(state.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            tray::create(&handle, state.settings().automations_paused)?;
            telemetry::spawn(handle.clone(), state.clone(), vec![tray::tooltip_hook(), automation::alert_hook(state.clone())]);
            automation::spawn(handle.clone(), state.clone());
            games::spawn(handle.clone(), state.clone());
            activity::spawn(state.clone());
            {
                // A restore point still saved here means the app did not quit
                // cleanly last time: put the original performance settings back.
                let st = state.clone();
                let h = handle.clone();
                std::thread::spawn(move || {
                    match commands::performance::revert_on_exit(&h, &st) {
                        Ok(true) => tracing::info!("profile reverted after an unclean exit"),
                        Ok(false) => {}
                        Err(e) => tracing::warn!("profile revert at start-up: {e}"),
                    }
                    commands::storage::purge_old_safety_net(&st);
                    match commands::perf::restore(&st) {
                        Ok(true) => tracing::info!("performance settings restored after an unclean exit"),
                        Ok(false) => {}
                        Err(e) => tracing::warn!("restore at start-up: {e}"),
                    }
                });
            }
            overlay::apply_hotkeys(&handle, &state.settings());
            if start_minimized {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    let st = window.app_handle().state::<Arc<AppState>>();
                    if st.settings.read().close_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                        tray_hint_once(window.app_handle(), &st);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::core::get_settings,
            commands::core::set_settings,
            commands::core::get_latest,
            commands::core::get_capabilities,
            commands::core::get_history,
            commands::core::get_app_info,
            commands::core::log_frontend,
            commands::core::open_log_folder,
            commands::core::open_data_folder,
            commands::core::set_collector_enabled,
            commands::core::list_layouts,
            commands::core::get_layout,
            commands::core::save_layout,
            commands::core::delete_layout,
            commands::core::get_events,
            commands::hardware::get_inventory,
            commands::hardware::get_elevation,
            commands::actions::confirm_action,
            commands::actions::cancel_action,
            commands::processes::demand_collector,
            commands::processes::prepare_end_process,
            commands::processes::prepare_set_priority,
            commands::processes::get_process_details,
            commands::processes::reveal_process,
            commands::performance::list_profiles,
            commands::performance::save_profile,
            commands::performance::delete_profile,
            commands::performance::prepare_apply_profile,
            commands::performance::prepare_revert_profile,
            commands::performance::get_startup_items,
            commands::performance::open_settings_page,
            commands::performance::open_windows_tool,
            commands::storage::get_drives,
            commands::storage::get_job,
            commands::storage::cancel_job,
            commands::storage::start_space_scan,
            commands::storage::scan_folder_node,
            commands::storage::reveal_path,
            commands::storage::start_duplicate_scan,
            commands::storage::prepare_delete_files,
            commands::storage::start_cleanup_preview,
            commands::storage::prepare_cleanup,
            commands::storage::get_recycle_bin,
            commands::storage::prepare_empty_recycle_bin,
            commands::storage::prepare_undo_removal,
            commands::storage::get_undone_removals,
            commands::storage::get_safety_net,
            commands::storage::get_old_downloads,
            commands::storage::prepare_safety_net,
            commands::network::get_network_details,
            commands::network::get_connections,
            commands::network::start_diagnostics,
            commands::network::start_ping,
            commands::network::start_traceroute,
            commands::network::get_bandwidth_totals,
            commands::apps::get_apps,
            commands::apps::open_app_folder,
            commands::apps::create_desktop_shortcut,
            commands::apps::prepare_uninstall,
            commands::games::get_games,
            commands::games::get_game_art,
            commands::games::launch_game,
            commands::games::add_manual_game,
            commands::games::remove_manual_game,
            commands::games::set_game_profile,
            commands::games::set_game_tracking,
            commands::games::get_game_sessions,
            commands::games::set_overlay_visible,
            commands::automation::list_rules,
            commands::automation::save_rule,
            commands::automation::delete_rule,
            commands::automation::set_rule_enabled,
            commands::automation::run_rule_now,
            commands::automation::preview_rule,
            commands::automation::prepare_approve_rule,
            commands::automation::get_runs,
            commands::automation::prepare_undo_run,
            commands::automation::dismiss_pending,
            commands::automation::get_pending,
            commands::automation::set_automations_paused,
            commands::automation::list_alert_rules,
            commands::automation::save_alert_rules,
            commands::automation::snooze_alert,
            commands::automation::get_alert_history,
            commands::reports::build_report,
            commands::reports::export_report,
            commands::reports::open_reports_folder,
            commands::data::backup_now,
            commands::data::prepare_restore,
            commands::data::export_settings,
            commands::data::prepare_import_settings,
            commands::data::prepare_clear_history,
            commands::ai::ai_status,
            commands::ai::set_ai_key,
            commands::ai::delete_ai_key,
            commands::ai::prepare_ai,
            commands::ai::cancel_ai,
            commands::ai::send_ai,
            commands::toolkit::get_leak_watch,
            commands::gpu::get_dual_gpu,
            commands::gpu::prepare_gpu_prefs,
            commands::perf::get_perf,
            commands::perf::get_perf_live,
            commands::perf::stop_perf_live,
            commands::perf::prepare_perf_mode,
            commands::perf::prepare_perf_restore,
            commands::perf::prepare_perf_helper,
            commands::toolkit::get_app_usage,
            commands::toolkit::get_heaviest_app,
            commands::toolkit::prepare_end_app,
            commands::toolkit::prepare_close_app,
            commands::toolkit::prepare_restart_app,
            commands::toolkit::prepare_app_priority,
            commands::toolkit::prepare_trim_working_set,
            commands::toolkit::prepare_restart_explorer,
            commands::toolkit::prepare_flush_dns,
            commands::toolkit::open_help_link,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Maroon's Personal")
        .run(|app, event| {
            // Quitting puts back any performance mode the app changed, so the
            // app has no lasting effect once it is closed.
            if let tauri::RunEvent::Exit = event {
                let st = app.state::<Arc<AppState>>();
                match commands::performance::revert_on_exit(app, &st) {
                    Ok(true) => tracing::info!("profile reverted on exit"),
                    Ok(false) => {}
                    Err(e) => tracing::warn!("profile revert on exit: {e}"),
                }
                match commands::perf::restore(&st) {
                    Ok(true) => tracing::info!("performance settings restored on exit"),
                    Ok(false) => {}
                    Err(e) => tracing::warn!("restore on exit: {e}"),
                }
            }
        });
}

pub fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}
