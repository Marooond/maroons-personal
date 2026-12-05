use super::internal;
use crate::state::AppState;
use mp_core::AppError;
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

fn cache() -> &'static Mutex<Option<Value>> {
    static C: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// Hardware inventory, collected on demand and cached until `refresh`.
#[tauri::command]
pub async fn get_inventory(refresh: bool) -> Result<Value, AppError> {
    if !refresh {
        if let Some(v) = cache().lock().clone() {
            return Ok(v);
        }
    }
    let inv = tauri::async_runtime::spawn_blocking(mp_collectors::inventory::collect).await.map_err(internal)?;
    let v = serde_json::to_value(inv)?;
    *cache().lock() = Some(v.clone());
    Ok(v)
}

#[tauri::command]
pub fn get_elevation(state: tauri::State<'_, Arc<AppState>>) -> bool {
    state.elevated
}
