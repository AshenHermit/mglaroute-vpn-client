# Reconnect Recovery and Yellow State Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

> **Superseded detail (2026-12-12):** the failed-updater-download reconnect
> described below is removed. Updater install no longer clears desired-on or
> reconnects; see `specs/2026-11-26-release-updater-design.md` →
> "Connection-preserving install and mobile check revisions".

**Goal:** Recover unexpectedly stopped live connections under one explicit desired-on gate, show yellow `Reconnecting`, preserve manual Disconnect authority, and bound retry delay.

**Architecture:** Add session-only desired-on and recovery backoff state to Rust `AppState`; keep existing child teardown, proxy restore and `connect_impl` ownership paths. Expand `ConnectionStatus` to include `Reconnecting`, emit it only from active automatic recovery, and use one 1-second recovery loop with exponential delay capped at 60 seconds. Failed-test failover remains gated by `reconnect_instant_on_failed_test`, while periodic candidate switching remains gated separately by `auto_reconnect_enabled`.

**Tech Stack:** Rust/Tauri/Tokio, SQLite, React 19, TypeScript/Zod, Vitest, pnpm/Nx.

**Spec:** `docs/backlog/2026-12-11-connection-and-testing-improvements-ready-spec.md`, Item 2

## Global Constraints

- `reconnect_instant_on_failed_test` default remains `false`; no migration or default-value change.
- The flag is the main gate for repeated recovery and repeated switch/reconnect attempts; no repeated recovery when false.
- `auto_reconnect_enabled=false` continues to disable periodic best-server switching, but must not disable explicit failed-current-server failover when `reconnect_instant_on_failed_test=true`.
- No new Tauri command, SQLite table, persisted timer/result, setting, or migration.
- Manual Connect sets desired-on; manual/programmatic successful switch sets or preserves desired-on; manual Disconnect, tray Exit and updater terminal cleanup clear desired-on.
- Manual Disconnect is authoritative: immediately cancel/invalidate recovery, yield existing `Disconnected` or `Faulted` semantics, and keep yellow state off.
- Recovery never calls `disconnect_impl`; recovery uses existing `connect_impl(state, target)` and existing connection permit.
- Child-exit teardown continues to own proxy restore, temp-config cleanup and `Faulted`; the recovery loop only observes teardown and retries.
- Retry delay starts at 1 second, doubles monotonically, and has an explicit 60-second cap; use `MissedTickBehavior::Skip` and no probe-core spawn.
- Yellow state is operator-visible only while desired-on plus `reconnect_instant_on_failed_test=true` plus active automatic recovery; `Faulted` must not alone imply yellow.
- One live connection: preserve existing Job Object, sidecar and proxy cleanup behavior; never orphan a replacement core.
- SAFE_CODES remain centralized; add no raw/native/subscription/config text to logs or events.
- Update the status of `docs/superpowers/specs/2026-12-07-reconnect-cooldown-instant-failover-design.md` only if implementation semantics change; the explicit instant-failover rule still stands.

## Review Focus

- Flag off with desired-on: no recovery loop, no yellow state, no repeated attempts; pinned in `recovery_skips_when_instant_failover_disabled` and Settings/contract tests.
- Unexpected child exit: desired-on plus flag true emits `Reconnecting` and retries after bounded delay; pinned in platform-exit/recovery tests.
- Manual Disconnect during a pending/retrying recovery: desired-on clears, reconnect task drops pending attempt and emits no later yellow or connected state; pinned in `disconnect_cancels_recovery_immediately`.
- Permit contention: manual connect/disconnect, tray Exit and updater cleanup must win or skip without stealing/deadlocking permit; pinned in permit and lifecycle tests.
- Recovery target validation: target must remain present and enabled, `profile_id` must match current failed event for instant failover, and absent/null latency for a still-present profile is not absence; pinned in existing + new reconnect tests.

---

### Task 1: Audit and consolidate failed-current-switch gates

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs:334-624`
- Modify: `apps/desktop/src-tauri/src/commands/reconnect.rs:193-329`
- Modify: `apps/desktop/src-tauri/src/reconnect.rs:1-261`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:1968-2500`
- Test: `apps/desktop/src-tauri/src/commands/probe.rs:1141-1488`

**Interfaces:**
- Consumes: existing `probe_switch_plan`, `apply_probe_switch_plan`, `reconnect_tick`, `is_failed_sample`, `best_excluding_current`, `Settings`, `ConnectionStatus`, `try_connection_permit`.
- Produces: no new public command or payload; a confirmed gate table and one documented instant-failover entry point.
- Keep signatures of existing functions stable unless a task below changes status/desired-on interfaces.

- [x] **Step 1: Add failing gate audit tests**

In `apps/desktop/src-tauri/src/commands/probe.rs` test module, add/assert tests for these exact variants:

1. `reconnect_instant_on_failed_test=false`, connected current, failing event, passing cached candidate => no switch.
2. `reconnect_instant_on_failed_test=true`, `auto_reconnect_enabled=false`, connected current, failing event, passing cached candidate => switch.
3. `reconnect_instant_on_failed_test=true`, status `Faulted` or `Disconnected`, failing event => no switch.
4. Event `profile_id` differs from runtime connected id => no switch.
5. Failed result where one enabled service is missing/unreachable/null and candidate is missing or disabled => no switch.
6. Current-only cycle uses cached candidates only; no synthetic fresh candidate.

In `reconnect.rs` tests, pin that `Failed`/failed `Done` samples and positive passing candidates obey the existing pure decision rules.

- [x] **Step 2: Run the reconnect-filtered Rust suite and verify the new gate tests are red or expose duplicate/dead paths**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: duplicate or contradictory gate behavior fails exactly once; baseline gate tests already known to pass remain green.

- [x] **Step 3: Remove/stop maintaining stale switch helpers**

In `probe.rs`, make `probe_switch_plan` the only production target-selection/validation entry point used by `ReconnectProgress::on_server`. Do not retain `switch_if_current_missing` or `reconnect_on_failed_test` as production-duplicated logic. They may remain test-callable wrappers only if they delegate directly to `probe_switch_plan` and `apply_probe_switch_plan` and retain identical gates.

In `probe_switch_plan`, preserve:
- require `ConnectionStatus::Connected` for failed-test failover;
- require event profile id equal to connected id for instant failed-test switch;
- gate instant failover by `reconnect_instant_on_failed_test`, independent of `auto_reconnect_enabled`;
- require failed sample for all enabled service semantics;
- reject missing/disabled candidates and never retain a failed/null latency candidate;
- for current scope use cached candidates only.

- [x] **Step 4: Run reconnect-filtered Rust suite**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: PASS. Record the reconnect-filtered count.

- [x] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/probe.rs apps/desktop/src-tauri/src/commands/reconnect.rs apps/desktop/src-tauri/src/reconnect.rs apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "fix: consolidate failed-server failover gates"
```

### Task 2: Add session-only desired-on and recovery state

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:324-456`
- Modify: `apps/desktop/src-tauri/src/commands/connection.rs:590-612`
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs:116-127`
- Modify: `apps/desktop/src-tauri/src/commands/update.rs:70-95`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:1040-1110`

**Interfaces:**
- Add to `AppStateInner` exact session fields:
  - `desired_connected: AtomicBool`
  - `recovery_generation: AtomicU64`
- Add exact methods to `AppState`:
  - `fn set_desired_connected(&self, desired: bool) -> u64`
  - `fn desired_connected(&self) -> bool`
  - `fn recovery_generation(&self) -> u64`
- `set_desired_connected(false)` increments generation and clears desired intent. `set_desired_connected(true)` increments generation and sets intent; a successful manual Connect or successful switch calls true; unsuccessful manual Connect must not set it.

- [x] **Step 1: Write state tests**

Add tests in `commands/mod.rs` proving:
- default desired-on is false;
- set true sets true and increments generation;
- set false clears true and increments generation; repeated false invalidates only the generation once per call;
- a manual Connect success sets desired-on and manual Disconnect clears desired-on.

- [x] **Step 2: Run tests and verify they fail because state/methods do not exist**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml desired_connected -- --test-threads=1
```

Expected: compile failure for missing fields/methods or test names.

- [x] **Step 3: Implement exact state fields and methods**

Initialize `desired_connected: AtomicBool::new(false)` and `recovery_generation: AtomicU64::new(0)` in `AppState::new_with_vpn`.

Use `AtomicBool` and `AtomicU64` (Rust `std::sync::atomic`) already suitable for async-loop cancellation/invalidation. `set_desired_connected(false)` must not reset existing backoff state by itself; Task 4 owns backoff reset.

- [x] **Step 4: Wire manual and terminal intent**

In `connection_connect`, set desired-on only after `connect_impl` returns success. In `connect_impl`, set desired-on after runtime status becomes `Connected` for any successful live switch. In `connection_disconnect`, clear desired-on before or immediately after acquiring the connection permit and before teardown. In `lifecycle::cleanup` and updater terminal cleanup, clear desired-on before `disconnect_impl`.

Tray Exit calls `lifecycle::cleanup`; that path must clear intent.

- [x] **Step 5: Run state and connection tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml desired_connected -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml connection -- --test-threads=1
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs apps/desktop/src-tauri/src/commands/connection.rs apps/desktop/src-tauri/src/lifecycle.rs apps/desktop/src-tauri/src/commands/update.rs
git commit -m "feat: add session desired connection state"
```

### Task 3: Extend backend connection status with Reconnecting

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:145-160`
- Modify: `packages/contracts/src/schemas.ts:171-176`
- Modify: `packages/contracts/src/schemas.test.ts:240-252`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:2540-2570`
- Test: `apps/desktop/src-tauri/src/commands/platform.rs` test module

**Interfaces:**
- Rust `ConnectionStatus` gains exact variant `Reconnecting` serialized lowercase by existing `#[serde(rename_all = "lowercase")]`.
- Zod `ConnectionStateSchema.status` gains exact enum value `"reconnecting"`.
- `ConnectionStatePayload` remains `{ status, profileId, proxyPort }`.

- [x] **Step 1: Add failing contract and Rust status tests**

Add Zod test assertion:

```ts
expect(ConnectionStateSchema.parse({
  status: "reconnecting",
  profileId: "profile-1",
  proxyPort: null,
}).status).toBe("reconnecting");
```

Keep unknown status rejection test unchanged and add that Rust `ConnectionStatus::Reconnecting` serializes to `"reconnecting"` and compares distinctly from `Faulted`/`Connected`.

- [x] **Step 2: Run tests and verify red**

Run:

```powershell
pnpm --filter @mglaroute/contracts test
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml ConnectionStatus -- --test-threads=1
```

Expected: contract enum rejects `reconnecting`; Rust variant missing.

- [x] **Step 3: Implement status variant and contract enum**

Add `Reconnecting` after `Connecting` or before `Connected`; do not rename existing variants. Add Zod enum value and generated contract type follows inferred union automatically.

- [x] **Step 4: Emit status during no UI action**

At this task stage only, do not emit `Reconnecting` from child exit or connect. The status remains an available backend state, and existing `Faulted` emission must remain unchanged.

- [x] **Step 5: Run contract/status tests**

Run:

```powershell
pnpm --filter @mglaroute/contracts test
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs packages/contracts/src/schemas.ts packages/contracts/src/schemas.test.ts
git commit -m "feat: add reconnecting connection status"
```

### Task 4: Implement monotonic bounded recovery backoff

**Files:**
- Modify: `apps/desktop/src-tauri/src/reconnect.rs:1-261`
- Modify: `apps/desktop/src-tauri/src/commands/reconnect.rs:1-329`
- Test: `apps/desktop/src-tauri/src/reconnect.rs:80-261`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:1968-2375`

**Interfaces:**
- Add exact pure function:
  - `pub(crate) fn next_recovery_delay(current_seconds: u64) -> u64`
- Initial delay constant `RECOVERY_INITIAL_SECONDS: u64 = 1`.
- Cap constant `RECOVERY_MAX_SECONDS: u64 = 60`.
- Add exact function:
  - `pub(crate) fn recovery_delay_after_attempt(attempt: u32) -> u64`
- `next_recovery_delay(0) == 1`, `1 -> 2`, `2 -> 4`, `30 -> 60`, `60 -> 60`, `u64::MAX -> 60`.
- Recovery loop 1-second tick remains `MissedTickBehavior::Skip`.

- [x] **Step 1: Add pure backoff tests**

Add tests asserting exact sequence:

```text
1, 2, 4, 8, 16, 32, 60, 60
```

for attempts 0 through 7 using `recovery_delay_after_attempt(attempt)`, and assert `next_recovery_delay(u64::MAX) == 60`.

- [x] **Step 2: Run test and verify missing functions fail**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml recovery_delay -- --test-threads=1
```

Expected: FAIL due missing functions.

- [x] **Step 3: Implement capped doubling**

Implement in `reconnect.rs` without chrono/tokio dependencies. Use saturating multiply and clamp to 60. `recovery_delay_after_attempt` must only accept attempt counts and no wall-clock state.

- [x] **Step 4: Add loop tick backoff tests**

In `commands/mod.rs`, add tests for:
- desired-on false => no recovery tick;
- desired-on true, flag false => no recovery tick/yellow;
- desired-on true, flag true, status Faulted => recovery attempt scheduled;
- status Connected or Connecting => no yellow/no retry;
- busy connection permit => tick skips and no delay reset;
- generation invalidated by manual Disconnect => pending attempt skipped;
- consecutive failures keep delay monotonic and cap at 60;
- a successful connect resets attempt count to zero and status becomes Connected.

- [x] **Step 5: Implement recovery tick state machine**

Keep existing `reconnect_tick` for periodic candidate switching. Add a separate recovery function in `commands/reconnect.rs`, e.g. `recovery_tick(state, generation) -> bool`, and call it from a single existing 1-second loop alongside/independent of old candidate logic.

The tick must:
1. read settings and return immediately unless desired-on and `reconnect_instant_on_failed_test=true`;
2. read runtime status and return unless status is `Faulted` or `Disconnected`;
3. take `try_connection_permit()` non-blockingly;
4. re-read status after permit acquisition;
5. re-read desired-on and generation;
6. select target by `select_connect_profile(state, None)`/existing candidate rules and revalidate presence/enablement;
7. emit `Reconnecting` immediately before the attempt only if a target may be attempted;
8. call `connect_impl(state, target)` without `disconnect_impl`;
9. on success reset backoff and desired-on stays true; on failure keep `Reconnecting`/fault state and increase delay.

Do not spawn probe cores.

- [x] **Step 6: Run backoff/reconnect tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml recovery -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add apps/desktop/src-tauri/src/reconnect.rs apps/desktop/src-tauri/src/commands/reconnect.rs apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "feat: add bounded reconnect recovery"
```

### Task 5: Wire child exit to desired-on recovery

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/platform.rs:97-171`
- Modify: `apps/desktop/src-tauri/src/commands/shared.rs:16-24`
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:193-207`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:2528-2565`
- Test: `apps/desktop/src-tauri/src/commands/platform.rs` test module

**Interfaces:**
- Consumes: existing `handle_exited_child`, `emit_connection`, `mark_faulted`, desired-on methods, settings flag.
- Produces: existing `Faulted` event first; recovery loop then emits `Reconnecting` only when desired-on + flag true.

- [x] **Step 1: Add child-exit tests**

Add tests proving:
- exited core while desired-on false emits `Faulted` and no `Reconnecting`;
- exited core while desired-on true and flag true produces an immediate recovery-owned `Reconnecting` state after existing teardown;
- exited core while desired-on true and flag false stays `Faulted`/`Disconnected` without repeated call;
- manual Disconnect clears desired-on before child exit handling can schedule recovery;
- proxy restore/config cleanup still happen before recovery attempt.

- [x] **Step 2: Run tests and verify red**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml child_exit -- --test-threads=1
```

Expected: missing yellow/recovery behavior fails.

- [x] **Step 3: Keep teardown ownership unchanged**

Modify `handle_exited_child` only enough to set existing `Faulted` exactly as now, preserve proxy restore twice, temp-config removal and `Job` state. Do not call `connect_impl` and do not acquire or synthesize a target inside this function.

- [x] **Step 4: Let recovery loop observe `Faulted`**

After `handle_exited_child` emits `Faulted`, the 1-second loop checks desired-on and flag. Emit `Reconnecting` only after permit acquisition and target revalidation. Never emit yellow from the child-exit handler itself.

- [x] **Step 5: Run child-exit and platform tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml child_exit -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml handle_exited_child -- --test-threads=1
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/platform.rs apps/desktop/src-tauri/src/commands/shared.rs apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "fix: integrate child exit with recovery"
```

### Task 6: Add manual Disconnect precedence and terminal cleanup clearing

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/connection.rs:513-612`
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs:116-127`
- Modify: `apps/desktop/src-tauri/src/commands/update.rs:70-95`
- Test: `apps/desktop/src-tauri/src/commands/mod.rs:2528-2565`
- Test: `apps/desktop/src-tauri/src/lifecycle.rs:130-218`

**Interfaces:**
- `connection_disconnect` calls desired-on false and generation increment before teardown.
- `lifecycle::cleanup` calls desired-on false before `disconnect_impl`.
- `update_install` calls existing cleanup, so desired-on is false before any reconnect-on-failed-download retry; that retry is existing recovery and must not accidentally become desired-on unless it succeeds.

- [x] **Step 1: Write precedence tests**

Add tests proving:
- manual Disconnect while desired-on true clears it and invalidates generation before the permit-holder teardown completes;
- an already scheduled recovery tick sees stale generation and skips;
- tray/updater cleanup clears desired-on;
- failed updater download reconnect is not a new desired-on leak after cleanup;
- manual Disconnect yields existing `Disconnected` or `Faulted` semantics, never `Reconnecting`.

- [x] **Step 2: Run tests and verify red**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml disconnect -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml shutdown -- --test-threads=1
```

Expected: stale intent or stale recovery behavior fails.

- [x] **Step 3: Implement immediate intent cancellation**

In manual Disconnect wrapper, set desired-on false before calling `disconnect_impl` (after permit acquisition, before teardown). In lifecycle cleanup, set false before disconnect. In updater cleanup, clear via lifecycle cleanup before install attempt.

Do not clear desired-on on any `mark_faulted` call caused by child exit or connect failure; only manual Disconnect/tray/updater terminal actions clear it.

- [x] **Step 4: Verify permit precedence**

Keep no wait in recovery permit acquisition. `try_connection_permit()` must lose to any manual connection permit held. If manual Disconnect holds permit, recovery sees stale generation/status and skips.

- [x] **Step 5: Run precedence tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml disconnect -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml shutdown -- --test-threads=1
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/connection.rs apps/desktop/src-tauri/src/lifecycle.rs apps/desktop/src-tauri/src/commands/update.rs apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "fix: make manual disconnect cancel recovery"
```

### Task 7: Frontend yellow state, full/compact labels and styles

**Files:**
- Modify: `packages/contracts/src/schemas.ts:171-176`
- Modify: `apps/desktop/src/features/connection-panel/ConnectionPanel.tsx:10-15,132-223,264-268`
- Modify: `apps/desktop/src/features/connection-panel/connection-panel.test.tsx:90-180`
- Modify: `apps/desktop/src/app-shell/app-shell.test.tsx:124-142`
- Test: `packages/contracts/src/schemas.test.ts:240-252`

**Interfaces:**
- Frontend `ConnectionState.status` union gains `"reconnecting"` from Zod contract.
- `labels.reconnecting = "Reconnecting"`.
- Yellow styling uses amber/yellow Tailwind classes permitted only for this explicit recovery state, despite any old UI-wide no-yellow rule.
- Compact/full power button remains a Disconnect affordance while status is `Reconnecting` (manual control can cancel desired-on).
- Faulted alert remains existing copy; no faulted alert under Reconnecting.

- [x] **Step 1: Add failing frontend tests**

In `connection-panel.test.tsx`, assert:
- full panel `connection-status` text is `Reconnecting` for status reconnecting;
- compact status text is `Reconnecting` at or beyond its existing 420px container boundary;
- reconnecting power button has aria-label `Disconnect` and amber/yellow ring/border classes via test id/class assertion;
- faulted alert is absent during reconnecting;
- manual Disconnect click invokes `connection_disconnect` and consumes the next `Disconnected` state with status text `Disconnected` and no reconnecting label.

Contract test already pins enum parse.

- [x] **Step 2: Run frontend tests and verify red**

Run:

```powershell
pnpm vitest run apps/desktop/src/features/connection-panel/connection-panel.test.tsx packages/contracts/src/schemas.test.ts
```

Expected: `reconnecting` parse/label absent or compile/test failure.

- [x] **Step 3: Implement exact full/compact UI**

Add `reconnecting: "Reconnecting"` to labels. Treat `reconnecting` in the power-button branch as connected-like: `connected || connecting || reconnecting` => Disconnect. If profile is active, show existing active server name; status separately Reconnecting.

Apply yellow/amber classes only to reconnecting state, for example amber border/background/ring. Do not infer yellow in frontend from settings or timers; backend `Reconnecting` is authoritative.

- [x] **Step 4: Make manual Disconnect clear UI immediately**

In `disconnect`, invoke existing command and set backend response immediately. If command returns success as `disconnected` or `faulted`, store state. Do not show stale `Reconnecting` after invocation success. Existing event listener may later emit state too; it is identical/authoritative.

- [x] **Step 5: Run frontend tests**

Run:

```powershell
pnpm vitest run apps/desktop/src/features/connection-panel/connection-panel.test.tsx apps/desktop/src/app-shell/app-shell.test.tsx packages/contracts/src/schemas.test.ts
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add packages/contracts/src/schemas.ts packages/contracts/src/schemas.test.ts apps/desktop/src/features/connection-panel/ConnectionPanel.tsx apps/desktop/src/features/connection-panel/connection-panel.test.tsx apps/desktop/src/app-shell/app-shell.test.tsx
git commit -m "feat: show yellow reconnecting state"
```

### Task 8: Settings copy and default persistence documentation

**Files:**
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx:392-394`
- Modify: `apps/desktop/src/features/settings-form/settings-form.test.tsx:90-100`
- Modify: `docs/superpowers/specs/2026-12-07-reconnect-cooldown-instant-failover-design.md:55-90`
- Modify: `docs/e2e-checklist.md`
- Modify: `AGENTS.md` (reconnect/recovery paragraph)
- Modify: `apps/desktop/src-tauri/src/storage/defaults.json`

**Interfaces:**
- No schema, column or migration change.
- Existing `reconnectInstantOnFailedTest` is the exact setting key.
- Copy must identify the flag as the main gate for repeated reconnect/switch attempts.

- [x] **Step 1: Add failing copy test**

Add SettingsForm assertion that the label remains `Reconnect instantly on failed test` and description includes `Repeated automatic recovery` or exact operator copy you choose after one plan decision. Test default false remains false in contract/defaults parsing.

- [x] **Step 2: Run tests and verify default/copy**

Run:

```powershell
pnpm vitest run apps/desktop/src/features/settings-form/settings-form.test.tsx packages/contracts/src/schemas.test.ts
```

Expected: copy missing or default is not false fail.

- [x] **Step 3: Update UI copy and docs**

Keep label exact. Change description to: вЂњMain gate for repeated automatic recovery and failed-server switching. Disabled leaves a failed current server in place.вЂќ Update spec status and related section to describe intended behavior without changing default. Add AGENTS reconnect paragraph: default false, true enables bounded recovery/yellow, manual Disconnect cancels, no probes in recovery loop.

Do not edit SQLite migration or defaults value; verify `apps/desktop/src-tauri/src/storage/defaults.json` still contains `reconnect_instant_on_failed_test=false`.

- [x] **Step 4: Run settings/contract tests**

Run:

```powershell
pnpm vitest run apps/desktop/src/features/settings-form/settings-form.test.tsx packages/contracts/src/schemas.test.ts
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/desktop/src/features/settings-form/SettingsForm.tsx apps/desktop/src/features/settings-form/settings-form.test.tsx docs/superpowers/specs/2026-12-07-reconnect-cooldown-instant-failover-design.md docs/e2e-checklist.md AGENTS.md apps/desktop/src-tauri/src/storage/defaults.json
git commit -m "docs: clarify reconnect recovery gate"
```

### Task 9: Safe logging and SAFE_CODES drift

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/reconnect.rs:193-329`
- Modify: `apps/desktop/src-tauri/src/commands/platform.rs:97-171`
- Modify: `packages/contracts/src/errors.ts`
- Test: `packages/contracts/src/errors.test.ts`
- Test: Rust reconnect tests in `commands/mod.rs`

**Interfaces:**
- Recovery logs use only stable operation and safe code strings. No new safe code is necessary.
- Existing allowed codes remain `connection_busy`, `storage`, `proxy`, `core`, `not_found`, `invalid_input`; add no raw error text.

- [x] **Step 1: Add/logging test**

Add test asserting:
- recovery permit skip logs no raw target/profile data;
- recovery target missing logs stable `not_found`/`storage` code only;
- reconnect failure uses existing `CommandError` mapping and never appends URL/config/native text;
- no `reconnecting` payload field contains secrets or raw config.

- [x] **Step 2: Run safe-code drift tests**

Run:

```powershell
pnpm vitest run packages/contracts/src/errors.test.ts
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: PASS with no code drift.

- [x] **Step 3: Implement log-only changes**

No new event schema fields. Use `logging::debug_error` only for typed `CommandError` and `logging::warn_code` for fixed operation/code. Never format subscription URL, raw config or native error text.

- [x] **Step 4: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/reconnect.rs apps/desktop/src-tauri/src/commands/platform.rs packages/contracts/src/errors.ts packages/contracts/src/errors.test.ts apps/desktop/src-tauri/src/commands/mod.rs
git commit -m "test: keep recovery logs safe"
```

### Task 10: Permit/lifecycle/concurrency verification

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs:1968-2375,2528-2565`
- Modify: `apps/desktop/src-tauri/src/commands/connection.rs:590-612`
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs:116-127`
- Test: existing Rust test modules plus e2e checklist

**Interfaces:**
- Recovery consumes `try_connection_permit`, manual connect/disconnect consumes `connection_permit`, tray/updater cleanup use shared lifecycle cleanup, no permit is held across await without ownership checks.

- [x] **Step 1: Add concurrency tests**

Add/extend tests proving:
- manual connection permit held blocks recovery tick;
- recovery permit held blocks manual connect/disconnect only if existing API returns busy; no deadlock;
- tray Exit and updater cleanup call desired-on false and can acquire/observe existing permit without restart;
- child exit handling does not race `disconnect_impl` cleanup;
- no orphan-core test can show two live fake children after a recovery switch.

- [x] **Step 2: Run concurrency and reconnect tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml connection_busy -- --test-threads=1
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: PASS.

- [x] **Step 3: Add manual e2e steps**

In `docs/e2e-checklist.md`, add:
1. default false: kill xray unexpectedly and/or fail current server; no yellow, no repeated attempts.
2. enable instant failover: current failure switches to passing server; auto-reconnect off does not disable this explicit switch.
3. enable flag and unexpectedly stop core: yellow Reconnecting appears, retry delay grows to 60 seconds cap, and no tight loop.
4. click power button/Disconnect during yellow: status becomes Disconnected or existing Faulted semantics, no later yellow or reconnect.
5. tray Exit/updater terminal cleanup: desired-on clears and no recovery restarts.

- [x] **Step 4: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs apps/desktop/src-tauri/src/commands/connection.rs apps/desktop/src-tauri/src/lifecycle.rs docs/e2e-checklist.md
git commit -m "test: cover reconnect permit precedence"
```

### Task 11: Full verification and totals

**Files:**
- No new source files.
- Modify: `docs/e2e-checklist.md` only if final totals/manual notes need them.

**Interfaces:**
- Final code must satisfy Rust + pnpm suites and preserve existing contract/command count.

- [x] **Step 1: Run Rust full suite**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: exit 0. Record passing test count in the final implementation summary.

- [x] **Step 2: Run reconnect-filtered suite**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml reconnect -- --test-threads=1
```

Expected: exit 0. Record final reconnect count.

- [x] **Step 3: Run pnpm tests**

Run:

```powershell
pnpm test
```

Expected: exit 0 for Nx projects and scripts plus Vitest. Zod annotation warnings may remain pre-existing.

- [x] **Step 4: Run pnpm build**

Run:

```powershell
$env:NX_DAEMON='false'; pnpm build
```

Expected: exit 0 unless a pre-existing environment requirement blocks binaries/assets.

- [x] **Step 5: Run diff and status checks**

Run:

```powershell
git diff --check
git diff --stat
git status --short
```

Expected: no whitespace errors, only intended files changed, no generated binaries.

- [x] **Step 6: Commit final verification docs**

```bash
git add docs/e2e-checklist.md
git commit -m "docs: verify reconnect recovery behavior"
```

If no documentation changed in this task, skip the commit and report verification only.

