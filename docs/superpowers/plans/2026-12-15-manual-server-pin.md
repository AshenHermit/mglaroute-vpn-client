# Manual Server Pin + Fresh UI Data Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A manually connected server stays pinned against ordinary latency-based auto-reconnect, while failure/absence failover still works and UI rows/selection track fresh backend events.

**Architecture:** Add session-only `manual_profile_id` to Rust `AppState`. Successful explicit `connection_connect(Some(id))` pins it and clears stale fresh candidates; disconnect/cleanup clears it. Pure reconnect gates suppress only ordinary better-latency switches while the pinned live server is present and not failed. UI keeps event-first row patching and syncs selection from `connection-state` events.

**Tech Stack:** Rust/Tauri command layer, rusqlite, Zustand/React, Vitest, Tauri events.

**Spec:** `docs/superpowers/specs/2026-12-15-manual-server-pin-design.md`

## Global Constraints

- Backend is source of truth; UI never decides reconnect targets.
- Pin is session-only runtime state: no new command, contract field, SQLite column or persisted setting.
- No subscription URL, credential, raw config or native error text in logs/events.
- Rust tests use test-only `TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'` and `-- --test-threads=1`.
- Update `AGENTS.md` when behavior changes.

## Review Focus

- Pinned server fails its probe: failure failover must still switch.
- Pinned server vanishes from subscription: absent-server recovery must still switch.
- Stale `profile_list` response arrives after a newer `probe-server` row patch: newer latency must win.
- Backend auto-switch emits `connection-state`: UI selection must follow backend id.
- User disconnects after pinning: next session must not retain the old pin.

---

### Task 1: Add manual pin state and pure gate

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs` (`AppStateInner`, constructor, state methods)
- Modify: `apps/desktop/src-tauri/src/reconnect.rs` (pure gate helper + unit tests)
- Test: `apps/desktop/src-tauri/src/reconnect.rs`

**Interfaces:**
- Produces: `AppState::pin_manual_profile(&self, id: Option<String>)`, `AppState::manual_profile_id(&self) -> Option<String>`, `AppState::clear_manual_profile(&self)`.
- Produces: `pub fn manual_pin_blocks_switch(current_id: Option<&str>, manual_profile_id: Option<&str>, candidates: &[(String, u64, bool)]) -> bool`.

- [ ] **Step 1: Write failing tests in `reconnect.rs`**

Add tests:
```rust
#[test]
fn manual_pin_blocks_better_latency_switch_when_current_passes() {
    let entries = candidates(&[("pinned", 50, true), ("fast", 10, true)]);
    assert!(manual_pin_blocks_switch(Some("pinned"), Some("pinned"), &entries));
}

#[test]
fn manual_pin_allows_failed_current_switch() {
    let entries = candidates(&[("pinned", 50, false), ("fast", 10, true)]);
    assert!(!manual_pin_blocks_switch(Some("pinned"), Some("pinned"), &entries));
}

#[test]
fn manual_pin_does_not_block_unrelated_current() {
    let entries = candidates(&[("other", 50, true), ("fast", 10, true)]);
    assert!(!manual_pin_blocks_switch(Some("other"), Some("pinned"), &entries));
}
```
Run targeted Rust tests; expect compile failure for missing helper.

- [ ] **Step 2: Implement pure helper in `reconnect.rs`**

Return true only when `current_id == manual_profile_id` and current has a passing entry (`passes == true`). A failed current sample returns false so failure failover remains allowed.

- [ ] **Step 3: Add state field/methods in `commands/mod.rs`**

Add `manual_profile_id: std::sync::Mutex<Option<String>>` to `AppStateInner`, initialize `None` in constructor. Methods lock with poison recovery like `fresh_reconnect_candidates`; `pin_manual_profile` replaces the option, `clear_manual_profile` stores `None`.

- [ ] **Step 4: Run targeted tests**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml manual_pin -- --test-threads=1` with test-only `TAURI_CONFIG`; expect PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/mod.rs apps/desktop/src-tauri/src/reconnect.rs
git commit -m "feat: add session manual server pin gate"
```

---

### Task 2: Wire pin into Connect/Disconnect and reconnect paths

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/connection.rs` (`connection_connect`, `connection_disconnect`)
- Modify: `apps/desktop/src-tauri/src/commands/reconnect.rs` (`reconnect_target`, `reconnect_tick`, `recovery_tick`)
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs` (`apply_reconnect`)
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs` (integration tests)
- Test: `apps/desktop/src-tauri/src/commands/mod.rs`

**Interfaces:**
- Consumes Task 1 methods/helper.
- Produces: successful explicit Connect pins; successful no-id Connect clears; deliberate Disconnect clears; ordinary reconnect and post-probe reconnect consult the gate; recovery prefers pinned id.

- [ ] **Step 1: Write failing integration tests in `commands/mod.rs`**

Add tests using existing `conn_with_reconnect_candidates`, `seed_fresh_candidates`, `prepare_connected`, `reconnect_tick`, `apply_reconnect` helpers:
- `manual_pin_suppresses_reconnect_tick_better_switch`: pin `p-1`, current `p-1`, fresh candidates `p-1=50, p-best=10`, expect `reconnect_tick` false and current remains `p-1`.
- `manual_pin_suppresses_post_probe_reconnect`: pin `p-1`, current `p-1`, candidates `p-1=50, p-best=10`, `apply_reconnect` keeps `p-1`.
- `manual_pin_allows_failed_current_reconnect`: pin `p-1`, current `p-1`, candidates `p-1` failed + `p-best` passing, expect switch to `p-best`.
- `manual_pin_allows_absent_current_recovery`: current pinned id absent from profiles, persisted `p-best` exists, expect switch.
- `disconnect_clears_manual_pin`: seed pin, call disconnect path/clear, expect `manual_profile_id` none.
Run targeted tests; expect failures because pin not wired.

- [ ] **Step 2: Wire Connect/Disconnect**

In `connection_connect`, clone incoming `profile_id` before `connect_impl`. On success: `state.pin_manual_profile(explicit_id.clone())`; if explicit id is `Some`, clear fresh candidates (`state.clear_fresh_reconnect_candidates()` helper or set existing mutex to empty). Keep `set_desired_connected(true)` on success. In `connection_disconnect`, clear pin before/after desired-on false. `disconnect_impl` also clears pin so tray/updater teardown clears it.

- [ ] **Step 3: Apply gate in ordinary reconnect paths**

In `reconnect_target`/`reconnect_tick`, pass current manual id; if `manual_pin_blocks_switch(current, manual, candidates)` then cycle target is `None`. In `apply_reconnect`, same check before `decide_reconnect`. Keep `probe_switch_plan` failover paths unchanged. In `recovery_tick`, prefer `state.manual_profile_id()` when present+enabled, then existing runtime profile, then normal selection.

- [ ] **Step 4: Run targeted Rust tests**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml manual_pin -- --test-threads=1` plus existing reconnect test filters (`reconnect_tick`, `apply_reconnect`) with test-only `TAURI_CONFIG`; expect PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands
git commit -m "fix: keep manually selected server pinned during auto-reconnect"
```

---

### Task 3: Keep UI data fresh and selection synced

**Files:**
- Modify: `apps/desktop/src/stores/app.store.ts` (`useBackendEvents`)
- Test: `apps/desktop/src/stores/app.store.test.tsx`

**Interfaces:**
- Consumes existing `EVENTS.connectionState`, `ConnectionStateSchema`, `setSelectedProfileId`.
- Produces: `connection-state` connected event updates `selectedProfileId` to backend `profileId`; existing event-first `probe-server` row patching remains authoritative over stale `profile_list` responses.

- [ ] **Step 1: Write failing JS tests in `app.store.test.tsx`**

Add tests:
- A `probe-server` done event patches latency/reachable; a later stale `profile_list` resolution does not overwrite the newer event-patched row (sequence guard).
- A `connection-state` connected event with `profileId: "p-2"` updates `selectedProfileId` to `"p-2"`.

Run `pnpm --filter @mglaroute/desktop test -- app.store.test.tsx` (or workspace vitest equivalent); expect new selection test failure.

- [ ] **Step 2: Implement selection sync**

In `useBackendEvents`, subscribe to `EVENTS.connectionState`; parse with `ConnectionStateSchema`; when `status === "connected"` and `profileId` is non-null call `setSelectedProfileId(profileId)`. Do not change connection store ownership; this is UI selection sync only. Ensure cleanup and dependency array include the new setter.

- [ ] **Step 3: Run JS tests**

Run relevant Vitest suite; expect PASS.

- [ ] **Step 4: Commit**

```bash
git add apps/desktop/src/stores/app.store.ts apps/desktop/src/stores/app.store.test.tsx
git commit -m "fix: sync UI selection with authoritative connection events"
```

---

### Task 4: Document behavior and verify full suites

**Files:**
- Modify: `AGENTS.md` (manual pin + UI freshness behavior)
- Verify: `docs/superpowers/specs/2026-12-15-manual-server-pin-design.md`

- [ ] **Step 1: Update `AGENTS.md`**

Document: successful explicit Connect pins server session-only; ordinary auto-reconnect cannot switch away while pinned server is live and passing; failure/absence failover still allowed; disconnect clears pin; UI patches rows from terminal probe events and syncs selection from connection-state.

- [ ] **Step 2: Run full JS verification**

Run `pnpm test`; expect exit 0. Optionally `NX_DAEMON=false pnpm build`; expect exit 0.

- [ ] **Step 3: Run Rust verification**

Run `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with test-only `TAURI_CONFIG`; expect PASS.

- [ ] **Step 4: Commit**

```bash
git add AGENTS.md docs/superpowers/specs/2026-12-15-manual-server-pin-design.md docs/superpowers/plans/2026-12-15-manual-server-pin.md
git commit -m "docs: document manual server pin and fresh UI data"
```
