pub mod anti_dpi;
pub mod bypass;
pub mod commands;
pub mod core;
#[cfg(all(desktop, debug_assertions))]
pub mod dev_data;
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

use std::time::Instant;
#[cfg(desktop)]
use std::time::SystemTime;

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
    server_blacklist_set,
    server_tag_add,
    server_tag_remove,
    server_tags_list,
    server_tags_set,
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
    feed_services,
    platform_info,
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

/// Runtime context override for debug desktop builds: isolate DB, proxy
/// previous-state and logs from the installed release app so concurrent dev
/// and release processes cannot clobber each other's data.
#[cfg(all(desktop, debug_assertions))]
fn dev_context() -> tauri::Context<tauri::Wry> {
    use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};
    let mut context = tauri::generate_context!();
    let mut dirs = AppDirectoryOverrides::default();
    let dev_root = std::path::PathBuf::from("$LOCALDATA/com.mglaroute.client.dev");
    dirs.config = Some(dev_root.clone());
    dirs.data = Some(dev_root.clone());
    dirs.local_data = Some(dev_root.clone());
    dirs.cache = Some(dev_root.clone());
    dirs.log = Some(std::path::PathBuf::from(
        "$LOCALDATA/com.mglaroute.client.dev/logs",
    ));
    context.config_mut().app.app_directories_override =
        Some(AppDirectoriesOverride::Directories(dirs));
    context
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let started = Instant::now();
    #[cfg(desktop)]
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

    #[cfg(mobile)]
    let vpn_plugin =
        tauri::plugin::Builder::<tauri::Wry, ()>::new(platform::vpn::mobile::VPN_PLUGIN_NAME)
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                let plugin_handle = api.register_android_plugin(
                    platform::vpn::mobile::VPN_PLUGIN_PACKAGE,
                    platform::vpn::mobile::VPN_PLUGIN_CLASS,
                )?;
                app.manage(platform::vpn::mobile::MglarouteVpnBackend::new(
                    plugin_handle,
                ));
            }
            Ok(())
        })
        .build();

    #[cfg(mobile)]
    let builder = tauri::Builder::default().plugin(vpn_plugin);
    #[cfg(not(mobile))]
    let builder = {
        // Desktop release builds are single-instance: a second launch focuses
        // the tray-resident main window instead of spawning a second process
        // and tray icon. Dev is exempt so it can coexist with the installed
        // release app (dev DB/logs are isolated).
        #[cfg(not(debug_assertions))]
        let builder = tauri::Builder::default().plugin(
            tauri_plugin_single_instance::init(|app, _args, _cwd| {
                crate::lifecycle::focus_main_window(app);
            }),
        );
        #[cfg(debug_assertions)]
        let builder = tauri::Builder::default();
        builder
    };

    builder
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
            // Desktop debug builds run against the isolated dev dir from
            // `dev_context()`, seeded on every launch from a consistent
            // read-only backup of the production `client.db`. Prod is never
            // opened for write. Failure falls back to the existing dev DB
            // (or empty → bootstrap defaults) with a safe-code warning.
            #[cfg(all(desktop, debug_assertions))]
            if dev_data::should_seed_from_prod() {
                if let Some(prod_dir) = dev_data::prod_data_dir() {
                    if let Err(error) = dev_data::seed_dev_db(
                        &prod_dir.join("client.db"),
                        &dir.join("client.db"),
                    ) {
                        logging::warn_code("dev_seed_db", error.safe_code());
                    }
                }
            }
            // Startup restore happens before either scheduler loop is spawned.
            // No auto-connect: proxy state is restored, the operator connects.
            #[cfg(desktop)]
            let asset_dir = app
                .path()
                .resource_dir()
                .ok()
                .map(|path| path.join("binaries"));
            // On mobile Tauri `resources` live in the APK as `asset://...`
            // virtual paths, not a filesystem resource dir. The Kotlin plugin
            // stages them into `filesDir/binaries` in load(); the launcher and
            // XRAY_LOCATION_ASSET must both use that real directory.
            #[cfg(mobile)]
            let asset_dir = Some(dir.join("binaries"));
            // Android probes must write configs/PID sidecars into app-private
            // INTERNAL storage (`app_data_dir()`, i.e. /data/user/0/<pkg>/files).
            // The Tauri `cache_dir()` on Android resolves to external emulated
            // storage (`/storage/emulated/0/Android/data/<pkg>/cache`), where the
            // spawned xray child cannot reliably open the config/stderr, so the
            // core never binds its port. Windows keeps system-temp (None).
            #[cfg(mobile)]
            let temp_dir = Some(dir.clone());
            #[cfg(not(mobile))]
            let temp_dir = None;
            #[cfg(mobile)]
            let vpn: Box<dyn platform::vpn::VpnBackend> = {
                let managed = app
                    .try_state::<platform::vpn::mobile::MglarouteVpnBackend>()
                    .expect("VPN plugin backend must be managed before app setup");
                Box::new(managed.inner().clone())
            };
            #[cfg(not(mobile))]
            let vpn: Box<dyn platform::vpn::VpnBackend> = Box::new(platform::vpn::NoopVpnBackend);
            let state = commands::bootstrap(&dir, asset_dir, temp_dir, vpn)?;
            trace_startup_phase(started, "bootstrap");
            app.manage(state.clone());

            #[cfg(desktop)]
            {
                // Stale sidecars predate this launch; anything written after the
                // cutoff belongs to a probe started by the now-responsive UI.
                let temp_dir = std::env::temp_dir();
                handle.spawn_blocking(move || {
                    if let Err(error) = crate::core::job::reap_orphans(&temp_dir, Some(cutoff)) {
                        // No path or PID: either can identify a user's config.
                        logging::warn_code("reap_orphans", logging::io_code(&error));
                    }
                });
            }

            state::install_tauri_sink(app.handle().clone());
            // Android: start the foreground-service anchor before any
            // session exists, so the scheduler loops below keep running
            // after the window closes. Failure is non-fatal: loops still
            // run while the UI is alive, only background lifetime suffers.
            #[cfg(mobile)]
            if let Err(_error) = state.keep_alive() {
                logging::warn_code("keep_alive", "interface_unavailable");
            }
            handle.spawn(commands::refetch_loop(state.clone()));
            handle.spawn(commands::auto_test_loop(state.clone()));
            handle.spawn(commands::current_server_test_loop(state.clone()));
            handle.spawn(commands::reconnect_loop(state.clone()));
            #[cfg(mobile)]
            handle.spawn(commands::shade_action_loop(
                state.clone(),
                app.handle().clone(),
            ));
            handle.spawn(commands::child_exit_watch(state));
            #[cfg(desktop)]
            {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_shell::init())?;
            }
            trace_startup_phase(started, "plugins");
            #[cfg(desktop)]
            {
                lifecycle::setup_tray(app)?;
            }
            trace_startup_phase(started, "tray");
            trace_startup_phase(started, "setup-done");
            Ok(())
        })
        .invoke_handler(invoke_handler())
        .build({
            #[cfg(all(desktop, debug_assertions))]
            let context = dev_context();
            #[cfg(not(all(desktop, debug_assertions)))]
            let context = tauri::generate_context!();
            context
        })
        .expect("error while building mglaroute client")
        .run({
            #[cfg(mobile)]
            let callback = move |_app: &tauri::AppHandle, event: tauri::RunEvent| {
                if let tauri::RunEvent::ExitRequested { api, .. } = event {
                    if !crate::lifecycle::mobile_exit_allowed() {
                        // Activity destroy (Back / Recents) must not stop the
                        // Rust event loop: probe/reconnect loops and the
                        // foreground VPN service keep running. Only explicit
                        // shade_stop permits exit.
                        api.prevent_exit();
                    }
                }
            };
            #[cfg(not(mobile))]
            let callback = |_: &tauri::AppHandle, _: tauri::RunEvent| {};
            callback
        });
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
    fn android_config_overlay_removes_desktop_only_bundles() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tauri.android.conf.json"
        );
        let text = std::fs::read_to_string(path)
            .expect("src-tauri/tauri.android.conf.json must exist");
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("valid Android overlay JSON");
        // RFC 7396 merge patch: null means "delete this member" once the
        // overlay is applied to tauri.conf.json.
        assert!(
            value
                .get("plugins")
                .and_then(|plugins| plugins.get("updater"))
                .is_none_or(serde_json::Value::is_null),
            "Android overlay must remove plugins.updater"
        );
        assert_eq!(
            value
                .get("bundle")
                .and_then(|bundle| bundle.get("resources"))
                .and_then(|resources| resources.as_array()),
            Some(
                &vec![
                    serde_json::Value::String("binaries/xray-aarch64-linux-android".into()),
                    serde_json::Value::String("binaries/xray-x86_64-linux-android".into()),
                    serde_json::Value::String("binaries/geoip.dat".into()),
                    serde_json::Value::String("binaries/geosite.dat".into()),
                ]
            ),
            "Android bundle resources must contain only the two xray sidecars and geo dat files"
        );
        assert_eq!(
            value
                .get("bundle")
                .and_then(|bundle| bundle.get("createUpdaterArtifacts"))
                .and_then(|flag| flag.as_bool()),
            Some(false),
            "Android must not create updater artifacts"
        );
        assert_eq!(
            value
                .get("bundle")
                .and_then(|bundle| bundle.get("android"))
                .and_then(|android| android.get("minSdkVersion"))
                .and_then(|sdk| sdk.as_u64()),
            Some(26),
            "Android minSdkVersion must be 26"
        );
        assert_eq!(
            value
                .get("bundle")
                .and_then(|bundle| bundle.get("android"))
                .and_then(|android| android.get("versionCode"))
                .and_then(|code| code.as_u64()),
            Some(2003),
            "Android versionCode must be 2003"
        );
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

    #[cfg(mobile)]
    #[test]
    fn mobile_exit_guard_blocks_activity_destroy_exit() {
        let source = include_str!("lib.rs");
        assert!(source.contains("RunEvent::ExitRequested"));
        assert!(source.contains("api.prevent_exit()"));
        assert!(source.contains("mobile_exit_allowed()"));
    }

    #[cfg(all(desktop, debug_assertions))]
    #[test]
    fn dev_context_overrides_all_app_dirs_under_dev_subfolder() {
        let source = include_str!("lib.rs");
        let body = source
            .split("fn dev_context()")
            .nth(1)
            .expect("dev_context must exist")
            .split("#[cfg_attr(mobile")
            .next()
            .expect("dev_context must close");
        assert!(body.contains("com.mglaroute.client.dev"));
        for field in ["config", "data", "local_data", "cache", "log"] {
            assert!(body.contains(&format!("dirs.{field} = Some")), "{field} must be overridden");
        }
        assert!(body.contains("app_directories_override"));
        assert!(source.contains("dev_context()"));
    }

    #[cfg(all(desktop, debug_assertions))]
    #[test]
    fn dev_setup_seeds_dev_db_from_prod_with_safe_code_warning() {
        let source = include_str!("lib.rs");
        let setup = source
            .split(".setup(move |app| {")
            .nth(1)
            .expect("setup must exist")
            .split("commands::bootstrap(&dir")
            .next()
            .expect("setup must call bootstrap");
        assert!(setup.contains("dev_data::should_seed_from_prod()"));
        assert!(setup.contains("dev_data::prod_data_dir()"));
        assert!(setup.contains("dev_data::seed_dev_db("));
        assert!(setup.contains("logging::warn_code(\"dev_seed_db\", error.safe_code())"));
        assert!(setup.find("let dir = app") < setup.find("dev_data::seed_dev_db("));
    }

    #[test]
    fn single_instance_is_release_desktop_only() {
        let source = include_str!("lib.rs");
        assert!(
            source.contains("tauri_plugin_single_instance::init"),
            "desktop release must register the single-instance plugin"
        );
        assert!(
            source.contains("crate::lifecycle::focus_main_window(app)"),
            "second launch must focus the existing main window"
        );
        assert!(
            source.contains("#[cfg(not(debug_assertions))]"),
            "dev builds must stay exempt so they coexist with installed release"
        );
        let cargo = include_str!("../Cargo.toml");
        assert!(
            cargo.contains("tauri-plugin-single-instance"),
            "single-instance dependency must be declared"
        );
    }
}
