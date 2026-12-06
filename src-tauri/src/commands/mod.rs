//! Tauri commands, grouped by module. Every command validates its inputs on
//! the Rust side and returns `AppError` on failure.

pub mod actions;
pub mod ai;
pub mod apps;
pub mod automation;
pub mod core;
pub mod data;
pub mod games;
pub mod gpu;
pub mod hardware;
pub mod network;
pub mod perf;
pub mod performance;
pub mod processes;
pub mod reports;
pub mod storage;
pub mod toolkit;

use mp_core::AppError;

pub fn internal(e: impl std::fmt::Display) -> AppError {
    AppError::Internal(e.to_string())
}

/// Opens a folder (or selects a file) in Explorer. Paths must exist.
pub fn reveal(path: &std::path::Path, select: bool) -> Result<(), AppError> {
    if !path.exists() {
        return Err(AppError::NotFound(path.display().to_string()));
    }
    let mut c = std::process::Command::new("explorer.exe");
    if select {
        c.arg(format!("/select,{}", path.display()));
    } else {
        c.arg(path);
    }
    c.spawn().map_err(internal)?;
    Ok(())
}
