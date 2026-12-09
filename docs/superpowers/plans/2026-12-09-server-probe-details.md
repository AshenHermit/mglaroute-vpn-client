# Server Probe Details Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show per-enabled-service latency and safe failure reasons in the server details dialog.

**Architecture:** Extend the persisted per-service probe result and live probe event with safe detail fields, expose them through the existing `profile_list` payload, and render them in `ServerDetailsDialog`. No new command, no retest button, no persisted UI state.

**Tech Stack:** Rust/Tauri, rusqlite, serde, TypeScript strict, Zod, React/Vitest.

**Spec:** `docs/superpowers/specs/2026-12-09-server-probe-details-design.md`

## Global Constraints

- Never log or expose subscription URLs, credentials, test URLs, response bodies or raw native error strings.
- Failure codes are stable safe strings: `empty_urls`, `proxy_config`, `client_config`, `request_failed`, `http_status`, `body_too_short`, `timeout`, `core_error`, `cancelled`, `not_tested`.
- Fresh passing samples set `failureCode = null`, `message = null`; fresh failed samples set a code and fixed safe message.
- SQLite migration is additive: `user_version` 5 -> 6; old rows with null detail fields must not render fabricated latency.
- React fixtures may omit `serviceResults`; native `profile_list` always emits the array.
- Keep probe busy guards, cancellation, reconnect logic and auto-sort behavior unchanged.

## Review Focus

- Legacy/null service result detail: dialog shows no invented latency — covered by Task 5 dialog test.
- Enabled service with no result: payload uses `not_tested` — covered by Task 3 `profile_list` test.
- Deep-probe short body and timeout map to distinct safe codes, not raw errors — covered by Task 2 service check tests.
- Infrastructure-failed core yields per-service `core_error`, not a generic server-only failure — covered by Task 2/4 tests.
- Cancelled probes do not overwrite/corrupt displayed detail fields — covered by Task 4 cancellation test.

---

### Task 1: Store per-service probe details

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/schema.sql`
- Modify: `apps/desktop/src-tauri/src/storage/mod.rs`
- Modify: `apps/desktop/src-tauri/src/storage/models.rs`
- Modify: `apps/desktop/src-tauri/src/storage/repos.rs`
- Test: `apps/desktop/src-tauri/src/storage/mod.rs`

**Interfaces:**
- Produces: `ProfileServiceResult { profile_id, service_profile_id, reachable, latency_ms: Option<i64>, failure_code: Option<String>, message: Option<String>, checked_at }`.
- Produces: `profile_repo::upsert_service_result(conn, profile_id, service_profile_id, reachable, latency_ms, failure_code, message, checked_at) -> Result<()>`.

- [ ] **Step 1: Write failing migration and repository tests**

Add tests asserting: migrating a v5 database sets `user_version = 6`, adds the three columns with null defaults, preserves old rows, and `list_service_results` returns the new fields after `upsert_service_result`.

- [ ] **Step 2: Run tests to verify failure**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage:: -- --test-threads=1`
Expected: compile failure from missing fields/signature.

- [ ] **Step 3: Implement additive v6 migration and repository fields**

Use `ALTER TABLE profile_service_results ADD COLUMN ... DEFAULT NULL`; update `schema.sql` and `ProfileServiceResult`; keep existing callers compiling with explicit `None` values until Task 4.

- [ ] **Step 4: Run tests to verify pass**

Run same command as Step 2. Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: persist per-service probe details"`

---

### Task 2: Return safe service check outcomes

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/service_check.rs`
- Test: `apps/desktop/src-tauri/src/probe/service_check.rs`

**Interfaces:**
- Produces: `ServiceCheckOutcome { reachable: bool, latency_ms: Option<u64>, failure_code: Option<&'static str>, message: Option<&'static str> }`.
- Produces: `check_service_profile(...) -> ServiceCheckOutcome` with same argument order as current function.

- [ ] **Step 1: Write failing service check tests**

Cover: empty URLs -> `empty_urls`; proxy/client build failure paths where injectable -> safe code; request failure -> `request_failed`; non-2xx -> `http_status`; short body -> `body_too_short`; timeout -> `timeout`; success -> reachable with positive/some latency and no failure fields. Assert no URL or native error text in `message`.

- [ ] **Step 2: Run tests to verify failure**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::service_check:: -- --test-threads=1`
Expected: compile failure from missing outcome type.

- [ ] **Step 3: Implement `ServiceCheckOutcome` and map each failure arm**

Measure elapsed time for the whole profile check with `Instant::elapsed().as_millis() as u64`; map failures to the fixed codes/messages from the spec. No error or URL interpolation.

- [ ] **Step 4: Run tests to verify pass**

Run same command as Step 2. Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: add safe service check outcomes"`

---

### Task 3: Extend probe events and profile payload

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs`
- Modify: `packages/contracts/src/schemas.ts`
- Modify: `packages/contracts/src/commands.ts`
- Test: `apps/desktop/src-tauri/src/commands/probe.rs`
- Test: `packages/contracts/src/schemas.test.ts`

**Interfaces:**
- Consumes: `ServiceCheckOutcome` from Task 2.
- Produces: `ProbeServiceResult` with `service_profile_id`, `reachable`, optional `latency_ms`, `failure_code`, `message`; `ProfilePayload.service_results` with `serviceProfileId`, `name`, `reachable`, `latencyMs`, `failureCode`, `message`, `checkedAt`.
- Produces: TS `ProfileServiceResultSchema` (optional detail fields where legacy fixtures need it) and expanded `ProfileSchema.serviceResults` (optional array for compatibility).

- [ ] **Step 1: Write failing Rust and TS tests**

Rust: `profile_list` returns one row per enabled service, using service name from storage, `not_tested` for missing result, and persisted details when present. TS: expanded schema parses a payload with `serviceResults` and rejects unknown failure status values only where enum is pinned.

- [ ] **Step 2: Run tests to verify failure**

Run Rust command from Task 1 and `pnpm vitest run packages/contracts/src/schemas.test.ts`. Expected: compile/type/assert failure.

- [ ] **Step 3: Implement extended event and payload fields**

Update `ProbeSample`, `ProbeServerEvent`, `failed_sample`, `probe_http_phase`, `persist_probe_samples`, `ProfilePayload`, `profile_list`, and Zod schemas. Existing live event consumers keep working because the new fields are additive/optional.

- [ ] **Step 4: Run tests to verify pass**

Run same commands as Step 2. Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: expose server probe details"`

---

### Task 4: Wire fresh samples into persistence and cancellation

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs`
- Test: `apps/desktop/src-tauri/src/probe/cycle.rs`

**Interfaces:**
- Consumes: repository signature from Task 1; `ServiceCheckOutcome` from Task 2; event shape from Task 3.
- Produces: fresh samples carry per-service details through event emission and `persist_probe_samples`.

- [ ] **Step 1: Write failing probe cycle tests**

Assert: a successful sample emits positive per-service `latencyMs` and null failure; a failed sample emits `core_error` details; cancel emits no new sample and does not mutate persisted details.

- [ ] **Step 2: Run tests to verify failure**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::cycle:: -- --test-threads=1`
Expected: failure from missing detail propagation.

- [ ] **Step 3: Implement detail propagation**

Use outcome fields in `probe_http_phase`; set `core_error` details in `failed_sample`; pass details to `upsert_service_result`; keep cancellation paths returning `None` before emit/persist.

- [ ] **Step 4: Run tests to verify pass**

Run same command as Step 2. Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: persist fresh probe detail samples"`

---

### Task 5: Render availability details in dialog

**Files:**
- Modify: `apps/desktop/src/features/server-list/ServerDetailsDialog.tsx`
- Modify: `apps/desktop/src/features/server-list/server-details-dialog.test.tsx`
- Modify: `apps/desktop/src-tauri/src/lib.rs` (only if command list drift test pins payload names)

**Interfaces:**
- Consumes: optional `Profile.serviceResults` from Task 3.
- Produces: dialog `Availability` section with server delay, last checked time, and one row per service: name, latency, state, failure reason.

- [ ] **Step 1: Write failing dialog tests**

Render a profile with two service results (one pass with latency, one fail with code+message) and assert visible name, latency, `ok`/`failed`, and reason text. Render a legacy profile without `serviceResults` and assert no fabricated latency or service rows.

- [ ] **Step 2: Run tests to verify failure**

Run: `pnpm vitest run apps/desktop/src/features/server-list/server-details-dialog.test.tsx`
Expected: assertion failure.

- [ ] **Step 3: Implement read-only availability section**

Use `profile.serviceResults ?? []`; show fixed safe messages; no new state, no invoke, no retest button; keep existing actions and close behavior.

- [ ] **Step 4: Run tests to verify pass**

Run same command as Step 2. Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "feat: show server availability details"`

---

### Task 6: Full verification and docs

**Files:**
- Modify: `AGENTS.md`
- Modify: `docs/superpowers/specs/2026-12-09-server-probe-details-design.md` (status `accepted`)

**Interfaces:**
- Consumes: completed Tasks 1-5.

- [ ] **Step 1: Run all JS tests**

Run: `pnpm test`
Expected: PASS.

- [ ] **Step 2: Run all Rust tests**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS.

- [ ] **Step 3: Run drift/command-list checks**

Run: `pnpm vitest run packages/contracts/src/commands.test.ts packages/contracts/src/errors.test.ts scripts/release-config.test.mjs scripts/set-version.test.mjs`
Expected: PASS.

- [ ] **Step 4: Update docs**

Set spec status `accepted`; add a short paragraph to `AGENTS.md` describing per-server per-service availability details and migration v6.

- [ ] **Step 5: Commit**

`git commit -m "docs: record server probe details pass"`
