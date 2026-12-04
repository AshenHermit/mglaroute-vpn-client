//! Linux system proxy: environment variables plus GNOME `gsettings`.
//!
//! Linux has no per-user proxy registry. The two mechanisms that cover a
//! desktop session without root are:
//!
//! - `http_proxy`/`https_proxy`/`all_proxy`/`no_proxy` in the environment —
//!   inherited by every child process the client spawns and by new sessions;
//! - `org.gnome.system.proxy` through `gsettings` — what GNOME applications
//!   read, when GNOME is present.
//!
//! Neither touches an already-running shell or an already-running
//! application: environment changes are process-local. That limitation is
//! documented in `AGENTS.md` and the design spec.
//!
//! `gsettings` may be missing (non-GNOME desktop) — that is not an error, the
//! environment part still applies.
//!
//! The optional state file (`proxy_previous.json`) captures the state seen
//! before the first `apply`, in the same format the Windows backend uses. It
//! is never rewritten while connected and is deleted only after a successful
//! `restore`.

use std::path::PathBuf;
use std::sync::Mutex;

use super::proxy::{
    persist_previous, proxy_string, CaptureGate, PreviousProxy, ProxyBackend, ProxyError, Result,
};
use crate::bypass::LINUX_NO_PROXY;

const HTTP_PROXY: &str = "http_proxy";
const HTTPS_PROXY: &str = "https_proxy";
const ALL_PROXY: &str = "all_proxy";
const NO_PROXY: &str = "no_proxy";
const PROXY_VARS: &[&str] = &[HTTP_PROXY, HTTPS_PROXY, ALL_PROXY, NO_PROXY];

/// `no_proxy` value for `apply`: the built-in LAN/loopback entries plus the
/// user's `proxy_exclusions`. Empty exclusions are dropped.
///
/// Linux `no_proxy` has no wildcard syntax — entries are hostname suffixes
/// (`example.com`, `.local`) or CIDRs — so [`LINUX_NO_PROXY`] is used instead
/// of the WinInet `ProxyOverride` list.
pub(crate) fn no_proxy_string(exclusions: &[String]) -> String {
    LINUX_NO_PROXY
        .iter()
        .map(|entry| entry.to_string())
        .chain(
            exclusions
                .iter()
                .map(|entry| entry.trim().to_string())
                .filter(|entry| !entry.is_empty()),
        )
        .collect::<Vec<_>>()
        .join(",")
}

/// Normalise a captured `no_proxy` value: trim, drop empty entries, join with
/// `,`. An empty result means the variable was effectively unset.
pub(crate) fn parse_no_proxy(value: &str) -> String {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// First non-empty value among the lowercase and uppercase spellings.
fn env_var(name: &str) -> Option<String> {
    for key in [name.to_string(), name.to_uppercase()] {
        if let Ok(value) = std::env::var(&key) {
            let value = value.trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// Set both spellings so children written against either convention see it.
fn set_env_var(name: &str, value: &str) {
    std::env::set_var(name, value);
    std::env::set_var(name.to_uppercase(), value);
}

/// Remove both spellings.
fn remove_env_var(name: &str) {
    std::env::remove_var(name);
    std::env::remove_var(name.to_uppercase());
}

/// Run `gsettings set <schema> <key> <value>`. A missing binary or a missing
/// schema is not an error: it means GNOME is not this desktop.
#[cfg(target_os = "linux")]
fn gsettings_set(schema: &str, key: &str, value: &str) -> std::io::Result<()> {
    let mut command = std::process::Command::new("gsettings");
    command
        .arg("set")
        .arg(schema)
        .arg(key)
        .arg(value)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::core::supervisor::apply_hidden_console(&mut command);
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "gsettings rejected the key",
        ))
    }
}

/// Best-effort `gsettings` write; absence of GNOME is silently tolerated.
fn gsettings_try(schema: &str, key: &str, value: &str) {
    #[cfg(target_os = "linux")]
    {
        if let Err(error) = gsettings_set(schema, key, value) {
            log::debug!("gsettings {schema} {key}: {error}");
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (schema, key, value);
    }
}

/// Point the GNOME proxy at our loopback mixed inbound.
fn gsettings_manual(server: &str) -> (String, String) {
    let (host, port) = split_host_port(server);
    gsettings_try("org.gnome.system.proxy", "mode", "manual");
    for schema in ["org.gnome.system.proxy.http", "org.gnome.system.proxy.https"] {
        gsettings_try(schema, "host", &host);
        gsettings_try(schema, "port", &port);
    }
    (host, port)
}

/// Turn the GNOME proxy off.
fn gsettings_direct() {
    gsettings_try("org.gnome.system.proxy", "mode", "none");
}

/// Split `host:port`; a bare host keeps GNOME's default port.
fn split_host_port(server: &str) -> (String, String) {
    match server.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => {
            (host.to_string(), port.to_string())
        }
        _ => (server.to_string(), String::new()),
    }
}

/// Linux system-proxy backend.
///
/// `state_file: None` leaves persistence to the caller. `Some(path)` makes the
/// backend disk-backed: first `apply` writes the captured state there,
/// `restore` removes it on success.
pub struct LinuxProxy {
    state_file: Option<PathBuf>,
    /// Suppresses re-capture even when the first `apply` fails midway.
    capture: CaptureGate,
    connected: Mutex<bool>,
}

impl LinuxProxy {
    /// Environment-only backend; the caller owns the captured previous state.
    pub fn new() -> Self {
        Self {
            state_file: None,
            capture: CaptureGate::default(),
            connected: Mutex::new(false),
        }
    }

    /// Backend that also persists and clears the captured state on disk.
    pub fn with_state_file(path: impl Into<PathBuf>) -> Self {
        Self {
            state_file: Some(path.into()),
            capture: CaptureGate::default(),
            connected: Mutex::new(false),
        }
    }

    /// Read the proxy configuration currently visible in the environment.
    pub fn current(&self) -> Result<PreviousProxy> {
        #[cfg(target_os = "linux")]
        {
            Ok(read_current())
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(ProxyError::Unsupported)
        }
    }
}

impl Default for LinuxProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl ProxyBackend for LinuxProxy {
    fn current(&self) -> Result<PreviousProxy> {
        LinuxProxy::current(self)
    }

    fn apply(&self, port: u16, exclusions: &[String]) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            let mut connected = self
                .connected
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !*connected {
                if let Some(path) = &self.state_file {
                    // Capture exactly once, before any write, so a retry after
                    // a failed apply cannot capture our own settings.
                    self.capture.capture_once(|| {
                        let previous = read_current();
                        persist_previous(path, &previous)?;
                        Ok(previous)
                    })?;
                }
            }

            let server = proxy_string(port);
            set_env_var(HTTP_PROXY, &server);
            set_env_var(HTTPS_PROXY, &server);
            set_env_var(ALL_PROXY, &server);
            set_env_var(NO_PROXY, &no_proxy_string(exclusions));
            gsettings_manual(&server);
            *connected = true;
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (port, exclusions);
            Err(ProxyError::Unsupported)
        }
    }

    fn restore(&self, previous: &PreviousProxy) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            write_previous(previous);

            if let Some(path) = &self.state_file {
                match std::fs::remove_file(path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            // Re-arm only after the previous state is fully written and the
            // disk snapshot is gone; a failed restore keeps the capture.
            let mut connected = self
                .connected
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *connected = false;
            self.capture.reset();
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = previous;
            Err(ProxyError::Unsupported)
        }
    }
}

/// Read the environment into the shared [`PreviousProxy`] shape.
#[cfg(target_os = "linux")]
fn read_current() -> PreviousProxy {
    match env_var(HTTP_PROXY) {
        Some(server) => PreviousProxy::Manual {
            server,
            override_list: env_var(NO_PROXY)
                .map(|value| parse_no_proxy(&value))
                .unwrap_or_default(),
        },
        None => PreviousProxy::Direct,
    }
}

/// Put a captured state back into the environment and GNOME.
#[cfg(target_os = "linux")]
fn write_previous(previous: &PreviousProxy) {
    match previous {
        PreviousProxy::Direct => {
            for name in PROXY_VARS {
                remove_env_var(name);
            }
            gsettings_direct();
        }
        PreviousProxy::Pac(url) => {
            for name in [HTTP_PROXY, HTTPS_PROXY] {
                set_env_var(name, url);
            }
            remove_env_var(ALL_PROXY);
            if url.is_empty() {
                remove_env_var(NO_PROXY);
            }
            gsettings_try("org.gnome.system.proxy", "mode", "auto");
            gsettings_try("org.gnome.system.proxy", "autoconfig-url", url);
        }
        PreviousProxy::Manual {
            server,
            override_list,
        } => {
            if server.is_empty() {
                for name in [HTTP_PROXY, HTTPS_PROXY, ALL_PROXY] {
                    remove_env_var(name);
                }
            } else {
                for name in [HTTP_PROXY, HTTPS_PROXY, ALL_PROXY] {
                    set_env_var(name, server);
                }
            }
            if override_list.is_empty() {
                remove_env_var(NO_PROXY);
            } else {
                set_env_var(NO_PROXY, override_list);
            }
            if server.is_empty() {
                gsettings_direct();
            } else {
                gsettings_manual(server);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    /// These tests mutate process-global environment variables.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn no_proxy_string_joins_builtin_and_exclusions() {
        let value = no_proxy_string(&["example.com".to_string(), String::new()]);
        assert!(value.starts_with("localhost,"), "got {value}");
        assert!(value.contains(",10.0.0.0/8,"), "got {value}");
        assert!(value.ends_with(",example.com"), "got {value}");
        assert!(!value.contains(",,"), "got {value}");
    }

    #[test]
    fn parse_no_proxy_drops_empty_entries() {
        assert_eq!(parse_no_proxy("  a , ,b "), "a,b");
        assert_eq!(parse_no_proxy(""), "");
    }

    #[test]
    fn split_host_port_keeps_bare_host() {
        assert_eq!(
            split_host_port("127.0.0.1:1080"),
            ("127.0.0.1".to_string(), "1080".to_string())
        );
        assert_eq!(
            split_host_port("proxy.local"),
            ("proxy.local".to_string(), String::new())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn apply_then_restore_round_trips_env() {
        let _guard = env_lock();
        let previous_http = std::env::var(HTTP_PROXY).ok();
        for name in PROXY_VARS {
            remove_env_var(name);
        }
        set_env_var(HTTP_PROXY, "http://192.0.2.10:3128");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy_previous.json");
        let proxy = LinuxProxy::with_state_file(path.clone());

        proxy.apply(1080, &["example.com".to_string()]).unwrap();
        assert_eq!(std::env::var(HTTP_PROXY).unwrap(), "127.0.0.1:1080");
        assert!(std::env::var(NO_PROXY).unwrap().contains("example.com"));
        assert!(path.exists());

        let captured = proxy.current().unwrap();
        assert_eq!(
            captured,
            PreviousProxy::Manual {
                server: "127.0.0.1:1080".to_string(),
                override_list: std::env::var(NO_PROXY).unwrap(),
            }
        );

        // Restore the state captured before apply, not the live one.
        let saved = super::super::proxy::load_previous(&path).unwrap();
        proxy.restore(&saved).unwrap();
        assert_eq!(
            std::env::var(HTTP_PROXY).unwrap(),
            "http://192.0.2.10:3128"
        );
        assert!(!path.exists());

        for name in PROXY_VARS {
            remove_env_var(name);
        }
        match previous_http {
            Some(value) => set_env_var(HTTP_PROXY, &value),
            None => remove_env_var(HTTP_PROXY),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn restore_to_direct_clears_proxy_vars() {
        let _guard = env_lock();
        for name in PROXY_VARS {
            remove_env_var(name);
        }
        let proxy = LinuxProxy::new();
        proxy.apply(1080, &[]).unwrap();
        proxy.restore(&PreviousProxy::Direct).unwrap();
        for name in PROXY_VARS {
            assert!(
                std::env::var(name).is_err(),
                "{name} must be removed when restoring Direct"
            );
        }
    }
}
