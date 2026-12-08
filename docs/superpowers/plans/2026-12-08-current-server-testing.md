# Current Server Testing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Periodically probe only the currently connected server when enabled and proxy is on, persist the result, and reuse existing auto-switch rules.

**Architecture:** Add two settings with a v4 SQLite migration, expose them through Tauri settings payload and TS contracts, add a scheduler gate and a 1-second loop that takes the shared probe permit, and add a single-profile variant of the existing detached probe path. UI gains a switch and numeric seconds field.

**Tech Stack:** Tauri v2, Rust/tokio/rusqlite, React 18 + TypeScript strict, Zustand 5, Zod.

**Spec:** `docs/superpowers/specs/2026-12-08-current-server-testing-design.md`

## Global Constraints

- New names exactly: TS `testCurrentServerEnabled`, `testCurrentServerIntervalSeconds`; Rust/SQLite `test_current_server_enabled`, `test_current_server_interval_seconds`.
- Defaults: flag `false`; interval `30` seconds. Clamp interval to `1..=86400` on read/write; legacy `0` means `1`.
- Probe uses the existing `probe_cycle_detached` path and settings (`test_timeout_ms`, `test_concurrency`, `ping_url`, active service profiles).
- Loop runs only with flag on, `ConnectionStatus::Connected`, and `settings.system_proxy_enabled == true`.
- Loop shares `probe_permit()` and `start_probe()`/`finish_probe()` with the mass auto-test; no new event or command shape.
- Persist with `sort: false`; never call `disconnect_impl`.
- Logging rules unchanged: no subscription URLs, credentials, or raw config in logs.

## Review Focus

- Interval `0` or negative from a stored row/UI patch must not disable the loop silently or underflow; pinned by migration/default test and scheduler test.
- A stale connected id (profile absent or disabled) must not create a temporary xray core; pinned by `run_current_impl` skip test.
- Proxy disabled or Disconnected state must stop new cores even with the flag on; pinned by scheduler tests.
- Concurrent mass Run test must not start a current-server probe; pinned by permit skip test.
- A failed current sample must use existing reconnect gating (off by default) and never disconnect; pinned by existing reconnect tests plus one current-probe reconnect test.

---

### Task 1: Settings storage and contracts

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/models.rs`
- Modify: `apps/desktop/src-tauri/src/storage/schema.sql`
- Modify: `apps/desktop/src-tauri/src/storage/mod.rs`
- Modify: `apps/desktop/src-tauri/src/storage/repos.rs`
- Modify: `apps/desktop/src-tauri/src/commands/settings.rs`
- Modify: `packages/contracts/src/schemas.ts`
- Test: `apps/desktop/src-tauri/src/storage/mod.rs` (Rust unit tests), `packages/contracts/src/schemas.test.ts`

**Interfaces:**
- Produces: `Settings.test_current_server_enabled: bool`, `Settings.test_current_server_interval_seconds: i64` (clamped on read/write); `SettingsPayload` camelCase fields; `SettingsUpdatePatch` optional fields.

- [x] **Step 1: Write failing Rust migration/default test in `storage/mod.rs`**

Assert a fresh DB has `user_version = 4`, `settings_repo::get` returns `test_current_server_enabled == false` and `test_current_server_interval_seconds == 30`, and a v3 DB with `0` interval migrates to `1`.

- [x] **Step 2: Run it, confirm FAIL**

`cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::tests:: -- --test-threads=1` with test-only `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'`. Expect missing field/version mismatch.

- [x] **Step 3: Add columns, migration, model, repo mapping**

Set `PRAGMA user_version = 4`; v3→v4 `ALTER TABLE settings ADD COLUMN ... DEFAULT 0/30`; clamp on `settings_repo::get` and `settings_repo::update`; add fields to `Settings`, `Default`, SQL SELECT/INSERT/UPDATE lists, and `SettingsPayload` + `SettingsUpdatePatch`.

- [x] **Step 4: Add failing TS schema test**

In `packages/contracts/src/schemas.test.ts`: `SettingsSchema.parse` accepts the two new fields with values `false`/`30`; `SettingsPatchSchema.parse({ testCurrentServerIntervalSeconds: 30 })` equals that object and does not add defaults.

- [x] **Step 5: Update `schemas.ts` to pass**

Add boolean and `z.number().int()` fields to `SettingsSchema`; add both optional fields to `SettingsPatchSchema`.

- [x] **Step 6: Run both suites**

`pnpm vitest run packages/contracts/src/schemas.test.ts` and the Rust command from Step 2. Expected PASS.

- [ ] **Step 7: Commit**

`git add ... && git commit -m "feat: add current server test settings"`

### Task 2: Scheduler gate

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/scheduler.rs`
- Test: same file

**Interfaces:**
- Produces: `pub const CURRENT_SERVER_TEST_TICK: StdDuration = StdDuration::from_secs(1)`, `pub fn should_test_current_server(settings: &Settings, connected: bool, proxy_on: bool, last_started: Option<Instant>, now: Instant) -> bool`.

- [x] **Step 1: Write failing tests**

Assert: false when flag off, Disconnected, or proxy off; true on first eligible tick; false before `interval_seconds`; true at or after it; interval `0` behaves as `1`.

- [x] **Step 2: Run, confirm FAIL**

Same Rust command with `probe::scheduler::tests`.

- [x] **Step 3: Implement gate**

Use `Duration::seconds(settings.test_current_server_interval_seconds.clamp(1, 86400))`, `last_started` map-or-none, same Instant comparison style as `should_auto_test`.

- [x] **Step 4: Run, confirm PASS**

- [ ] **Step 5: Commit**

### Task 3: Single-profile probe path

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs`
- Test: same file

**Interfaces:**
- Produces: `pub(crate) async fn run_current_impl(state: &AppState, profile_id: &str, apply_reconnect: bool, cancel: watch::Receiver<bool>, progress: &dyn ProbeProgress) -> Result<ProbeOutcome, CommandError>`.

- [x] **Step 1: Write failing test**

With a temp SQLite DB, insert one enabled profile with a known id and settings with proxy on; call `run_current_impl` using the existing mock proxy test support; assert exactly one `probe-server` event for that id, stored latency/service result exists, and no rows for other profiles. Also test absent id returns `Ok(ProbeOutcome { tested: 0, .. })` with no core spawn.

- [x] **Step 2: Run, confirm FAIL**

Rust test filter `commands::probe::tests::current_`.

- [x] **Step 3: Implement**

Refactor `run_impl_inner` to call a shared `run_profiles_impl` taking `Vec<Profile>`; `run_current_impl` reads settings, `profile_repo::get_by_id` (or filter from `list_present_enabled`), returns early when absent/disabled/present false, then delegates with `sort: false`. Keep `apply_reconnect` argument semantics identical.

- [x] **Step 4: Run, confirm PASS**

- [ ] **Step 5: Commit**

### Task 4: Loop wiring

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs`
- Modify: `apps/desktop/src-tauri/src/lib.rs`
- Test: `commands/mod.rs` tests

**Interfaces:**
- Consumes: `should_test_current_server`, `run_current_impl`, `ReconnectProgress::new`, `state.probe_permit()`, `state.start_probe()`, `state.finish_probe()`.
- Produces: `pub async fn current_server_test_loop(state: AppState)`.

- [x] **Step 1: Write failing loop-tick test**

Factor a testable `current_server_test_tick(state, &mut last_started)` helper; assert it skips when disconnected/proxy off/flag off and starts once when enabled and due. Use existing test state helpers.

- [x] **Step 2: Run, confirm FAIL**

- [x] **Step 3: Implement loop**

1 s ticker with `MissedTickBehavior::Skip`, re-read settings each tick, read runtime connection status + profile id under short lock, call gate, take probe permit (skip if busy), `start_probe()`, set `last_started`, call `run_current_impl(..., true, ...)`, `finish_probe()` after. Spawn in `lib.rs` next to `auto_test_loop`.

- [x] **Step 4: Run, confirm PASS**

- [ ] **Step 5: Commit**

### Task 5: Settings UI

**Files:**
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx`
- Modify: `apps/desktop/src/features/settings-form/settings-form.test.tsx`
- Modify: `AGENTS.md` (status/contract note)
- Modify: `docs/superpowers/specs/2026-12-08-current-server-testing-design.md` (status `accepted`)

**Interfaces:**
- Consumes: `SettingsPatchSchema` with `testCurrentServerEnabled` and `testCurrentServerIntervalSeconds`.

- [x] **Step 1: Write failing UI test**

Render `SettingsForm` with `testCurrentServerEnabled: false`, `testCurrentServerIntervalSeconds: 30`; assert switch and numeric input exist, toggling emits patch, changing number emits numeric patch.

- [x] **Step 2: Run, confirm FAIL**

`pnpm vitest run apps/desktop/src/features/settings-form/settings-form.test.tsx`

- [x] **Step 3: Implement form fields**

Follow existing Auto test controls; patch keys exact. Disable interval input when flag off (session-only UI choice).

- [x] **Step 4: Run tests, then full suites**

`pnpm test`, Rust tests with test-only `TAURI_CONFIG`. Expected PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: periodic current server testing"`
