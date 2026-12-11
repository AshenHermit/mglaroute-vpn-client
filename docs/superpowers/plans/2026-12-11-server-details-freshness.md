# Server Details Freshness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Keep server details live and authoritative after manual, auto, and current-server probes without stale snapshots or race regressions.

**Architecture:** The Servers page will retain only a selected profile id and resolve the dialog profile from the Zustand store; probe terminal events patch fast row fields, while a detail-only `profile_list` merge refreshes `serviceResults` and `checkedAt` after mass and current completion. Rust will keep current `testing` immediate, buffer current terminal events until SQLite persistence completes, then emit the terminal event and run existing reconnect decisions.

**Tech Stack:** React 19, TypeScript strict, Zustand 5, Vitest, Tauri 2, Rust, rusqlite, existing Tauri invoke/event contracts.

**Spec:** `docs/backlog/2026-12-11-connection-and-testing-improvements-ready-spec.md` вЂ” Item 1

## Global Constraints

- No new Tauri command, Tauri event name, event payload shape, SQLite migration, or `user_version` change.
- Live details must come from the existing `profile_list` payload; event payloads cannot synthesize `checkedAt` or service names.
- Never render subscription URL, credential, raw config, native error text, or body text in details/tests/logs.
- `ServerTable` pending-placeholder behavior remains unchanged; only details freshness and live profile resolution change.
- Probe-driven refreshes merge `serviceResults` and `checkedAt` only; they must not replace row `latencyMs` or `reachable` after a newer probe patch.
- Cancelled mass runs keep prior details for unprobed rows and merge only persisted completed samples.
- Current-scope events patch only the current row; no mass `probe-progress`, `probeResultIds`, or `probe-finished` state is created.
- `0` enabled service profiles display exactly `No enabled service profiles`; a persisted `checkedAt` still decides overall `ok`/`failed` from `reachable`.
- `not_tested` service state remains exactly `not tested yet`; its fixed text remains `No saved result for this service`.

## Review Focus

- **Dialog opened during a running probe:** row can become `ok` while details are still old. Test live-store resolution and post-run merge in `server-details-dialog.test.tsx` and `app.store.test.tsx`.
- **Late `profile_list` response wins an older snapshot:** backend detail response after a newer terminal event must not overwrite `latencyMs` or `reachable`. Pin per-profile patch sequences in `app.store.test.tsx`.
- **Current probe and mass probe overlap:** current terminal refresh must not clear mass highlights, result ids, or emit mass `probe-finished`. Pin store and Rust tests in `app.store.test.tsx` and `commands/probe.rs`.
- **Cancelled mass run:** completed samples refresh, unprobed rows retain prior details. Pin partial-persistence behavior in `cycle.rs` and detail merge in `app.store.test.tsx`.
- **Zero enabled services:** dialog must use `checkedAt`/`reachable` and show `No enabled service profiles`, never blanket `not tested yet`. Pin in `server-details-dialog.test.tsx`.

---

### Task 1: Add race-safe authoritative detail refresh to the app store

**Files:**
- Modify: `apps/desktop/src/stores/app.store.ts:15-195`
- Modify: `apps/desktop/src/stores/app.store.ts:197-307`
- Test: `apps/desktop/src/stores/app.store.test.tsx`

**Interfaces:**
- Consumes: existing `invoke("profile_list")`, `ProbeServerEventInput`, `Profile`, `ProbeResult`, `setProfiles`.
- Produces: `AppStore.profileProbePatchSequences: Record<string, number>`; `AppStore.refreshProfileDetails(profileId?: string): void`; terminal probes increment the selected row sequence.
- `refreshProfileDetails(profileId?: string): void` refreshes only detail fields for `profileId`, or all profiles when omitted.
- A probe-driven response merges only `serviceResults` and `checkedAt`; existing `latencyMs` and `reachable` remain local unless no probe sequence changed.

- [x] **Step 1: Add store tests for mass finish and current terminal refresh**

In `apps/desktop/src/stores/app.store.test.tsx`, add tests that:
1. `setProbeFinished({ tested, sorted, finishedAt, cancelled: false })` calls `invoke("profile_list")`, and the resolved row replaces stale `serviceResults`/`checkedAt` while preserving fast-patched `latencyMs`/`reachable`.
2. A current terminal `setProbeServer({ scope: "current", status: "done", profileId: "p-1", latencyMs: 21, serviceResults: [...] })` calls `invoke("profile_list")` and refreshes only `p-1` detail fields, with `p-2` unchanged.
3. Cancelled mass finish refreshes partial persisted rows and leaves unprobed detail fields unchanged.

Use exact assertions: for `p-1`, backend `latencyMs: 99`, `reachable: false`, `checkedAt: "2026-12-11T00:00:00Z"`, `serviceResults: [{ serviceProfileId: "svc-1", name: "Fresh", reachable: true, latencyMs: 18, failureCode: null, message: null, checkedAt: "2026-12-11T00:00:00Z" }]`; after merge, local `latencyMs: 21`, `reachable: true`, but backend detail fields win.

- [x] **Step 2: Run store tests and verify they fail**

Run: `pnpm --filter @mglaroute/desktop test -- app.store.test.tsx`
Expected: FAIL because `refreshProfileDetails` and authoritative refresh behavior do not exist.

- [x] **Step 3: Add per-profile patch sequences and refresh helper**

In `apps/desktop/src/stores/app.store.ts`, add `profileProbePatchSequences: Record<string, number>` and `refreshProfileDetails(profileId?: string): void` to `AppStore`.

Initialize `profileProbePatchSequences` to `{}`.

On terminal `done`/`failed` probe events, increment `profileProbePatchSequences[event.profileId]` before patching `profiles`. On `cancelled`, do not increment; cancelled events retain prior row values and details.

Implement `refreshProfileDetails(profileId?: string): void` by:
1. snapshotting `{ [id]: sequence }` for the requested profile ids before invoking `profile_list`;
2. resolving rows;
3. merging on each row only when the sequence snapshot equals the current sequence;
4. replacing only `serviceResults` and `checkedAt`, never replacing `latencyMs`, `reachable`, or other profile fields;
5. silently ignoring invoke/reduced failures.

- [x] **Step 4: Wire mass and current refresh endings**

In `setProbeFinished`, call `refreshProfileDetails()` after setting run state.

In `setProbeServer`, call `refreshProfileDetails(event.profileId)` only for current-scope terminal `done`/`failed` events, after the probe row patch.

Do not call detail refresh for mass terminal events here; `setProbeFinished` owns mass end refresh. Do not call refresh for `testing` or `cancelled`.

- [x] **Step 5: Add race test and verify store suite**

In `apps/desktop/src/stores/app.store.test.tsx`, add a deferred `profile_list` test: capture backend promise for `p-1`, emit a newer `done` terminal event after the invocation starts, resolve old backend details, and assert `latencyMs`/`reachable` remain from the newer event while old `serviceResults`/`checkedAt` do not overwrite the row.

Run: `pnpm --filter @mglaroute/desktop test -- app.store.test.tsx`
Expected: PASS; store suite proves authoritative detail merge and race safety.

### Task 2: Make server details resolve live profile state and handle empty services

**Files:**
- Modify: `apps/desktop/src/features/server-list/ServerDetailsDialog.tsx:6-123`
- Modify: `apps/desktop/src/pages/Servers.tsx:20-201`
- Test: `apps/desktop/src/features/server-list/server-details-dialog.test.tsx`
- Test: `apps/desktop/src/pages/Servers.test.tsx`

**Interfaces:**
- Consumes: `useAppStore((store) => store.profiles)` and `useAppStore((store) => store.serviceProfiles)`.
- Produces: `ServerDetailsDialogProps.profileId: string | null` replacing `profile: Profile | null`.
- Component resolves `profile = profiles.find((candidate) => candidate.id === profileId) ?? null`.
- `Servers` owns `detailsProfileId: string | null`, not `detailsProfile: Profile | null`.

- [x] **Step 1: Rewrite dialog tests for live id and empty-services state**

In `apps/desktop/src/features/server-list/server-details-dialog.test.tsx`, replace direct profile-object setup with store setup and add:
1. render `profileId="p-1"`; mutate `useAppStore` profile to fresh `latencyMs`, `reachable`, `checkedAt`, and `serviceResults`; assert the open dialog updates without remounting.
2. with `serviceProfiles: []`, `checkedAt: "2026-12-11T00:00:00Z"`, `reachable: true`, assert State `ok`, `Last checked` real time text, and exact `No enabled service profiles`.
3. with `serviceProfiles: []`, `checkedAt: null`, assert State `not tested yet` and `No enabled service profiles`.
4. keep existing no invented details test, but assert exact missing text `No saved result for this service` for an enabled service with `failureCode: "not_tested"`.

- [x] **Step 2: Run focused dialog tests and verify they fail**

Run: `pnpm --filter @mglaroute/desktop test -- server-details-dialog.test.tsx`
Expected: FAIL because dialog still requires a frozen `profile` prop and lacks live/no-services behavior.

- [x] **Step 3: Implement live dialog resolution and overall state**

Change `ServerDetailsDialogProps` to:
```ts
export type ServerDetailsDialogProps = {
  profileId: string | null;
  connected: boolean;
  favorite: boolean;
  onClose: () => void;
  onSetActive: (id: string) => void;
  onToggleFavorite: () => void;
};
```

In `ServerDetailsDialog`, read live profiles and service profiles from `useAppStore`; resolve by `profileId`; return `null` for no match.

Set `enabledServiceCount = serviceProfiles.filter((profile) => profile.isEnabled).length`.

Set overall state:
- if `profile.serviceResults?.length` > 0: `profile.reachable ? "ok" : "failed"`;
- else if `profile.checkedAt`: `profile.reachable ? "ok" : "failed"`;
- else `"not tested yet"`.

If `enabledServiceCount === 0`, render exact text `No enabled service profiles` below Availability facts. Keep fixed per-service `not_tested` rendering unchanged.

- [x] **Step 4: Convert Servers page to details id and add live-dialog test**

In `apps/desktop/src/pages/Servers.tsx`, replace `detailsProfile: Profile | null` with `detailsProfileId: string | null`.

Set `onOpenDetails` to receive the clicked profile and store `profile.id`.

Resolve live profile:
```ts
const detailsProfile = profiles.find((profile) => profile.id === detailsProfileId) ?? null;
```

Pass `profileId={detailsProfileId}` to `ServerDetailsDialog`; keep existing connected/favorite/set-active behavior based on resolved `detailsProfile`.

In `Servers.test.tsx`, add an open-dialog test that updates `useAppStore` profile detail fields after the dialog opens and asserts the Availability text updates while the dialog remains open.

- [x] **Step 5: Run focused UI tests**

Run: `pnpm --filter @mglaroute/desktop test -- server-details-dialog.test.tsx Servers.test.tsx`
Expected: PASS; live profile id, open-dialog updates, no-services copy, and missing-service text pass.

### Task 3: Move current terminal probe emission after SQLite persistence

**Files:**
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs:155-169`
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs:324-388`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs:531-643`
- Test: `apps/desktop/src-tauri/src/commands/probe.rs:1521-1848`
- Test: `apps/desktop/src-tauri/src/probe/cycle.rs:1180-1452`

**Interfaces:**
- Consumes: existing `ProbeProgress::on_server`, `persist_probe_samples`, `run_profiles_impl`, `ProbeServerEvent`, `ProbeScope`, `ProbeOutcome`.
- Produces: default `ProbeProgress::on_persisted(&self) -> ()`; current `ReconnectProgress` buffers terminal events and emits/flips reconnect decisions in `on_persisted`.
- No Rust payload field or payload schema changes.

- [x] **Step 1: Add Rust failing tests for persistence order**

In `apps/desktop/src-tauri/src/commands/probe.rs`, add or update tests using `RecordingProgress` so:
1. current `testing` is emitted immediately;
2. current terminal event is absent until `on_persisted()` is called;
3. after `on_persisted()`, exactly one terminal event is emitted and no `probe-finished` is emitted;
4. an input-error/absent current profile still emits exactly one terminal `probe-finished` only through existing error path and emits no mass state.

In `apps/desktop/src-tauri/src/probe/cycle.rs`, assert existing cancelled partial persistence test still sees samples persisted before `on_persisted()`/`on_finished()`.

- [x] **Step 2: Run Rust focused tests and verify they fail**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::commands::tests:: -- --test-threads=1`
Expected: existing or exact test fails until terminal buffering/persist hook is implemented.

- [x] **Step 3: Add persistence hook to progress trait**

In `apps/desktop/src-tauri/src/probe/cycle.rs`, add to `ProbeProgress`:
```rust
fn on_persisted(&self) {}
```

Keep `SilentProgress` and every existing implementation source-compatible through the default method.

At the end of `persist_probe_samples`, after all `set_result`/`upsert_service_result` writes and optional sorting, call `progress.on_persisted()` before `progress.on_finished(&outcome)`.

- [x] **Step 4: Buffer current terminal events and release them after persistence**

In `ReconnectProgress`, add `pending_current_events: std::sync::Mutex<Vec<ProbeServerEvent>>`.

Initialize it in `new` and `current`.

Keep mass behavior unchanged:
- Mass `on_server` emits via `TauriProgress::on_server(event)` immediately and retains existing terminal reconnect dispatch.
- Current `on_server`: emit `testing` immediately with `scope: Current`; buffer terminal `Done`/`Failed`/`Cancelled`; do not emit terminal immediately.

Extract existing terminal reconnect dispatch into a private method/function used from mass `on_server` and current `on_persisted`.

Implement `on_persisted`:
1. if `scope == Current`, drain `pending_current_events`;
2. for each terminal event, emit one row-patch-only `probe-server` event with `scope: Current`;
3. run the existing `probe_switch_plan`/`apply_probe_switch_plan` logic;
4. do not call `on_finished` or emit `probe-finished`.

Keep `on_finished` mass-only.

- [x] **Step 5: Run Rust persistence and reconnect tests**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS, including existing persistence, reconnect, and current-scope tests.

### Task 4: Add end-to-end frontend coverage and final verification

**Files:**
- Modify: `apps/desktop/src/stores/app.store.test.tsx`
- Modify: `apps/desktop/src/features/server-list/server-details-dialog.test.tsx`
- Modify: `apps/desktop/src/pages/Servers.test.tsx`
- Modify: `apps/desktop/src-tauri/src/commands/probe.rs` only if test gaps require Rust ordering coverage

**Interfaces:**
- Consumes: exact store actions and dialog id props from Tasks 1-3.
- Produces: tests proving Item 1 acceptance criteria; no new public contracts.

- [x] **Step 1: Add manual/auto/current open-dialog assertions**

In `apps/desktop/src/pages/Servers.test.tsx`, add tests:
1. Open details for `p-1`, emit mass terminal `done` for `p-1`, emit `probe-finished({ cancelled:false })`, resolve `profile_list` with fresh detail fields, and assert the open dialog shows fresh State/per-service/checkedAt.
2. Open details for `p-1`, emit current terminal `done`, resolve `profile_list`, and assert only `p-1` detail fields update and mass `probeTestingIds`/`probeResultIds` remain unchanged.
3. Cancelled mass finish: resolve partial backend rows and assert an unprobed row's detail fields remain exactly its old snapshot.

- [x] **Step 2: Run desktop test suite**

Run: `pnpm --filter @mglaroute/desktop test`
Expected: PASS.

- [x] **Step 3: Run workspace tests**

Run: `pnpm test`
Expected: PASS; contracts, settings, store, dialog, and server suites remain green.

- [x] **Step 4: Run Rust suite only if ordering hook changed**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS. Existing cancellation partial persistence and current/mass reconnect tests remain green.

- [x] **Step 5: Inspect diff and commit**

Run: `git diff --stat; git diff -- apps/desktop/src/stores/app.store.ts apps/desktop/src/pages/Servers.tsx apps/desktop/src/features/server-list/ServerDetailsDialog.tsx apps/desktop/src-tauri/src/probe/cycle.rs apps/desktop/src-tauri/src/commands/probe.rs`
Verify: no secret/config text, no contract payload changes, no schema/migration changes, no pending-placeholder changes, and no full replacement of `profiles` by probe-driven refresh.

```bash
git add apps/desktop/src/stores/app.store.ts apps/desktop/src/stores/app.store.test.tsx apps/desktop/src/pages/Servers.tsx apps/desktop/src/pages/Servers.test.tsx apps/desktop/src/features/server-list/ServerDetailsDialog.tsx apps/desktop/src/features/server-list/server-details-dialog.test.tsx apps/desktop/src-tauri/src/probe/cycle.rs apps/desktop/src-tauri/src/commands/probe.rs
git diff --cached --stat
git diff --cached --check
git commit -m "fix: keep server details fresh after probes"
```

