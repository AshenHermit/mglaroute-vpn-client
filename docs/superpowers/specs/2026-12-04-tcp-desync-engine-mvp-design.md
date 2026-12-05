# Design: userspace TCP desync engine (MVP)

Status: proposed. Scope: **standalone engine library + soak CLI**. No client
integration yet (separate follow-up).

## Problem

The operator's TSPU blocks `reality/tcp` servers. Application-layer SOCKS
fragmentation (`packages/anti-dpi`) does **not** help — measured 3/69 pass and
those are CDN/xhttp. The strategy that works on the operator's PC is zapret2
**#429 (hostfakesplit)**, which relies on rewriting the **TCP Timestamp**
(`tcp_ts=-1000`) and injecting **fake low-TTL segments** — impossible from a
SOCKS payload proxy. We need packet-level control.

## Goal (MVP success)

A Rust engine that owns a TCP connection at the packet level and applies the
#429 preset, plus a soak CLI that runs a batch of N real servers and reports
pass/fail. **MVP is successful when the batch pass-rate (via the engine) is
measurably higher than `none`**, validated on the Android device behind the
TSPU (the dev container has open egress and no TSPU, so only device runs prove
the bypass).

## Environment facts (constraints)

- Dev container: **`cap_net_raw` present, `cap_net_admin` absent, no usable
  `/dev/net/tun`** (TUNSETIFF → EPERM). Raw sockets (`IPPROTO_RAW`,
  `IP_HDRINCL`, `IPPROTO_TCP` recv) work.
- Container egress is **open** (reaches the reality servers directly). So it is
  a build/unit-test host, not a TSPU test bed.
- Real validation: Android device behind TSPU, using the existing adb harness
  (`/data/local/tmp` batch scripts, `run-as com.mglaroute.client`).

## Approach chosen

**Userspace TCP over a raw IP socket** (`IP_HDRINCL`). We own the full TCP state
(SYN/ACK, seq/ack, options incl. Timestamp, window, checksum) instead of the
kernel. This is the *same engine* that later binds to an Android `VpnService`
TUN fd — the transport (packet source) is abstracted behind a trait.

### Why not smoltcp-only-over-TUN now
`smoltcp` over a TUN fd needs `CAP_NET_ADMIN`, unavailable in the container,
so no runtime testing here. We still want smoltcp's proven TCP state machine
eventually; the MVP uses a **minimal hand-written TCP** over the raw socket to
prove the desync, and the packet source stays behind a trait so smoltcp/TUN can
replace it on Android without touching strategy logic.

```
          ┌─────────────── desync strategy (#429) ───────────────┐
 raw IP   │  plan_client_hello() -> ordered segments + fakes     │
 socket   │  (hostfakesplit, disorder_after, tcp_ts, nofake2)    │
  <───>   └──────────────────────────────────────────────────────┘
   ▲                    ▲                         ▲
   │                    │                         │
Transport (trait)   TcpSession (seq/ack/TS)   Segment builder
- RawIpTransport    - handshake, send/recv    - IP/TCP header,
(now)               - assembles ClientHello     options(TS), checksum,
- TunTransport                                 TTL per segment
(later, Android)
```

### Modules

- `transport` — `trait Transport { send(IpPacket), recv() -> IpPacket, local, peer }`.
  `RawIpTransport` (IP_HDRINCL + raw recv + tcpdump-style filter on the 4-tuple).
- `packet` — build/parse IPv4 + TCP, checksums, **Timestamp option** set with
  arbitrary offset, per-segment **TTL** (for fakes).
- `tcp` — minimal client state machine: SYN → SYN-ACK → ACK; send stream; recv;
  RST/close. Tracks `snd_nxt/rcv_nxt`, TSval/TSecr.
- `strategy` — `#429` preset → a `Plan` of ordered outputs for the first payload
  (ClientHello): real parts split at SNI, a **fake insert** (random host) sent
  with low TTL before/around, `disorder_after`, `tcp_ts=-1000` applied to the
  real segments' Timestamp. Reuse/extend the `desync::Strategy` idea but now emit
  **packets with TTL + TS**, not `(offset,len)` writes.
- `engine` — ties transport + tcp + strategy: open to `(server:port)`, write the
  ClientHello through the #429 plan, then relay bytes.
- `soak` (bin) — read endpoint list, run each with `Engine`, report pass/fail;
  supports `--strategy 429|none` for A/B.

### TLS/SNI reuse
`tls::find_sni` (already written and tested) locates the SNI host offsets; the
#429 plan needs `host`/`endhost` positions to place fakes and split.

## #429 mapping (MVP subset)

zapret2 429 = `hostfakesplit:disorder_after:nofake2:tcp_ts=-1000:repeats=1`.
MVP implements:
1. `tcp_ts=-1000` — TCP Timestamp option on real ClientHello segments set to
   `now - 1000`.
2. `hostfakesplit` — split the ClientHello around the SNI host; on the SNI span
   emit a **fake TLS record with a random hostname** as separate low-TTL
   segment(s), then the real parts.
3. `disorder_after` — the post-SNI real part is sent before the pre-SNI part.
4. `nofake2` — only one fake insert (no second).

Deferred: `seqovl`, `AutoTTL`, `badsum`, `tcp_md5`, other families.

## Testing

- **Unit (container):** packet builder — TS option bytes, checksum correctness,
  TTL per segment, SNI split offsets, fair-order of planned segments; raw
  transport sanity against a local `127.0.0.1` listener (open a real TCP conn,
  verify bytes round-trip). These run with `cap_net_raw` only.
- **Device (TSPU):** soak CLI cross-compiled to `aarch64-linux-android`, pushed
  via adb, run over the 69-server batch comparing `none` vs `429`. Success =
  pass-rate grows (target: any reality server flipping to OK, then broader).

## Non-goals (MVP)

- No UDP/QUIC, no ipv6, no client integration, no UI, no Android VpnService
  plumbing yet (engine is transport-agnostic; TUN binding is the next pass).
- No retransmission/ congestion logic beyond what a single handshake + stream
  needs; MVP may rely on simple stop-and-wait.

## MVP success metric — bare TLS handshake

The engine does **not** speak vless/reality or carry keys. It is a raw TCP
client that: opens a TCP connection to `server:port`, sends a real ClientHello
with the server's SNI through the #429 plan, and reads the reply. **Pass = a
valid TLS `ServerHello` record is received** (`0x16 0x03` record with a
handshake type `0x02`), i.e. the handshake progressed through the TSPU. Fail =
RST, timeout, or no ServerHello.

This isolates "does the handshake survive the TSPU" from any VPN protocol work.
The soat batch reports pass/fail per `server,port,sni` for `none` vs `429`.

A ServerHello is a faithful proxy for the earlier xray test (where a 204
proved the whole chain): if the server answers our ClientHello, the reality
server accepted the connection, which is exactly the blocked step.

## Final module list

- `transport::{Transport, RawIpTransport, TunTransport}` — packet source.
- `packet` — IPv4+TCP build/parse, checksums, Timestamp option (offset), TTL.
- `tcp` — minimal client FSM (SYN→SYN-ACK→ACK, send/recv, RST).
- `tls` — ClientHello builder for a given SNI (reuse `anti-dpi` SNI parsing
  for the split offsets) + ServerHello detector.
- `strategy::Strategy429` — plan of segments/fakes for the first payload.
- `engine` — glue; `soak` bin — CLI batch `--strategy none|429`.

## Open risks

- Raw socket spoofing from the **device** (UID 2000 via ADB like Igareck, or the
  app UID) — raw sockets on Android need `CAP_NET_RAW`; unprivileged app has it
  via `android.permission.INTERNET`? **Must verify** on device; if not, the
  device test uses the same ADB-shell trick (UID 2000) to run the soak binary.
  **VERIFIED on device (2026-12-04):** the app UID (u0_a399) **cannot** create a
  raw socket (`APP_UID raw socket FAILED`); `SOCK_RAW`+`IP_HDRINCL` requires
  `CAP_NET_RAW`, which the app lacks. So on Android the transport cannot be raw
  IP from the app — it must be either (a) **VpnService TUN** (creatable by the
  app, no raw socket), or (b) the **ADB/UID-2000** route like Igareck. This
  reinforces keeping the transport behind a trait: `RawIpTransport` for the
  Linux desktop/container and soak-in-container, `TunTransport` (VpnService fd)
  for Android production, and an optional ADB raw path for on-device soak.
- The TSPU may fingerprint more than TS; if #429 alone doesn't move the batch,
  iterate to add fake-TTL tuning / seq overlap.

## Consequence of the device raw-socket finding

The MVP engine is transport-agnostic. Two device transports:
1. **TunTransport** — bind smoltcp/hand-written TCP to the `VpnService` TUN fd
   (fd from Kotlin, passed to Rust). The app can create TUN; we then own the
   TCP to the server at packet level. This is the production path.
2. **ADB raw soak** — to validate the engine against the real TSPU *before*
   the TUN plumbing, run the soak binary via `adb shell` (UID 2000 has
   `CAP_NET_RAW`) on the device. Quick experiment path, like Igareck.

Plan: build+unit-test `RawIpTransport` in the container now; for the first
device TSPU validation, use the ADB raw soak (UID 2000) since it needs no
VpnService work; then build `TunTransport` for the client.

## UPDATE 2026-12-04 (decisive): raw sockets unavailable on this device

Verified via adb: **both the app UID and UID 2000 (shell) get
`APP_UID raw socket FAILED`** for `SOCK_RAW`. This device forbids raw IP
sockets entirely (SELinux/seccomp), contradicting the ADB-raw shortcut idea.

Therefore on Android the **only** packet-level path is **VpnService TUN** (the
app creates the TUN fd via `VpnService.Builder`, no raw socket). Consequences:

- `RawIpTransport` (raw `IP_HDRINCL`) is **dev/desktop-only** (container has
  `cap_net_raw`). Good for building/unit-testing the engine and Linux desktop.
- **On-device TSPU validation requires `TunTransport`** bound to the VpnService
  TUN fd. The "validate on device first via ADB raw soak" plan is **dead**.
- Implement the transport trait with **two backends from the start**:
  `RawIpTransport` (Linux/container) and `TunTransport` (fd-based, works for
  Linux TUN and Android VpnService fd — both give raw IP packets via
  read/write). Unit-test `TunTransport` with a **pipe-backed fake TUN** (no
  CAP_NET_ADMIN needed).

## Revised MVP steps

1. Transport trait + `RawIpTransport` (container): unit-test packet IO against a
   local TCP peer over `127.0.0.1` (real kernel TCP on one side, our engine on
   the other) — proves state machine and #429 segment plan in the open-egress
   container.
2. `TunTransport` (fd → IP packets); unit-test with pipe-backed fake TUN.
3. Android: wire VpnService TUN fd into `TunTransport`; run soak batch on-device
   for the real TSPU pass-rate number.

Container validates *correctness*; device validates *bypass effectiveness*. No
raw-socket shortcut exists on this Android.

