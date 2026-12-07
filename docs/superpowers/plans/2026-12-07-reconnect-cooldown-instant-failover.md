# Reconnect cooldown loop + instant failover on failed test Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make reconnect cooldown authoritative via an independent 1 s decision loop and add an opt-in instant switch when the connected server fails a probe, ignoring cooldown.

**Architecture:** A new `reconnect_loop` runs every second against persisted probe results and shares `last_switch` + `try_connection_permit` with the existing post-cycle `apply_reconnect`. A new boolean setting enables a per-server immediate switch on a failed probe result for the currently connected profile. All switches go through `connect_impl` and never disconnect on their own.

**Tech Stack:** Tauri v2 commands, Rust/tokio/chrono/rusqlite, TS strict, Zod contracts, React + Tailwind.

**Spec:** `docs/superpowers/specs/2026-12-07-reconnect-cooldown-instant-failover-design.md`

## Global Constraints

- Keep `AUTO_TEST_TICK = 60s` and `test_interval_minutes` probe cadence unchanged; do not spawn probe cores from the reconnect loop.
- `auto_reconnect_enabled` gates every new switch path. No new switch without a passing candidate; never disconnect.
- Every switch must hold `try_connection_permit()` and update `runtime.last_switch = Utc::now()` on success.
- `settings_update` validation keeps `reconnect_cooldown_seconds > 0` (existing code); 1 second is the minimum accepted value.
- Logs: stable `op=` + `code=` only (`logging::debug_error`/`warn_code`); no URLs, tokens, raw configs.
- Test-only `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'` for `cargo test`; run with `-- --test-threads=1`.
- `pnpm test` runs Nx + vitest; `pnpm build` needs `NX_DAEMON='false'`.

## Review Focus

- Negative/time going backwards cooldown: `decide_reconnect` with `last_switch` in the future must not switch (existing test `cooldown_not_elapsed` covers 1 s back, add future case in Task 2).
- Connected server with no passing candidate on failed probe: no switch, no disconnect (Task 4 test).
- Failed event for a non-current server: no switch (Task 4 test).
- Flag off: failed event never triggers switch, even with candidates (Task 4 test).
- `last_switch` recorded at actual switch time, not probe completion (Task 3 test).

---

### Task 1: Settings field end-to-end (storage + contract + command)

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/models.rs:124-159`
- Modify: `apps/desktop/src-tauri/src/storage/mod.rs:7-18`
- Modify: `apps/desktop/src-tauri/src/storage/schema.sql:64-78`
- Modify: `apps/desktop/src-tauri/src/storage/repos.rs:91-105,414-477`
- Modify: `apps/desktop/src-tauri/src/commands/settings.rs:8-45,50-126`
- Modify: `packages/contracts/src/schemas.ts:93-113`
- Test: `apps/desktop/src-tauri/src/storage/mod.rs` tests; `packages/contracts/src/schemas.test.ts:137-151`

**Interfaces:**
- Consumes: `Settings` struct from `storage/models.rs`; `settings_repo::get/update`; `SettingsSchema` Zod.
- Produces: `Settings.reconnect_instant_on_failed_test: bool` (default `false`), `SettingsPayload.reconnect_instant_on_failed_test: bool`, TS `Settings.reconnectInstantOnFailedTest: boolean`, DB column `reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0`, `user_version` migration v2 → v3, `settings_update` optional arg `reconnect_instant_on_failed_test: Option<bool>` (place after `reconnect_cooldown_seconds`).

- [ ] **Step 1: Write failing storage migration test**

In `apps/desktop/src-tauri/src/storage/mod.rs`, add `migrates_v2_settings_to_instant_failover`: create in-memory DB with `PRAGMA user_version = 2`, the current v2 settings schema and one row (reuse the v1 test's `CREATE TABLE` but include `test_concurrency`, and omit the new column), call `migrate(&conn)`, assert `user_version == 3` and `SELECT reconnect_instant_on_failed_test FROM settings WHERE id = 1` equals `0`.

- [ ] **Step 2: Run test to verify it fails**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::tests::migrates_v2_settings_to_instant_failover -- --test-threads=1`
Expected: FAIL (column missing; version stays 2).

- [ ] **Step 3: Implement storage + command + contract changes**

- `models.rs`: add `pub reconnect_instant_on_failed_test: bool` to `Settings` after `reconnect_cooldown_seconds`; default `false`.
- `mod.rs`: in `migrate`, add `if version == 2 { ALTER TABLE settings ADD COLUMN reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0; PRAGMA user_version = 3; }`. Keep the existing v1 → v2 branch before it.
- `schema.sql`: add the column with `DEFAULT 0` after `reconnect_cooldown_seconds`.
- `repos.rs`: map the column in `settings_from_row`, both INSERT and UPDATE column lists/params in `settings_repo`.
- `commands/settings.rs`: add the field to `SettingsPayload` and its `From<Settings>` mapping; add optional argument `reconnect_instant_on_failed_test: Option<bool>` to `settings_update` immediately after `reconnect_cooldown_seconds`, and assign it like the other bools. Keep validation unchanged.
- `packages/contracts/src/schemas.ts`: add `reconnectInstantOnFailedTest: z.boolean()` after `reconnectCooldownSeconds` in `SettingsSchema`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::tests -- --test-threads=1`
Run: `pnpm vitest run packages/contracts/src/schemas.test.ts`
Expected: PASS. Existing schema test still passes because the new field has no default in Zod — add `reconnectInstantOnFailedTest: false` to that object in `schemas.test.ts` in this step.

- [ ] **Step 5: Add TS contract round-trip assertion**

In `packages/contracts/src/schemas.test.ts`, extend the settings parse assertion to also check `SettingsSchema.parse({... reconnectInstantOnFailedTest: true ...}).reconnectInstantOnFailedTest === true` and `SettingsPatchSchema.parse({ reconnectInstantOnFailedTest: false })` leaves no other keys added.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/storage apps/desktop/src-tauri/src/commands/settings.rs packages/contracts/src/schemas.ts packages/contracts/src/schemas.test.ts
git commit -m "feat: add reconnect_instant_on_failed_test setting"
```

---

### Task 2: Pure reconnect decisions for failed samples

**Files:**
- Modify: `apps/desktop/src-tauri/src/reconnect.rs`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs` (candidate helper reuse only)

**Interfaces:**
- Consumes: `candidates(conn) -> Vec<(String, u64, bool)>` from `commands/probe.rs:70`; `ProbeServerEvent`, `ProbeServerStatus`, `ProbeServiceResult` from `probe::cycle`.
- Produces: `pub fn is_failed_sample(event: &ProbeServerEvent, enabled_service_ids: &HashSet<String>) -> bool`; `pub fn best_excluding_current(candidates: &[(String, u64, bool)], current_id: Option<&str>) -> Option<String>`; existing `decide_reconnect` unchanged.

- [ ] **Step 1: Write failing tests**

In `reconnect.rs` tests add:
- `failed_sample_when_latency_missing`: event with `status: Done`, `latency_ms: None`, empty service IDs ⇒ `true`.
- `failed_sample_when_service_unreachable`: event with positive latency, one service result with `reachable: false`, matching enabled ID ⇒ `true`.
- `passing_sample_when_all_services_reachable`: positive latency, all enabled IDs reachable ⇒ `false`.
- `best_excluding_current_skips_failed_current`: candidates `[("current", 5, false), ("fast", 10, true), ("slow", 20, true)]` ⇒ `Some("fast")`.
- `best_excluding_current_none_without_passing`: candidates `[("current", 5, false)]` ⇒ `None`.
- `future_last_switch_blocks_switch`: `decide_reconnect(Some("slow"), &[("fast", 5, true), ("slow", 10, true)], &settings(60), now, Some(now + Duration::seconds(1)))` ⇒ `None`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect::tests -- --test-threads=1`
Expected: FAIL (functions not defined / assertion mismatch).

- [ ] **Step 3: Implement helpers**

- `is_failed_sample`: `status == Done` && (`latency_ms.unwrap_or(0) == 0` || any enabled service id missing from `event.service_results` or with `reachable == false`). Use `ProbeServerStatus` and the event's `service_results: &[ProbeServiceResult]`.
- `best_excluding_current`: filter `passes && latency < u64::MAX && id != current_id`, min by `(latency, id)`.
- Add needed imports (`HashSet`, `probe::cycle::{ProbeServerEvent, ProbeServerStatus}`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect::tests -- --test-threads=1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/reconnect.rs
git commit -m "test: pin reconnect helpers for failed samples and cooldown"
```

---

### Task 3: One-second reconnect decision loop + accurate switch timestamp

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:29-35,800-845`
- Modify: `apps/desktop/src-tauri/src/lib.rs:204`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs:171-211` (`apply_reconnect`)
- Test: `apps/desktop/src-tauri/src/commands/probe.rs` tests near line 1930

**Interfaces:**
- Consumes: `decide_reconnect(...)` from `reconnect.rs`; `candidates(&conn)` from `commands/probe.rs`; `try_connection_permit`, `connect_impl`, `state.inner.runtime`.
- Produces: `pub async fn reconnect_loop(state: AppState)`; `pub const RECONNECT_TICK: StdDuration = StdDuration::from_secs(1)` in `commands/mod.rs`; `apply_reconnect` now records `Utc::now()` after a successful switch instead of its `now` argument.

- [ ] **Step 1: Write failing test for switch timestamp**

In `probe.rs` tests, adapt `apply_reconnect_records_last_switch_on_switch`: set `runtime.last_switch = Some(Utc::now() - ChronoDuration::seconds(120))`, call `apply_reconnect(&state, &settings, &candidates, Utc::now() - ChronoDuration::seconds(120)).await` (decision timestamp deliberately stale), assert `runtime.last_switch` is newer than the passed `now` (`> now`) and `Some(...)`, not equal to the stale argument.

- [ ] **Step 2: Run test to verify it fails**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml commands::probe::tests::apply_reconnect_records_last_switch_on_switch -- --test-threads=1`
Expected: FAIL (`last_switch == now`).

- [ ] **Step 3: Implement loop and timestamp fix**

- In `apply_reconnect`, after `connect_impl` succeeds set `runtime.last_switch = Some(Utc::now())`.
- Add `pub const RECONNECT_TICK: StdDuration = StdDuration::from_secs(1)` near `AUTO_TEST_TICK` import in `commands/mod.rs` (use `std::time::Duration as StdDuration` already present there).
- Add `pub async fn reconnect_loop(state: AppState)` after `auto_test_loop`:
  - `tokio::time::interval(RECONNECT_TICK)`, `MissedTickBehavior::Skip`, discard first tick.
  - Each tick: read `settings_repo::get(&conn)`; skip on error or `!settings.auto_reconnect_enabled`.
  - Under `state.inner.runtime.lock().await`, read `connection.profile_id.clone()` and `connection.status`; skip unless `Connected`.
  - Read `candidates(&conn)?` in a short lock scope; call `decide_reconnect(current_id.as_deref(), &candidates, &settings, Utc::now(), last_switch)` reading `last_switch` under the same runtime lock.
  - On `Switch`, `try_connection_permit()` (skip if busy), call `connect_impl(&state, Some(profile_id)).await`; on success set `runtime.last_switch = Some(Utc::now())`; on error `crate::logging::debug_error("reconnect_loop", &error)` + `warn_code`.
  - Import `probe::candidates` and `decide_reconnect` in `commands/mod.rs` if not already present.
- In `lib.rs` spawn `reconnect_loop(state.clone())` alongside `auto_test_loop`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS (all existing tests, including `apply_reconnect_skips_when_connection_busy`).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs apps/desktop/src-tauri/src/lib.rs apps/desktop/src-tauri/src/commands/probe.rs
git commit -m "feat: run independent reconnect decisions each second"
```

---

### Task 4: Instant switch on failed probe result

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs` (new helper + `ReconnectProgress::on_server`)
- Test: `apps/desktop/src-tauri/src/commands/probe.rs` tests near lines 1679-1769

**Interfaces:**
- Consumes: `is_failed_sample`/`best_excluding_current` from Task 2; `reconnect_instant_on_failed_test` from Task 1; `connect_impl`, `try_connection_permit`, `state.inner.runtime`.
- Produces: `pub(crate) async fn reconnect_on_failed_test(state: &AppState, settings: &Settings, event: &ProbeServerEvent) -> Result<(), CommandError>`.

- [ ] **Step 1: Write failing tests**

In `probe.rs` tests add:
- `failed_test_switches_ignoring_cooldown`: connected `current`; settings `auto_reconnect_enabled = true`, `reconnect_instant_on_failed_test = true`, cooldown 3600; `runtime.last_switch = Some(Utc::now())`; candidates contain current failing + `fast` passing; call `reconnect_on_failed_test` with a done/failed event for `current`; assert connected profile id is `fast` and `last_switch` advanced.
- `failed_test_no_switch_when_flag_off`: same but flag false ⇒ connection stays `current`.
- `failed_test_no_switch_for_other_server`: event `profile_id = "other"` fails ⇒ no switch.
- `failed_test_no_switch_without_candidate`: no passing candidate ⇒ no switch, connection stays `current`.
- `failed_test_requires_connected`: status Disconnected ⇒ no switch.

- [ ] **Step 2: Run tests to verify they fail**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml commands::probe::tests::failed_test -- --test-threads=1`
Expected: FAIL (function not defined).

- [ ] **Step 3: Implement helper and hook**

- Implement `reconnect_on_failed_test`:
  - `try_connection_permit()` or return `Ok(())`.
  - gates: `settings.auto_reconnect_enabled && settings.reconnect_instant_on_failed_test`.
  - runtime lock: require `Connected`, clone `current_id`.
  - require `event.profile_id.as_deref() == Some(current_id.as_deref()?)`.
  - read enabled service ids via `service_profile_repo::list_enabled(&conn)` in a short lock scope; call `is_failed_sample(event, &enabled_ids)`.
  - read `candidates(&conn)`, call `best_excluding_current(&candidates, current_id.as_deref())`; if `None`, return `Ok(())`.
  - `connect_impl(state, Some(target)).await?`; set `runtime.last_switch = Some(Utc::now())`.
- In `ReconnectProgress::on_server`, still only for `Done`, spawn **both** existing `switch_if_current_missing` and new `reconnect_on_failed_test` (two `tokio::spawn`s; permit serializes them). Log new op as `reconnect_on_failed_test`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/probe.rs
git commit -m "feat: instant reconnect when connected server fails a probe"
```

---

### Task 5: Settings UI toggle and documentation

**Files:**
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx:10-14,118-137`
- Test: `apps/desktop/src/features/settings-form/settings-form.test.tsx:11-24,34-49`
- Modify: `AGENTS.md` (Conventions/Verification summary)
- Modify: `docs/e2e-checklist.md`

**Interfaces:**
- Consumes: TS `Settings.reconnectInstantOnFailedTest` from Task 1.
- Produces: UI switch labelled exactly `Reconnect instantly on failed test`, patch key `reconnectInstantOnFailedTest`.

- [ ] **Step 1: Write failing UI test**

In `settings-form.test.tsx`, add `reconnectInstantOnFailedTest: false` to the shared `settings` fixture. Add test `persists instant failover toggle through settings_update`: find switch by name `/reconnect instantly on failed test/i`, assert `aria-checked` is `false`, click it, then `waitFor` `invoke("settings_update", expect.anything(), { reconnectInstantOnFailedTest: true })`.

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm vitest run apps/desktop/src/features/settings-form/settings-form.test.tsx`
Expected: FAIL (switch not found).

- [ ] **Step 3: Implement UI**

Add `"reconnectInstantOnFailedTest"` to `BooleanField`. Add a `Switch` immediately after `Auto reconnect enabled` with `checked={form.reconnectInstantOnFailedTest}`, label `Reconnect instantly on failed test`, `onCheckedChange={toggle("reconnectInstantOnFailedTest")}`.

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm vitest run apps/desktop/src/features/settings-form/settings-form.test.tsx`
Expected: PASS.

- [ ] **Step 5: Document behaviour**

In `AGENTS.md` add a short paragraph: 1 s reconnect decision loop uses persisted probe results; cooldown = 1 s means one decision per second, no new probes; new `reconnect_instant_on_failed_test` (default off) switches immediately on a failed result for the connected server to the best passing candidate, ignoring cooldown, never disconnecting. Add manual steps to `docs/e2e-checklist.md`: (1) set cooldown 1 s, observe switching at most once per second without new probes; (2) with flag on, make current server fail a test, observe immediate switch to best passing server; (3) flag off/failed current with no candidate keeps connection.

- [ ] **Step 6: Run full suites and commit**

Run: `pnpm test`
Run: `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS. Then:

```bash
git add apps/desktop/src/features/settings-form docs/e2e-checklist.md AGENTS.md
git commit -m "feat: add instant failover setting to UI and docs"
```

---

## Final verification

- `pnpm test` green.
- `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}' cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` green.
- Manual e2e checklist entries executed by operator on a real binary.
