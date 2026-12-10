# Ledger — TCP desync engine live validation (follow-up)

Plan: docs/superpowers/plans/2026-12-10-desync-engine-live-validation.md
Spec: docs/superpowers/specs/2026-12-10-desync-engine-live-validation-design.md
Branch: desync-live-validation-build-impl (isolated worktree; commits mirrored to
desync-live-validation).

Execution model: one implementer owns Tasks 1-6 sequentially. User ruling: plan
is NOT parallelizable as written because Tasks 2/3/4/5/6 share `strategy.rs`,
`tcp.rs`, `packet.rs`, `engine.rs`, `soak.rs`, tests and LEDGER. Use waves with
single file owner; reviews remain per-task gates.

## Preflight conflict scan

| Pair / task | Interaction | Finding / ruling |
|---|---|---|
| Task 1 vs Task 2 | T1 changes `tls.rs`/`tls_parse.rs`; T2 `packet.rs`/`tcp.rs`/`packet_roundtrip.rs`. T1 hello feeds T2 no new interface. | Clean; sequential by wave owner. |
| Task 2 vs Task 3 | T2 changes `build_ipv4_tcp` signature and call sites incl. `tcp.rs`; T3 consumes explicit packet fields in strategy. | Handoff: T2 must land before T3; wave owner enforces. |
| Task 3 vs Task 4 | Both edit `strategy.rs`; T3 randomizes #429 fake host, T4 adds #480 plan / `OutSegment.ip_id`. | Conflict. Ruling: T3 then T4, same owner. |
| Task 4 vs Task 5 | T4 edits `strategy.rs`/`tcp.rs`; T5 edits `engine.rs`/`soak.rs`/`handshake_local.rs`; T5 adds `Strategy::TcpSeg480` parse in soak. | Handoff: T4 `TcpSeg480` must exist before T5 references it. |
| Task 5 vs Task 6 | T5 adds reason codes; T6 harness/soak expects reasons and `none` ServerHello. | Handoff: T5 before T6. |
| Task 6 self | live test uses fake x25519 key share from T1; if invalid, Task 1 must be revisited before LEDGER claim. | Ruling: run harness, if `HttpError` then iterate in `tls.rs` within T6 and re-run; record in LEDGER. |
| Task 1 self | plan body for supported_versions says “len 5” with body `03 03 02 03 04`, while assertion says body `[02,03,04,03,03]`; extension length 5 agrees with 5-byte body. | Ruling: use assertion bytes `[0x02,0x03,0x04,0x03,0x03]` verbatim; ignore swapped example order, keep ext length 5. |
| Task 6 self | CLI uses path `/workspace/bleed-route/mglaroute-vpn-client/...`, but worktree lives elsewhere. | Ruling: harness runs from crate dir; execute with worktree path mounted into pktlab or copy crate into container; record exact command. |

## Tasks

- [ ] Task 1 — valid TLS 1.3 hello
- [ ] Task 2 — explicit IPv4 ID
- [ ] Task 3 — #429 random host
- [ ] Task 4 — strategy 480
- [ ] Task 5 — reason codes + soak output
- [ ] Task 6 — pktlab validation harness + LEDGER

## Rulings

- Ruling: obsolete MVP ledger note “raw e2e impossible in any container” is superseded by pktlab facts; replace in Task 6 — spec explicitly requires correcting it.
- Ruling: keep new key share as deterministic fake scalar per plan; if clean egress rejects, Task 6 may implement real x25519 in `tls.rs` with no new dependency.
