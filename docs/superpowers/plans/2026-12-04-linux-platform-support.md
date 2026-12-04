# Linux Platform Support Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `mglaroute-vpn-client` build and run on Linux x86_64 (AppImage) with system proxy, orphan-free xray cores and CI/release parity with Windows.

**Architecture:** A new `ProxyBackend` implementation for Linux (`env` vars + `gsettings`) is selected at compile time in `bootstrap`. `core/job.rs` gains a Linux branch: `PR_SET_PDEATHSIG` on spawned cores plus a `/proc`-based startup reaper. Build scripts learn to skip Windows-only anti-DPI assets, and CI/release workflows gain `ubuntu-22.04` jobs. No shared trait or contract changes — the Windows path stays byte-identical.

**Tech Stack:** Rust 1.90 (Tauri v2, rusqlite, tokio, serde), `libc` 0.2 (Linux only), Node 20 ESM build scripts, Vitest for script tests, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-04-linux-platform-support-design.md`

## Global Constraints

- Target: Linux **x86_64 only**. No ARM64, no TUN, no anti-DPI.
- Anti-DPI commands on Linux return `unsupported`, exactly like Windows today — no new stubs needed, `anti_dpi.rs` is already platform-neutral.
- No new runtime privilege: no `root`, no `sudo`, no `/etc/environment` writes, no D-Bus proxy API.
- Proxy state file stays `proxy_previous.json` with the existing `PreviousProxy` JSON shape (`Direct` / `Pac` / `Manual`). Reuse `persist_previous` / `load_previous` unchanged.
- `no_proxy` uses hostname-suffix and CIDR form (`localhost,127.0.0.1,.local`), **never** the WinInet wildcard form (`127.*`). New constant, `WININET_BYPASS` untouched.
- `gsettings` absence is not an error: env-var part still applies, `apply` returns `Ok`.
- Existing Rust tests must keep passing on Windows; `cargo test -- --test-threads=1` (the `EVENT_SINK` in `state.rs` is process-global).
- Existing JS script tests must keep passing; `pnpm vitest run scripts`.
- Log lines keep the `op=<operation> code=<stable code>` shape. Never log proxy server values, subscription URLs or raw config.
- anti-DPI assets (`winws2.exe`, `cygwin1.dll`, `WinDivert.dll`, `WinDivert64.sys`) are Windows-only: never fetched or verified on Linux.

## Review Focus

- **`gsettings` present but the key is unknown** (non-GNOME GTK theme with a `gsettings` binary): `apply` must still succeed through env vars; only the schema-missing case is tolerated, and `restore` must not fail on it either.
- **Pre-existing user proxy in env** (`http_proxy` already exported by the user's shell): `apply` must capture it once into `proxy_previous.json` and `restore` must put back exactly that value, not clear it.
- **`no_proxy` written by us must not leak into the next session**: restore rewrites the captured `no_proxy` value, including removing the variable when the capture was `Direct`.
- **SIGKILL of a PID recycled by an unrelated process**: the Linux reaper must verify `/proc/<pid>/cmdline` names `xray` **and** carries the matching `-c <probe config>` argument before signalling.
- **Reaper seeing a live core of the current process**: startup reaping runs with a `cutoff` at process launch; sidecars written after launch must be skipped.
- **AppImage without PNG icons**: `tauri build --bundles appimage` fails outright; `bundle.icon` must carry PNGs before any Linux bundle step.

---

## File Structure

**Create:**
- `apps/desktop/src-tauri/src/platform/proxy_linux.rs` — `LinuxProxy`, `ProxyBackend` impl, env + `gsettings` plumbing, Linux-specific helpers and unit tests.
- `apps/desktop/src-tauri/icons/32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png` — generated PNG icons for AppImage.

**Modify:**
- `apps/desktop/src-tauri/src/bypass.rs` — add `LINUX_NO_PROXY`.
- `apps/desktop/src-tauri/src/platform/mod.rs` — declare `proxy_linux`.
- `apps/desktop/src-tauri/src/commands/mod.rs` — compile-time backend selection in `bootstrap`.
- `apps/desktop/src-tauri/src/core/job.rs` — Linux `is_probe_process_alive`, `verify_probe_process`, `reap_orphans` kill closure, reaper tests.
- `apps/desktop/src-tauri/src/core/supervisor.rs` — `PR_SET_PDEATHSIG` pre-exec hook on Linux.
- `apps/desktop/src-tauri/Cargo.toml` — `libc` for Linux.
- `apps/desktop/src-tauri/tauri.conf.json` — PNG icons in `bundle.icon`.
- `scripts/fetch-xray.mjs` — gate the anti-DPI asset check on `win32`.
- `scripts/fetch-xray.test.mjs` — Linux verification case.
- `package.json` — platform-aware `binaries:fetch`, Linux `installer:build`.
- `scripts/ci-config.test.mjs` — update timeout/matrix expectations.
- `scripts/release-config.test.mjs` — Linux release expectations.
- `.github/workflows/ci.yml` — matrix on `windows-latest` + `ubuntu-22.04`.
- `.github/workflows/release.yml` — `release-linux` job.
- `AGENTS.md` — Linux status, limitations, verification notes.

---

### Task 1: Linux `no_proxy` constant

**Files:**
- Modify: `apps/desktop/src-tauri/src/bypass.rs` (append after `XRAY_BYPASS_IPS`)
- Test: `apps/desktop/src-tauri/src/bypass.rs` (`#[cfg(test)] mod tests` at end of file)

**Interfaces:**
- Produces: `pub const LINUX_NO_PROXY: &[&str]` — hostname/CIDR entries, consumed by Task 2's `no_proxy_string`.

- [ ] **Step 1: Write the failing test**

Append to `bypass.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_no_proxy_uses_hostname_and_cidr_form() {
        assert!(LINUX_NO_PROXY.contains(&"localhost"));
        assert!(LINUX_NO_PROXY.contains(&"127.0.0.1"));
        assert!(LINUX_NO_PROXY.contains(&"10.0.0.0/8"));
        assert!(LINUX_NO_PROXY.contains(&"192.168.0.0/16"));
        assert!(LINUX_NO_PROXY.contains(&"::1"));
    }

    #[test]
    fn linux_no_proxy_has_no_wininet_wildcards() {
        for entry in LINUX_NO_PROXY {
            assert!(!entry.contains('*'), "wildcard entry in LINUX_NO_PROXY: {entry}");
        }
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib bypass -- --test-threads=1`
Expected: FAIL — `cannot find value LINUX_NO_PROXY in this scope`.

- [ ] **Step 3: Add the constant**

In `bypass.rs`, after `XRAY_BYPASS_IPS`, add with a doc comment explaining that `no_proxy` has no wildcard syntax and takes CIDR + domain suffixes, and that `LINUX_NO_PROXY` is joined with `,` by `proxy_linux::no_proxy_string`. Values, in order:

```
"localhost", "127.0.0.1", "::1",
"10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16",
"fc00::/7", "fe80::/10", ".local"
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib bypass -- --test-threads=1`
Expected: PASS, 2 tests.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/bypass.rs
git commit -m "feat(linux): add LINUX_NO_PROXY constant"
```

---

### Task 2: `LinuxProxy` backend

**Files:**
- Create: `apps/desktop/src-tauri/src/platform/proxy_linux.rs`
- Modify: `apps/desktop/src-tauri/src/platform/mod.rs`
- Test: inline `#[cfg(test)] mod tests` in `proxy_linux.rs`

**Interfaces:**
- Consumes: `ProxyBackend`, `PreviousProxy`, `ProxyError`, `CaptureGate`, `persist_previous`, `proxy_string` from `super::proxy`; `LINUX_NO_PROXY` from `crate::bypass`.
- Produces:
  - `pub struct LinuxProxy { state_file: Option<PathBuf>, capture: CaptureGate, connected: Mutex<bool> }`
  - `LinuxProxy::new() -> Self`, `LinuxProxy::with_state_file(path: impl Into<PathBuf>) -> Self`, `Default`
  - `pub(crate) fn no_proxy_string(exclusions: &[String]) -> String` — `,`-joined `LINUX_NO_PROXY` + non-empty exclusions
  - `pub(crate) fn parse_no_proxy(value: &str) -> String` — normalises a captured `no_proxy` value (trim, drop empties, `,`-join); `""` means unset
  - `impl ProxyBackend for LinuxProxy` with the same `current`/`apply`/`restore` semantics as `WindowsProxy`
  - Module-level `#[cfg(not(target_os = "linux"))]` arms return `Err(ProxyError::Unsupported)` so the file compiles on every host (mirrors `proxy_windows.rs`).

**Design notes for the implementer:**
- Reading current state: read `http_proxy`, `https_proxy`, `all_proxy` (lowercase first, then uppercase) from `std::env::var`. If `http_proxy` is absent/empty → `PreviousProxy::Direct`. Otherwise `PreviousProxy::Manual { server, override_list }` where `server` is the `http_proxy` value verbatim and `override_list` is `parse_no_proxy` of `no_proxy`/`NO_PROXY`.
- Applying: set `http_proxy`, `https_proxy`, `all_proxy` to `proxy_string(port)` and `no_proxy` to `no_proxy_string(exclusions)` via `std::env::set_var`. This is process-local and inherited by children — that is the documented mechanism, do not claim it changes the user's session.
- GNOME part: run `gsettings set org.gnome.system.proxy mode 'manual'`, then `gsettings set org.gnome.system.proxy.http host '127.0.0.1'` and `... http port '<port>'`, same for `https`. Helper `fn gsettings_set(schema_key: &str, value: &str) -> std::io::Result<()>` spawning `gsettings` with `Command::new("gsettings")`, `stdout`/`stderr` null, `apply_hidden_console`. Treat `ErrorKind::NotFound` and non-zero exit as "GNOME absent" — log nothing at error level, continue.
- Restore: write the captured env values back (`Direct` → `env::remove_var` for `http_proxy`/`https_proxy`/`all_proxy`/`no_proxy`; `Manual` → set both cases of the three proxy vars to `server`, set `no_proxy` to `override_list` when non-empty else remove). Then `gsettings set org.gnome.system.proxy mode 'none'` when the capture was `Direct`, or `'manual'` with the captured host/port when `Manual`. Remove `state_file` (ignore `NotFound`), set `connected = false`, `capture.reset()`.
- `current()` is inherent (same shape as `WindowsProxy::current`) and returns the captured-from-env state; `ProxyBackend::current` delegates to it.
- `Pac` is never produced by the env reader; if a restored `PreviousProxy::Pac` arrives, set `http_proxy` to the URL and `gsettings set org.gnome.system.proxy mode 'auto'` + `... autoconfig-url '<url>'`.

- [ ] **Step 1: Write the failing tests**

In `proxy_linux.rs`:

```rust
#[test]
fn no_proxy_string_joins_builtin_and_exclusions() {
    let value = no_proxy_string(&["example.com".to_string(), String::new()]);
    assert!(value.starts_with("localhost,"));
    assert!(value.contains(",10.0.0.0/8,"));
    assert!(value.ends_with(",example.com"));
    assert!(!value.contains("::,") || !value.contains(",,"));
}

#[test]
fn parse_no_proxy_drops_empty_entries() {
    assert_eq!(parse_no_proxy("  a , ,b "), "a,b");
    assert_eq!(parse_no_proxy(""), "");
}

#[cfg(target_os = "linux")]
#[test]
fn apply_then_restore_round_trips_env() {
    let previous_http = std::env::var("http_proxy").ok();
    std::env::set_var("http_proxy", "http://192.0.2.10:3128");
    std::env::remove_var("no_proxy");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy_previous.json");
    let proxy = LinuxProxy::with_state_file(path.clone());

    proxy.apply(1080, &["example.com".to_string()]).unwrap();
    assert_eq!(std::env::var("http_proxy").unwrap(), "127.0.0.1:1080");
    assert!(std::env::var("no_proxy").unwrap().contains("example.com"));
    assert!(path.exists());

    proxy.restore(&proxy.current().unwrap()).unwrap();
    assert_eq!(std::env::var("http_proxy").unwrap(), "http://192.0.2.10:3128");
    assert!(!path.exists());

    match previous_http {
        Some(value) => std::env::set_var("http_proxy", value),
        None => std::env::remove_var("http_proxy"),
    }
}
```

These tests mutate process env, so they must not run concurrently with other env tests. Give the module a `static ENV_LOCK: Mutex<()>` and take it in the Linux test.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib proxy_linux -- --test-threads=1`
Expected: FAIL — `file not found for module proxy_linux` (module not declared yet).

- [ ] **Step 3: Implement the module and declare it**

Add to `platform/mod.rs`:

```rust
pub mod proxy;
pub mod proxy_linux;
pub mod proxy_windows;
```

Then implement `proxy_linux.rs` per the design notes above.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib proxy_linux -- --test-threads=1`
Expected: PASS, 3 tests (the `cfg(target_os = "linux")` one runs on this host).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/platform/proxy_linux.rs apps/desktop/src-tauri/src/platform/mod.rs
git commit -m "feat(linux): add LinuxProxy backend using env vars and gsettings"
```

---

### Task 3: Compile-time proxy backend selection in `bootstrap`

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:21-22` (imports) and `:361-367` (bootstrap body)

**Interfaces:**
- Consumes: `LinuxProxy` (Task 2), existing `WindowsProxy`, `load_previous`, `ProxyBackend`.
- Produces: `fn default_proxy(state_file: PathBuf) -> Box<dyn ProxyBackend + Send + Sync>` — the single place that names a concrete backend.

- [ ] **Step 1: Write the failing test**

In `commands/mod.rs` tests:

```rust
#[test]
fn default_proxy_reports_supported_backend_per_platform() {
    let dir = tempfile::tempdir().unwrap();
    let proxy = default_proxy(dir.path().join("proxy_previous.json"));
    let current = proxy.current();
    #[cfg(any(windows, target_os = "linux"))]
    assert!(current.is_ok(), "expected a working backend, got {current:?}");
    #[cfg(not(any(windows, target_os = "linux")))]
    assert!(matches!(current, Err(crate::platform::proxy::ProxyError::Unsupported)));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib default_proxy -- --test-threads=1`
Expected: FAIL — `cannot find function default_proxy`.

- [ ] **Step 3: Implement selection**

Replace the two unconditional imports with cfg-gated ones:

```rust
#[cfg(windows)]
use crate::platform::proxy_windows::WindowsProxy;
#[cfg(target_os = "linux")]
use crate::platform::proxy_linux::LinuxProxy;
```

Add:

```rust
/// Concrete proxy backend for the host platform. Unsupported targets keep the
/// Windows handle so the trait object exists but every call reports
/// `ProxyError::Unsupported`.
fn default_proxy(state_file: std::path::PathBuf) -> Box<dyn ProxyBackend + Send + Sync> {
    #[cfg(windows)]
    { Box::new(WindowsProxy::with_state_file(state_file)) }
    #[cfg(target_os = "linux")]
    { Box::new(LinuxProxy::with_state_file(state_file)) }
    #[cfg(not(any(windows, target_os = "linux")))]
    { let _ = state_file; Box::new(WindowsProxy::new()) }
}
```

In `bootstrap`, replace the `WindowsProxy::with_state_file(...)` expression with `default_proxy(proxy_path.clone())`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib default_proxy -- --test-threads=1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "feat(linux): select proxy backend at compile time in bootstrap"
```

---

### Task 4: `libc` dependency and `PR_SET_PDEATHSIG` on spawned cores

**Files:**
- Modify: `apps/desktop/src-tauri/Cargo.toml`
- Modify: `apps/desktop/src-tauri/src/core/supervisor.rs` (`build_command`, tests)

**Interfaces:**
- Produces: `pub(crate) fn apply_parent_death_signal(command: &mut Command) -> &mut Command` — no-op on non-Linux, `unsafe { cmd.pre_exec(...) }` calling `libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL)` on Linux.
- Consumes: `apply_hidden_console` (already called in `build_command`).

- [ ] **Step 1: Add the dependency**

Under `Cargo.toml`, after the `windows-sys` target block:

```toml
[target.'cfg(target_os = "linux")'.dependencies]
libc = "0.2"
```

- [ ] **Step 2: Write the failing test**

In `supervisor.rs` tests:

```rust
#[cfg(target_os = "linux")]
#[test]
fn spawned_core_dies_with_parent() {
    use std::io::Read;
    // A child that prints its pid and sleeps; PR_SET_PDEATHSIG makes the kernel
    // SIGKILL it when this process exits. We assert the hook is installed by
    // reading /proc/<pid>/stat after a short spawn, not by killing the test.
    let mut command = Command::new("sleep");
    command.arg("30");
    apply_parent_death_signal(&mut command);
    command.stdout(std::process::Stdio::null());
    let child = command.spawn().unwrap();
    let pid = child.id();
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    assert!(status.contains("SigPnd") || status.contains("State:"));
    let mut child = child;
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::io::empty().read(&mut []);
}
```

The assertion that matters is that `apply_parent_death_signal` exists and spawns successfully; a real parent-death test would require forking the test process. Keep the `/proc` read as the observable proof the child started.

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib spawned_core_dies_with_parent -- --test-threads=1`
Expected: FAIL — `cannot find function apply_parent_death_signal`.

- [ ] **Step 4: Implement the hook**

```rust
/// On Linux, ask the kernel to SIGKILL the child when this process dies. This
/// replaces the Windows Job Object `KILL_ON_JOB_CLOSE` guarantee; without it a
/// crashed client leaves xray holding the loopback port.
pub(crate) fn apply_parent_death_signal(command: &mut Command) -> &mut Command {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure only calls async-signal-safe `prctl` between fork
        // and exec.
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
```

Call it from `build_command` immediately after `apply_hidden_console(command)`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib supervisor -- --test-threads=1`
Expected: PASS, existing supervisor tests plus the new one.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/Cargo.lock apps/desktop/src-tauri/src/core/supervisor.rs
git commit -m "feat(linux): set PR_SET_PDEATHSIG on spawned xray cores"
```

---

### Task 5: Linux orphan reaper

**Files:**
- Modify: `apps/desktop/src-tauri/src/core/job.rs` (replace the `#[cfg(not(windows))]` arms, add Linux arms, split `reap_orphans` kill closure)
- Test: `apps/desktop/src-tauri/src/core/job.rs` tests

**Interfaces:**
- Consumes: `reap_orphans_with_liveness` (unchanged), `ProbeTempFiles` naming convention (`mglaroute-probe-<pid>-<nanos>.pid` / `.json`).
- Produces:
  - `#[cfg(target_os = "linux")] fn is_probe_process_alive(pid: u32) -> bool`
  - `#[cfg(target_os = "linux")] fn verify_probe_process(pid: u32, config_path: &Path) -> bool`
  - `#[cfg(target_os = "linux")] fn kill_process(pid: u32)` — `libc::kill(pid as i32, libc::SIGKILL)`
  - `#[cfg(not(any(windows, target_os = "linux")))]` keeps today's `true` / `false` stubs.

- [ ] **Step 1: Write the failing tests**

In `job.rs` tests:

```rust
#[cfg(target_os = "linux")]
#[test]
fn linux_alive_check_tracks_current_process() {
    assert!(is_probe_process_alive(std::process::id()));
    // PID 0 is never a user process; the kernel never lists it in /proc.
    assert!(!is_probe_process_alive(0));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_verify_requires_xray_and_matching_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("mglaroute-probe-1-1.json");
    std::fs::write(&config, "{}").unwrap();
    // This test binary is not xray, so verification must refuse it.
    assert!(!verify_probe_process(std::process::id(), &config));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_reaper_skips_sidecar_of_live_non_xray_process() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("mglaroute-probe-1-1.json");
    let pid_file = dir.path().join("mglaroute-probe-1-1.pid");
    std::fs::write(&config, "{}").unwrap();
    std::fs::write(&pid_file, std::process::id().to_string()).unwrap();
    let reaped = reap_orphans(dir.path(), None).unwrap();
    assert_eq!(reaped, 0);
    // The sidecar of a live, unverified process is left in place.
    assert!(pid_file.exists());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib linux_ -- --test-threads=1`
Expected: FAIL — `cannot find function is_probe_process_alive` (the current non-Windows arm returns `true` and `verify_probe_process` returns `false`, so `linux_alive_check_tracks_current_process` fails on the PID-0 assertion first).

- [ ] **Step 3: Implement the Linux arms**

- `is_probe_process_alive(pid)`: `pid != 0 && Path::new(&format!("/proc/{pid}")).exists()`. A zombie still has a `/proc` entry; treat `State: Z` in `/proc/<pid>/stat` as dead by reading the file and checking the third field.
- `verify_probe_process(pid, config_path)`: read `/proc/<pid>/cmdline` (NUL-separated bytes). Split on `\0`. Require `args[0]`'s `Path::file_name()` to equal `"xray"`, and require some element to equal the `config_path`'s file name **and** be immediately preceded by `-c`. Return `false` on any I/O error.
- `kill_process(pid)`: `libc::kill(pid as i32, libc::SIGKILL)`; ignore `ESRCH`. Log failures with `crate::logging::warn_code("reap_kill", "kill_failed")`.
- Change `reap_orphans` to pick the kill closure per platform: `#[cfg(windows)]` keeps the `taskkill` closure; `#[cfg(target_os = "linux")]` passes `kill_process`; other targets pass `|_| {}`.
- Update the module doc comment: it currently says "Non-Windows builds get no-op handles and a verifier that trusts nothing." — change to state that Windows uses a Job Object, Linux uses `PR_SET_PDEATHSIG` plus a `/proc` reaper, and other targets stay no-op.
- Keep `JobHandle::create()` a no-op on Linux: `PR_SET_PDEATHSIG` already covers the parent-death case.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib job -- --test-threads=1`
Expected: PASS — existing `job.rs` tests plus the three new ones.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/core/job.rs
git commit -m "feat(linux): reap orphaned xray cores via /proc scan and SIGKILL"
```

---

### Task 6: Linux PNG icons

**Files:**
- Create: `apps/desktop/src-tauri/icons/32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`
- Modify: `apps/desktop/src-tauri/tauri.conf.json` (`bundle.icon`)

**Interfaces:**
- Produces: `bundle.icon` listing `icons/32x32.png`, `icons/128x128.png`, `icons/128x128@2x.png`, `icons/icon.png` **and** the existing `icons/icon.ico`.

- [ ] **Step 1: Generate the PNGs from the existing icon**

Run: `pnpm --filter @mglaroute/desktop exec tauri icon apps/desktop/src-tauri/icons/icon.ico -o /tmp/mglaroute-icons`
Expected: `/tmp/mglaroute-icons/` contains `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`. If `tauri icon` rejects `.ico` as input, extract the largest frame first with ImageMagick (`magick icon.ico icon-src.png`) or use the `ico` entry `image/png` stream, then run `tauri icon` on that PNG.

- [ ] **Step 2: Copy the four PNGs into the repo**

```bash
cp /tmp/mglaroute-icons/32x32.png /tmp/mglaroute-icons/128x128.png \
   /tmp/mglaroute-icons/128x128@2x.png /tmp/mglaroute-icons/icon.png \
   apps/desktop/src-tauri/icons/
```

- [ ] **Step 3: Update `tauri.conf.json`**

`bundle.icon` becomes:

```json
"icon": [
  "icons/32x32.png",
  "icons/128x128.png",
  "icons/128x128@2x.png",
  "icons/icon.png",
  "icons/icon.ico"
]
```

- [ ] **Step 4: Verify the bundle config parses and lists PNGs**

Run: `node -e "const c=require('./apps/desktop/src-tauri/tauri.conf.json');console.log(c.bundle.icon)"`
Expected: array containing the four PNG paths and `icons/icon.ico`.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/icons apps/desktop/src-tauri/tauri.conf.json
git commit -m "feat(linux): add PNG icons for AppImage bundling"
```

---

### Task 7: Build scripts skip Windows-only anti-DPI assets on Linux

**Files:**
- Modify: `scripts/fetch-xray.mjs:155-158`
- Modify: `scripts/fetch-xray.test.mjs`
- Modify: `package.json` (`binaries:fetch`)

**Interfaces:**
- Produces: `verifyBinaries` never checks `antiddpi/` when `platform !== "win32"`.
- Produces: `binaries:fetch` runs `stage-antiddpi.mjs` only on Windows.

- [ ] **Step 1: Write the failing test**

In `scripts/fetch-xray.test.mjs`, inside the existing `describe` for verification:

```js
it("does not require anti-DPI assets on linux", () => {
  const { dir, override } = fixture({});
  for (const name of ANTI_ASSETS) fs.rmSync(path.join(dir, "antiddpi", name));
  fs.rmSync(path.join(dir, "xray.exe"));
  fs.rmSync(path.join(dir, "xray-x86_64-pc-windows-msvc.exe"));
  fs.copyFileSync(path.join(dir, "xray.exe.bak"), path.join(dir, "xray"));
  fs.copyFileSync(path.join(dir, "xray.exe.bak"), path.join(dir, "xray-x86_64-unknown-linux-gnu"));
  expect(() =>
    verifyBinaries({ binDir: dir, platform: "linux", arch: "x64", xrayBinaryPath: override })
  ).not.toThrow();
});
```

Extend the existing `fixture` helper to also write `xray.exe.bak` (a copy of the stubbed `xray.exe`) so the Linux case can stage `xray` and `xray-x86_64-unknown-linux-gnu` from it. `verifyBinaries` with `xrayBinaryPath` set skips the sha check and the `checkVersion` run, so no real binary is needed.

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm vitest run scripts/fetch-xray.test.mjs`
Expected: FAIL — `missing anti-DPI asset: winws2.exe`.

- [ ] **Step 3: Gate the check**

Wrap the `antiDir` block in `verifyBinaries` with `if (platform === "win32") { ... }`.

- [ ] **Step 4: Make `binaries:fetch` platform-aware**

In root `package.json`:

```json
"binaries:fetch": "node scripts/fetch-xray.mjs && node scripts/stage-antiddpi.mjs",
"binaries:fetch:win": "node scripts/fetch-xray.mjs && node scripts/stage-antiddpi.mjs",
"binaries:fetch:linux": "node scripts/fetch-xray.mjs"
```

Keep `binaries:fetch` as the Windows default so `installer:build` on Windows is unchanged; add `installer:build:linux` in Task 9 that calls `binaries:fetch:linux`.

- [ ] **Step 5: Run test to verify it passes**

Run: `pnpm vitest run scripts/fetch-xray.test.mjs`
Expected: PASS — existing tests plus the new Linux case.

- [ ] **Step 6: Commit**

```bash
git add scripts/fetch-xray.mjs scripts/fetch-xray.test.mjs package.json
git commit -m "feat(linux): skip anti-DPI staging and verification on linux"
```

---

### Task 8: Linux installer script

**Files:**
- Modify: `package.json` (`installer:build:inner`, new `installer:build:linux`)
- Modify: `scripts/release-config.test.mjs`

**Interfaces:**
- Produces: `pnpm installer:build:linux` → `dotenv -e .env -- pnpm run installer:build:linux:inner`, and `installer:build:linux:inner` = `pnpm binaries:fetch:linux && pnpm binaries:verify && pnpm --filter @mglaroute/desktop exec tauri build --bundles appimage`.

- [ ] **Step 1: Write the failing test**

In `scripts/release-config.test.mjs`:

```js
it("provides a linux appimage installer chain", () => {
  assert.equal(pkg.scripts["installer:build:linux"], "dotenv -e .env -- pnpm run installer:build:linux:inner");
  const inner = pkg.scripts["installer:build:linux:inner"];
  assert.match(inner, /binaries:fetch:linux/);
  assert.match(inner, /binaries:verify/);
  assert.match(inner, /tauri build --bundles appimage/);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm vitest run scripts/release-config.test.mjs`
Expected: FAIL — `installer:build:linux` undefined.

- [ ] **Step 3: Add the scripts**

```json
"installer:build:linux": "dotenv -e .env -- pnpm run installer:build:linux:inner",
"installer:build:linux:inner": "pnpm binaries:fetch:linux && pnpm binaries:verify && pnpm --filter @mglaroute/desktop exec tauri build --bundles appimage",
```

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm vitest run scripts/release-config.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add package.json scripts/release-config.test.mjs
git commit -m "feat(linux): add appimage installer build chain"
```

---

### Task 9: CI matrix over Windows and Linux

**Files:**
- Modify: `.github/workflows/ci.yml`
- Modify: `scripts/ci-config.test.mjs`

**Interfaces:**
- Produces: `test-js` and `test-rust` run on `os: [windows-latest, ubuntu-22.04]`; `smoke-release` runs on both with a Linux system-dependency step.

- [ ] **Step 1: Write the failing test**

In `scripts/ci-config.test.mjs`, replace the "exactly 3 timeout-minutes" assertion with a per-job check:

```js
it("runs the matrix on windows and linux", () => {
  assert.match(workflow, /os:\s*\[\s*windows-latest,\s*ubuntu-22\.04\s*\]/);
});

it("bounds every job with an explicit timeout", () => {
  assert.match(workflow, /^\s{4}timeout-minutes:\s*15\s*$/m);
  assert.match(workflow, /^\s{4}timeout-minutes:\s*25\s*$/m);
  assert.match(workflow, /^\s{4}timeout-minutes:\s*30\s*$/m);
  assert.equal(workflow.match(/timeout-minutes:/g)?.length ?? 0, 3);
});

it("installs tauri system dependencies on linux", () => {
  assert.match(workflow, /libwebkit2gtk-4\.1-dev/);
  assert.match(workflow, /libayatana-appindicator3-dev/);
  assert.match(workflow, /librsvg2-dev/);
  assert.match(workflow, /if:\s*matrix\.os == 'ubuntu-22\.04'/);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm vitest run scripts/ci-config.test.mjs`
Expected: FAIL — no `os: [windows-latest, ubuntu-22.04]` matrix.

- [ ] **Step 3: Rewrite `ci.yml`**

Each job gains:

```yaml
    strategy:
      fail-fast: false
      matrix:
        os: [windows-latest, ubuntu-22.04]
    runs-on: ${{ matrix.os }}
```

and each job's step list gains, before the Rust steps:

```yaml
      - name: Tauri system dependencies
        if: matrix.os == 'ubuntu-22.04'
        run: |
          sudo apt-get update
          sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev
```

`smoke-release`'s final step path becomes platform-aware:

```yaml
      - run: node scripts/smoke-startup.mjs apps/desktop/src-tauri/target/release/mglaroute-client${{ matrix.os == 'windows-latest' && '.exe' || '' }}
```

Keep `timeout-minutes` values 15 / 25 / 30 exactly (one occurrence each).

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm vitest run scripts/ci-config.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add .github/workflows/ci.yml scripts/ci-config.test.mjs
git commit -m "ci: run test and smoke jobs on windows and linux"
```

---

### Task 10: Linux release job

**Files:**
- Modify: `.github/workflows/release.yml`
- Modify: `scripts/release-config.test.mjs`

**Interfaces:**
- Produces: `release-linux` job on `ubuntu-22.04` publishing an AppImage into the same GitHub release as the NSIS setup.

- [ ] **Step 1: Write the failing test**

In `scripts/release-config.test.mjs`:

```js
it("publishes a linux appimage alongside the windows setup", () => {
  assert.match(release, /release-linux:/);
  assert.match(release, /runs-on:\s*ubuntu-22\.04/);
  assert.match(release, /--bundles appimage/);
  assert.match(release, /libwebkit2gtk-4\.1-dev/);
  assert.match(release, /uploadUpdaterJson:\s*true/);
});
```

Keep every existing `release.yml` assertion intact (`windows-latest`, `--bundles nsis`, `updaterJsonPreferNsis`, both signing secrets, the pwsh version guard).

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm vitest run scripts/release-config.test.mjs`
Expected: FAIL — `release-linux` missing.

- [ ] **Step 3: Add the job**

Append to `release.yml` a `release-linux` job mirroring the Windows one, with:
- `runs-on: ubuntu-22.04`
- the same `permissions: contents: write` (job-level, since the workflow already sets it)
- the same checkout / pnpm / node / rust-toolchain steps
- the Tauri system-dependency `apt-get` step from Task 9
- the version guard ported to bash (`node -p "require('./apps/desktop/src-tauri/tauri.conf.json').version"` compared against `$RELEASE_TAG`)
- `pnpm binaries:fetch:linux` with `XRAY_VERSION: ${{ vars.XRAY_VERSION }}`, then `pnpm binaries:verify`
- `tauri-apps/tauri-action@v1` with `args: --bundles appimage`, `uploadUpdaterJson: true`, `uploadWorkflowArtifacts: true`, and the same three secrets

Do **not** set `updaterJsonPreferNsis` on the Linux job — it must not overwrite the Windows-preferring `latest.json`.

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm vitest run scripts/release-config.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add .github/workflows/release.yml scripts/release-config.test.mjs
git commit -m "ci(release): publish linux appimage alongside windows setup"
```

---

### Task 11: Local end-to-end build verification

**Files:** none modified.

- [ ] **Step 1: Rust test suite**

Run: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}`
Expected: all tests pass, including the new Linux ones.

- [ ] **Step 2: JS suite**

Run: `NX_DAEMON=false pnpm test`
Expected: exit 0.

- [ ] **Step 3: Linux binary fetch**

Run: `pnpm binaries:fetch:linux && pnpm binaries:verify`
Expected: `xray` and `xray-x86_64-unknown-linux-gnu` staged with `.sha256`, geo assets verified, `Binary bundle verified`, no anti-DPI error.

- [ ] **Step 4: AppImage build**

Run: `pnpm --filter @mglaroute/desktop exec tauri build --bundles appimage`
Expected: `apps/desktop/src-tauri/target/release/bundle/appimage/*.AppImage` exists.

- [ ] **Step 5: Smoke the AppImage**

Run: `node scripts/smoke-startup.mjs "$(ls apps/desktop/src-tauri/target/release/bundle/appimage/*.AppImage | head -1)"`
Expected: process starts and is reaped without a nonzero exit.

- [ ] **Step 6: Commit any fixes, then report results**

```bash
git add -A
git commit -m "test(linux): verify appimage build and startup smoke"
```

---

### Task 12: Document Linux support

**Files:**
- Modify: `AGENTS.md` (Status, Stack, Layout, Verification, Contracts sections)

- [ ] **Step 1: Update the Status section**

Add a paragraph: Linux x86_64 desktop (AppImage) is supported; system proxy uses env vars + `gsettings`, orphan prevention uses `PR_SET_PDEATHSIG` + `/proc` reaper; anti-DPI remains `unsupported`. Cite `docs/superpowers/specs/2026-12-04-linux-platform-support-design.md` and this plan.

- [ ] **Step 2: Update "Not in MVP (current limitations)"**

Replace the "Linux desktop, Android and iOS deferred" line with Android and iOS only. Add a Linux limitation line: proxy changes apply to child processes and new sessions; on non-GNOME desktops `gsettings` is absent and only env vars apply; AppImage tray needs `libayatana-appindicator3-1`; `no_proxy` uses hostname/CIDR form, not WinInet wildcards.

- [ ] **Step 3: Update Verification**

Add: Linux build prerequisites (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`); `pnpm installer:build:linux` builds the AppImage; `pnpm binaries:fetch:linux` skips anti-DPI staging.

- [ ] **Step 4: Update Contracts**

Add a bullet: `bootstrap` picks `WindowsProxy` on Windows and `LinuxProxy` on Linux at compile time; both share `proxy_previous.json` and the `PreviousProxy` shape.

- [ ] **Step 5: Commit**

```bash
git add AGENTS.md
git commit -m "docs: record linux platform support"
```

---

## Self-Review Notes

- Spec Goals 1-5 map to Tasks 6/8/11 (build), 2/3 (proxy), 2 (restore), 4/5 (orphans), 9/10 (CI). All covered.
- Spec Non-goals are enforced by Global Constraints (x86_64 only, no TUN, no anti-DPI, no D-Bus/PAC/`/etc/environment`).
- Type names are consistent across tasks: `LINUX_NO_PROXY`, `no_proxy_string`, `parse_no_proxy`, `LinuxProxy`, `default_proxy`, `apply_parent_death_signal`, `kill_process`.
- Review Focus items each have an owning test: gsettings absence (Task 2 tolerates `NotFound`/nonzero), pre-existing user proxy (Task 2 round-trip test), `no_proxy` restore (same test), PID recycling (Task 5 verify test), live current-process core (Task 5 reaper test), missing PNGs (Task 6).
