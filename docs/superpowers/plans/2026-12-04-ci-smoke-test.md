# Plan: CI smoke test — app process survives startup

## Goal

Catch startup panics (class: Tauri plugin config deserialization) in CI before
release. Panic like `PluginInitialization("log", "invalid type: map, expected
unit")` killed process silently — installed app never opened, no logs written.

## Approach

New job `smoke-release`: `cargo build --release` → launch `.exe` → assert
process alive after wait window. No WebView2 needed — panic occurs during
`generate_context!()` before window creation. Tauri GUI app stays resident
past startup when init succeeds.

Alive-check only (user choice). Process not exited ⇒ pass. Later runtime
failures (missing xray, no connect attempt) irrelevant — xray launches on
user connect, not startup (`lib.rs` setup spawns loops only).

## Files

Create:
- `scripts/smoke-startup.mjs` — launch + poll + assert runner

Modify:
- `.github/workflows/ci.yml` — add `smoke-release` job
- `scripts/ci-config.test.mjs` — line 21 asserts exactly 2 `timeout-minutes`
  entries; must become 3 or existing green gate breaks

## Tasks

### 1. `scripts/smoke-startup.mjs`

ESM, Node 20, follows repo `scripts/` convention (`.mjs` with shebang-free
plain module, vitest-covered sibling later optional).

Signature: accepts exe path via `process.argv[2]` or required env
`SMOKE_EXE`. Exits 0 alive, non-zero dead.

Logic:
- Resolve path, assert exists (clear error if not).
- `spawn(path, [], { detached: false, stdio: 'ignore' })`.
  - Windows release build has `windows_subsystem = "windows"` → no console,
    no stdout to capture. Alive-check is the only reliable signal.
- Poll `proc.kill(0)` every 250 ms up to `SMOKE_TIMEOUT_MS` (default 10000).
- If exit before timeout: print exit code + signal, `process.exit(1)`.
- If alive at timeout: kill child tree, `process.exit(0)`.
  - Use `taskkill /pid X /t /f` fallback since release exe may spawn tokio
    worker processes; plain `proc.kill()` can orphan them.
- Guard: if exe path missing → exit 1 with message.

### 2. `.github/workflows/ci.yml`

Add job after `test-rust`:

```yaml
  smoke-release:
    runs-on: windows-latest
    timeout-minutes: 30
    env:
      TAURI_CONFIG: '{"bundle":{"externalBin":[],"resources":[]}}'
    steps:
      - uses: actions/checkout@v4
      - uses: pnpm/action-setup@v4
        with:
          version: 9
      - uses: actions/setup-node@v4
        with:
          node-version: 20
          cache: pnpm
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: apps/desktop/src-tauri -> target
      - run: pnpm install --frozen-lockfile
      - run: cargo build --release --manifest-path apps/desktop/src-tauri/Cargo.toml
      - run: node scripts/smoke-startup.mjs apps/desktop/src-tauri/target/release/mglaroute-client.exe
```

Why `TAURI_CONFIG` same as `test-rust`: `tauri-build` validates `externalBin`
(xray.exe). Override skips sidecar check without real binary. App still starts
— xray only used on user connect.

Why `timeout-minutes: 30`: release build + link dominates; 25 insufficient
with cold cache.

### 3. `scripts/ci-config.test.mjs`

Line 21:
```js
assert.equal(workflow.match(/timeout-minutes:/g)?.length ?? 0, 2);
```
Change `2` → `3`. Update comment above to reflect three jobs. Add assertion
that smoke job exists:

```js
it("runs a smoke job that boots the release binary", () => {
  assert.match(workflow, /smoke-release:/);
  assert.match(workflow, /scripts\/smoke-startup\.mjs/);
});
```

## Verification

1. **Existing test breaks then passes** — before edit `pnpm vitest run
   scripts/ci-config.test.mjs` fails on count 3 vs 2; after edit green.
   Proves the coupling.
2. **Negative control** — revert `tauri.conf.json` to `"log": {}`, run
   `cargo build --release` + script → exit 1 with panic. Confirms test
   actually catches original bug. Restore afterwards.
3. **Positive** — with fix in place script exits 0.
4. Full gate: `pnpm test` (includes both JS + vitest) and CI green on PR.

## Risks

- **Headless runner + no WebView2**: Tauri may fail creating window even when
  config is valid, making smoke always-red. Mitigation: if red on valid
  config, check whether failure happens pre- or post-window. If unavoidable,
  downgrade to checking process survives ≥10 s OR install WebView2 in job via
  `choco install webview2-runtime`. Verify empirically before merging.
- **Release build time** on runner — 30 min cap; if too slow, build only the
  lib/bin with `--bin mglaroute-client` instead of full default members.

## Not in scope

- Full E2E (NSIS install + connect) — needs signing secrets, network.
- Log-file existence check — APPDATA path varies on runner.
- Auto-fix installed 0.2.3 — binary embeds config at compile time; needs 0.2.4.
