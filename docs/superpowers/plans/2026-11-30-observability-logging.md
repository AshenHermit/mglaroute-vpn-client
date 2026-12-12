# Observability Logging Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

> **Superseded (2026-12-12):** `update_install` no longer tears down or
> reconnects the VPN, so the `update_reconnect` warn site below is removed. See
> `specs/2026-11-26-release-updater-design.md` → "Connection-preserving install
> and mobile check revisions".

**Goal:** Make silent client failures diagnosable via a rotating local log file with levels, code-only warnings at every swallowed error, staged updater failures, and frontend crash capture — with no URLs, credentials, raw configs or native error text at info/warn/error.

**Architecture:** Register `tauri-plugin-log` in the Tauri builder; add a small Rust `logging` module exposing a stable `CommandError -> snake_case code` map and warn/debug helpers. Classify errors at the point where typed errors still exist, before conversion to secret-free `CommandError`. Frontend installs `window.onerror`/`unhandledrejection` and an ErrorBoundary, forwarding sanitized summaries through `@tauri-apps/plugin-log`. Server/Sentry upload stays out of scope.

**Tech Stack:** Tauri 2, Rust 1.90, `tauri-plugin-log` 2, `log` crate, `@tauri-apps/plugin-log` 2, React 18, TypeScript strict, vitest 3 + jsdom.

**Spec:** `docs/superpowers/specs/2026-11-30-observability-logging-design.md`

## Global Constraints

- Status of spec: accepted; server/Sentry explicitly out of scope.
- Default release log level: `info` plus warn/error; `debug` only when `MGLAROUTE_LOG=debug` is set or in dev builds.
- Raw error text only at `debug` level and only for secret-free typed errors; never for reqwest or updater error text.
- Never log URLs, credentials, subscription bodies, raw/generated config, updater error text, token-bearing messages, probe payloads or links.
- Do not change `CommandError` variants or `SAFE_CODES` in `apps/desktop/src/lib/invoke.ts`.
- `update_check` still returns `None` on failure; `update_install` still returns `CommandError::Update`.
- Rotation and file location: plugin defaults; no explicit max size/count.
- Updater codes: generic `check_failed` / `install_failed` / `no_update`; HTTP status suffix only if available from a typed field, never by parsing text.
- Frontend crash log: sanitized summary plus first 1–3 sanitized stack frames; no URLs, query strings or file paths.
- Rust tests run single-threaded: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'`, append `-- --test-threads=1`.
- `pnpm test` and `cargo test` must stay green; GitHub Actions is authoritative check.

## Review Focus

- **Subscription URL with token in a fetch error** — must produce `code=fetch` / `fetch_failed` only, never the URL. Test: Task 3 `last_error` test asserts no `"https"` in the stored code.
- **Updater 403/429 or signature failure** — must be distinguishable by a generic stage/status code, not silence, and must not leak native error text. Test: Task 5 updater classification tests assert stage strings and absence of raw text.
- **Cleanup failure during tray Exit / updater install** — must be warn-logged and still not block exit. Test: Task 4 `lifecycle.rs` source-inspection test requires a log call and absence of propagation.
- **JS unhandled rejection carrying a URL or absolute Windows path** — must be sanitized before logging. Test: Task 6 frontend test asserts URL and `C:\` removed and a stack frame kept.
- **Debug env accidentally exposing secrets** — debug raw text must be used only on secret-free typed errors. Test: Task 2 code map test plus Task 4/5 assertions that reqwest/updater raw errors are never passed to the debug helper.

---

### Task 1: Plugin wiring and log seam

**Files:**
- Modify: `apps/desktop/src-tauri/Cargo.toml` (deps)
- Modify: `apps/desktop/src-tauri/tauri.conf.json` (plugins.log)
- Modify: `apps/desktop/src-tauri/capabilities/default.json` (log permission)
- Modify: `apps/desktop/src-tauri/src/lib.rs` (plugin registration, module)
- Create: `apps/desktop/src-tauri/src/logging.rs`

**Interfaces:**
- Consumes: Tauri 2 builder, `log` crate.
- Produces: `mglaroute_client_lib::logging::{error_code, warn_code, debug_error}`; `CommandError::code()`; plugin registered in setup before any `log::*` call.

- [ ] **Step 1: Add Rust dependency**

Edit `apps/desktop/src-tauri/Cargo.toml` under `[dependencies]`:
`tauri-plugin-log = "2"`, `log = "0.4"`.
Run `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` with the test TAURI_CONFIG override; confirm lockfile updates and no compile error.

- [ ] **Step 2: Configure plugin and capability**

Add a `plugins.log` object to `tauri.conf.json` using plugin defaults (no custom rotation values). Add `log:default` to `capabilities/default.json` `permissions`.

- [ ] **Step 3: Write failing Rust test for code mapping**

In `src/logging.rs` add `#[cfg(test)]` test `all_command_error_codes_are_stable_and_secret_free` asserting each `CommandError` variant maps to a fixed snake_case string (`connection_busy`, `probe_busy`, `mutation_busy`, `not_found`, `invalid_input`, `storage`, `fetch`, `core`, `port_in_use`, `proxy`, `probe`, `unsupported`, `update_busy`, `update`) and none contains `"://"` or `"failed to"`.

- [ ] **Step 4: Run test to verify it fails**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml logging::tests::all_command_error_codes_are_stable_and_secret_free -- --test-threads=1` with TAURI_CONFIG override. Expected: FAIL, missing function/module.

- [ ] **Step 5: Implement logging module**

Implement:
`pub(crate) fn error_code(error: &crate::commands::CommandError) -> &'static str` — delegate to `CommandError::code()`.
`pub(crate) fn warn_code(operation: &str, code: &str)` — `warn!(target: "mglaroute", op = operation, code = code, "operation failed")`.
`pub(crate) fn debug_error(operation: &str, error: &impl std::fmt::Display)` — `debug!(target: "mglaroute", op = operation, error = %error, "operation failed (debug)")`. Document that callers must pass only secret-free typed errors.
Add `pub(crate) fn code(&self) -> &'static str` to `commands::CommandError` matching the 14 variants above.

- [ ] **Step 6: Register plugin in `run()`**

In `lib.rs`, add `pub mod logging;` and register `tauri_plugin_log::Builder::default().build()` in the Tauri builder chain **before** `setup` runs any logging call. Replace `trace_startup_phase`'s `eprintln!` with `log::debug!` using the same fixed `startup_phase_line` string; keep the existing test passing unchanged.

- [ ] **Step 7: Run test to verify it passes**

Run the Step 4 command. Expected: PASS. Then `cargo check` to confirm plugin registration compiles.

- [ ] **Step 8: Commit**

`git add apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/Cargo.lock apps/desktop/src-tauri/tauri.conf.json apps/desktop/src-tauri/capabilities/default.json apps/desktop/src-tauri/src/lib.rs apps/desktop/src-tauri/src/logging.rs apps/desktop/src-tauri/src/commands/mod.rs && git commit -m "feat: wire tauri-plugin-log and add secret-free log code seam"`

---

### Task 2: Background loops and lifecycle cleanup warnings

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:467,495,534,557`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs:269,358`
- Modify: `apps/desktop/src-tauri/src/commands/subscription.rs:178`
- Modify: `apps/desktop/src-tauri/src/commands/update.rs:83`
- Modify: `apps/desktop/src-tauri/src/lib.rs:114`
- Modify: `apps/desktop/src-tauri/src/state.rs:74`
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs:115,203-206`

**Interfaces:**
- Consumes: `logging::{warn_code, debug_error, error_code}`, `CommandError::code()` from Task 1.
- Produces: all swallowed fallible operations emit `warn_code(op, code)`; cleanup still does not propagate errors.

- [ ] **Step 1: Write failing source-inspection test for cleanup logging**

In `lifecycle.rs` replace the assertion at lines 203-206 with: cleanup body must contain `warn_code` and must not contain `return Err` or `?` outside the log call. Keep the existing test name `update_cleanup_helper_disconnects_before_terminal_action` and the `disconnect_impl` assertion.

- [ ] **Step 2: Run test to verify it fails**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml lifecycle::tests::update_cleanup_helper_disconnects_before_terminal_action -- --test-threads=1` with TAURI_CONFIG override. Expected: FAIL.

- [ ] **Step 3: Replace swallowed errors with warn calls**

At each listed line, keep the operation's control flow exactly as-is and add `warn_code("<operation>", <code>)` where code comes from the typed error:
- `commands/mod.rs:467` → `warn_code("proxy_restore_after_core_exit", "proxy")`.
- `commands/mod.rs:495` (`remove_config`) → `warn_code("remove_config", "<io ErrorKind code>")`; use `error.kind()` formatting, no path.
- `commands/mod.rs:534` → `warn_code("subscription_refetch", logging::error_code(&error))`.
- `commands/mod.rs:557` → `warn_code("auto_test", logging::error_code(&error))`.
- `commands/probe.rs:269` → `warn_code("switch_if_current_missing", logging::error_code(&error))`.
- `commands/probe.rs:358` → `warn_code("apply_reconnect", logging::error_code(&error))`.
- `commands/subscription.rs:178` → `warn_code("subscription_add_refresh", logging::error_code(&error))`.
- `commands/update.rs:83` → `warn_code("update_reconnect", logging::error_code(&error))`.
- `lib.rs:114` → `warn_code("reap_orphans", "<io ErrorKind code>")`, no config path or PID.
- `state.rs:74` → `warn_code("event_emit", "<event name>")` with the fixed literal event name only, never payload.
- `lifecycle.rs:115` → `warn_code("shutdown_cleanup", logging::error_code(&error))`; continue to exit after the warning.
Do not add `debug_error` at any of these sites when the underlying error is reqwest/updater text.

- [ ] **Step 4: Extend warnings to low-level cleanup paths**

In `core/job.rs:186-187,214`, `core/supervisor.rs:105-106,144-145`, `probe/temp.rs:36-37`, `probe/mod.rs:56`, add `warn_code("<operation>", "<io ErrorKind code>")` with operation names `sidecar_remove`, `hidden_console_apply`, `core_kill`, `core_wait`, `probe_temp_remove`, `probe_response_write`. Do not log PIDs, config paths or response bodies. Leave `probe/cycle.rs:709,853` and `platform/proxy_windows.rs:114,144` unchanged.

- [ ] **Step 5: Run tests to verify pass**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with TAURI_CONFIG override. Expected: PASS, including lifecycle test.

- [ ] **Step 6: Commit**

`git add apps/desktop/src-tauri/src && git commit -m "feat: warn-log every swallowed background failure by code"`

---

### Task 3: Subscription last_error as a stable code

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/subscription.rs:140-154`
- Test: `apps/desktop/src-tauri/src/commands/subscription.rs` test module (existing or new `#[cfg(test)]`)

**Interfaces:**
- Consumes: `CommandError::code()` from Task 1.
- Produces: `refresh_impl` stores `sub.last_error = Some(code)` derived from the actual `CommandError`, never a constant sentence.

- [ ] **Step 1: Write failing test**

Add `#[tokio::test] async fn refresh_impl_stores_error_code_without_url()` using an in-memory DB with one subscription whose URL contains `https://user:token@example.test/sub`. Force a `CommandError::Fetch` path (existing test helper or a failing client injection). Assert `last_error == Some("fetch")` and that it does not contain `"https"`, `"token"`, or `"refresh failed"`.

- [ ] **Step 2: Run test to verify it fails**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml commands::subscription::tests::refresh_impl_stores_error_code_without_url -- --test-threads=1` with TAURI_CONFIG override. Expected: FAIL on current constant.

- [ ] **Step 3: Implement code storage**

In `refresh_impl`, replace `sub.last_error = Some("refresh failed".to_string())` with `Some(logging::error_code(&outcome.unwrap_err()).to_string())` computed from the error before returning, without consuming it twice. Keep status `"error"` and the existing `Result` return.

- [ ] **Step 4: Run test to verify it passes**

Run Step 2 command. Expected: PASS.

- [ ] **Step 5: Commit**

`git add apps/desktop/src-tauri/src/commands/subscription.rs && git commit -m "fix: store stable error code in subscription last_error"`

---

### Task 4: Updater staged logging

**Files:**
- Modify: `apps/desktop/src-tauri/src/update/desktop.rs`
- Modify: `apps/desktop/src-tauri/src/commands/update.rs`
- Test: `apps/desktop/src-tauri/src/update/desktop.rs` `#[cfg(test)]` module (new)

**Interfaces:**
- Consumes: `logging::{warn_code, debug_error}` from Task 1; typed `tauri_plugin_updater::Error` before collapse.
- Produces: `classify_check_error(error)` and `classify_install_error(error)` returning `&'static str` stage codes; `check` and `install` log stages while keeping `None` / `Err(())` results.

- [ ] **Step 1: Write failing classifier tests**

Add tests asserting:
- `classify_check_error` for an init failure → `"check_init_failed"`; for a check failure without a typed status → `"check_failed"`; for a typed HTTP 403/429 → `"check_failed_status_403"` / `"check_failed_status_429"`; for a typed signature error → `"check_failed"` (generic, no plugin-internal variant names).
- `classify_install_error` → `"install_failed"` for errors, `"no_update"` for the absent-update case (handled in `install`).
- No classifier returns a string containing `"http://"`, `"https://"`, or the raw error text.

- [ ] **Step 2: Run test to verify it fails**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml update::desktop::tests::classify -- --test-threads=1` with TAURI_CONFIG override. Expected: FAIL.

- [ ] **Step 3: Implement classifiers and staged logging**

Implement the two classifiers in `update/desktop.rs`. Inspect the actual `tauri_plugin_updater` error type in the resolved crate source; read only typed status/signature fields, never `Display` text at warn/error. In `check`, log `warn_code("update_check", stage)` on failure and `info!(target: "mglaroute", op = "update_check", stage = "no_update", "no update announced")` for `None`. In `install`, log `warn_code("update_install", stage)` at init/check/download/install failures and `info!` for the `Done` progress phase. In `commands/update.rs`, add `warn_code("update_install", "update")` before returning `CommandError::Update`. Never call `debug_error` with updater error text.

- [ ] **Step 4: Run tests to verify pass**

Run Step 2 command, then `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with TAURI_CONFIG override. Expected: PASS.

- [ ] **Step 5: Commit**

`git add apps/desktop/src-tauri/src/update/desktop.rs apps/desktop/src-tauri/src/commands/update.rs && git commit -m "feat: log updater failure stages without native error text"`

---

### Task 5: Frontend crash capture

**Files:**
- Add dep: `apps/desktop/package.json` (`@tauri-apps/plugin-log` ^2)
- Create: `apps/desktop/src/lib/frontend-log.ts`
- Create: `apps/desktop/src/lib/frontend-log.test.ts`
- Create: `apps/desktop/src/components/frontend-error-boundary.tsx`
- Modify: `apps/desktop/src/main.tsx`
- Modify: `apps/desktop/src-tauri/capabilities/default.json` (already has `log:default` from Task 1 — verify, do not duplicate)

**Interfaces:**
- Consumes: `@tauri-apps/plugin-log` `warn`/`error`; `CommandInvocationError` from `src/lib/invoke.ts` (whitelist unchanged).
- Produces: `installFrontendErrorLogging(): void`, `sanitizeFrontendError(value: unknown): string`, `FrontendErrorBoundary` React component.

- [ ] **Step 1: Write failing frontend test**

Add tests for `sanitizeFrontendError`:
- input `new Error("failed https://user:secret@example.test/sub?q=1 at C:\\Users\\x\\app.js")` → output contains no `"https://"`, `"secret"`, `"C:\\"` or `"?q=1"`.
- input with a stack of 5 frames → output keeps at most 3 frames.
- input `new CommandInvocationError("probe_run", "probe_busy")` → output contains `"probe_run"` and `"probe_busy"`.
Add an `installFrontendErrorLogging` test that dispatches `window.onerror` and an `unhandledrejection` with a URL, and asserts the plugin `error` mock received sanitized text.

- [ ] **Step 2: Run test to verify it fails**

Run `pnpm vitest run apps/desktop/src/lib/frontend-log.test.ts` (or the workspace-filtered equivalent). Expected: FAIL, module missing.

- [ ] **Step 3: Implement sanitizer and listeners**

Implement `sanitizeFrontendError`: build a summary from `CommandInvocationError.command`/`.code` when available, else `error.name` + first message line; remove URL-like substrings, query strings and absolute paths; keep first 1–3 sanitized stack frames. Implement `installFrontendErrorLogging` registering `window.onerror` and `window.addEventListener("unhandledrejection", ...)`, both calling plugin `error(sanitizeFrontendError(...))`. Idempotent guard so StrictMode double-invoke does not register twice.

- [ ] **Step 4: Implement ErrorBoundary and wire main**

Create `FrontendErrorBoundary` class component with `componentDidCatch(error, info)` calling `error(sanitizeFrontendError(error))` and rendering a minimal fallback with no error text. Call `installFrontendErrorLogging()` at module scope in `main.tsx` and wrap `<App />` in `<FrontendErrorBoundary>` inside `<React.StrictMode>`.

- [ ] **Step 5: Run tests to verify pass**

Run the Step 2 command, then `pnpm test`. Expected: PASS, including existing `App.test.tsx` and `main`-related tests. Verify `SAFE_CODES` file unchanged via `git diff -- apps/desktop/src/lib/invoke.ts` (must be empty).

- [ ] **Step 6: Commit**

`git add apps/desktop/package.json pnpm-lock.yaml apps/desktop/src/lib/frontend-log.ts apps/desktop/src/lib/frontend-log.test.ts apps/desktop/src/components/frontend-error-boundary.tsx apps/desktop/src/main.tsx && git commit -m "feat: capture frontend errors into sanitized Tauri logs"`

---

### Task 6: Full verification and documentation

**Files:**
- Modify: `AGENTS.md` (verification note)
- Create: `docs/e2e-checklist.md` line (append manual log smoke)

**Interfaces:**
- Consumes: all prior tasks.
- Produces: green suites and documented manual smoke path.

- [ ] **Step 1: Run JS suite**

Run `pnpm test`. Expected: exit 0. Pre-existing "Cannot switch to pnpm@9" and zod warnings are acceptable.

- [ ] **Step 2: Run Rust suite**

Run with TAURI_CONFIG override:
`$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: exit 0.

- [ ] **Step 3: Document manual smoke**

Append to `docs/e2e-checklist.md`: import a subscription with a bad URL, confirm `logs/app.log` contains a warn with `code=fetch`/`fetch_failed` and no URL/token; trigger a frontend error and confirm a sanitized log line; note no custom rotation size to assert. Add one AGENTS.md verification line for `MGLAROUTE_LOG=debug` and the log file location.

- [ ] **Step 4: Commit**

`git add AGENTS.md docs/e2e-checklist.md && git commit -m "docs: document logging verification and manual smoke"`

---

## Self-Review Notes

- Spec coverage: plugin/rotation/levels (T1), eprintln replacement (T1), all `let _ =` sites (T2), `last_error` (T3), updater stages (T4), frontend capture (T5), lifecycle test change (T2), verification (T6). Server/Sentry deliberately absent.
- Type consistency: `logging::error_code`, `warn_code`, `debug_error`, `CommandError::code()` defined in T1 and used by T2–T4; `sanitizeFrontendError` / `installFrontendErrorLogging` defined and tested in T5.
- Review Focus covered: URL/token (T3 test), updater (T4 tests), cleanup (T2 lifecycle test), frontend path/URL (T5 test), debug secret leak (T1/T2/T4 constraints).
