//! Shared command-layer helpers.
//! Connection events, child stop and config cleanup used by the command modules.
//! No network calls, no URL, credential or raw config logging.

use std::path::PathBuf;

use crate::state::emit;
use crate::storage::models::Settings;

use super::{AppState, ConnectionStatePayload, ConnectionStatus, CoreHandle};

pub(crate) fn exclusions(settings: &Settings) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&settings.proxy_exclusions).unwrap_or_default()
}

pub fn emit_connection(state: &ConnectionStatePayload) {
    emit("connection-state", state.clone());
}

pub(crate) async fn mark_faulted(state: &AppState) {
    let mut runtime = state.inner.runtime.lock().await;
    runtime.connection.status = ConnectionStatus::Faulted;
    emit_connection(&runtime.connection);
}

/// Stops the child, retrying once. A handle whose stop failed is put back into
/// `child` so the caller can retry; `ChildGuard`'s `Drop` is only a panic/early-
/// return backstop that kills the process if the handle is truly dropped.
pub(crate) fn stop_child(child: &mut Option<Box<dyn CoreHandle>>) -> bool {
    let Some(mut handle) = child.take() else {
        return true;
    };
    if handle.try_wait().unwrap_or(false) {
        return true;
    }
    if handle.stop().is_ok() {
        return true;
    }
    if handle.try_wait().unwrap_or(false) {
        return true;
    }
    *child = Some(handle);
    false
}

pub(crate) fn remove_config(path: &Option<PathBuf>) {
    if let Some(path) = path {
        if let Err(error) = std::fs::remove_file(path) {
            // Code only; the config path may embed a subscription link.
            crate::logging::warn_code("remove_config", crate::logging::io_code(&error));
        }
    }
}

