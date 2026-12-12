//! Update payloads and platform backends. Payloads mirror the shared
//! `UpdateInfoSchema` / `UpdateProgressEventSchema` contracts exactly; raw
//! updater errors are mapped to `None` / `Err(())` and never logged, because
//! their text can embed URLs. Updater traffic keeps the active system route:
//! no proxy is forced or bypassed here.

#[cfg(desktop)]
mod desktop;
#[cfg(not(desktop))]
mod mobile;

use serde::Serialize;

/// Event carrying per-chunk download/install progress to the frontend.
pub const EVENT_UPDATE_PROGRESS: &str = "update-progress";

const RELEASE_TAG_PREFIX: &str =
    "https://github.com/AshenHermit/mglaroute-vpn-client/releases/tag/v";

/// Frontend-facing update metadata. camelCase to match `packages/contracts`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub can_install_in_app: bool,
    pub release_url: String,
}

/// Terminal phases of an in-app install; serialized lowercase for the contract.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdatePhase {
    Downloading,
    Installing,
    Done,
}

/// Progress payload emitted through `state::emit` while installing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub phase: UpdatePhase,
    pub received: u64,
    pub total: Option<u64>,
}

/// Human-facing release page for a version announced by the updater.
pub fn release_url(version: &str) -> String {
    format!("{RELEASE_TAG_PREFIX}{version}")
}

/// Only our own version-tag URLs may be opened by the frontend. Returns false
/// for arbitrary hosts, non-HTTPS schemes and an empty version suffix.
pub fn validate_release_url(url: &str) -> bool {
    url.strip_prefix(RELEASE_TAG_PREFIX)
        .is_some_and(|version| !version.is_empty())
}

/// True when `candidate` is a strict numeric component-wise newer release than
/// `current`. Non-numeric or mismatched versions are never announced.
#[cfg_attr(desktop, allow(dead_code))]
fn is_newer(current: &str, candidate: &str) -> bool {
    let parse = |value: &str| -> Option<Vec<u64>> {
        let parts: Vec<_> = value.split('.').collect();
        if parts.is_empty()
            || parts
                .iter()
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        parts.into_iter().map(|p| p.parse::<u64>().ok()).collect()
    };
    let (Some(current), Some(candidate)) = (parse(current), parse(candidate)) else {
        return false;
    };
    for (c, n) in current.iter().zip(candidate.iter()) {
        if c != n {
            return c < n;
        }
    }
    candidate.len() > current.len()
}

/// Only allow characters that cannot turn a release tag into a different URL.
#[cfg_attr(desktop, allow(dead_code))]
fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::{is_newer, valid_version};

    #[test]
    fn newer_release_is_detected() {
        assert!(is_newer("0.2.7", "0.2.10"));
        assert!(is_newer("0.2.7", "0.3.0"));
        assert!(is_newer("0.2", "0.2.1"));
    }

    #[test]
    fn same_or_older_release_is_not_announced() {
        assert!(!is_newer("0.2.7", "0.2.7"));
        assert!(!is_newer("0.2.10", "0.2.7"));
        assert!(!is_newer("0.3.0", "0.2.10"));
    }

    #[test]
    fn malformed_versions_are_not_announced() {
        assert!(!is_newer("0.2.7", "not-a-version"));
        assert!(!is_newer("0.2.7", "0.2."));
        assert!(!is_newer("0.2.7", ""));
        assert!(!valid_version("https://evil.example/v0.3.0"));
        assert!(valid_version("0.2.10"));
    }
}

#[cfg(desktop)]
pub(crate) use desktop::{check, install};
#[cfg(not(desktop))]
pub(crate) use mobile::{check, install};
