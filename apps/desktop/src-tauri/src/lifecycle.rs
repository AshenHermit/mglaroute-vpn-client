use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(desktop)]
use tauri::menu::{Menu, MenuItem};
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
#[cfg(desktop)]
use tauri::Manager;
use tauri::{AppHandle, Runtime, WindowEvent};

use crate::commands::AppState;

/// One-shot latch: a second `Exit` click must not run cleanup twice.
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseAction {
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitAction {
    DisconnectThenExit,
}

// Decision surface: the automated tests pin the chosen behavior, native tray
// handlers below carry it out without a headless runtime of their own.
#[allow(dead_code)]
pub(crate) fn close_action() -> CloseAction {
    CloseAction::Hide
}

#[allow(dead_code)]
pub(crate) fn exit_action() -> ExitAction {
    ExitAction::DisconnectThenExit
}

#[allow(dead_code)]
pub(crate) fn tray_actions() -> &'static [&'static str; 2] {
    &["Open", "Exit"]
}

pub(crate) fn begin_shutdown() -> bool {
    SHUTTING_DOWN
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// Release the gate when a terminal action aborts before exit, so a failed
/// updater install can be retried and tray `Exit` still works afterwards.
pub(crate) fn abort_shutdown() {
    SHUTTING_DOWN.store(false, Ordering::SeqCst);
}

/// One-shot mobile exit permission. On Android, closing/destroying the Activity
/// must not end the Rust event loop (foreground service + probe/reconnect loops
/// keep running); only explicit `shade_stop` / notification `Stop` sets this
/// latch before `app.exit(0)`.
#[allow(dead_code)]
static MOBILE_EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);

#[allow(dead_code)]
pub(crate) fn begin_mobile_exit() -> bool {
    !MOBILE_EXIT_ALLOWED.swap(true, Ordering::SeqCst)
}

#[allow(dead_code)]
pub(crate) fn mobile_exit_allowed() -> bool {
    MOBILE_EXIT_ALLOWED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod mobile_latch_test_support {
    use super::MOBILE_EXIT_ALLOWED;
    use std::sync::atomic::Ordering;

    pub(crate) fn reset_mobile_exit_for_test() {
        MOBILE_EXIT_ALLOWED.store(false, Ordering::SeqCst);
    }
}

#[cfg(desktop)]
pub(crate) fn setup_tray<R: Runtime>(app: &mut tauri::App<R>) -> tauri::Result<()> {
    let app_handle = app.handle().clone();
    let open = MenuItem::with_id(&app_handle, "open", "Open", true, None::<&str>)?;
    let exit = MenuItem::with_id(&app_handle, "exit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(&app_handle, &[&open, &exit])?;

    let click_handle = app_handle.clone();
    let mut builder = TrayIconBuilder::<R>::new()
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(move |_tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Some(window) = click_handle.get_webview_window("main") {
                    show_main_window_handle(window);
                }
            }
        })
        .on_menu_event(move |handle, event| match event.id().as_ref() {
            "open" => {
                if let Some(window) = handle.get_webview_window("main") {
                    show_main_window_handle(window);
                }
            }
            "exit" => {
                if begin_shutdown() {
                    let state = (*handle.state::<AppState>()).clone();
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        shutdown(handle, state).await;
                    });
                }
            }
            _ => {}
        });

    // A Windows tray icon built with no icon gets a null HICON and never shows.
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(&app_handle)?;
    Ok(())
}

pub(crate) fn show_main_window_handle<R: Runtime>(window: tauri::WebviewWindow<R>) {
    let _ = window.show();
    // `unminimize()` lives on `Window`, not `WebviewWindow` (Tauri 2.12),
    // and is desktop-only. Reach the underlying Window via the webview so
    // Android `cargo check` passes while desktop restores minimized windows.
    #[cfg(desktop)]
    {
        let native = window.as_ref().window();
        let _ = native.unminimize();
    }
    let _ = window.set_focus();
}

/// Restore the existing main window when a second launch is detected.
/// Never creates a new window: the tray-resident process owns the only one.
#[cfg(desktop)]
pub(crate) fn focus_main_window<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        show_main_window_handle(window);
    }
}

pub(crate) fn hide_on_close<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let _ = window.hide();
    }
}

/// Shared teardown for terminal actions (tray exit, updater install).
/// Stop the core, restore the captured proxy, drop the temp config.
/// The Job Object and proxy_previous.json cover a crash or a failed restore.
///
/// Terminal cleanup must win-or-skip on the connection slot: it clears
/// desired-on first (so no recovery tick can resurrect the connection), then
/// takes the connection permit non-blockingly. When `held` is `Some` the
/// caller already owns the slot (updater install holds every domain guard);
/// when `None` (tray Exit) the permit is acquired here and a busy slot skips
/// teardown instead of stealing it — the process is exiting via `app.exit`
/// and the Job Object covers the still-owned core. Never blocks, never
/// restarts a recovery attempt.
pub(crate) async fn cleanup(
    state: &AppState,
    held: Option<crate::state::MutationPermit>,
) {
    // Terminal teardown revokes the desired-on intent before disconnecting.
    state.set_desired_connected(false);
    let _permit = match held {
        Some(permit) => permit,
        None => match state.guards().0.try_acquire() {
            Ok(permit) => permit,
            Err(_) => {
                crate::logging::debug_code(
                    "shutdown_cleanup",
                    crate::commands::CommandError::ConnectionBusy.code(),
                );
                return;
            }
        },
    };
    if let Err(error) = crate::commands::connection::disconnect_impl(state).await {
        crate::logging::warn_code("shutdown_cleanup", crate::logging::error_code(&error));
    }
}

pub(crate) async fn shutdown<R: Runtime>(app: AppHandle<R>, state: AppState) {
    cleanup(&state, None).await;
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn close_action_hides_window() {
        assert_eq!(close_action(), CloseAction::Hide);
    }

    #[test]
    fn exit_action_disconnects_then_exits() {
        assert_eq!(exit_action(), ExitAction::DisconnectThenExit);
    }

    #[test]
    fn tray_actions_are_open_and_exit() {
        assert_eq!(tray_actions(), &["Open", "Exit"]);
    }

    #[test]
    fn shutdown_gate_allows_only_one_exit() {
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
        assert!(begin_shutdown());
        assert!(!begin_shutdown());
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
    }

    #[test]
    fn abort_shutdown_restores_gate_after_failed_terminal_action() {
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
        assert!(begin_shutdown(), "first install attempt claims the gate");
        assert!(!begin_shutdown(), "a second attempt is rejected while active");

        abort_shutdown();

        assert!(begin_shutdown(), "failed install must allow a retry");
        assert!(
            !begin_shutdown(),
            "the retried attempt still rejects a third claim"
        );
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
    }

    #[test]
    fn mobile_exit_latch_is_one_shot_and_distinct_from_desktop_gate() {
        mobile_latch_test_support::reset_mobile_exit_for_test();
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
        assert!(!mobile_exit_allowed());
        assert!(begin_mobile_exit());
        assert!(mobile_exit_allowed());
        assert!(!begin_mobile_exit());
        assert!(
            begin_shutdown(),
            "mobile exit latch must not claim the desktop shutdown gate"
        );
        mobile_latch_test_support::reset_mobile_exit_for_test();
        SHUTTING_DOWN.store(false, Ordering::SeqCst);
        assert!(!mobile_exit_allowed());
    }

    // Wiring against native tray APIs has no headless runtime; these read the
    // production half of this file only, so test literals cannot satisfy them.
    fn production_source() -> &'static str {
        include_str!("lifecycle.rs")
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("source must have a test module marker")
    }

    fn after(marker: &str) -> &'static str {
        production_source()
            .split(marker)
            .nth(1)
            .unwrap_or_else(|| panic!("missing {marker} in production source"))
    }

    #[test]
    fn shutdown_source_cleans_up_before_exit() {
        let body = after("async fn shutdown");
        let cleanup = body
            .find("cleanup(&state, None)")
            .expect("shutdown must call shared cleanup before exiting");
        let exit = body.find("app.exit(0)").expect("shutdown must exit");
        assert!(cleanup < exit, "cleanup must finish before process exit");
    }

    #[test]
    fn update_cleanup_helper_disconnects_before_terminal_action() {
        let body = after("pub(crate) async fn cleanup")
            .split("pub(crate) async fn shutdown")
            .next()
            .expect("cleanup body must be delimited");
        assert!(
            body.contains("disconnect_impl"),
            "cleanup must disconnect before a terminal action"
        );
        assert!(
            body.contains("warn_code"),
            "cleanup failure must be warn-logged by code before the terminal action"
        );
        assert!(
            !body.contains("return Err") && !body.contains('?'),
            "cleanup failure must not block the terminal action"
        );
    }

    #[test]
    fn shutdown_cleanup_clears_desired_on_before_terminal_disconnect() {
        let body = after("pub(crate) async fn cleanup");
        let clear = body
            .find("set_desired_connected(false)")
            .expect("cleanup must clear desired-on");
        let disconnect = body
            .find("disconnect_impl")
            .expect("cleanup must disconnect");
        assert!(
            clear < disconnect,
            "desired-on must clear before teardown so a scheduled recovery tick skips"
        );
    }

    #[test]
    fn updater_install_does_not_tear_down_the_vpn() {
        let update_source = include_str!("commands/update.rs");
        let body = update_source
            .split("pub(crate) async fn update_install")
            .nth(1)
            .expect("update_install body")
            .split("#[tauri::command]")
            .next()
            .expect("update_install body end");
        for forbidden in [
            "lifecycle::cleanup(",
            "set_desired_connected(false)",
            "connect_impl(",
        ] {
            assert!(
                !body.contains(forbidden),
                "updater install must keep the live connection: found `{forbidden}`"
            );
        }
    }

    #[test]
    fn hide_on_close_source_prevents_close() {
        let body = after("fn hide_on_close");
        assert!(body.contains("api.prevent_close()"));
        assert!(body.contains("window.hide()"));
    }

    #[test]
    fn left_click_source_shows_main_window() {
        let body = after("fn setup_tray");
        assert!(body.contains("show_menu_on_left_click(false)"));
        assert!(body.contains("TrayIconEvent::Click"));
        assert!(body.contains("show_main_window_handle"));
        assert!(body.contains("get_webview_window(\"main\")"));
    }

    #[test]
    fn focus_main_window_source_reuses_main_without_creating_windows() {
        let body = after("fn focus_main_window");
        assert!(body.contains("get_webview_window(\"main\")"));
        assert!(body.contains("show_main_window_handle"));
        assert!(
            !body.contains("WebviewWindowBuilder"),
            "single-instance callback must not create a new window"
        );
        let helper = after("fn show_main_window_handle");
        assert!(helper.contains("show()"));
        assert!(helper.contains("window.as_ref().window()"));
        assert!(helper.contains("unminimize()"));
        assert!(helper.contains("set_focus()"));
    }

    #[test]
    fn exit_menu_is_wired_to_shutdown() {
        let body = after("fn setup_tray");
        assert!(body.contains("\"exit\""));
        assert!(body.contains("begin_shutdown()"));
        assert!(body.contains("shutdown("));
    }
}
