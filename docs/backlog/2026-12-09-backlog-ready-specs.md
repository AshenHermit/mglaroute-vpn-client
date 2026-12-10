# Backlog Ready Specs — 2026-12-09

Four items. Each has its own verdict. Shared evidence gathered from the
current tree (commit context: v0.2.7, `AGENTS.md` as of 2026-12-09).

---

## Item 1 — Current-server test in parallel with mass test

### Verdict
READY WITH RISKS

### Source
Backlog bullet: "feat: сделать чтобы current server test мог происходить
параллельно с массовым тестом (массовый тест долгим, и ждать пока он
закончится плохо для текущего соединения)".

Related code:
- `apps/desktop/src-tauri/src/commands/mod.rs` — single `probe_permit()` /
  `probe_running` / `probe_cancel_tx` (`:465`, `:477`, `:505`).
- `apps/desktop/src-tauri/src/commands/reconnect.rs` — `auto_test_loop`
  (`:48` permit check) and `current_server_test_tick` (`:114` permit check).
- `apps/desktop/src-tauri/src/commands/probe.rs` — `run_impl`, `run_current_impl`,
  `probe_run` (`:744`), `probe_cancel` (`:771`), `ReconnectProgress`.

### User Outcome
While a long mass cycle runs, the connected server keeps getting probed at its
own `testCurrentServerIntervalSeconds` cadence. A stalled or degraded live
connection is detected and switched within its own interval instead of waiting
for the mass cycle to finish.

### Problem
`probe_permit()` is a single global permit. The mass cycle holds it for the whole
run, so `current_server_test_tick` returns early at `:114` and the live server is
not probed until the mass cycle ends. The shared `probe_cancel_tx` also means a
mass-cycle Stop cancels the current-server probe and vice versa (they cannot
currently overlap, so the cancel-sharing bug is latent).

### Scope
In:
- Split the probe domain into two independent permits:
  - **mass** (auto-test cycle and manual `probe_run`) — unchanged single owner.
  - **current** (periodic single-server probe) — separate owner.
- Split cancel state: a Stop from the UI targets the mass cycle (existing
  `probe_cancel` behavior); the current-server probe gets its own cancel watch
  that only the loop can flip (e.g. on disconnect / disable).
- New busy code `current_probe_busy` (or reuse `probe_busy` only if a second
  cycle of the *same* kind is attempted). Mass-cycle Stop must NOT cancel the
  current-server probe.
- Both permits still exclude each other from `connection_busy`? No — probes
  never take the connection permit. They only take their own probe permit.
- `fresh_reconnect_candidates` must remain correct: the mass cycle owns the
  per-cycle candidate set; a current-server probe must NOT overwrite it. Keep
  the current-server path using cached candidates (existing behavior at
  `probe.rs:333`).
- Row highlight: `probe-server` events from the current probe must use the same
  event names and `profileId` so `probeTestingIds` still lights up the right row.

Out:
- Parallelizing the mass cycle itself (already parallel per `test_concurrency`).
- Running two mass cycles at once.
- Changing `test_concurrency` semantics.

### Proposed Implementation Direction
Likely files/modules:
- `commands/mod.rs`: add `current_probe_permit()` + `current_probe_running` +
  `current_probe_cancel_tx`; keep `probe_permit()` for the mass cycle.
  Add `CommandError::CurrentProbeBusy` (or reuse `ProbeBusy` for same-kind
  collisions).
- `commands/reconnect.rs`: `current_server_test_tick` uses
  `current_probe_permit()` + `start_current_probe()` / `finish_current_probe()`.
- `commands/probe.rs`: `run_current_impl` already takes a `watch::Receiver<bool>`;
  pass the current-server cancel. Do not touch `fresh_reconnect_candidates`
  inside `run_current_impl`.
- `state.rs`: emit codes; `packages/contracts/src/errors.ts` `SAFE_CODES` add
  `current_probe_busy` if new (and drift test in `errors.test.ts`).
- `app.store.ts`: `probeStopping` currently gates the mass cycle; keep as is.
  The current-server probe is invisible to the user's Stop button by design.

Implementation notes:
- The two probes still share `test_timeout_ms`, `service_probe_body_bytes`,
  `test_concurrency` (current uses 1). That is fine.
- Both may spawn temporary cores at once; total cores ≤ `test_concurrency + 1`.
  Document this in `AGENTS.md`.
- `probe-server` events carry `scope: "mass" | "current"` (default `mass`).
  Current-scope events patch only their own row and emit no
  `probe-progress`/`probe-finished`, so a live-server probe cannot mark other
  rows `not tested yet` or interfere with a mass run's UI state.

Reuse existing code:
- `run_current_impl` and `run_profiles_impl` already support a single-profile
  run with `sort: false`. Only the permit/cancel plumbing is new.

### Acceptance Criteria
- [ ] With a mass cycle running and `testCurrentServerEnabled` on, the connected
      server is probed at its configured interval (row highlight + latency patch
      appear without waiting for the mass cycle).
- [ ] Clicking Stop during a mass cycle cancels only the mass cycle; the
      current-server probe keeps running and its `probe-server` events still
      arrive.
- [ ] A second current-server tick while one is still running does not start
      another core (busy code logged, no crash).
- [ ] The mass cycle's `fresh_reconnect_candidates` are not mutated by
      current-server probes.
- [ ] Rust unit tests: independent permits; Stop isolation; no double-start.
- [ ] `AGENTS.md` updated with the two-domain probe rule.

### Validation
Automated:
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
  (with `TAURI_CONFIG` override as in `AGENTS.md`).
- `pnpm test` for contracts drift if `SAFE_CODES` changes.
Manual:
- Real connection, enable "Test current server" (e.g. 5 s) + auto-test
  (e.g. long interval), start a manual Run test, observe the live row updates
  while the mass cycle runs; press Stop and confirm only the mass cycle stops.

### Risks And Dependencies
- Two concurrent probe cores double spawn pressure; a slow machine could see
  `XRAY_STARTUP_TIMEOUT_MS` (2 s) failures. Mitigation: current probe is single
  profile.
- Cancel-sharing was latent; the split must be careful to keep the existing
  `start_probe`/`finish_probe` lock ordering.
- Event ordering: two producers can interleave `probe-progress` /
  `probe-finished`. Current UI treats `probe-finished` as terminal for the mass
  cycle; the current probe must emit its own finished without clearing
  `probeTesting` for the mass run. Verify `app.store.ts` reducer.

### Decisions
- Current-server probe is **silent**: no separate progress UI, only the row
  latency patch (and the normal `probe-server` events used by the row).
- If the mass cycle and the current-server probe hit the same profile row at the
  same moment, **last-writer-wins** on latency is acceptable.

---

## Item 2 — "not tested yet" also for servers marked ok

### Verdict
READY

### Source
Backlog bullet: "feat: писать not tested yet нужно и у тех серверов которые
помечены ok".

Related code:
- `apps/desktop/src/features/server-table/ServerTable.tsx:112` —
  `notTestedYet = probeRunning && !isTesting && !hasResult(profile) && !profile.checkedAt`.
- `apps/desktop/src/stores/app.store.test.tsx:224` — test
  "shows not tested yet only on rows never probed while a test runs".
- `apps/desktop/src/features/server-table/server-table.test.tsx:36`.

### User Outcome
When a test run starts, every server that has no fresh result in *this* run
shows `not tested yet` in the **State** column, including servers whose previous
state was `ok`. The user sees which rows are still pending in the current run
rather than stale `ok` labels, while a previously measured row keeps its stored
availability and delay visible (no dimming, no `—` in Delay).

### Problem
`notTestedYet` is gated by `!hasResult(profile) && !profile.checkedAt`. A server
with a previous `ok` (positive latency and `checkedAt` set) keeps showing `ok`
during a new run until it is re-probed, which misrepresents the current run.

### Scope
In:
- While `probeRunning` is true, a row that is not `isTesting` and has not yet
  received a result *in this run* shows `not tested yet` regardless of prior
  `latencyMs` / `checkedAt` / `reachable`.
- When a row's terminal `probe-server` event arrives in this run, it shows the
  new result (`ok` / `failed`) and `Testing...` is cleared (existing behavior).
- After the run settles, rows keep their persisted result (existing behavior).

Out:
- Changing the details dialog `Availability` (it shows stored per-service data;
  keep as is).
- Persisting "tested in this run" to SQLite.
- Changing backend payloads or `checkedAt` semantics.

### Proposed Implementation Direction
Likely files/modules:
- `apps/desktop/src/stores/app.store.ts`: track which profile ids got a result
  in the current run. Add session-only `probeResultIds: string[]` set on each
  terminal `probe-server` event, cleared by `setProbeSettled` / probe start.
- `apps/desktop/src/features/server-table/ServerTable.tsx`: change
  `notTestedYet` to `probeRunning && !isTesting && !resultIds.has(profile.id)`.
- `apps/desktop/src/features/server-table/server-table.test.tsx`: update and
  add the ok→pending case.

Implementation notes:
- Prefer a new prop `resultIds?: string[]` (or reuse `testingIds` semantics by
  adding `testedIds`) rather than reading store inside the table; the table is
  pure presentation.
- The existing `checkedAt`-based rule is removed from the row state decision.
  `checkedAt` stays for the details dialog.

Reuse existing code:
- `probeTestingIds` already tracks testing rows; mirror it with a settled-ids
  set fed from `probe-server` terminal events.

### Acceptance Criteria
- [ ] During a run, a server with a prior `ok` result that is not yet re-probed
      shows `not tested yet`.
- [ ] Once that row's terminal event arrives, it shows its new `ok` / `failed`.
- [ ] A row currently being probed shows `Testing...`, not `not tested yet`.
- [ ] After `probe-finished` (or cancel), rows revert to their persisted
      results; `not tested yet` disappears.
- [ ] `app.store.test.tsx` and `server-table.test.tsx` cover ok→pending→done.
- [ ] `AGENTS.md` updated to describe the new row-state rule (replaces the
      `checkedAt`-based rule).

### Validation
Automated:
- `pnpm --filter @mglaroute/desktop test` (vitest) — store + table suites.
Manual:
- Import several servers, run a test so they are all `ok`, start a new test and
  watch rows flip to `not tested yet` until each is re-probed.

### Risks And Dependencies
- The change intentionally removes reliance on `checkedAt` for the placeholder.
  Confirm no other UI reads `checkedAt` for the placeholder (grep shows only
  details dialog + tests).
- The "not tested yet" wording is fixed English; keep it.

### Open Questions
- None that block implementation.

---

## Item 3 — Configurable successful HTTP status codes

### Verdict
COMPLETE — implemented as global `serviceSuccessStatusCodes` (see `AGENTS.md`).

### Source
Backlog bullet: "feat: добавить настройку успешных http кодов ответа".

Related code:
- `apps/desktop/src-tauri/src/probe/service_check.rs:86` —
  `if !response.status().is_success()`.
- `apps/desktop/src-tauri/src/probe/service_check.rs:119` — message
  "HTTP status was not 2xx".
- `apps/desktop/src-tauri/src/probe/delay.rs` — real-delay probe uses the ping
  URL; check whether it also validates status.
- `packages/contracts/src/schemas.ts:106` — `SettingsSchema`.
- `apps/desktop/src-tauri/src/storage/{schema.sql,defaults.json,models.rs,repos.rs,mod.rs}`.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx:287`.

### User Outcome
The operator can list which HTTP status codes count as success for service
profile checks (e.g. `200,204,301,302`), instead of a hardcoded 2xx rule.

### Problem
`service_check.rs` only accepts `is_success()` (2xx). Some services legitimately
answer `3xx` or `401`/`403` on the probe URL, so the profile is marked failed.

### Scope
In:
- New setting `serviceSuccessStatusCodes` (TS camelCase) /
  `service_success_status_codes` (Rust/SQLite), stored as a string of
  comma-separated codes, default `""` meaning "any 2xx" (preserves current
  behavior).
- Parser: split on commas, trim, parse `u16` in `100..=599`; invalid entries are
  dropped. Empty list ⇒ 2xx rule.
- `check_service_profile` takes the parsed list and accepts a response whose
  status is in the list (or 2xx when the list is empty).
- Settings UI: a text input `Successful HTTP status codes` with hint
  "Comma-separated, empty = any 2xx".
- Clamp/sanitize on write; persist via a new `PRAGMA user_version` migration
  (additive column).
- Failure message updated to "HTTP status not accepted" (fixed safe string).

Out:
- Per-service-profile overrides (this is a global setting only).
- Real-delay probe status handling (keep `generate_204` semantics; only service
  checks use the list) — unless the delay probe already reuses
  `check_service_profile`, in which case it inherits the setting, which is
  acceptable.
- Redirect-following changes (`reqwest` default redirect policy stays).

### Proposed Implementation Direction
Likely files/modules:
- `packages/contracts/src/schemas.ts`: add `serviceSuccessStatusCodes: z.string()`
  to `SettingsSchema` + `DEFAULT_SETTINGS` from `defaults.service_success_status_codes`.
- `apps/desktop/src-tauri/src/storage/defaults.json`: add
  `"service_success_status_codes": ""`.
- `apps/desktop/src-tauri/src/storage/schema.sql`: add column
  `service_success_status_codes TEXT NOT NULL DEFAULT ''`.
- `apps/desktop/src-tauri/src/storage/mod.rs`: bump `PRAGMA user_version`
  (currently 6 → 7) with additive `ALTER TABLE`.
- `apps/desktop/src-tauri/src/storage/models.rs`: add field + mapping.
- `apps/desktop/src-tauri/src/storage/repos.rs`: read/write column.
- `apps/desktop/src-tauri/src/commands/settings.rs`: payload + patch field.
- `apps/desktop/src-tauri/src/probe/service_check.rs`: new param
  `accepted: &[u16]`; helper `parse_status_codes(&str) -> Vec<u16>`.
- Callers: `probe/cycle.rs` / wherever `check_service_profile` is invoked —
  pass the parsed setting.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx`: text input near
  "Service body bytes".

Implementation notes:
- Keep the parser in one place (Rust) and test it; the frontend sends the raw
  string.
- No raw URL/body logging; the accepted list is not secret.

Reuse existing code:
- Mirror the `service_probe_body_bytes` plumbing end to end (schema, defaults,
  models, repos, settings commands, form input, migration).

### Acceptance Criteria
- [ ] Default `""` behaves exactly like today (2xx only).
- [ ] Setting `200,204` makes a `204` response pass and a `201` fail.
- [ ] Setting `200,301` makes a `301` pass (final response after redirect policy).
- [ ] Invalid tokens (`abc`, `0`, `999`) are dropped; empty result ⇒ 2xx rule.
- [ ] Setting persists across restart (v6→v7 migration on an existing DB).
- [ ] Rust unit tests for the parser and for pass/fail by status.
- [ ] Settings UI input round-trips; `AGENTS.md` documents the new setting.

### Validation
Automated:
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`.
- `pnpm test` (contracts + settings form tests).
Manual:
- Point a service profile at a URL returning `204`/`301`; verify failure with
  the default and success after adding the code.

### Risks And Dependencies
- New DB migration (`user_version` 7); must be additive and idempotent like
  prior ones (check `storage/mod.rs` column-existence guard).
- If the real-delay probe shares `check_service_profile`, the setting affects it
  too — confirm and document.
- Accepting `3xx` may interact with redirects; document that the final status
  after redirect is what counts.

### Decisions
- Explicit codes only (e.g. `200,204,301`). No ranges like `2xx`/`200-299`;
  keep parsing trivial.
- The real-delay ping URL stays `generate_204` semantics and is NOT affected by
  this list; only service profile checks honor it.

---

## Item 4 — Does not reconnect when the config disappears from the list

### Verdict
READY WITH RISKS

### Source
Backlog bullet: "fix: не переподключается когда конфиг пропадает из списка".

Related code:
- `apps/desktop/src-tauri/src/commands/probe.rs:462` — `switch_if_current_missing`,
  triggered only from `ReconnectProgress::on_server` on `probe-server`
  Done/Failed events (`:504-551`).
- `apps/desktop/src-tauri/src/commands/probe.rs:398-418` — missing-server branch
  requires `fresh_reconnect_candidates` from the **current** cycle.
- `apps/desktop/src-tauri/src/commands/reconnect.rs:181` — `reconnect_tick`
  reads only `fresh_reconnect_candidates()` (empty outside a cycle) and
  `reconnect_target` (`:155`).
- `apps/desktop/src-tauri/src/commands/connection.rs:25-40` —
  `select_connect_profile` returns `None` for an id no longer present.
- `apps/desktop/src-tauri/src/subscription/import.rs:90` — `mark_absent` on
  refetch.

### User Outcome
When the connected server disappears from its subscription (refetch marks it
absent) or the subscription is disabled/deleted, the client switches to the best
still-present server without waiting for the next probe cycle.

### Problem
The absent-server switch is wired only to per-server probe events and only to
candidates from the current probe cycle. If the config disappears between probe
cycles (e.g. a periodic subscription refetch marks it absent, or the user
disables the subscription), nothing triggers a switch: `reconnect_tick` sees an
empty `fresh_reconnect_candidates`, and no probe event fires until the next
cycle. The live connection keeps pointing at a server that is no longer in the
list.

### Scope
In:
- Detect "connected profile no longer present/enabled" on every
  `reconnect_tick` (1 s), independent of probe cycles.
- When detected and `auto_reconnect_enabled` is on, switch to the best
  **persisted** passing candidate (positive latency + passes all enabled service
  profiles) that is present and enabled, using cached results (`candidates()`).
- Reuse `connect_impl`; never `disconnect_impl`; no proxy restore.
- Do not write `last_switch` for the absent-server recovery (matches the
  existing `switch_if_current_missing` contract at `probe.rs:458-461`).
- If the current server disappears because its subscription was disabled,
  the target must come from a still-enabled subscription only
  (`list_present_enabled`).
- If there is no eligible candidate, keep the live connection up (never
  disconnect) and retry on the next tick.

Out:
- Changing the probe-cycle-triggered path (keep it).
- Disconnecting when the list becomes empty.
- New commands or SQLite tables.

### Proposed Implementation Direction
Likely files/modules:
- `apps/desktop/src-tauri/src/commands/reconnect.rs`:
  - In `reconnect_tick`, after reading `current_id`/`current_status`, check
    presence via `profile_repo::list_present_enabled`. If `Connected` and the
    current id is absent, build candidates from `candidates(&conn)` (persisted),
    pick best excluding current, take the connection permit, re-validate, and
    `connect_impl`.
  - This is the same logic as `probe_switch_plan`'s missing branch but sourced
    from SQLite instead of `fresh_reconnect_candidates`.
- Consider extracting a shared helper `best_persisted_missing_target(conn,
  current_id) -> Option<String>` reused by both the probe path (fallback) and
  the tick path.

Implementation notes:
- `reconnect_target` currently gates on cooldown and on candidates from the
  cycle. The absent-server case must bypass cooldown and the cycle-candidate
  gate; add a separate branch rather than overloading `reconnect_target`.
- Keep the `connection_busy` semantics: if the permit is busy, skip this tick.
- Log with op `switch_if_current_missing` / `reconnect_loop`, stable codes only.

Reuse existing code:
- `candidates()` (`probe.rs:140`), `connect_impl`, `try_connection_permit`.

### Acceptance Criteria
- [ ] Connected to server A; a refetch marks A absent. Within ~1 s the client
      switches to the best present+enabled passing server B, no disconnect.
- [ ] Disabling A's subscription triggers the same switch to a server from a
      still-enabled subscription.
- [ ] If no eligible candidate exists, the connection stays up and the client
      retries each tick; no faulted state.
- [ ] `last_switch` is not written by this recovery (cooldown unaffected).
- [ ] Rust tests: tick detects absent current and switches; no candidate ⇒ no
      switch, still connected; permit busy ⇒ no-op.
- [ ] `AGENTS.md` updated: absent-server recovery is now also driven by
      `reconnect_tick`, not only by probe events.

### Validation
Automated:
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
  (there is already `absent_current_switches_without_disconnecting` at
  `commands/mod.rs:1501`; extend it to the tick path).
Manual:
- Connect to a server, edit its subscription feed so the server disappears,
  wait for refetch (or trigger refetch), confirm automatic switch to another
  server.

### Risks And Dependencies
- Persisted candidates can be stale (old latency). Acceptable for recovery; the
  next probe cycle re-sorts. Document this.
- Must not fight the probe-cycle path: if a cycle is running and also switches,
  the connection permit + re-validation at switch time prevents a double switch.
- Race with user-initiated Connect: the permit check and re-read of
  `runtime.connection.profile_id` guard it.

### Decisions
- Recovery also fires when the subscription row is deleted, not only disabled —
  `list_present_enabled` already excludes both.
- Target preference: passing servers first (positive latency + passes all enabled
  service profiles), then any present+enabled server with positive latency as a
  fallback, so the client never stays on a dead server when a usable one exists.

---

## Cross-cutting notes
- Items 1 and 4 both touch the reconnect/probe domain; implement 4 before or
  independently of 1 to avoid churn in `reconnect_tick`.
- Items 2 and 3 are UI/contract-local and independent.
- Update `AGENTS.md` and the matching spec/plan under `docs/superpowers/` for
  whichever items are accepted.
