//! Tauri command surface. Mutating commands take their domain's single-occupancy
//! permit (connection, probe or mutation) first; read commands never mutate
//! storage or OS state.
//! Payloads are camelCase to match `packages/contracts`; the database stays
//! snake_case. No URL, credential, raw config or generated config is logged.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;
use tokio::sync::{watch, Mutex};
use tokio::time::MissedTickBehavior;

use crate::core::job::JobHandle;
use crate::core::snapshot::ConfigSnapshot;
use crate::core::supervisor::{binary_path_with_resource_dir, ChildGuard, SupervisorError};
use crate::platform::proxy::{PreviousProxy, ProxyBackend};
use crate::platform::vpn::{NoopVpnBackend, VpnBackend};
use crate::probe::scheduler::should_refetch;
use crate::state::{MutationGuard, MutationPermit};
use crate::storage::repos::{settings_repo, subscription_repo};

pub mod connection;
pub mod feed;
pub mod platform;
pub mod probe;
pub mod reconnect;
pub mod routing;
pub mod server_tags;
pub mod service_profile;
pub mod settings;
pub mod shared;
pub mod subscription;
pub mod update;
pub mod version;

pub use connection::{connection_connect, connection_disconnect, connection_status};
pub use feed::feed_services;
pub(crate) use platform::{
    anti_dpi_start, anti_dpi_status, anti_dpi_stop, bootstrap, child_exit_watch, platform_info,
};
pub use probe::{best_eligible_profile, probe_cancel, probe_run, profile_list};
pub use reconnect::{auto_test_loop, current_server_test_loop, reconnect_loop};
#[cfg(mobile)]
pub use reconnect::shade_action_loop;
pub use routing::{
    routing_profile_activate, routing_profile_create, routing_profile_list, routing_profile_remove,
    routing_profile_update, routing_rule_create, routing_rule_list, routing_rule_remove,
    routing_rule_reorder, routing_rule_update,
};
pub use service_profile::{
    service_profile_create, service_profile_list, service_profile_remove, service_profile_update,
};
pub use server_tags::{
    server_blacklist_set, server_tag_add, server_tag_remove, server_tags_list, server_tags_set,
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
    Reconnecting,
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
    fn launch(&self, snapshot: &ConfigSnapshot)
        -> std::result::Result<Box<dyn CoreHandle>, String>;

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
        self.binaries_dir
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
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
    fn launch(
        &self,
        snapshot: &ConfigSnapshot,
    ) -> std::result::Result<Box<dyn CoreHandle>, String> {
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
    /// Mass probe domain: the auto-test cycle and a manual `probe_run`.
    probe_guard: MutationGuard,
    /// Current-server probe domain: the periodic single-server loop. Independent
    /// of `probe_guard` so the live server can be probed while a mass cycle is
    /// still running (total concurrent cores stay `test_concurrency + 1`).
    current_probe_guard: MutationGuard,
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
    // Current-server probe domain, fully independent of the mass cycle: its own
    // running flag and cancel watch so a mass Stop cannot cancel the live
    // server probe and vice versa. Only the current loop flips this flag.
    current_probe_running: std::sync::Mutex<bool>,
    current_probe_cancel_tx: watch::Sender<bool>,
    /// Passing samples received during the current probe cycle, used by
    /// event-driven reconnect before persistence writes them to SQLite.
    fresh_reconnect_candidates: std::sync::Mutex<Option<Vec<(String, u64, bool)>>>,
    /// Session-only manual server pin: set by a successful explicit Connect,
    /// cleared by Disconnect/teardown. Ordinary latency-based auto-reconnect
    /// must not override it while the pinned server is live and passing.
    manual_profile_id: std::sync::Mutex<Option<String>>,
    /// Invalidated by settings updates that enable current-server testing; the
    /// loop discards its prior `last_started` when this generation changes.
    current_server_schedule_generation: std::sync::atomic::AtomicU64,
    /// Session-only desired connection intent: set on a successful manual
    /// Connect or successful live switch, cleared on disconnect/teardown.
    /// Automatic recovery keys off this flag plus the recovery generation.
    desired_connected: std::sync::atomic::AtomicBool,
    /// Bumped on every desired-intent change so recovery tasks can detect a
    /// stale snapshot and drop their stale backoff/generation token.
    recovery_generation: std::sync::atomic::AtomicU64,
    /// Session-only recovery backoff: consecutive failed recovery attempts
    /// and the deadline before the next attempt is allowed. Reset on success
    /// or when the desired intent is cleared.
    recovery_attempts: std::sync::atomic::AtomicU32,
    recovery_next_attempt_at: std::sync::Mutex<Option<tokio::time::Instant>>,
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
        Self::new_with_job(
            conn,
            config_dir,
            proxy,
            launcher,
            Arc::new(JobHandle::noop()),
        )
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
                current_probe_guard: MutationGuard::default(),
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
                current_probe_running: std::sync::Mutex::new(false),
                current_probe_cancel_tx: watch::Sender::new(false),
                fresh_reconnect_candidates: std::sync::Mutex::new(None),
                manual_profile_id: std::sync::Mutex::new(None),
                current_server_schedule_generation: std::sync::atomic::AtomicU64::new(0),
                desired_connected: std::sync::atomic::AtomicBool::new(false),
                recovery_generation: std::sync::atomic::AtomicU64::new(0),
                recovery_attempts: std::sync::atomic::AtomicU32::new(0),
                recovery_next_attempt_at: std::sync::Mutex::new(None),
            }),
        }
    }

    /// Shared job owning this state's connection cores.
    pub fn job(&self) -> Arc<JobHandle> {
        self.inner.job.clone()
    }

    pub(crate) fn connection_permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .connection_guard
            .try_acquire()
            .map_err(|_| CommandError::ConnectionBusy)
    }

    /// Non-blocking variant for the crash watcher: skip the tick when a
    /// connection command already owns the slot.
    pub(crate) fn try_connection_permit(&self) -> Option<MutationPermit> {
        self.inner.connection_guard.try_acquire().ok()
    }

    fn probe_permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .probe_guard
            .try_acquire()
            .map_err(|_| CommandError::ProbeBusy)
    }

    /// Current-server probe domain permit. Non-blocking like every domain
    /// guard; the loop treats a busy slot as "skip this tick". Fully independent
    /// of `probe_permit`, so a running mass cycle does not starve the live
    /// server probe.
    fn current_probe_permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .current_probe_guard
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

    /// Clear the current cycle's samples so a manual Connect cannot be
    /// immediately overridden by a switch computed from an earlier sample.
    pub(crate) fn clear_fresh_reconnect_candidates(&self) {
        *self
            .inner
            .fresh_reconnect_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Vec::new());
    }

    /// Pin the server explicitly chosen by the user. `None` clears the pin.
    pub(crate) fn pin_manual_profile(&self, profile_id: Option<String>) {
        *self
            .inner
            .manual_profile_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = profile_id;
    }

    pub(crate) fn manual_profile_id(&self) -> Option<String> {
        self.inner
            .manual_profile_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn clear_manual_profile(&self) {
        self.pin_manual_profile(None);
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

    /// Begin a current-server probe: clear any previous stop request, mark the
    /// domain as running and hand out the watch receiver. Mirrors `start_probe`
    /// but owns a separate running flag and cancel watch, so the mass cycle's
    /// Stop and this probe never share state. Does not touch
    /// `fresh_reconnect_candidates` — that set belongs to the mass cycle.
    pub fn start_current_probe(&self) -> watch::Receiver<bool> {
        let mut running = self
            .inner
            .current_probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *running = true;
        self.inner.current_probe_cancel_tx.send_replace(false);
        self.inner.current_probe_cancel_tx.subscribe()
    }

    /// End a current-server probe. Clears the running flag only; the cancel
    /// watch is reset by the next `start_current_probe`.
    pub fn finish_current_probe(&self) {
        let mut running = self
            .inner
            .current_probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *running = false;
    }

    /// Stop the in-flight current-server probe (used when the loop should stop
    /// it, e.g. on disconnect/disable). Returns `true` when a probe was running
    /// and the flag flipped. Does not emit `probe-cancelled`: the current probe
    /// is silent and reuses the row events only.
    pub fn cancel_current_probe(&self) -> bool {
        let running = self
            .inner
            .current_probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !*running {
            return false;
        }
        // `send_replace` is atomic; a repeat call does not re-flip observers.
        self.inner.current_probe_cancel_tx.send_replace(true);
        true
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

    /// Session-only desired-on intent. Every call bumps the recovery
    /// generation so a recovery loop holding the previous generation can
    /// detect that its snapshot went stale. `false` only clears the intent;
    /// it never resets recovery backoff state (later tasks own backoff reset).
    pub(crate) fn set_desired_connected(&self, desired: bool) -> u64 {
        self.inner
            .desired_connected
            .store(desired, std::sync::atomic::Ordering::Release);
        self.inner
            .recovery_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            .wrapping_add(1)
    }

    pub(crate) fn desired_connected(&self) -> bool {
        self.inner
            .desired_connected
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn recovery_generation(&self) -> u64 {
        self.inner
            .recovery_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Current consecutive recovery failure count.
    pub(crate) fn recovery_attempts(&self) -> u32 {
        self.inner
            .recovery_attempts
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Whether a recovery attempt is allowed now (no deadline set, or due).
    pub(crate) fn recovery_due(&self) -> bool {
        let guard = self
            .inner
            .recovery_next_attempt_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.is_none_or(|deadline| tokio::time::Instant::now() >= deadline)
    }

    /// Record a failed recovery attempt: bump the count and schedule the
    /// next attempt after the bounded delay for that count. Returns the new
    /// delay in seconds.
    pub(crate) fn record_recovery_failure(&self) -> u64 {
        let attempt = self
            .inner
            .recovery_attempts
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let delay = crate::reconnect::recovery_delay_after_attempt(attempt);
        let mut guard = self
            .inner
            .recovery_next_attempt_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(tokio::time::Instant::now() + StdDuration::from_secs(delay));
        delay
    }

    /// Reset recovery backoff after a successful recovery connect.
    pub(crate) fn reset_recovery_backoff(&self) {
        self.inner
            .recovery_attempts
            .store(0, std::sync::atomic::Ordering::Release);
        let mut guard = self
            .inner
            .recovery_next_attempt_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
    }

    pub(crate) fn permit(&self) -> std::result::Result<MutationPermit, CommandError> {
        self.inner
            .mutation_guard
            .try_acquire()
            .map_err(|_| CommandError::MutationBusy)
    }

    /// All domain guards, for terminal teardown (updater install) that must
    /// exclude in-flight work in every domain before disassembly. Returns
    /// (connection, mass probe, current probe, mutation).
    pub(crate) fn guards(
        &self,
    ) -> (
        &MutationGuard,
        &MutationGuard,
        &MutationGuard,
        &MutationGuard,
    ) {
        (
            &self.inner.connection_guard,
            &self.inner.probe_guard,
            &self.inner.current_probe_guard,
            &self.inner.mutation_guard,
        )
    }

    /// Start the Android foreground-service anchor. Default impl on
    /// desktop/test backends is a no-op.
    pub(crate) fn keep_alive(&self) -> std::result::Result<(), CommandError> {
        self.inner.vpn.keep_alive().map_err(crate::platform::vpn::map_vpn_error)
    }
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
                    crate::logging::warn_code(
                        "subscription_refetch",
                        crate::logging::error_code(&error),
                    );
                }
            }
        }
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
    use crate::commands::platform::{default_proxy, handle_exited_child};
    use crate::commands::reconnect::{
        current_server_test_tick, reconnect_target, reconnect_tick, recovery_tick,
        CurrentServerSchedule,
    };
    use crate::commands::shared::emit_connection;
    use crate::reconnect::{next_recovery_delay, recovery_delay_after_attempt};
    use crate::storage::migrate;
    use crate::storage::models::Settings;

    #[test]
    fn connection_status_reconnecting_serializes_lowercase_and_distinct() {
        let serialized = serde_json::to_string(&ConnectionStatus::Reconnecting).unwrap();
        assert_eq!(serialized, "\"reconnecting\"");
        assert_ne!(ConnectionStatus::Reconnecting, ConnectionStatus::Faulted);
        assert_ne!(ConnectionStatus::Reconnecting, ConnectionStatus::Connected);
    }

    #[test]
    fn default_proxy_reports_supported_backend_per_platform() {
        let dir = tempfile::tempdir().unwrap();
        let proxy = default_proxy(dir.path().join("proxy_previous.json"));
        let current = proxy.current();
        #[cfg(any(windows, target_os = "linux"))]
        assert!(
            current.is_ok(),
            "expected a working backend, got {current:?}"
        );
        #[cfg(not(any(windows, target_os = "linux")))]
        assert!(matches!(
            current,
            Err(crate::platform::proxy::ProxyError::Unsupported)
        ));
    }
    use crate::commands::connection::{connect_impl, select_connect_profile};
    use crate::commands::probe::{
        apply_reconnect, candidates, missing_server_target, switch_if_current_missing,
    };
    use crate::platform::proxy::{
        override_string, proxy_string, InMemoryProxy, PreviousProxy, ProxyBackend, ProxyError,
    };
    use crate::probe::cycle::{
        ProbeOutcome, ProbeProgress, ProbeServerEvent, ProbeServerStatus, ProbeServiceResult,
    };
    use crate::state::{set_event_sink, RecordingEventSink};
    use crate::storage::models::{Profile, ServiceProfile, Subscription};
    use crate::storage::repos::{profile_repo, service_profile_repo, settings_repo};
    use crate::{invoke_handler, COMMAND_NAMES};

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
                Some(10),
                None,
                None,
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

    const RECOVERY_SECRET: &str = "SECRET-NONCE-9-URL";

    /// Serialized form of `error` must never contain a raw secret nonce.
    fn assert_no_secret_in_error(error: &CommandError) {
        let serialized = serde_json::to_value(error).expect("serialize error");
        let text = format!("{serialized} {}", error.to_string());
        assert!(!text.contains(RECOVERY_SECRET), "{text}");
        assert!(!text.contains("://"), "{text}");
        assert!(!text.contains("config"), "{text}");
    }

    #[test]
    fn recovery_allowed_codes_are_stable_and_secret_free() {
        let allowed: &[(CommandError, &str)] = &[
            (CommandError::ConnectionBusy, "connection_busy"),
            (CommandError::Storage, "storage"),
            (CommandError::Proxy, "proxy"),
            (CommandError::Core, "core"),
            (CommandError::NotFound, "not_found"),
            (CommandError::InvalidInput, "invalid_input"),
        ];
        for (error, expected) in allowed {
            assert_eq!(crate::logging::error_code(error), *expected);
            assert_eq!(error.code(), *expected);
            assert_no_secret_in_error(error);
        }
    }

    #[test]
    fn recovery_reconnect_failure_uses_existing_command_error_mapping() {
        // rusqlite / supervisor errors map to generic codes, never raw text.
        let storage = CommandError::from(rusqlite::Error::InvalidQuery);
        assert_eq!(storage, CommandError::Storage);
        assert_eq!(storage.code(), "storage");
        assert_no_secret_in_error(&storage);
        // Display text is fixed per variant, never appended with URL/config.
        for error in [
            CommandError::Core,
            CommandError::Proxy,
            CommandError::NotFound,
            CommandError::Storage,
            CommandError::ConnectionBusy,
        ] {
            let display = error.to_string();
            assert!(!display.contains(RECOVERY_SECRET), "{display}");
            assert!(!display.contains("://"), "{display}");
            assert!(!display.contains("failed to"), "{display}");
            assert!(!display.contains("C:\\"), "{display}");
        }
    }

    #[test]
    fn recovery_reconnecting_payload_contains_only_safe_fields() {
        let payload = ConnectionStatePayload {
            status: ConnectionStatus::Reconnecting,
            profile_id: Some("p-1".to_string()),
            proxy_port: None,
        };
        let value = serde_json::to_value(&payload).expect("serialize payload");
        let object = value.as_object().expect("payload object");
        let keys: Vec<&str> = object.keys().map(String::as_str).collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, ["profileId", "proxyPort", "status"]);
        let text = value.to_string();
        assert!(!text.contains(RECOVERY_SECRET), "{text}");
        assert!(!text.contains("://"), "{text}");
        assert!(!text.contains("config"), "{text}");
        assert!(!text.contains("url"), "{text}");
        assert!(!text.contains("token"), "{text}");
        assert_eq!(text.contains("reconnecting"), true);
    }

    #[test]
    fn recovery_log_sites_use_stable_codes_only() {
        // Source audit scoped to recovery_tick: every log call in the body
        // must be a stable-code site (warn_code/debug_code with a
        // CommandError .code()/error_code value, or debug_error on the typed
        // CommandError). Whitespace is collapsed first so multi-line calls
        // (e.g. debug_code(\n "recovery_loop",\n ...code())) cannot evade
        // the per-line checks, and every recovery_loop site must be present.
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
        let reconnect_src =
            std::fs::read_to_string(root.join("commands/reconnect.rs")).expect("reconnect.rs");
        let recovery_body = reconnect_src
            .split("pub(crate) async fn recovery_tick")
            .nth(1)
            .expect("recovery_tick body")
            .split("pub async fn reconnect_loop")
            .next()
            .expect("recovery_tick end");
        let flat: String = recovery_body.split_whitespace().collect::<Vec<_>>().join(" ");

        // Required stable-code sites on contention / missing / storage.
        for required in [
            "debug_code( \"recovery_loop\", CommandError::ConnectionBusy.code(), )",
            "debug_code( \"recovery_loop\", CommandError::NotFound.code(), )",
            "warn_code(\"recovery_loop\", CommandError::Storage.code());",
            "warn_code( \"recovery_loop\", CommandError::Storage.code(), );",
        ] {
            assert!(
                flat.contains(required),
                "missing stable recovery log site: {required}"
            );
        }
        assert_eq!(
            flat.matches("CommandError::NotFound.code()").count(),
            2,
            "missing-target and ineligible-target sites both use not_found"
        );
        assert_eq!(
            flat.matches("CommandError::Storage.code()").count(),
            3,
            "settings, target-selection and eligibility storage sites"
        );
        // Exactly the permit-contention debug site uses connection_busy.
        assert_eq!(
            flat.matches("CommandError::ConnectionBusy.code()").count(),
            1
        );

        // Every log call in the body is one of the three safe forms, and no
        // call interpolates target/profile/URL/config data. Scan each call
        // from its opening paren to the matching close (nesting-aware).
        let mut sites = 0usize;
        let bytes = flat.as_bytes();
        let mut idx = 0usize;
        while idx < flat.len() {
            let hit = ["warn_code(", "debug_code(", "debug_error("]
                .iter()
                .filter_map(|needle| flat[idx..].find(needle).map(|pos| (pos, *needle)))
                .min_by_key(|(pos, _)| *pos);
            let Some((pos, needle)) = hit else { break };
            let start = idx + pos;
            let open = start + needle.len() - 1;
            let mut depth = 0i32;
            let mut end = open;
            while end < bytes.len() {
                match bytes[end] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            assert!(end < bytes.len(), "unbalanced log call at {start}");
            let call = &flat[start..=end];
            sites += 1;
            assert!(
                call.contains(".code()")
                    || call.contains("error_code(")
                    || call.starts_with("debug_error("),
                "log call must carry a stable code or typed error only: {call}"
            );
            for forbidden in ["target", "profile_id", "format!", "://", "config"] {
                assert!(
                    !call.contains(forbidden),
                    "log call must not carry {forbidden}: {call}"
                );
            }
            assert!(
                call.contains("\"recovery_loop\""),
                "log call must use the recovery_loop operation label: {call}"
            );
            idx = end + 1;
        }
        assert_eq!(sites, 8, "expected 8 recovery_tick log sites, found {sites}");
        // No raw interpolation of the chosen target anywhere in the body.
        assert!(
            !flat.contains("target}"),
            "recovery code must not interpolate target into logs"
        );
    }

    #[tokio::test]
    async fn recovery_failed_connect_never_surfaces_raw_native_text() {
        // Target exists on disk but a failing launcher makes connect_impl
        // return a generic Core error; recovery_tick must swallow it into a
        // bounded failure (false) and keep status retryable, never leaking
        // the launcher's raw message (which here embeds a URL/config nonce).
        struct SecretFailingLauncher;
        impl CoreLauncher for SecretFailingLauncher {
            fn launch(
                &self,
                _snapshot: &ConfigSnapshot,
            ) -> std::result::Result<Box<dyn CoreHandle>, String> {
                Err(format!(
                    "native launch failed for https://x/?t={RECOVERY_SECRET} config {{}}"
                ))
            }
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = true;
            settings.system_proxy_enabled = false;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(SecretFailingLauncher),
        );
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        let ok = recovery_tick(&state, generation).await;
        assert!(!ok, "failing launcher must not report recovery success");
        let status = runtime_status(&state).await;
        assert_ne!(status, ConnectionStatus::Reconnecting);
        assert_eq!(state.recovery_attempts(), 1);
        // The generic mapping: connect_impl discards launcher text as Core.
        let core = CommandError::Core;
        assert_eq!(crate::logging::error_code(&core), "core");
        assert_no_secret_in_error(&core);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn recovery_target_missing_logs_stable_code_only() {
        // No present+enabled profiles: select_connect_profile returns None,
        // recovery_tick returns false without emitting Reconnecting, and the
        // only stable code that could surface is not_found/storage.
        let state = recovery_state_with(true);
        {
            let conn = state.inner.conn.lock().await;
            conn.execute("UPDATE profiles SET present = 0 WHERE 1=1", [])
                .expect("mark all absent");
        }
        let generation = state.set_desired_connected(true);
        set_runtime_status(
            &state,
            ConnectionStatus::Faulted,
            Some("p-missing-secret"),
        )
        .await;
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
        // Status payload must not echo the missing id as a new error text.
        let runtime = state.inner.runtime.lock().await;
        let payload = serde_json::to_value(&runtime.connection).expect("payload");
        assert_eq!(payload["status"], json!("faulted"));
        let text = payload.to_string();
        assert!(!text.contains("://"), "{text}");
        assert!(!text.contains("config"), "{text}");
        // not_found is the existing code connect_impl would map a missing
        // profile to; recovery suppresses it to a skip. Pin the mapping.
        assert_eq!(CommandError::NotFound.code(), "not_found");
        assert_no_secret_in_error(&CommandError::NotFound);
        assert_no_secret_in_error(&CommandError::Storage);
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
        assert!(select_connect_profile(&conn, Some("missing".to_string()))
            .expect("select by id")
            .is_none());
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

    #[test]
    fn desired_connected_defaults_to_false_with_generation_zero() {
        let state = state_with_fake_launcher();
        assert!(!state.desired_connected());
        assert_eq!(state.recovery_generation(), 0);
    }

    #[test]
    fn desired_connected_set_true_sets_intent_and_increments_generation() {
        let state = state_with_fake_launcher();
        let generation = state.set_desired_connected(true);
        assert!(state.desired_connected());
        assert_eq!(generation, 1);
        assert_eq!(state.recovery_generation(), 1);
    }

    #[test]
    fn desired_connected_set_false_clears_intent_and_increments_generation() {
        let state = state_with_fake_launcher();
        state.set_desired_connected(true);
        let generation = state.set_desired_connected(false);
        assert!(!state.desired_connected());
        assert_eq!(generation, 2);
        assert_eq!(state.recovery_generation(), 2);
    }

    #[test]
    fn desired_connected_repeated_set_false_invalidates_generation_once_per_call() {
        let state = state_with_fake_launcher();
        for _ in 0..3 {
            state.set_desired_connected(false);
        }
        assert!(!state.desired_connected());
        assert_eq!(state.recovery_generation(), 3);
    }

    fn recovery_state_with(flag: bool) -> AppState {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        std::mem::forget(dir);
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = flag;
            settings.system_proxy_enabled = false;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        AppState::new(
            conn,
            PathBuf::new(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        )
    }

    async fn set_runtime_status(state: &AppState, status: ConnectionStatus, profile: Option<&str>) {
        let mut runtime = state.inner.runtime.lock().await;
        runtime.connection.status = status;
        runtime.connection.profile_id = profile.map(str::to_string);
    }

    async fn runtime_status(state: &AppState) -> ConnectionStatus {
        state.inner.runtime.lock().await.connection.status
    }

    #[tokio::test]
    async fn recovery_skips_when_desired_off() {
        let state = recovery_state_with(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        assert!(!recovery_tick(&state, state.recovery_generation()).await);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
    }

    #[tokio::test]
    async fn recovery_skips_when_instant_failover_disabled() {
        let state = recovery_state_with(false);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
    }

    #[tokio::test]
    async fn recovery_attempts_on_faulted_and_resets_on_success() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = true;
            settings.system_proxy_enabled = false;
            settings.local_proxy_port = i64::from(port);
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        state.record_recovery_failure();
        assert_eq!(state.recovery_attempts(), 1);
        // Backoff deadline is in the future: tick must skip without reset.
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(state.recovery_attempts(), 1);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
        state.reset_recovery_backoff();
        assert!(
            recovery_tick(&state, generation).await,
            "recovery should connect"
        );
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Connected);
        assert_eq!(state.recovery_attempts(), 0);
        assert!(state.desired_connected());
    }

    #[tokio::test]
    async fn recovery_skips_when_connected_or_connecting() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Connected, Some("p-1")).await;
        assert!(!recovery_tick(&state, generation).await);
        set_runtime_status(&state, ConnectionStatus::Connecting, Some("p-1")).await;
        assert!(!recovery_tick(&state, generation).await);
    }

    #[tokio::test]
    async fn recovery_skips_when_permit_held_without_reset() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        let _permit = state.connection_permit().expect("connection permit");
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(state.recovery_attempts(), 0);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
    }

    #[tokio::test]
    async fn recovery_skips_stale_generation_after_disconnect() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        let _ = state.set_desired_connected(false);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
    }

    #[tokio::test]
    async fn manual_disconnect_clears_desired_and_bumps_generation_before_teardown() {
        let state = recovery_state_with(true);
        let scheduled_generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;

        // Mirror the `connection_disconnect` command: permit first, revoke
        // intent, then teardown. The already-scheduled recovery generation
        // must be stale before teardown runs.
        let payload = {
            let _permit = state.connection_permit().expect("manual disconnect permit");
            let cleared_generation = state.set_desired_connected(false);
            assert!(
                cleared_generation > scheduled_generation,
                "manual Disconnect must bump the recovery generation"
            );
            assert!(
                !state.desired_connected(),
                "manual Disconnect must clear desired-on before teardown"
            );
            crate::commands::connection::disconnect_impl(&state)
                .await
                .expect("disconnect teardown")
        };
        assert_ne!(
            payload.status,
            ConnectionStatus::Reconnecting,
            "manual Disconnect must never yield Reconnecting"
        );
        assert_eq!(payload.status, ConnectionStatus::Disconnected);
        assert!(
            !recovery_tick(&state, scheduled_generation).await,
            "scheduled recovery tick must skip the stale generation"
        );
        assert_eq!(
            runtime_status(&state).await,
            ConnectionStatus::Disconnected,
            "stale tick must not revive the connection or emit Reconnecting"
        );
    }

    #[tokio::test]
    async fn disconnect_permit_precedence_recovery_try_permit_skips_when_manual_held() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;

        let manual_permit = state.connection_permit().expect("manual permit");
        assert!(
            state.try_connection_permit().is_none(),
            "recovery try_connection_permit must lose to a held manual permit"
        );
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(state.recovery_attempts(), 0);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Faulted);
        drop(manual_permit);

        assert!(
            state.try_connection_permit().is_some(),
            "recovery permit must be free again after the manual permit drops"
        );
    }

    #[tokio::test]
    async fn recovery_permit_held_blocks_manual_permit_with_busy_no_deadlock() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;

        // Acquire the same slot recovery uses (try_connection_permit) and pin
        // that the manual connect/disconnect API returns ConnectionBusy
        // instead of blocking (no deadlock) while recovery holds the slot.
        let _recovery_permit = state
            .try_connection_permit()
            .expect("recovery permit must be acquirable");
        assert_eq!(
            state.connection_permit().err(),
            Some(CommandError::ConnectionBusy),
            "manual permit must surface busy, never block, while recovery holds the slot"
        );
        // Recovery tick itself must also skip while its own slot is held.
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(state.recovery_attempts(), 0);
        drop(_recovery_permit);

        // After release the manual permit is available again (no deadlock).
        assert!(
            state.connection_permit().is_ok(),
            "manual permit must reacquire after the recovery slot frees"
        );
    }

    #[tokio::test]
    async fn shutdown_cleanup_clears_desired_on_and_bumps_generation() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;

        crate::lifecycle::cleanup(&state, None).await;

        assert!(
            !state.desired_connected(),
            "tray/updater shared cleanup must clear desired-on"
        );
        assert!(
            state.recovery_generation() > generation,
            "cleanup must invalidate a scheduled recovery generation"
        );
        assert!(
            !recovery_tick(&state, generation).await,
            "stale recovery tick must skip after shutdown cleanup"
        );
        assert_ne!(runtime_status(&state).await, ConnectionStatus::Reconnecting);
    }

    #[tokio::test]
    async fn tray_exit_cleanup_skips_teardown_when_manual_permit_held() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Connected, Some("p-1")).await;

        // Manual connect holds the connection slot; tray Exit cleanup must
        // still clear desired-on (so no recovery restarts) but skip teardown
        // instead of stealing the slot or deadlocking. The still-owned core
        // is covered by the Job Object as the process exits.
        let _manual = state.connection_permit().expect("manual permit");
        crate::lifecycle::cleanup(&state, None).await;
        assert!(!state.desired_connected());
        assert!(state.recovery_generation() > generation);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Connected);
        assert!(!recovery_tick(&state, generation).await);
    }

    #[tokio::test]
    async fn updater_cleanup_with_held_permit_runs_teardown() {
        let state = recovery_state_with(true);
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Connected, Some("p-1")).await;

        // Updater install already owns every domain guard; handing its held
        // connection permit to cleanup runs teardown without self-deadlock.
        let permit = state.connection_permit().expect("updater-held permit");
        crate::lifecycle::cleanup(&state, Some(permit)).await;
        assert!(!state.desired_connected());
        assert!(state.recovery_generation() > generation);
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Disconnected);
        assert!(!recovery_tick(&state, generation).await);
    }

    #[tokio::test]
    async fn recovery_early_connect_error_restores_retryable_status_and_retries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = true;
            settings.system_proxy_enabled = false;
            // Port 0 makes connect_impl fail early (InvalidInput) after
            // recovery_tick has already emitted Reconnecting.
            settings.local_proxy_port = 0;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let generation = state.set_desired_connected(true);
        set_runtime_status(&state, ConnectionStatus::Faulted, Some("p-1")).await;

        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(
            runtime_status(&state).await,
            ConnectionStatus::Faulted,
            "early connect error must leave retryable Faulted, not Reconnecting"
        );
        assert_eq!(state.recovery_attempts(), 1);
        assert!(!state.recovery_due(), "backoff deadline must be recorded");

        // Make the next tick due with a valid port and prove it re-attempts.
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.local_proxy_port = i64::from(port);
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        state.reset_recovery_backoff();
        assert!(
            recovery_tick(&state, generation).await,
            "later tick must re-attempt and connect"
        );
        assert_eq!(runtime_status(&state).await, ConnectionStatus::Connected);
        assert_eq!(state.recovery_attempts(), 0);
    }

    #[test]
    fn recovery_backoff_monotonic_and_capped_state() {
        let state = state_with_fake_launcher();
        let mut previous = 0u64;
        for _ in 0..10 {
            let delay = state.record_recovery_failure();
            assert!(delay >= previous, "delay must be monotonic");
            assert!(delay <= 60);
            previous = delay;
        }
        assert_eq!(previous, 60);
        assert!(!state.recovery_due());
        state.reset_recovery_backoff();
        assert_eq!(state.recovery_attempts(), 0);
        assert!(state.recovery_due());
        assert_eq!(recovery_delay_after_attempt(0), 1);
        assert_eq!(next_recovery_delay(u64::MAX), 60);
    }

    #[tokio::test]
    async fn desired_connected_set_by_manual_connect_cleared_by_disconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.local_proxy_port = i64::from(port);
            settings.system_proxy_enabled = false;
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        assert!(!state.desired_connected());

        // Manual Connect: permit + connect path (the connection_connect
        // command delegates to connect_impl).
        {
            let _permit = state.connection_permit().expect("connection permit");
            connect_impl(&state, Some("p-1".to_string()))
                .await
                .expect("manual connect");
        }
        assert!(
            state.desired_connected(),
            "successful manual Connect must set desired-on"
        );

        // Manual Disconnect clears the intent (the connection_disconnect
        // command clears after acquiring the permit, before teardown).
        {
            let _permit = state.connection_permit().expect("connection permit");
            state.set_desired_connected(false);
            crate::commands::connection::disconnect_impl(&state)
                .await
                .expect("disconnect");
        }
        assert!(
            !state.desired_connected(),
            "manual Disconnect must clear desired-on"
        );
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
    async fn current_server_tick_runs_while_mass_probe_permit_held() {
        // New parallel behavior: the current-server domain has its own permit,
        // so holding the mass probe permit no longer blocks the current tick.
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
        let _mass_permit = state.probe_permit().expect("hold mass probe permit");
        assert!(
            current_server_test_tick(&state, &mut schedule).await,
            "current tick must start while the mass cycle holds its permit"
        );
        assert!(schedule.last_started.is_some());
        // The mass domain is untouched: the permit is still held by the test.
        assert_eq!(state.probe_permit().err(), Some(CommandError::ProbeBusy));
    }

    #[tokio::test]
    async fn probe_domains_have_independent_permits() {
        // Holding one domain's permit never blocks the other.
        let state = state_with_fake_launcher();
        let mass = state.probe_permit().expect("mass permit");
        assert!(
            state.current_probe_permit().is_ok(),
            "current permit must not be blocked by the mass permit"
        );
        // A second mass acquire collides within the mass domain only.
        assert_eq!(state.probe_permit().err(), Some(CommandError::ProbeBusy));
        drop(mass);

        let current = state.current_probe_permit().expect("current permit");
        assert!(
            state.probe_permit().is_ok(),
            "mass permit must not be blocked by the current permit"
        );
        assert_eq!(
            state.current_probe_permit().err(),
            Some(CommandError::ProbeBusy),
            "current permit collides within its own domain"
        );
        drop(current);
        assert!(state.current_probe_permit().is_ok());
    }

    #[tokio::test]
    async fn current_tick_skips_when_current_permit_held() {
        // No double-start: a second current tick while one is running spawns no
        // new core and does not advance the schedule.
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
        let _current = state.current_probe_permit().expect("hold current permit");
        assert!(!current_server_test_tick(&state, &mut schedule).await);
        assert!(schedule.last_started.is_none());
    }

    #[tokio::test]
    async fn mass_stop_does_not_cancel_current_probe() {
        // Stop isolation: flipping the mass cancel watch leaves the current
        // cancel watch untouched, and vice versa.
        let state = state_with_fake_launcher();
        let mass_cancel = state.start_probe();
        let current_cancel = state.start_current_probe();

        state.inner.probe_cancel_tx.send_replace(true);
        assert!(*mass_cancel.borrow(), "mass cancel must be set");
        assert!(
            !*current_cancel.borrow(),
            "mass Stop must not cancel the current-server probe"
        );

        state.inner.probe_cancel_tx.send_replace(false);
        state.inner.current_probe_cancel_tx.send_replace(true);
        assert!(*current_cancel.borrow(), "current cancel must be set");
        assert!(
            !*mass_cancel.borrow(),
            "current Stop must not cancel the mass cycle"
        );
    }

    #[tokio::test]
    async fn finish_current_probe_leaves_mass_domain_running() {
        // The current probe's finish only clears its own running flag; the mass
        // running flag and its fresh candidate set are untouched.
        let state = state_with_fake_launcher();
        let _mass_cancel = state.start_probe();
        let _current_cancel = state.start_current_probe();
        assert!(state.cancel_current_probe(), "current probe was running");
        state.finish_current_probe();
        assert!(
            !state.cancel_current_probe(),
            "current probe is no longer running after finish"
        );
        // The mass domain still reports running: probe_cancel would be accepted.
        let running = state
            .inner
            .probe_running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(*running, "mass domain must stay running");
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
                "server_blacklist_set",
                "server_tag_add",
                "server_tag_remove",
                "server_tags_list",
                "server_tags_set",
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
            Some(1),
            None,
            None,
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
        assert!(handle_exited_child(&state)
            .await
            .expect("child exit transition"));

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Faulted);
        assert!(runtime.child.is_none());
        assert!(runtime.previous.is_none());
        assert!(runtime.config_path.is_none());
        assert_eq!(runtime.proxy.current().expect("restored proxy"), original);
        assert!(!config_path.exists());
    }

    /// Connected child_exit fixture: exited fake child, proxy applied,
    /// temp config on disk. Caller sets desired-on/scenario before exit.
    async fn child_exit_fixture(
        flag: bool,
        desired_on: bool,
    ) -> (
        tempfile::TempDir,
        AppState,
        Arc<RecordingEventSink>,
        PathBuf,
        PreviousProxy,
        TcpListener,
    ) {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = flag;
            settings.system_proxy_enabled = false;
            settings.local_proxy_port = i64::from(port);
            settings_repo::update(&conn, &settings).expect("update settings");
        }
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
        let recorder = Arc::new(RecordingEventSink::new());
        set_event_sink(recorder.clone());
        if desired_on {
            state.set_desired_connected(true);
        }
        let config_path = prepare_connected_child(
            &state,
            "p-1",
            original.clone(),
            port,
            Box::new(FakeHandle {
                exited: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        )
        .await;
        recorder.events();
        (dir, state, recorder, config_path, original, listener)
    }

    fn connection_statuses(recorder: &RecordingEventSink) -> Vec<String> {
        recorder
            .events()
            .into_iter()
            .filter(|(event, _)| event == "connection-state")
            .map(|(_, payload)| payload["status"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    #[tokio::test]
    async fn child_exit_teardown_hold_races_disconnect_serializes_once() {
        let (_dir, state, recorder, config_path, original, _listener) =
            child_exit_fixture(true, true).await;
        let generation = state.recovery_generation();
        assert!(state.desired_connected(), "fixture must be desired-on");

        // Side A: child-exit handler wins the connection slot and owns the rule-22
        // teardown (proxy restore, config removal, Faulted emission).
        let child_permit = state.connection_permit().expect("child-exit permit");
        assert!(handle_exited_child(&state).await.expect("child exit"));
        drop(child_permit);

        // Side B (same test, sequenced): the manual disconnect permit is
        // acquirable immediately after the child-exit permit drops; its
        // teardown is idempotent — child already gone, proxy already restored,
        // config already removed — and it wins the terminal status with no
        // later yellow/reconnect.
        let manual_permit = state.connection_permit().expect("manual permit after child-exit");
        let _ = state.set_desired_connected(false);
        let payload = crate::commands::connection::disconnect_impl(&state)
            .await
            .expect("disconnect teardown after child-exit");
        drop(manual_permit);

        assert_eq!(payload.status, ConnectionStatus::Disconnected);
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Disconnected);
            assert!(runtime.child.is_none());
            assert!(runtime.previous.is_none());
            assert!(runtime.config_path.is_none());
            assert_eq!(runtime.proxy.current().expect("restored proxy"), original);
        }
        assert!(!config_path.exists(), "config removed exactly once");

        let statuses = connection_statuses(&recorder);
        assert_eq!(
            statuses,
            vec!["faulted".to_string(), "disconnected".to_string()],
            "child-exit owns rule-22 teardown, manual disconnect owns final state"
        );
        assert!(!statuses.iter().any(|status| status == "reconnecting"));
        assert!(!recovery_tick(&state, generation).await);
        assert_eq!(state.recovery_attempts(), 0);
    }

    /// Counting launcher: every launched handle shares a single `exited` flag,
    /// so stopping an old core marks it exited while the replacement stays live.
    struct CountingHandle {
        live: Arc<AtomicUsize>,
        exited: bool,
    }

    impl CoreHandle for CountingHandle {
        fn stop(&mut self) -> std::result::Result<(), String> {
            self.exited = true;
            self.live.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }
        fn try_wait(&mut self) -> std::result::Result<bool, String> {
            Ok(self.exited)
        }
    }

    struct CountingLauncher {
        live: Arc<AtomicUsize>,
        spawned: Arc<AtomicUsize>,
    }

    impl CoreLauncher for CountingLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            self.live.fetch_add(1, Ordering::SeqCst);
            self.spawned.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(CountingHandle {
                live: self.live.clone(),
                exited: false,
            }))
        }
    }

    #[tokio::test]
    async fn recovery_switch_single_live_child_no_orphan() {
        let live = Arc::new(AtomicUsize::new(0));
        let spawned = Arc::new(AtomicUsize::new(0));
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let conn = conn_with_profiles();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.reconnect_instant_on_failed_test = true;
            settings.system_proxy_enabled = false;
            settings.local_proxy_port = i64::from(port);
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(CountingLauncher {
                live: live.clone(),
                spawned: spawned.clone(),
            }),
        );
        // Live connection to p-1 whose fake core has already exited: child-exit
        // teardown runs first (rule 22), leaving zero live cores.
        let _ = prepare_connected(
            &state,
            "p-1",
            PreviousProxy::Direct,
            port,
            Arc::new(AtomicBool::new(false)),
            true,
        )
        .await;
        {
            let _permit = state.connection_permit().expect("child-exit permit");
            assert!(handle_exited_child(&state).await.expect("child exit"));
        }
        assert_eq!(live.load(Ordering::SeqCst), 0, "teardown leaves no live core");

        // Recovery reconnects within its own permit; connect_impl stops the
        // (absent) old child and spawns exactly one replacement.
        let generation = state.set_desired_connected(true);
        assert!(recovery_tick(&state, generation).await);
        assert_eq!(
            live.load(Ordering::SeqCst),
            1,
            "exactly one live core after recovery"
        );
        assert_eq!(
            spawned.load(Ordering::SeqCst),
            1,
            "recovery spawns one replacement core"
        );

        // Second recovery tick while Connected must not spawn another core.
        assert!(!recovery_tick(&state, state.recovery_generation()).await);
        assert_eq!(
            live.load(Ordering::SeqCst),
            1,
            "no second live core after repeated tick"
        );
        assert_eq!(
            spawned.load(Ordering::SeqCst),
            1,
            "stop_child before spawn prevents orphan cores"
        );
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        assert!(runtime.child.is_some());
    }

    #[tokio::test]
    async fn child_exit_desired_off_emits_faulted_without_reconnecting() {
        let (_dir, state, recorder, config_path, original, _listener) =
            child_exit_fixture(false, false).await;
        let _permit = state.permit().expect("permit");
        assert!(handle_exited_child(&state).await.expect("child exit"));
        drop(_permit);
        assert_eq!(connection_statuses(&recorder), vec!["faulted".to_string()]);
        assert!(
            !recovery_tick(&state, state.recovery_generation()).await,
            "desired-off must not recover"
        );
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Faulted);
        assert!(runtime.child.is_none() && runtime.previous.is_none());
        assert!(runtime.config_path.is_none());
        assert_eq!(runtime.proxy.current().expect("restored proxy"), original);
        assert!(!config_path.exists());
        drop(runtime);
        assert_eq!(connection_statuses(&recorder), vec!["faulted".to_string()]);
    }

    #[tokio::test]
    async fn child_exit_desired_on_flag_true_recovers_after_faulted() {
        let (_dir, state, recorder, config_path, original, _listener) =
            child_exit_fixture(true, true).await;
        let generation = state.recovery_generation();
        {
            let _permit = state.permit().expect("permit");
            assert!(handle_exited_child(&state).await.expect("child exit"));
        }
        assert_eq!(
            connection_statuses(&recorder),
            vec!["faulted".to_string()],
            "child-exit handler must never emit yellow itself"
        );
        // Recovery observes Faulted only after teardown restored proxy/config.
        assert!(!config_path.exists());
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.proxy.current().expect("restored proxy"), original);
        drop(runtime);
        assert!(
            recovery_tick(&state, generation).await,
            "recovery should reconnect after teardown"
        );
        let statuses = connection_statuses(&recorder);
        assert_eq!(statuses.first().map(String::as_str), Some("faulted"));
        assert!(
            statuses
                .iter()
                .any(|status| status == "reconnecting"),
            "recovery must emit reconnecting before its attempt: {statuses:?}"
        );
        assert_eq!(statuses.last().map(String::as_str), Some("connected"));
        assert!(state.desired_connected());
    }

    #[tokio::test]
    async fn child_exit_desired_on_flag_false_stays_faulted() {
        let (_dir, state, recorder, _config_path, _original, _listener) =
            child_exit_fixture(false, true).await;
        let generation = state.recovery_generation();
        {
            let _permit = state.permit().expect("permit");
            assert!(handle_exited_child(&state).await.expect("child exit"));
        }
        assert!(
            !recovery_tick(&state, generation).await,
            "flag off must not recover repeatedly"
        );
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Faulted);
        drop(runtime);
        assert_eq!(connection_statuses(&recorder), vec!["faulted".to_string()]);
        assert!(state.desired_connected(), "fault must not clear desired-on");
    }

    #[tokio::test]
    async fn child_exit_manual_disconnect_takes_precedence_over_recovery() {
        let (_dir, state, recorder, _config_path, _original, _listener) =
            child_exit_fixture(true, true).await;
        let stale_generation = state.recovery_generation();
        // Manual Disconnect clears desired-on before teardown can schedule
        // recovery; a tick holding the old generation must skip.
        state.set_desired_connected(false);
        assert!(
            !recovery_tick(&state, stale_generation).await,
            "stale generation after manual disconnect must skip"
        );
        assert!(!state.desired_connected());
        assert!(
            !connection_statuses(&recorder)
                .iter()
                .any(|status| status == "reconnecting")
        );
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
                    latency_ms: None,
                    failure_code: None,
                    message: None,
                })
                .collect(),
            ..Default::default()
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
            missing_server_target(&conn, Some("p-gone"), &unreachable_service)
                .expect("select target"),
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
        profile_repo::upsert_service_result(
            &conn,
            "p-1",
            "svc-active",
            false,
            Some(5),
            None,
            None,
            Utc::now(),
        )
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
            assert!(
                runtime.last_switch.is_none(),
                "cooldown must not be touched"
            );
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
        let old_config = prepare_connected(
            &state,
            "p-1",
            original.clone(),
            port,
            stopped.clone(),
            false,
        )
        .await;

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
        assert_eq!(
            runtime.proxy.current().expect("current proxy"),
            PreviousProxy::Manual {
                server: proxy_string(port),
                override_list: override_string(&[]),
            }
        );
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
        prepare_connected(
            &state,
            "p-1",
            original.clone(),
            port,
            stopped.clone(),
            false,
        )
        .await;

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
    async fn manual_pin_suppresses_reconnect_tick_better_switch() {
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
        state.pin_manual_profile(Some("p-1".to_string()));
        seed_fresh_candidates(&state, &[("p-1", 50), ("p-best", 10)]);

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
    }

    #[tokio::test]
    async fn manual_pin_suppresses_post_probe_reconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = settings_repo::get(&conn).expect("settings");
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_cooldown_seconds = 0;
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
        state.pin_manual_profile(Some("p-1".to_string()));
        let candidates = vec![
            ("p-1".to_string(), 50, true),
            ("p-best".to_string(), 10, true),
        ];

        apply_reconnect(&state, &settings, &candidates, Utc::now())
            .await
            .expect("pinned reconnect is a no-op");
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-1"));
    }

    #[tokio::test]
    async fn manual_pin_allows_failed_current_reconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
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
        state.pin_manual_profile(Some("p-1".to_string()));
        let candidates = vec![
            ("p-1".to_string(), 0, false),
            ("p-best".to_string(), 10, true),
        ];

        apply_reconnect(&state, &settings, &candidates, Utc::now())
            .await
            .expect("failed pinned server still fails over");
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
    }

    #[tokio::test]
    async fn manual_pin_allows_absent_current_recovery() {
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
        let (state, _, _) = state_connected_to_absent(conn, dir.path(), port, &original).await;
        state.pin_manual_profile(Some("p-gone".to_string()));
        seed_fresh_candidates(&state, &[("p-best", 10)]);

        assert!(reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
    }

    #[tokio::test]
    async fn disconnect_clears_manual_pin() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_reconnect_candidates();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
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
        state.pin_manual_profile(Some("p-1".to_string()));
        let _permit = state.connection_permit().expect("connection permit");
        crate::commands::connection::disconnect_impl(&state)
            .await
            .expect("disconnect");
        assert_eq!(state.manual_profile_id(), None);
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

    /// Builds a connected state (current id absent from the profile list) with
    /// a restores counter so the absent-recovery tick can be checked for a
    /// disconnect/restore. Returns `(state, restores, stopped)`.
    async fn state_connected_to_absent(
        conn: Connection,
        config_dir: &std::path::Path,
        port: u16,
        original: &PreviousProxy,
    ) -> (AppState, Arc<AtomicUsize>, Arc<AtomicBool>) {
        let proxy = Arc::new(InMemoryProxy::new(original.clone()));
        let restores = Arc::new(AtomicUsize::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            config_dir.to_path_buf(),
            Box::new(SharedProxy {
                inner: proxy,
                restores: restores.clone(),
            }),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(
            &state,
            "p-gone",
            original.clone(),
            port,
            stopped.clone(),
            false,
        )
        .await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = None;
        }
        (state, restores, stopped)
    }

    #[tokio::test]
    async fn reconnect_tick_switches_absent_current_to_passing_persisted_target() {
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
        let (state, restores, stopped) =
            state_connected_to_absent(conn, dir.path(), port, &original).await;

        // No probe cycle: fresh candidates are empty; the tick must use the
        // persisted results. No cooldown and no fresh cycle needed.
        assert!(reconnect_tick(&state).await);

        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-best"));
            assert!(
                runtime.last_switch.is_none(),
                "absent recovery must not touch cooldown"
            );
        }
        assert_eq!(restores.load(Ordering::SeqCst), 0, "must not restore proxy");
        assert!(stopped.load(Ordering::SeqCst), "old core must be stopped");
    }

    #[tokio::test]
    async fn reconnect_tick_absent_current_falls_back_to_positive_latency_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        // Enabled service with no reachable result: every candidate fails the
        // passing gate, so the fallback tier must drive the switch.
        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "svc-1".to_string(),
                name: "svc".to_string(),
                test_urls: "https://example.test/204".to_string(),
                is_enabled: true,
                is_default: false,
                ..Default::default()
            },
        )
        .expect("insert service");
        profile_repo::set_result(&conn, "p-1", Some(20), true, Utc::now())
            .expect("seed p-1 result");
        profile_repo::set_result(&conn, "p-best", Some(10), true, Utc::now())
            .expect("seed p-best result");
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
        let (state, restores, _stopped) =
            state_connected_to_absent(conn, dir.path(), port, &original).await;

        assert!(reconnect_tick(&state).await);
        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
            assert_eq!(
                runtime.connection.profile_id.as_deref(),
                Some("p-best"),
                "lowest-latency positive-latency profile wins the fallback tier"
            );
            assert!(runtime.last_switch.is_none());
        }
        assert_eq!(restores.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn reconnect_tick_absent_current_without_target_keeps_connection() {
        let dir = tempfile::tempdir().expect("tempdir");
        // No profiles at all and no probe results: nothing is eligible.
        let conn = conn_with_profiles();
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
        let (state, restores, _stopped) =
            state_connected_to_absent(conn, dir.path(), port, &original).await;

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-gone"));
        assert!(runtime.last_switch.is_none());
        drop(runtime);
        assert_eq!(restores.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn reconnect_tick_absent_current_skips_when_connection_busy() {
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
        let (state, _restores, _stopped) =
            state_connected_to_absent(conn, dir.path(), port, &original).await;
        let _permit = state.connection_permit().expect("hold connection permit");

        assert!(!reconnect_tick(&state).await);
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-gone"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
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
                runtime
                    .last_switch
                    .is_some_and(|value| value > decision_now),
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
