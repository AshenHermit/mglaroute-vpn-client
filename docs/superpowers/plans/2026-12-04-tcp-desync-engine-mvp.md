# Implementation Plan: TCP desync engine MVP (bare TLS handshake)

Spec: `docs/superpowers/specs/2026-12-04-tcp-desync-engine-mvp-design.md`

New standalone crate: `packages/desync-engine` (lib + `soak` bin). No root
Cargo workspace exists — the crate is standalone and later wired into
`apps/desktop/src-tauri` via a path dependency (not in this plan).

Engine = userspace TCP client over a raw IP socket (`IP_HDRINCL`, container has
`cap_net_raw`), applying the #429 preset to a real ClientHello, and deciding
pass/fail by receiving a valid TLS ServerHello. Android uses `TunTransport`
later; the transport is a trait so strategy/tcp code is shared.

## Conventions

- Rust 2021 edition, `rust-version = "1.90"` (image toolchain).
- Crates: `libc` (raw sockets, tuntap consts), `thiserror` for errors,
  `tokio` only in the `soak` bin (engine core is sync — simpler to reason about
  packet timing; the bin drives endpoints sequentially or with a small thread
  pool).
- No `unsafe` outside the `transport` module (raw syscalls there).
- Every network byte order conversion via `to_be_bytes`/`from_be_bytes`.
- Tests run in the container; they must **not** depend on TSPU and must **not**
  rely on external proxy (container egress is open, `no_proxy` only covers
  loopback — but engine tests use `127.0.0.1` peers).
- Each task ends with `cargo test` green + a commit.

## File structure (created by this plan)

```
packages/desync-engine/
  Cargo.toml
  src/
    lib.rs            // re-exports; module docs
    packet.rs         // IPv4 + TCP build/parse, checksums, options (TS)
    tls.rs            // ClientHello builder + ServerHello detector
    strategy.rs       // Strategy429 plan for the first ClientHello
    tcp.rs            // minimal client FSM over Transport
    transport.rs      // Transport trait; RawIpTransport; FakeTransport (tests)
    engine.rs         // open(endpoint, strategy) -> handshake result
    bin/soak.rs       // CLI batch runner
  tests/
    packet_roundtrip.rs
    handshake_local.rs   // real kernel TCP on 127.0.0.1 as the server
```

---

## Task 1 — Crate skeleton + packet header build/parse

**Goal:** crate compiles; IPv4+TCP header can be built and parsed with correct
checksums.

Files: `Cargo.toml`, `src/lib.rs`, `src/packet.rs`,
`tests/packet_roundtrip.rs`.

`src/packet.rs` API:

```rust
pub struct TcpOptions { pub ts_val: Option<u32>, pub ts_ecr: Option<u32> }
pub struct IpPacket { /* raw bytes */ }

/// Build an IPv4+TCP segment. No payload beyond `payload`.
pub fn build_ipv4_tcp(
    src: [u8;4], dst: [u8;4], ttl: u8, df: bool,
    src_port: u16, dst_port: u16,
    seq: u32, ack: u32, flags: u8, window: u16,
    options: &TcpOptions, payload: &[u8],
) -> Vec<u8>;

/// Parse a received IPv4+TCP packet: 4-tuple, seq/ack/flags, options, payload.
pub struct ParsedTcp {
    pub src: [u8;4], pub dst: [u8;4],
    pub src_port: u16, pub dst_port: u16,
    pub seq: u32, pub ack: u32, pub flags: u8,
    pub ts_val: Option<u32>,
    pub payload_off: usize,
}
pub fn parse_ipv4_tcp(raw: &[u8]) -> Option<ParsedTcp>;
pub fn ipv4_tcp_checksum_ok(raw: &[u8]) -> bool;     // for tests

pub const TCP_SYN: u8 = 0x02;
pub const TCP_ACK: u8 = 0x10;
pub const TCP_RST: u8 = 0x04;
pub const TCP_FIN: u8 = 0x01;
pub const TCP_PSH: u8 = 0x08;
```

Rules:
- IP header: version 4, IHL 5 (no IP options), total length, id 0, `DF` flag
  when `df`, TTL passed in, proto 6, header checksum, src, dst.
- TCP header: data offset = 5 + option words; options encoded as
  `NOP,NOP,TS(10)` when `ts_val` set (TS kind 8, len 10, val, ecr), padded to
  4-byte multiple with NOPs; pseudo-header checksum over TCP (incl. options +
  payload).
- `parse_ipv4_tcp` must bounds-check every field and reject non-IPv4 / non-TCP.

**Tests (`tests/packet_roundtrip.rs`):**
- Build a SYN with TS, parse it back: same 4-tuple, `seq`, `flags==TCP_SYN`,
  `ts_val` present and equal.
- `ipv4_tcp_checksum_ok` true for a built packet; flip a payload byte → false.
- Build with `ttl=3` → parsed IP TTL is 3 (expose `ttl` in `ParsedTcp`).
- Build with IPv4 options absent → `payload_off` equals computed header size.

Run: `cargo test` in crate dir.

Commit: `feat(desync-engine): packet build/parse with TCP TS option and TTL`.

---

## Task 2 — TLS ClientHello builder + ServerHello detector

**Goal:** build a real-ish ClientHello for a given SNI (with Timestamp-bearing
ours later carried by the TCP layer, not TLS) and detect a ServerHello reply.

Files: `src/tls.rs`, `Cargo.toml` (add `mglaroute-anti-dpi = { path = "../anti-dpi" }`
for `find_sni`), `tests/packet_roundtrip.rs` additions or a new
`tests/tls_parse.rs`.

`src/tls.rs` API:

```rust
/// Build a TLS ClientHello record for `host`. Must be a valid ClientHello so
/// reality/reality-like servers answer. Includes a host_name SNI ext.
pub fn build_client_hello(host: &str, random: [u8;32]) -> Vec<u8>;

/// True if `data` starts with a TLS handshake record carrying a ServerHello.
pub fn is_server_hello(data: &[u8]) -> bool;

/// Re-export for splitting.
pub use mglaroute_anti_dpi::tls::{find_sni, Sni};
```

Rules:
- `build_client_hello` emits: record `16 03 01 len`; handshake `01 len`;
  version `03 03`; 32-byte `random`; session id len 0; cipher suites
  `00 02 13 01`; compression `01 00`; extensions: SNI host_name (as in
  anti-dpi test helper) + a couple of benign exts; lengths filled correctly.
- `is_server_hello`: `len>=6 && data[0]==0x16 && data[5]==0x02`.
`find_sni(&hello)` must locate the host and return absolute `start/len`
(assert in tests that `hello[start..start+len] == host.as_bytes()`).

**Tests:**
- `build_client_hello("example.com", r)`; `is_tls_client_hello` (from
  anti-dpi) true; `find_sni` returns bytes equal to `"example.com"`.
- `is_server_hello(&[0x16,0x03,0x03,0x00,0x02,0x02,...])` true;
  `is_server_hello(&client_hello)` false; short buffer false (no panic).

Commit: `feat(desync-engine): TLS ClientHello builder + ServerHello detector`.

---

## Task 3 — Transport trait + RawIpTransport + FakeTransport

**Goal:** abstract packet IO; raw IP send/recv on Linux; an in-memory fake for
tests.

Files: `src/transport.rs`, `src/lib.rs` (export).

```rust
pub trait Transport {
    /// Send a fully-built IPv4 packet (checksum already set).
    fn send(&self, packet: &[u8]) -> std::io::Result<usize>;
    /// Blocking read of the next IPv4 packet whose 4-tuple matches ours.
    /// Returns owned bytes.
    fn recv(&self) -> std::io::Result<Vec<u8>>;
    fn local_ip(&self) -> [u8;4];
    fn local_port(&self) -> u16; // chosen by engine
    fn peer(&self) -> ([u8;4], u16);
}
```

`RawIpTransport` (Linux, `cfg(target_os="linux")`, `cap_net_raw`):
- `RawIpTransport::connect(peer_ip, peer_port, local_port) -> io::Result<Self>`:
  opens `socket(AF_INET, SOCK_RAW, IPPROTO_RAW)`, sets `IP_HDRINCL`; opens a
  second `SOCK_RAW, IPPROTO_TCP` for receive (raw recv gives copies of all TCP).
- `send` writes the packet.
- `recv` loops `read` on the recv socket, parses with `parse_ipv4_tcp`, filters
  to `peer_ip:peer_port -> local_ip:local_port`, returns bytes; other packets
  are dropped.
- `local_ip`: derived by connecting a `UDP` socket to `8.8.8.8:80` and reading
  `getsockname`, or `IpAddr` from a route lookup; simplest: open UDP to peer,
  `getsockname().ip()`.

`FakeTransport` (always available, used by engine unit tests): holds two in-memory
channels; `send` pushes to an `outbox` the test reads; `recv` blocks on an
`inbox` the test fills. `#[cfg(any(test, feature = "test-transport"))]` or simply
in a `test_support` module compiled for tests + the `handshake_local` integration
test (put `FakeTransport` behind `pub mod test_support` gated by `cfg(test)` won't
work for integration tests — instead make it `pub` under a `testing` feature, and
enable it in dev-dependencies via `features=["testing"]` on the crate? No — the
crate is the same; expose `pub mod fake` unconditionally, small cost).

Simplify: expose `pub mod fake` unconditionally (tiny, harmless in prod).

**Tests (`src/transport.rs` `#[cfg(test)]` or `tests/`):**
- `RawIpTransport::connect((127,0,0,1), <a listening port>, 40001)` succeeds in
  the container (only checks sockets open; no traffic).
- `FakeTransport`: send then read from outbox returns identical bytes; feed to
  inbox then `recv` returns them.

Commit: `feat(desync-engine): Transport trait, raw IP + fake transports`.

---

## Task 4 — Strategy #429 plan for the first ClientHello

**Goal:** given the ClientHello bytes + its SNI offsets, produce an **ordered
list of `OutSegment`** the TCP layer will transmit verbatim, expressing
`hostfakesplit:disorder_after:nofake2:tcp_ts=-1000`.

Files: `src/strategy.rs`.

```rust
pub enum Strategy { None, HostFakeSplit429 { fake_host: String, ts_offset: i32 } }

pub struct OutSegment {
    pub seq: u32,          // absolute seq for this segment
    pub ttl: u8,           // IP TTL (fakes low, real default)
    pub ts_val: u32,       // TCP TSval to stamp
    pub data: Vec<u8>,     // TCP payload bytes for this segment
    pub fake: bool,        // true for injected fake segments
}

pub struct PlanInput<'a> {
    pub hello: &'a [u8],
    pub sni_start: usize,
    pub sni_len: usize,
    pub isn: u32,          // initial seq used for the payload stream
    pub now_ts: u32,       // current TCP TSval
    pub real_ttl: u8,
    pub fake_ttl: u8,
}

/// Build the ordered output segments (seq numbers are absolute; the engine
/// sends them in this order). Real bytes keep contiguous seq numbers covering
/// `hello`; fakes reuse the SNI span's seq (zapret's overlap) but are marked
/// `fake` and sent with low TTL.
pub fn plan(strategy: &Strategy, input: &PlanInput) -> Vec<OutSegment>;
```

Rules for `HostFakeSplit429`:
- Real coverage: `hello` is split at `sni_start` and `sni_start+sni_len` into
  A (before SNI), B (the SNI bytes), C (after SNI). A,B,C have contiguous
  `seq = isn + offset`.
- `tcp_ts=-1000`: real segments `ts_val = now_ts.wrapping_sub(1000)`; fakes use
  `now_ts`.
- `hostfakesplit` + `nofake2`: emit **one** fake segment carrying a fake TLS
  record whose SNI is `fake_host`, at `seq = isn + sni_start`, `ttl = fake_ttl`,
  `fake=true`.
- `disorder_after`: send order = `[A, fake, C, B]` (post-SNI part C before the
  SNI span B) — i.e. "disorder after SNI". (Exact zapret order chosen to match
  the description: real parts around fakes, after-SNI reordered; this ordering
  is a tunable we may adjust after device results — note it in a comment.)
- `Strategy::None`: single segment `A+B+C` (=whole hello), `ts_val = now_ts`,
  `ttl = real_ttl`.

**Tests (`src/strategy.rs` `#[cfg(test)]`):**
- `None`: one segment, data == hello, seq == isn, ts == now.
- `429`: real segments' seq numbers, when sorted by seq, cover `0..hello.len()`
  contiguously with no gaps/overlaps; exactly one `fake` segment; fake
  `seq == isn + sni_start`; real `ts_val == now−1000`; fakes `fake==true` with
  `ttl==fake_ttl` and real `ttl==real_ttl`.
- Output order starts with the pre-SNI part A and has C before B.

Commit: `feat(desync-engine): #429 strategy plan for ClientHello`.

---

## Task 5 — Minimal TCP client FSM over Transport

**Goal:** three-way handshake, send a planned stream (in the strategy's order,
with per-segment TTL/TS), read the server's reply bytes, close.

Files: `src/tcp.rs`.

```rust
pub struct HandshakeOutcome { pub received: Vec<u8> /* first bytes from peer */ }

pub struct TcpClient<'t, T: Transport> { /* seq/ack/ts state */ }
impl<'t, T: Transport> TcpClient<'t, T> {
    pub fn new(t: &'t T, isn: u32, ts_val: u32) -> Self;
    /// SYN -> wait SYN-ACK -> ACK. Returns peer ISN.
    pub fn connect(&mut self, timeout: Duration) -> io::Result<()>;
    /// Send ordered OutSegments (each as its own IP packet with its ttl/ts/seq),
    /// then ack what we can, then read up to `want` payload bytes or until
    /// timeout/no-more. Returns received bytes.
    pub fn send_plan_and_read(&mut self, segs: &[OutSegment], want: usize, timeout: Duration)
        -> io::Result<Vec<u8>>;
    pub fn close(&mut self);
}
```

Rules:
- `connect`: build SYN (`seq=isn`, `flags=SYN`, TSval=`ts_val`, window 65535),
  send, loop `recv` until TCP SYN|ACK matching `ack==isn+1` and peer seq;
  record `rcv_nxt=peer_seq+1`, peer `ts_val` for TSecr; send ACK. Honor
  `timeout` (checked by summing recv waits — recv is blocking; implement via
  `set_read_timeout` on the raw recv socket exposed by the transport, or loop
  with a deadline and a short socket timeout; simplest: Transport::recv takes a
  `Duration` timeout — revise trait to `recv(&self, timeout: Duration)`).
- Revise `Transport::recv` to `recv(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>>`
  (None on timeout) — update Task 3 accordingly (do this revision in Task 3).
- `send_plan_and_read`: for each `OutSegment` build the packet with its
  `seq`, `ttl`, `TcpOptions{ts_val:Some(seg.ts_val), ts_ecr:Some(peer_ts)}`,
  `flags=ACK|PSH`, payload `seg.data`; `send`. After all, `recv` with `timeout`,
  accept packets with payload into `received` (advance rcv_nxt/ack), until
  `want` bytes or timeout.
- `close`: send FIN, best-effort.

**Tests:**
- Local-only FSM test with `FakeTransport`: drive a scripted SYN-ACK back into
  the inbox, assert `connect` sends a SYN (outbox) then an ACK; assert
  `send_plan_and_read` emits one packet per `OutSegment` in order with the
  segment's TTL and TSval (parse the sent bytes with `parse_ipv4_tcp`).
- (The real-kernel test lives in `tests/handshake_local.rs`, Task 6.)

Commit: `feat(desync-engine): minimal TCP client FSM with per-segment TTL/TS`.

---

## Task 6 — Engine glue + local end-to-end handshake test

**Goal:** `engine::handshake(endpoint, strategy, timeout) -> Result<Outcome>`
that connects, plans, sends, and returns whether a ServerHello arrived.

Files: `src/engine.rs`, `tests/handshake_local.rs`.

```rust
pub struct Endpoint { pub ip: [u8;4], pub port: u16, pub sni: String }
pub struct Outcome { pub passed: bool, pub received_len: usize }

pub fn handshake<T: Transport>(t: &T, ep: &Endpoint, strategy: &Strategy,
                               timeout: Duration) -> io::Result<Outcome>;
pub fn run_raw(ep: &Endpoint, strategy: &Strategy, timeout: Duration) -> io::Result<Outcome>;
```

- `handshake`: build ClientHello for `ep.sni`; `find_sni`; `TcpClient::connect`;
  `strategy::plan`; `send_plan_and_read(want ~= 4096)`; `passed =
  tls::is_server_hello(&received)`.
- `run_raw`: opens `RawIpTransport` to `ep`, calls `handshake`.

**Test `tests/handshake_local.rs`** (container, open egress, loopback only):
- Start a real `std::net::TcpListener` on `127.0.0.1:0`. Spawn a thread that
  accepts one TCP connection with a normal kernel socket, reads the ClientHello
  bytes our engine sent, and writes back a canned ServerHello record
  (`16 03 03 00 04 02 00 00 00`-ish valid prefix).
- Run `engine::run_raw({127,0,0,1, port, "example.com"}, Strategy::None, 2s)`.
- Assert `outcome.passed == true` — proves: raw send/recv, real 3-way handshake
  against the kernel, payload delivery, and ServerHello detection all work.
- Also run with `HostFakeSplit429` and assert the kernel-side listener still
  receives a full ClientHello (it will see extra fake segments too; the test
  reads until it has the real hello length or timeout, then replies). `passed`
  true. (This validates fake injection doesn't break the real stream on a
  permissive peer; the TSPU effect is measured on device.)

Commit: `feat(desync-engine): engine glue + local end-to-end handshake test`.

---

## Task 7 — `soak` CLI batch runner (bare TLS handshake A/B)

**Goal:** run a list of endpoints with `none` and `429`, print pass/fail.

Files: `src/bin/soak.rs`.

CLI:
```
soak --input endpoints.txt --strategy none|429 [--timeout 3] [--concurrency 8]
```
`endpoints.txt` lines: `ip:port sni`. Prints `PASS ip:port sni strategy` /
`FAIL ...`, and a final summary `passed/total`. Uses `std::thread` pool of
`--concurrency`; per endpoint calls `engine::run_raw`.

- Add `[[bin]] name="soak" path="src/bin/soak.rs"` to `Cargo.toml`.
- Parse args by hand (no clap dependency needed) or add `clap`; hand-parse is
  fine for MVP.

**Tests:** a small `#[cfg(test)]` for arg parsing; the real run is manual on
device/container.

Commit: `feat(desync-engine): soak CLI for none-vs-429 handshake A/B`.

---

## Task 8 — Build for Android arm64 + device runner (validation, not merged code)

**Goal:** produce the `soak` arm64 binary and a device script that measures
pass-rate on the TSPU. This task produces **no library code changes** — it is
the acceptance test.

Steps (documented in the plan, run by operator/agent):
1. Cross-compile:
   ```sh
   export NDK=/opt/android-sdk/ndk/26.3.11579264
   export TC=$NDK/toolchains/llvm/prebuilt/linux-x86_64
   export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$TC/bin/aarch64-linux-android21-clang
   export CC_aarch64_linux_android=$TC/bin/aarch64-linux-android21-clang
   cargo build --release --bin soak --target aarch64-linux-android
   ```
   **Blocker known from spec:** Android forbids raw sockets even for UID 2000.
   So the raw transport **cannot run on the device**. Therefore the on-device
   measurement of #429 needs `TunTransport` (Task 9) — see below. Task 8 as
   written only proves the *binary* builds; it cannot produce a TSPU number with
   raw transport.

**Reality check:** since raw is unavailable on Android, the first real TSPU
number requires Task 9 (TUN). The container cannot substitute (no TSPU). So
acceptance is deferred to Task 9.

Commit: none (validation task) or a doc note.

---

## Task 9 — TunTransport (fd-based) + Android VpnService wiring (required for device)

**Goal:** drive the same engine from a TUN fd so it can run on Android
(VpnService) — the only device packet path.

Files: `src/transport.rs` (add `TunTransport`), plus Android-side glue in
`apps/desktop` (separate, described but its code is out of this crate).

`TunTransport`:
- wraps an `fd` (owned or borrowed); `read(fd)` gives one IPv4 packet,
  `write(fd)` sends one. Same 4-tuple filtering as `RawIpTransport`.
- For the **client side** the engine still keeps its own TCP to the server; but
  with TUN the packets come from the kernel's TUN queue — meaning the app's own
  outbound TCP to the server must be **routed into the TUN** (the VpnService
  captures it) and the engine must **answer** it as the server would... This is
  the "smoltcp owns both sides" model: the engine terminates the app's TCP from
  the TUN and originates the server TCP through the same TUN with the #429
  manipulations applied to the server-facing stream.

  Concretely for MVP: engine exposes **two** `TcpClient`s bridged: one faces the
  TUN (the app), one faces the server (with #429). This is the smoltcp-both-sides
  architecture from the spec; implement the bridge once the raw path is proven.

**Unit test:** `TunTransport` over a pipe-backed fake TUN (`socketpair` gives two
fds; write an IP packet to one end, `recv` reads it) — no CAP_NET_ADMIN.

**This task is large and belongs to the follow-up "client integration" pass.**
MVP acceptance (raw transport) is proven in the container (Task 6) and the plan
records that the **device TSPU number needs Task 9**, which is deferred.

---

## MVP definition of done

- Tasks 1–7 complete, `cargo test` green in `packages/desync-engine`.
- Task 6 proves the whole raw pipeline end-to-end against the kernel on
  `127.0.0.1` (handshake completes, ServerHello detected, for both `none` and
  `429`).
- The container soak run works against real servers (it will PASS broadly
  because the container has open egress — this is a smoke test of the binary,
  **not** a TSPU measure).
- Documented outcome: real TSPU pass-rate requires `TunTransport` on the device
  (Task 9), which is the immediately following pass.

## Order of execution

1 → 2 → 3 (incl. `recv(timeout)` signature) → 4 → 5 → 6 → 7 → (doc) 8 → 9 next
pass. Tasks 1–2 are independent and can be parallelized; 4 depends on 2; 5
depends on 3; 6 depends on 4+5; 7 depends on 6.

## Risks / tunables

- Segment send order for `disorder_after` is a guess; if device results are
  poor, try `[A, fake, B, C]` and `[fake, A, C, B]`.
- Fake TTL value (default 3) is a tunable; zapret uses path-estimation
  (`AutoTTL`). MVP uses a fixed low TTL (3) — document it.
- `ts_offset = -1000` per strategy 429; exact wrapping arithmetic matters
  (`now.wrapping_sub(1000)`).
