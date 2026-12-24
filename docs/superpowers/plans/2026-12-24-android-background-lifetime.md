# Android Background Lifetime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Closing the Android app window (Back press, Home, Recents task removal) must not kill the foreground-service VPN/proxy connection. Probing, reconnect timers and notification shade actions continue while the Activity is gone; only notification `Stop` / shade `Stop` (`shade_stop`) exits the process and disconnects.

**Architecture (Option 1 — keep Tauri event loop alive on Activity destroy):**
Tauri v2.12.5 / tao 0.37.3 on Android exits the event loop when the last window is destroyed. In `tauri-runtime-wry` (`handle_user_message`, `TaoWindowEvent::Destroyed`) `RunEvent::ExitRequested { code: None, tx }` is emitted; Tauri's `make_run_event_loop_callback` has a special `#[cfg(target_os = "android")]` branch keyed on `code: Some(code)` (programmatic `app.exit`), plus `finishing_activity` for `code: None` **only after** a programmatic exit requested `finish_activity()`. For an OS-driven Activity destroy (Back/Recents), the `code: None` branch falls into `_` → our `RunEvent::ExitRequested` handler calls `api.prevent_exit()` (or `api.prevent_exit()` equivalent) so `control_flow` is not set to `ExitWithCode`, and the event loop stays blocked on the native `ThreadLooper` (`tao::platform_impl::android::ndk_glue`) with no windows while the Rust tokio loops and foreground service keep running. Reopening the launcher activity (`singleTask`) reuses the same process and creates a new window in the running event loop. Explicit `shade_stop` bypasses the guard by setting a session-only latch (`lifecycle::allow_mobile_exit()`) before `app.exit(0)`, so the process exits normally.

**Tech Stack:** Rust (`tauri::Builder::run_event_handler`, `RunEvent::ExitRequested`, `ExitRequestedEventApi`), Kotlin (`OnBackPressedDispatcher`, `MglarouteVpnService`), Tauri Android `singleTask`.

**Spec:** `docs/backlog/2026-12-24-android-background-desktop-single-instance-settings-dev-isolation-ready-spec.md` → Item 1. Prior spec: `docs/backlog/2026-12-12-android-background-db-persist-ready-spec.md`.

## Global Constraints

- Android only; desktop `CloseRequested → hide` and `Exit → disconnect then exit` unchanged.
- `START_NOT_STICKY` stays; no auto-connect after OS process death or reboot; no new persisted desired-on state.
- Only explicit `shade_stop` / notification `Stop` exits the process. Manual Disconnect tears down the core/proxy but leaves the app/foreground service alive per existing design.
- Notification actions `Toggle VPN`, `Stop` keep working with Activity destroyed; `shade_action_loop` already polls `takePendingAction()`.
- No subscription URLs, credentials or raw config in Kotlin/Rust logs or intents.
- Android pass remains **not accepted** until real-device API 34+ checklist passes (`docs/e2e-checklist.md`).

## File Structure

- Modify: `apps/desktop/src-tauri/src/lib.rs` — add `#[cfg(mobile)]` `run_event_handler` preventing exit unless explicit shutdown latch is set.
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs` — add mobile shutdown latch (`begin_mobile_exit` / `allow_mobile_exit` / `mobile_exit_allowed`) plus source-level tests; keep desktop `SHUTTING_DOWN` gate distinct.
- Modify: `apps/desktop/src-tauri/src/commands/lifecycle.rs` (or wherever `shade_stop` lives — locate during implementation) — set mobile exit latch before `app.exit(0)`.
- Modify: `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MainActivity.kt` — register `OnBackPressedDispatcher` callback that calls `moveTaskToBack(true)` when the foreground service is active (or VPN desired-on); otherwise delegate to super.
- Test: `apps/desktop/src-tauri/src/lifecycle.rs` source-level test; Android `cargo check` (four targets), desktop Rust tests, `pnpm test`.

### Review Focus

- **Critical JNI/plain-Activity check:** `WryActivity.onDestroy()` calls `Rust.onDestroy(activity)` → `tao::ndk_glue::onDestroy` → `WindowEvent::Destroyed` → `RunEvent::ExitRequested { code: None, tx }`. Our `api.prevent_exit()` must prevent `tauri-runtime-wry` from setting `ControlFlow::ExitWithCode`, and `tao::EventLoop::run` must continue waiting on `poll_once_timeout` / looper events. **This must be verified on a real API 34+ device**: if tao still exits the loop or Android kills the process when no Activity exists, fall back to Option 2 (`:vpn` separate process owning xray/TUN; UI process replaceable). Document the fallback decision in AGENTS.md after device verification.
- **`app.exit(0)` on Android:** Tauri's special branch finishes the Activity instead of calling `std::process::exit`; when the Activity is already destroyed (`self.manager.windows().is_empty()`), the `code: Some(0)` branch is skipped and `_` sends `ExitWithCode(0)` → `LoopDestroyed` → `std::process::exit(0)`. The latch must allow that path both when a window is present and when it is not.
- **Reopen from launcher:** `android:launchMode="singleTask"` (already in `AndroidManifest.xml:24`) + `onCreate` → `onFirstActivityCreate` must not re-run `run()` in the same process; tao's `onCreate` calls `onFirstActivityCreate` only once (static `ONCE` guard in ndk-glue). Verify on device that UI reattaches to live state.
- **Back press:** `MainActivity` must use `onBackPressedDispatcher.onBackPressed()` override via `addCallback` with `enabled = true`; check `MglarouteVpnService.active != null` or a Kotlin flag set by Rust `keep_alive` (`MglarouteVpnPlugin.keepAlive`) to know whether to background instead of finishing. If no VPN session/foreground service is active, allow default back behavior (finish Activity) — but the Rust loop guard still prevents process death so `keep_alive` foreground service stays running once started at bootstrap (`lib.rs:212-215`).

---

### Task 1: Add mobile exit latch and wire `shade_stop`

**Files:**
- Modify: `apps/desktop/src-tauri/src/lifecycle.rs`
- Locate & modify: `shade_stop` implementation (grep `shade_stop` in `commands/`)

**Interfaces:**
- `pub(crate) fn begin_mobile_exit() -> bool` — one-shot latch; true only first call.
- `pub(crate) fn mobile_exit_allowed() -> bool`.
- Desktop `begin_shutdown()` / `abort_shutdown()` unchanged.

- [ ] **Step 1: Write failing source-level tests in `lifecycle.rs` tests**

```rust
    #[test]
    fn mobile_exit_latch_is_one_shot_and_distinct_from_desktop_gate() {
        assert!(!mobile_exit_allowed());
        // Test via a private test-only reset helper or fresh static atomic in a
        // subprocess-free way: use a dedicated AtomicBool and test that
        // begin_mobile_exit() flips it once; reset at end of test.
        assert!(begin_mobile_exit());
        assert!(mobile_exit_allowed());
        assert!(!begin_mobile_exit());
        reset_mobile_exit_for_test();
        assert!(!mobile_exit_allowed());
    }
```
Also add a source-level test that `shade_stop` calls `begin_mobile_exit()` before `app.exit(0)`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml mobile_exit -- --test-threads=1`
Expected: FAIL (symbols missing).

- [ ] **Step 3: Implement latch and call it in `shade_stop`**

In `lifecycle.rs`:
```rust
#[cfg(mobile)]
static MOBILE_EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);

#[cfg(mobile)]
pub(crate) fn begin_mobile_exit() -> bool {
    !MOBILE_EXIT_ALLOWED.swap(true, Ordering::SeqCst)
}

#[cfg(mobile)]
pub(crate) fn mobile_exit_allowed() -> bool {
    MOBILE_EXIT_ALLOWED.load(Ordering::SeqCst)
}
```
(For desktop test compilation, keep helpers `#[cfg(any(mobile, test))]` with a test-only `reset_mobile_exit_for_test()` under `#[cfg(test)]`, or compile the static unconditionally with `#[allow(dead_code)]` so the unit test runs on desktop too.)

In `shade_stop` (exact path located via grep), call `crate::lifecycle::begin_mobile_exit();` immediately before `app.exit(0)` (after shared `lifecycle::cleanup` / `vpn.stop()`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/lifecycle.rs apps/desktop/src-tauri/src/commands/
git commit -m "feat(android): add explicit mobile exit latch for shade stop"
```

---

### Task 2: Prevent event-loop exit on Activity destroy (mobile only)

**Files:**
- Modify: `apps/desktop/src-tauri/src/lib.rs` — add `run_event_handler` on `#[cfg(mobile)]` builder before `.setup(...)`.

**Interfaces:**
- `tauri::RunEvent::ExitRequested { api, .. }` → `api.prevent_exit()` unless `lifecycle::mobile_exit_allowed()`.
- `tauri::RunEvent::Exit` → cleanup unchanged (already handled by Tauri `cleanup_before_exit`).

- [ ] **Step 1: Write failing source-level test in `lib.rs` tests**

```rust
    #[test]
    fn mobile_exit_guard_blocks_activity_destroy_exit() {
        let source = include_str!("lib.rs");
        assert!(source.contains("RunEvent::ExitRequested"));
        assert!(source.contains("api.prevent_exit()"));
        assert!(source.contains("mobile_exit_allowed()"));
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml mobile_exit_guard -- --test-threads=1`
Expected: FAIL.

- [ ] **Step 3: Implement `run_event_handler`**

In `lib.rs` on the `#[cfg(mobile)]` builder chain (before `.setup(...)`):

```rust
    #[cfg(mobile)]
    let builder = builder.run_event_handler(|_app, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            if !crate::lifecycle::mobile_exit_allowed() {
                // Activity destroy (Back/Recents) must not end the Rust event
                // loop: the tokio schedulers and foreground VPN service keep
                // running. Only explicit shade_stop / notification Stop exits.
                api.prevent_exit();
            }
        }
    });
```

Check `ExitRequestedEventApi::prevent_exit()` signature in Tauri 2.12.7 (`app.rs:82-94` shows `pub fn prevent(&self)`? Verify exact method name — `api.prevent_exit()` vs `api.prevent()`; use the actual method from `tauri::ExitRequestedEventApi` and update the source-level test accordingly).

- [ ] **Step 4: Run tests and Android compile gates**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Run Android `cargo check` for `aarch64-linux-android`, `x86_64-linux-android`, `armv7-linux-androideabi`, `i686-linux-android` (same four targets as CI `check-android`).
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/lib.rs
git commit -m "feat(android): keep runtime alive when activity is destroyed"
```

---

### Task 3: Handle Back press via `moveTaskToBack` in `MainActivity.kt`

**Files:**
- Modify: `apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MainActivity.kt`

**Interfaces:**
- `OnBackPressedDispatcher.onBackPressed` callback: when `MglarouteVpnService.active != null` (foreground service running) call `moveTaskToBack(true)`; else invoke `onBackPressed()` fallback (`isEnabled = false` temporarily, or `super.onBackPressed()` equivalent via dispatcher).
- Existing `MglarouteVpnService.active` static var holds the live service instance (verify in `MglarouteVpnService.kt`).

- [ ] **Step 1: Implement back-press handler**

```kotlin
package com.mglaroute.client

import android.app.Activity
import android.os.Bundle
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    MglarouteVpnConsent.launcher = registerForActivityResult(
      ActivityResultContracts.StartActivityForResult(),
    ) { result ->
      MglarouteVpnConsent.onResult?.invoke(result.resultCode == Activity.RESULT_OK)
    }
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        if (MglarouteVpnService.active != null) {
          // Background the task; foreground service + Rust loops keep VPN alive.
          moveTaskToBack(true)
        } else {
          isEnabled = false
          onBackPressedDispatcher.onBackPressed()
          isEnabled = true
        }
      }
    })
  }
}
```
Verify `MglarouteVpnService.active` visibility (`internal`/`companion object`) and adapt. If `active` is `private`, expose `companion object { var active: MglarouteVpnService? = null }` in `MglarouteVpnService.kt` (currently `active = this` / `active = null` already exists — check declaration).

- [ ] **Step 2: Update real-device checklist in `docs/e2e-checklist.md`**

Add concrete API 34+ steps for: Back press → task backgrounded + VPN alive; Recents swipe → notification + VPN + probes alive; notification Toggle/Stop with Activity destroyed; reopen launcher → UI reattaches to live state; manual Disconnect from UI. Mark pass/fail status; Android pass stays "not accepted" until operator signs off.

- [ ] **Step 3: Commit**

```bash
git add apps/desktop/src-tauri/gen/android/app/src/main/java/com/mglaroute/client/MainActivity.kt docs/e2e-checklist.md
git commit -m "feat(android): background task on back press and add device checklist"
```

## Fallback (only if Option 1 fails real-device verification)

Move core + TUN + probe loops into dedicated `android:process=":vpn"` foreground service with an AIDL/Messenger bridge; UI process becomes replaceable. Larger refactor, deferred until device evidence shows tao/framework kills the loop despite `api.prevent_exit()`.

## Manual Verification (operator, API 34+ real device)

- Connect VPN, press Back → task backgrounded, notification visible, connection usable.
- Swipe task from Recents → notification stays, TUN/proxy alive, probe results still update (observed on reopen), `Toggle VPN` works from shade.
- `Stop` from shade/notification → shared cleanup runs, process exits, notification gone.
- Reopen app from launcher after Recents swipe → UI shows live connected state, no duplicate foreground service or second core.
- Manual Disconnect from UI → core/proxy torn down immediately.
- Desktop tests and tray behavior unchanged.
