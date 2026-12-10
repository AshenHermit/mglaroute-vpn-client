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

- [x] Task 1 — valid TLS 1.3 hello
- [x] Task 2 — explicit IPv4 ID
- [x] Task 3 — #429 random host
- [x] Task 4 — strategy 480
- [x] Task 5 — reason codes + soak output
- [x] Task 6 — pktlab validation harness + LEDGER (done with concerns: live raw handshake not passing)

## Rulings

- Ruling: obsolete MVP ledger note “raw e2e impossible in any container” is superseded by pktlab facts. pktlab facts: container has `CAP_NET_ADMIN` (and `CAP_NET_RAW`), `/dev/net/tun` exists, `iptables -S` succeeds, an OUTPUT RST-DROP rule is installed/verified, and the raw `SYN → SYN-ACK → ACK` exchange is confirmed with RST DROP active. Clean egress and handshake setup alone do not make the raw path pass.
- Ruling: keep the fixed synthetic X25519 `key_exchange` u-coordinate, but encode RFC 8446 §4.2.8 lengths correctly: `client_shares_len=36` (`group(2) + key_len(2) + key_exchange(32)`), extension body `38`. A clean-egress direct `socket.connect(("1.1.1.1", 443))` receives a ServerHello (`16 03 03 00 7a 02 ...`), so egress itself is not the blocker.
- Operator deviation / acceptance (binding controller ruling): Step 4 (“real x25519 iteration/rerun when `HttpError`”) was intentionally skipped under the controller Task 6 time box; no new real-x25519 implementation was added. Live raw failure remains `DONE_WITH_CONCERNS`, not waived, and not accepted as a raw handshake pass.
- Ruling: live raw handshake failure is recorded honestly, not waived. Observed mismatch: the same hello succeeds over the kernel TCP path but fails over `RawIpTransport` with `HTTP/1.1 400 Bad Request`; suspected SYN option / TSPU sensitivity was not resolved within the Task 6 time box. Neither `429` nor `480` beats `none`; no bypass claim is made. Operator TSPU device pass remains manual and required: raw packet-level validation on the operator PC with TSPU disabled/enabled may still differ from pktlab.
- Final-fix ruling (whole-branch review): the prior plan/test pinned `client_shares_len=32`, which is invalid under RFC 8446 §4.2.8 because a `KeyShareEntry` includes `group + key_len + key_exchange`. Code and plan now use `36` (`0x0024`) while keeping extension body `38`. All live evidence below marked “pre-fix” was collected with the old malformed length; the current-HEAD rerun is reported separately and is still a failure, not a pass.

## Live validation — 2026-12-10 UTC (pktlab)

Harness: `packages/desync-engine/scripts/validate-pktlab.sh`; fixture:
`packages/desync-engine/tests/data/endpoints.txt` (`1.1.1.1:443 one.one.one.one`).
Preflight facts: `CAP_NET_ADMIN`, `/dev/net/tun`, `iptables -S` OK, RST DROP rule active,
raw `SYN → SYN-ACK → ACK` confirmed with RST DROP. Run from a crate copy inside
the `pktlab` container:

```sh
cd /workspace/desync-live-validation-final/packages/desync-engine
bash scripts/validate-pktlab.sh
```

Pre-fix evidence (superseded; collected with malformed `client_shares_len=32`):

- deterministic suites: **37 passed, 0 failed, 1 ignored**.
- ignored live test: **FAILED** (`assertion failed: expected ServerHello from 1.1.1.1; got 316`).
- soak `none`: `reason=Io` on one run, `reason=HttpError` on rerun; `429`: `reason=HttpError`; `480`: `reason=HttpError`.
- Earlier diagnostic capture showed `HTTP/1.1 400 Bad Request` from cloudflare, 316 bytes.

Current-HEAD evidence (after `client_shares_len=36` fix):

- deterministic `cargo test --release` suites: **38 passed, 0 failed, 1 ignored**. All deterministic tests use in-memory/fake transports and the committed fixture; no network or RST rule required.
- `cargo test --release --test handshake_local -- --ignored --nocapture`: **FAILED** (`test raw_handshake_against_live_server ... FAILED`, panic at `tests/handshake_local.rs:127:5`, expected ServerHello assertion); harness records `LIVE_IGNORED_TEST_FAILED` and continues to soak.
- `soak --strategy none --timeout 5`: `reason=Io`.
- `soak --strategy 429 --timeout 5`: `reason=HttpError`.
- `soak --strategy 480 --timeout 5`: `reason=HttpError`.
- Harness exit code: `1` with `=== LIVE VALIDATION FAILED ===` after printing all soak evidence.

Conclusion: deterministic suites are green and infra-independent; live raw ServerHello validation remains **blocked/failed** in pktlab at current HEAD. Neither `429` nor `480` beats `none`; no bypass claim is made. Manual operator TSPU device pass remains required. Do not claim a raw handshake pass from this run.
