use rusqlite::{Connection, Error, Result};

use crate::storage::models::{ServiceProfile, ServiceTestUrl};
use crate::storage::repos::service_profile_repo;

/// Seed profiles mirror the server's `OnlineServicesService.seedDefaults`.
/// `is_default` only marks a seed; it never enables or protects a profile.
const DEFAULT_PROFILES: [(&str, &str); 3] = [
    ("YouTube", "https://www.youtube.com"),
    ("Discord", "https://discord.com"),
    ("Google", "https://www.google.com"),
];

fn json_error(error: serde_json::Error) -> Error {
    Error::ToSqlConversionFailure(Box::new(error))
}

/// Insert each default profile only when no row with the same name exists.
pub fn seed_defaults(conn: &mut Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (name, url) in DEFAULT_PROFILES {
        if service_profile_repo::exists_by_name(&tx, name)? {
            continue;
        }
        let value = ServiceProfile {
            id: format!("default-{}", name.to_lowercase()),
            name: name.to_string(),
            test_urls: serde_json::to_string(&[url]).map_err(json_error)?,
            is_enabled: true,
            is_default: true,
            ..Default::default()
        };
        service_profile_repo::insert(&tx, &value)?;
    }
    tx.commit()
}

/// Seed only when the user has no service profiles at all (fresh install).
pub fn ensure_defaults_on_empty(conn: &mut Connection) -> Result<()> {
    let is_empty = service_profile_repo::list(conn)?.is_empty();
    if is_empty {
        seed_defaults(conn)?;
    }
    Ok(())
}

/// Decode legacy flat string JSON and canonical rich JSON into rich entries.
pub fn decode_test_urls(raw: &str) -> Vec<ServiceTestUrl> {
    if let Ok(flat) = serde_json::from_str::<Vec<String>>(raw) {
        return flat
            .into_iter()
            .map(|url| ServiceTestUrl {
                url,
                deep_probe: true,
                custom_bytes: false,
                body_bytes: None,
                custom_success_codes: false,
                success_codes: None,
            })
            .collect();
    }
    serde_json::from_str::<Vec<ServiceTestUrl>>(raw).unwrap_or_default()
}

/// Test URLs must be a non-empty list of parseable HTTPS URLs.
pub fn validate_test_urls(urls: &[ServiceTestUrl]) -> bool {
    !urls.is_empty()
        && urls.iter().all(|entry| {
            entry.url.starts_with("https://")
                && reqwest::Url::parse(&entry.url).is_ok()
                && !(entry.custom_bytes && entry.body_bytes.is_none())
        })
}

/// Serialize rich entries with clamped body bytes and optionals dropped when
/// their flags are off.
pub fn canonical_test_urls_json(urls: &[ServiceTestUrl]) -> Result<String, serde_json::Error> {
    let canonical: Vec<ServiceTestUrl> = urls
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.body_bytes = if entry.custom_bytes {
                entry.body_bytes.map(|bytes| bytes.clamp(0, 1_048_576))
            } else {
                None
            };
            if !entry.custom_success_codes {
                entry.success_codes = None;
            }
            entry
        })
        .collect();
    serde_json::to_string(&canonical)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{ensure_defaults_on_empty, seed_defaults, validate_test_urls};
    use crate::storage::migrate;
    use crate::storage::models::ServiceProfile;
    use crate::storage::repos::service_profile_repo;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        conn
    }

    #[test]
    fn seed_defaults_idempotent() {
        let mut conn = test_conn();
        seed_defaults(&mut conn).expect("seed once");
        seed_defaults(&mut conn).expect("seed twice");

        let profiles = service_profile_repo::list(&conn).expect("list profiles");
        assert_eq!(profiles.len(), 3);
        let expected = [
            ("YouTube", "[\"https://www.youtube.com\"]"),
            ("Discord", "[\"https://discord.com\"]"),
            ("Google", "[\"https://www.google.com\"]"),
        ];
        for (name, urls) in expected {
            let profile = profiles
                .iter()
                .find(|profile| profile.name == name)
                .unwrap_or_else(|| panic!("missing default {name}"));
            assert_eq!(profile.test_urls, urls);
            assert!(profile.is_enabled);
            assert!(profile.is_default);
        }

        ensure_defaults_on_empty(&mut conn).expect("ensure on non-empty");
        assert_eq!(
            service_profile_repo::list(&conn)
                .expect("list after non-empty ensure")
                .len(),
            3
        );

        let mut empty_conn = test_conn();
        ensure_defaults_on_empty(&mut empty_conn).expect("ensure on empty");
        assert_eq!(
            service_profile_repo::list(&empty_conn)
                .expect("list after empty ensure")
                .len(),
            3
        );
    }

    #[test]
    fn seed_does_not_overwrite_existing() {
        let mut conn = test_conn();
        let custom_urls = "[\"https://custom.example.com\"]".to_string();
        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "custom-youtube".to_string(),
                name: "YouTube".to_string(),
                test_urls: custom_urls.clone(),
                is_enabled: false,
                is_default: false,
                ..Default::default()
            },
        )
        .expect("pre-insert YouTube");

        seed_defaults(&mut conn).expect("seed");

        let profiles = service_profile_repo::list(&conn).expect("list profiles");
        assert_eq!(profiles.len(), 3);
        let youtube = profiles
            .iter()
            .find(|profile| profile.name == "YouTube")
            .expect("YouTube present");
        assert_eq!(youtube.test_urls, custom_urls);
        assert!(!youtube.is_enabled);
        assert!(!youtube.is_default);
    }

    #[test]
    fn decode_test_urls_accepts_legacy_strings() {
        let urls = super::decode_test_urls(r#"["https://a.example","https://b.example"]"#);
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].url, "https://a.example");
        assert!(urls[0].deep_probe);
        assert!(!urls[0].custom_bytes);
        assert!(!urls[0].custom_success_codes);
    }

    #[test]
    fn decode_test_urls_ignores_unknown_fields_and_rejects_bad_shape() {
        let decoded = super::decode_test_urls(
            r#"[{"url":"https://a.example","deepProbe":false,"customBytes":false,"customSuccessCodes":false,"extra":1}]"#,
        );
        assert_eq!(decoded.len(), 1);
        assert!(!decoded[0].deep_probe);
        assert!(super::decode_test_urls(r#"[{"url":123}]"#).is_empty());
    }

    #[test]
    fn canonical_test_urls_json_clamps_bytes_and_drops_disabled_optionals() {
        let urls = vec![super::ServiceTestUrl {
            url: "https://a.example".to_string(),
            deep_probe: true,
            custom_bytes: false,
            body_bytes: Some(9_999_999),
            custom_success_codes: false,
            success_codes: Some("200".to_string()),
        }];
        let json = super::canonical_test_urls_json(&urls).unwrap();
        assert!(!json.contains("bodyBytes"));
        assert!(!json.contains("successCodes"));
        assert!(json.contains("\"deepProbe\":true"));

        let clamped = vec![super::ServiceTestUrl {
            custom_bytes: true,
            ..urls[0].clone()
        }];
        let json = super::canonical_test_urls_json(&clamped).unwrap();
        assert!(json.contains("\"bodyBytes\":1048576"));
    }

    #[test]
    fn validate_test_urls_accepts_https_and_rejects_bad_entries() {
        let good = super::ServiceTestUrl {
            url: "https://a.example".to_string(),
            deep_probe: true,
            custom_bytes: false,
            body_bytes: None,
            custom_success_codes: false,
            success_codes: None,
        };
        assert!(super::validate_test_urls(&[good.clone()]));
        let bad = super::ServiceTestUrl {
            url: "http://a.example".to_string(),
            ..good.clone()
        };
        assert!(!super::validate_test_urls(&[]));
        assert!(!super::validate_test_urls(&[bad]));
        let missing_bytes = super::ServiceTestUrl {
            custom_bytes: true,
            body_bytes: None,
            ..good
        };
        assert!(!super::validate_test_urls(&[missing_bytes]));
    }
}
