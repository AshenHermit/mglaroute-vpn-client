# Instant failover without auto reconnect — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `Reconnect instantly on failed test` switch away from a failed connected server even when `Auto reconnect enabled` is off.

**Architecture:** `ReconnectProgress` already evaluates per-server probe events and switches through `apply_probe_switch_plan`. Change only the instant-failover gate inside `probe_switch_plan`; leave the vanished-server path and periodic `apply_reconnect` gated by `auto_reconnect_enabled`.

**Tech Stack:** Rust/Tauri commands, Tokio tests, Markdown acceptance checklist.

**Spec:** `docs/superpowers/specs/2026-12-08-current-server-testing-design.md`

## Global Constraints

- No new setting, command, Tauri event, SQLite column, or migration.
- `Auto reconnect enabled` remains required for periodic best-server switching.
- `Reconnect instantly on failed test` is sufficient for failed-current-server failover in both current-server and mass probes.
- Failed-test failover ignores cooldown and never disconnects; with no passing candidate, connection stays up.
- Target must still be a present, enabled subscription server at plan application time.
- Keep logs secret-free; no raw config, URL, token, or subscription data in test output or logs.

## Review Focus

- `auto_reconnect_enabled=false` + `reconnect_instant_on_failed_test=true` + failed current server + cached passing server ⇒ switch to best cached passing server. Pinned by `failed_current_server_probe_switches_to_cached_passing_server_without_auto_reconnect`.
- `auto_reconnect_enabled=false` + `reconnect_instant_on_failed_test=false` + failed current server ⇒ no switch. Covered by the existing no-switch tests for current-server probes with `RecordingProgress`.
- `auto_reconnect_enabled=true` + failed current server + no passing candidate ⇒ no disconnect, connection stays up. Covered by existing failed-current-server tests.
- `auto_reconnect_enabled=false` + missing current server + fresh passing sample ⇒ no vanished-server switch; this path remains under the auto-reconnect gate. Covered by existing `ReconnectProgress` / vanished-server tests.
- Mass probe with failed current server and instant toggle on but auto-reconnect off ⇒ same switch path as current-server probe. Covered by direct `probe_switch_plan` / `reconnect_on_failed_test` unit style.

---

### Task 1: Gate instant failover independently

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs:228-238`
- Test: `apps/desktop/src-tauri/src/commands/probe.rs` module `tests`

**Interfaces:**
- Consumes: `probe_switch_plan(state: &AppState, settings: &Settings, event: &ProbeServerEvent, failed_test: bool) -> Result<Option<ProbeSwitchPlan>, CommandError>`
- Produces: same signature; `failed_test=true` no longer checks `settings.auto_reconnect_enabled`, while `failed_test=false` still does.

- [ ] **Step 1: Write the failing regression test**

Add `#[tokio::test] async fn failed_current_server_probe_switches_to_cached_passing_server_without_auto_reconnect()` next to the existing `failed_current_server_probe_switches_to_cached_passing_server`.

Copy the existing test setup, with these differences:
- set `settings.auto_reconnect_enabled = false`;
- keep `settings.reconnect_instant_on_failed_test = true`;
- seed `fast` as a cached passing result and `current` as the connected failing server;
- use `ReconnectProgress::new(state.clone(), settings)` with `run_current_impl`;
- poll live runtime until `connection.profile_id == Some("fast")`, deadline 5 s.

The test must assert `outcome.tested == 1` and `runtime.connection.status == ConnectionStatus::Connected` after the switch.

- [ ] **Step 2: Run the test to verify it fails**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml failed_current_server_probe_switches_to_cached_passing_server_without_auto_reconnect -- --exact --nocapture --test-threads=1
```

Expected: FAIL because no switch happens; runtime stays on `"current"`.

- [ ] **Step 3: Implement the minimal fix**

In `apps/desktop/src-tauri/src/commands/probe.rs`, change `probe_switch_plan` so terminal-status validation is common, then:

- for `failed_test == true`: do not check `settings.auto_reconnect_enabled`;
- for `failed_test == false`: keep the current `settings.auto_reconnect_enabled` check before evaluating the vanished-server path.

Keep all other gates unchanged: connected state, current id matching event id for failed tests, `reconnect_instant_on_failed_test`, `is_failed_sample`, cached/fresh candidates, and target revalidation.

- [ ] **Step 4: Run new and nearby tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml failed_current_server_probe_switches_to_cached_passing_server_without_auto_reconnect -- --exact --nocapture --test-threads=1
```

Expected: PASS.

Then run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe -- --test-threads=1
```

Expected: all probe-related tests PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/probe.rs
git commit -m "fix(probe): allow instant failover without auto reconnect"
```

### Task 2: Align spec and manual checklist

**Files:**
- Modify: `docs/superpowers/specs/2026-12-08-current-server-testing-design.md`
- Modify: `docs/e2e-checklist.md`

**Interfaces:**
- Consumes: implementation behavior from Task 1.
- Produces: updated operator-facing acceptance criteria.

- [ ] **Step 1: Update current-server testing spec**

Replace the goal bullet that lists `auto_reconnect_enabled` as an existing rule for failed current-server failover with wording:

- failed current-server failover uses cached passing results and is gated by `reconnect_instant_on_failed_test`;
- `auto_reconnect_enabled` remains the gate only for periodic best-server switching and the vanished-server path.

Update the decision bullet for `run_current_impl` so it no longer says failed-current-server switching is jointly gated by auto reconnect.

- [ ] **Step 2: Update e2e checklist**

In `docs/e2e-checklist.md` periodic current-server testing step 3, change the expectation so:

- `Reconnect instantly on failed test` on ⇒ switch to best cached passing server without waiting for cooldown, regardless of `Auto reconnect enabled`;
- instant failover off and auto reconnect off ⇒ current connection stays up;
- auto reconnect on without instant failover ⇒ normal cooldown rules apply.

- [ ] **Step 3: Verify docs**

Run:

```powershell
git diff --check
```

Expected: no whitespace errors.

- [ ] **Step 4: Commit**

```bash
git add docs/superpowers/specs/2026-12-08-current-server-testing-design.md docs/e2e-checklist.md
git commit -m "docs: clarify instant failover gating"
```

### Task 3: Full verification

**Files:**
- None.

**Interfaces:**
- Consumes: committed changes from Tasks 1 and 2.
- Produces: verification evidence.

- [ ] **Step 1: Run full Rust suite**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: all tests pass.

- [ ] **Step 2: Run JS suite**

Run:

```powershell
pnpm test
```

Expected: all Nx projects and script tests pass.

- [ ] **Step 3: Check working tree**

Run:

```bash
git status --short
```

Expected: clean working tree.

## Self-Review

- Spec intent covered: current-server failed sample with instant failover on switches from cached passing candidates.
- Mass probe path covered: same `probe_switch_plan` function is used by `ReconnectProgress::on_server` for both mass and single-server cycles.
- No new contract/storage/column/command.
- Auto-reconnect and vanished-server rules remain gated.
- Cooldown bypass remains restricted to failed-test switches.
- No disconnect path added.
