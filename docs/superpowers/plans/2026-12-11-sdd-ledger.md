# SDD Ledger — 2026-12-11

## Pre-flight Scan

| Tasks / files / interfaces | Findings | Ruling |
|---|---|---|
| Server freshness Task 1 / Task 2 — `app.store.ts`, `ServerDetailsDialog.tsx`, `Servers.tsx` | Task 2 consumes live profile id and store updates produced by Task 1 | Clean; execute Task 1 then Task 2 |
| Server freshness Task 3 / Task 1 — `probe/cycle.rs`, `AppStore` probe events | Task 3 emits persisted current terminal events consumed by Task 1 refresh | Clean; execute Task 3 after Task 1 |
| Median Task 1 / Task 2 — `probe/delay.rs`, `probe/cycle.rs` | Task 2 consumes `measure_delay_samples` / median helper from Task 1 | Clean; execute Task 1 then Task 2 |
| Median Task 2 / Task 3 — `probe/cycle.rs`, reconnect and frontend tests | Task 3 consumes median `latency_ms` propagated by Task 2 | Clean; execute Task 2 then Task 3 |
| Reconnect Task 1 / other reconnect tasks — `probe.rs`, `reconnect.rs`, status/state | Later tasks consume consolidated gate entry point and desired-on state | Clean; execute Task 1, then state/status, then recovery loop |
| Reconnect Task 5/Task 6 / server freshness Task 3 — `probe/cycle.rs`/connection status | Both touch probe terminal persistence and connection state; server freshness terminal-buffer contract is binding | Clean; implement server freshness first, then reconnect recovery |
| Median Task 2 / reconnect Task 7+ — candidate latency | Median changes `latencyMs` sample semantics; reconnect only consumes positive median and existing gates | Clean; no reconnect logic change for median values |

## Rulings

- Ruling: server freshness first — because current terminal persistence ordering is a dependency for reconnect and details refresh; cost if wrong: stale details or duplicate events.
- Ruling: median second — it fixes final positive latency semantics before reconnect behavior changes. Tasks 1–4 passed implementation/review; Task 5 is BLOCKED pending operator-provided binary/subscription/runtime verification (report: `.sdd-task-median-delay-5.md`).
- Ruling: reconnect last — live desired-on/recovery and status contract integrate on top of final latency semantics; cost if wrong: incorrect yellow or failover behavior.
