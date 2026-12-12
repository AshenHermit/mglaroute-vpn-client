# Observability logging design

Status: accepted

> **Superseded (2026-12-12):** the `update_reconnect` warn site below is gone;
> updater install keeps the live connection. See
> `2026-11-26-release-updater-design.md` → "Connection-preserving install and
> mobile check revisions".

## Intent

Make silent failures diagnosable from a released GUI build. Today there is no
log file, no rotation, no levels; two `eprintln!` calls write to a GUI process
stderr that nobody can read; many background failures are discarded with
`let _ = ...`; subscription errors collapse to the constant `"refresh failed"`;
the updater is fully silent; the frontend has no crash capture; and no channel
reports mass failure.

This pass adds **local, secret-safe diagnostics**. Sending logs to a server or
Sentry is explicitly out of scope for this pass.

## Goals

- Persistent log file with rotation and error/warn/info/debug levels via
  `tauri-plugin-log`, enabled in the Tauri app setup.
- Replace the two `eprintln!` sites with plugin logging.
- Every deliberate `let _ =` on a fallible background operation logs a warning
  keyed by an error **code**, operation and stage — never by raw error text.
- `subscription.last_error` becomes a stable, secret-free failure code instead
  of the constant `"refresh failed"`.
- Updater check/install failures are logged by stage (`check_failed`,
  `signature_invalid`, `http_403`, `http_429`, `no_update`), while the
  frontend-visible result (`None` / `CommandError::Update`) stays unchanged.
- Frontend crash capture: `window.onerror`, `unhandledrejection` and a React
  `ErrorBoundary` forward safe representations through `@tauri-apps/plugin-log`.
- Update `lifecycle.rs` test that currently forbids logging cleanup failure.

## Non-goals

- No server upload, Sentry/DSN, consent flow or network telemetry.
- No change to the frontend `SAFE_CODES` whitelist in `src/lib/invoke.ts`, nor
  to the Rust `CommandError` variants exposed to the frontend.
- No URLs, credentials, subscription bodies, raw config, updater error text or
  token-bearing reqwest messages in log output at info/warn/error levels.
- No new Tauri commands for the log surface; no UI for reading logs.
- No TUN, proxy or reconnect behaviour changes.
- No logging of successful per-server probe payloads (could contain links).

## Constraints

- Existing code comment policy: "No URL, credential, raw config or generated
  config is logged" (`commands/mod.rs`). Keep it.
- GUI children use `CREATE_NO_WINDOW`; stderr is not a usable channel.
- `CommandError` loses underlying error text on purpose: reqwest errors can
  echo a subscription URL with its token. Logging must classify errors before
  conversion, at the point where the typed error is still available.
- `state.rs` has a process-global `EVENT_SINK`; Rust tests run single-threaded.
- `plugin-log` needs a capability permission for the JS bridge, and the
  Rust plugin must be registered before any `log::*` call in `setup`.

## Approaches

### A. `tauri-plugin-log` + typed code classification (chosen)

Register `tauri-plugin-log` with file rotation in `run()`. Add a small internal
helper in Rust that maps typed errors to `(operation, code, stage)` and logs
`warn!`/`error!`. Write raw error text only under `debug!`, gated by
`MGLAROUTE_LOG=debug` (or dev default). Add JS crash capture via the plugin's
JS API with a sanitizer that strips URLs and stack paths down to a safe summary.

- Pros: uses the platform-standard plugin, rotation and levels out of the box;
  keeps secrets out while preserving cause categories; no new command surface.
- Cons: requires touching several call sites and one test; needs a capability
  entry for the JS bridge.

### B. Custom file logger

Hand-rolled rotating writer in Rust.

- Pros: no new dependency.
- Cons: reimplements rotation, level filtering and JS bridge; more code and
  more risk than the plugin already provided by Tauri v2. Rejected.

### C. A + server/Sentry aggregation

Also ship logs to an external collector.

- Pros: mass failures visible without user action.
- Cons: needs an endpoint, key, consent/offline policy and privacy review.
  Deferred by the operator. Rejected for this pass.

## Decisions

### Rust logging seam

- Add `src/logging.rs` (module in `lib.rs`) with:
  - `pub(crate) fn init_log(app: &tauri::AppHandle)` — no-op wrapper is not
    needed; plugin registration happens in `run()` before `bootstrap`.
  - Empty typed classification is done at call sites; the helper only formats
    safe messages `warn!(target: "mglaroute", "{op} failed code={code}")`.
  - `pub(crate) fn debug_error(op: &str, error: &impl Display)` writes raw text
    only at `debug` level and must be called only where the error is known to be
    secret-free (typed `CommandError`, `io::ErrorKind`, proxy variant). For
    reqwest/updater errors, log the classified code only, never `Display`.
- Default level: `info` in release, `debug` when `MGLAROUTE_LOG=debug` is set or
  in dev builds. Use `tauri_plugin_log::Builder` with a `File` target and level
  from env.
- File location: plugin default app-log directory. Rotation parameters: plugin
  defaults, no explicit max size/count. The manual smoke test must not assume a
  custom small size.

### Call-site coverage

- `lib.rs:78` startup trace → `debug!` with the same fixed line; env-gated
  stderr output may be replaced entirely by the plugin.
- `lib.rs:114` `reap_orphans` → `warn!` with `io::ErrorKind`/code.
- `commands/mod.rs:467` proxy restore after core exit → `warn! code=Proxy`.
- `commands/mod.rs:495` `remove_config` → `warn!` on `io::Error` (code only).
- `commands/mod.rs:534` refetch loop → `warn! op=subscription_refresh code=<CommandError>`.
- `commands/mod.rs:557` auto-test loop → `warn! op=probe_run code=<CommandError>`.
- `commands/probe.rs:269` emergency switch → `warn! op=switch_if_current_missing code=<CommandError>`.
- `commands/probe.rs:358` apply_reconnect → `warn! op=apply_reconnect code=<CommandError>`.
- `commands/subscription.rs:178` add → `warn! op=subscription_add_refresh code=<CommandError>`.
- `commands/update.rs:83` reconnect after failed install → `warn! op=update_reconnect code=<CommandError>`.
- `lifecycle.rs:115` cleanup → log `disconnect_impl` failure by code, still
  continue to exit. Update the test at `lifecycle.rs:203-206` to require a
  logging call instead of forbidding it.
- `state.rs:74` event emit failure → `warn! op=event_emit event=<name>` (name is
  a fixed literal, never payload).
- `core/job.rs:186-187,214`, `core/supervisor.rs:105-106,144-145`,
  `probe/temp.rs:36-37` → `warn!` with operation + `io::ErrorKind` code only.
- `probe/mod.rs:56` write response error → `warn!` code only (no response body).
- `probe/cycle.rs:709,853` and `platform/proxy_windows.rs:114,144` are control
  flow / unused-variable patterns, not swallowed failures: leave unchanged.

### Subscription `last_error`

`refresh_impl` sets a short stable code derived from `CommandError` (e.g.
`"fetch_failed"`, `"storage_failure"`, `"not_found"`) via a shared `code()`
helper. No URL, no reqwest text. Existing `import.rs` test with `"boom"` is a
test fixture and may remain, but production must never write raw text.

### Updater

- `update/desktop.rs`: classify failures before collapsing to `None`/`Err(())`:
  - `app.updater()` failure → `stage=init`
  - `check()` failure → `check_failed` by default; add an HTTP status suffix
    (e.g. `check_failed_status_403`) only when the status is available from a
    typed field of the updater error. Do not parse raw error text and do not
    hard-code plugin-internal variant names (`signature_invalid`, etc.) — those
    are fragile across plugin versions and were explicitly rejected.
  - `None` update → `info op=update_check stage=no_update`
  - `download_and_install` failure → `warn op=update_install stage=download|install`
    by phase, no text.
- `commands/update.rs` keeps `update_check` returning `None` on failure and
  `update_install` returning `CommandError::Update`; logs the code before
  returning. Frontend contracts unchanged.
- Debug-level raw text only if the error type is proven secret-free; default
  to code-only for updater.

### Frontend

- Add `src/lib/frontend-log.ts` exporting:
  - `installFrontendErrorLogging()` — registers `window.onerror` and
    `window.addEventListener("unhandledrejection", ...)`.
  - `logUiError(summary: string)` — sanitize first: strip URLs, query strings
    and file paths; keep command name / error code / component. Keep the first
    1–3 stack frames after the same sanitization (operator choice), so minified
    frames can be located without leaking paths or URLs.
  - A `FrontendErrorBoundary` component wrapping `<App />` in `main.tsx`,
    using `componentDidCatch` to forward a sanitized summary, then render a
    minimal fallback.
- Use `@tauri-apps/plugin-log` JS `warn`/`error`; add `log:default` (or the
  minimal `log:allow-warn`/`log:allow-error`) permission to
  `capabilities/default.json`.
- `src/lib/invoke.ts` whitelist unchanged. `CommandInvocationError` message is
  already safe; it may be referenced by boundary logs as-is.

### Tests

- Add Rust unit tests for the code mapping helper (every `CommandError` variant
  maps to a stable snake_case code, no raw text).
- Update `lifecycle.rs` source-inspection test to require logging on cleanup
  failure while still requiring that the error is not propagated.
- Add a frontend test that `window.onerror`/`unhandledrejection` handlers call
  the log bridge with sanitized text and that URLs are removed.
- Keep `pnpm test` and `cargo test` (single-threaded) green.

## Verification

- `pnpm test` (JS suites, including new frontend logging test).
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` with
  `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'` and
  `-- --test-threads=1`.
- Manual smoke on a real binary: trigger a bad subscription URL and confirm a
  warn line with `code=Fetch` lands in `logs/app.log` and no URL appears;
  confirm rotation by restarting with a small max-size if configurable.

## Left to builder

- Exact `tauri-plugin-log` builder API/version available in the lockfile may
  differ; choose the smallest config that provides file target + rotation +
  level from env, and keep it consistent with Tauri 2 conventions.
- Choose whether the plugin's default app-log directory is used or an explicit
  `app_data_dir()/logs` path; do not add a new command either way.
- Preserve existing behaviour and whitelist; any new safe code strings are
  internal log/DB values, not frontend contract values.
