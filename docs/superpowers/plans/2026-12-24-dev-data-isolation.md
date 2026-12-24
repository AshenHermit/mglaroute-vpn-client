# Dev Data And Logs Isolation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Desktop dev builds start against an isolated dev data directory seeded on every launch with a consistent copy of the current production `client.db`, isolate `proxy_previous.json`, and write dev logs to a separate dev log directory. Release and mobile behavior unchanged; dev must run alongside the production app.

**Architecture:** A new `dev_data` module (compiled under `#[cfg(all(desktop, debug_assertions))]` for runtime use, with pure helpers testable in normal `cargo test`) resolves `<app_data_dir>/dev/` as the dev root and seeds `dev/client.db` from `<app_data_dir>/client.db` using `rusqlite` backup API (`Connection::backup`) on a read-only source connection — consistent even while the production app is running with WAL. On `tauri_plugin_log`, configure `Target::new(TargetKind::Folder { path: dev_log_dir, file_name: Some("mglaroute.log".into()) })` via `Builder::targets(...)` using the resolved path from `app.path().app_data_dir()` before the builder is created (Tauri path resolution is available on the builder's `AppHandle` only in setup; therefore use `tauri::Manager::app_handle()` via a delayed plugin registration inside `.setup(...)`, or resolve the dev log dir inside `.setup()` and register the log plugin there — see Task 2 decision).

**Tech Stack:** Rust (Tauri v2, rusqlite 0.32 bundled with `backup` feature, `tauri_plugin_log::TargetKind::Folder`).

**Spec:** `docs/backlog/2026-12-24-android-background-desktop-single-instance-settings-dev-isolation-ready-spec.md` → Item 4.

## Global Constraints

- Desktop dev only (`cfg(all(desktop, debug_assertions))`); release and mobile use existing `app_data_dir()` and production log dir verbatim.
- Default behavior: overwrite dev DB from prod on every dev launch. Env opt-out `MGLAROUTE_DEV_KEEP_DB=1` preserves existing dev DB (documented).
- Production DB is opened **read-only** (`OpenFlags::SQLITE_OPEN_READ_ONLY`) and only for backup; never written by dev code. Never delete or modify prod `client.db`, `-wal`, `-shm` or `proxy_previous.json`.
- Consistent snapshot while prod is running: `rusqlite::backup::Backup::new(&source, &dest)?.run_to_completion(...)`, not plain file copy. Remove stale dev `client.db`, `client.db-wal`, `client.db-shm` before seeding (only when seeding).
- If prod DB is missing, leave/create dev DB and let `bootstrap` run migrations/defaults. If prod DB exists but is locked exclusively, log safe code via `logging::warn_code("dev_seed_db", ...)` and fall back to existing dev DB (or empty → bootstrap defaults), never crash dev startup.
- All log output stays secret-free: warn/error only codes, no paths or DB contents.

## File Structure

- Create: `apps/desktop/src-tauri/src/dev_data.rs` — `dev_data_dir(prod_data_dir)`, `dev_log_dir(dev_data_dir)`, `seed_dev_db(prod_db_path, dev_db_path)`, `should_seed_from_prod()`. Pure helpers + unit tests with `tempfile`.
- Modify: `apps/desktop/src-tauri/src/lib.rs` — declare `mod dev_data;` (desktop only), resolve dev dirs before `bootstrap`, register log plugin with dev target, pass dev dir to `bootstrap`.
- Modify: `apps/desktop/src-tauri/Cargo.toml` — enable `rusqlite` `"backup"` feature (check if already available; `rusqlite` 0.32 `backup` is a feature).
- Modify: `AGENTS.md` — document dev isolation behavior (done in final docs task).

### Review Focus

- **Log plugin ordering:** `tauri_plugin_log::Builder::default().targets([...])` needs the dev path, but `app.path().app_data_dir()` is only available once an `App` exists. Solution: for desktop debug builds, skip the top-level `.plugin(log)` and instead call `app.handle().plugin(tauri_plugin_log::Builder::default().level(log_level()).targets([Target::new(TargetKind::Folder { path: dev_log_dir, file_name: Some("mglaroute.log".into()) })]).build())?` as the **first plugin** inside `.setup(move |app| ...)` (before `state::install_tauri_sink`, before `pre_init_trace` debug emission). For release/mobile, keep the existing top-level `.plugin(tauri_plugin_log::Builder::default().level(log_level()).build())` untouched. Verify `plugin:log|log` WebView commands still work (plugin registered on handle attaches to app including existing WebView since setup runs before windows are created — check `tauri-plugin-log` setup attaches console via `app.webview_windows()`; registering in `.setup` at start is before window creation? Tauri creates windows *after* setup, so `attachConsole` may need to be called explicitly, or better: compute path before builder using `tauri::utils::platform::current_exe`? Avoid brittle path derivation). **Preferred approach:** register log plugin lazily in setup with `app.handle().plugin(...)` and call `tauri_plugin_log::attach_console(app.handle())` if needed; verify frontend `plugin:log|log` logging works in dev smoke. If setup-time registration proves incompatible with WebView log commands, fall back to `TargetKind::Folder` path derived from production log dir + `"dev"` subfolder using `std::env::var("LOCALAPPDATA")` / `XDG_DATA_HOME` — still isolated, top-level `.plugin` unchanged. Document choice during implementation.
- **Startup trace:** `pre_init_trace` line is emitted in setup; ensure log plugin is attached before that `log::debug!` in dev, otherwise the first trace line is lost (same as current behavior for production, acceptable but verify).
- **rusqlite backup:** `Backup::new(&source, &dest)` requires `dest` opened with `SQLITE_OPEN_READ_WRITE | SQLITE_OPEN_CREATE`; `run_to_completion(100, Duration::from_millis(10), |progress| ...)` returns `Result<Result<(), rusqlite::Error>, rusqlite::Error>`. Feature `"backup"` must be enabled on `rusqlite`.
- **WAL cleanup:** delete dev `-wal`/`-shm` before backup so no stale sidecar corrupts the new DB. Use `std::fs::remove_file` ignoring `NotFound`.
- **Dev `asset_dir`:** on mobile `asset_dir = Some(dir.join("binaries"))` must use the **production** `app_data_dir` (staged APK assets), not dev dir. On desktop `asset_dir` uses `resource_dir()`, unaffected by dev dir.

---

### Task 1: Add `dev_data` module with pure path helpers and tested DB seeding

**Files:**
- Create: `apps/desktop/src-tauri/src/dev_data.rs`
- Modify: `apps/desktop/src-tauri/Cargo.toml` (`rusqlite` features)
- Modify: `apps/desktop/src-tauri/src/lib.rs` (`mod dev_data;`)

**Interfaces:**
- `pub(crate) fn dev_data_dir(prod_data_dir: &Path) -> PathBuf` → `prod_data_dir.join("dev")`
- `pub(crate) fn dev_log_dir(dev_data_dir: &Path) -> PathBuf` → `dev_data_dir.join("logs")`
- `pub(crate) fn seed_dev_db(prod_db_path: &Path, dev_db_path: &Path) -> Result<(), SeedError>` — read-only backup from prod to dev, removing stale dev DB + WAL/SHM first.
- `pub(crate) fn should_seed_from_prod() -> bool` — false when `MGLAROUTE_DEV_KEEP_DB=1`, true otherwise.

- [ ] **Step 1: Enable `rusqlite` backup feature**

In `apps/desktop/src-tauri/Cargo.toml` change:
```toml
rusqlite = { version = "0.32", features = ["bundled"] }
```
to:
```toml
rusqlite = { version = "0.32", features = ["bundled", "backup"] }
```

- [ ] **Step 2: Write failing tests in new `dev_data.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn dev_dirs_are_nested_under_prod_root() {
        let prod = Path::new("C:/data/com.mglaroute.client");
        assert_eq!(dev_data_dir(prod), prod.join("dev"));
        assert_eq!(dev_log_dir(&dev_data_dir(prod)), prod.join("dev/logs"));
    }

    #[test]
    fn seed_copies_rows_and_leaves_prod_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let prod = tmp.path().join("prod");
        let dev = tmp.path().join("dev");
        std::fs::create_dir_all(&prod).unwrap();
        std::fs::create_dir_all(&dev).unwrap();
        let prod_db = prod.join("client.db");
        let dev_db = dev.join("client.db");
        {
            let conn = Connection::open(&prod_db).unwrap();
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT); INSERT INTO t (v) VALUES ('keep');").unwrap();
        }
        let prod_bytes_before = std::fs::read(&prod_db).unwrap();
        seed_dev_db(&prod_db, &dev_db).unwrap();
        assert_eq!(std::fs::read(&prod_db).unwrap(), prod_bytes_before);
        let conn = Connection::open(&dev_db).unwrap();
        let value: String = conn.query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(value, "keep");
    }

    #[test]
    fn seed_overwrites_existing_dev_db_including_wal_shm() {
        // create prod DB with 'prod' row, dev DB with stale 'stale' table + -wal/-shm files,
        // run seed_dev_db, assert dev has only prod schema/rows and no -wal/-shm left.
    }

    #[test]
    fn seed_missing_prod_db_is_noop() {
        // nonexistent prod path => Ok(false)/Ok(()) without creating dev DB
    }
}
```
Add a test that prod DB in WAL mode with an uncheckpointed committed transaction copies cleanly (backup API handles WAL; plain file copy would fail).

- [ ] **Step 3: Run tests to verify they fail**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml dev_data -- --test-threads=1`
Expected: FAIL (module missing).

- [ ] **Step 4: Implement `dev_data.rs`**

```rust
use std::path::{Path, PathBuf};
use std::time::Duration;
use rusqlite::{Connection, OpenFlags};

#[derive(Debug)]
pub(crate) enum SeedError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
}

pub(crate) fn dev_data_dir(prod_data_dir: &Path) -> PathBuf {
    prod_data_dir.join("dev")
}

pub(crate) fn dev_log_dir(dev_data_dir: &Path) -> PathBuf {
    dev_data_dir.join("logs")
}

pub(crate) fn should_seed_from_prod() -> bool {
    !matches!(
        std::env::var("MGLAROUTE_DEV_KEEP_DB").as_deref(),
        Ok("1") | Ok("true")
    )
}

fn remove_dev_db_files(dev_db_path: &Path) -> Result<(), SeedError> {
    for suffix in ["", "-wal", "-shm"] {
        let path = if suffix.is_empty() {
            dev_db_path.to_path_buf()
        } else {
            PathBuf::from(format!("{}{}", dev_db_path.display(), suffix))
        };
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(SeedError::Io(e)),
        }
    }
    Ok(())
}

pub(crate) fn seed_dev_db(prod_db_path: &Path, dev_db_path: &Path) -> Result<(), SeedError> {
    if !prod_db_path.exists() {
        return Ok(());
    }
    let source = Connection::open_with_flags(
        prod_db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(SeedError::Sqlite)?;
    remove_dev_db_files(dev_db_path)?;
    let mut dest = Connection::open(dev_db_path).map_err(SeedError::Sqlite)?;
    rusqlite::backup::Backup::new(&source, &mut dest)
        .map_err(SeedError::Sqlite)?
        .run_to_completion(100, Duration::from_millis(10), |_| true)
        .map_err(SeedError::Sqlite)?
        .map_err(SeedError::Sqlite)?;
    Ok(())
}
```
(Note: open source **before** removing dev files so a missing/locked prod DB does not destroy existing dev DB.)

- [ ] **Step 5: Run tests to verify they pass**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml dev_data -- --test-threads=1`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/src/dev_data.rs apps/desktop/src-tauri/src/lib.rs Cargo.lock
git commit -m "feat(dev): add isolated dev DB seeding helper"
```

---

### Task 2: Wire dev dirs and dev log target in `lib.rs`

**Files:**
- Modify: `apps/desktop/src-tauri/src/lib.rs:146-191`
- Test: source-level guard test in `lib.rs` tests

**Interfaces:**
- `bootstrap(&dir, asset_dir, temp_dir, vpn)` — `dir` becomes dev dir in desktop debug builds; `asset_dir` on desktop comes from `resource_dir()` (unchanged), on mobile from prod `app_data_dir().join("binaries")`.
- `tauri_plugin_log::Builder::default().targets([Target::new(TargetKind::Folder { path: dev_log_dir, file_name: Some("mglaroute.log".into()) })])`.

- [ ] **Step 1: Write failing source-level test in `lib.rs` tests**

```rust
    #[test]
    fn dev_isolation_gated_to_desktop_debug_only() {
        let source = include_str!("lib.rs");
        assert!(source.contains("cfg(all(desktop, debug_assertions))"));
        assert!(source.contains("dev_data::seed_dev_db"));
        assert!(source.contains("TargetKind::Folder"));
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml dev_isolation_gated -- --test-threads=1`
Expected: FAIL.

- [ ] **Step 3: Implement dev dir resolution and log target**

In `lib.rs`:
1. Add `#[cfg(all(desktop, debug_assertions))] mod dev_data;` near other `mod` declarations.
2. For `#[cfg(all(desktop, debug_assertions))]`, configure the log plugin targets. To keep the top-level plugin order (before `.setup`), resolve the dev log dir before `tauri::Builder::default()` using the same OS convention Tauri uses for `app_data_dir()`:
   - Windows: `std::env::var_os("APPDATA")` → `<APPDATA>/com.mglaroute.client/dev/logs`
   - Linux: `std::env::var_os("XDG_DATA_HOME")` → `<XDG_DATA_HOME>/com.mglaroute.client/dev/logs` else `HOME/.local/share/com.mglaroute.client/dev/logs`
   - Derive from `tauri.conf.json` `identifier` (`com.mglaroute.client`) via `env!("CARGO_PKG_NAME")`? No — use `include_str!("../tauri.conf.json")` parsed with `serde_json` in a small helper `dev_log_dir_from_env()` that returns `Option<PathBuf>`; if env lookup fails, fall back to registering the log plugin in setup with `app.path().app_data_dir()` (single source of truth). Prefer **setup-time registration** for dev with explicit `attach_console` check if top-level derivation cannot be made exact; record the chosen method in code comment and verify frontend log commands in dev smoke.
3. Inside `.setup(move |app| ...)`:
```rust
let prod_dir = app.path().app_data_dir()...;
#[cfg(all(desktop, debug_assertions))]
let dir = {
    let dev_dir = dev_data::dev_data_dir(&prod_dir);
    std::fs::create_dir_all(dev_data::dev_log_dir(&dev_dir))?;
    if dev_data::should_seed_from_prod() {
        if let Err(error) = dev_data::seed_dev_db(&prod_dir.join("client.db"), &dev_dir.join("client.db")) {
            crate::logging::warn_code("dev_seed_db", crate::logging::io_code(&error.io_or_sqlite()));
        }
    }
    dev_dir
};
#[cfg(not(all(desktop, debug_assertions)))]
let dir = prod_dir;
```
On mobile `asset_dir` must use `prod_dir.join("binaries")` (change `dir.join("binaries")` → `prod_dir.join("binaries")` in the `#[cfg(mobile)]` branch).

- [ ] **Step 4: Run tests, Rust check, and release cfg check**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml --release`
Run: `pnpm test`
Expected: PASS.
Run `cargo check` for the four Android targets via `pnpm ...` or direct rustup targets if available; at minimum ensure `#[cfg(mobile)]` branch uses `prod_dir`.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/lib.rs
git commit -m "feat(dev): isolate dev data dir and logs from production"
```

## Manual Verification (operator)

- Note production `%APPDATA%\com.mglaroute.client\client.db` checksum/mtime and log path.
- Run `pnpm dev:win`; dev UI shows production servers/settings; mutate data in dev; verify prod DB checksum unchanged and dev `%APPDATA%\com.mglaroute.client\dev\client.db` contains the change.
- Restart dev: dev DB resets to prod copy. With `MGLAROUTE_DEV_KEEP_DB=1`: dev DB retains mutations.
- Verify dev logs go to `<app_data_dir>/dev/logs/mglaroute.log` and production `logs/mglaroute.log` is untouched.
- Run dev while production app is running: dev starts, seeded copy valid, prod unaffected.
- Release build smoke unchanged (uses `app_data_dir/client.db` and production log path).
