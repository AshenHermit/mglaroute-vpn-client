# Icon Generator Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the 4-bit ICO converter with a Tauri CLI wrapper that turns one master PNG into desktop, Android, iOS and Store icons.

**Architecture:** A Node wrapper resolves source/CLI/output paths, runs local `tauri icon` in a temporary output directory, then copies generated files into tracked icon locations. Tests inject a fake CLI runner to assert arguments, filtering and missing-source behavior without depending on real graphics tooling.

**Tech Stack:** Node 22 ESM, `@tauri-apps/cli` already installed at `apps/desktop/node_modules/@tauri-apps/cli/tauri.js`, Vitest, pnpm root script.

**Spec:** `docs/superpowers/specs/2026-12-08-icon-generator-design.md`

## Global Constraints

- Source path default: `assets/app-icon.png`; optional first CLI argument overrides it.
- Master source should be square, recommended 1024x1024; no source PNG committed by this plan.
- Generator must use the local Tauri CLI, not add external deps.
- Root command: `pnpm icons:make [path]`.
- Desktop config remains `apps/desktop/src-tauri/tauri.conf.json`; it already lists only the 5 consumed desktop icons.
- Generated outputs are tracked; no gitignore changes for these paths.
- On Windows invoke CLI through `cmd /c`; elsewhere invoke Node directly.
- Missing source => clear error mentioning resolved path, exit code 1; no partial overwrite.

## Review Focus

- Non-square or tiny source PNG: require square and at least 512x512; test rejects a 1024x512 PNG with actionable message.
- Missing source PNG: test asserts no writes and error mentions path.
- Tauri CLI non-zero status: test asserts runner status propagated and no writes.
- Windows progress output misread by PowerShell: implementation uses `cmd /c` on win32; test asserts win32 runner argv includes `cmd /c`.
- Unrelated CLI output (e.g. `64x64.png`, `icon.icns`) does not pollute tracked icon dirs: test filters/copies only expected output names.
- If source path argument points outside repo: allowed; no path traversal restrictions required.

---

### Task 1: Icon generator wrapper and tests

**Files:**
- Create: `scripts/make-icons.mjs` (replaces existing content)
- Create: `scripts/make-icons.test.mjs`
- Modify: `package.json:23` (add `icons:make` script)
- Modify: `docs/superpowers/specs/2026-12-08-icon-generator-design.md` (already created by prior plan; no change needed unless behavior differs)

**Interfaces:**
- Consumes: `node:child_process`, `node:fs`, `node:path`, `node:os`, `process.argv`.
- Produces: exported `runGenerateIcons({ sourcePath, projectRoot, runner, platform })` returning `{ copied: string[] }`; runner signature `({ command, args, cwd }) => { status: number, stdout?: string, stderr?: string }`.
- Produces CLI command: root `pnpm icons:make [path]` calls `node scripts/make-icons.mjs [path]`.

- [ ] **Step 1: Write failing tests for source validation and copy mapping**

Create `scripts/make-icons.test.mjs` with tests:
1. `rejects missing source without writing outputs` — temp dir, call `runGenerateIcons` with missing `source.png`, assert rejects with `/ENOENT|Cannot read|source/i` and that destination `icons/icon.ico` does not exist.
2. `rejects non-square source` — fixture source with minimal 1x1 PNG bytes overridden to IHDR 1024x512, assert rejects with `/square|1024x512/i`.
3. `rejects source smaller than 512px` — IHDR 256x256, assert rejects with `/512/i`.
4. `passes --output temp dir and copies expected desktop files` — fake runner writes fake files into `args[args.indexOf('-o')+1]`, returns `{status:0}`; assert copied set includes `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, `icon.ico`, `android/...`, `ios/...` mapped paths, and no `64x64.png` or `icon.icns`.
5. `uses cmd /c on win32` — fake runner records command; call with `platform:'win32'`, assert command is `cmd` and args include `/c`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm vitest run scripts/make-icons.test.mjs`
Expected: FAIL with module not found / `runGenerateIcons` undefined.

- [ ] **Step 3: Implement `scripts/make-icons.mjs`**

Implement:
- `resolveProjectRoot()` from `import.meta.url` (`scripts/..`).
- `readPngSize(buffer)` parse IHDR at byte 16/20, validate PNG signature and dimensions.
- `runGenerateIcons({ sourcePath, projectRoot = resolveProjectRoot(), runner = spawnSync, platform = process.platform })`:
  - validate source exists/size/square
  - create temp dir with `mkdtempSync(join(tmpdir(), 'mglaroute-icons-'))`
  - runner call: on win32 `{ command: 'cmd', args: ['/c', tauriJsPath, 'icon', sourcePath, '-o', tempOut] }`; else `{ command: 'node', args: [tauriJsPath, 'icon', sourcePath, '-o', tempOut] }`. `cwd` = `apps/desktop`.
  - throw on status !== 0 including stdout/stderr text
  - copy expected files from temp output to project locations. Desktop names copy to `apps/desktop/src-tauri/icons/`. Android `android/**` copy to `apps/desktop/src-tauri/gen/android/app/src/main/res/`. iOS `ios/**` copy to `apps/desktop/src-tauri/gen/ios/App/App/Assets.xcassets/`. StoreLogo*.png and Square*Logo.png from root of temp output copy to `apps/desktop/src-tauri/icons/`. Ignore other generated files (`64x64.png`, `icon.icns`, etc.).
  - recursively remove temp dir in `finally`.
- Export `runGenerateIcons`; main block calls it with `process.argv[2] ?? assets/app-icon.png` and prints copied paths count, catches error => `console.error`, `process.exitCode=1`.
- Include `spawnSync` default runner wrapper that passes `{ encoding:'utf8' }` and accepts `{command,args,cwd}`.

- [ ] **Step 4: Add root script**

Add to root `package.json` scripts: `"icons:make": "node scripts/make-icons.mjs"`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `pnpm vitest run scripts/make-icons.test.mjs`
Expected: PASS.

- [ ] **Step 6: Run full JS suite**

Run: `pnpm test`
Expected: PASS (existing Nx tests may emit pre-existing warnings).

- [ ] **Step 7: Commit**

```bash
git add scripts/make-icons.mjs scripts/make-icons.test.mjs package.json docs/superpowers/specs/2026-12-08-icon-generator-design.md docs/superpowers/plans/2026-12-08-icon-generator.md
git commit -m "feat: generate icons from master PNG"
```
