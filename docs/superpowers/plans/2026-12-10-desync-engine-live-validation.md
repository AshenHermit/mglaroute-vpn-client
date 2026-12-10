# Implementation Plan: TCP desync engine — live handshake validation

Spec: `docs/superpowers/specs/2026-12-10-desync-engine-live-validation-design.md`
Crate: `packages/desync-engine` (standalone; no root Cargo workspace).
Test host for live checks: `pktlab` container (`docker exec pktlab ...`),
`CapAdd: NET_RAW, NET_ADMIN`, `/dev/net/tun` present, `iptables` available.

Conventions (from the existing crate):
- Rust 2021, `rust-version = "1.90"`, `libc`, `thiserror` only.
- TDD: write the failing test first, run `cargo test --release`, then implement.
- Deterministic tests must never depend on TSPU/network. Live tests are `#[ignore]`.
- Keep every new packet field deterministic and testable; no upstream code copy.

File map:
- modify `packages/desync-engine/src/tls.rs` — valid TLS 1.3 hello
- modify `packages/desync-engine/src/packet.rs` — explicit IPv4 ID field
- modify `packages/desync-engine/src/strategy.rs` — #429 random host + #480 plan
- modify `packages/desync-engine/src/tcp.rs` — pass IP ID to packet builder
- modify `packages/desync-engine/src/engine.rs` — reason codes in `Outcome`
- modify `packages/desync-engine/src/bin/soak.rs` — `--strategy 480`, reason output
- modify `packages/desync-engine/tests/{strategy_429,tls_parse,packet_roundtrip,handshake_local}.rs`
- add `packages/desync-engine/tests/strategy_480.rs`
- add `packages/desync-engine/tests/data/endpoints.txt`
- add `packages/desync-engine/scripts/validate-pktlab.sh`
- modify `packages/desync-engine/LEDGER.md`

## Task 1: TLS 1.3 ClientHello with `supported_versions` + `key_share`

Files: `src/tls.rs`, `tests/tls_parse.rs`.

- [ ] **Step 1: failing tests** — in `tests/tls_parse.rs` add tests that:
  - build a hello with `build_client_hello("example.com", [0x44; 32])`;
  - find `0x002b` (`supported_versions`) in the extensions and assert its body
    length is `3`, bytes are `[0x02, 0x03, 0x04, 0x03, 0x03]` (list len 2,
    TLS 1.3 then TLS 1.2);
  - find `0x0033` (`key_share`) and assert body starts with client share list
    len `36` (`0x0024`), key group `0x001d`, key length `32`, then 32 bytes;
  - assert `find_sni` still returns `start`/`len` for `example.com`;
  - assert `is_server_hello(&[0x16,0x03,0x03,0x00,0x04,0x02,0,0,0,0])`.
- [ ] **Step 2: run to verify RED** — `docker exec pktlab sh -c 'cd
      /workspace/bleed-route/mglaroute-vpn-client/packages/desync-engine &&
      cargo test --release --test tls_parse 2>&1 | tail -30'`.
- [ ] **Step 3: implement** — extend `build_client_hello` in `src/tls.rs`:
  - keep SNI, `supported_groups`, `signature_algorithms` untouched;
  - append `supported_versions` (`0x002b`, len 5, body `03 03 02 03 04`)
    — note the actual body is `list_len=2` then `0x0304`, `0x0303`, i.e.
    bytes `[0x02, 0x03, 0x04, 0x03, 0x03]`;
  - append `key_share` (`0x0033`, body length `38` = `client_shares_len(2
    bytes)=36` plus one `KeyShareEntry`; the `36` covers `group(2) +
    key_len(2) + key_exchange(32)`, per RFC 8446 §4.2.8). Use
    `group=0x001d`, `key_len=0x0020`, and a fixed, documented synthetic
    u-coordinate: `4a 6a 1c ...` (any 32 nonzero bytes; document that the
    engine only needs a ServerHello, not key agreement);
    if clean-egress servers reject it, Task 6 allows replacing it with a real
    x25519 implementation in this same module;
  - never log the key bytes.
- [ ] **Step 4: GREEN** — rerun `cargo test --release --test tls_parse`.
- [ ] **Step 5: commit** — `git add packages/desync-engine/src/tls.rs
      packages/desync-engine/tests/tls_parse.rs && git commit -m "fix(desync): valid TLS 1.3 ClientHello"`.

## Task 2: explicit IPv4 ID in packet builder

Files: `src/packet.rs`, `src/tcp.rs`, `tests/packet_roundtrip.rs`.

- [ ] **Step 1: failing test** — add to `tests/packet_roundtrip.rs`:
  - call a new signature of `build_ipv4_tcp` with `ip_id` argument `0x1234`,
    parse with `parse_ipv4_tcp`, assert `p.ip_id == 0x1234` (add `ip_id: u16`
    to `ParsedTcp`), and assert checksums still valid.
- [ ] **Step 2: RED** — `cargo test --release --test packet_roundtrip`.
- [ ] **Step 3: implement** — in `src/packet.rs`:
  - add `ip_id: u16` parameter immediately after `df` (documented in a comment
    with the new argument order);
  - write it at bytes `[4..6]` of the IP header with `be16(ip_id)`;
  - add `ip_id: u16` to `ParsedTcp` and parse it from `[4..6]`;
  - all existing call sites (`src/tcp.rs` SYN/ACK/send_plan and tests) pass `0`
    to preserve today's behaviour — this is the only mechanical change.
- [ ] **Step 4: GREEN** — `cargo test --release --test packet_roundtrip --test tcp_fsm
      --test handshake_local --test strategy_429`.
- [ ] **Step 5: commit** — `git commit -m "refactor(desync): explicit IPv4 ID"`.

## Task 3: strategy 429 random fake host (reproducible)

Files: `src/strategy.rs`, `tests/strategy_429.rs`.

- [ ] **Step 1: failing test** — in `tests/strategy_429.rs`:
  - add a strategy variant without an explicit `fake_host` (e.g.
    `Strategy::HostFake429 { ts_offset: -1000 }`), or keep the existing
    variant but add a helper `plan_recommended_429(&PlanInput)`; plan must
    produce a fake hello whose SNI differs from the real SNI.
  - add a test that two calls with the same `PlanInput` produce identical fake
    hosts, and two calls with different `now_ts` produce different hosts
    (deterministic seed from SNI + timestamp).
- [ ] **Step 2: RED** — `cargo test --release --test strategy_429`.
- [ ] **Step 3: implement** — in `src/strategy.rs`:
  - add a deterministic host generator seeded from the real SNI and
    `input.now_ts` (simple xorshift from `engine::pseudo_random_seed` idea,
    duplicated locally to keep `strategy` independent of `engine`):
    8 lowercase letters + `.com`;
  - `plan_429` uses it when no explicit fake host is supplied; keep the
    explicit variant for existing tests/compatibility;
  - keep `[A, fake, C, B]` order, `ts_offset = -1000`, `fake_ttl < real_ttl`;
  - add catalog comment with URL, `Number: 429`, `RecipeSHA256:
    1beba738ae11acdaf1f7034f21ab2b98f76e19cb87e264ba546cc0e69bdf50e7`.
- [ ] **Step 4: GREEN** — `cargo test --release --test strategy_429`.
- [ ] **Step 5: commit** — `git commit -m "feat(desync): reproducible fake host for 429"`.

## Task 4: strategy 480 (`tcpseg:pos=0,midsld:ip_id=rnd`)

Files: `src/strategy.rs`, `src/tcp.rs`, `tests/strategy_480.rs`.

- [ ] **Step 1: failing tests** — create `tests/strategy_480.rs`:
  - `plan(&Strategy::TcpSeg480, &input)` returns 3 segments: one real full
    hello and two extras;
  - extras' seq offsets are `0` and `sni_start + sni_len / 2` (`midsld`);
  - extras carry a partial payload view (e.g. `[hello[..midsld]]` and
    `[hello[midsld..]]`), `fake == false`;
  - all three segments keep the same `ts_val` (no TS shift) and `ttl`;
  - expose `ip_id: u16` on `OutSegment` so the test can assert the two extras
    have distinct, nonzero IPv4 IDs; the real segment's ID is `0`.
- [ ] **Step 2: RED** — `cargo test --release --test strategy_480`.
- [ ] **Step 3: implement** — in `src/strategy.rs`:
  - add `Strategy::TcpSeg480` and `OutSegment.ip_id`;
  - `plan_480`: real segment as in `Strategy::None`; two extra segments with
    deterministic random IP IDs from the SNI + `now_ts` seed, one at `pos=0`
    with payload `hello[..midsld]`, one at `pos=midsld` with
    `hello[midsld..]`; `repeats=1` means exactly one each;
  - update every existing `OutSegment { .. }` literal in
    `src/strategy.rs`/tests with `ip_id: 0`.
  - `src/tcp.rs::send_plan` passes `seg.ip_id` to `build_ipv4_tcp`.
  - catalog comment with `Number: 480`, `RecipeSHA256:
    e776895cec626cd5353c98b3174c3ff2e61be717b69b8eec7ac321f6749b2267`.
- [ ] **Step 4: GREEN** — `cargo test --release --test strategy_480 --test
      strategy_429 --test tcp_fsm --test handshake_local`.
- [ ] **Step 5: commit** — `git commit -m "feat(desync): strategy 480 tcpseg"`.

## Task 5: reason codes in `Outcome` and soak output

Files: `src/engine.rs`, `src/bin/soak.rs`, `tests/handshake_local.rs`.

- [ ] **Step 1: failing tests** — in `tests/handshake_local.rs` add a unit
      test for `classify_response(&[u8]) -> HandshakeReason` (public from
      `engine`): `HTTP/1.1 400 Bad Request...` → `HttpError`, TLS alert record
      (`0x15`) → `TlsAlert`, ServerHello bytes → `ServerHello`, empty →
      `Timeout`, other bytes → `NoServerHello`. Extend the ignored live test
      to assert the reason is `ServerHello`.
- [ ] **Step 2: RED** — `cargo test --release --test handshake_local`.
- [ ] **Step 3: implement** — in `src/engine.rs`:
  - add `pub enum HandshakeReason { ServerHello, HttpError, TlsAlert,
    Timeout, Reset, Io, NoServerHello }` (derive `Debug, Clone, Copy,
    PartialEq, Eq`);
  - add `reason: HandshakeReason` to `Outcome` (keep `passed`, `received_len`);
  - `classify_response` checks `is_server_hello` first, then ASCII `HTTP/`
    prefix, then record type `0x15`, else `NoServerHello`;
  - `read_some` returning no bytes on timeout ⇒ `Timeout`; `io::ErrorKind::
    ConnectionReset`/`BrokenPipe` in `run_raw` ⇒ `Reset`, other IO ⇒ `Io`;
  - in `handshake`, after `read_some`, set `reason = classify_response(&received)`
    and `passed = reason == ServerHello`.
  - in `src/bin/soak.rs::parse_strategy` accept `"480"` → `Strategy::TcpSeg480`;
    usage string updates to `none|429|480`; each line prints
    `PASS|FAIL {label} reason={:?}` using `out.reason`.
- [ ] **Step 4: GREEN** — `cargo test --release` (all deterministic suites).
- [ ] **Step 5: commit** — `git commit -m "feat(desync): reason-coded soak results"`.

## Task 6: live validation in pktlab

Files: `tests/data/endpoints.txt`, `scripts/validate-pktlab.sh`, `LEDGER.md`.

- [ ] **Step 1: fixtures** — add `tests/data/endpoints.txt` with one clean
      egress endpoint: `1.1.1.1:443 one.one.one.one`. No credentials, no TSPU
      endpoints.
- [ ] **Step 2: harness** — add `scripts/validate-pktlab.sh`:
  - `set -euo pipefail`;
  - verify `/dev/net/tun` exists and `iptables -S` succeeds;
  - idempotently add `iptables -C OUTPUT -p tcp --tcp-flags RST RST -j DROP`
    (only add if `-C` fails), with a `trap` that deletes the rule on exit;
  - `cargo test --release` (deterministic);
  - `cargo test --release --test handshake_local -- --ignored --nocapture`
    (live for `none`);
  - `cargo run --release --bin soak -- --input tests/data/endpoints.txt
    --strategy none --timeout 5`; repeat for `429` and `480`;
  - print each strategy's summary separately.
- [ ] **Step 3: execute in pktlab** — `docker exec pktlab sh -c 'cd
      /workspace/bleed-route/mglaroute-vpn-client/packages/desync-engine &&
      sh scripts/validate-pktlab.sh'`. Expected: deterministic suites green;
      `none` live test passes with `reason=ServerHello`; all three strategies
      report `PASS ... reason=ServerHello` (429/480 may pass because clean
      egress is tolerant — that is not a bypass proof).
- [ ] **Step 4: if `none` still fails** — check `reason`: `HttpError` means
      Task 1's hello is still invalid → iterate on the key_share (real x25519
      scalar mul inside `tls.rs`, no new dependency) and rerun Tasks 1/6;
      `Timeout`/`Reset` means harness/RST setup is broken — do not relax the
      assertion.
- [ ] **Step 5: LEDGER** — update `packages/desync-engine/LEDGER.md`:
  - replace the obsolete "raw e2e impossible in any container" ruling with:
    `pktlab` has `CAP_NET_RAW`, `CAP_NET_ADMIN`, `/dev/net/tun`, iptables;
    raw SYN→SYN-ACK→ACK confirmed with RST DROP; first live failure was
    `HTTP/1.1 400 Bad Request` from a synthetic TLS 1.3 hello;
  - append a new "Live validation" section with the date, commands run,
    observed reasons per strategy, and the explicit note that bypass
    effectiveness needs the operator's TSPU device.
- [ ] **Step 6: commit** — `git add packages/desync-engine/tests/data
      packages/desync-engine/scripts packages/desync-engine/LEDGER.md &&
      git commit -m "test(desync): pktlab live validation harness"`.

## Task 7: final verification

- [ ] `cargo test --release` in `pktlab` (deterministic, all suites).
- [ ] `cargo test --release -- --ignored --nocapture` via the harness in
      `pktlab`, with `reason=ServerHello` for `none`.
- [ ] `git diff --check` clean.
- [ ] Operator device pass remains manual: run the same `soak` on the TSPU
      device via the existing ADB harness; record endpoint list hash, strategy
      flags, and per-endpoint reasons. If neither 429 nor 480 beats `none`,
      report that — do not claim bypass.
