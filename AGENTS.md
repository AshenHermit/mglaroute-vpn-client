# mglaroute-vpn-client

Cross-platform VPN client for the mglaroute ecosystem. Companion to `../mglaroute-vpn-server`.

## Status

Windows desktop MVP implemented. Subscription import by URL, service profiles,
real delay + service probing, auto-sort, auto-reconnect with cooldown, system
proxy connect/disconnect with crash + startup restore. Linux x86_64 desktop
(AppImage) is supported too; Android pass implemented but not accepted; iOS
deferred. Design:
`docs/superpowers/specs/2026-11-24-mglaroute-vpn-client-design.md`.
Plan: `docs/superpowers/plans/2026-11-24-mglaroute-vpn-client-mvp.md`.
Manual pass: `docs/e2e-checklist.md`.

Linux x86_64 support implemented on top of the Windows MVP: the system proxy is
set through `http_proxy`/`https_proxy`/`all_proxy`/`no_proxy` for child processes
plus `gsettings` (GNOME), orphan prevention uses `PR_SET_PDEATHSIG` on spawned
cores and a `/proc` reaper that verifies the command line before killing, and
anti-DPI stays `unsupported`. Design (status `accepted`):
`docs/superpowers/specs/2026-12-04-linux-platform-support-design.md`. Plan:
`docs/superpowers/plans/2026-12-04-linux-platform-support.md`.

v2rayN-parity connect + probe pass implemented on top of the MVP: first-click
connect from a fresh import (explicit row selection, cache-free fallback),
independent connection/probe/mutation domains with distinct busy codes, parallel
mixed probe capped by `test_concurrency`, live per-server events, and no orphaned
xray cores (Windows Job Object + startup sidecar reaping). Design (status
`accepted`): `docs/superpowers/specs/2026-11-25-v2rayn-parity-connect-probe-design.md`.
Plan: `docs/superpowers/plans/2026-11-25-v2rayn-parity-connect-probe.md`.

Tray lifecycle pass implemented: closing the window hides it while the process
stays resident; left-click tray icon restores/focuses the window; right-click
menu has `Open` and `Exit`, where `Exit` disconnects first (proxy restored, xray
stopped, temp config removed) and then exits the process. Design (status
`accepted`): `docs/superpowers/specs/2026-11-26-tray-lifecycle-design.md`.
Plan: `docs/superpowers/plans/2026-11-26-tray-lifecycle.md`.

Release + in-app updater pass implemented: `pnpm installer:build` (fetch/verify
binaries, then `tauri build --bundles nsis`), tag-triggered
`.github/workflows/release.yml` publishing signed NSIS setup + `.sig` +
`latest.json`, startup/6 h update check and an `Updates` tab with Install /
Open release page actions. Design (status `accepted`):
`docs/superpowers/specs/2026-11-26-release-updater-design.md`.

Updater connection-preservation pass implemented: desktop `update_install` no
longer tears down the VPN — it only waits for all four domain guards, claims the
idempotent shutdown gate, downloads/installs and restarts; a failed download
releases the gate and leaves the live core, proxy and desired-on state intact
(no reconnect, no `update_reconnect` code path). Mobile `update_check` reads the
public `latest.json`, announces only a strictly newer dotted version and returns
`canInstallInApp: false`; install is not offered. The `Updates` tab is visible on
mobile too. Android release APKs are renamed at Gradle build time to
`mglaroute-<version>-universal-release.apk`. Design revisions:
`docs/superpowers/specs/2026-11-26-release-updater-design.md` → "Connection-preserving
install and mobile check revisions".

Subscriptions panel refactor implemented: add/edit happen in one modal with
`URL` and `Mglaroute` tabs; the latter builds a `format=subscription` feed link
for `https://api.mglaroute.ashen-hermit.space/api/feed` using enabled services
from the public `GET /api/feed/services` endpoint (Rust `feed_services`, no
WebView fetch). Editing a matching feed URL prefills the form. Subscriptions
render as separate cards. URL edits do not auto-refetch. Design (status
`accepted`): `docs/superpowers/specs/2026-11-28-subscription-manager-feed-design.md`.
Plan: `docs/superpowers/plans/2026-11-28-subscription-manager-feed.md`.

Responsive layout pass implemented: center-panel
breakpoints are container queries on the `@container` center zone — server rows
show Protocol/Address/State only at `@min-[560px]`, the Servers toolbar wraps
below `@min-[640px]`, the Settings tab list is a vertical list below
`@min-[500px]` and `grid-cols-5` above; rail filter labels show only at `lg`
and the rail header stacks at `sm`. The server card is a flex column whose
card header and sticky table head stay put while only the rows scroll
(`data-testid="server-rows"`). The connection panel is a full card at `lg`
(and below `sm`) and a compact header (active server, latency, power button,
chevron) at `sm`/`md`, with the right zone as its `@container` so the compact status label appears from 420px; expanded state is session-only component state. From
`sm` up the center zone is the single page scroller and the shell root is
`overflow-hidden`. The rail gear is a toggle from `sm` up: first click opens
Settings, second click restores the previous view; clicking another tab or a rail
filter exits Settings. Bottom nav "More" stays non-toggle on narrow screens.
Favorite is toggled from the details dialog, not the row.
Design (status `accepted`):
`docs/superpowers/specs/2026-12-07-responsive-ui-fixes-design.md`. Plan:
`docs/superpowers/plans/2026-12-07-responsive-ui-fixes.md`.

Current-server testing pass implemented: manual test controls include a
`Test current server` toggle with configurable seconds; a 1 s backend loop runs
a one-profile probe only while enabled, connected, proxy-up and permit-free.
Single-row cycle uses `sort: false`; no persisted loop timestamp or extra SQLite
table. Design (status `accepted`):
`docs/superpowers/specs/2026-12-08-current-server-testing-design.md`. Plan:
`docs/superpowers/plans/2026-12-08-current-server-testing.md`.

Manual server pin implemented: a successful explicit `connection_connect(Some(id))`
sets a session-only Rust pin and clears stale mass-cycle candidates. Ordinary
latency-based auto-reconnect (`reconnect_tick`, post-probe `apply_reconnect`)
does not switch away while the pinned server is connected and its current probe
sample passes; failure/absence failover and post-fault recovery still work.
Deliberate Disconnect/teardown clears the pin; recovery prefers the pinned
server when it is still present+enabled. UI selection follows authoritative
`connection-state` events, so a backend auto-switch cannot leave the power
button and row selection stale. Row latency/reachable still come from the
latest terminal `probe-server` event, and sequence guards keep a stale
`profile_list` response from overwriting them. Design:
`docs/superpowers/specs/2026-12-15-manual-server-pin-design.md`. Plan:
`docs/superpowers/plans/2026-12-15-manual-server-pin.md`.

Service body deep-probe pass implemented: service profiles pass only when each
2xx response delivers at least `serviceProbeBodyBytes` body bytes within one
`testTimeoutMs` budget; `0` keeps status-only checks. New setting
`serviceProbeBodyBytes` (TS camelCase, Rust/SQLite `service_probe_body_bytes`)
defaults to `32768`, clamps `0..=1048576`, persists via `PRAGMA user_version = 5`
and a v4→v5 additive column migration. Explicit proxy only; short body, stalled
stream or EOF before N fails the profile. No body or URL logging. Design
(status `accepted`): `docs/superpowers/specs/2026-12-09-service-body-deep-probe-design.md`.
Plan: `docs/superpowers/plans/2026-12-09-service-body-deep-probe.md`.

Server probe details pass implemented: each service result stores a safe failure
code, fixed reason, and per-service latency; fresh samples persist in SQLite
through `PRAGMA user_version = 6` (v5→v6 additive columns), while legacy rows
remain renderable without invented values. The server details dialog shows an
`Availability` section: overall state is `ok` only when every service result
is reachable, `failed` otherwise, `not tested yet` when there are no service
results and no `checkedAt`; plus delay, last check time, and one row per
enabled service (name, latency, `ok`/`failed`, reason). No in-dialog retest.
Design (status `accepted`):
`docs/superpowers/specs/2026-12-09-server-probe-details-design.md`. Plan:
`docs/superpowers/plans/2026-12-09-server-probe-details.md`.

Configurable successful HTTP status codes pass implemented: global setting
`serviceSuccessStatusCodes` (TS camelCase, Rust/SQLite
`service_success_status_codes`) defaults to `""`; empty means any 2xx. Value is
a comma-separated list of explicit codes (`100..=599`), e.g. `200,204,301,302`;
invalid tokens, out-of-range values and duplicates are dropped by Rust
`parse_status_codes`. Ranges such as `2xx` or `200-299` are invalid tokens.
Service profile checks only: the real-delay `generate_204` probe is unaffected.
Failure code stays `http_status` with fixed message `HTTP status not accepted`.
Persists via `PRAGMA user_version = 7` (v6→v7 additive column). Task:
`docs/backlog/2026-12-09-backlog-ready-specs.md` → Item 3.

Pretty Service Profiles pass implemented: service profile test URLs are rich
JSON entries (flat legacy JSON still decodes) with per-URL `deepProbe`, body-byte
and success-code overrides; one Add/Edit `ServiceProfileDialog` replaces
create-only rows. Global `serviceDeepProbeEnabled` (default `true`) plus
`serviceProbeBodyBytes` / `serviceSuccessStatusCodes` remain the defaults that
per-URL values override. Persists via `PRAGMA user_version = 8` (v7→v8 additive
column). Aggregate per-service probe results, commands/events and real-delay
probe are unchanged; no per-URL result rows or safe-code changes. Design
(status `accepted`):
`docs/superpowers/specs/2026-12-10-pretty-service-profiles-design.md`.

Server tags and blacklist pass implemented: free-form per-server tags are trimmed,
empty/`>64`-char values dropped, deduplicated in first-seen order, case-sensitive,
max 20 per server; SQLite `PRAGMA user_version = 11` adds `profiles.blacklisted`
and a normalized `profile_tags` table with indexes. Five typed commands
(`server_tag_add`, `server_tag_remove`, `server_tags_set`,
`server_blacklist_set`, `server_tags_list`) bring the command surface to 40.
`profile_list` deliberately keeps blacklisted rows so the dedicated Blacklisted
view can render them; every selection path (`probe`, manual/explicit connect,
auto-reconnect, recovery, best-candidate and auto-refetch upsert) excludes them.
Blacklisting the connected server clears the session pin and immediately switches
to the best eligible non-blacklisted server, or disconnects cleanly when none is
eligible; a busy connection returns existing `connection_busy`, and explicit
connect to a blacklisted id returns `not_found`. UI: rail tag chips plus a
separate Blacklisted filter, tag editor and blacklist control in server details,
row tag chips and blacklisted badge. No new safe error codes; tag text is never
logged or echoed into errors. Spec:
`docs/backlog/2026-12-20-server-tags-blacklist-ready-spec.md`. Plan:
`docs/superpowers/plans/2026-12-20-server-tags-blacklist.md`.

Routing refactor pass implemented: profile `enabled` removed from TS/Rust/SQLite;
only `isActive` selects the active profile. `routing_profile_activate({id,
activate})` selects that profile when `activate` is absent or `true`, or clears
every active profile in one transaction when `activate: false`; no extra command.
`routing_profile_create`/`routing_profile_update` accept optional
`catchAllOutbound` (`proxy` | `direct`); omitted on update keeps the stored
value, omitted on create defaults to `proxy`. The Add/Edit modal exposes a
`Catch-all outbound` select. v8→v9 migration rebuilds
`routing_profiles` without `enabled` and `routing_rules` schema-identically
(the identical rebuild is required because dropping the parent table would
cascade-delete rules with `foreign_keys = ON`); both indexes are recreated.
A v8 profile with `enabled = 0 AND is_active = 1` becomes active after upgrade
(accepted semantics). Settings → Routing now renders vertical profile cards
(name, active switch, Edit, Delete); Add/Edit uses one modal with a desktop
two-panel rule list + editor and a narrow-screen Animate UI Carousel of
rule-name buttons with compact enabled switches. Rule `enabled` stays. Saved-rule
toggles persist immediately; Save diffs changed rules and reorders by one-step
swaps. Schema `PRAGMA user_version = 9`. Source:
`docs/backlog/2026-12-10-routing-refactor-ready-spec.md`; plan:
`docs/superpowers/plans/2026-12-10-routing-refactor.md`.

RU geosite + direct catch-all pass implemented: `catch_all_outbound`
(`proxy`|`direct`) per routing profile, additive v9→v10 column (default
`proxy`; preset seeds with `direct`); the connection builder reads the active
profile's catch-all for the terminal field rule (unknown values fall back to
`proxy-out`). The bundled `geosite.dat` is the runetfreedom
`russia-blocked-geosite` full file (pinned tag in `scripts/xray-assets.mjs`,
sha256sum verified at fetch time; GPL-3.0 attribution staged next to the
assets) instead of the stock Xray one — all v2fly categories plus
`ru-blocked`/`ru-blocked-all`/`ru-available-only-inside` are available as
`geosite:` rule entries. Any routing profile's terminal catch-all outbound is
editable in the Add/Edit modal (`Catch-all outbound`: `proxy` | `direct`) and
via optional `catchAllOutbound` on `routing_profile_create`/`_update`; no SQL
needed. A fresh install (empty `routing_profiles`) seeds the
inactive preset `RU blocked only` (`catch_all_outbound = direct`, rules
`geosite:ru-blocked → proxy`, `geosite:ru-available-only-inside → direct`);
existing users get no auto-added profile. Spec:
`docs/backlog/2026-12-16-ru-geosite-direct-default-ready-spec.md`.

High-risk refactor pass implemented: `SAFE_CODES` centralized in
`packages/contracts/src/errors.ts` with a TS/Rust drift test, WebView shell
capability reduced to `core:event:default` + `updater:default` + `log:default`
(no `shell:allow-open`; release page still opens through validated Rust),
`SettingsForm` uses functional `setForm` updates and rolls back failed toggles,
and `apps/desktop/src-tauri/src/commands/mod.rs` is a facade over domain modules.
Design: `docs/superpowers/specs/2026-12-08-high-risk-refactors-design.md`. Plan:
`docs/superpowers/plans/2026-12-09-high-risk-refactors.md`.

Android VpnService TUN pass implemented but **not accepted**: real system VPN
via Android `VpnService` + Xray native `tun` inbound, Kotlin/Rust VPN plugin,
Android xray sidecars, gated desktop-only UI. CI compile gate `check-android`
runs `cargo check` for all four Android targets. Design (status `proposed` —
becomes `accepted` only after the operator device checklist passes on a real
API 34+ device): `docs/superpowers/specs/2026-11-28-android-vpnservice-tun-design.md`.
Manual device pass: `docs/e2e-checklist.md` → "Android (manual, real device)".

Android background operation pass implemented but **not accepted** (same device
gate): on mobile the Rust core starts the `MglarouteVpnService` foreground
service via the plugin `keep_alive` command and spawns `shade_action_loop`,
so probing/reconnect keep running with the activity hidden. The foreground
notification carries `Open app` (content intent), `Toggle VPN` and `Stop`
actions. Kotlin `onStartCommand` never starts a VPN session — it only queues
the action (`pendingAction`); the 1 s Rust loop polls `take_notification_action`
and executes: Toggle disconnects when connected/reconnecting, otherwise
connects the best eligible profile; Stop runs the shared shutdown
(`lifecycle::cleanup` → `vpn.stop()` → `app.exit(0)`). Still
`START_NOT_STICKY`: no auto-resume after process death, and `desired_connected`
stays session-only. Spec:
`docs/backlog/2026-12-12-android-background-db-persist-ready-spec.md`.

Four-item 2026-12-24 backlog pass implemented (source:
`docs/backlog/2026-12-24-android-background-desktop-single-instance-settings-dev-isolation-ready-spec.md`):
1. Android background lifetime: `App::run` callback keeps the Rust runtime and
   tokio loops alive after Activity destroy while the foreground service is
   running; explicit `Stop` and Disconnect semantics unchanged. Still **not
   accepted** until real-device checklist passes.
2. Desktop single-instance: `tauri_plugin_single_instance` in release desktop
   builds focuses the existing main window instead of spawning a second client
   and tray icon.
3. Deep probe toggle: `serviceDeepProbeEnabled` exposed in General Settings
   (default `true`), persisted as `service_deep_probe_enabled`.
4. Desktop dev data isolation: `dev_context()` overrides app dirs to
   `$LOCALDATA/com.mglaroute.client.dev` (and `/logs`) in desktop debug builds,
   so dev DB, `proxy_previous.json` and logs never touch production; on every
   dev launch `dev_data::seed_dev_db` copies a consistent read-only SQLite
   backup of `%APPDATA%\com.mglaroute.client\client.db` (Linux
   `$XDG_DATA_HOME/com.mglaroute.client/client.db`) into the dev dir.
   `MGLAROUTE_DEV_KEEP_DB=1` preserves the existing dev DB; seeding failures
   warn with `op=dev_seed_db code=<stable code>` and fall back to dev defaults.
   Plan: `docs/superpowers/plans/2026-12-24-dev-data-isolation.md`.

## Stack (fixed by operator)

- pnpm workspace + Nx. Node 22+.
- Desktop: Tauri v2 (Rust), Vite, React 19, TypeScript strict.
- UI: shadcn-style local Radix wrappers + Tailwind 4.
- State: Zustand 5 with `persist` only for non-secret UI preferences; durable data lives in SQLite.
- Rust side: `tauri` commands, `rusqlite` (SQLite), `reqwest`, `serde`, `tokio`. No extra web framework.
- Target: desktop Windows and Linux (x86_64) now. Android later; iOS after Android.
  All OS-specific behaviour behind Rust traits so mobile can reuse core logic.

## Layout

```
apps/desktop/
  src/                    React app: pages, features, shadcn ui, Zustand stores
  src-tauri/
    src/commands/         thin Tauri command surface
    src/core/             config snapshot builder, xray process supervisor
    src/subscription/     fetch + decode + upsert
    src/probe/            real delay + service checks
    src/storage/          SQLite schema + repositories
    src/platform/         PlatformProxy trait, Windows/Linux impls
    binaries/             bundled xray + anti-DPI engine assets (gitignored)
packages/contracts/       shared TS types/Zod schemas/safe error codes for Tauri payloads
packages/ui/              shared shadcn primitives
scripts/                  build-time binary fetch + license staging
docs/superpowers/specs/   design docs
```

## MVP scope

1. Desktop app (Windows) with import of subscriptions by URL.
2. Online-service profiles: named list of test URLs, add/edit/delete/enable/disable.
   Mirrors server entity: `name` (unique), `testUrls[]`, `isEnabled`, `isDefault`.
3. Per-subscription activation/deactivation + periodic auto-refetch. Subscription
   rows expose enable switch + per-row refetch interval (minutes) via
   `subscription_update`; fresh rows default to 15. Global settings
   `refetchIntervalMinutes` remains in storage/contract but is not shown in UI.
4. Periodic auto-test: real delay per server + reachability of all URLs of each active
   service profile through the same proxy; auto-sort by delay (failed last).
   Tests are a parallel mixed probe (one temporary core per server, up to
   `test_concurrency` at once) and run independently of a live connection.
5. Auto-reconnect: after each test cycle switch to best server if current is not best,
   with cooldown. Only servers passing all active service profiles are eligible.
6. connect/disconnect using system proxy on Windows (WinInet + registry, no admin).
   Restore previous proxy state on disconnect. TUN is a later feature.
7. Routing profiles in Settings → Routing: named profiles with a single `isActive`
   flag (no profile `enabled`), rendered as cards with one activation switch;
   Add/Edit uses one modal with ordered rules (remark, enabled, outbound
   (`proxy`/`direct`/`block`), domain and IP/CIDR lists with plain values plus
   `geosite:`/`geoip:` tags), a two-panel desktop editor and a Carousel rule list
   on narrow screens. Rules are read from SQLite and applied only when generating
   a fresh connect/reconnect config; a running core is never mutated. Builds
   bundle `geoip.dat` and `geosite.dat` from `xray-core` release assets next to
   xray; `XRAY_LOCATION_ASSET` points at `resource_dir/binaries`. Missing geo
   assets are a build error — no silent fallback. UI keeps routing state local
   (no Zustand persist); no drag-and-drop, import/export,
   port/protocol/network/inboundTag/process fields, or DNS rules.

## Not in MVP (current limitations)

- No desktop TUN mode — Windows: per-user WinInet registry proxy only, no admin
  or driver. Linux: `http_proxy`/`https_proxy`/`all_proxy`/`no_proxy` env vars
  plus `gsettings`, no admin or driver. Android TUN pass implemented but not
  accepted (see Status).
- No functional anti-DPI. Engine binaries, licence notices and disabled stubs
  ship in builds; every `anti_dpi_*` command reports `unsupported`. Windows:
  winws2.exe + WinDivert driver (admin/UAC). Linux: nfqws2 built locally +
  nftables NFQUEUE (root). zapret2/Igareck catalogue has no domain-list input;
  only strategy preset, adapter, TCP port scope. GPL-3.0 wrapper; WinDivert
  LGPL/GPL — preserve all notices.
- No Clash YAML / sing-box / v2ray JSON full-config import (v2rayN hands these
  to other cores).
- No `format=json` feed import — subscription text only.
- RAS-entry proxy iteration skipped — no `RasEnumEntriesW`, no dial-up proxy
  restore.
- Linux proxy limits: changes apply to child processes and new sessions;
  non-GNOME desktops have no `gsettings`, so only env vars apply; the AppImage
  tray needs `libayatana-appindicator3-1`; `no_proxy` uses hostname/CIDR form,
  not WinInet wildcards.
- iOS deferred — Android pass implemented but not accepted until real-device
  verification (see Status).
- No `subscription-userinfo` traffic/expiry parsing (v2rayN has none).
- No credential login to the server panel; client imports public subscription URLs only.

## Verification

- Dev compile cost: `apps/desktop/src-tauri/Cargo.toml` sets `[profile.dev] debug = 0`
  (full debuginfo made incremental rebuilds 33s vs ~5s here; line numbers in
  dev backtraces are gone). Cold dev build is ~88s; the dominant unit is
  Tauri's generated `windows v0.62.2` bindings (~34s of 12-core wall time).
  `rust-lld.exe` measured no reliable win over MSVC `link.exe` once debuginfo
  was off, so no `.cargo/config.toml` linker override is committed. Do NOT set
  `codegen-units = 4` for dev: the Cargo dev default is 256 incremental units,
  lowering it slows compilation. `cargo check` skips codegen/link for iteration.

- GitHub Actions is the authoritative check on PRs into `main` (`.github/workflows/ci.yml`): `test-js` (`pnpm test`), `test-rust` (`cargo test` with the test-only `TAURI_CONFIG` override) and `smoke-release` (`tauri build --no-bundle` plus headless boot; `xvfb-run` on Linux) run on `[windows-latest, ubuntu-22.04]`; `check-android` runs four Android `cargo check` targets. All must be green; local runs are optional.
- `pnpm test` runs Nx projects plus `vitest run scripts` (sha256/asset/release-config suites);
  exit code is meaningful. `pnpm build`: set `NX_DAEMON='false'` (Nx daemon flake).
  `Cannot switch to pnpm@9` was a local Corepack warning from older pnpm-9 runs;
  pnpm 10.12.1 is now the declared/pinned version in workflows and the AppImage
  image. Zod annotation warnings remain pre-existing.
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml`: plain command
  needs a bundled binary (tauri-build validates `externalBin`). Tests use a fake
  launcher; test-only `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'`
  skips the sidecar check without a real binary. Append `-- --test-threads=1`:
  the process-global `EVENT_SINK` in `state.rs` makes a parallel run flaky
  (`connect_port_in_use_returns_distinct_error_without_faulted_event`).
  With `MGLAROUTE_STARTUP_TRACE=1` plus debug level (dev default or
  `MGLAROUTE_LOG=debug`), fixed startup phase timings go to the log file — the
  `runtime-ready` line is buffered until the plugin attaches. No stderr window,
  no subscription data.
- Logs use `tauri-plugin-log` with plugin defaults: file at
  `%LOCALAPPDATA%\com.mglaroute.client\logs\mglaroute.log` (Tauri v2
  `app_log_dir()` is LocalAppData, not Roaming), rotation
  `KeepOne`, 40 KB cap. Default level `info` (`warn`/`error` included); dev
  builds and `MGLAROUTE_LOG=debug` enable `debug`. Every warn/error line is
  `op=<operation> code=<stable code>`; raw error text only at debug and only
  secret-free typed errors. No subscription URL, token or raw config in logs.
  Frontend `window.onerror`, `unhandledrejection` and React `ErrorBoundary`
  report through `plugin:log|log` with a sanitized summary + at most 3
  sanitized stack frames (no URL/query/credential assignment/absolute path).
  SAFE_CODES centralized in `packages/contracts/src/errors.ts`; drift against
  Rust `CommandError` variants is checked by `packages/contracts/src/errors.test.ts`.
- `pnpm binaries:fetch` / `pnpm binaries:verify`: fetch/verify staged xray with
  `.dgst` sha256. `XRAY_BINARY_PATH` overrides the binary for dev. No real binary
  in this checkout — `binaries:verify` fails with `ENOENT ... xray.exe.sha256`;
  deferred to a real build machine with network access.
- Both suites pass. Tests cover guard independence (`probe_busy` never blocks
  `ConnectionGuard` and vice versa; the mass and current probe permits are
  independent and their cancel watches are isolated), concurrency cap, per-server
  event order, cancellation, connect selection, Job Object assignment and startup
  reaping.
  Manual smoke on a real binary (orphan check) is operator-only; see
  `docs/e2e-checklist.md`.
- `pnpm installer:build` needs network + signing env
  (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). The root
  script loads gitignored `.env` via `dotenv-cli` before fetching, verifying and
  building; copy `.env.example` to `.env` for local smoke builds. Operator smoke
  test only, not a CI-unit step. `pnpm version:set <version>` bumps the
  root/desktop packages, `tauri.conf.json`, `Cargo.toml` and `Cargo.lock`
  together; the release tag must equal `v<version>` from `tauri.conf.json`.
  `pnpm vitest run scripts/release-config.test.mjs scripts/set-version.test.mjs`
  checks the release wiring (scripts, CLI dep, workflow inputs, updater config,
  version sync).
- Android: `pnpm binaries:fetch:android` / `pnpm binaries:verify:android`
  stage + verify the two published `Xray-android-*` assets as
  `xray-aarch64-linux-android` and `xray-x86_64-linux-android` (geo assets come
  from the verified arm64 zip). Signed AAB:
  `pnpm --filter @mglaroute/desktop exec tauri android build --aab --target aarch64 --target x86_64`
  (needs a gitignored keystore; independent of `installer:build`, no CI build).
  `check-android` in CI installs JDK 17 + Android SDK/NDK (LLVM bin on PATH),
  adds all four Android Rust targets and runs four `cargo check` commands with
  the test-only `TAURI_CONFIG` override — no binary downloads, no APK/AAB.
  Release tags also run a `build-android` job that stages xray via
  `binaries:fetch:android`/`verify:android`, injects the signing keystore from
  `ANDROID_KEYSTORE_PROPERTIES` + `ANDROID_KEYSTORE_BASE64`, builds a universal
  signed APK (`tauri android build --ci --apk --target aarch64 --target x86_64`)
  and publishes it via `publish-release`; the
  build remains `continue-on-error` so a broken Android job cannot block other
  publishable bundles. Real-device pass is operator-only; see
  `docs/e2e-checklist.md`.
- Linux build prerequisites: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`,
  `libayatana-appindicator3-1-dev`, `librsvg2-dev`. `pnpm installer:build:linux`
  (→ `installer:build:linux:inner`) runs `binaries:fetch:linux` (xray + geo
  assets only, no anti-DPI staging) then `scripts/appimage-build.sh`; that
  script runs the Docker build, which fetches/verifies binaries and runs
  `tauri build --bundles appimage` inside Ubuntu 22.04. `verifyBinaries` skips
  the `antiddpi/` check when `platform !== "win32"`. `tauri.conf.json` is one
  file for every target, so `build.rs` creates `binaries/antiddpi/.keep` on
  non-Windows — otherwise `tauri-build` rejects the
  `binaries/antiddpi/**/*` resource glob for matching nothing.
  `.github/workflows/ci.yml` runs `test-js`, `test-rust` and `smoke-release`
  on `[windows-latest, ubuntu-22.04]`; `release.yml` uses `build-windows`,
  `build-linux`, `build-android` and a single `publish-release` job that
  generates `latest.json` via `scripts/generate-latest-json.mjs`. Linux icons
  (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`) come from the
  Tauri icon generator through `pnpm icons:make`; `scripts/make-icons.mjs`
  defaults to master source `assets/app-icon.png` (not committed here) and
  copies generated icons into `apps/desktop/src-tauri/icons/`. All five icon
  files are listed in `tauri.conf.json` `bundle.icon`.
- Linux AppImage builds must run on Ubuntu 22.04, not on the dev container
  (Debian 12). `pnpm installer:build:linux` → `scripts/appimage-build.sh`
  → `docker build docker/appimage` → `scripts/appimage-build-inner.sh`.
  Rationale: linuxdeploy bundles the host GTK/WebKit stack but leaves
  `libharfbuzz.so.0` to the system (AppImage excludelist), so a Debian 12 build
  links a pango whose `hb_ot_layout_get_horizontal_baseline_tag_for_script`
  is missing from Ubuntu's harfbuzz and the AppImage dies with a symbol lookup
  error. Ubuntu 22.04 is the oldest base that ships `libwebkit2gtk-4.1-dev`.
  The inner script copies the freshly built AppImage to
  `apps/desktop/src-tauri/target/release/bundle/appimage/` and smoke-boots the
  extracted bundle under `xvfb-run` on the same 22.04 image, so an ABI break
  fails the build instead of a user's machine. Set `DOCKER=podman` to use
  podman; `--no-cache` only affects `docker build`.

## Contracts

- Typed Tauri command surface: `packages/contracts/src/commands.ts` exports a
  closed `COMMANDS` registry (`CommandName`, `CommandArgs`, `CommandResponse`).
  Frontend `invoke(name, args?)` in `apps/desktop/src/lib/invoke.ts` derives args
  and response schema from the name; generic `invokeWithSchemas` is module-private.
  Rust `command_list!` in `apps/desktop/src-tauri/src/lib.rs` matches the 40
  `COMMANDS`; `apps/desktop/src-tauri/src/commands/mod.rs` is a facade over
  domain modules so command names/imports stay stable. Design (status
  `accepted`):
  `docs/superpowers/specs/2026-12-08-typed-tauri-command-surface-design.md`. Plan:
  `docs/superpowers/plans/2026-12-08-typed-tauri-command-surface.md`.
- Safe command errors: `packages/contracts/src/errors.ts` owns the `SAFE_CODES`
  tuple and `CommandErrorCode`; `packages/contracts/src/index.ts` re-exports it
  and `apps/desktop/src/lib/invoke.ts` imports from
  `@mglaroute/contracts/errors`. `CommandInvocationError.code` is whitelisted;
  native error text never reaches the UI. `packages/contracts/src/errors.test.ts`
  verifies drift against Rust `CommandError` variants. WebView capabilities are
  `core:event:default`, `updater:default` and `log:default` only — no
  `shell:allow-open`; release page open remains Rust `shell::open` behind tag
  validation. `SettingsForm` uses functional `setForm` updates and rolls back a
  toggle when `persist` fails. Design/plan:
  `docs/superpowers/specs/2026-12-08-high-risk-refactors-design.md`,
  `docs/superpowers/plans/2026-12-09-high-risk-refactors.md`.
- Android asset + probe paths: geo `*.dat` are APK assets; Kotlin
  `MglarouteVpnPlugin.stageAssets()` copies them into `filesDir/binaries`.
  xray itself is packaged as `<abi>/libxray.so` (jniLibs, extracted by the
  loader into `nativeLibraryDir`) because Android 10+ W^X forbids `execve` from
  app storage. `stage_assets` returns `nativeLibraryDir`; Rust injects it into
  `XrayLauncher` and resolves `libxray.so` there (legacy staged ABI sidecar is
  a fallback), while `XRAY_LOCATION_ASSET` still points at `filesDir/binaries`.
  `dns_servers` must return a `JSArray`, not a Kotlin `List`: Tauri serializes a
  raw `List` as a JSON string and Rust rejects it as `InterfaceUnavailable`.
  The Android TUN config deliberately omits `autoOutboundsInterface`:
  `net.InterfaceByName()` uses netlink and fails without `NET_ADMIN`; uplink
  loop protection is `Builder.addDisallowedApplication`. Probe config/PID
  sidecars use the app data dir injected at bootstrap; Windows keeps system
  temp. Kotlin stops any foreground VPN session on every post-establish or
  early `start` failure, and the service returns `START_NOT_STICKY` so a
  process death cannot resurrect a notification with no TUN fd.
- Desktop tray lifecycle: `CloseRequested` hides the window (process stays
  alive); tray left-click / `Open` shows and focuses `main`; tray `Exit` runs
  `disconnect_impl` then `app.exit(0)` behind an idempotent shutdown gate.
  No new Tauri commands — WebView state is not on the exit path.
- Update pipeline: `bundle.createUpdaterArtifacts`, inline
  `plugins.updater.pubkey` (generated public key committed; private key only in
  GitHub Secrets), endpoint
  `https://github.com/AshenHermit/mglaroute-vpn-client/releases/latest/download/latest.json`,
  Windows `installMode: passive`. Tag `v<version>` must match `tauri.conf.json`.
  Secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`;
  `GITHUB_TOKEN` from Actions. `release.yml` generates `latest.json` with
  `scripts/generate-latest-json.mjs`, which prefers the NSIS artifact for
  `windows-x86_64`. Private key stays in GitHub Secrets, never in the repo.
- Desktop connection xray inbound listens on `0.0.0.0:<local_proxy_port>` (default
  `10808`), so the proxy is reachable via `localhost`, `127.0.0.1` and the
  machine's LAN address (for example `192.168.0.100`). Probe cores remain on
  `127.0.0.1` with ephemeral ports. The inbound has `noauth: true`: firewall must
  restrict LAN access to trusted devices.
- Proxy backend is chosen at compile time: `bootstrap` calls `default_proxy`
  (`WindowsProxy` on Windows, `LinuxProxy` on Linux). Both share
  `proxy_previous.json` and the `PreviousProxy` shape, so crash/startup restore
  works the same way. `LinuxProxy` writes the four `*_proxy` env vars plus
  `gsettings` (GNOME), and restores the captured `no_proxy` verbatim.
  `LINUX_NO_PROXY` is the default bypass list (hostname/CIDR form).
- Update commands: `update_check` (quiet `None` on failure; mobile reads public
  `latest.json`, announces only a strictly newer dotted version and sets
  `canInstallInApp: false`), `update_install` (all four domain permits, shutdown
  gate, download/install/restart; no VPN teardown or reconnect, failure only
  releases the gate), `update_open_releases` (Rust `shell::open`, validates
  GitHub release tag prefix). Progress event `update-progress` (`phase`,
  `received`, `total`); `update_busy` blocks a double install, `update` covers
  install/open failures with no raw plugin text. Terminal `done` progress is
  best-effort on Windows (updater may exit before the final event).
- Update state (`update`, `updateInstalling`, `updateProgress`) is session-only
  in Zustand; no SQLite change, no persisted "skip this version".
- Running client version: Tauri `app_version` returns
  `app.package_info().version` (currently `0.2.7`). `AppShell` fetches it once
  into session-only `clientVersion: string | null`; failure leaves it `null`
  with no notice (no native error text in UI). Render sites: `v{version}` in the
  `ServerRail` title row and `Current version {version}` in `UpdatePanel` on
  both cards (update-found and no-update); the available release keeps its own
  `Version {update.version}` line. No new contract schema or persisted value.
- Subscription decode is cascading best-effort, like v2rayN `AddBatchServers`:
  whole-body base64 (standard + URL-safe) → plain lines. MVP URI schemes:
  `vmess://` (legacy base64 JSON), `vless://`, `ss://` (SIP002 + legacy), `trojan://`.
  Bad lines skipped and counted. Dedup by exact link. `server_id` = stable hash of link.
- Real delay follows v2rayN probe shape, then aggregates: temporary xray core, `mixed` inbound on free loopback port,
  2 HTTP GETs to ping URL (default `https://www.google.com/generate_204`) through explicit
  loopback proxy. Final delay = median over positive ping samples plus one aggregate
  latency per enabled reachable service profile; failed ping attempts and failed/timeout
  service outcomes are excluded, even counts use integer floor-average (`u64`, no floats),
  and no positive ping yields `None` regardless of passing services. Failed/timeout services
  still make the server unreachable. UI labels stay `Delay`/`Latency`; no contract field,
  sample-array column or migration is added — legacy `profiles.latency_ms` values remain
  final until the next probe. Service URL check = 2xx on **all** URLs of a profile,
  through same proxy session; no OS-proxy fallback. Probe is a **parallel mixed** run:
  one temporary core per server via `buffer_unordered(test_concurrency)`, independent
  of the live connection (running a test never touches system proxy or the working core).
- `test_concurrency` (settings/contract) defaults to `10` (v2rayN
  `MixedConcurrencyCount`), clamped `1..=20`; stored in `settings.test_concurrency`
  behind `PRAGMA user_version = 2` (v1 → v2 `ALTER TABLE` migration).
- Per-server probe events drive live row state: `probe-server`
  (`status: testing | done | failed | cancelled`, `latencyMs`, `serviceResults`)
  fires before spawn and after each result; `probe-progress` after each server;
  `probe-cancelled` on accepted Stop; `probe-finished` (`cancelled: bool`) at the
  end. A row is highlighted only for the exact `profileId` in a `testing` event;
  its terminal event removes the highlight and immediately patches `latencyMs`
  and `reachable` in the table. `cancelled` removes the highlight but keeps the
  previous result. Payload shapes live in `packages/contracts/src/schemas.ts`.
- During a **mass** probe run, every row not yet settled in that run (outside
  `probeTestingIds` and outside `probeResultIds`) shows `not tested yet` in the
  State column. The row currently probing shows `Testing...`. A pending row with
  a prior positive `latencyMs` keeps that delay and is **not** dimmed; only
  never-tested rows stay dimmed with Delay `—`. `probeResultIds` is session-only,
  filled from each terminal `probe-server` event (`done`/`failed`; not
  `cancelled`) and cleared by `setProbeStarted`, a fresh `testing` event with no
  highlight left, `setProbeSettled` and `probe-finished`; `ServerTable` receives
  it as the `resultIds` prop. `checkedAt` is not used for this placeholder.
  The label disappears when the run settles or is cancelled.
- `probe-server` carries a `scope` (`mass` | `current`, default `mass` for older
  payloads). Current-server probes emit only scoped row-patch events: they never
  emit `probe-progress`/`probe-finished` and never touch `probeTestingIds`,
  `probeResultIds`, `probeRunning` or other rows. `testing` and `cancelled`
  events leave the stored delay untouched; terminal `done`/`failed` events patch
  only that row's `latencyMs`/`reachable`. A live-server test therefore cannot
  mark every other server `not tested yet` or block a concurrent mass run.
  `current_server_test_tick` holds the owned current-probe guard across the
  whole `run_current_impl().await`, so updater shutdown cannot acquire all
  guards while a temporary core is still in flight.
- Manual Run test sets only optimistic `probeTesting` on click (spinner, Stop
  test) and clears it in `finally`; it starts with `probeTestingIds: []` and
  never reads `test_concurrency`. A fast `probe_busy` or cycle error emits no
  per-server event, so this keeps visible feedback without lying about which
  cores actually run. The final `profile_list` re-fetch stays authoritative for
  persisted rows; `checkedAt` is not synthesized client-side. `probe-finished`
  keeps `cancelled`/`finishedAt` authoritative.
- Three independent guards emit distinct busy codes: `connection_busy`
  (connect/disconnect/apply_reconnect), `probe_busy` (probe_run/auto-test),
  `mutation_busy` (subscriptions/settings/refetch). `probe_busy` never blocks
  Connect. Stop test keeps partial samples but skips the global re-sort.
- Two independent probe domains share no permit or cancel watch:
  - **mass** (`probe_guard` / `probe_running` / `probe_cancel_tx`, via
    `probe_permit()` / `start_probe()` / `finish_probe()`): the auto-test cycle
    and a manual `probe_run`. The UI Stop button (`probe_cancel`) cancels only
    this domain.
  - **current** (`current_probe_guard` / `current_probe_running` /
    `current_probe_cancel_tx`, via `current_probe_permit()` /
    `start_current_probe()` / `finish_current_probe()` / `cancel_current_probe()`):
    the periodic single-server probe. It runs even while the mass cycle holds
    `probe_permit()` (and vice versa), so the live server is probed without
    waiting for a long mass cycle. A second current tick while one is already
    running skips (no new core; `op=current_server_test code=current_probe_busy`
    debug log) — no new public safe code. `cancel_current_probe()` flips the
    current watch only, called from `disconnect_impl` and when
    `settings_update` disables the feature; it never emits `probe-cancelled`
    (the current probe is silent). Mass Stop never cancels the current probe and
    a current Stop never cancels the mass cycle.
  - Total concurrent temporary cores stay bounded: mass uses up to
    `test_concurrency`, the current probe adds at most one, so `test_concurrency
    + 1`. `test_concurrency` semantics are unchanged.
  - `fresh_reconnect_candidates` belongs to the mass cycle only. The current
    probe passes `ReconnectProgress::current(...)` (`record_fresh_candidates:
    false`) so `probe_switch_plan` never appends to it; its instant failover
    still reads the cached SQLite candidates.
- Auto-test loop ticks once a minute but starts a cycle only when `test_interval_minutes` elapsed since the last start (`should_auto_test`). A zero interval means every tick; the loop takes the mass `probe_permit()` shared with manual Run test and resets the mass cancel flag through `start_probe()` so a stale stop cannot cancel the next run.
- Periodic current-server testing: `test_current_server_enabled` (default `false`) and `test_current_server_interval_seconds` (default `30`, clamped `1..=86400` on read/write; stored `0` reads as `1`) are in `SettingsPayload`/`SettingsUpdatePatch` as camelCase `testCurrentServerEnabled` / `testCurrentServerIntervalSeconds`. A 1 s loop (`CURRENT_SERVER_TEST_TICK`) starts a one-profile probe only when enabled, `Connected`, `system_proxy_enabled`, a connected profile id exists, and the current-probe permit is free (independent of the mass permit). It uses `run_current_impl(..., sort: false)`, the current cancel watch and `ReconnectProgress::current(...)` (read-only against the mass candidate set); absent/disabled current profile starts no core. False→true settings update bumps the schedule generation so a stale timestamp cannot delay the first run. No new SQLite table or persisted loop timestamp; no global re-sort for a single row.
- Stop test is immediate: `probe_cancel` sets the watch flag; the cycle drains without polling queued probes so no new temporary core is started after the click. Frontend sets `probeStopping` before `invoke`, locks the button and shows `Stopping…`; the backend `probe-finished` remains authoritative.
- A temporary probe core that fails at the infrastructure boundary (spawn/config/port timeout) is retried up to `PROBE_CORE_RETRIES` times in `probe_with_retry` before a profile becomes `failed_sample`. Network-level results (delay/service checks) are never retried. Cancellation stops retry attempts and prevents further spawns. No live proxy/connection state is used for probe results.
- Frontend row patching from `probe-server` requires a result for every enabled service profile; missing results no longer mark a server reachable.
- Service probe detail codes are safe and fixed: `empty_urls`, `proxy_config`, `client_config`, `request_failed`, `http_status`, `body_too_short`, `timeout`, `core_error` (temporary probe core failure) and `not_tested` (no saved result). No URL, body, native error text or config enters events, SQLite detail columns or the dialog. `Profile.serviceResults` is optional; the dialog renders only stored/present data.
- Reconnect decision loop runs every 1 s and reads persisted probe results only;
  it starts no new probe cores. Cooldown = 1 s means one decision per second.
  `reconnect_instant_on_failed_test` (default `false` in contract/defaults/parsing,
  UI switch `Reconnect instantly on failed test`, patch key
  `reconnectInstantOnFailedTest`) is the main gate for repeated automatic
  recovery and failed-server switching: `true` enables bounded recovery/yellow
  (`Reconnecting`; retry delay doubling from 1 s, capped at 60 s; recovery
  loop starts no probe cores) and switches immediately on a failed result for
  the connected server to the best passing candidate from this cycle's
  already-received `probe-server` samples, ignoring cooldown. Manual
  Disconnect cancels recovery immediately and clears desired-on. `false`
  means no repeated recovery or yellow state; a failed current server stays
  in place. It never reads SQLite for the mass-cycle instant target: cycle
  samples are persisted only after the run, so stored results may be stale.
  Exception: a single current-server cycle has no other fresh sample, so its
  instant failover uses cached passing results for the other servers. Both
  `Failed` and failed `Done` events are eligible. It never disconnects; with
  no passing candidate the current connection stays up.

- Auto-reconnect never disconnects on its own: `ReconnectDecision` has only
  `None` and `Switch { profile_id }`. With no passing candidate it returns
  `None`, so the live proxy stays up. Deliberate teardown stays limited to
  Disconnect, tray Exit and updater install. Targets are restricted to passing
  samples from the **current** probe cycle (`fresh_reconnect_candidates`), not
  cached SQLite results from older runs. A fresh sample is recorded only when
  its subscription is enabled, and `apply_probe_switch_plan` rechecks the
  target's subscription/presence after taking the connection permit. Outside a
  cycle the pool is empty, so no stale cached server can become the target.
- Immediate absent-server switch: `ReconnectProgress` wraps probe progress and,
  on each `probe-server` event with `status: done`, spawns
  `switch_if_current_missing`. Under the connection permit, gated by
  `auto_reconnect_enabled` and `Connected`, it switches when the current
  `profile_id` is absent from present enabled profiles and the fresh sample has
  positive latency and passes every enabled service profile. Target is the best
  eligible server: persisted candidates with the freshly probed one overriding
  its stored result. It reuses `connect_impl` (snapshot/guard/proxy ownership),
  never `disconnect_impl`; no "Disconnect" state, no proxy restore, no
  `last_switch` write (post-cycle `apply_reconnect` still owns that). Busy
  permit, auto-reconnect off, present current or failing sample ⇒ no switch.
- Absent-server recovery is ALSO driven by `reconnect_tick` (every 1 s,
  independent of probe cycles): after the cycle-candidate gate misses, the tick
  calls `probe::best_persisted_missing_target(&conn, current_id)` over persisted
  `candidates()` when `Connected`. Target preference is passing-first (positive
  latency + all enabled services) then any present+enabled profile with positive
  latency; lowest latency wins, id breaks ties, current id excluded, `u64::MAX`
  sentinels dropped. The connected id counts as still present when it appears in
  `candidates()` (built from `list_present_enabled`) at all — a failed/`null`
  stored latency (`u64::MAX`) is NOT "absent", so no cooldown-bypassing switch.
  No candidate ⇒ connection stays up and the tick retries.
  It takes `try_connection_permit` (busy ⇒ skip), re-reads the runtime connection
  and re-validates the target via `list_present_enabled` before `connect_impl`.
  Never `disconnect_impl`, no proxy restore, no `last_switch` write (the
  `reconnect_target` cycle path keeps owning the cooldown write).
- Absent connected server stays visible: when `connected` and the active id has
  no profile row, `ConnectionPanel` shows the fixed label
  `Connected server (not in list)` plus the backend `profileId`, never
  `No active server`. No new data source or command.
- No orphaned xray cores: every core joins a Windows Job Object
  (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) with a PID sidecar next to its temp config;
  startup reaping kills only PIDs verified as xray with a matching config path.
  `%TEMP%\mglaroute-probe-*` config/sidecar files are removed on stop/exit.
  Linux: every spawned core gets `PR_SET_PDEATHSIG(SIGKILL)` via `pre_exec`;
  the same startup reaper reads `/proc/<pid>/cmdline` and kills only a PID whose
  program is `xray` and whose `-c` argument names the sidecar's config file.
  Zombies (`Z`/`X`) count as dead; `ESRCH` is ignored.
- No console windows from spawned processes: `core::supervisor::apply_hidden_console`
  sets Windows `CREATE_NO_WINDOW` (`0x08000000`) on every child — xray cores and
  the `taskkill`/`tasklist`/`powershell` reaper helpers. GUI installs no longer
  flash a new console per core during connect or parallel probes; stdout/stderr
  stay null so raw config never reaches a sink. `apply_parent_death_signal` is
  the Linux counterpart: no console to hide, so it hooks the child's lifetime.
- Server feed is a valid import source: `GET /api/feed?format=subscription` (raw text,
  4 URI schemes). Feed is public, no JWT. `format=json` (scan metadata) consumption
  deferred — MVP imports subscription text only.
- xray + anti-DPI binaries are **bundled at build time**, not downloaded on first run.
  Build script fetches from GitHub releases with sha256 (`.dgst`) verification, then
  Tauri `externalBin` bundles them. `XRAY_BINARY_PATH` override for dev.
- SQLite tables: `subscriptions`, `profiles`, `service_profiles`,
  `profile_service_results`, `settings`. Test results never stored inside profile row.
  No migration for this pass: absent-server marking only flips `present = 0`.
- Never put subscription URLs, credentials or raw config into logs — or into
  probe PID sidecars/events (sidecars hold only a verified PID and config path).

## Conventions

- Terse output per `C:\Users\hermit\.config\opencode\AGENTS.caveman.md`.
- Keep server and client concerns separated; shared contracts documented at workspace root.
- Update this file and the spec when behaviour changes.
- Config generation and process launch must use one immutable snapshot, like v2rayN
  `CoreConfigContext`; no second source of truth.
