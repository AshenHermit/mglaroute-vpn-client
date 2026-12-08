//! Tauri command surface. Mutating commands take their domain's single-occupancy
//! permit (connection, probe or mutation) first; read commands never mutate
//! storage or OS state.
//! Payloads are camelCase to match `packages/contracts`; the database stays
//! snake_case. No URL, credential, raw config or generated config is logged.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration as StdDuration;

use tokio::time::Instant;

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;
use tokio::sync::{watch, Mutex};
use tokio::time::MissedTickBehavior;

use crate::anti_dpi::AntiDpiStatus;
use crate::core::job::JobHandle;
use crate::core::snapshot::ConfigSnapshot;
use crate::core::supervisor::{binary_path_with_resource_dir, ChildGuard, SupervisorError};
use crate::platform::proxy::{load_previous, PreviousProxy, ProxyBackend};
#[cfg(target_os = "linux")]
use crate::platform::proxy_linux::LinuxProxy;
#[cfg(windows)]
use crate::platform::proxy_windows::WindowsProxy;
use crate::platform::vpn::{NoopVpnBackend, VpnBackend};
use crate::commands::connection::connect_impl;
use crate::commands::probe::ReconnectProgress;
use crate::probe::scheduler::{
    should_auto_test, should_refetch, should_test_current_server, AUTO_TEST_TICK,
    CURRENT_SERVER_TEST_TICK,
};
use crate::reconnect::{decide_reconnect, ReconnectDecision};
use crate::service_profiles::ensure_defaults_on_empty;
use crate::state::{emit, MutationGuard, MutationPermit};
use crate::storage::migrate;
use crate::storage::models::Settings;
use crate::storage::repos::{settings_repo, subscription_repo};

pub mod connection;
pub mod feed;
pub mod probe;
pub mod routing;
pub mod service_profile;
pub mod settings;
pub mod subscription;
pub mod update;
pub mod version;

pub use connection::{connection_connect, connection_disconnect, connection_status};
pub use feed::feed_services;
pub use probe::{best_eligible_profile, probe_cancel, probe_run, profile_list};
pub use routing::{
    routing_profile_activate, routing_profile_create, routing_profile_list,
    routing_profile_remove, routing_profile_update, routing_rule_create, routing_rule_list,
    routing_rule_remove, routing_rule_reorder, routing_rule_update,
};
pub use service_profile::{
    service_profile_create, service_profile_list, service_profile_remove, service_profile_update,
};
pub use settings::{settings_get, settings_update};
pub use subscription::{
    subscription_add, subscription_list, subscription_refresh, subscription_remove,
    subscription_update,
};
pub(crate) use update::{update_check, update_install, update_open_releases};
pub use version::app_version;

/// Generic, secret-free command errors. Underlying library errors are never
/// forwarded: reqwest messages can echo a subscription URL and its token.
#[derive(Debug, thiserror::Error, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandError {
    #[error("connection operation in progress")]
    ConnectionBusy,
    #[error("probe operation in progress")]
    ProbeBusy,
    #[error("another mutation is already in progress")]
    MutationBusy,
    #[error("not found")]
    NotFound,
    #[error("invalid input")]
    InvalidInput,
    #[error("storage failure")]
    Storage,
    #[error("fetch failed")]
    Fetch,
    #[error("core failure")]
    Core,
    #[error("proxy port is in use by another program")]
    PortInUse,
    #[error("proxy failure")]
    Proxy,
    #[error("probe failure")]
    Probe,
    #[error("unsupported")]
    Unsupported,
    #[error("update operation in progress")]
    UpdateBusy,
    #[error("update failure")]
    Update,
    #[error("vpn permission required")]
    VpnPermissionRequired,
    #[error("vpn interface unavailable")]
    VpnInterfaceUnavailable,
}

impl CommandError {
    /// Stable, secret-free code for logs and `last_error`. Never derived from
    /// `Display`: reqwest messages can echo a subscription URL with its token.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::ConnectionBusy => "connection_busy",
            Self::ProbeBusy => "probe_busy",
            Self::MutationBusy => "mutation_busy",
            Self::NotFound => "not_found",
            Self::InvalidInput => "invalid_input",
            Self::Storage => "storage",
            Self::Fetch => "fetch",
            Self::Core => "core",
            Self::PortInUse => "port_in_use",
            Self::Proxy => "proxy",
            Self::Probe => "probe",
            Self::Unsupported => "unsupported",
            Self::UpdateBusy => "update_busy",
            Self::Update => "update",
            Self::VpnPermissionRequired => "vpn_permission_required",
            Self::VpnInterfaceUnavailable => "vpn_interface_unavailable",
        }
    }
}

impl From<rusqlite::Error> for CommandError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

impl From<SupervisorError> for CommandError {
    fn from(_: SupervisorError) -> Self {
        Self::Core
    }
}

impl From<crate::probe::cycle::ProbeError> for CommandError {
    fn from(_: crate::probe::cycle::ProbeError) -> Self {
        Self::Probe
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionStatus {
    Disconnected,
    Connecting,
    Connected,
    Faulted,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStatePayload {
    pub status: ConnectionStatus,
    pub profile_id: Option<String>,
    pub proxy_port: Option<u16>,
}

/// Owns the spawned core. Production wraps `ChildGuard`; tests inject a fake.
pub trait CoreHandle: Send {
    fn stop(&mut self) -> std::result::Result<(), String>;
    /// `true` once the core has exited; never blocks.
    fn try_wait(&mut self) -> std::result::Result<bool, String>;
}

pub trait CoreLauncher: Send + Sync {
    fn launch(&self, snapshot: &ConfigSnapshot) -> std::result::Result<Box<dyn CoreHandle>, String>;

    /// Android live-core launch. `spawn_with` consumes and closes the parent's
    /// TUN fd on every path; the caller must therefore drop its own ownership
    /// when it hands the fd here. Desktop launchers keep the default (fd
    /// ignored) so the Windows path is unchanged.
    fn launch_with_tun(
        &self,
        snapshot: &ConfigSnapshot,
        _tun_fd: i32,
    ) -> std::result::Result<Box<dyn CoreHandle>, String> {
        self.launch(snapshot)
    }

    /// Android: install the executable native lib dir once the Kotlin plugin has
    /// extracted `libxray.so`. Desktop keeps the default no-op.
    fn set_binaries_dir(&self, _dir: Option<PathBuf>) {}
}

/// Parent-side close for a TUN fd that never reached a launcher (for example,
/// a failed `start` follow-up or a shutdown with an unconsumed fd). The
/// production implementation is a no-op on desktop; tests record the call.
pub trait FdCloser: Send + Sync {
    fn close(&self, fd: i32);
}

pub struct RealFdCloser;

impl FdCloser for RealFdCloser {
    fn close(&self, fd: i32) {
        crate::core::supervisor::close_tun_fd(fd);
    }
}

struct XrayCoreHandle(ChildGuard);

impl CoreHandle for XrayCoreHandle {
    fn stop(&mut self) -> std::result::Result<(), String> {
        self.0.stop().map_err(|_| "failed to stop core".to_string())
    }

    fn try_wait(&mut self) -> std::result::Result<bool, String> {
        self.0
            .try_wait()
            .map(|status| status.is_some())
            .map_err(|_| "failed to poll core".to_string())
    }
}

/// Resolves the binary with `core::supervisor::binary_path` (env → override →
/// bundled) before spawning, so a missing binary is reported generically. The
/// shared job owns every connection core started through this launcher.
pub struct XrayLauncher {
    job: Arc<JobHandle>,
    /// Executable dir holding xray. On Android this is the app's
    /// `nativeLibraryDir` (where `libxray.so` is extracted); desktop passes
    /// `None` and keeps the existing `binary_path(None)` order. Held behind a
    /// lock so the Android connect path can install the native lib dir once the
    /// Kotlin plugin has staged/extracted it (bootstrap runs before the plugin).
    binaries_dir: std::sync::Mutex<Option<PathBuf>>,
}

impl XrayLauncher {
    pub fn new(job: Arc<JobHandle>, binaries_dir: Option<PathBuf>) -> Self {
        Self {
            job,
            binaries_dir: std::sync::Mutex::new(binaries_dir),
        }
    }

    /// Install/override the Android native lib dir (idempotent).
    #[allow(dead_code)]
    pub fn set_binaries_dir_inner(&self, dir: Option<PathBuf>) {
        if let Ok(mut guard) = self.binaries_dir.lock() {
            if dir.is_some() {
                *guard = dir;
            }
        }
    }

    fn binaries_dir_snapshot(&self) -> Option<PathBuf> {
        self.binaries_dir.lock().ok().and_then(|guard| guard.clone())
    }

    fn resolved_binary(&self) -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf));
        let env_path = std::env::var_os(crate::core::supervisor::BINARY_PATH_ENV);
        let binaries_dir = self.binaries_dir_snapshot();
        binary_path_with_resource_dir(
            exe_dir.as_deref(),
            None,
            env_path.as_deref(),
            binaries_dir.as_deref(),
        )
    }
}

impl CoreLauncher for XrayLauncher {
    fn launch(&self, snapshot: &ConfigSnapshot) -> std::result::Result<Box<dyn CoreHandle>, String> {
        if !self.resolved_binary().exists() {
            return Err("core binary unavailable".to_string());
        }
        let binaries_dir = self.binaries_dir_snapshot();
        crate::core::supervisor::spawn_with_dir(
            snapshot,
            Some(&self.job),
            None,
            binaries_dir.as_deref(),
        )
        .map(|child| Box::new(XrayCoreHandle(child)) as Box<dyn CoreHandle>)
        .map_err(|_| "failed to start core".to_string())
    }

    fn launch_with_tun(
        &self,
        snapshot: &ConfigSnapshot,
        tun_fd: i32,
    ) -> std::result::Result<Box<dyn CoreHandle>, String> {
        if !self.resolved_binary().exists() {
            crate::core::supervisor::close_tun_fd(tun_fd);
            return Err("core binary unavailable".to_string());
        }
        let binaries_dir = self.binaries_dir_snapshot();
        crate::core::supervisor::spawn_with_dir(
            snapshot,
            Some(&self.job),
            Some(tun_fd),
            binaries_dir.as_deref(),
        )
        .map(|child| Box::new(XrayCoreHandle(child)) as Box<dyn CoreHandle>)
        .map_err(|_| "failed to start core".to_string())
    }

    fn set_binaries_dir(&self, dir: Option<PathBuf>) {
        self.set_binaries_dir_inner(dir);
    }
}

struct RuntimeState {
    connection: ConnectionStatePayload,
    child: Option<Box<dyn CoreHandle>>,
    previous: Option<PreviousProxy>,
    config_path: Option<PathBuf>,
    proxy: Box<dyn ProxyBackend + Send + Sync>,
    last_switch: Option<DateTime<Utc>>,
    /// TUN fd owned by the connection slot until handed to the launcher. The
    /// launcher consumes and closes it, so this is `None` for a live core.
    tun_fd: Option<i32>,
    /// True while a platform VPN session must be stopped on teardown.
    vpn_active: bool,
}

struct AppStateInner {
    conn: Mutex<Connection>,
    connection_guard: MutationGuard,
    probe_guard: MutationGuard,
    mutation_guard: MutationGuard,
    runtime: Mutex<RuntimeState>,
    config_dir: PathBuf,
    /// Directory holding bundled geoip/geosite dat files (and, on Android, the
    /// staged xray binaries). Sent to xray via `XRAY_LOCATION_ASSET`; `None`
    /// in tests.
    asset_dir: Option<PathBuf>,
    /// Base dir for probe config/PID sidecars. `None` keeps Windows on the
    /// system temp dir; Android injects the app cache dir at bootstrap.
    temp_dir: Option<PathBuf>,
    launcher: Box<dyn CoreLauncher>,
    job: Arc<JobHandle>,
    /// Platform VPN seam. Desktop uses `NoopVpnBackend`; Android installs the
    /// plugin-backed implementation at startup.
    vpn: Box<dyn VpnBackend>,
    /// Runtime platform branch. Tests on a desktop host set this to exercise
    /// the Android lifecycle without a real VpnService.
    android: bool,
    fd_closer: Box<dyn FdCloser>,
    // Guarded by a std Mutex so `probe_cancel` can check "running" and send the
    // stop flag atomically with `start_probe`/`finish_probe`. A std lock is
    // required because the cancel command is sync (no await while held).
    probe_running: std::sync::Mutex<bool>,
    probe_cancel_tx: watch::Sender<bool>,
    /// Passing samples received during the current probe cycle, used by
    /// event-driven reconnect before persistence writes them to SQLite.
    fresh_reconnect_candidates: std::sync::Mutex<Option<Vec<(String, u64, bool)>>>,
    /// Invalidated by settings updates that enable current-server testing; the
    /// loop discards its prior `last_started` when this generation changes.
    current_server_schedule_generation: std::sync::atomic::AtomicU64,
}

#[derive(Clone)]
pub struct AppState {
    inner: Arc<AppStateInner>,
}

impl AppState {
    /// Test constructor: owns no job, so a fake launcher needs no Win32 setup.
    pub fn new(
        conn: Connection,
        config_dir: PathBuf,
        proxy: Box<dyn ProxyBackend + Send + Sync>,
        launcher: Box<dyn CoreLauncher>,
    ) -> Self {
        Self::new_with_job(conn, config_dir, proxy, launcher, Arc::new(JobHandle::noop()))
    }

    /// Production constructor: keeps the shared job alive for as long as the
    /// state (and therefore its connection cores) exists.
    pub fn new_with_job(
        conn: Connection,
        config_dir: PathBuf,
        proxy: Box<dyn ProxyBackend + Send + Sync>,
        launcher: Box<dyn CoreLauncher>,
        job: Arc<JobHandle>,
    ) -> Self {
        Self::new_with_vpn(
            conn,
            config_dir,
            proxy,
            launcher,
            job,
            Box::new(NoopVpnBackend),
            cfg!(target_os = "android"),
            Box::new(RealFdCloser),
        )
    }

    /// Platform-aware constructor. `android` is a runtime flag so the Android
    /// lifecycle can be exercised on a desktop host in unit tests; production
    /// callers pass `cfg!(target_os = "android")`.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_vpn(
        conn: Connection,
        config_dir: PathBuf,
        proxy: Box<dyn ProxyBackend + Send + Sync>,
        launcher: Box<dyn CoreLauncher>,
        job: Arc<JobHandle>,
        vpn: Box<dyn VpnBackend>,
        android: bool,
        fd_closer: Box<dyn FdCloser>,
    ) -> Self {
        Self {
            inner: Arc::new(AppStateInner {
                conn: Mutex::new(conn),
                connection_guard: MutationGuard::default(),
                probe_guard: MutationGuard::default(),
                mutation_guard: MutationGuard::default(),
                runtime: Mutex::new(RuntimeState {
                    connection: ConnectionStatePayload {
                        status: ConnectionStatus::Disconnected,
                        profile_id: None,
                        proxy_port: None,
                    },
                    child: None,
                    previous: None,
                    config_path: None,
                    proxy,
                    last_switch: None,
                    tun_fd: None,
                    vpn_active: false,
                }),
                config_dir,
                asset_dir: None,
                temp_dir: None,
                launcher,
                job,
                vpn,
                android,
                fd_closer,
                probe_running: std::sync::Mutex::new(false),
                probe_cancel_tx: watch::Sender::new(false),
                fresh_reconnect_candidates: std::sync::Mutex::new(None),
                current_server_schedule_generation: std::sync::atomic::AtomicU64::new(0),
            }),
        }
    }

    /// Shared job owning this state's connection cores.
    pub fn job(&self) -> Arc<JobHandle> {
        self.inner.job.clone()
    }

    fn connection_permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .connection_guard
            .try_acquire()
            .map_err(|_| CommandError::ConnectionBusy)
    }

    /// Non-blocking variant for the crash watcher: skip the tick when a
    /// connection command already owns the slot.
    fn try_connection_permit(&self) -> Option<MutationPermit> {
        self.inner.connection_guard.try_acquire().ok()
    }

    fn probe_permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .probe_guard
            .try_acquire()
            .map_err(|_| CommandError::ProbeBusy)
    }

    /// Begin a cycle: clear any previous stop request, mark the probe as
    /// running (so `probe_cancel` is accepted) and hand out the watch receiver.
    /// The same lock as `probe_cancel`/`finish_probe` makes the flag flip and
    /// the cancel-flag reset one atomic step, so a stale stop cannot land in a
    /// newly started cycle.
    pub fn start_probe(&self) -> watch::Receiver<bool> {
        let mut running = self
            .inner
            .probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *running = true;
        *self
            .inner
            .fresh_reconnect_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Vec::new());
        self.inner.probe_cancel_tx.send_replace(false);
        self.inner.probe_cancel_tx.subscribe()
    }

    /// Passing samples from the current probe cycle. Empty outside a cycle.
    pub fn fresh_reconnect_candidates(&self) -> Vec<(String, u64, bool)> {
        self.inner
            .fresh_reconnect_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .unwrap_or_default()
    }

    /// End a cycle. `probe-cancelled` is emitted by `probe_cancel` when the
    /// stop is accepted, never by the cycle or by this method.
    pub fn finish_probe(&self) {
        let mut running = self
            .inner
            .probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *running = false;
        *self
            .inner
            .fresh_reconnect_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    pub(crate) fn current_server_schedule_generation(&self) -> u64 {
        self.inner
            .current_server_schedule_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn reset_current_server_schedule(&self) {
        self.inner
            .current_server_schedule_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    fn permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .mutation_guard
            .try_acquire()
            .map_err(|_| CommandError::MutationBusy)
    }

    /// All three domain guards, for terminal teardown (updater install) that
    /// must exclude in-flight work in every domain before disassembly.
    pub(crate) fn guards(&self) -> (&MutationGuard, &MutationGuard, &MutationGuard) {
        (
            &self.inner.connection_guard,
            &self.inner.probe_guard,
            &self.inner.mutation_guard,
        )
    }
}

/// Concrete system-proxy backend for the host platform.
///
/// Unsupported targets still get a handle so the trait object exists, but
/// every call reports `ProxyError::Unsupported`.
fn default_proxy(state_file: PathBuf) -> Box<dyn ProxyBackend + Send + Sync> {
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

fn exclusions(settings: &Settings) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&settings.proxy_exclusions).unwrap_or_default()
}

pub(crate) fn emit_connection(state: &ConnectionStatePayload) {
    emit("connection-state", state.clone());
}

async fn mark_faulted(state: &AppState) {
    let mut runtime = state.inner.runtime.lock().await;
    runtime.connection.status = ConnectionStatus::Faulted;
    emit_connection(&runtime.connection);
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

/// Stops the child, retrying once. A handle whose stop failed is put back into
/// `child` so the caller can retry; `ChildGuard`'s `Drop` is only a panic/early-
/// return backstop that kills the process if the handle is truly dropped.
fn stop_child(child: &mut Option<Box<dyn CoreHandle>>) -> bool {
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

fn remove_config(path: &Option<PathBuf>) {
    if let Some(path) = path {
        if let Err(error) = std::fs::remove_file(path) {
            // Code only; the config path may embed a subscription link.
            crate::logging::warn_code("remove_config", crate::logging::io_code(&error));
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

/// One-minute auto-refetch tick. Each eligibility check and refresh shares the
/// command mutation guard, so a manual action cannot race the scheduler.
pub async fn refetch_loop(state: AppState) {
    let mut ticker = tokio::time::interval(StdDuration::from_secs(60));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await; // consume the immediate first tick
    loop {
        ticker.tick().await;
        let (subscriptions, settings) = {
            let conn = state.inner.conn.lock().await;
            let subscriptions = subscription_repo::list(&conn).unwrap_or_default();
            let settings = settings_repo::get(&conn).unwrap_or_default();
            (subscriptions, settings)
        };
        let now = Utc::now();
        for sub in subscriptions {
            if !sub.enabled || !should_refetch(&sub, now, settings.auto_refetch_enabled) {
                continue;
            }
            if let Ok(_permit) = state.permit() {
                if let Err(error) = subscription::refresh_impl(&state, &sub.id).await {
                    crate::logging::debug_error("subscription_refetch", &error);
                    crate::logging::warn_code("subscription_refetch", crate::logging::error_code(&error));
                }
            }
        }
    }
}

/// Decision cadence for the independent reconnect loop. Deliberately much
/// shorter than the probe cadence: this loop only re-evaluates persisted
/// samples and never starts a probe or a disconnect.
pub const RECONNECT_TICK: StdDuration = StdDuration::from_secs(1);

/// Periodic auto-test loop. Ticks once a minute, but the user-facing
/// `test_interval_minutes` gate owns when a cycle starts. An overdue cycle
/// cancels the previous one through `start_probe()` so a stale stop cannot land
/// in the next cycle; `probe::run_impl` owns the reconnect decision and records
/// the switch timestamp.
pub async fn auto_test_loop(state: AppState) {
    let mut ticker = tokio::time::interval(AUTO_TEST_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    let mut last_started: Option<Instant> = None;
    loop {
        ticker.tick().await;
        let Ok(settings) = ({
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn)
        }) else {
            continue;
        };
        if !should_auto_test(&settings, last_started, Instant::now()) {
            continue;
        }
        if state.probe_permit().is_err() {
            // Manual Run test or another cycle owns the domain. Ownership stays
            // with its starter; the next scheduled tick can try again.
            continue;
        }
        // start_probe resets the cancel flag under the same lock as probe_cancel,
        // so a stale stop cannot land in the freshly started cycle.
        let cancel = state.start_probe();
        last_started = Some(Instant::now());
        if let Err(error) = probe::run_impl(
            &state,
            true,
            cancel,
            &ReconnectProgress::new(state.clone(), settings),
        )
        .await
        {
            crate::logging::debug_error("auto_test", &error);
            crate::logging::warn_code("auto_test", crate::logging::error_code(&error));
        }
        state.finish_probe();
    }
}

#[derive(Default)]
struct CurrentServerSchedule {
    last_started: Option<Instant>,
    generation: u64,
}

/// One tick of the periodic current-server test. Returns `true` when a probe
/// was started. Gating failures leave `last_started` untouched so the next tick
/// can start immediately once the conditions are met again. A settings update
/// that enables the feature bumps the generation and clears the old timestamp.
async fn current_server_test_tick(state: &AppState, schedule: &mut CurrentServerSchedule) -> bool {
    let generation = state.current_server_schedule_generation();
    if schedule.generation != generation {
        schedule.last_started = None;
        schedule.generation = generation;
    }
    let settings = {
        let conn = state.inner.conn.lock().await;
        let Ok(settings) = settings_repo::get(&conn) else {
            return false;
        };
        settings
    };
    let (connected, profile_id) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.status == ConnectionStatus::Connected,
            runtime.connection.profile_id.clone(),
        )
    };
    if !should_test_current_server(
        &settings,
        connected,
        settings.system_proxy_enabled,
        schedule.last_started,
        Instant::now(),
    ) {
        return false;
    }
    let Some(profile_id) = profile_id else {
        return false;
    };
    if state.probe_permit().is_err() {
        return false;
    }
    let cancel = state.start_probe();
    schedule.last_started = Some(Instant::now());
    if let Err(error) = probe::run_current_impl(
        state,
        &profile_id,
        true,
        cancel,
        &ReconnectProgress::new(state.clone(), settings),
    )
    .await
    {
        crate::logging::debug_error("current_server_test", &error);
        crate::logging::warn_code(
            "current_server_test",
            crate::logging::error_code(&error),
        );
    }
    state.finish_probe();
    true
}

/// Periodic probe of the single connected server. Ticks once a second; the
/// user-facing `test_current_server_interval_seconds` gate owns when a run
/// starts. Shares the probe permit with manual and mass auto-tests.
pub async fn current_server_test_loop(state: AppState) {
    let mut ticker = tokio::time::interval(CURRENT_SERVER_TEST_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    let mut schedule = CurrentServerSchedule::default();
    loop {
        ticker.tick().await;
        current_server_test_tick(&state, &mut schedule).await;
    }
}

/// Resolve a reconnect target from one runtime snapshot. Called both before
/// taking the connection permit (cheap early exit) and again after it (to
/// re-check cooldown against a possible concurrent switch).
fn reconnect_target(
    current_id: Option<&str>,
    current_status: ConnectionStatus,
    last_switch: Option<DateTime<Utc>>,
    settings: &Settings,
    reconnect_candidates: &[(String, u64, bool)],
    now: DateTime<Utc>,
) -> Option<String> {
    if current_status != ConnectionStatus::Connected {
        return None;
    }
    match decide_reconnect(
        current_id,
        reconnect_candidates,
        settings,
        now,
        last_switch,
    ) {
        ReconnectDecision::Switch { profile_id } => Some(profile_id),
        ReconnectDecision::None => None,
    }
}

/// One reconnect tick. Returns `true` only when a switch was started. Kept
/// separate from the timer so the gate and timestamp behaviour can be tested
/// deterministically. No probe or disconnect path is used.
async fn reconnect_tick(state: &AppState) -> bool {
    let settings = {
        let conn = state.inner.conn.lock().await;
        match settings_repo::get(&conn) {
            Ok(settings) => settings,
            Err(_) => {
                // rusqlite messages can echo inputs; log a stable code only.
                crate::logging::warn_code("reconnect_loop", CommandError::Storage.code());
                return false;
            }
        }
    };
    if !settings.auto_reconnect_enabled {
        return false;
    }

    let (current_id, current_status, last_switch) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
            runtime.last_switch,
        )
    };

    // Only servers passing the current probe cycle are eligible. Outside a
    // cycle the pool is empty, so persisted results from an older run cannot
    // move the connection.
    let reconnect_candidates = state.fresh_reconnect_candidates();
    if reconnect_target(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
    )
    .is_none()
    {
        return false;
    }

    // Re-read before the permit: another switch may have completed while this
    // tick read the DB, and a probe cycle can persist new samples at any time.
    let Some(_permit) = state.try_connection_permit() else {
        return false;
    };
    let (current_id, current_status, last_switch) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
            runtime.last_switch,
        )
    };
    let Some(profile_id) = reconnect_target(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
    ) else {
        return false;
    };
    if let Err(error) = connect_impl(state, Some(profile_id)).await {
        crate::logging::debug_error("reconnect_loop", &error);
        crate::logging::warn_code("reconnect_loop", crate::logging::error_code(&error));
        return false;
    }
    let mut runtime = state.inner.runtime.lock().await;
    runtime.last_switch = Some(Utc::now());
    true
}

/// Independent one-second reconnect decision loop. Re-evaluates persisted
/// candidates against the current connection and cooldown; it never probes,
/// never disconnects, and only switches while auto-reconnect is enabled and a
/// passing candidate exists. A busy connection slot skips the tick rather than
/// stealing the permit from a manual command.
pub async fn reconnect_loop(state: AppState) {
    let mut ticker = tokio::time::interval(RECONNECT_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let _ = reconnect_tick(&state).await;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use chrono::{DateTime, Duration as ChronoDuration, Utc};
    use rusqlite::Connection;
    use serde_json::json;

    use super::*;
    use crate::anti_dpi;

    #[test]
    fn default_proxy_reports_supported_backend_per_platform() {
        let dir = tempfile::tempdir().unwrap();
        let proxy = default_proxy(dir.path().join("proxy_previous.json"));
        let current = proxy.current();
        #[cfg(any(windows, target_os = "linux"))]
        assert!(current.is_ok(), "expected a working backend, got {current:?}");
        #[cfg(not(any(windows, target_os = "linux")))]
        assert!(matches!(
            current,
            Err(crate::platform::proxy::ProxyError::Unsupported)
        ));
    }
    use crate::probe::cycle::{
        ProbeOutcome, ProbeProgress, ProbeServerEvent, ProbeServerStatus, ProbeServiceResult,
    };
    use crate::commands::connection::{connect_impl, select_connect_profile};
    use crate::commands::probe::{
        apply_reconnect, candidates, missing_server_target, switch_if_current_missing,
    };
    use crate::platform::proxy::{
        override_string, proxy_string, InMemoryProxy, PreviousProxy, ProxyBackend, ProxyError,
    };
    use crate::state::{set_event_sink, RecordingEventSink};
    use crate::{invoke_handler, COMMAND_NAMES};
    use crate::storage::models::{Profile, ServiceProfile, Subscription};
    use crate::storage::repos::{profile_repo, service_profile_repo, settings_repo};

    struct FakeLauncher {
        stopped: Arc<AtomicBool>,
    }

    impl CoreLauncher for FakeLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            Ok(Box::new(FakeHandle {
                exited: false,
                stopped: self.stopped.clone(),
            }))
        }
    }

    struct FakeHandle {
        exited: bool,
        stopped: Arc<AtomicBool>,
    }

    impl CoreHandle for FakeHandle {
        fn stop(&mut self) -> std::result::Result<(), String> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn try_wait(&mut self) -> std::result::Result<bool, String> {
            Ok(self.exited)
        }
    }

    /// Simulates a core that fails immediately (for example, because another
    /// process already owns the proxy port). `wait_for_port` still succeeds
    /// when that foreign listener is present.
    struct ExitingLauncher;

    impl CoreLauncher for ExitingLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            Ok(Box::new(FakeHandle {
                exited: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }))
        }
    }

    struct FailingStopHandle;

    impl CoreHandle for FailingStopHandle {
        fn stop(&mut self) -> std::result::Result<(), String> {
            Err("stop failed".to_string())
        }

        fn try_wait(&mut self) -> std::result::Result<bool, String> {
            Ok(false)
        }
    }

    struct FailingRestoreProxy {
        current: std::sync::Mutex<PreviousProxy>,
    }

    impl FailingRestoreProxy {
        fn new(previous: PreviousProxy) -> Self {
            Self {
                current: std::sync::Mutex::new(previous),
            }
        }
    }

    impl ProxyBackend for FailingRestoreProxy {
        fn current(&self) -> std::result::Result<PreviousProxy, ProxyError> {
            Ok(self
                .current
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone())
        }

        fn apply(&self, port: u16, exclusions: &[String]) -> std::result::Result<(), ProxyError> {
            *self
                .current
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = PreviousProxy::Manual {
                server: proxy_string(port),
                override_list: override_string(exclusions),
            };
            Ok(())
        }

        fn restore(&self, _previous: &PreviousProxy) -> std::result::Result<(), ProxyError> {
            Err(ProxyError::Unsupported)
        }
    }

    /// Observes restore calls and shares state with the launcher so a switch
    /// can be inspected while the replacement core is starting.
    struct SharedProxy {
        inner: Arc<InMemoryProxy>,
        restores: Arc<AtomicUsize>,
    }

    impl ProxyBackend for SharedProxy {
        fn current(&self) -> std::result::Result<PreviousProxy, ProxyError> {
            self.inner.current()
        }

        fn apply(&self, port: u16, exclusions: &[String]) -> std::result::Result<(), ProxyError> {
            self.inner.apply(port, exclusions)
        }

        fn restore(&self, previous: &PreviousProxy) -> std::result::Result<(), ProxyError> {
            self.restores.fetch_add(1, Ordering::SeqCst);
            self.inner.restore(previous)
        }
    }

    #[derive(Clone)]
    struct SamplingLauncher {
        stopped: Arc<AtomicBool>,
        proxy: Arc<InMemoryProxy>,
        samples: Arc<std::sync::Mutex<Vec<PreviousProxy>>>,
    }

    impl CoreLauncher for SamplingLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            self.samples
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(self.proxy.state());
            Ok(Box::new(FakeHandle {
                exited: false,
                stopped: self.stopped.clone(),
            }))
        }
    }

    fn seeded_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-1".to_string(),
                name: "test".to_string(),
                url: "https://example.test/sub".to_string(),
                enabled: true,
                ..Default::default()
            },
        )
        .expect("insert subscription");

        let profile = |id: &str, latency: Option<i64>| Profile {
            id: id.to_string(),
            subscription_id: "sub-1".to_string(),
            server_id: id.to_string(),
            link: format!("vless://uuid@node.example.com:443#{id}"),
            latency_ms: latency,
            ..Default::default()
        };
        profile_repo::upsert_many(
            &conn,
            &[
                profile("p-slow", Some(40)),
                profile("p-fast", Some(10)),
                profile("p-mid", Some(25)),
            ],
        )
        .expect("insert profiles");

        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "svc-active".to_string(),
                name: "active".to_string(),
                test_urls: json!(["https://service.test"]).to_string(),
                is_enabled: true,
                ..Default::default()
            },
        )
        .expect("insert service profile");

        // The slowest candidate fails the one active service profile.
        for (id, reachable) in [("p-slow", false), ("p-fast", true), ("p-mid", true)] {
            profile_repo::upsert_service_result(
                &conn,
                id,
                "svc-active",
                reachable,
                chrono::Utc::now(),
            )
            .expect("insert service result");
        }
        conn
    }

    #[test]
    fn platform_info_payload_has_only_mobile_flag() {
        let payload = platform_info();
        assert_eq!(
            serde_json::to_value(&payload).expect("serialize platform info"),
            json!({ "mobile": cfg!(mobile) })
        );
    }

    #[test]
    fn vpn_command_errors_are_generic_and_snake_case() {
        assert_eq!(
            serde_json::to_value(CommandError::VpnPermissionRequired)
                .expect("serialize permission error"),
            json!("vpn_permission_required")
        );
        assert_eq!(
            serde_json::to_value(CommandError::VpnInterfaceUnavailable)
                .expect("serialize interface error"),
            json!("vpn_interface_unavailable")
        );
        assert_eq!(
            CommandError::VpnPermissionRequired.to_string(),
            "vpn permission required"
        );
        assert_eq!(
            CommandError::VpnInterfaceUnavailable.to_string(),
            "vpn interface unavailable"
        );
    }

    #[test]
    fn connect_remote_uses_best_eligible() {
        let conn = seeded_conn();
        let chosen = best_eligible_profile(&conn)
            .expect("select best eligible")
            .expect("a passing profile exists");
        assert_eq!(chosen.id, "p-fast");
        assert_eq!(chosen.latency_ms, Some(10));
    }

    #[test]
    fn connect_none_prefers_best_eligible() {
        let conn = seeded_conn();
        let chosen = select_connect_profile(&conn, None)
            .expect("select best eligible")
            .expect("a passing profile exists");
        assert_eq!(chosen.id, "p-fast");
    }

    #[test]
    fn connect_none_falls_back_only_to_enabled_subscriptions() {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-1".to_string(),
                name: "test".to_string(),
                url: "https://example.test/sub".to_string(),
                enabled: true,
                ..Default::default()
            },
        )
        .expect("insert enabled subscription");
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-disabled".to_string(),
                name: "disabled".to_string(),
                url: "https://example.test/disabled".to_string(),
                enabled: false,
                ..Default::default()
            },
        )
        .expect("insert disabled subscription");
        let profile =
            |id: &str, subscription_id: &str, sort_index: i64, latency: Option<i64>| Profile {
                id: id.to_string(),
                subscription_id: subscription_id.to_string(),
                server_id: id.to_string(),
                link: format!("vless://uuid@node.example.com:443#{id}"),
                latency_ms: latency,
                sort_index,
                ..Default::default()
            };
        // No cached passing results: every enabled profile is unmeasured, so
        // `best_eligible_profile` has no candidate and selection must fall back
        // to the first enabled-present row by (sort_index, id).
        profile_repo::upsert_many(
            &conn,
            &[
                profile("p-slow", "sub-1", 2, None),
                profile("p-fast", "sub-1", -1, None),
                profile("p-mid", "sub-1", 0, None),
                profile("p-disabled", "sub-disabled", -100, Some(1)),
            ],
        )
        .expect("insert profiles");

        let chosen = select_connect_profile(&conn, None)
            .expect("select fallback")
            .expect("an enabled profile exists");
        assert_eq!(chosen.id, "p-fast");
        assert_ne!(chosen.id, "p-disabled");
    }

    #[test]
    fn connect_some_ignores_service_gating() {
        let conn = seeded_conn();
        // p-slow is present+enabled but fails the active service profile;
        // an explicit selection must still resolve it.
        let chosen = select_connect_profile(&conn, Some("p-slow".to_string()))
            .expect("select by id")
            .expect("present enabled profile selected by id");
        assert_eq!(chosen.id, "p-slow");
        assert!(
            select_connect_profile(&conn, Some("missing".to_string()))
                .expect("select by id")
                .is_none()
        );
    }

    #[tokio::test]
    async fn connect_port_in_use_returns_distinct_error_without_faulted_event() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("0.0.0.0", 0)).expect("bind all interfaces");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = false;
        settings_repo::update(&conn, &settings).expect("update settings");

        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(ExitingLauncher),
        );
        let recorder = Arc::new(RecordingEventSink::new());
        set_event_sink(recorder.clone());

        {
            let _permit = state.permit().expect("permit");
            let error = connect_impl(&state, Some("p-1".to_string()))
                .await
                .expect_err("occupied port must surface");
            assert_eq!(error, CommandError::PortInUse);
        }

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Disconnected);
        assert!(runtime.child.is_none());
        assert!(
            !recorder.events().iter().any(|(event, payload)| {
                event == "connection-state" && payload["status"] == json!("faulted")
            }),
            "port conflict must not emit faulted state"
        );
    }

    #[test]
    fn anti_dpi_stub_unsupported() {
        assert_eq!(
            anti_dpi::status().status,
            anti_dpi::AntiDpiMode::Unsupported
        );
    }

    fn state_with_fake_launcher() -> AppState {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        AppState::new(
            conn,
            PathBuf::new(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        )
    }

    async fn enable_current_server_test(state: &AppState, interval_seconds: i64) {
        let mut settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        settings.test_current_server_enabled = true;
        settings.test_current_server_interval_seconds = interval_seconds;
        settings.system_proxy_enabled = false;
        {
            let conn = state.inner.conn.lock().await;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
    }

    async fn mark_connected(state: &AppState) {
        let mut runtime = state.inner.runtime.lock().await;
        runtime.connection.status = ConnectionStatus::Connected;
        runtime.connection.profile_id = Some("p-1".to_string());
    }

    #[tokio::test]
    async fn current_server_tick_skips_when_disabled_disconnected_or_proxy_off() {
        let state = state_with_fake_launcher();
        let mut schedule = CurrentServerSchedule::default();
        assert!(!current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_none());

        enable_current_server_test(&state, 30).await;
        assert!(!current_server_test_tick(&state, &mut schedule).await);
        mark_connected(&state).await;
        assert!(!current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_none());

        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.system_proxy_enabled = true;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        assert!(current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_some());
    }

    #[tokio::test]
    async fn current_server_tick_respects_probe_permit() {
        let state = state_with_fake_launcher();
        let mut schedule = CurrentServerSchedule::default();
        enable_current_server_test(&state, 30).await;
        mark_connected(&state).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.system_proxy_enabled = true;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let _permit = state.probe_permit().expect("hold probe permit");
        assert!(!current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_none());
    }

    #[tokio::test]
    async fn current_server_tick_clears_stale_schedule_after_enable_transition() {
        let state = state_with_fake_launcher();
        let mut schedule = CurrentServerSchedule::default();
        enable_current_server_test(&state, 30).await;
        mark_connected(&state).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.system_proxy_enabled = true;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        assert!(current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_some());

        // A false -> true settings patch bumps this generation in
        // `settings_update`; the loop must drop the pre-disable timestamp.
        // With a stale timestamp the permit gate would skip this tick, so a
        // successful start proves the schedule was cleared.
        state.reset_current_server_schedule();
        assert!(current_server_test_tick(&state, &mut schedule).await);
    }

    #[tokio::test]
    async fn probe_guard_does_not_block_connection_guard() {
        let state = state_with_fake_launcher();
        let probe = state.probe_permit().expect("probe permit");
        assert!(state.connection_permit().is_ok());
        assert_eq!(state.probe_permit().err(), Some(CommandError::ProbeBusy));
        drop(probe);
        assert!(state.probe_permit().is_ok());
    }

    #[tokio::test]
    async fn connection_guard_does_not_block_mutation_guard() {
        let state = state_with_fake_launcher();
        let connection = state.connection_permit().expect("connection permit");
        assert_eq!(
            state.connection_permit().err(),
            Some(CommandError::ConnectionBusy)
        );
        assert!(state.permit().is_ok());
        drop(connection);
        assert!(state.connection_permit().is_ok());
    }

    #[test]
    fn command_names_registered() {
        // Constructing the generated handler proves every command is
        // registered; running a full Tauri app in a unit test would load the
        // host WebView2 runtime, which unit tests must not depend on.
        let _handler = invoke_handler();

        let mut names = COMMAND_NAMES.to_vec();
        names.sort_unstable();
        assert_eq!(
            names,
            vec![
                "anti_dpi_start",
                "anti_dpi_status",
                "anti_dpi_stop",
                "app_version",
                "connection_connect",
                "connection_disconnect",
                "connection_status",
                "feed_services",
                "platform_info",
                "probe_cancel",
                "probe_run",
                "profile_list",
                "routing_profile_activate",
                "routing_profile_create",
                "routing_profile_list",
                "routing_profile_remove",
                "routing_profile_update",
                "routing_rule_create",
                "routing_rule_list",
                "routing_rule_remove",
                "routing_rule_reorder",
                "routing_rule_update",
                "service_profile_create",
                "service_profile_list",
                "service_profile_remove",
                "service_profile_update",
                "settings_get",
                "settings_update",
                "subscription_add",
                "subscription_list",
                "subscription_refresh",
                "subscription_remove",
                "subscription_update",
                "update_check",
                "update_install",
                "update_open_releases",
            ]
        );
    }

    #[test]
    fn disabled_subscription_profiles_excluded() {
        let conn = seeded_conn();
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-disabled".to_string(),
                name: "disabled".to_string(),
                url: "https://example.test/disabled".to_string(),
                enabled: false,
                ..Default::default()
            },
        )
        .expect("insert disabled subscription");
        profile_repo::upsert_many(
            &conn,
            &[Profile {
                id: "p-disabled".to_string(),
                subscription_id: "sub-disabled".to_string(),
                server_id: "p-disabled".to_string(),
                link: "vless://uuid@node.example.com:443#disabled".to_string(),
                latency_ms: Some(1),
                ..Default::default()
            }],
        )
        .expect("insert disabled profile");
        profile_repo::upsert_service_result(
            &conn,
            "p-disabled",
            "svc-active",
            true,
            chrono::Utc::now(),
        )
        .expect("insert service result");

        let ids: Vec<String> = candidates(&conn)
            .expect("candidates")
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        assert!(
            !ids.contains(&"p-disabled".to_string()),
            "disabled subscription must not enter probe/connect candidates"
        );

        // p-disabled is faster (1 ms) but must never win over the enabled p-fast.
        let chosen = best_eligible_profile(&conn)
            .expect("select best eligible")
            .expect("a passing profile exists");
        assert_eq!(chosen.id, "p-fast");
    }

    #[tokio::test]
    async fn child_exit_sets_faulted_and_restores_proxy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let config_path = dir.path().join("xray-p-1-10808.json");
        std::fs::write(&config_path, "{}").expect("write temp config");
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.proxy.apply(10808, &[]).expect("apply proxy");
            runtime.child = Some(Box::new(FakeHandle {
                exited: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }));
            runtime.previous = Some(original.clone());
            runtime.config_path = Some(config_path.clone());
            runtime.connection = ConnectionStatePayload {
                status: ConnectionStatus::Connected,
                profile_id: Some("p-1".to_string()),
                proxy_port: Some(10808),
            };
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert_ne!(runtime.proxy.current().expect("current proxy"), original);
        }

        let _permit = state.permit().expect("permit");
        assert!(
            handle_exited_child(&state)
                .await
                .expect("child exit transition")
        );

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Faulted);
        assert!(runtime.child.is_none());
        assert!(runtime.previous.is_none());
        assert!(runtime.config_path.is_none());
        assert_eq!(runtime.proxy.current().expect("restored proxy"), original);
        assert!(!config_path.exists());
    }

    fn conn_with_profiles() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-1".to_string(),
                name: "test".to_string(),
                url: "https://example.test/sub".to_string(),
                enabled: true,
                ..Default::default()
            },
        )
        .expect("insert subscription");
        let profile = |id: &str| Profile {
            id: id.to_string(),
            subscription_id: "sub-1".to_string(),
            server_id: id.to_string(),
            link: format!("vless://uuid@node.example.com:443#{id}"),
            protocol: Some("vless".to_string()),
            address: Some("node.example.com".to_string()),
            port: Some(443),
            raw_config: json!({"security": "none", "type": "raw"}).to_string(),
            ..Default::default()
        };
        profile_repo::upsert_many(&conn, &[profile("p-1"), profile("p-best")])
            .expect("insert profiles");
        conn
    }

    fn conn_with_reconnect_candidates() -> Connection {
        let conn = conn_with_profiles();
        profile_repo::set_result(&conn, "p-1", Some(20), true, Utc::now())
            .expect("seed p-1 result");
        profile_repo::set_result(&conn, "p-best", Some(10), true, Utc::now())
            .expect("seed p-best result");
        conn
    }

    fn seed_fresh_candidates(state: &AppState, samples: &[(&str, u64)]) {
        let _cancel = state.start_probe();
        let mut candidates = state
            .inner
            .fresh_reconnect_candidates
            .lock()
            .expect("lock fresh candidates");
        let pool = candidates.as_mut().expect("cycle candidates");
        for (id, latency) in samples {
            pool.push(((*id).to_string(), *latency, true));
        }
    }

    async fn prepare_connected(
        state: &AppState,
        profile_id: &str,
        previous: PreviousProxy,
        port: u16,
        stopped: Arc<AtomicBool>,
        exited: bool,
    ) -> std::path::PathBuf {
        prepare_connected_child(
            state,
            profile_id,
            previous,
            port,
            Box::new(FakeHandle { exited, stopped }),
        )
        .await
    }

    async fn prepare_connected_child(
        state: &AppState,
        profile_id: &str,
        previous: PreviousProxy,
        port: u16,
        child: Box<dyn CoreHandle>,
    ) -> std::path::PathBuf {
        let config_path = state
            .inner
            .config_dir
            .join(format!("xray-{profile_id}-{port}.json"));
        std::fs::write(&config_path, "{}").expect("write temp config");
        let mut runtime = state.inner.runtime.lock().await;
        runtime.proxy.apply(port, &[]).expect("apply proxy");
        runtime.child = Some(child);
        runtime.previous = Some(previous);
        runtime.config_path = Some(config_path.clone());
        runtime.connection = ConnectionStatePayload {
            status: ConnectionStatus::Connected,
            profile_id: Some(profile_id.to_string()),
            proxy_port: Some(port),
        };
        config_path
    }

    fn done_event(id: &str, latency: Option<u64>, services: &[(&str, bool)]) -> ProbeServerEvent {
        ProbeServerEvent {
            profile_id: id.to_string(),
            status: ProbeServerStatus::Done,
            latency_ms: latency,
            service_results: services
                .iter()
                .map(|(service_profile_id, reachable)| ProbeServiceResult {
                    service_profile_id: (*service_profile_id).to_string(),
                    reachable: *reachable,
                })
                .collect(),
        }
    }

    #[test]
    fn absent_current_picks_best_done_server() {
        let conn = conn_with_profiles();
        let event = done_event("p-best", Some(10), &[]);
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &event).expect("select target"),
            Some("p-best".to_string())
        );
    }

    #[test]
    fn present_current_no_emergency_switch() {
        let conn = conn_with_profiles();
        let event = done_event("p-best", Some(10), &[]);
        assert_eq!(
            missing_server_target(&conn, Some("p-1"), &event).expect("select target"),
            None
        );
        assert_eq!(
            missing_server_target(&conn, None, &event).expect("select target"),
            None
        );
    }

    #[test]
    fn failing_sample_no_emergency_switch() {
        let conn = conn_with_profiles();

        let mut failed = done_event("p-best", Some(10), &[]);
        failed.status = ProbeServerStatus::Failed;
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &failed).expect("select target"),
            None
        );

        for latency in [None, Some(0)] {
            let event = done_event("p-best", latency, &[]);
            assert_eq!(
                missing_server_target(&conn, Some("p-gone"), &event).expect("select target"),
                None
            );
        }

        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "svc-active".to_string(),
                name: "active".to_string(),
                test_urls: json!(["https://service.test"]).to_string(),
                is_enabled: true,
                ..Default::default()
            },
        )
        .expect("insert service profile");

        let missing_service = done_event("p-best", Some(10), &[]);
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &missing_service).expect("select target"),
            None
        );
        let unreachable_service = done_event("p-best", Some(10), &[("svc-active", false)]);
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &unreachable_service).expect("select target"),
            None
        );
    }

    #[test]
    fn missing_target_uses_persisted_delay() {
        let conn = conn_with_profiles();
        profile_repo::set_result(&conn, "p-1", Some(5), true, Utc::now()).expect("seed result");
        let event = done_event("p-best", Some(10), &[]);
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &event).expect("select target"),
            Some("p-1".to_string())
        );
    }

    #[test]
    fn missing_server_target_ignores_persisted_failed_service() {
        let conn = conn_with_profiles();
        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "svc-active".to_string(),
                name: "active".to_string(),
                test_urls: json!(["https://service.test"]).to_string(),
                is_enabled: true,
                ..Default::default()
            },
        )
        .expect("insert service profile");
        profile_repo::set_result(&conn, "p-1", Some(5), false, Utc::now()).expect("seed result");
        profile_repo::upsert_service_result(&conn, "p-1", "svc-active", false, Utc::now())
            .expect("seed failed service result");

        let event = done_event("p-best", Some(10), &[("svc-active", true)]);
        assert_eq!(
            missing_server_target(&conn, Some("p-gone"), &event).expect("select target"),
            Some("p-best".to_string()),
            "a stale faster server failing an active service must not win"
        );
    }

    #[tokio::test]
    async fn absent_current_switches_without_disconnecting() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let proxy = Arc::new(InMemoryProxy::new(original.clone()));
        let restores = Arc::new(AtomicUsize::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(SharedProxy {
                inner: proxy.clone(),
                restores: restores.clone(),
            }),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        // Connected to a server that is no longer in the imported profile list.
        prepare_connected(&state, "p-gone", original, port, stopped.clone(), false).await;

        switch_if_current_missing(&state, &settings, &done_event("p-best", Some(10), &[]))
            .await
            .expect("emergency switch");

        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
            assert!(runtime.last_switch.is_none(), "cooldown must not be touched");
        }
        assert_eq!(
            proxy.state(),
            PreviousProxy::Manual {
                server: proxy_string(port),
                override_list: override_string(&[]),
            },
            "proxy ownership stays with the new core"
        );
        assert_eq!(
            restores.load(Ordering::SeqCst),
            0,
            "switch must never restore the original proxy first"
        );
        assert!(stopped.load(Ordering::SeqCst), "old core must be stopped");
    }

    #[tokio::test]
    async fn auto_reconnect_off_no_emergency_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = false;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-gone", original, port, stopped, false).await;

        switch_if_current_missing(&state, &settings, &done_event("p-best", Some(10), &[]))
            .await
            .expect("gate skips");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-gone"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
    }

    #[tokio::test]
    async fn busy_connection_no_emergency_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-gone", original, port, stopped, false).await;

        let _permit = state.connection_permit().expect("connection permit");
        switch_if_current_missing(&state, &settings, &done_event("p-best", Some(10), &[]))
            .await
            .expect("busy tick skipped");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-gone"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
    }

    #[tokio::test]
    async fn switch_while_connected_stops_old_core_and_restores_proxy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        let old_config =
            prepare_connected(&state, "p-1", original.clone(), port, stopped.clone(), false).await;

        {
            let _permit = state.permit().expect("permit");
            connect_impl(&state, Some("p-best".to_string()))
                .await
                .expect("switch");
        }

        assert!(stopped.load(Ordering::SeqCst), "old core must be stopped");
        assert!(!old_config.exists(), "old temp config must be removed");
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(
            runtime.previous.as_ref(),
            Some(&original),
            "original proxy must stay owned, not be replaced with our own proxy"
        );
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
        assert_eq!(runtime.proxy.current().expect("current proxy"), PreviousProxy::Manual {
            server: proxy_string(port),
            override_list: override_string(&[]),
        });
        assert!(runtime.child.is_some());
    }

    #[tokio::test]
    async fn switch_keeps_local_proxy_applied() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        // ProxyEnable=0 analogue: the machine is direct before connecting.
        let original = PreviousProxy::Direct;
        let proxy = Arc::new(InMemoryProxy::new(original.clone()));
        let restores = Arc::new(AtomicUsize::new(0));
        let samples = Arc::new(std::sync::Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(SharedProxy {
                inner: proxy.clone(),
                restores: restores.clone(),
            }),
            Box::new(SamplingLauncher {
                stopped: stopped.clone(),
                proxy: proxy.clone(),
                samples: samples.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original.clone(), port, stopped.clone(), false).await;

        {
            let _permit = state.permit().expect("permit");
            connect_impl(&state, Some("p-best".to_string()))
                .await
                .expect("switch");
        }

        let local = PreviousProxy::Manual {
            server: proxy_string(port),
            override_list: override_string(&[]),
        };
        assert_eq!(
            restores.load(Ordering::SeqCst),
            0,
            "switch must not restore the user's original proxy"
        );
        let observed = samples
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        assert!(!observed.is_empty(), "launcher must sample proxy state");
        assert!(
            observed.iter().all(|value| value == &local),
            "proxy must stay pointed at the local proxy across the switch: {observed:?}"
        );
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.proxy.current().expect("current proxy"), local);
        assert_eq!(
            runtime.previous.as_ref(),
            Some(&original),
            "original state must stay owned across the switch"
        );
    }

    #[test]
    fn reconnect_target_rechecks_fresh_runtime_state() {
        let mut settings = Settings::default();
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        let candidates = vec![
            ("p-1".to_string(), 20, true),
            ("p-best".to_string(), 10, true),
        ];
        let stale_now = Utc::now() - ChronoDuration::seconds(120);
        let stale_last_switch = stale_now - ChronoDuration::seconds(120);

        // Stale pre-permit snapshot: switch is justified.
        assert_eq!(
            reconnect_target(
                Some("p-1"),
                ConnectionStatus::Connected,
                Some(stale_last_switch),
                &settings,
                &candidates,
                stale_now
            ),
            Some("p-best".to_string())
        );

        // Fresh post-permit snapshot: another switch happened meanwhile, so
        // cooldown must suppress the second switch.
        assert_eq!(
            reconnect_target(
                Some("p-best"),
                ConnectionStatus::Connected,
                Some(Utc::now()),
                &settings,
                &candidates,
                Utc::now()
            ),
            None
        );
    }

    #[tokio::test]
    async fn reconnect_tick_skips_when_auto_reconnect_disabled() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = false;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
        assert!(runtime.last_switch.is_none());
    }

    #[tokio::test]
    async fn reconnect_tick_skips_when_not_connected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.connection.status = ConnectionStatus::Disconnected;
            runtime.last_switch = None;
        }

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
        assert!(runtime.last_switch.is_none());
    }

    #[tokio::test]
    async fn reconnect_tick_skips_when_connection_busy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }
        let _permit = state.connection_permit().expect("hold connection permit");

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
        assert!(runtime.last_switch.is_none());
    }

    #[tokio::test]
    async fn reconnect_tick_ignores_untested_cached_candidates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        // Current has a stale better result; it was not tested in this cycle.
        profile_repo::set_result(&conn, "p-1", Some(1), true, Utc::now())
            .expect("seed stale current result");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }
        seed_fresh_candidates(&state, &[("p-best", 10)]);

        assert!(reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
    }

    #[tokio::test]
    async fn reconnect_tick_switches_while_probe_guard_held() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }
        seed_fresh_candidates(&state, &[("p-1", 50), ("p-best", 10)]);
        let _probe_permit = state.probe_permit().expect("hold probe permit");

        assert!(reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
        assert!(runtime.last_switch.is_some());
    }

    #[tokio::test]
    async fn reconnect_tick_records_last_switch_on_success() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 60;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }
        seed_fresh_candidates(&state, &[("p-1", 50), ("p-best", 10)]);

        assert!(reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
        assert!(runtime.last_switch.is_some());
    }

    #[tokio::test]
    async fn reconnect_gate_records_last_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;

        let now: DateTime<Utc> = DateTime::parse_from_rfc3339("2026-11-25T00:00:00.000Z")
            .expect("parse timestamp")
            .with_timezone(&Utc);
        let candidates = vec![
            ("p-1".to_string(), 20, true),
            ("p-best".to_string(), 10, true),
        ];
        let mut reconnect_settings = settings.clone();
        reconnect_settings.auto_reconnect_enabled = false;
        reconnect_settings.reconnect_cooldown_seconds = 60;

        {
            apply_reconnect(&state, &reconnect_settings, &candidates, now)
                .await
                .expect("disabled gate");
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
            assert!(runtime.last_switch.is_none());
        }

        reconnect_settings.auto_reconnect_enabled = true;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }
        {
            apply_reconnect(&state, &reconnect_settings, &candidates, now)
                .await
                .expect("cooldown gate");
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
        }

        // Decision timestamp deliberately stale: the recorded switch time must
        // be the actual switch time, not the time the decision was fed in.
        // Cooldown is irrelevant here; earlier assertions already pinned it.
        reconnect_settings.reconnect_cooldown_seconds = 0;
        let decision_now = Utc::now() - ChronoDuration::seconds(120);
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(decision_now);
        }
        {
            apply_reconnect(&state, &reconnect_settings, &candidates, decision_now)
                .await
                .expect("switch after cooldown");
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
            assert!(
                runtime.last_switch.is_some_and(|value| value > decision_now),
                "switch timestamp must be newer than the decision timestamp"
            );
        }
    }

    #[tokio::test]
    async fn apply_reconnect_skips_when_connection_busy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 0;
        settings_repo::update(&conn, &settings).expect("update settings");

        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "p-1", original, port, stopped, false).await;

        let candidates = vec![
            ("p-1".to_string(), 20, true),
            ("p-best".to_string(), 10, true),
        ];
        // A manual connect owns the connection slot; the probe tick must skip
        // instead of stealing it or surfacing a busy error.
        let _permit = state.connection_permit().expect("connection permit");
        apply_reconnect(&state, &settings, &candidates, Utc::now())
            .await
            .expect("busy connection slot is skipped, not an error");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
        assert!(runtime.last_switch.is_none());
    }

    #[tokio::test]
    async fn child_crash_restore_failure_is_surfaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(FailingRestoreProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let config_path = prepare_connected(
            &state,
            "p-1",
            original,
            10808,
            Arc::new(AtomicBool::new(false)),
            true,
        )
        .await;

        {
            let _permit = state.permit().expect("permit");
            let result = handle_exited_child(&state).await;
            assert_eq!(
                result.expect_err("restore failure must surface"),
                CommandError::Proxy
            );
        }

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Faulted);
        assert!(runtime.child.is_none());
        assert!(runtime.previous.is_none());
        assert!(runtime.config_path.is_none());
        assert_eq!(
            runtime.proxy.current().expect("proxy still ours"),
            PreviousProxy::Manual {
                server: proxy_string(10808),
                override_list: override_string(&[]),
            }
        );
        assert!(!config_path.exists());
    }

    #[test]
    fn connection_state_event_emitted() {
        let recorder = Arc::new(RecordingEventSink::new());
        set_event_sink(recorder.clone());

        emit_connection(&ConnectionStatePayload {
            status: ConnectionStatus::Faulted,
            profile_id: Some("p-1".to_string()),
            proxy_port: None,
        });

        let expected = json!({
            "status": "faulted",
            "profileId": "p-1",
            "proxyPort": null,
        });
        assert!(
            recorder
                .events()
                .iter()
                .any(|(event, payload)| event == "connection-state" && *payload == expected),
            "connection-state event with camelCase payload must be emitted"
        );
    }

    #[tokio::test]
    async fn switch_failure_preserves_old_core_and_proxy() {
        let original = PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>;intranet".to_string(),
        };

        // Failed stop: the old child guard must stay owned, not be dropped.
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings_repo::update(&conn, &settings).expect("update settings");

        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        let config_path = prepare_connected_child(
            &state,
            "p-1",
            original.clone(),
            port,
            Box::new(FailingStopHandle),
        )
        .await;
        {
            let _permit = state.permit().expect("permit");
            let error = connect_impl(&state, Some("p-best".to_string()))
                .await
                .expect_err("stop failure must surface");
            assert_eq!(error, CommandError::Core);
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert!(runtime.child.is_some(), "old core guard must stay owned");
            assert_eq!(runtime.previous.as_ref(), Some(&original));
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
            assert_eq!(
                runtime.proxy.current().expect("proxy still ours"),
                PreviousProxy::Manual {
                    server: proxy_string(port),
                    override_list: override_string(&[]),
                }
            );
        }
        assert!(config_path.exists(), "old config must remain for recovery");

        // Failed restore: previous proxy and config stay recoverable. A switch
        // with the system proxy disabled is the only switch that restores; a
        // switch with it enabled keeps the local proxy applied (no leak).
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = false;
        settings_repo::update(&conn, &settings).expect("update settings");

        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(FailingRestoreProxy::new(original.clone())),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let config_path = prepare_connected(
            &state,
            "p-1",
            original.clone(),
            port,
            Arc::new(AtomicBool::new(false)),
            false,
        )
        .await;
        {
            let _permit = state.permit().expect("permit");
            let error = connect_impl(&state, Some("p-best".to_string()))
                .await
                .expect_err("restore failure must surface");
            assert_eq!(error, CommandError::Proxy);
        }
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(
                runtime.previous.as_ref(),
                Some(&original),
                "previous proxy must stay recoverable"
            );
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
            assert_eq!(
                runtime.proxy.current().expect("proxy still ours"),
                PreviousProxy::Manual {
                    server: proxy_string(port),
                    override_list: override_string(&[]),
                }
            );
        }
        assert!(config_path.exists(), "old config must remain for recovery");
    }

    /// A probe that fails before persistence must still emit one terminal
    /// `probe-finished`, otherwise the UI stays `probeTesting=true` with Run
    /// disabled forever. The success path emits in `persist_probe_samples`.
    #[derive(Default)]
    struct FinishingProgress {
        finished: std::sync::Mutex<Vec<ProbeOutcome>>,
    }

    impl ProbeProgress for FinishingProgress {
        fn on_server(&self, _event: &crate::probe::cycle::ProbeServerEvent) {}
        fn on_progress(&self, _tested: usize, _total: usize) {}
        fn on_cancelled(&self) {}
        fn on_finished(&self, outcome: &ProbeOutcome) {
            self.finished
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(outcome.clone());
        }
    }

    #[tokio::test]
    async fn probe_failure_emits_exactly_one_terminal_finished_event() {
        let state = state_with_fake_launcher();
        // Drop the settings table so `run_impl` fails before any cycle starts.
        {
            let conn = state.inner.conn.lock().await;
            conn.execute_batch("DROP TABLE settings;")
                .expect("drop settings table");
        }
        let progress = FinishingProgress::default();
        let (_tx, rx) = watch::channel(false);

        let result = probe::run_impl(&state, false, rx, &progress).await;
        assert_eq!(result.err(), Some(CommandError::Storage));

        let finished = progress.finished.lock().expect("lock finished");
        assert_eq!(finished.len(), 1, "exactly one terminal event on error");
        assert_eq!(finished[0].tested, 0);
        assert_eq!(finished[0].sorted, 0);
        assert!(!finished[0].cancelled);
    }
}
