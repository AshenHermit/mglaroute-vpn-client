//! Platform-facing commands, bootstrap and proxy watchdog.
//! No WebView shell permission is required: Rust validates release URLs in
//! `update_open_releases`, and every helper here is secret-free.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration as StdDuration;

use rusqlite::Connection;
use serde::Serialize;
use tokio::time::MissedTickBehavior;

use crate::anti_dpi::AntiDpiStatus;
use crate::core::job::JobHandle;
use crate::platform::proxy::{load_previous, ProxyBackend};
#[cfg(target_os = "linux")]
use crate::platform::proxy_linux::LinuxProxy;
#[cfg(windows)]
use crate::platform::proxy_windows::WindowsProxy;
use crate::platform::vpn::VpnBackend;
use crate::service_profiles::ensure_defaults_on_empty;
use crate::storage::migrate;

use super::shared::{emit_connection, remove_config};
use super::{
    AppState, CommandError, ConnectionStatePayload, ConnectionStatus, RealFdCloser, XrayLauncher,
};

/// Concrete system-proxy backend for the host platform.
///
/// Unsupported targets still get a handle so the trait object exists, but
/// every call reports `ProxyError::Unsupported`.
pub(crate) fn default_proxy(state_file: PathBuf) -> Box<dyn ProxyBackend + Send + Sync> {
    #[cfg(windows)]
    {
        Box::new(WindowsProxy::with_state_file(state_file))
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(LinuxProxy::with_state_file(state_file))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = state_file;
        Box::new(crate::platform::proxy_windows::WindowsProxy::new())
    }
}

/// Open storage, seed defaults, then restore a proxy captured before a prior
/// process exit. Stale probe-core cleanup runs in a background task: probe
/// cores bind their own loopback proxy and never touch the system proxy, so
/// cleanup ordering relative to proxy restore is irrelevant. No auto-connect:
/// the operator decides when to reconnect.
pub fn bootstrap(
    dir: &Path,
    asset_dir: Option<PathBuf>,
    temp_dir: Option<PathBuf>,
    vpn: Box<dyn VpnBackend>,
) -> std::result::Result<AppState, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let mut conn = Connection::open(dir.join("client.db"))?;
    migrate(&conn)?;
    ensure_defaults_on_empty(&mut conn)?;

    let job = Arc::new(JobHandle::create()?);

    let proxy_path = dir.join("proxy_previous.json");
    let proxy: Box<dyn ProxyBackend + Send + Sync> = default_proxy(proxy_path.clone());
    if proxy_path.exists() {
        let previous = load_previous(&proxy_path)?;
        proxy.restore(&previous)?;
    }

    let mut state = AppState::new_with_vpn(
        conn,
        dir.to_path_buf(),
        proxy,
        Box::new(XrayLauncher::new(job.clone(), asset_dir.clone())),
        job,
        vpn,
        cfg!(target_os = "android"),
        Box::new(RealFdCloser),
    );
    // The production state is still uniquely owned here, so install the
    // bundled asset directory and the probe temp base without widening the
    // public constructors. A clone before this point would silently drop geo
    // assets or write probes into an unwritable system temp dir, so fail loudly.
    if asset_dir.is_some() || temp_dir.is_some() {
        let inner = Arc::get_mut(&mut state.inner)
            .expect("bootstrap state must be uniquely owned when installing asset_dir/temp_dir");
        inner.asset_dir = asset_dir;
        inner.temp_dir = temp_dir;
    }
    Ok(state)
}

/// Caller holds the connection permit. When the connected core has exited,
/// restore the captured proxy, drop the temp config and report `Faulted`.
/// No restart is attempted — the operator reconnects explicitly.
pub(crate) async fn handle_exited_child(
    state: &AppState,
) -> std::result::Result<bool, CommandError> {
    let (child, previous, config_path, profile_id) = {
        let mut runtime = state.inner.runtime.lock().await;
        if runtime.connection.status != ConnectionStatus::Connected {
            return Ok(false);
        }
        let exited = match runtime.child.as_mut() {
            Some(handle) => handle.try_wait().map_err(|_| CommandError::Core)?,
            None => return Ok(false),
        };
        if !exited {
            return Ok(false);
        }
        (
            runtime.child.take(),
            runtime.previous.take(),
            runtime.config_path.take(),
            runtime.connection.profile_id.clone(),
        )
    };

    // The process already exited; dropping the handle just frees the slot.
    drop(child);
    if state.inner.android {
        // No proxy to restore: VpnService owns the routes. The TUN fd was
        // consumed by the launcher at connect, so only an unconsumed fd is
        // closed here (never a second close of a live core's descriptor).
        let fd = state.inner.runtime.lock().await.tun_fd.take();
        if let Some(fd) = fd {
            state.inner.fd_closer.close(fd);
        }
        if state.inner.runtime.lock().await.vpn_active {
            let _ = state.inner.vpn.stop();
        }
        remove_config(&config_path);
        let mut runtime = state.inner.runtime.lock().await;
        runtime.vpn_active = false;
        runtime.connection = ConnectionStatePayload {
            status: ConnectionStatus::Faulted,
            profile_id,
            proxy_port: None,
        };
        emit_connection(&runtime.connection);
        return Ok(true);
    }
    let mut restore_ok = true;
    if let Some(previous) = previous {
        for _ in 0..2 {
            let runtime = state.inner.runtime.lock().await;
            if runtime.proxy.restore(&previous).is_ok() {
                restore_ok = true;
                break;
            }
            restore_ok = false;
        }
    }
    remove_config(&config_path);

    let mut runtime = state.inner.runtime.lock().await;
    runtime.connection = ConnectionStatePayload {
        status: ConnectionStatus::Faulted,
        profile_id,
        proxy_port: None,
    };
    emit_connection(&runtime.connection);
    if !restore_ok {
        // Generic only: proxy errors never carry subscription data.
        return Err(CommandError::Proxy);
    }
    Ok(true)
}

/// Non-blocking probe of the connected core. No permit: a probe cycle can hold
/// the single mutation permit for a while and must not delay crash detection.
pub(crate) fn child_has_exited(state: &AppState) -> bool {
    let mut runtime = match state.inner.runtime.try_lock() {
        Ok(runtime) => runtime,
        Err(_) => return false,
    };
    if runtime.connection.status != ConnectionStatus::Connected {
        return false;
    }
    runtime
        .child
        .as_mut()
        .is_some_and(|handle| handle.try_wait().unwrap_or(false))
}

/// Polls the connected core every 500 ms. `try_wait` needs no permit; the
/// connection guard is taken only for the state/proxy transition, and a tick
/// that cannot get it is skipped so an in-flight connect is never delayed.
pub async fn child_exit_watch(state: AppState) {
    let mut ticker = tokio::time::interval(StdDuration::from_millis(500));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        if !child_has_exited(&state) {
            continue;
        }
        let Some(_permit) = state.try_connection_permit() else {
            continue;
        };
        if let Err(error) = handle_exited_child(&state).await {
            if error == CommandError::Proxy {
                // Code only: proxy errors never carry secrets.
                crate::logging::warn_code("proxy_restore_after_core_exit", "proxy");
            }
        }
    }
}

/// Runtime platform flag for the frontend. No state, no arguments, no secrets;
/// derived from the compile-time Tauri `mobile` cfg so mobile builds hide
/// desktop-only surfaces (updater, anti-DPI actions).
#[tauri::command]
pub fn platform_info() -> PlatformInfoPayload {
    PlatformInfoPayload {
        mobile: cfg!(mobile),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfoPayload {
    pub mobile: bool,
}

#[tauri::command]
pub fn anti_dpi_status() -> AntiDpiStatus {
    crate::anti_dpi::status()
}

#[tauri::command]
pub fn anti_dpi_start() -> AntiDpiStatus {
    crate::anti_dpi::start()
}

#[tauri::command]
pub fn anti_dpi_stop() -> AntiDpiStatus {
    crate::anti_dpi::stop()
}

