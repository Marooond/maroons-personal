//! Rolling file logs in %LOCALAPPDATA%\MaroonsPersonal\logs and a panic hook.
//! Nothing is uploaded anywhere.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

static GUARD: OnceLock<WorkerGuard> = OnceLock::new();

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MaroonsPersonal")
}

pub fn log_dir() -> PathBuf {
    app_dir().join("logs")
}

pub fn crash_marker() -> PathBuf {
    app_dir().join("last-crash.txt")
}

pub fn init() {
    let dir = log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("maroons-personal")
        .filename_suffix("log")
        .max_log_files(14)
        .build(&dir)
        .expect("log appender");
    let (nb, guard) = tracing_appender::non_blocking(appender);
    let _ = GUARD.set(guard);
    let filter = EnvFilter::try_from_env("MP_LOG").unwrap_or_else(|_| EnvFilter::new("info,wmi=warn"));
    let file_layer = fmt::layer().with_writer(nb).with_ansi(false).with_target(true);
    let registry = tracing_subscriber::registry().with(filter).with(file_layer);
    #[cfg(debug_assertions)]
    let registry = registry.with(fmt::layer().with_writer(std::io::stderr));
    let _ = registry.try_init();
    install_panic_hook(&crash_marker());
}

fn install_panic_hook(marker: &Path) {
    let marker = marker.to_path_buf();
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let msg = format!("panic in thread '{thread}': {info}");
        tracing::error!("{msg}");
        // Only a panic on the main thread ends the app; record it so the next
        // start can say so and offer the log folder.
        if thread == "main" {
            let _ = std::fs::write(&marker, format!("{}\n{msg}\n", mp_core::now_ms()));
        }
        default(info);
    }));
}
