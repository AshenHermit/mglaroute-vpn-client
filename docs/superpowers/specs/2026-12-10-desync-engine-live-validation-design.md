# Design: TCP desync engine — live handshake validation (follow-up)

Status: proposed. Scope: **engine correctness + honest pass/fail + validation
harness only**. No Tauri/xray client integration and no Android VpnService/TUN
integration in this pass (those remain separate follow-ups).

Follow-up to `docs/superpowers/specs/2026-12-04-tcp-desync-engine-mvp-design.md`.
Existing crate: `packages/desync-engine` (lib + `soak` + `soak_tun` bins).

## Problem

The MVP engine builds a raw IPv4/TCP ClientHello, applies zapret2 strategy #429
and decides pass/fail by observing a TLS ServerHello. Deterministic tests and
the `pktlab` container confirmed the packet plumbing works:

- `pktlab` has `CAP_NET_RAW`, `CAP_NET_ADMIN`, `/dev/net/tun` and `iptables`.
- With `iptables -A OUTPUT -p tcp --tcp-flags RST RST -j DROP`, the kernel no
  longer RSTs our SYN-ACK: `tcpdump` shows SYN → SYN-ACK → ACK reaching
  `1.1.1.1:443`.
- `cargo test --release` in `pktlab`: all deterministic suites pass.
- The ignored live test `raw_handshake_against_live_server` now runs but
  **fails for the wrong reason**: `run_raw(1.1.1.1:443, Strategy::None)` returns
  `passed: false, received_len: 316`, and the reply begins
  `HTTP/1.1 400 Bad Request` from `cloudflare`. `openssl s_client` to the same
  endpoint works. The generated ClientHello is not accepted: it sets legacy
  version `0x0303` and a TLS 1.3-only cipher (`0x1301`) but sends neither
  `supported_versions` nor `key_share`.

Current `soak` output (`PASS`/`FAIL` with no reason) cannot distinguish
"strategy failed" from "our hello is invalid" from "network timeout". A pass
rate measured with an invalid baseline hello is meaningless. The old
`packages/anti-dpi` SOCKS-layer splitting already measured 3/69 pass (CDN/xhttp
only) — that result must not be confused with a packet-level #429 result.

## Goal (MVP success of this follow-up)

1. `soak --strategy none` gets a TLS ServerHello from a clean-egress endpoint
   (`1.1.1.1:443` / `one.one.one.one`) in `pktlab`, with RST suppression.
2. `soak --strategy 429` and `soak --strategy 480` run the same list and report
   honest, reason-coded results; on a TSPU device at least one of them has a
   pass rate for reality/tcp endpoints measurably higher than `none` (operator
   acceptance), and the report says which.
3. Strategies 429 and 480 match the Igareck/zapret2 catalog exactly in the
   parameters we implement, with documented deviations.

## Reference: Igareck anti-dpi-for-russia

Local clone used for this spec: `/tmp/opencode/anti-dpi-for-russia`
(`git@github.com:igareck/anti-dpi-for-russia.git`). Upstream project:
<https://github.com/igareck/anti-dpi-for-russia>. Catalog entries are identical
in `windows/payload/Zapret2_Golden_Silver_TLS_20261023_public_v1.ps1`,
`linux/data/catalogue.json` and
`android/app/src/main/assets/nfqws2/catalogue.json`:

```json
{
  "Number": 429,
  "Family": 20,
  "Variant": 1,
  "Name": "hostfakesplit (фейковые вставки в SNI; случайный host; TS=-1000; перестановка после SNI; без второго фейка)",
  "Processing": "TS",
  "Chain": "hostfakesplit",
  "Args": [
    "--payload=tls_client_hello",
    "--lua-desync=hostfakesplit:disorder_after:nofake2:tcp_ts=-1000:repeats=1"
  ],
  "NeedsTimestamps": true,
  "StockTlsPattern": false,
  "PrefixOnly": false,
  "RecipeSHA256": "1beba738ae11acdaf1f7034f21ab2b98f76e19cb87e264ba546cc0e69bdf50e7"
}
```

Strategy 429 meaning of parameters (from the reference catalog and README):

- `--payload=tls_client_hello`: the desync operates on the first TLS
  ClientHello. Our engine already builds this payload itself and passes SNI
  offsets to the strategy.
- `hostfakesplit`: split around the SNI host and insert a fake TLS record
  carrying a **random host**. Our `Strategy::HostFakeSplit429` currently
  hardcodes `fake_host: "bing.com"` — this is a documented deviation to fix
  (or to make explicit/configurable with a reproducible seed).
- `disorder_after`: send `[A, fake, C, B]` where `B` is the SNI span; our
  `plan_429` already emits this order.
- `nofake2`: only one fake insert; our plan emits one.
- `tcp_ts=-1000`: real segments carry `now − 1000` in TCP Timestamp
  (`wrapping_sub`); our `plan_429` already does this.
- `repeats=1`: one pass; our plan emits one sequence.
- `NeedsTimestamps: true`: TCP Timestamp option is mandatory for the strategy
  to work; the engine always includes it.
- `StockTlsPattern: false`: zapret2 normally parses a real ClientHello
  produced by a browser/xray. Our engine synthesizes its own hello — this is
  why hello validity is a prerequisite for any bypass measurement.

The operator reports strategy 480 is also very effective. Its catalog entry
(same files as 429) is:

```json
{
  "Number": 480,
  "Family": 22,
  "Variant": 2,
  "Name": "tcpseg (добавочный TCP-сегмент; IP ID=rnd; pos=0,midsld)",
  "Processing": "Tcpseg",
  "Chain": "tcpseg",
  "Args": [
    "--payload=tls_client_hello",
    "--lua-desync=tcpseg:pos=0,midsld:ip_id=rnd:repeats=1"
  ],
  "NeedsTimestamps": false,
  "StockTlsPattern": false,
  "PrefixOnly": false,
  "RecipeSHA256": "e776895cec626cd5353c98b3174c3ff2e61be717b69b8eec7ac321f6749b2267"
}
```

Strategy 480 meaning:

- `tcpseg`: send extra TCP segments alongside the real ClientHello — one at
  `pos=0` (before the hello) and one at `pos=midsld` (middle of SNI/host),
  each carrying a partial payload view so DPI reconstructs a different stream
  than the server. No fake TLS record and no TCP Timestamp rewrite.
- `ip_id=rnd`: the extra segments use a randomized IPv4 `ID` field, which is a
  required part of the strategy; our `build_ipv4_tcp` hardcodes `IP ID = 0`
  and must be extended before 480 can be implemented.
- `NeedsTimestamps: false`: unlike 429, no timestamp offset is needed.
- `StockTlsPattern: false`: same synthesized-hello caveat as 429.

Both strategies are Silver/Golden catalog entries in the Igareck table; the
validation harness must report them separately, not merge their pass rates.

Licensing boundary (from the cloned repo `LICENSE`, `THIRD_PARTY_NOTICES.md`,
`licenses/`): Igareck wrapper/catalog is GPL-3.0-or-later; zapret2 engine is
MIT (`licenses/Zapret2-MIT.txt`); WinDivert is LGPL/GPL, Cygwin/LuaJIT have
their own notices. This crate contains **no copied code** from that repo — only
the numeric strategy parameters above are reimplemented. Keep all existing
`third_party/THIRD_PARTY_NOTICES.md` notices intact; no upstream binaries or
Lua sources are vendored by this pass.

## Environment facts (updated 2026-12-10)

- Dev container (`opencode-development-opencode-1`): `cap_net_raw` present,
  `cap_net_admin` absent, no usable `/dev/net/tun`; open egress, no TSPU.
- `pktlab` container (`remote-opencode:2.4.2`, network
  `opencode-development_pktlab-net`, `eth0 172.29.0.3/16`): `CapAdd` includes
  `NET_RAW` and `NET_ADMIN`, `/dev/net/tun` is present (`crw-rw-rw- 10,200`),
  `iptables` is available (`nft` is not), `tcpdump` is available. Egress is
  open — clean egress is a correctness test bed, **not** a TSPU test bed.
- Android device: app UID cannot create raw sockets (`APP_UID raw socket
  FAILED`); the only packet-level path there is `VpnService.Builder` TUN.
  Device acceptance stays operator-only and out of scope for code changes
  here.

## Approach

### 1. Fix `build_client_hello` to produce a real TLS 1.3 hello

Change `packages/desync-engine/src/tls.rs::build_client_hello` so a clean-egress
server answers with ServerHello under `Strategy::None`:

- Add the `supported_versions` extension (`0x002b`) listing TLS 1.3
  (`0x0304`) and TLS 1.2 (`0x0303`) as appropriate.
- Add `key_share` (`0x0033`) with an x25519 public key. No new dependency is
  needed if we use a fixed valid 32-byte u-coordinate for the handshake
  probe; document that this is a synthetic key (we only need the ServerHello,
  not a completed session). If a real ECDHE implementation is chosen instead,
  keep it inside the `tls` module and unit-test it.
- Keep the existing cipher suite (`0x1301`) and single SNI extension, so the
  #429 split offsets stay unchanged.
- Record version stays `0x0301` (TLS 1.0 record header) for compatibility with
  middleboxes; the version negotiation happens in `supported_versions`.

Unit tests (deterministic, no network): parse the produced bytes and assert
the presence and correct lengths of `supported_versions`, `key_share` and
SNI; assert `find_sni` still returns the same offsets as before this change.

### 2. Make pass/fail honest and diagnosable

Extend `engine::Outcome`/the soak reporting with a stable reason code:

- `ServerHello` (pass)
- `HttpError` — plaintext HTTP status line was received (e.g. `HTTP/1.1 400
  Bad Request`); the current live failure becomes this, not a silent FAIL.
- `TlsAlert` — TLS alert record (`0x15`) received.
- `Timeout` — no response before the deadline.
- `Reset` / `Io` — kernel/network error.
- `NoServerHello` — any other non-ServerHello response.

Keep `Outcome.passed` and `Outcome.received_len` for compatibility. Print
`PASS|FAIL ip:port sni reason=<CODE>` per endpoint in `soak`, including a
reason for FAIL. Do not print raw payload or SNI bytes beyond the endpoint
list already supplied by the operator.

Add an ignored live test that asserts `Strategy::None` gets `ServerHello` from
`1.1.1.1:443` in `pktlab` (RST suppression enabled by the test harness, not
by the test code). Keep the existing ignored test name but change its success
criterion from `out.passed` to `out.reason == ServerHello` with a message that
reports the reason.

### 3. Align strategies 429 and 480 with the catalog

- Replace hardcoded `fake_host: "bing.com"` in 429 with a deterministic random
  host generator seeded from the endpoint SNI + a documented constant (e.g. an
  8-char lowercase label ending `.com`), so results are reproducible across
  runs and still satisfy "random host" for DPI. Expose the seed as an explicit
  CLI flag only if needed for debugging; default must be reproducible.
- Add a unit test that asserts the 429 segment plan order `[A, fake, C, B]`,
  one fake, `fake.ttl < real.ttl`, real `ts_val == now_ts − 1000` (wrapping),
  fake `ts_val == now_ts`, and that the fake payload's SNI differs from the
  real hello's SNI.
- Extend `packet::build_ipv4_tcp` with an explicit IPv4 `ID` value instead of
  the hardcoded `0`. Existing call sites pass `0` and keep their current
  behaviour. Add a parsing test that reads the IP ID back from a built packet.
- Add `Strategy::TcpSeg480` and a `plan_480` that emits the real ClientHello
  segment plus two extra TCP segments at `pos=0` and `pos=midsld`, each with a
  random IPv4 ID from a deterministic per-endpoint seed
  (`ip_id=rnd` equivalent). `midsld` is the midpoint of the SNI host span
  (same offsets `find_sni` already returns). Extra segments carry no fake TLS
  payload and keep the real timestamp/TTL; only IPv4 ID and segmentation
  differ. `repeats=1`: exactly one extra segment per position.
- Add a unit test for 480 that asserts: one real segment, exactly two extra
  segments, their payload offsets are `0` and `midsld`, their IPv4 IDs differ
  from each other and from the real segment's ID, and TCP Timestamp options
  are present but not shifted.
- Do not copy zapret2 Lua sources or binaries. Keep the catalog parameters for
  both strategies in `strategy.rs` comments with the exact `RecipeSHA256`
  values and repo URL above.

### 4. Validation harness (pktlab + operator)

Provide a small shell script under `packages/desync-engine/scripts/` (or
document commands in `LEDGER.md`) that:

1. Checks `pktlab` capabilities (`capsh --print` or `/proc/self/status`
   `CapEff`, existence of `/dev/net/tun`, `iptables -S`).
2. Adds the RST-drop rule: `iptables -A OUTPUT -p tcp --tcp-flags RST RST -j
   DROP` and removes it in a `trap` on exit.
3. Runs `cargo test --release` (deterministic suites).
4. Runs the ignored live test for `Strategy::None`, `Strategy::429` and
   `Strategy::TcpSeg480`.
5. Runs `soak` with a committed sample endpoint list under
   `packages/desync-engine/tests/data/endpoints.txt` (clean-egress endpoints
   only, no credentials) for `none`, `429` and `480`, and prints a separate
   reason-coded summary for each strategy.

The script must be idempotent (no duplicate iptables rules on re-run) and
must not silently continue if rule insertion fails.

## Non-goals

- No Tauri commands, UI, xray `dialerProxy` wiring or Android VpnService
  integration. No `soak_tun` behaviour change in this pass.
- No claim of TSPU bypass measured in `pktlab`: clean egress only proves hello
  validity and engine correctness.
- No vendoring of GPL/LGPL/WinDivert/LuaJIT code from the Igareck repo.
- No change to `packages/anti-dpi` SOCKS crate other than test fixtures if the
  SNI helper needs to be shared.
- No change to client proxy/subscription/probe contracts.

## Risks / tunables

- A synthetic x25519 key share may still get a ServerHello from clean-egress
  servers (Cloudflare accepted test hellos in `pktlab` once version
  negotiation is present); if not, switch to a real ephemeral x25519 key
  without adding a dependency by implementing the minimal 25519 scalar mul in
  the `tls` module with unit tests.
- ICE/TSPU may fingerprint more than TCP Timestamp. If neither 429 nor 480
  moves the device pass rate, iterate on fake TTL (`fake_ttl`, default 3),
  `ts_offset`, `ip_id` seeding and seq overlap in a later spec.
- Fixed `repeats=1` matches the catalog; do not add retries to the engine
  (transport failures are reported via reason codes).

## Acceptance criteria

- [ ] `cargo test --release` in `pktlab`: all deterministic suites pass.
- [ ] `soak --strategy none` on clean egress gets `ServerHello` for
      `1.1.1.1:443` with RST suppression; no `HttpError`.
- [ ] Live test for `Strategy::None` passes with reason `ServerHello`.
- [ ] `soak --strategy 429` and `soak --strategy 480` on clean egress report
      only `ServerHello` or a documented reason; no panic, no SNI/fake-host
      leak in logs.
- [ ] Unit tests pin both #429 and #480 plan shapes, the randomized IPv4 IDs,
      and the generated hello extensions.
- [ ] `LEDGER.md` updated: remove the obsolete "raw e2e impossible in any
      container" ruling, replace with the `pktlab` facts and the finding that
      the first live failure was an invalid hello (`HTTP/1.1 400 Bad Request`).
- [ ] Operator device pass (manual, behind TSPU): for a list of reality/tcp
      endpoints that `none` fails, at least one of `429`/`480` flips an
      endpoint to `ServerHello`; otherwise this spec's "bypass effectiveness"
      claim stays unverified. Record the endpoint list hash and strategy flags
      in the manual report.
