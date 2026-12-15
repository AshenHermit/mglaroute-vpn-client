# Manual server pin + fresh UI data — design

Date: 2026-12-15. Status: proposed.

## Intent

With Auto reconnect enabled, a server chosen by the user via Connect is
sometimes replaced by an older/faster server. User decision must win: once the
user explicitly connects to a server, ordinary latency-based auto-reconnect
must not switch away from it.

UI rows must stay as fresh as the backend decisions: a test result shown in the
table must be the same result used for reconnection, with no stale
`profile_list` response overwriting a newer `probe-server` sample.

## Decision

- Backend remains the source of truth. UI never decides reconnect targets.
- Add a session-only manual pin to Rust `AppState`: the id from a successful
  explicit `connection_connect(Some(id))`.
- Clear the pin on deliberate Disconnect and terminal cleanup. A failed manual
  Connect does not change the pin. A Connect without an id clears the pin.
- Ordinary auto-reconnect (`reconnect_tick`, post-cycle `apply_reconnect`) skips
  a better-latency switch while the pinned id is the live connected id and its
  current probe sample is not failed.
- Node failure / disappearance failover still works. `probe_switch_plan`
  failed-test and vanished-server paths, absent-server `reconnect_tick`
  recovery, and recovery after a fault remain allowed. Recovery prefers the
  pinned id when it is present+enabled.
- Manual Connect clears `fresh_reconnect_candidates`: stale samples from an
  earlier cycle must not trigger a switch during or after the user's action.

## UI freshness

- Keep immediate row patching from terminal `probe-server` events; those are
  fresher than SQLite until the cycle persists samples.
- `profile_list` refreshes detail fields after a probe, but sequence guards
  prevent an older DB response from overwriting a newer event-patched row.
- On a `connection-state` event with status `connected`, sync
  `selectedProfileId` to the backend `profileId` so the power button and row
  selection cannot disagree with the live connection after an automatic
  switch.
- No new command, contract field, SQLite column or persisted setting. Pin is
  session-only runtime state, like `desired_connected`.

## Alternatives

- "Truth from UI": rejected — UI state is an event projection, not durable,
  and does not own service-profile validation or cooldown.
- "Always converge to backend best": rejected — it preserves the reported bug.

## Verification

Rust tests:
- manual pin suppresses ordinary `reconnect_tick` switch after a fresh cycle;
- manual pin suppresses post-probe `apply_reconnect`;
- failed current sample still switches;
- absent current still switches;
- explicit Disconnect clears pin;
- recovery prefers pinned server.

JS tests:
- `probe-server` row patch wins over a stale `profile_list` response;
- `connection-state` syncs selection to backend connected profile.

Commands: `pnpm test`, `NX_DAEMON=false pnpm build`, Rust tests with test-only
`TAURI_CONFIG` and `-- --test-threads=1`, GitHub Actions remains authoritative.
