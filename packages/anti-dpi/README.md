# mglaroute-anti-dpi — userspace DPI-bypass layer

A standalone Rust crate (workspace path `packages/anti-dpi`) that runs a local
SOCKS5 proxy and fragments the **first TLS ClientHello** of each connection so a
stateful DPI box (TSPU/RKN) cannot read the SNI from a single TCP segment.

- No root: the upstream client (xray) just uses this proxy.
- Our own implementation (ideas/algorithm references only; no GPL code copied).

## Layout

| File | Purpose |
|------|---------|
| `src/tls.rs` | Detect a TLS ClientHello and locate the SNI host bytes (bounds-checked). |
| `src/desync.rs` | `Strategy` (None/Split/SplitReverse/Disorder/DisorderReverse) → ordered `(offset,len)` writes. |
| `src/rules.rs` | Per-SNI-host `Skip`/`Force` overrides with `*` wildcards. |
| `src/socks.rs` | SOCKS5 server: CONNECT, connect upstream, relay, desync the first payload. |
| `examples/socks.rs` | Manual runner: `cargo run --example socks -- 127.0.0.1:1081 split 2 2`. |
| `tests/socks_e2e.rs` | Real SOCKS client → mock upstream; asserts the hello arrives in ≥2 reads. |

## Wiring into xray (the key integration)

xray's VLESS outbound must dial the server **through** this proxy. Use
`streamSettings.sockopt.dialerProxy` pointing at a `socks` outbound:

```json
"outbounds": [
  { "tag": "proxy", "protocol": "vless",
    "settings": { "vnext": [ ... ] },
    "streamSettings": { "sockopt": { "dialerProxy": "antidpi" }, ... } },
  { "tag": "antidpi", "protocol": "socks",
    "settings": { "servers": [ { "address": "127.0.0.1", "port": 1081 } ] } }
],
"routing": { "rules": [ { "type": "field", "network": "tcp,udp", "outboundTag": "proxy" } ] }
```

The `proxy` outbound must be the routed one (not `antidpi` first), otherwise the
request goes straight to the socks target and never through VLESS.

## Build for Android (aarch64)

```sh
export NDK=/opt/android-sdk/ndk/26.3.11579264
export TOOLCHAIN=$NDK/toolchains/llvm/prebuilt/linux-x86_64
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$TOOLCHAIN/bin/aarch64-linux-android21-clang
export CC_aarch64_linux_android=$TOOLCHAIN/bin/aarch64-linux-android21-clang
cargo build --example socks --target aarch64-linux-android
```

## Measured results (device behind TSPU)

Chain proven correct on device: `in -> proxy`, `redirecting to antidpi`,
`dialing 127.0.0.1:1081`, then dial the real server. See findings below.

> Status: the transport and fragmentation are correct, but on the tested TSPU
> network every userspace strategy (split @2/5/43/60, split-reverse, disorder)
> still hangs at the post-connect handshake. This TSPU appears to reassemble
> TCP and/or fingerprint the reality handshake, which application-layer segment
> splitting cannot defeat. Kernel-level fake/low-TTL desync (zapret/nfqws via
> TUN or ADB) is the next avenue.

### Batch result (device, 69 vless servers from the black list)

| Strategy | Passing |
|----------|---------|
| `none`   | 3 / 69 — all `tls/xhttp` via CDN front (`cloud-de04.dynv6.net`, `demsnp.welnax.ir` ×2) |
| `split 2`| same handful — **no reality server flips to OK** |

All `reality/tcp` servers fail with and without desync. The 3 that pass are
CDN-fronted xhttp-over-TLS. Conclusion: userspace SOCKS fragmentation does **not**
defeat this TSPU; the pass is a property of the server/CDN, not our layer.

## Why the working strategy needs packet-level access

The strategy that works on the operator's PC (Igareck **429 — hostfakesplit**,
`zapret2`) uses, per `windows/README_Стратегии_Windows_v1.0.txt`:

- `hostfakesplit` — fake inserts **in place of the SNI name**, real parts around them;
- a **random fake host** when none is set;
- **`tcp_ts=-1000`** — shifts the **TCP Timestamp** option in the TCP header;
- `disorder_after` — reorder the segment after SNI;
- `nofake2` — second fake insert disabled; `repeats=1`.

`tcp_ts=-1000`, `fake` (low-TTL), `seqovl`, `AutoTTL`, `badsum` all rewrite the
IP/TCP header or inject raw segments. A SOCKS proxy sees only the payload, so it
**cannot** reproduce them — which is exactly why our split fails where 429 works.

### How Igareck's Android app does it (reference architecture)

`android/` in `igareck/anti-dpi-for-russia` (GPL-3.0-or-later) exposes the same
`127.0.0.1:1080` SOCKS front we do, but underneath runs **nfqws2 + Lua + lwIP +
TAP** at **packet level**:

- Bundles native **`libnfqws2.so`** (the zapret2 engine) per ABI;
- Uses an **embedded ADB** (`libadb-android`, wireless-debugging pairing) to run
  nfqws2 as **UID 2000 (shell)** — enough to create a TAP device and capture /
  rewrite packets **without root**;
- A **lwIP** userspace stack terminates the app's TCP through the TAP;
- Strategies are the full zappret2 catalogue TCP1–TCP484 (incl. `tcp_ts`).

So the no-root path to `tcp_ts`/fake is: **ADB shell (UID 2000) + TAP/TUN + a
packet rewriter**, not application-write fragmentation.

## Direction for mglaroute

- Short term: prefer **xhttp/CDN-fronted** servers — they pass the TSPU with no
  desync (measured).
- Real fix: a **packet-level desync engine** (TUN/TAP + lwIP-style stack, able to
  set TTL, rewrite TCP TS/seq/checksum, inject fakes). Options: (A) own
  smoltcp-based rewriter in Rust; (B) embed zapret2/nfqws2 like Igareck (GPL-3.0,
  ADB+UID 2000 on Android). The `mglaroute-anti-dpi` SOCKS crate remains useful
  only where a network tolerates application-layer splitting.

