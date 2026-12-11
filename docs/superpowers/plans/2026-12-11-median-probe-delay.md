# Median Probe Delay Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Replace min-positive ping delay with a median of positive ping samples and reachable aggregate service-profile samples, while keeping existing contracts and reachability gates unchanged.

**Architecture:** Add pure `u64` median/ping-sample helpers in `probe/delay.rs`; change `probe_http_phase` to merge ping samples with only reachable service aggregate latencies and assign the resulting median to `ProbeSample.latency_ms`. Existing event, storage, UI and reconnect pipelines propagate that single value unchanged.

**Tech Stack:** Rust, Tokio, Tauri, reqwest, SQLite, Vitest/React, pnpm/Nx.

**Spec:** `docs/backlog/2026-12-11-connection-and-testing-improvements-ready-spec.md`; also `docs/superpowers/specs/2026-11-24-mglaroute-vpn-client-design.md`, `docs/superpowers/specs/2026-11-25-v2rayn-parity-connect-probe-design.md`, `docs/superpowers/specs/2026-12-09-service-body-deep-probe-design.md`, `docs/superpowers/specs/2026-12-10-pretty-service-profiles-design.md`.

## Global Constraints

- Keep explicit-proxy-only probing and ignore environment/system proxy variables.
- Keep the ping URL semantics: 2 GETs to `generate_204`-style URL; timeout unchanged.
- Keep `ProbeServerEvent`/`ProbeResult`/`Profile` contracts unchanged; no new event field or Tauri command.
- Keep `ProbeServiceResult` unchanged and keep per-service details in SQLite/UI; no per-URL latency fields.
- Keep reachability unchanged: positive median/positive ping and all enabled service profiles reachable remain required.
- No SQLite migration and no raw sample-array persistence. Old `profiles.latency_ms` values remain final until next probe.
- Failed ping attempts remain excluded. Failed/timeout service outcomes remain excluded from median samples.
- Failed ping with passing services produces `None`; service-only delay is not allowed.
- Use exactly two positive ping samples plus one aggregate latency per enabled reachable service profile.
- Use integer floor-average for even counts: `(left + right) / 2`; `u64` arithmetic, no floats.
- Keep UI labels `Delay`/`Latency`; do not rename or add a median contract field.
- No URL, body, raw config or credential in logs/tests/events.

## Review Focus

- **Only one positive ping:** two-GET exhaustion must preserve `None`/single-sample behavior and not invent a second value. Task 1 test pins this.
- **Failed service with elapsed/timeout time:** must not contaminate the median. Task 2 pins reachable-only inclusion.
- **Even median overflow:** large `u64` values must not overflow before averaging. Task 1 pins `(large/2)+(large/2)+...` or equivalent exact floor-average.
- **No ping but passing services:** median must stay `None` and server remain failed. Task 2 pins this.
- **Legacy persisted delay:** old rows remain displayable and rankable with no migration. Task 4 documentation/test pins no storage schema change.

---

### Task 1: Median and Ping-Sample Helpers

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/delay.rs`
- Test: `apps/desktop/src-tauri/src/probe/delay.rs`

**Interfaces:**
- Consumes: `std::time::{Duration, Instant}`, existing reqwest explicit-proxy setup.
- Produces:
  - `pub fn median_latency(samples: &[u64]) -> Option<u64>`
  - `pub async fn measure_delay_samples(proxy_url: &str, ping_url: &str, timeout: Duration) -> Vec<u64>`
  - `pub async fn measure_delay(...) -> Option<u64>` remains public and calls the median helper over `measure_delay_samples`.

- [x] **Step 1: Write failing tests for median edge cases**

Add tests to `delay.rs::tests` asserting:

```rust
assert_eq!(median_latency(&[]), None);
assert_eq!(median_latency(&[34]), Some(34));
assert_eq!(median_latency(&[1600, 34, 33]), Some(34));
assert_eq!(median_latency(&[34, 1600]), Some(817));
assert_eq!(median_latency(&[50, 50, 50]), Some(50));
assert_eq!(median_latency(&[0, 34]), Some(17));
assert_eq!(median_latency(&[u64::MAX - 1, u64::MAX]), Some(u64::MAX - 1));
```

Add `zero` to the median helper's test dataset because the acceptance list requires zero handling. The helper does not filter zero; callers supply only positive ping and reachable service samples.

- [x] **Step 2: Run the failing test**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::delay::tests::median_latency -- --test-threads=1
```

Expected: FAIL with missing `median_latency`.

- [x] **Step 3: Add ping-sample and median implementation**

Implement `median_latency(samples: &[u64]) -> Option<u64>` sorted ascending; odd returns the middle; even computes floor `(left / 2) + (right / 2) + ((left % 2 + right % 2) / 2)` to avoid overflow. Empty returns `None`. This exact formula still yields floor-average and is overflow-safe.

Implement `measure_delay_samples` with the existing 2-attempt loop, explicit proxy, positive elapsed filtering and error logging unchanged. Change `measure_delay` to `median_latency(&measure_delay_samples(...).await)`.

Update `delay_uses_min_positive_ms` to assert median semantics: for mocks that may return equal positive samples it proves only positive; add deterministic helper tests for cardinality. Keep `delay_ignores_environment_proxy` and `delay_timeout_returns_none` unchanged in behavior.

- [x] **Step 4: Run delay tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::delay::tests -- --test-threads=1
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/probe/delay.rs
git commit -m "feat: add median probe delay samples"
```

### Task 2: Mixed Median in Probe HTTP Phase

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs:517-549`
- Modify: `apps/desktop/src-tauri/src/probe/mod.rs:8-15` only if exporting helper functions is required
- Test: `apps/desktop/src-tauri/src/probe/cycle.rs`

**Interfaces:**
- Consumes:
  - `measure_delay_samples(proxy_url, ping_url, timeout)` from `probe/delay.rs`.
  - `check_service_profile(...) -> ServiceCheckOutcome` with `reachable`, `latency_ms`.
  - `median_latency`.
- Produces:
  - `ProbeSample.latency_ms: Option<u64>` containing the median of:
    - exactly the positive ping samples;
    - plus `outcome.latency_ms` only when `outcome.reachable` is true.

- [x] **Step 1: Add failing cycle tests**

In `probe/cycle.rs::tests`, add/modify tests that use an injected HTTP phase/transport result. Add assertions for:

1. Positive ping samples `34` and service aggregate `1600` produce `Some(817)` as the final `ProbeSample.latency_ms` in a deterministic unit test or pure aggregation helper.
2. Two positive ping samples `34,33` and one reachable service `1600` produce `Some(34)`.
3. One positive ping `34` and two reachable services `1600,1600` produce `Some(1600)`.
4. No enabled service profiles with ping samples `34,33` produce `Some(33)`.
5. One passing ping `34` but one failed/timeout service carrying elapsed `1600` returns `ProbeSample.latency_ms=Some(34)` from the median helper and `reachable=false` from the existing reachability gate.
6. Passing services with no positive ping produce `None` and `passes_all` remains false.

For test isolation, introduce a small pure helper in `cycle.rs` named `median_probe_latency(ping_samples: &[u64], service_results: &[ProbeServiceResult]) -> Option<u64>` and test it directly.

- [x] **Step 2: Run the targeted tests to verify failure**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::cycle::tests::median_probe_latency -- --test-threads=1
```

Expected: FAIL with missing `median_probe_latency`.

- [x] **Step 3: Implement mixed aggregation**

Add:

```rust
fn median_probe_latency(ping_samples: &[u64], service_results: &[ProbeServiceResult]) -> Option<u64>
```

When `ping_samples.is_empty()`, return `None` before considering service samples. Otherwise clone positive ping samples and append `latency_ms` only from `ProbeServiceResult { reachable: true, .. }` when positive. Return `median_latency(&samples)`; no per-URL samples and no failed-service elapsed values.

In `probe_http_phase`, replace `let latency_ms = measure_delay(...)` with `measure_delay_samples(...)`; build `service_results` first, then set `latency_ms = median_probe_latency(&ping_samples, &service_results)`.

Keep `passes_all` unchanged. It must still require `latency_ms.is_some()` and all `service_results.reachable`, including the case of no enabled services.

- [x] **Step 4: Run cycle tests**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::cycle::tests -- --test-threads=1
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/probe/cycle.rs apps/desktop/src-tauri/src/probe/mod.rs
git commit -m "feat: median mixed ping and service latency"
```

### Task 3: Propagation, Sorting and Reconnect Regression Tests

**Files:**
- Modify tests only in:
  - `apps/desktop/src-tauri/src/probe/cycle.rs`
  - `apps/desktop/src-tauri/src/reconnect.rs`
  - `apps/desktop/src-tauri/src/commands/probe.rs`
  - `apps/desktop/src/stores/app.store.test.tsx`
  - `apps/desktop/src/features/server-table/server-table.test.tsx`
  - `apps/desktop/src/features/connection-panel/connection-panel.test.tsx`
- No contract/schema file changes.

**Interfaces:**
- Consumes: `ProbeSample.latency_ms`, event `latencyMs`, and stored `profiles.latency_ms` as the existing integer.
- Produces: no new interface; all existing consumers receive the median integer exactly as before.

- [x] **Step 1: Update cycle sorting tests**

In `cycle.rs`, update exact-delay expectations that previously encoded ping-min semantics. Add a test `probe_cycle_sorts_failed_last_and_median_before_legacy_min` asserting passing median `34` sorts before median `817`, while failed remains last.

Keep infrastructure failures, cancellation and partial persistence assertions unchanged.

- [x] **Step 2: Update reconnect test fixtures**

In `reconnect.rs` and `commands/probe.rs`, add or update fixtures so candidate selection uses `817` versus `34` consistently. Add assertions:

- lowest positive median wins;
- a failed median `None`/`0` remains excluded;
- instant-failover uses the event median, not a stale SQLite value;
- current-probe and mass candidate isolation remains unchanged.

No production reconnect change is allowed in this task.

- [x] **Step 3: Update frontend-facing assertions**

In `app.store.test.tsx`, `server-table.test.tsx`, and `connection-panel.test.tsx`, replace only exact delay fixtures that become semantically median values. Add at least one assertion in `server-table.test.tsx` for two passing rows where `34` must precede `817` and failed remains last.

Do not add any `median` label or new schema field.

- [x] **Step 4: Run affected suites**

Run:

```powershell
pnpm test
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: all affected tests pass.

- [x] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/probe/cycle.rs apps/desktop/src-tauri/src/reconnect.rs apps/desktop/src-tauri/src/commands/probe.rs apps/desktop/src/stores/app.store.test.tsx apps/desktop/src/features/server-table/server-table.test.tsx apps/desktop/src/features/connection-panel/connection-panel.test.tsx
git commit -m "test: cover median delay ranking"
```

### Task 4: Documentation and Compatibility Lock

**Files:**
- Modify:
  - `docs/superpowers/specs/2026-11-24-mglaroute-vpn-client-design.md:58-59,211-216,259`
  - `docs/superpowers/specs/2026-11-25-v2rayn-parity-connect-probe-design.md:126-128`
  - `AGENTS.md:438-440`
  - Relevant accepted docs only where they state min-positive ping as current behavior.
- Test: repository tests plus a storage migration assertion.

**Interfaces:**
- Consumes: existing SQLite schema `user_version = 9`, existing `profiles.latency_ms` integer.
- Produces: documentation stating final integer median semantics; no schema/API change.

- [x] **Step 1: Add compatibility lock test**

In `apps/desktop/src-tauri/src/storage/repos.rs` tests, keep/add a test that inserts a legacy `profiles.latency_ms = Some(42)` and verifies it remains `Some(42)` through `profile` listing; add no migration or `ALTER TABLE`.

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::repos::tests::profile_upsert_preserves_latency -- --test-threads=1
```

Expected: PASS and no migration files/table changes.

- [x] **Step 2: Update accepted documentation**

Replace only current-delay statements. Document:

- Two positive ping samples + one aggregate latency per enabled reachable service profile.
- Failed ping attempts excluded.
- Failed/timeout service outcomes excluded from median but still make server unreachable.
- Even count uses floor average.
- Ping failure still yields `None`, regardless of passing services.
- Existing UI labels remain `Delay`/`Latency`.
- Old persisted values remain final old/new values until next probe; no migration.

In `AGENTS.md`, replace вЂњmin positive msвЂќ with вЂњmedian over positive ping and reachable service-profile measurements.вЂќ

- [x] **Step 3: Run full verification**

Run:

```powershell
pnpm test
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: both suites pass.

- [x] **Step 4: Commit**

```bash
git add docs/superpowers/specs/2026-11-24-mglaroute-vpn-client-design.md docs/superpowers/specs/2026-11-25-v2rayn-parity-connect-probe-design.md AGENTS.md apps/desktop/src-tauri/src/storage/repos.rs
git commit -m "docs: document median probe delay"
```

### Task 5: Manual Mixed-Probe Acceptance

**Files:**
- No code file required.
- Verify existing UI and backend paths.

**Interfaces:**
- Existing `profile_list`, `probe-server`, row table and connection panel show one median integer.

- [ ] **Step 1: Build or start desktop dev app**

Use existing desktop launch workflow with a real xray binary. Import a subscription and configure ping around `34 ms` plus one deep-probe service around `1600 ms`.

- [ ] **Step 2: Run test and verify numbers**

After a probe run, confirm:

- If exactly one ping sample succeeds, displayed Delay is `817` under floor-average.
- Per-service Availability still shows the existing `1600 ms` aggregate result.
- Server sorting rank follows median `817` and `34` examples.
- A failed/timeout service remains unreachable and contributes no median value.
- Zero, one, two and three enabled service profiles produce the documented cardinality behavior.

- [ ] **Step 3: Verify cancellation and reconnect isolation**

Stop test during a mixed HTTP run and confirm partial samples persist as existing behavior. Confirm mass/current probe isolation, instant failover and auto-sort still use the existing median integer.

- [ ] **Step 4: Record verification evidence**

Save command/test output in session notes; do not add sample values or URLs to repository logs.

