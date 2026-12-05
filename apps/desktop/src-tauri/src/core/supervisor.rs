//! Xray process supervision: binary discovery, command construction, port
//! readiness and child-process lifetime. No config generation or network
//! probing here — callers pass an immutable [`ConfigSnapshot`].

use std::env;
use std::ffi::{OsStr, OsString};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::core::job::JobHandle;
use crate::core::snapshot::ConfigSnapshot;

pub const BINARY_PATH_ENV: &str = "XRAY_BINARY_PATH";
/// Handoff key for the Android `VpnService` TUN fd. Value is a decimal fd.
pub const XRAY_TUN_FD_ENV: &str = "XRAY_TUN_FD";

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("failed to spawn xray: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("timed out after {timeout:?} waiting for proxy port {port}")]
    PortTimeout { port: u16, timeout: Duration },
}

pub type Result<T> = std::result::Result<T, SupervisorError>;

/// Resolve the xray binary: `XRAY_BINARY_PATH`, then explicit override, then a
/// sidecar next to the running executable (dev and installed builds), then the
/// build-time bundled `binaries/xray.exe` (Windows x64) / `binaries/xray`.
/// Android additionally prefers the ABI-named sidecar staged under
/// `resource_dir/binaries`.
pub fn binary_path(override_path: Option<&str>) -> PathBuf {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let env_path = env::var_os(BINARY_PATH_ENV);
    binary_path_with_resource_dir(
        exe_dir.as_deref(),
        override_path,
        env_path.as_deref(),
        None,
    )
}

/// Sidecar file name for the current target. Android uses the exact names
/// staged by the build (`xray-aarch64-linux-android` /
/// `xray-x86_64-linux-android`); other targets keep the existing names.
pub fn binary_name_for(resource_dir: Option<&Path>) -> String {
    #[cfg(target_os = "android")]
    {
        let _ = resource_dir;
        android_binary_name(env::consts::ARCH)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = resource_dir;
        default_binary_name()
    }
}

/// Default (non-Android) sidecar name. Shared with the pure resolver so the
/// desktop order stays byte-for-byte unchanged.
fn default_binary_name() -> String {
    if cfg!(windows) {
        "xray.exe".to_string()
    } else {
        "xray".to_string()
    }
}

/// Pure ABI → sidecar name mapping, tested independently of the host target.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn android_binary_name(arch: &str) -> String {
    match arch {
        "aarch64" => "xray-aarch64-linux-android".to_string(),
        "x86_64" => "xray-x86_64-linux-android".to_string(),
        // Unknown ABIs keep the generic staged name rather than guessing.
        _ => "xray".to_string(),
    }
}

/// Candidate path for an Android sidecar under a Tauri resource directory.
/// Kept for the resolution contract test; production uses the injected real
/// binaries dir directly, so both desktop and Android targets allow dead code.
#[allow(dead_code)]
pub(crate) fn android_binary_candidate(resource_dir: &Path, arch: &str) -> Option<PathBuf> {
    Some(
        resource_dir
            .join("binaries")
            .join(android_binary_name(arch)),
    )
}

/// Resolution used by [`binary_path`] and the Android launch path. Windows
/// order stays: env → override → exe-dir sidecar → bundled path. On Android a
/// staged resource-dir sidecar is preferred before those fallbacks.
pub fn binary_path_with_resource_dir(
    exe_dir: Option<&Path>,
    override_path: Option<&str>,
    env_path: Option<&OsStr>,
    resource_dir: Option<&Path>,
) -> PathBuf {
    #[cfg(target_os = "android")]
    let arch = Some(env::consts::ARCH);
    #[cfg(not(target_os = "android"))]
    let arch = None;
    resolve_binary_in(exe_dir, override_path, env_path, resource_dir, arch)
}

/// Pure resolver. `binaries_dir` is the app-writable directory holding the
/// staged xray binaries (on Android: the real app files/cache binaries dir
/// populated from APK assets by the Kotlin plugin). `android_arch = Some(_)`
/// makes the Android ABI-named candidate win, independently of the host OS so
/// the resolution contract is unit-testable on a desktop machine. Desktop
/// order is unchanged: env → override → exe-dir sidecar → bundled path.
pub(crate) fn resolve_binary_in(
    exe_dir: Option<&Path>,
    override_path: Option<&str>,
    env_path: Option<&OsStr>,
    binaries_dir: Option<&Path>,
    android_arch: Option<&str>,
) -> PathBuf {
    if let (Some(arch), Some(dir)) = (android_arch, binaries_dir) {
        // Preferred: xray packaged as a jniLib (`libxray.so`) and extracted to
        // the executable nativeLibraryDir (Android 10+ W^X forbids exec from
        // app storage). Fall back to the legacy staged ABI-named sidecar.
        let jni_candidate = dir.join("libxray.so");
        if jni_candidate.exists() {
            return jni_candidate;
        }
        let candidate = dir.join(android_binary_name(arch));
        if candidate.exists() {
            return candidate;
        }
    }
    let name = android_arch
        .map(android_binary_name)
        .unwrap_or_else(default_binary_name);
    if let Some(value) = env_path.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Some(value) = override_path.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Some(dir) = exe_dir {
        let sidecar = dir.join(&name);
        if sidecar.exists() {
            return sidecar;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(name)
}

/// Windows process-creation flags that keep a console child's window hidden.
pub(crate) fn hidden_console_creation_flags() -> u32 {
    #[cfg(windows)]
    {
        0x0800_0000 // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Suppress the console window Windows allocates for a console child of a
/// GUI process. No-op off Windows.
pub(crate) fn apply_hidden_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(hidden_console_creation_flags());
    }
    command
}

/// TUN fd handoff as `(key, decimal value)`. The fd number itself is not a
/// secret; no config or subscription data is ever put in the environment.
pub(crate) fn tun_fd_env_value(fd: i32) -> (&'static str, String) {
    (XRAY_TUN_FD_ENV, fd.to_string())
}

/// Environment overrides for a launched core. Kept separate from `Command`
/// so the fd handoff can be tested without spawning or introspecting a child.
#[derive(Debug, Default)]
pub(crate) struct CommandEnv {
    overrides: Vec<(OsString, Option<OsString>)>,
}

impl CommandEnv {
    pub(crate) fn with_tun_fd(fd: i32) -> Self {
        let (key, value) = tun_fd_env_value(fd);
        Self {
            overrides: vec![(OsString::from(key), Some(OsString::from(value)))],
        }
    }

    pub(crate) fn apply(&self, command: &mut Command) {
        for (key, value) in &self.overrides {
            match value {
                Some(value) => {
                    command.env(key, value);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
    }
}

/// Build a xray invocation for one snapshot with optional TUN fd handoff.
/// stdout/stderr go to null so raw config (which holds credentials) never
/// reaches a log sink. Only Android callers pass `tun_fd`, so desktop commands
/// never carry `XRAY_TUN_FD`.
pub fn build_command_with(snapshot: &ConfigSnapshot, tun_fd: Option<i32>) -> Result<Command> {
    build_command_with_dir(snapshot, tun_fd, None)
}

/// Same as [`build_command_with`] but resolves xray from `binaries_dir` when
/// supplied. Android callers pass the app files/cache binaries dir populated
/// from APK assets; desktop callers pass `None` and keep the existing order.
pub fn build_command_with_dir(
    snapshot: &ConfigSnapshot,
    tun_fd: Option<i32>,
    binaries_dir: Option<&Path>,
) -> Result<Command> {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let env_path = env::var_os(BINARY_PATH_ENV);
    let program = binary_path_with_resource_dir(
        exe_dir.as_deref(),
        None,
        env_path.as_deref(),
        binaries_dir,
    );
    let mut command = Command::new(program);

    command.arg("run").arg("-c").arg(&snapshot.config_path);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(target_os = "android")]
    {
        let log_path = snapshot
            .config_path
            .parent()
            .map(|p| p.join("xray-stderr.log"))
            .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/xray-stderr.log"));
        crate::logging::debug_error("xray_stderr_path", &log_path.display());
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            Ok(log) => match log.try_clone() {
                Ok(dup) => {
                    command.stdout(Stdio::from(log));
                    command.stderr(Stdio::from(dup));
                }
                Err(e) => crate::logging::debug_error("xray_stderr_dup", &e),
            },
            Err(e) => crate::logging::debug_error("xray_stderr_open", &e),
        }
    }
    if let Some(fd) = tun_fd {
        CommandEnv::with_tun_fd(fd).apply(&mut command);
        // Android detaches the TUN fd in the VpnService and Rust inherits it.
        // Rust fds are CLOEXEC by default, so the child would lose the fd at
        // exec: clear the flag in the post-fork pre_exec hook. Only fcntl is
        // called here (async-signal-safe); no allocation or logging.
        #[cfg(target_os = "android")]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
        }
    }
    apply_hidden_console(&mut command);
    apply_parent_death_signal(&mut command);
    Ok(command)
}

/// Desktop entry point. Signature and behaviour are unchanged.
pub fn build_command(snapshot: &ConfigSnapshot) -> Result<Command> {
    build_command_with(snapshot, None)
}

/// Close the parent's copy of the TUN fd. The child receives its own copy via
/// `XRAY_TUN_FD` at exec; this must be called exactly once per supplied fd.
#[cfg(target_os = "android")]
pub(crate) fn close_tun_fd(fd: i32) {
    unsafe {
        libc::close(fd);
    }
}

/// Windows/desktop stub. Desktop callers never supply a TUN fd.
#[cfg(not(target_os = "android"))]
pub(crate) fn close_tun_fd(_fd: i32) {}

/// Ordered cleanup for a failed job assignment: reap the child (kill + wait),
/// then release the fd. Injected as closures so the order is testable without
/// a real spawn.
pub(crate) fn cleanup_failed_job_assignment(stop_child: impl FnOnce(), close_fd: impl FnOnce()) {
    stop_child();
    close_fd();
}

/// On Linux, ask the kernel to SIGKILL the child when this process dies.
///
/// This replaces the Windows Job Object `KILL_ON_JOB_CLOSE` guarantee: without
/// it a crashed or force-killed client leaves xray holding the loopback port
/// and, for a probe core, its temporary config. No-op off Linux.
pub(crate) fn apply_parent_death_signal(command: &mut Command) -> &mut Command {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs between fork and exec and only calls
        // `prctl`, which is async-signal-safe.
        unsafe {
            command.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    command
}
/// Poll a loopback TCP listener until it accepts or the deadline passes.
pub fn wait_for_port(port: u16, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let poll = Duration::from_millis(50);

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let attempt = poll.min(remaining);
        if TcpStream::connect_timeout(&address, attempt).is_ok() {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(SupervisorError::PortTimeout { port, timeout });
        }
        thread::sleep(poll.min(remaining));
    }
}

/// Owns a spawned xray child and reaps it on `stop`. `Drop` is a backstop for
/// panics/early returns that skip `stop`: no child is left behind on shutdown.
pub struct ChildGuard {
    child: Child,
}

impl ChildGuard {
    /// Spawn xray for `snapshot` and immediately assign it to `job` when one
    /// is supplied. A failed assignment kills and waits for the child before
    /// surfacing the error — an unmanaged core is never left running.
    pub fn spawn(snapshot: &ConfigSnapshot, job: Option<&JobHandle>) -> Result<Self> {
        spawn_with(snapshot, job, None)
    }

    /// Adopt an already spawned child (e.g. a temporary core for probing).
    pub fn new(child: Child) -> Self {
        Self { child }
    }

    /// PID of the owned child, for the probe PID sidecar.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Non-blocking exit check for the watcher task. `Ok(None)` means the
    /// child is still running; `Ok(Some(_))` means it exited.
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    /// Kill then wait. Both results are collected so a child that already
    /// exited is still reaped instead of being left as a zombie.
    pub fn stop(&mut self) -> Result<()> {
        let killed = self.child.kill();
        let waited = self.child.wait();
        waited?;
        killed?;
        Ok(())
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        // Never propagate from a destructor; `stop()` remains the explicit,
        // error-reporting path. This covers panics and forgotten `stop()`.
        if let Err(error) = self.child.kill() {
            crate::logging::warn_code("core_kill", crate::logging::io_code(&error));
        }
        if let Err(error) = self.child.wait() {
            crate::logging::warn_code("core_wait", crate::logging::io_code(&error));
        }
    }
}

/// Spawn a core for `snapshot`, optionally handing a TUN fd to the child.
/// `tun_fd` is consumed exactly once: on a spawn failure, on job-assignment
/// failure (after kill + wait), and on success once the child owns its copy.
/// Job assignment failure never leaves an unmanaged child running.
pub fn spawn_with(
    snapshot: &ConfigSnapshot,
    job: Option<&JobHandle>,
    tun_fd: Option<i32>,
) -> Result<ChildGuard> {
    spawn_with_dir(snapshot, job, tun_fd, None)
}

/// [`spawn_with`] with an explicit app binaries dir for Android resolution.
pub fn spawn_with_dir(
    snapshot: &ConfigSnapshot,
    job: Option<&JobHandle>,
    tun_fd: Option<i32>,
    binaries_dir: Option<&Path>,
) -> Result<ChildGuard> {
    let mut command = match build_command_with_dir(snapshot, tun_fd, binaries_dir) {
        Ok(command) => command,
        Err(error) => {
            if let Some(fd) = tun_fd {
                close_tun_fd(fd);
            }
            return Err(error);
        }
    };
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            if let Some(fd) = tun_fd {
                close_tun_fd(fd);
            }
            return Err(SupervisorError::Spawn(error));
        }
    };
    if let Some(job) = job {
        if let Err(error) = job.assign(&child) {
            cleanup_failed_job_assignment(
                || {
                    let _ = child.kill();
                    let _ = child.wait();
                },
                || {
                    if let Some(fd) = tun_fd {
                        close_tun_fd(fd);
                    }
                },
            );
            return Err(SupervisorError::Spawn(error));
        }
    }
    if let Some(fd) = tun_fd {
        close_tun_fd(fd);
    }
    Ok(ChildGuard { child })
}

/// Pure resolution helper used by [`binary_path`] and tested without touching
/// the real executable directory.
pub fn binary_path_from(
    exe_dir: Option<&std::path::Path>,
    override_path: Option<&str>,
    env_path: Option<&std::ffi::OsStr>,
) -> PathBuf {
    binary_path_with_resource_dir(exe_dir, override_path, env_path, None)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::{OsStr, OsString};
    use std::net::{SocketAddr, TcpListener};
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant, SystemTime};
    use std::{env, process::Command};

    use crate::core::job::{
        open_process_failure_means_dead, reap_orphans_with, reap_orphans_with_liveness, JobHandle,
    };
    use crate::core::snapshot::snapshot_for;
    use crate::storage::models::Profile;

    use super::*;

    // Env vars are process-global: serialize the tests that mutate them.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvRestore {
        key: &'static str,
        previous: Option<OsString>,
        _lock: MutexGuard<'static, ()>,
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => env::set_var(self.key, value),
                None => env::remove_var(self.key),
            }
        }
    }

    fn lock_env(key: &'static str) -> EnvRestore {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        EnvRestore {
            key,
            previous: env::var_os(key),
            _lock: lock,
        }
    }

    fn exe_name() -> &'static str {
        if cfg!(windows) {
            "xray.exe"
        } else {
            "xray"
        }
    }

    fn test_snapshot() -> ConfigSnapshot {
        snapshot_for(
            &Profile {
                server_id: "srv".to_string(),
                ..Default::default()
            },
            10808,
            Path::new("C:/tmp/xray-supervisor-test"),
        )
    }

    #[test]
    fn command_matches_snapshot() {
        let _env = lock_env(BINARY_PATH_ENV);
        env::set_var(
            BINARY_PATH_ENV,
            if cfg!(windows) {
                "C:/tools/xray.exe"
            } else {
                "/tmp/xray"
            },
        );

        let snapshot = test_snapshot();
        let command: Command = build_command(&snapshot).expect("command");
        let program = PathBuf::from(command.get_program());
        assert!(
            program.to_string_lossy().ends_with(exe_name()),
            "unexpected program: {}",
            program.display()
        );

        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(args.len(), 3, "unexpected arg count: {}", args.len());
        assert_eq!(args[0], OsStr::new("run"));
        assert_eq!(args[1], OsStr::new("-c"));
        assert_eq!(Path::new(args[2]), snapshot.config_path.as_path());
    }

    #[test]
    fn child_process_creation_flags_hide_console_on_windows() {
        #[cfg(windows)]
        assert_eq!(
            hidden_console_creation_flags(),
            0x0800_0000,
            "CREATE_NO_WINDOW must be set"
        );
        #[cfg(not(windows))]
        assert_eq!(hidden_console_creation_flags(), 0, "no-op off Windows");
    }

    /// The parent-death hook is a `pre_exec` closure, so the only observable
    /// proof is that a child spawned through it starts and runs normally.
    #[cfg(target_os = "linux")]
    #[test]
    fn spawned_child_with_parent_death_signal_runs() {
        let mut command = Command::new("sleep");
        command.arg("30");
        command.stdout(Stdio::null()).stderr(Stdio::null());
        apply_parent_death_signal(&mut command);
        let mut child = command.spawn().expect("spawn with pre_exec hook");
        let status_path = format!("/proc/{}/status", child.id());
        let status = std::fs::read_to_string(&status_path).expect("proc status");
        assert!(status.contains("State:"), "unexpected status: {status}");
        let _ = child.kill();
        let _ = child.wait();
    }

    /// A process named like a core that does not carry the sidecar's config
    /// path on its command line must never be killed.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_reaper_verifies_command_line_before_killing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = dir.path().join("config-1234.json");
        std::fs::write(&config, "{}").expect("config");

        // Unrelated process: verify must reject it, so the kill closure runs never.
        let mut unrelated = Command::new("sleep");
        unrelated.arg("30");
        let mut child = unrelated.spawn().expect("spawn sleep");
        let killed = std::cell::Cell::new(false);
        let reaped = crate::core::job::reap_orphans_with(
            dir.path(),
            |_pid, _path| false,
            |_pid| killed.set(true),
        )
        .expect("reap");
        let _ = child.kill();
        let _ = child.wait();
        assert!(!killed.get(), "unverified process must not be killed");
        assert_eq!(reaped, 0);

        // A command line that mentions a different config must also be rejected.
        assert!(!crate::core::job::linux_command_line_matches(
            "xray run -c /tmp/other.json",
            "config-1234.json"
        ));
        // Test fixtures are NUL-separated, exactly like `/proc/<pid>/cmdline`.
        assert!(crate::core::job::linux_command_line_matches(
            "xray\0run\0-c\0/tmp/mglaroute-probe-1/config-1234.json\0",
            "config-1234.json"
        ));
        assert!(!crate::core::job::linux_command_line_matches(
            "xray\0run\0-c\0/tmp/other.json\0",
            "config-1234.json"
        ));
    }

    #[test]
    fn wait_for_port_success() {
        let listener =
            TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).expect("ephemeral listener");
        let port = listener.local_addr().expect("local addr").port();

        wait_for_port(port, Duration::from_secs(1)).expect("listener should be ready");
    }

    #[test]
    fn wait_for_port_timeout() {
        let probe =
            TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).expect("ephemeral listener");
        let port = probe.local_addr().expect("local addr").port();
        drop(probe);

        let started = Instant::now();
        assert!(wait_for_port(port, Duration::from_secs(1)).is_err());
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(1500),
            "timeout took {elapsed:?}"
        );
    }

    #[test]
    fn binary_path_prefers_sidecar_next_to_executable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sidecar = dir.path().join(exe_name());
        std::fs::write(&sidecar, b"xray").expect("write sidecar");
        let _env = lock_env(BINARY_PATH_ENV);
        env::remove_var(BINARY_PATH_ENV);

        assert_eq!(binary_path_from(Some(dir.path()), None, None), sidecar);
    }

    #[test]
    fn reaping_only_kills_verified_xray() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("mglaroute-probe-42-1.pid");
        std::fs::write(&pid_path, "4242").unwrap();
        let killed = std::cell::Cell::new(0);
        let count = reap_orphans_with(
            dir.path(),
            |_pid, _config| false,
            |_pid| killed.set(killed.get() + 1),
        )
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(killed.get(), 0);
        assert!(pid_path.exists(), "suspect sidecar stays for inspection");
    }

    #[test]
    fn reaping_kills_and_cleans_verified_xray() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("mglaroute-probe-42-1.pid");
        let config_path = dir.path().join("mglaroute-probe-42-1.json");
        std::fs::write(&pid_path, "4242").unwrap();
        std::fs::write(&config_path, "{}").unwrap();
        let seen = std::cell::Cell::new(0);
        let killed = std::cell::Cell::new(0);
        let count = reap_orphans_with(
            dir.path(),
            |pid, config| {
                seen.set(pid);
                config == config_path.as_path()
            },
            |pid| {
                assert_eq!(pid, 4242);
                killed.set(killed.get() + 1);
            },
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(seen.get(), 4242);
        assert_eq!(killed.get(), 1);
        assert!(!pid_path.exists(), "verified pid sidecar must be removed");
        assert!(!config_path.exists(), "verified config must be removed");
    }

    #[test]
    fn reaping_dead_pid_cleans_sidecars_without_kill() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("mglaroute-probe-42-1.pid");
        let config_path = dir.path().join("mglaroute-probe-42-1.json");
        std::fs::write(&pid_path, "4242").unwrap();
        std::fs::write(&config_path, "{}").unwrap();
        let killed = Cell::new(0);
        let count = reap_orphans_with_liveness(
            dir.path(),
            |_pid| false,
            |_pid, _config| panic!("dead PID must not be verified"),
            |_pid| killed.set(killed.get() + 1),
            None,
        )
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(killed.get(), 0);
        assert!(!pid_path.exists());
        assert!(!config_path.exists());
    }

    #[test]
    fn open_process_failure_classifies_dead_pid_without_loosening_access_denied() {
        // ERROR_INVALID_PARAMETER means the PID no longer exists. Other
        // failures (e.g. ERROR_ACCESS_DENIED) must stay conservative.
        assert!(open_process_failure_means_dead(87));
        assert!(!open_process_failure_means_dead(5));
    }

    #[test]
    fn reaping_deduplicates_pid_and_cleans_all_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("mglaroute-probe-42-1.pid");
        let second = dir.path().join("mglaroute-probe-42-2.pid");
        std::fs::write(&first, "4242").unwrap();
        std::fs::write(&second, "4242").unwrap();
        let verified = Cell::new(0);
        let killed = Cell::new(0);
        let count = reap_orphans_with_liveness(
            dir.path(),
            |_pid| true,
            |_pid, _config| {
                verified.set(verified.get() + 1);
                true
            },
            |_pid| killed.set(killed.get() + 1),
            None,
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(verified.get(), 1);
        assert_eq!(killed.get(), 1);
        assert!(!first.exists());
        assert!(!second.exists());
    }

    #[test]
    fn reaping_ignores_sidecars_newer_than_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("mglaroute-probe-42-1.pid");
        std::fs::write(&pid_path, "4242").unwrap();
        let cutoff = SystemTime::now() - Duration::from_secs(3600);
        let verified = Cell::new(0);
        let count = reap_orphans_with_liveness(
            dir.path(),
            |_pid| true,
            |_pid, _config| {
                verified.set(verified.get() + 1);
                true
            },
            |_pid| panic!("fresh sidecar must not be killed"),
            Some(cutoff),
        )
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(verified.get(), 0);
        assert!(pid_path.exists());
    }

    #[test]
    fn reaping_empty_dir_calls_no_verifier() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Cell::new(0);
        let count = reap_orphans_with_liveness(
            dir.path(),
            |_pid| {
                calls.set(calls.get() + 1);
                true
            },
            |_pid, _config| {
                calls.set(calls.get() + 1);
                true
            },
            |_pid| panic!("no processes to kill"),
            None,
        )
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(calls.get(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn job_object_kills_child_tree_on_handle_close() {
        let job = JobHandle::create().expect("create job");
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "timeout /T 30"])
            .spawn()
            .expect("spawn cmd");
        job.assign(&child).expect("assign child to job");
        assert!(
            child.try_wait().expect("poll").is_none(),
            "child must still be alive before job close"
        );
        drop(job);

        let deadline = Instant::now() + Duration::from_secs(2);
        while child.try_wait().expect("poll").is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            child.try_wait().expect("poll").is_some(),
            "closing the job handle must kill the child tree"
        );
    }

    #[test]
    fn binary_path_override() {
        let _env = lock_env(BINARY_PATH_ENV);

        env::set_var(BINARY_PATH_ENV, "/tmp/custom");
        assert_eq!(binary_path(Some("ignored")), PathBuf::from("/tmp/custom"));

        env::remove_var(BINARY_PATH_ENV);
        assert_eq!(
            binary_path(Some("override.exe")),
            PathBuf::from("override.exe")
        );

        let bundled = binary_path(None);
        assert!(
            bundled.ends_with(exe_name()),
            "unexpected bundled path: {}",
            bundled.display()
        );
        assert!(
            bundled
                .parent()
                .is_some_and(|parent| parent.ends_with("binaries")),
            "bundled binary should live under binaries/: {}",
            bundled.display()
        );
    }

    fn command_env_map(snapshot: &ConfigSnapshot, fd: Option<i32>) -> Vec<(String, Option<String>)> {
        let command = build_command_with(snapshot, fd).expect("command with fd");
        command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect()
    }

    #[test]
    fn tun_fd_env_value_is_xray_tun_fd() {
        let (key, value) = tun_fd_env_value(17);
        assert_eq!(key, "XRAY_TUN_FD");
        assert_eq!(value, "17");
    }

    #[test]
    fn build_command_without_fd_has_no_tun_env() {
        let snapshot = test_snapshot();
        let map = command_env_map(&snapshot, None);
        assert!(
            !map.iter().any(|(key, _)| key == "XRAY_TUN_FD"),
            "unexpected TUN fd env: {map:?}"
        );
    }

    #[test]
    fn build_command_with_fd_sets_tun_env() {
        let snapshot = test_snapshot();
        let map = command_env_map(&snapshot, Some(17));
        assert_eq!(
            map.iter()
                .find(|(key, _)| key == "XRAY_TUN_FD")
                .map(|(_, value)| value.as_deref()),
            Some(Some("17")),
            "unexpected TUN fd env: {map:?}"
        );
    }

    #[test]
    fn spawn_with_failed_job_assignment_closes_fd() {
        let log = std::cell::RefCell::new(Vec::new());
        cleanup_failed_job_assignment(
            || {
                log.borrow_mut().push("kill");
                log.borrow_mut().push("wait");
            },
            || log.borrow_mut().push("close"),
        );
        assert_eq!(log.into_inner(), ["kill", "wait", "close"]);
    }

    #[test]
    fn android_binary_name_for_aarch64() {
        assert_eq!(android_binary_name("aarch64"), "xray-aarch64-linux-android");
        assert_eq!(android_binary_name("x86_64"), "xray-x86_64-linux-android");
    }

    #[test]
    fn android_binary_candidate_under_resource_dir() {
        let resource = Path::new("/data/app/mglaroute");
        assert_eq!(
            android_binary_candidate(resource, "aarch64"),
            Some(resource.join("binaries").join("xray-aarch64-linux-android"))
        );
    }

    /// Final-review Critical 1: an installed APK must resolve xray from the
    /// injected app binaries dir, never from `current_exe().parent()` (which on
    /// Android is not an app-writable directory holding the staged sidecar).
    #[test]
    fn android_binary_resolves_from_injected_app_binaries_dir_not_exe_dir() {
        let app_binaries = tempfile::tempdir().expect("app binaries tempdir");
        let staged = app_binaries
            .path()
            .join("xray-aarch64-linux-android");
        std::fs::write(&staged, b"staged xray").expect("write staged sidecar");

        let exe_dir = tempfile::tempdir().expect("exe dir tempdir");
        std::fs::write(exe_dir.path().join("xray"), b"wrong xray").expect("write decoy");

        let resolved = resolve_binary_in(
            Some(exe_dir.path()),
            None,
            None,
            Some(app_binaries.path()),
            Some("aarch64"),
        );
        assert_eq!(resolved, staged, "must use injected app binaries dir");
        assert!(
            !resolved.starts_with(exe_dir.path()),
            "must not fall back to current_exe().parent(): {}",
            resolved.display()
        );
    }
}
