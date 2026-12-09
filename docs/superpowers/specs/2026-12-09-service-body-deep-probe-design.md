# Service body deep probe — design

Status: accepted

## Intent

A server can currently get `ok` after short probes even when real traffic dies
mid-body. Observed case: `chatgpt.com/` through the node returns `200` headers
then stalls after ~10 KB; `chatgpt.com/robots.txt` and
`https://www.google.com/generate_204` finish quickly. Service probes must read
a configurable amount of response body before treating a service URL as
reachable.

## Goals / non-goals

- Goals:
  - Add setting `serviceProbeBodyBytes` / `service_probe_body_bytes`.
  - Default `32768` bytes (32 KB), clamp `0..=1048576` (1 MiB) on read/write.
  - `0` disables body read and keeps the old status-only service check.
  - For each enabled service profile URL, require status 2xx and successful
    read of at least N body bytes; EOF before N fails.
  - One timeout budget from request start through body read: `test_timeout_ms`.
  - Keep existing probe events, row state, persistence, and service profile UI.
- Non-goals:
  - No new Tauri command or event shape.
  - No new service profile field.
  - No change to `measure_delay` or ping URL semantics.
  - No protocol/config changes, no change to live routing.
  - No shared process env proxy use in probes (already removed separately).

## Current state

- `check_service_profile` in `apps/desktop/src-tauri/src/probe/service_check.rs`
  currently issues explicit-proxy requests and accepts any 2xx response without
  reading the body.
- `probe_http_phase` in `apps/desktop/src-tauri/src/probe/cycle.rs` calls
  `measure_delay` then `check_service_profile` for each enabled profile with
  timeout from `settings.test_timeout_ms`.
- Settings flow: `packages/contracts/src/schemas.ts` (`SettingsSchema`,
  `SettingsPatchSchema`), Rust `Settings` in `storage/models.rs`, SQLite
  `schema.sql` / `storage/repos.rs`, UI
  `apps/desktop/src/features/settings-form/SettingsForm.tsx`.
- SQLite schema currently `PRAGMA user_version = 4`.

## Decisions

- Setting names:
  - TS: `serviceProbeBodyBytes: number`.
  - Rust/SQLite: `service_probe_body_bytes: i64`.
  - Default `32768`; clamp `1..=1048576` on reads when stored value is `0`? No:
    `0` is a valid explicit disable; only clamp values `<0` to `0` and `>1048576`
    to `1048576`.
- Add v5 migration:
  `ALTER TABLE settings ADD COLUMN service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768;`
  and set `PRAGMA user_version = 5`. Fresh schema uses the same default.
- `SettingsPatchSchema` accepts optional integer `serviceProbeBodyBytes`; invalid
  types and non-integers are rejected by Zod. Rust `settings_update` clamps to
  `0..=1048576` before persistence.
- `probe_http_phase` passes `settings.service_probe_body_bytes` into
  `check_service_profile`.
- `check_service_profile` behavior:
  - Keep explicit proxy only (`.no_proxy()` + `.proxy(proxy.no_proxy(None))`).
  - Wrap send + status + body read in one `tokio::time::timeout(timeout, ...)`.
  - Require 2xx.
  - If N > 0, consume response chunks until N bytes are read or EOF occurs.
  - Success: N bytes read.
  - Failure: timeout, stream error, non-2xx, or EOF before N.
  - If N == 0, keep current status-only behavior.
  - Do not log URLs, response bodies, or proxy details.
- UI: numeric input under connection/testing settings, label
  `Service body bytes`, placeholder/default `32768`, hint `0 disables body read`.
  Use existing `NumberField` / patch mechanism.

## Tests

- Rust:
  - Migration v4 -> v5 adds column with default `32768`; fresh schema has column.
  - Settings read/write clamp and preserve `0`.
  - Service check fails when mock response has fewer bytes than N before EOF.
  - Service check fails when mock sends N-1 bytes then stalls.
  - Service check passes when mock sends exactly N or N+.
  - Service check ignores environment proxy (existing test extended).
  - `probe_http_phase` passes configured body bytes (test seam if needed).
- TS:
  - `SettingsSchema` parses default/new field.
  - `SettingsPatchSchema` rejects string/float and accepts `0` / `1048576`.
  - Settings form test covers the new numeric field patch.

## Risks / notes

- Active service URLs that return fewer than N bytes before EOF fail. Set
  `serviceProbeBodyBytes = 0` if such endpoints must be checked by status only.
- Streaming or infinite endpoints can pass only after N bytes are read inside
  `test_timeout_ms`; they fail if slower than the configured timeout.
- Reading bodies increases probe traffic up to N bytes per active service URL
  per server per cycle. Default 32 KB is bounded by `test_concurrency`.
