# Desktop Single Instance Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Enforce a single desktop (release) client instance: launching the exe while a tray-resident instance runs focuses the existing main window instead of spawning another process/tray icon. Dev builds must coexist with the installed release app.

**Architecture:** `tauri-plugin-single-instance` (already in local Cargo cache at 2.5.5), registered first among desktop plugins in release builds only (`cfg(all(not(debug_assertions), desktop))`). Its callback calls a shared `lifecycle::focus_main_window` helper that shows, unminimizes, and focuses `main`. The lock key is derived from `tauri.conf.json` `identifier` (`com.mglaroute.client`) on Windows and Linux; gating registration to release builds keeps `pnpm dev:win` launchable alongside the installed app (whose dev DB is isolated per the companion dev-isolation plan).

**Tech Stack:** Rust (Tauri v2 plugin registration, `cfg` gates), `tauri-plugin-single-instance = "2"`.

**Spec:** `docs/backlog/2026-12-24-android-background-desktop-single-instance-settings-dev-isolation-ready-spec.md` → Item 2.

## Global Constraints

- Release-only locking: `#[cfg(all(not(debug_assertions), desktop))]`. No plugin in debug builds, no plugin on mobile/Android.
- Callback must not create a new window; it reuses `app.get_webview_window("main")` and is a no-op if missing. Restores hidden window after tray close.
- Register before `tauri_plugin_log` and `.setup(...)` so a second launch does no bootstrap side effects and no duplicate tray.
- Focus helper must be testable where possible; platform-specific foreground calls minimal and error-tolerant (safe log code on failure, no panic).
- No new safe error codes, no new Tauri commands, no contract change.

## File Structure

- Modify: `apps/desktop/src-tauri/Cargo.toml` — add `tauri-plugin-single-instance = "2"` under desktop-only `[target.'cfg(any(target_os = "macos", windows, target_os = "linux"))'.dependencies]`.
- Modify: `apps/desktop/src-tauri/src/lib.rs` — register plugin first (release + desktop), before `tauri_plugin_log`.
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs` — add `focus_main_window(app)` for desktop; reuse `show_main_window_handle` with `unminimize`.
- Test: `apps/desktop/src-tauri/src/lifecycle.rs` and `lib.rs` source-level guard tests matching existing patterns.

### Review Focus

- Plugin registration order matters: Tauri adds plugins in order, and `tauri-plugin-single-instance` docs explicitly say "Register it first among your app's plugins, since a second instance must be detected before the rest of your setup runs." On Windows the plugin creates its named mutex in `.setup()`, so registering it first prevents the second process from running bootstrap, tray creation, or log init.
- On Linux, `zbus` session bus may be unavailable (headless CI smoke test). Plugin warns via `tracing::warn!` and launches normally; no panic. Confirm CI `smoke-release` uses headless boot under `xvfb-run`.
- Debug gating decision: release-only locking (spec recommended default). Dev multi-instance is acceptable because dev DB/logs are isolated by Item 4. Do NOT key the mutex on identifier in debug builds — that would block dev while release runs.

---

### Task 1: Add `focus_main_window` helper and source-level tests

**Files:**
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs:104-107`, tests module at bottom

**Interfaces:**
- `pub(crate) fn focus_main_window<R: Runtime>(app: &tauri::AppHandle<R>)` — gets `main`, calls `show()` + `unminimize()` + `set_focus()`, no-op if missing, error-tolerant.

- [ ] **Step 1: Write failing source-level test in `lifecycle.rs` tests**

```rust
    #[test]
    fn focus_main_window_source_reuses_main_without_creating_windows() {
        let body = after("fn focus_main_window");
        assert!(body.contains("get_webview_window(\"main\")"));
        assert!(body.contains("unminimize()") || body.contains("show()"));
        assert!(body.contains("set_focus()"));
        assert!(
            !body.contains("WebviewWindowBuilder"),
            "single-instance callback must not create a new window"
        );
    }
```
(Where `after` is the existing helper in `lifecycle.rs` tests returning the function body from production source.)

- [ ] **Step 2: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml focus_main_window_source -- --test-threads=1`
Expected: FAIL (function missing).

- [ ] **Step 3: Implement `focus_main_window`**

In `lifecycle.rs` after `show_main_window_handle`:

```rust
#[cfg(desktop)]
pub(crate) fn focus_main_window<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
```

Keep `show_main_window_handle` for tray click/menu (can delegate to `show()` + `unminimize()` + `set_focus()` too; avoid duplicating logic by having `show_main_window_handle` call `unminimize()` as well).

- [ ] **Step 4: Run test to verify it passes**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml lifecycle -- --test-threads=1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/lifecycle.rs
git commit -m "feat(lifecycle): add focus_main_window helper"
```

---

### Task 2: Register single-instance plugin in release desktop builds

**Files:**
- Modify: `apps/desktop/src-tauri/Cargo.toml:31-34`
- Modify: `apps/desktop/src-tauri/src/lib.rs:141-148`
- Test: `apps/desktop/src-tauri/src/lib.rs` tests (source-level guard test)

**Interfaces:**
- `tauri_plugin_single_instance::init(|app, _argv, _cwd| lifecycle::focus_main_window(app))` returns `TauriPlugin<R>`.

- [ ] **Step 1: Add dependency**

Under `[target.'cfg(any(target_os = "macos", windows, target_os = "linux"))'.dependencies]` in `apps/desktop/src-tauri/Cargo.toml`:

```toml
tauri-plugin-single-instance = "2"
```

- [ ] **Step 2: Write failing source-level test in `lib.rs` tests**

```rust
    #[test]
    fn single_instance_gated_to_release_desktop_only() {
        let source = include_str!("lib.rs");
        assert!(source.contains("tauri_plugin_single_instance::init"));
        assert!(source.contains("cfg(all(not(debug_assertions), desktop))"));
        assert!(
            source.find("tauri_plugin_single_instance::init")
                < source.find("tauri_plugin_log::Builder"),
            "single-instance must be registered before log plugin"
        );
    }
```

- [ ] **Step 3: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml single_instance_gated_to_release_desktop_only -- --test-threads=1`
Expected: FAIL.

- [ ] **Step 4: Register plugin first in `lib.rs`**

Right before `builder.plugin(tauri_plugin_log::Builder::default()...)`:

```rust
    #[cfg(all(not(debug_assertions), desktop))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        lifecycle::focus_main_window(app);
    }));
    #[cfg(not(all(not(debug_assertions), desktop)))]
    let builder = builder;
```

Note `let builder` is already `#[cfg]`-shadowed above for mobile/desktop, so this mirrors the existing pattern. Ensure the plugin runs before `.setup(...)` and before `tauri_plugin_log`.

- [ ] **Step 5: Run test and compile gate**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS.
Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml --release`
Expected: PASS (release cfg compiles plugin).

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/src/lib.rs Cargo.lock
git commit -m "feat(desktop): enforce single instance in release builds"
```

## Manual Verification (operator)

- Build/install release NSIS; launch app, close window (tray-resident), launch exe again → existing window restores/focuses, no second tray icon, no second process.
- Minimize window, launch exe again → window restores/unminimizes and focuses.
- Launch `pnpm dev:win` while release app runs → dev starts normally (no single-instance block).
