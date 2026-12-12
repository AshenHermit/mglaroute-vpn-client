//! Mobile update backend. App stores own updates on Android/iOS, so there is
//! no in-app install: `check()` reads the public updater manifest only to
//! announce a newer release, and `install()` remains a no-op error. Raw errors
//! (which may carry URLs) are mapped to `None` / stage codes, never logged as
//! text.

use tauri::AppHandle;

use super::{is_newer, release_url, valid_version, UpdateInfo, UpdateProgressEvent};
use crate::logging::warn_code;

const LATEST_JSON: &str =
    "https://github.com/AshenHermit/mglaroute-vpn-client/releases/latest/download/latest.json";

#[derive(serde::Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    pub_date: Option<String>,
}

pub(crate) async fn check(app: &AppHandle) -> Option<UpdateInfo> {
    let response = match reqwest::get(LATEST_JSON).await {
        Ok(response) => match response.error_for_status() {
            Ok(response) => response,
            Err(_) => {
                warn_code("update_check", "check_failed");
                return None;
            }
        },
        Err(_) => {
            warn_code("update_check", "check_failed");
            return None;
        }
    };
    let manifest: Manifest = match response.json().await {
        Ok(manifest) => manifest,
        Err(_) => {
            warn_code("update_check", "check_failed");
            return None;
        }
    };

    if !valid_version(&manifest.version) {
        warn_code("update_check", "check_failed");
        return None;
    }
    let current_version = app.package_info().version.to_string();
    if !is_newer(&current_version, &manifest.version) {
        return None;
    }

    Some(UpdateInfo {
        version: manifest.version.clone(),
        current_version,
        notes: manifest.notes,
        pub_date: manifest.pub_date,
        can_install_in_app: false,
        release_url: release_url(&manifest.version),
    })
}

pub(crate) async fn install<F>(_app: &AppHandle, _on_progress: F) -> Result<(), ()>
where
    F: FnMut(UpdateProgressEvent) + Send,
{
    Err(())
}
