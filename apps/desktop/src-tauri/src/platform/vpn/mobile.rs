//! Android `VpnService` backend. The concrete plugin lives in Kotlin; this
//! module adapts Tauri's mobile plugin bridge to the [`VpnBackend`] seam.
//! Nothing here touches OS state on desktop.

#[cfg(mobile)]
use serde::{Deserialize, Serialize};
#[cfg(mobile)]
use std::path::PathBuf;
#[cfg(mobile)]
use tauri::plugin::mobile::PluginInvokeError;
#[cfg(mobile)]
use tauri::plugin::PluginHandle;
#[cfg(mobile)]
use tauri::Wry;

#[cfg(mobile)]
use super::{map_vpn_error as map_to_command_error, VpnBackend, VpnError, VpnSession, VpnStartRequest};

/// Tauri plugin identifier registered in `run()`. Kotlin class
/// `MglarouteVpnPlugin` is loaded under this name; its commands are
/// `stage_assets`, `prepare`, `start`, `stop`, `interface_name`, `dns_servers`
/// and `wait_established`.
#[cfg(mobile)]
pub const VPN_PLUGIN_NAME: &str = "mglaroute-vpn";
/// Kotlin package of the generated Android project.
#[cfg(mobile)]
pub const VPN_PLUGIN_CLASS: &str = "MglarouteVpnPlugin";
/// Available on every target so the Android request builder compiles in tests.
pub const VPN_PLUGIN_PACKAGE: &str = "com.mglaroute.client";
/// Event emitted by the Kotlin plugin once the TUN interface is established.
#[cfg(mobile)]
pub const VPN_ESTABLISHED_EVENT: &str = "tun-established";

#[cfg(mobile)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartPayload<'a> {
    address: &'a str,
    dns: &'a str,
    routes: &'a [String],
    disallowed_packages: &'a [String],
}

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct PrepareResponse {
    granted: bool,
}

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct StartResponse {
    fd: i32,
    #[serde(rename = "interfaceName")]
    interface_name: String,
}

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct InterfaceResponse {
    #[serde(rename = "interfaceName")]
    interface_name: String,
}

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct EstablishedResponse {
    established: bool,
}

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct DnsResponse {
    #[serde(rename = "dnsServers")]
    dns_servers: Vec<String>,
}

#[cfg(mobile)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StageAssetsPayload<'a> {
    target_dir: &'a str,
}

/// Returned by the Kotlin `stage_assets` command. `nativeLibDir` is the app's
/// executable native library directory where `libxray.so` was extracted.
#[cfg(mobile)]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StageAssetsResponse {
    #[serde(default)]
    native_lib_dir: Option<String>,
}

/// Adapter from a Tauri mobile plugin handle to the platform VPN contract.
/// The handle is the only state: sessions live in the Kotlin `VpnService`.
#[cfg(mobile)]
#[derive(Clone)]
pub struct MglarouteVpnBackend(PluginHandle<Wry>);

#[cfg(mobile)]
impl MglarouteVpnBackend {
    pub fn new(handle: PluginHandle<Wry>) -> Self {
        Self(handle)
    }
}

#[cfg(mobile)]
fn map_plugin_error(error: PluginInvokeError, fallback: VpnError) -> VpnError {
    if let PluginInvokeError::InvokeRejected(response) = &error {
        match response.code.as_deref() {
            Some("permission_required") => return VpnError::PermissionRequired,
            Some("interface_unavailable") | Some("dns_unavailable") => {
                return VpnError::InterfaceUnavailable
            }
            _ => {}
        }
    }
    let _ = error;
    fallback
}

/// Translate a backend failure for the command layer without exposing raw
/// plugin text. Kept as a thin alias; the shared mapping lives in the parent
/// module so desktop and mobile compile the same connection code.
#[cfg(mobile)]
pub fn map_vpn_error(error: VpnError) -> crate::commands::CommandError {
    map_to_command_error(error)
}

#[cfg(mobile)]
impl VpnBackend for MglarouteVpnBackend {
    fn stage_assets(&self, target_dir: &std::path::Path) -> Result<Option<PathBuf>, VpnError> {
        let target = target_dir.to_string_lossy().into_owned();
        let response: StageAssetsResponse = self
            .0
            .run_mobile_plugin("stage_assets", StageAssetsPayload {
                target_dir: &target,
            })
            .map_err(|error| map_plugin_error(error, VpnError::StartFailed))?;
        Ok(response.native_lib_dir.map(PathBuf::from))
    }

    fn prepare(&self) -> Result<bool, VpnError> {
        let response: PrepareResponse = self
            .0
            .run_mobile_plugin("prepare", ())
            .map_err(|error| map_plugin_error(error, VpnError::PermissionRequired))?;
        Ok(response.granted)
    }

    fn start(&self, req: VpnStartRequest) -> Result<VpnSession, VpnError> {
        let payload = StartPayload {
            address: &req.address,
            dns: &req.dns,
            routes: &req.routes,
            disallowed_packages: &req.disallowed_packages,
        };
        let response: StartResponse = self
            .0
            .run_mobile_plugin("start", payload)
            .map_err(|error| map_plugin_error(error, VpnError::StartFailed))?;
        Ok(VpnSession {
            fd: response.fd,
            interface_name: response.interface_name,
        })
    }

    fn stop(&self) -> Result<(), VpnError> {
        self.0
            .run_mobile_plugin::<()>("stop", ())
            .map_err(|error| map_plugin_error(error, VpnError::StopFailed))
    }

    fn physical_interface(&self) -> Result<String, VpnError> {
        let response: InterfaceResponse = self
            .0
            .run_mobile_plugin("interface_name", ())
            .map_err(|error| map_plugin_error(error, VpnError::InterfaceUnavailable))?;
        Ok(response.interface_name)
    }

    fn dns_upstreams(&self) -> Result<Vec<String>, VpnError> {
        let response: DnsResponse = self
            .0
            .run_mobile_plugin("dns_servers", ())
            .map_err(|error| map_plugin_error(error, VpnError::InterfaceUnavailable))?;
        Ok(response.dns_servers)
    }

    fn wait_established(&self) -> bool {
        self.0
            .run_mobile_plugin::<EstablishedResponse>("wait_established", ())
            .map(|response| response.established)
            .unwrap_or(false)
    }

    fn keep_alive(&self) -> Result<(), VpnError> {
        self.0
            .run_mobile_plugin::<()>("keep_alive", ())
            .map_err(|error| map_plugin_error(error, VpnError::InterfaceUnavailable))
    }

    fn take_notification_action(&self) -> Option<String> {
        self.0
            .run_mobile_plugin::<NotificationActionResponse>(
                "take_notification_action",
                (),
            )
            .ok()
            .and_then(|response| response.action)
    }
}

/// Shade action strings. Must match the Kotlin constants in
/// `MglarouteVpnService` (`ACTION_TOGGLE_VPN` / `ACTION_STOP_PROCESS`);
/// the shade-action tests assert this drift. Available on every target so
/// the string tests compile on desktop.
pub const SHADE_ACTION_TOGGLE: &str = "com.mglaroute.client.action.TOGGLE_VPN";
pub const SHADE_ACTION_STOP: &str = "com.mglaroute.client.action.STOP_PROCESS";

#[cfg(mobile)]
#[derive(Debug, Deserialize)]
struct NotificationActionResponse {
    action: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{SHADE_ACTION_STOP, SHADE_ACTION_TOGGLE};
    fn manifest() -> String {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/gen/android/app/src/main/AndroidManifest.xml"
        );
        std::fs::read_to_string(path).expect("gen/android AndroidManifest.xml must exist")
    }

    fn kotlin(relative: &str) -> String {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/gen/android/app/src/main/java/com/mglaroute/client/");
        std::fs::read_to_string(format!("{root}{relative}"))
            .unwrap_or_else(|error| panic!("{relative} must exist: {error}"))
    }

    #[test]
    fn android_manifest_declares_vpn_service() {
        let text = manifest();
        for required in [
            "android.permission.BIND_VPN_SERVICE",
            "android.permission.FOREGROUND_SERVICE",
            "android.permission.FOREGROUND_SERVICE_SPECIAL_USE",
            "android.permission.POST_NOTIFICATIONS",
            "android.net.VpnService",
            "foregroundServiceType=\"specialUse\"",
            "SUPPORTS_ALWAYS_ON",
        ] {
            assert!(text.contains(required), "manifest missing {required}");
        }
    }

    #[test]
    fn kotlin_service_detaches_fd_and_excludes_self() {
        let service = kotlin("MglarouteVpnService.kt");
        let plugin = kotlin("MglarouteVpnPlugin.kt");
        let main = kotlin("MainActivity.kt");
        let both = format!("{service}\n{plugin}\n{main}");
        for required in [
            "detachFd()",
            "startForeground",
            "establish()",
            "builder.addAddress(addressHost, addressPrefix)",
            "builder.addRoute(routeHost, routePrefix)",
            "\"10.10.0.1/30\"",
            "\"10.10.0.2\"",
            "addDnsServer(",
            "setBlocking(true)",
            "addDisallowedApplication",
            "androidx.activity.result.contract.ActivityResultContracts",
            "ParcelFileDescriptor.adoptFd(fd).close()",
            "R.drawable.ic_stat_vpn",
            "MglarouteVpnConsent.launcher",
            "MglarouteVpnConsent.onResult",
        ] {
            assert!(both.contains(required), "Kotlin sources missing {required}");
        }
        let registered = main
            .find("registerForActivityResult")
            .expect("MainActivity must register the consent launcher");
        let super_created = main
            .find("super.onCreate(savedInstanceState)")
            .expect("MainActivity must call super.onCreate");
        assert!(
            registered < super_created,
            "consent launcher must be registered before activity reaches STARTED"
        );
        plugin
            .find("VpnService.prepare")
            .expect("plugin must call VpnService.prepare");
    }

    /// Final-review Critical 1: APK resources are assets, not filesystem
    /// paths; Kotlin must copy them into the app files dir before launch.
    #[test]
    fn kotlin_plugin_stages_bundled_binaries_into_app_files_dir() {
        let plugin = kotlin("MglarouteVpnPlugin.kt");
        for required in [
            "fun stage_assets",
            "stageAssets(File(activity.filesDir, \"binaries\"))",
            "activity.assets.open(asset)",
            "binaries/geoip.dat",
            "binaries/geosite.dat",
            // xray is a jniLib now: exec from app storage is blocked (W^X), so
            // the plugin returns the executable nativeLibraryDir instead.
            "nativeLibraryDir",
            "response.put(\"nativeLibDir\"",
        ] {
            assert!(
                plugin.contains(required),
                "Kotlin plugin must stage geo assets and return nativeLibDir: missing {required}"
            );
        }
        assert!(
            !plugin.contains("binaries/xray-aarch64-linux-android"),
            "xray must not be staged as an APK asset any more"
        );
        let load = plugin.find("override fun load").expect("plugin load");
        let prepare = plugin.find("fun prepare").expect("plugin prepare");
        let staged = plugin
            .find("stageAssets(File(activity.filesDir")
            .expect("plugin must stage assets at load");
        assert!(
            load < staged && staged < prepare,
            "asset staging must happen at plugin load, before any prepare/start"
        );
    }

    /// Final-review Important 1: every failure after establish (and every
    /// early `start` rejection) must tear down the foreground VPN session.
    #[test]
    fn kotlin_plugin_stops_vpn_session_on_start_failure() {
        let plugin = kotlin("MglarouteVpnPlugin.kt");
        let start = plugin
            .find("fun start(invoke: Invoke)")
            .expect("plugin start command");
        let complete = plugin
            .find("private fun completeStart")
            .expect("plugin completeStart helper");
        let complete_body = &plugin[complete..];

        // Both early rejection paths in start() must call stopSession()
        // defensively before returning.
        let helper = plugin
            .find("private fun stopActiveSessionSafely")
            .expect("plugin must centralise defensive teardown");
        assert!(
            plugin[helper..].contains("stopSession()"),
            "defensive teardown helper must call stopSession()"
        );
        let start_body = &plugin[start..complete];
        assert_eq!(
            start_body.matches("stopActiveSessionSafely()").count(),
            2,
            "both start() rejection paths must stop a possibly-live VPN session"
        );

        // Post-establish failures: fd==null and interface-name failure.
        let fd_null = complete_body
            .find("if (fd == null)")
            .expect("post-establish fd null branch");
        let after_fd = &complete_body[fd_null..];
        let name_null = after_fd
            .find("if (name == null)")
            .expect("post-establish interface-name failure branch");
        let fd_branch = &after_fd[..name_null];
        assert!(
            fd_branch.contains("stopActiveSessionSafely()"),
            "fd==null after establish must stop the VPN session"
        );
        assert!(
            after_fd[name_null..].contains("stopActiveSessionSafely()"),
            "interface-name failure after establish must stop the VPN session"
        );
        assert!(
            plugin[helper..].contains("try"),
            "stopSession() must be guarded so a teardown exception cannot mask the start error"
        );
    }

    /// Final-review Important 2: a process-death restart must not resurrect a
    /// foreground notification with no TUN behind it.
    #[test]
    fn kotlin_service_does_not_stickily_restart_without_a_tun() {
        let service = kotlin("MglarouteVpnService.kt");
        assert!(
            service.contains("return START_NOT_STICKY"),
            "service must not be restarted with no TUN after process death"
        );
        assert!(
            !service.contains("return START_STICKY"),
            "START_STICKY leaves a phantom foreground service after process death"
        );
    }

    /// Shade actions: the notification carries Open/Toggle/Stop, onStartCommand
    /// records them into the pending slot, and the plugin exposes
    /// take_notification_action for the Rust shade_action_loop to execute.
    /// Kotlin must never start/stop a session from the tap itself — the TUN
    /// fd belongs to the Rust/xray side.
    #[test]
    fn kotlin_service_notification_has_shade_actions() {
        let service = kotlin("MglarouteVpnService.kt");
        for required in [
            "ACTION_TOGGLE_VPN",
            "ACTION_STOP_PROCESS",
            "PendingIntent.getService",
            "\"Open app\"",
            "\"Toggle VPN\"",
            "\"Stop\"",
            "takePendingAction",
            "pendingAction = ACTION_TOGGLE_VPN",
            "pendingAction = ACTION_STOP_PROCESS",
        ] {
            assert!(
                service.contains(required),
                "Kotlin service must wire shade actions: missing {required}"
            );
        }
        // The constants must match the Rust-side strings exactly.
        assert!(
            service.contains(SHADE_ACTION_TOGGLE),
            "toggle action string drifted from SHADE_ACTION_TOGGLE"
        );
        assert!(
            service.contains(SHADE_ACTION_STOP),
            "stop action string drifted from SHADE_ACTION_STOP"
        );
        // startSession must not be invoked from onStartCommand handling.
        let start_cmd = service
            .find("override fun onStartCommand")
            .expect("onStartCommand must exist");
        let end = service[start_cmd..]
            .find("override fun onBind")
            .map(|offset| start_cmd + offset)
            .unwrap_or(service.len());
        let body = &service[start_cmd..end];
        assert!(
            !body.contains(".startSession(") && !body.contains("= startSession("),
            "shade taps must not start a VPN session in Kotlin"
        );
    }

    /// Background anchor + shade poll bridge in the Kotlin plugin.
    #[test]
    fn kotlin_plugin_exposes_keep_alive_and_shade_action_poll() {
        let plugin = kotlin("MglarouteVpnPlugin.kt");
        for required in [
            "fun keep_alive",
            "startForegroundService",
            "fun take_notification_action",
            "takePendingAction",
        ] {
            assert!(
                plugin.contains(required),
                "Kotlin plugin must expose keep_alive/take_notification_action: missing {required}"
            );
        }
    }

    #[test]
    fn kotlin_plugin_reads_physical_dns_servers() {
        let plugin = kotlin("MglarouteVpnPlugin.kt");
        for required in [
            "fun dns_servers",
            "dnsServers",
            "getLinkProperties",
            ".dnsServers",
            ".hostAddress",
            "dns_unavailable",
        ] {
            assert!(
                plugin.contains(required),
                "Kotlin plugin must supply physical DNS literals: missing {required}"
            );
        }
        assert!(
            plugin.contains("private fun interfaceName()"),
            "plugin must keep the physical interface helper"
        );
    }

    #[test]
    fn mobile_backend_uses_tauri_plugin_bridge() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/platform/vpn/mobile.rs");
        let text = std::fs::read_to_string(path).expect("mobile.rs must exist");
        // Only check the implementation section; the assertions below would
        // otherwise satisfy their own string checks.
        let implementation = text.split("#[cfg(test)]").next().expect("test module");
        for required in [
            "struct MglarouteVpnBackend",
            "impl VpnBackend for MglarouteVpnBackend",
            "run_mobile_plugin",
            "stage_assets",
            "StageAssetsPayload",
            "mglaroute-vpn",
            "map_to_command_error",
            "tun-established",
            "dns_servers",
            "dns_upstreams",
            "dns_unavailable",
        ] {
            assert!(
                implementation.contains(required),
                "mobile backend missing {required}"
            );
        }
    }

    #[test]
    fn android_build_task_resolves_node_portably() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/gen/android/buildSrc/src/main/java/com/mglaroute/client/kotlin/BuildTask.kt"
        );
        let text = std::fs::read_to_string(path).expect("BuildTask.kt must exist");
        assert!(
            !text.contains(r"C:\Program Files\nodejs"),
            "generated build task must not pin a developer machine Node path"
        );
        for required in [
            "System.getenv(\"NODE\")",
            "node.exe",
            "\"node\"",
            "Os.isFamily(Os.FAMILY_WINDOWS)",
        ] {
            assert!(
                text.contains(required),
                "BuildTask.kt must resolve Node portably: missing {required}"
            );
        }
    }

    #[test]
    fn android_fd_handoff_clears_cloexec_before_exec() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/core/supervisor.rs");
        let text = std::fs::read_to_string(path).expect("core/supervisor.rs must exist");
        for required in ["pre_exec", "F_SETFD", "XRAY_TUN_FD"] {
            assert!(
                text.contains(required),
                "supervisor.rs must keep TUN fd across exec: missing {required}"
            );
        }
    }
}
