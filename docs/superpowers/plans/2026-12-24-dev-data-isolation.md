# Dev Data Isolation (desktop debug)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Desktop dev builds start against an isolated dev data directory (already implemented by `dev_context()` in `636ae35`) seeded on every launch with a consistent copy of the current production `client.db`, isolate `proxy_previous.json`, and write dev logs to a separate dev log directory. Release and mobile behavior unchanged; dev must run alongside the production app.

**Architecture:** Keep the committed `dev_context()` override (`$LOCALDATA/com.mglaroute.client.dev` + `/logs`) for dev dirs and dev log isolation — it already redirects `app_data_dir()` and `app_log_dir()` before any plugin setup, so no custom log plugin registration is needed. Add `dev_data.rs` with `prod_data_dir()` resolving the un-overridden OS data dir (`dirs::data_dir()` on desktop; Windows `%APPDATA%`, Linux `$XDG_DATA_HOME`) plus the `com.mglaroute.client` bundle identifier from `tauri.conf.json`, and `seed_dev_db()` using `rusqlite` backup API (`Backup::new(&source, &mut dest).run_to_completion(...)`) on a read-only source connection — consistent even while the production app is running with WAL. Seed inside `.setup(...)` before `commands::bootstrap(&dir, ...)` using `prod_data_dir().join("client.db")` → `dir.join("client.db")`, with `MGLAROUTE_DEV_KEEP_DB=1` opt-out and safe-code fallback on any error. Never open prod DB for write.

## Global Constraints

- Desktop dev only (`cfg(all(desktop, debug_assertions))`); release and mobile use existing `app_data_dir()` and production log dir verbatim.
- Default behavior: overwrite dev DB from prod on every dev launch. Env opt-out `MGLAROUTE_DEV_KEEP_DB=1` preserves existing dev DB (documented).
- Production DB is opened **read-only** (`OpenFlags::SQLITE_OPEN_READ_ONLY`) and only for backup; never written by dev code. Never delete or modify prod `client.db`, `-wal`, `-shm` or `proxy_previous.json`.
- Consistent snapshot while prod is running: `rusqlite::backup::Backup::new(&source, &dest)?.run_to_completion(...)`, not plain file copy. Remove stale dev `client.db`, `client.db-wal`, `client.db-shm` before seeding (only when seeding).
- If prod DB is missing, leave/create dev DB and let `bootstrap` run migrations/defaults. If prod DB exists but is locked exclusively, log safe code via `logging::warn_code("dev_seed_db", ...)` and fall back to existing dev DB (or empty → bootstrap defaults), never crash dev startup.
- All log output stays secret-free: warn/error only codes, no paths or DB contents.

## File Structure

- Create: `apps/desktop/src-tauri/src/dev_data.rs` — `prod_data_dir()`, `seed_dev_db()`, `should_seed_from_prod()`. Pure helpers + unit tests with temp dirs (`std::env::temp_dir()` + unique suffix, no `tempfile` dep).
- Modify: `apps/desktop/src-tauri/Cargo.toml` — add `"backup"` to `rusqlite` features.
- Modify: `apps/desktop/src-tauri/src/lib.rs` (`mod dev_data;`, seeding in `.setup(...)` + source-level guard tests).
- `dev_context()` stays unchanged: dev logs already go to `$LOCALDATA/com.mglaroute.client.dev/logs`.

### Review Focus

- **Log isolation:** `dev_context()` overrides `app_directories_override` before `Builder::build()`, so the default `tauri_plugin_log` target (`TargetKind::LogDir`) resolves to the dev log dir; no custom log plugin setup needed.
- **Prod path resolution:** `app_data_dir()` is overridden in dev, so prod path must be computed from `dirs::data_dir().join(<identifier>)` with identifier read from `tauri.conf.json` (not hardcoded).
- **rusqlite backup:** `Backup::new(&source, &dest)` requires `dest` opened with `SQLITE_OPEN_READ_WRITE | SQLITE_OPEN_CREATE`; `run_to_completion(100, Duration::from_millis(10), |_| true)` returns `Result<Result<(), rusqlite::Error>, rusqlite::Error>`. Feature `"backup"` must be enabled on `rusqlite`.
- **WAL cleanup:** delete dev `-wal`/`-shm` before backup so no stale sidecar corrupts the new DB. Use `std::fs::remove_file` ignoring `NotFound`.
- **Ordering:** open source **before** removing dev files so a missing/locked prod DB does not destroy existing dev DB.

---

### Task 1: Add `dev_data` module with pure helpers and tested DB seeding

**Files:**
- Create: `apps/desktop/src-tauri/src/dev_data.rs`
- Modify: `apps/desktop/src-tauri/Cargo.toml` (`rusqlite` features)
- Modify: `apps/desktop/src-tauri/src/lib.rs` (`mod dev_data;`)

**Interfaces:**
- `pub(crate) fn prod_data_dir() -> Option<PathBuf>` — OS data dir + bundle identifier (`com.mglaroute.client`).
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

Tests using `std::env::temp_dir()` + unique suffix (no `tempfile` in Cargo.toml):
- `seed_copies_rows_and_leaves_prod_unchanged`: prod DB with a row, seed, check byte-identical prod DB and copied row in dev.
- `seed_overwrites_stale_dev_db_and_cleans_wal_shm`: stale dev DB with different table + `-wal`/`-shm` files; after seed, only prod schema/rows remain and sidecars are gone.
- `seed_missing_prod_db_is_noop`: nonexistent prod path ⇒ `Ok(())` without creating dev DB.
- `seed_copies_wal_committed_transaction`: prod DB in WAL mode with a committed transaction not checkpointed; backup copies it (plain file copy would fail).
- `prod_data_dir_uses_bundle_identifier`: identifier from `tauri.conf.json` and check path suffix.

- [ ] **Step 3: Run tests to verify they fail**

`$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml dev_data -- --test-threads=1`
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

impl SeedError {
    pub(crate) fn safe_code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "sqlite_backup_failed",
            Self::Io(e) => crate::logging::io_code(e),
        }
    }
}

pub(crate) fn prod_data_dir() -> Option<PathBuf> {
    let identifier = serde_json::from_str::<serde_json::Value>(include_str!("../tauri.conf.json"))
        .ok()?
        .get("identifier")?
        .as_str()?
        .to_string();
    let base = dirs::data_dir()?;
    Some(base.join(identifier))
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
`dirs = "7"` is added under the desktop-only target dependencies (already in `Cargo.lock` via Tauri).

- [ ] **Step 5: Run tests to verify they pass**

`$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml dev_data -- --test-threads=1`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/src/dev_data.rs apps/desktop/src-tauri/src/lib.rs Cargo.lock
git commit -m "feat(dev): add isolated dev DB seeding helper"
```

---

### Task 2: Wire dev DB seeding into `lib.rs` setup

**Files:**
- Modify: `apps/desktop/src-tauri/src/lib.rs` (`.setup(...)` + tests)

**Interfaces:**
- `dev_data::prod_data_dir() -> Option<PathBuf>` — OS data dir + bundle identifier (`com.mglaroute.client`), independent of `app_directories_override`.
- `dev_data::seed_dev_db(prod_db_path, dev_db_path) -> Result<(), SeedError>` — read-only backup from prod to dev.
- `dev_data::should_seed_from_prod() -> bool` — false when `MGLAROUTE_DEV_KEEP_DB=1`, true otherwise.
- `dev_context()` remains unchanged: dev dirs and dev logs are already isolated before any plugin setup.

- [ ] **Step 1: Write failing source-level test in `lib.rs` tests**

Assert `lib.rs` calls `dev_data::prod_data_dir()`, `dev_data::should_seed_from_prod()` and `dev_data::seed_dev_db(...)` before `commands::bootstrap(&dir, ...)` under `#[cfg(all(desktop, debug_assertions))]`, keeps `dev_context()` and all five `dirs.<field> = Some` overrides, and logs seeding failures via `warn_code("dev_seed_db", ...)`.

- [ ] **Step 2: Run test to verify it fails**

`$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml seed_dev_db -- --test-threads=1`
Expected: FAIL.

- [ ] **Step 3: Implement seeding in `.setup(...)`**

Right after resolving `dir = app.path().app_data_dir()` (which is the dev dir in desktop debug builds):
```rust
#[cfg(all(desktop, debug_assertions))]
{
    if dev_data::should_seed_from_prod() {
        if let Some(prod_dir) = dev_data::prod_data_dir() {
            if let Err(error) = dev_data::seed_dev_db(
                &prod_dir.join("client.db"),
                &dir.join("client.db"),
            ) {
                crate::logging::warn_code("dev_seed_db", error.safe_code());
            }
        }
    }
}
```
`dev_context()` is untouched; dev logs still go to `%LOCALDATA%/com.mglaroute.client.dev/logs/mglaroute.log`. Release/mobile builds compile out the entire seeding block.

- [ ] **Step 4: Run tests, Rust check, and release cfg check**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml --release`
Run: `pnpm test`
Expected: PASS.
Run four Android `cargo check` targets; `#[cfg(all(desktop, debug_assertions))]` excludes mobile.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/lib.rs
git commit -m "feat(dev): seed isolated dev DB from production on launch"
```

## Manual Verification (operator)

- Production DB is `%APPDATA%\com.mglaroute.client\client.db` on Windows (`$XDG_DATA_HOME/com.mglaroute.client/client.db` on Linux); production logs are `%LOCALDATA%\com.mglaroute.client\logs\mglaroute.log`.
- Note production `client.db` checksum/mtime; run `pnpm dev:win`; dev UI shows production servers/settings; mutate data in dev; verify prod DB checksum unchanged and dev `%LOCALDATA%\com.mglaroute.client.dev\client.db` contains the change.
- Restart dev: dev DB resets to prod copy. With `MGLAROUTE_DEV_KEEP_DB=1`: dev DB retains mutations.
- Verify dev logs go to `%LOCALDATA%\com.mglaroute.client.dev\logs\mglaroute.log` and production `logs/mglaroute.log` is untouched.
- Run dev while production app is running: dev starts, seeded copy valid, prod unaffected.
- Release build smoke unchanged (uses `app_data_dir/client.db` and production log path).
