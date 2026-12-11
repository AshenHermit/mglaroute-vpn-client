# Reconnect cooldown loop + instant failover on failed test

Status: accepted

> Recovery addendum (2026-12-11 reconnect-recovery/yellow-state pass):
> `reconnect_instant_on_failed_test` (default `false`, no schema/default
> change) is the main gate for repeated automatic recovery and failed-server
> switching. `true` enables bounded recovery (retry delay doubling from 1 s,
> capped at 60 s, 1 s recovery loop, no probe cores spawned) with the yellow
> `Reconnecting` state shown only while automatic recovery is active; manual
> Disconnect cancels recovery immediately and clears desired-on. `false`
> leaves a failed current server in place — no repeated recovery, no yellow
> state. Explicit failed-current-server failover under this flag is
> independent of `auto_reconnect_enabled` (which still gates periodic
> best-server switching).

## Problem

1. `reconnect_cooldown_seconds` only gates `decide_reconnect` at the end of a probe
   cycle (`run_impl_inner` → `apply_reconnect`). Probe cycles start from
   `auto_test_loop`, which ticks once per minute and only starts when
   `test_interval_minutes` elapsed (default 15). With cooldown = 1 s there is no
   reconnect decision between cycles, so the client never switches "every
   second" — there is nothing to compare.
2. When the connected server is probed as failed, the live proxy keeps running
   until the user intervenes; the connection then dies with the server. Need a
   setting to reconnect instantly to a passing server, ignoring cooldown.

## Root cause

- Cooldown is bound to the probe cadence, not to a reconnect decision cadence.
- `apply_reconnect` records `last_switch = now` from the decision timestamp
  (probe completion), not from the actual switch; with a 1 s cooldown this
  drifts the effective window.
- Existing `switch_if_current_missing` only handles a server that disappeared
  from the active feed with a fresh usable sample; a merely failed probe result
  has no instant path.

## Design

### 1. Separate reconnect decision loop

- New loop `reconnect_loop(state)` spawned in `lib.rs` next to `auto_test_loop`,
  ticking once per second (`RECONNECT_TICK = 1s`, `MissedTickBehavior::Skip`).
- Each tick:
  1. Read settings; skip unless `auto_reconnect_enabled` (this loop is the
     periodic best-server switching path only; the §3 instant failover is
     gated by `reconnect_instant_on_failed_test` alone).
  2. Skip unless `Connected`.
  3. Load `state.fresh_reconnect_candidates()` — passing samples from the
     current probe cycle only. Outside a cycle the pool is empty, so no stale
     SQLite result can move the connection.
  4. Call `decide_reconnect(current_id, &candidates, settings, Utc::now(), last_switch)`.
  5. On `Switch`, take the connection permit via `try_connection_permit`,
     re-check that target still belongs to an active subscription/present feed,
     `connect_impl(state, Some(profile_id))`, then store `last_switch =
     Utc::now()` (actual switch time) under the runtime lock.
- Cooldown = 1 s now means one decision per second against the latest samples
  of the running probe cycle; no new probe cores are spawned. A shorter
  cooldown than the tick is naturally clamped by the tick.
- Post-cycle `apply_reconnect` uses the same in-memory fresh pool and still
  records `last_switch` on a successful switch. Because both loops share
  `last_switch`, a switch from either loop suppresses the other for the
  cooldown window. `try_connection_permit` keeps the two loops from racing a
  manual connect or each other.
- `decide_reconnect` stays pure: no change to its signature except the new
  instant-failover path below.

### 2. `reconnect_instant_on_failed_test` setting

- New field in `Settings` (Rust), `Settings` contract (TS), `SettingsPayload`,
  `settings_update` patch, SQLite schema (default `0`), and `user_version`
  migration v2 → v3 (`ALTER TABLE settings ADD COLUMN ... DEFAULT 0`).
- UI: `Switch` in SettingsForm labelled `Reconnect instantly on failed test`,
  same group as `Auto reconnect enabled`. Description: “Main gate for
  repeated automatic recovery and failed-server switching. Disabled leaves a
  failed current server in place.”
- Default off (`false`, unchanged in contract/defaults/parsing): no repeated
  automatic recovery and no yellow `Reconnecting` state; `true` enables
  bounded recovery/yellow and instant failed-server switching. Manual
  Disconnect cancels recovery. The recovery loop starts no probe cores.

### 3. Failed-test instant switch

- Extend `ReconnectProgress::on_server` so that, on a `Done` event for the
  **currently connected** profile with a failed result (no positive latency or
  not all enabled services reachable), it spawns an instant switch when
  `settings.reconnect_instant_on_failed_test` is true.
- Decision helper `failed_test_target(state, event)`:
  - require `reconnect_instant_on_failed_test`, `Connected`, and the
    event's `profile_id == current_id`; this gate is independent of
    `auto_reconnect_enabled` (`auto_reconnect_enabled=false` only disables
    periodic best-server switching, not this failed-current-server
    instant failover);
  - require the event to be failed by the same rule `candidates` uses:
    `latency_ms` absent/zero OR any enabled service result missing/unreachable;
  - take the connection permit; choose the best passing target from probe
    samples already received in the current cycle (`probe-server` `Done`
    events), **excluding the failed current server** (so it cannot switch to
    itself). Each sample needs positive latency and must pass all enabled
    service profiles; tie-break by lowest latency then id. Do not read
    persisted `profile_service_results`: cycle samples are persisted only after
    the run, so SQLite may hold stale results. Use
    `connect_impl(state, Some(target))`;
  - record `last_switch = Utc::now()` (instant switch consumes cooldown, same
    as any other switch);
  - if no passing target exists, do nothing (never disconnect — existing
    contract).
- This path runs per-server, as `switch_if_current_missing` does, so recovery
  happens on the failing event, not at cycle end.
- `switch_if_current_missing` and the failed-test path are distinct: one for
  absent servers, one for present-but-failed. Both ignore cooldown. If both
  fire for the same event, the connection permit serializes them and the
  second sees a changed `current_id` and becomes a no-op.

### 4. Errors and logging

- Both loops log via `debug_error`/`warn_code` with stable operations
  (`reconnect_loop`, `apply_reconnect`, `reconnect_failed_test`). No raw URLs,
  configs, or tokens.
- `settings_update` validation: cooldown stays `>= 0`; new flag is a plain bool.

## Files (expected)

- `apps/desktop/src-tauri/src/lib.rs` — spawn reconnect loop.
- `apps/desktop/src-tauri/src/commands/mod.rs` — `reconnect_loop` + tick constant.
- `apps/desktop/src-tauri/src/commands/probe.rs` — failed-test target helper,
  `ReconnectProgress::on_server` extension, `apply_reconnect` timestamp fix.
- `apps/desktop/src-tauri/src/reconnect.rs` — pure helper for failed sample /
  best-excluding-current if needed; tests.
- `apps/desktop/src-tauri/src/storage/{mod.rs,schema.sql,models.rs,repos.rs}` —
  migration v3, schema, field, row mapping.
- `apps/desktop/src-tauri/src/commands/settings.rs` — payload + patch.
- `packages/contracts/src/schemas.ts` (+ tests) — new Settings field.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx` (+ tests) — UI toggle.
- `docs/e2e-checklist.md`, `AGENTS.md` — document new behaviour.

## Tests

- `reconnect.rs`: pure decision honors cooldown boundary; failed current + no
  candidates => None; best-excluding-current target selection.
- `probe.rs`: failed-test event triggers switch only with flag on and Connected;
  no target => no switch; `last_switch` recorded; `apply_reconnect` stores
  actual switch time.
- Storage migration v2 → v3 adds `reconnect_instant_on_failed_test` default 0.
- TS contract test: new field round-trips; patch leaves other fields untouched.
- SettingsForm test: toggle renders and persists.

## Non-goals

- No disconnect on failed test with no replacement.
- No change to probe cadence (`test_interval_minutes`, `AUTO_TEST_TICK`).
- No new IPC command.
