# Design: Android TSPU live validation for `desync-engine`

Status: proposed. Awaiting approval before implementation planning.

Date: 2026-12-11

## Verdict

READY WITH RISKS

## Source

Brief / roadmap item:

- Next iteration: connect an Android phone with the operator's TSPU enabled to a Windows PC over `adb`.
- Test and implement in parallel on the basis of the current `desync-engine`.
- The selected base is the current Rust `desync-engine`, not a zapret2 static library.

Related issues:

- GitHub issues were not checked; this is a local spec.

Related code:

- `packages/desync-engine/`
- `packages/desync-engine/src/bin/soak.rs`
- `packages/desync-engine/src/bin/soak_tun.rs`
- `packages/desync-engine/src/transport.rs` — `TunTransport` exists.
- `packages/desync-engine/src/tls.rs` — synthetic X25519 key_share.
- `packages/desync-engine/src/strategy.rs` — strategies `429` and `480`.
- `packages/desync-engine/src/engine.rs` — reason classification.
- `packages/desync-engine/LEDGER.md`
- `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MglarouteVpnService.kt`
- `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MglarouteVpnPlugin.kt`
- `docs/superpowers/specs/2026-12-04-tcp-desync-engine-mvp-design.md`
- `docs/superpowers/specs/2026-12-10-desync-engine-live-validation-design.md`
- `docs/superpowers/plans/2026-12-04-tcp-desync-engine-mvp.md`
- `docs/e2e-checklist.md`

## User Outcome

On a real Android device behind the operator TSPU, produce reproducible, reason-coded results for `none`, `429`, and `480`. Use those results as the acceptance gate for anti-DPI work, not as a guaranteed bypass claim.

## Problem

Deterministic tests are green, but the current live raw handshake in `pktlab` remains failed:

```text
none: reason=Io
429:  reason=HttpError
480:  reason=HttpError
```

Open causes include the synthetic X25519 key_share, TCP SYN/options/window/MSS/SACK/timestamp fingerprint, incomplete real ECDHE, and TSPU-sensitive behavior. `pktlab` has clean egress and cannot substitute for the operator device.

## Approaches Considered

1. **Current `desync-engine` on a real TSPU device — selected.**
   - Reuses the existing Rust engine, `soak`, `soak_tun`, `TunTransport`, and reason codes.
   - Fastest path to honest device evidence and focused iteration.
   - Leaves zapret2 extraction as a fallback.

2. **zapret2 as a static library / C ABI — deferred.**
   - Would require a fork, extracting `nfqws2` internals, initializing global params/Lua/conntrack, and implementing a stable wrapper API.
   - Higher integration cost and license notice burden.
   - Not needed until the current engine has a fair device trial.

3. **Two parallel implementation tracks — deferred.**
   - More coverage, but doubles surfaces and makes evidence attribution harder.
   - Revisit only if the current engine fails after the first honest device trial.

## Goals

- Run the same endpoint fixture with `none`, `429`, and `480` on the real device.
- Make every result reason-coded and reproducible.
- Separate clean-egress container evidence from TSPU device evidence.
- Feed observed failures into focused code iteration without claiming a bypass prematurely.

## Non-goals

- No guaranteed bypass claim.
- No zapret2 static library or C ABI in this pass.
- No root, `iptables`, `NFQUEUE`, or raw sockets on Android.
- No Tauri UI changes, subscription changes, or xray config changes.
- No iOS and no Windows anti-DPI integration.

## Scope

In:

- ADB-driven on-device validation harness.
- Android `VpnService` TUN fd path, or another Android-safe packet path that does not require root.
- Reason-coded comparison of `none`, `429`, and `480`.
- Continued implementation of `desync-engine`.
- Real x25519/ECDHE key_share when required by evidence.
- TCP SYN/window/MSS/SACK/timestamp fingerprint iteration.
- Strategy tuning driven by device evidence.
- Evidence log/ledger with device model, Android version, network condition, date, endpoint list, result counts, and pass-rate deltas.
- Non-zero harness exit on failed acceptance criteria while preserving all evidence.

Out:

- Static linking zapret2 into the app.
- Root-dependent packet capture or injection.
- Emulator results as acceptance evidence.
- UI exposure of a fake or unverified anti-DPI status.
- Final acceptance of the Android anti-DPI feature if real-device runs remain incomplete.

## Environment Constraints

- Dev container: open egress, no TSPU, not an effectiveness test bed.
- `pktlab`: `CAP_NET_RAW`, `CAP_NET_ADMIN`, `/dev/net/tun`, `iptables`, `tcpdump`; still clean egress, no TSPU.
- Android device: app UID cannot create raw sockets; no root raw path is available.
- Production Android packet path is `VpnService.Builder.establish()` TUN fd.
- `soak_tun` already supports `--fd` and `--fd-socket` with `SCM_RIGHTS` fd handoff.
- `soak_tun` currently lacks parity with `soak` for strategy `480` and reason-coded output; this gap must be closed before device acceptance.

## Proposed Implementation Direction

### Likely files/modules

- `packages/desync-engine/src/tls.rs` — real x25519/ECDHE key_share path and strict extension parsing.
- `packages/desync-engine/src/engine.rs` — reason classification shared by `soak` and `soak_tun`.
- `packages/desync-engine/src/tcp.rs` — TCP options/fingerprint iteration.
- `packages/desync-engine/src/transport.rs` — `TunTransport` corrections, if evidence requires them.
- `packages/desync-engine/src/bin/soak.rs` — keep reason-coded output canonical.
- `packages/desync-engine/src/bin/soak_tun.rs` — add `480`, reason codes, failure marker, device-safe output.
- `packages/desync-engine/tests/*` — deterministic tests, no TSPU.
- `packages/desync-engine/LEDGER.md` — evidence separation and current status.
- `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MglarouteVpnPlugin.kt` — fd handoff/command surface if needed.
- `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MglarouteVpnService.kt` — session/TUN lifecycle if needed.
- `docs/e2e-checklist.md` — operator procedure.

### Implementation notes

- `TunTransport` and `run_tun` already exist; do not reimplement them.
- `soak_tun` must accept `--strategy 480` and print the same stable reason codes as `soak`.
- The device bridge must pass the TUN fd without violating Android process/fd inheritance rules; current `fd_socket` receive path is the starting point.
- Keep deterministic unit tests independent from device and network.
- Device runs are `#[ignore]`, script-only, or otherwise excluded from normal `cargo test`.
- Real x25519 must be isolated in the TLS module and unit-tested by structure/length assertions; completing a TLS session is optional unless needed for diagnosis.
- Do not print subscription URLs, credentials, raw configs, or unexpected payloads. Endpoint SNI may appear only in the explicit operator fixture.

### Reuse existing code

- `Engine::run_tun`
- `TunTransport`
- `soak` reason classification and CLI conventions
- endpoint fixture format: `ip:port sni`
- existing `LEDGER.md` evidence style
- existing e2e checklist structure

## Acceptance Criteria

- [ ] Deterministic suite remains green after every code change: `cargo test --release`, no network.
- [ ] Android target check remains green: `cargo check --manifest-path packages/desync-engine/Cargo.toml --target aarch64-linux-android`.
- [ ] On-device harness reports per-endpoint reason codes for `none`, `429`, and `480`.
- [ ] The same endpoint list, timeout, concurrency, and ordering are used for all three strategies.
- [ ] Results are recorded with timestamp, Android API level, device model, network condition, and TSPU-expected-on marker.
- [ ] Harness exits non-zero when the baseline is invalid or no strategy beats `none`, while preserving all evidence.
- [ ] `LEDGER.md` clearly separates clean-egress `pktlab` evidence from real TSPU device evidence.
- [ ] If `429` or `480` beats `none`, the report includes exact pass-rate delta and repeat count.
- [ ] If neither beats `none`, status remains failed/blocked and the next suspected cause is recorded.
- [ ] No bypass claim is made from a single device run.

## Validation

Automated:

```sh
cargo test --release --manifest-path packages/desync-engine/Cargo.toml

cargo check --manifest-path packages/desync-engine/Cargo.toml \
  --target aarch64-linux-android
```

Device harness, exact command to be fixed by the implementation plan:

```sh
adb devices
adb install <test-apk-or-app>
adb shell <on-device-soak-command> --input endpoints.txt --strategy none
adb shell <on-device-soak-command> --input endpoints.txt --strategy 429
adb shell <on-device-soak-command> --input endpoints.txt --strategy 480
adb pull <device-result-path> evidence/2026-12-11/
```

Manual:

- Connect the phone to the Windows PC over `adb`.
- Confirm the phone is on the operator network with TSPU active.
- Confirm VPN consent is accepted.
- Run `none`, `429`, and `480` in the same session.
- Capture result files and redacted `logcat` output.

## Risks And Dependencies

- A real device is required; emulator and pktlab cannot prove TSPU behavior.
- Android apps cannot use raw sockets, `NFQUEUE`, `iptables`, or root packet injection here.
- Synthetic X25519 may keep producing false negatives.
- Real ECDHE may still be insufficient if TSPU fingerprints TCP options/window/MSS/SACK/timestamps.
- TUN fd handoff and app exclusion must prevent VPN loopback.
- Operator network conditions or TSPU rules may change between runs.
- zapret2 remains a fallback, but static-library/C ABI work is out of scope.
- The current `desync-engine` license is `AGPL-3.0-only`; third-party notices must remain intact.

## Open Questions

- Should the endpoint fixture reuse `packages/desync-engine/tests/data/endpoints.txt`, or should a new reality/tcp-only list be collected?
- Acceptance threshold: any positive delta over `none`, or a minimum pass-rate margin?
- How many repeated device runs are required before accepting a strategy?

## GitHub Issue Body

Title:

```text
Android TSPU live validation for desync-engine
```

Body:

```markdown
Validate the current `desync-engine` on a real Android device connected to a Windows PC via adb. The device must be on the operator network with TSPU active.

Compare `none`, `429`, and `480` with the same endpoint fixture, timeout, and concurrency. Record reason-coded results and pass-rate deltas. Keep pktlab/container evidence separate from TSPU device evidence.

Acceptance:
- deterministic tests stay green;
- Android target check stays green;
- device harness emits reason codes for all strategies;
- failure marker fires when baseline is invalid or no strategy beats `none`;
- LEDGER records evidence honestly with no bypass claim unless repeated device runs show a positive delta.

Out of scope:
- zapret2 static library;
- root/iptables/NFQUEUE;
- UI/client integration;
- iOS;
- guaranteed bypass claims.
```
