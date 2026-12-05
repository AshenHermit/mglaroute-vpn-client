//! Process-tree containment and startup recovery for xray cores.
//!
//! A Windows Job Object with `KILL_ON_JOB_CLOSE` owns every spawned core so a
//! crashed or abandoned client cannot leave children behind. Stale probe cores
//! from a prior process are reaped at startup only after image and command-line
//! verification: a recycled PID must never be killed. Non-Windows builds get
//! no-op handles and a verifier that trusts nothing.

use std::collections::HashMap;
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::SystemTime;

#[cfg(not(target_os = "android"))]
use crate::core::supervisor::apply_hidden_console;

/// Owns a Windows Job Object. Dropping the last handle terminates every
/// process assigned to it, including grandchildren spawned by the core.
pub struct JobHandle {
    handle: isize,
    // Raw handles are not thread-safe; access is serialized by explicit impls.
    _raw_handle: PhantomData<*const ()>,
}

// The handle is owned by this struct and only ever passed to Win32 APIs.
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl JobHandle {
    /// Create a kill-on-close job. Non-Windows builds return a no-op handle.
    pub fn create() -> io::Result<Self> {
        #[cfg(windows)]
        {
            use std::ffi::c_void;
            use std::mem::{size_of, zeroed};

            use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
            use windows_sys::Win32::System::JobObjects::{
                CreateJobObjectW, SetInformationJobObject, JobObjectExtendedLimitInformation,
                JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };

            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
            info.BasicLimitInformation = JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..unsafe { zeroed() }
            };
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == FALSE {
                let error = io::Error::last_os_error();
                unsafe { CloseHandle(handle) };
                return Err(error);
            }

            Ok(Self {
                handle: handle as isize,
                _raw_handle: PhantomData,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self::noop())
        }
    }

    /// Handle that owns nothing. Tests and non-Windows builds use this.
    pub fn noop() -> Self {
        Self {
            handle: 0,
            _raw_handle: PhantomData,
        }
    }

    /// Move an already spawned child into this job. Called immediately after
    /// spawn so no child or grandchild can escape containment.
    #[cfg(windows)]
    pub fn assign(&self, child: &Child) -> io::Result<()> {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;

        use windows_sys::Win32::Foundation::FALSE;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

        let ok = unsafe {
            AssignProcessToJobObject(self.handle as *mut c_void, child.as_raw_handle())
        };
        if ok == FALSE {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    #[cfg(not(windows))]
    pub fn assign(&self, _child: &Child) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if self.handle != 0 {
                use windows_sys::Win32::Foundation::CloseHandle;
                unsafe { CloseHandle(self.handle as *mut std::ffi::c_void) };
            }
        }
    }
}

/// Remove stale probe sidecars, killing only cores that are still alive and
/// match the recorded PID *and* the config filename in their command line.
/// One liveness check and one verification per unique PID keeps this bounded.
/// `cutoff` ignores sidecars modified at/after process launch. `alive`, `verify`
/// and `kill` are injected so the recycled-PID case is testable without
/// spawning real processes. Returns the number of verified kills.
pub fn reap_orphans_with_liveness(
    temp_dir: &Path,
    mut alive: impl FnMut(u32) -> bool,
    mut verify: impl FnMut(u32, &Path) -> bool,
    mut kill: impl FnMut(u32),
    cutoff: Option<SystemTime>,
) -> io::Result<usize> {
    let entries = match std::fs::read_dir(temp_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };

    let mut by_pid: HashMap<u32, Vec<(PathBuf, PathBuf)>> = HashMap::new();
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("mglaroute-probe-") || !name.ends_with(".pid") {
            continue;
        }
        if let Some(cutoff) = cutoff {
            match path.metadata().and_then(|metadata| metadata.modified()) {
                Ok(modified) if modified < cutoff => {}
                _ => continue,
            }
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(pid) = raw.trim().parse::<u32>() else {
            continue;
        };
        by_pid
            .entry(pid)
            .or_default()
            .push((path.clone(), path.with_extension("json")));
    }

    let mut reaped = 0;
    for (pid, sidecars) in by_pid {
        let Some((_, config_path)) = sidecars.first() else {
            continue;
        };
        let is_alive = alive(pid);
        // A failed verification leaves all sidecars in place for inspection.
        let should_kill = is_alive && verify(pid, config_path);
        if should_kill {
            kill(pid);
            reaped += 1;
        }
        if !is_alive || should_kill {
            for (pid_path, config_path) in &sidecars {
                if let Err(error) = std::fs::remove_file(pid_path) {
                    crate::logging::warn_code("sidecar_remove", crate::logging::io_code(&error));
                }
                if let Err(error) = std::fs::remove_file(config_path) {
                    crate::logging::warn_code("sidecar_remove", crate::logging::io_code(&error));
                }
            }
        }
    }
    Ok(reaped)
}

/// Backwards-compatible wrapper used by the existing tests.
pub fn reap_orphans_with(
    temp_dir: &Path,
    verify: impl FnMut(u32, &Path) -> bool,
    kill: impl FnMut(u32),
) -> io::Result<usize> {
    reap_orphans_with_liveness(temp_dir, |_| true, verify, kill, None)
}

/// Production reaper: image name AND command line must match before the tree
/// is forcibly killed. Neither the command line nor any config content is
/// logged.
pub fn reap_orphans(temp_dir: &Path, cutoff: Option<SystemTime>) -> io::Result<usize> {
    reap_orphans_with_liveness(
        temp_dir,
        is_probe_process_alive,
        verify_probe_process,
        kill_probe_process,
        cutoff,
    )
}

/// Platform kill for a verified orphan: a full process tree on Windows, the
/// single verified PID on Linux.
fn kill_probe_process(pid: u32) {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/T", "/F"]);
        if let Err(error) = apply_hidden_console(&mut command).status() {
            crate::logging::warn_code("hidden_console_apply", crate::logging::io_code(&error));
        }
    }
    #[cfg(target_os = "linux")]
    {
        kill_process(pid);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = pid;
    }
}

/// `OpenProcess` returns `ERROR_INVALID_PARAMETER` for a PID that no longer
/// exists. Other failures (notably access denied) must stay conservative so a
/// live core with a recycled PID is never treated as dead.
pub fn open_process_failure_means_dead(error_code: u32) -> bool {
    const ERROR_INVALID_PARAMETER: u32 = 87;
    error_code == ERROR_INVALID_PARAMETER
}

#[cfg(windows)]
fn is_probe_process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, FALSE, STILL_ACTIVE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        // A gone PID is safe to clean without verification; an inaccessible
        // live PID stays for the verification path.
        let error_code = unsafe { GetLastError() };
        return !open_process_failure_means_dead(error_code);
    }
    let exited = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
    let mut exit_code = 0u32;
    let inactive = unsafe { GetExitCodeProcess(handle, &mut exit_code) } != FALSE
        && exit_code != STILL_ACTIVE as u32;
    unsafe { CloseHandle(handle) };
    !exited && !inactive
}

#[cfg(not(any(windows, target_os = "linux")))]
fn is_probe_process_alive(_pid: u32) -> bool {
    // Unsupported targets leave sidecars alone entirely.
    true
}

/// A process exists and is not a zombie. A zombie still has a `/proc` entry,
/// but its parent already reaped the exit status, so its PID is reusable.
#[cfg(target_os = "linux")]
fn is_probe_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    // `pid (comm) state ...` — comm may contain spaces and parens, so take the
    // state from after the last ')'.
    let state = stat
        .rfind(')')
        .and_then(|end| stat[end + 1..].split_whitespace().next());
    !matches!(state, Some("Z") | Some("X"))
}

/// `cmdline` is NUL-separated. Require an `xray` program and the sidecar's
/// config file name immediately after a `-c` flag, so a recycled PID belonging
/// to an unrelated process is never signalled.
#[cfg(target_os = "linux")]
pub(crate) fn linux_command_line_matches(cmdline: &str, config_name: &str) -> bool {
    let args: Vec<&str> = cmdline.split('\0').filter(|arg| !arg.is_empty()).collect();
    let Some(program) = args.first() else {
        return false;
    };
    let is_xray = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "xray");
    if !is_xray {
        return false;
    }
    args.windows(2)
        .any(|pair| pair[0] == "-c" && Path::new(pair[1]).file_name() == Some(std::ffi::OsStr::new(config_name)))
}

#[cfg(target_os = "linux")]
fn verify_probe_process(pid: u32, config_path: &Path) -> bool {
    let Some(config_name) = config_path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Ok(bytes) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let cmdline = String::from_utf8_lossy(&bytes);
    linux_command_line_matches(&cmdline, config_name)
}

/// `SIGKILL` a verified orphan. A PID that already exited is not an error.
#[cfg(target_os = "linux")]
fn kill_process(pid: u32) {
    // SAFETY: `kill` takes a pid and a signal number; nothing is dereferenced.
    let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            crate::logging::warn_code("reap_kill", crate::logging::io_code(&error));
        }
    }
}

#[cfg(windows)]
fn image_is_xray(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(handle) };
    if ok == FALSE || size == 0 || size as usize > buffer.len() {
        return false;
    }
    let image = String::from_utf16_lossy(&buffer[..size as usize]);
    Path::new(&image)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("xray.exe"))
}

#[cfg(windows)]
fn verify_probe_process(pid: u32, config_path: &Path) -> bool {
    use std::process::Command;

    if !image_is_xray(pid) {
        return false;
    }

    let Some(config_name) = config_path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    // PID is numeric; the config name is compared, never interpolated.
    let script = format!("(Get-CimInstance Win32_Process -Filter \"ProcessId={pid}\").CommandLine");
    let mut cmdline_command = Command::new("powershell");
    cmdline_command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    let Ok(cmdline) = apply_hidden_console(&mut cmdline_command).output() else {
        return false;
    };
    if !cmdline.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&cmdline.stdout);
    text.contains(config_name)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn verify_probe_process(_pid: u32, _config_path: &Path) -> bool {
    false
}
