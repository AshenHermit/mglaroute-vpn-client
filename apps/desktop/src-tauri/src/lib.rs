pub mod anti_dpi;
pub mod bypass;
pub mod commands;
pub mod core;
pub mod lifecycle;
pub mod logging;
pub mod platform;
pub mod probe;
pub mod reconnect;
pub mod service_profiles;
pub mod state;
pub mod storage;
pub mod subscription;
pub mod update;

use std::time::{Instant, SystemTime};

use tauri::Manager;

use commands::*;

/// Register every command through one list; the same list supplies the names
/// asserted by the command-surface test, so the two cannot drift apart.
macro_rules! command_list {
    ($($cmd:ident),+ $(,)?) => {
        #[allow(dead_code)]
        pub(crate) const COMMAND_NAMES: &[&str] = &[$(stringify!($cmd)),+];

        pub(crate) fn invoke_handler(
        ) -> impl Fn(::tauri::ipc::Invoke<::tauri::Wry>) -> bool + Send + Sync + 'static {
            ::tauri::generate_handler![$($cmd),+]
        }
    };
}

command_list!(
    app_version,
    subscription_add,
    subscription_list,
    subscription_update,
    subscription_remove,
    subscription_refresh,
    service_profile_list,
    service_profile_create,
    service_profile_update,
    service_profile_remove,
    settings_get,
    settings_update,
    probe_run,
    probe_cancel,
    profile_list,
    routing_profile_list,
    routing_profile_create,
    routing_profile_update,
    routing_profile_activate,
    routing_profile_remove,
    routing_rule_list,
    routing_rule_create,
    routing_rule_update,
    routing_rule_remove,
    routing_rule_reorder,
    connection_status,
    connection_connect,
    connection_disconnect,
    anti_dpi_status,
    anti_dpi_start,
    anti_dpi_stop,
    update_check,
    update_install,
    update_open_releases,
);

fn startup_phase_line(started: Instant, phase: &'static str) -> String {
    format!("startup {phase} {}ms", started.elapsed().as_millis())
}

/// Capture the first phase before the plugin logger exists; emit it from setup
/// so the line is not dropped by a logger that has not attached yet.
fn pre_init_startup_trace(started: Instant, enabled: bool) -> Option<String> {
    enabled.then(|| startup_phase_line(started, "runtime-ready"))
}

fn trace_startup_phase(started: Instant, phase: &'static str) {
    if std::env::var_os("MGLAROUTE_STARTUP_TRACE").is_some() {
        log::debug!("{}", startup_phase_line(started, phase));
    }
}

fn log_level() -> log::LevelFilter {
    if std::env::var("MGLAROUTE_LOG").is_ok_and(|value| value == "debug")
        || cfg!(debug_assertions)
    {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    }
}

pub fn run() {
    let started = Instant::now();
    let cutoff = SystemTime::now();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    let handle = runtime.handle().clone();
    let pre_init_trace = pre_init_startup_trace(
        started,
        std::env::var_os("MGLAROUTE_STARTUP_TRACE").is_some(),
    );

    tauri::Builder::default()
        .plugin(tauri_plugin_log::Builder::default().level(log_level()).build())
        .on_window_event(lifecycle::hide_on_close)
        .setup(move |app| {
            if let Some(line) = pre_init_trace {
                log::debug!("{line}");
            }
            let dir = app
                .path()
                .app_data_dir()
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            // Startup restore happens before either scheduler loop is spawned.
            // No auto-connect: proxy state is restored, the operator connects.
            let asset_dir = app
                .path()
                .resource_dir()
                .ok()
                .map(|path| path.join("binaries"));
            let state = commands::bootstrap(&dir, asset_dir)?;
            trace_startup_phase(started, "bootstrap");
            app.manage(state.clone());

            // Stale sidecars predate this launch; anything written after the
            // cutoff belongs to a probe started by the now-responsive UI.
            let temp_dir = std::env::temp_dir();
            handle.spawn_blocking(move || {
                if let Err(error) = crate::core::job::reap_orphans(&temp_dir, Some(cutoff)) {
                    // No path or PID: either can identify a user's config.
                    logging::warn_code("reap_orphans", logging::io_code(&error));
                }
            });

            state::install_tauri_sink(app.handle().clone());
            handle.spawn(commands::refetch_loop(state.clone()));
            handle.spawn(commands::auto_test_loop(state.clone()));
            handle.spawn(commands::child_exit_watch(state));
            #[cfg(desktop)]
            {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_shell::init())?;
            }
            trace_startup_phase(started, "plugins");
            lifecycle::setup_tray(app)?;
            trace_startup_phase(started, "tray");
            trace_startup_phase(started, "setup-done");
            Ok(())
        })
        .invoke_handler(invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running mglaroute client");
}

#[cfg(test)]
mod tests {
    use super::{pre_init_startup_trace, startup_phase_line};

    #[test]
    fn startup_phase_line_contains_only_fixed_label_and_elapsed_ms() {
        let line = startup_phase_line(std::time::Instant::now(), "bootstrap");
        assert!(line.starts_with("startup bootstrap "), "{line}");
        assert!(line.ends_with("ms"), "{line}");
        assert!(!line.contains('/'), "{line}");
    }

    #[test]
    fn pre_init_startup_trace_is_buffered() {
        let started = std::time::Instant::now();
        let buffered = pre_init_startup_trace(started, true)
            .expect("enabled trace must be buffered before the logger attaches");
        assert!(buffered.starts_with("startup runtime-ready "), "{buffered}");
        assert!(buffered.ends_with("ms"), "{buffered}");
        assert!(pre_init_startup_trace(started, false).is_none());
    }

    #[test]
    fn capabilities_allow_frontend_event_listeners() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities/default.json");
        let text = std::fs::read_to_string(path)
            .expect("src-tauri/capabilities/default.json must grant event permissions");
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("valid capability JSON");
        let granted = value
            .get("permissions")
            .and_then(|permissions| permissions.as_array())
            .map(|permissions| {
                permissions.iter().any(|permission| {
                    matches!(
                        permission.as_str(),
                        Some("core:event:default" | "core:event:allow-listen")
                    )
                })
            })
            .unwrap_or(false);
        assert!(
            granted,
            "frontend listen() needs core:event:default or core:event:allow-listen; without it probe events are denied"
        );
    }
}
