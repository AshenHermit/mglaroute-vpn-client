# Current server testing — design

Status: accepted

## Intent

Operator wants periodic health checks for the single currently connected
server, separate from the mass auto-test. Enabled flag plus configurable
interval in seconds. When enabled and the proxy is on, every interval run the
same delay + service probes as the mass test, but only for the connected
profile. Persist the sample like a normal probe and keep the existing automatic
switching behaviour if the current server fails or disappears.

## Goals / non-goals

- Goals:
  - `testCurrentServerEnabled: boolean` default `false`.
  - `testCurrentServerIntervalSeconds: number` default `30`, minimum `1`.
  - Loop runs only when flag is on, `ConnectionStatus::Connected`, and system
    proxy is applied/enabled.
  - One profile per run, using the existing `probe_cycle_detached` path with
    the same settings (timeout, ping URL, active service profiles).
  - Persist latency + service results via `persist_probe_samples`; no global
    re-sort (single row).
  - Reuse `ReconnectProgress` / `apply_reconnect`. Failed current-server failover
    is gated by `reconnect_instant_on_failed_test` alone; it ignores cooldown
    and uses cached passing results of other servers as candidates.
    `auto_reconnect_enabled` remains the gate only for periodic best-server
    switching and the vanished-server path. Never call `disconnect_impl`.
    A single current-server cycle has no other fresh sample, so its failover
    uses the cached passing results of the other servers as candidates. Both
    terminal probe statuses (`Failed`, `Done` with failed checks) are eligible
    for the instant-failover path.
  - UI: two new fields under Settings → connection/testing section, patchable
    through `settings_get` / `settings_update`.
- Non-goals:
  - No new probe implementation; no new command; no new Tauri event shape.
  - No change to mass auto-test cadence (`AUTO_TEST_TICK`,
    `test_interval_minutes`).
  - No forced switch on failed sample when switching features are off; no forced
  disconnect or proxy restore on failover.
  - No persisted per-loop timestamp, no new SQLite table.

## Constraints / current state

- Mass loop lives in `commands/mod.rs::auto_test_loop`, ticks 60 s, gates with
  `should_auto_test`, takes `probe_permit`, calls `probe::run_impl(..., true, ...)`.
- `probe::run_impl` reads all present enabled profiles; it cannot target one
  profile. Need a narrow variant taking an explicit profile id.
- `probe_cycle_detached` already emits `probe-server` / `probe-progress` /
  `probe-finished` and can run with a one-element profile vector.
- `persist_probe_samples` writes results; `sort` option controls re-sort.
- `ReconnectProgress::on_server` triggers instant failed-test and vanished-server
  switches. `apply_reconnect` after the run handles periodic switch using fresh
  candidates.
- Settings have `user_version = 3`; add two columns in a v4 migration.
- Contracts: `SettingsSchema` and `SettingsPatchSchema` in
  `packages/contracts/src/schemas.ts`; Rust `Settings` in `storage/models.rs`;
  repository `settings_repo` in `storage/repos.rs`.
- UI form: `apps/desktop/src/features/settings-form/SettingsForm.tsx`.

## Approaches

1. **Separate 1-second loop (chosen).** New `current_server_test_loop` spawned
   in `lib.rs` next to `auto_test_loop`. Own `last_started: Option<Instant>`,
   gate via new `should_test_current_server(settings, connected, proxy_on,
   last_started, now)`. Takes the same `probe_permit` and `start_probe` as the
   mass loop. Isolates frequent checks and the new gating without touching the
   mass scheduler. Cost: one more scheduler function and loop.
2. **Extend the existing 60-second auto-test loop.** Check two due timestamps
   in the same tick. Fewer moving parts, but a 30-second interval cannot be
   honoured without lowering the loop tick to 1 second or adding a sleep, which
   changes the mass loop. Rejected.
3. **Hook into the 1-second reconnect loop.** No new loop, but it would mix
   sampling with decisions and blur the independent probe/reconnect domains.
   Rejected.

## Decisions

- New settings names exactly `testCurrentServerEnabled` and
  `testCurrentServerIntervalSeconds` in TS; snake_case `test_current_server_enabled`,
  `test_current_server_interval_seconds` in Rust/SQLite.
- Storage v4: add the two columns with defaults `0` and `30`. Clamp interval
  on read/write to `1..=86400` seconds; `0` from legacy input means `1`.
- Scheduler gate: enabled flag, `connected` and `proxy_on` true, interval
  elapsed since last start. First eligible tick starts immediately.
  Loop tick = 1 s (`CURRENT_SERVER_TEST_TICK`). The loop re-reads settings each
  tick so updates apply without restart.
- Target selection: read `runtime.connection.profile_id`; require profile to be
  present and enabled in SQLite. If absent, skip without starting a core.
- Add `probe::run_current_impl(state, profile_id, apply_reconnect, cancel,
  progress)` (or a targeted variant of `run_impl`): same staging, detached
  cycle, persistence (`sort: false`), and reconnect as `run_impl`, but with a
  one-element profile vector. Use a dedicated internal progress wrapper that
  emits through `TauriProgress` and `ReconnectProgress` equivalent; no new
  event shapes.
- The loop gains the probe permit with `try_probe_permit` semantics identical
  to the mass loop (skip if busy), calls `start_probe()` to reset stale cancel,
  then `finish_probe()` in all paths. A stop from UI can cancel this run too;
  events remain the same.
- `run_current_impl` keeps `apply_reconnect = true`. `ReconnectProgress`
  switches on a failed current sample under
  `reconnect_instant_on_failed_test`, ignoring cooldown; `apply_reconnect`
  still handles periodic best-candidate switching after persistence under
  `auto_reconnect_enabled` and cooldown. No direct disconnect.
- `SettingsForm`: add switch + numeric field beside Auto test controls, patch
  keys `testCurrentServerEnabled` / `testCurrentServerIntervalSeconds`;
  interval hidden or disabled when flag off is a UI-only choice left to the
  builder. Tests cover schema round-trip, Rust migration/defaults, scheduler
  gate, one-profile probe call, and loop skip gates.

## Open builder choices

- Exact placement/labels in SettingsForm (follow existing nearby styling).
- Whether to disable the interval input when the flag is off (session-only UI).
- Test helper names; keep existing module conventions.
