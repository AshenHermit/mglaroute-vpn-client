use crate::probe::service_check::{parse_status_codes, ResolvedServiceUrl};
use crate::storage::models::{ServiceTestUrl, Settings};

const MAX_BODY_BYTES: i64 = 1_048_576;

/// Resolve one service URL's stored overrides against current global settings.
/// Per-URL success codes only apply when their custom flag is on; an empty
/// string means any 2xx. Deep probing is off for a URL when either the global
/// gate or the per-URL `deep_probe` flag is off.
pub fn resolve_service_urls(
    entries: &[ServiceTestUrl],
    settings: &Settings,
) -> Vec<ResolvedServiceUrl> {
    entries
        .iter()
        .map(|entry| {
            let global_deep = settings.service_probe_deep_enabled;
            let body_bytes = if global_deep && entry.custom_bytes {
                entry
                    .body_bytes
                    .unwrap_or(settings.service_probe_body_bytes)
                    .clamp(0, MAX_BODY_BYTES) as usize
            } else if global_deep && entry.deep_probe {
                settings
                    .service_probe_body_bytes
                    .clamp(0, MAX_BODY_BYTES) as usize
            } else {
                0
            };
            let accepted_codes = if entry.custom_success_codes {
                parse_status_codes(entry.success_codes.as_deref().unwrap_or_default())
            } else {
                parse_status_codes(&settings.service_success_status_codes)
            };
            ResolvedServiceUrl {
                url: entry.url.clone(),
                body_bytes,
                accepted_codes,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::storage::models::{ServiceTestUrl, Settings};

    #[test]
    fn global_deep_probe_off_forces_zero_body_bytes() {
        let mut settings = Settings::default();
        settings.service_probe_deep_enabled = false;
        settings.service_probe_body_bytes = 32768;
        let entries = vec![ServiceTestUrl {
            url: "https://a.example".to_string(),
            deep_probe: true,
            custom_bytes: true,
            body_bytes: Some(4096),
            custom_success_codes: false,
            success_codes: None,
        }];
        let resolved = super::resolve_service_urls(&entries, &settings);
        assert_eq!(resolved[0].body_bytes, 0);
    }

    #[test]
    fn custom_empty_success_codes_mean_any_2xx() {
        let mut settings = Settings::default();
        settings.service_success_status_codes = "301,302".to_string();
        let entries = vec![ServiceTestUrl {
            url: "https://a.example".to_string(),
            deep_probe: true,
            custom_bytes: false,
            body_bytes: None,
            custom_success_codes: true,
            success_codes: Some(String::new()),
        }];
        let resolved = super::resolve_service_urls(&entries, &settings);
        assert!(resolved[0].accepted_codes.is_empty());
    }

    #[test]
    fn custom_body_bytes_override_global_and_clamp() {
        let mut settings = Settings::default();
        settings.service_probe_body_bytes = 1000;
        let entries = vec![ServiceTestUrl {
            url: "https://a.example".to_string(),
            deep_probe: true,
            custom_bytes: true,
            body_bytes: Some(2_000_000),
            custom_success_codes: false,
            success_codes: None,
        }];
        let resolved = super::resolve_service_urls(&entries, &settings);
        assert_eq!(resolved[0].body_bytes, 1_048_576);
    }
}
