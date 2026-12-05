# Ledger — TCP desync engine MVP

Plan: docs/superpowers/plans/2026-12-04-tcp-desync-engine-mvp.md
Spec: docs/superpowers/specs/2026-12-04-tcp-desync-engine-mvp-design.md
Branch: feature/android-adaptation-research (not main; pre-existing uncommitted
changes untouched — only new files under packages/desync-engine and docs).

## Tasks

- [x] Task 1 — packet build/parse
- [x] Task 2 — TLS hello builder + ServerHello detector
- [x] Task 3 — Transport trait + Raw + Fake
- [x] Task 4 — Strategy #429 plan
- [x] Task 5 — TCP client FSM
- [x] Task 6 — engine glue + simulated handshake test
- [x] Task 7 — soak CLI

## Rulings
- Ruling: The raw-socket end-to-end test against a kernel peer CANNOT run in
  this container. The container kernel sends RST to the server's SYN-ACK (the
  SYN-ACK arrives at a port with no listening socket, so the kernel resets the
  flow) before/independently of our engine; the server then closes and our data
  is never accepted. We verified: (a) SYN→SYN-ACK works, (b) a pure ACK also
  triggers RST `seq=isn+1, ack=0` = our own kernel's RST echoing our seq, (c)
  `iptables`/`nft` absent, no CAP_NET_ADMIN (only cap_net_raw), `tcp_rfc1337`
  is read-only (can't disable kernel RST). Against real servers (`1.1.1.1:443`)
  same RST. — Why: no netfilter/sysctl control. — Cost if wrong: we might be
  misdiagnosing a checksum/seq bug as a kernel RST; mitigated by the pure-ACK
  case (no payload) still RSTing, which only kernel-side reset explains.
- Ruling: Verification in the container is therefore limited to unit +
  FakeTransport-FSM + packet-formation tests (all deterministic). The real
  handshake against a live server MUST run on a host with packet control (the
  operator's Windows PC via admin, or a Linux VM with CAP_NET_ADMIN + iptables
  RST-drop, or the Android device via TUN). — Cost if wrong: we ship an engine
  whose live path is untested until run on such a host; the design already
  requires device validation for the bypass number.
