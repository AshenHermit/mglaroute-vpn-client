//! Desktop updater backend. Native failures collapse to `None` / `Err(())`
//! and are logged only as stable stage codes: updater error text can carry
//! URLs. Traffic keeps the active OS proxy route — no proxy force or bypass
//! is configured here.

use std::sync::{Mutex, MutexGuard};

use tauri::AppHandle;
use tauri_plugin_updater::{Error as UpdaterError, UpdaterExt};

use super::{release_url, UpdateInfo, UpdatePhase, UpdateProgressEvent};
use crate::logging::warn_code;

/// Typed snapshot of an updater check failure. Only fields proven secret-free
/// cross this seam; raw `Display` text is never carried into a log.
pub(crate) struct CheckFailure {
    status: Option<u16>,
    kind: CheckFailureKind,
}

/// Signature-related variants map to the same generic code as any other
/// failure — plugin-internal variant names are deliberately not logged.
pub(crate) enum CheckFailureKind {
    Other,
    Signature,
}

/// Marker for an install failure; carries no error text.
pub(crate) struct InstallFailure;

/// Stable code for a typed HTTP status. Only the two statuses we have chosen
/// to surface get a suffix; every other status stays generic.
pub(crate) fn status_to_check_code(status: Option<u16>) -> &'static str {
    match status {
        Some(403) => "check_failed_status_403",
        Some(429) => "check_failed_status_429",
        _ => "check_failed",
    }
}

/// Stable stage code for a check failure. `None` means updater init failed.
pub(crate) fn classify_check_error(error: Option<&CheckFailure>) -> &'static str {
    match error {
        None => "check_init_failed",
        Some(failure) if matches!(failure.kind, CheckFailureKind::Signature) => "check_failed",
        Some(failure) => status_to_check_code(failure.status),
    }
}

/// Stable stage code for an install failure. Signature/phase details never
/// enter the code: they would be plugin-version-dependent or raw text.
pub(crate) fn classify_install_error(_error: &InstallFailure) -> &'static str {
    "install_failed"
}

fn check_failure(error: &UpdaterError) -> CheckFailure {
    match error {
        UpdaterError::Reqwest(error) => CheckFailure {
            status: error.status().map(|status| status.as_u16()),
            kind: CheckFailureKind::Other,
        },
        UpdaterError::Minisign(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion
        | UpdaterError::Base64(_) => CheckFailure {
            status: None,
            kind: CheckFailureKind::Signature,
        },
        _ => CheckFailure {
            status: None,
            kind: CheckFailureKind::Other,
        },
    }
}

/// Returns the announced update in frontend shape, or `None` for any failure
/// (no update available, bad config, network error).
pub(crate) async fn check(app: &AppHandle) -> Option<UpdateInfo> {
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(_) => {
            warn_code("update_check", classify_check_error(None));
            return None;
        }
    };
    let update = match updater.check().await {
        Ok(update) => update,
        Err(error) => {
            let stage = classify_check_error(Some(&check_failure(&error)));
            warn_code("update_check", stage);
            return None;
        }
    };
    let update = match update {
        Some(update) => update,
        None => {
            log::info!(target: "mglaroute", "op=update_check stage=no_update no update announced");
            return None;
        }
    };
    let current_version = app.package_info().version.to_string();
    let release_url = release_url(&update.version);

    Some(UpdateInfo {
        version: update.version,
        current_version,
        notes: update.body,
        pub_date: update.date.map(|date| date.to_string()),
        can_install_in_app: true,
        release_url,
    })
}

/// Downloads and installs the announced update, reporting every phase through
/// `on_progress`. The shared mutexes let the chunk and finish callbacks both
/// feed the same emit seam without cloning the caller's callback.
pub(crate) async fn install<F>(app: &AppHandle, on_progress: F) -> Result<(), ()>
where
    F: FnMut(UpdateProgressEvent) + Send,
{
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(_) => {
            warn_code("update_install", classify_check_error(None));
            return Err(());
        }
    };
    let announced = match updater.check().await {
        Ok(announced) => announced,
        Err(error) => {
            let stage = classify_check_error(Some(&check_failure(&error)));
            warn_code("update_install", stage);
            return Err(());
        }
    };
    let update = match announced {
        Some(update) => update,
        None => {
            log::info!(target: "mglaroute", "op=update_install stage=no_update no update announced");
            return Err(());
        }
    };

    let counts = Mutex::new((0u64, None::<u64>));
    let emit = Mutex::new(on_progress);

    update
        .download_and_install(
            |received, total| {
                let received = received as u64;
                *lock(&counts) = (received, total);
                (*lock(&emit))(UpdateProgressEvent {
                    phase: UpdatePhase::Downloading,
                    received,
                    total,
                });
            },
            || {
                let (received, total) = *lock(&counts);
                (*lock(&emit))(UpdateProgressEvent {
                    phase: UpdatePhase::Installing,
                    received,
                    total,
                });
            },
        )
        .await
        .map_err(|_| {
            warn_code(
                "update_install",
                classify_install_error(&InstallFailure),
            );
        })?;

    log::info!(target: "mglaroute", "op=update_install stage=done update install finished");
    let (received, total) = *lock(&counts);
    (*lock(&emit))(UpdateProgressEvent {
        phase: UpdatePhase::Done,
        received,
        total,
    });

    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{
        classify_check_error, classify_install_error, status_to_check_code, CheckFailure,
        CheckFailureKind, InstallFailure,
    };

    #[test]
    fn classify_check_error_codes_are_stable_and_secret_free() {
        assert_eq!(classify_check_error(None), "check_init_failed");
        assert_eq!(
            classify_check_error(Some(&CheckFailure {
                status: None,
                kind: CheckFailureKind::Other,
            })),
            "check_failed"
        );
        for (status, expected) in [
            (Some(403), "check_failed_status_403"),
            (Some(429), "check_failed_status_429"),
        ] {
            let code = classify_check_error(Some(&CheckFailure {
                status,
                kind: CheckFailureKind::Other,
            }));
            assert_eq!(code, expected);
            assert!(!code.contains("http://"));
            assert!(!code.contains("https://"));
        }
        let signature_code = classify_check_error(Some(&CheckFailure {
            status: None,
            kind: CheckFailureKind::Signature,
        }));
        assert_eq!(signature_code, "check_failed");
        assert!(!signature_code.contains("signature"));
    }

    #[test]
    fn status_to_check_code_maps_known_statuses_only() {
        assert_eq!(status_to_check_code(None), "check_failed");
        assert_eq!(status_to_check_code(Some(500)), "check_failed");
        assert_eq!(status_to_check_code(Some(403)), "check_failed_status_403");
        assert_eq!(status_to_check_code(Some(429)), "check_failed_status_429");
    }

    #[test]
    fn classify_install_error_codes_are_stable_and_secret_free() {
        let code = classify_install_error(&InstallFailure);
        assert_eq!(code, "install_failed");
        assert!(!code.contains("example.invalid"));
        assert!(!code.contains("https://"));
    }
}
