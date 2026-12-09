use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Settings defaults embedded from the single authoritative file at compile time.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SettingsDefaults {
    pub auto_refetch_enabled: bool,
    pub refetch_interval_minutes: i64,
    pub auto_test_enabled: bool,
    pub test_interval_minutes: i64,
    pub test_current_server_enabled: bool,
    pub test_current_server_interval_seconds: i64,
    pub test_timeout_ms: i64,
    pub service_probe_body_bytes: i64,
    pub test_concurrency: i64,
    pub auto_reconnect_enabled: bool,
    pub reconnect_cooldown_seconds: i64,
    pub reconnect_instant_on_failed_test: bool,
    pub ping_url: String,
    pub local_proxy_port: i64,
    pub proxy_exclusions: String,
    pub system_proxy_enabled: bool,
}

/// Parse defaults from the embedded file. Operator edits one JSON file to change
/// defaults for both Rust settings and the TS contract.
pub fn settings_defaults() -> SettingsDefaults {
    serde_json::from_str(include_str!("defaults.json")).expect("embedded settings defaults")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub status: String,
    pub auto_refetch_minutes: i64,
    pub last_fetched_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub user_agent: Option<String>,
    pub request_headers: Option<String>,
    pub sort: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for Subscription {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            name: String::new(),
            url: String::new(),
            enabled: true,
            status: "inactive".to_string(),
            auto_refetch_minutes: settings_defaults().refetch_interval_minutes,
            last_fetched_at: None,
            last_error: None,
            user_agent: None,
            request_headers: None,
            sort: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub subscription_id: String,
    pub server_id: String,
    pub link: String,
    pub remarks: Option<String>,
    pub protocol: Option<String>,
    pub address: Option<String>,
    pub port: Option<i64>,
    pub raw_config: String,
    pub present: bool,
    pub latency_ms: Option<i64>,
    pub reachable: bool,
    pub checked_at: Option<DateTime<Utc>>,
    pub sort_index: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for Profile {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            subscription_id: String::new(),
            server_id: String::new(),
            link: String::new(),
            remarks: None,
            protocol: None,
            address: None,
            port: None,
            raw_config: "{}".to_string(),
            present: true,
            latency_ms: None,
            reachable: false,
            checked_at: None,
            sort_index: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceProfile {
    pub id: String,
    pub name: String,
    pub test_urls: String,
    pub is_enabled: bool,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for ServiceProfile {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            name: String::new(),
            test_urls: "[]".to_string(),
            is_enabled: true,
            is_default: false,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileServiceResult {
    pub profile_id: String,
    pub service_profile_id: String,
    pub reachable: bool,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub auto_refetch_enabled: bool,
    pub refetch_interval_minutes: i64,
    pub auto_test_enabled: bool,
    pub test_interval_minutes: i64,
    pub test_current_server_enabled: bool,
    pub test_current_server_interval_seconds: i64,
    pub test_timeout_ms: i64,
    pub service_probe_body_bytes: i64,
    pub test_concurrency: i64,
    pub auto_reconnect_enabled: bool,
    pub reconnect_cooldown_seconds: i64,
    pub reconnect_instant_on_failed_test: bool,
    pub ping_url: String,
    pub local_proxy_port: i64,
    pub proxy_exclusions: String,
    pub system_proxy_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let d = settings_defaults();
        Self {
            auto_refetch_enabled: d.auto_refetch_enabled,
            refetch_interval_minutes: d.refetch_interval_minutes,
            auto_test_enabled: d.auto_test_enabled,
            test_interval_minutes: d.test_interval_minutes,
            test_current_server_enabled: d.test_current_server_enabled,
            test_current_server_interval_seconds: d.test_current_server_interval_seconds,
            test_timeout_ms: d.test_timeout_ms,
            service_probe_body_bytes: d.service_probe_body_bytes,
            test_concurrency: d.test_concurrency,
            auto_reconnect_enabled: d.auto_reconnect_enabled,
            reconnect_cooldown_seconds: d.reconnect_cooldown_seconds,
            reconnect_instant_on_failed_test: d.reconnect_instant_on_failed_test,
            ping_url: d.ping_url,
            local_proxy_port: d.local_proxy_port,
            proxy_exclusions: d.proxy_exclusions,
            system_proxy_enabled: d.system_proxy_enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutingProfile {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub is_active: bool,
    pub sort: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for RoutingProfile {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            is_active: false,
            sort: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutingRule {
    pub id: String,
    pub profile_id: String,
    pub remark: String,
    pub enabled: bool,
    pub outbound: String,
    pub domains: String,
    pub ips: String,
    pub sort: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for RoutingRule {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            profile_id: String::new(),
            remark: String::new(),
            enabled: true,
            outbound: "proxy".to_string(),
            domains: "[]".to_string(),
            ips: "[]".to_string(),
            sort: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_subscription_has_usable_refetch_interval() {
        assert!(
            Subscription::default().auto_refetch_minutes > 0,
            "a fresh subscription must be eligible for periodic refetch"
        );
        assert_eq!(settings_defaults().refetch_interval_minutes, 15);
    }

    #[test]
    fn embedded_defaults_parse() {
        let d = settings_defaults();
        assert_eq!(d.test_concurrency, 10);
        assert_eq!(d.service_probe_body_bytes, 32768);
        assert_eq!(d.test_timeout_ms, 5000);
        assert_eq!(d.ping_url, "https://www.google.com/generate_204");

        let expected = Settings {
            auto_refetch_enabled: false,
            refetch_interval_minutes: 15,
            auto_test_enabled: false,
            test_interval_minutes: 15,
            test_current_server_enabled: false,
            test_current_server_interval_seconds: 30,
            test_timeout_ms: 5000,
            service_probe_body_bytes: 32768,
            test_concurrency: 10,
            auto_reconnect_enabled: false,
            reconnect_cooldown_seconds: 60,
            reconnect_instant_on_failed_test: false,
            ping_url: "https://www.google.com/generate_204".to_string(),
            local_proxy_port: 10808,
            proxy_exclusions: "[]".to_string(),
            system_proxy_enabled: true,
        };
        assert_eq!(Settings::default(), expected);
    }

    /// Extract the `settings` CREATE TABLE block from schema.sql and assert every
    /// column DEFAULT matches the value in defaults.json. Keeps SQL and JSON in sync.
    #[test]
    fn schema_defaults_match_embedded_json() {
        let schema = include_str!("schema.sql");
        let start = schema
            .find("CREATE TABLE IF NOT EXISTS settings (")
            .expect("settings table in schema.sql");
        let rest = &schema[start..];
        let end = rest.find(");").expect("end of settings table");
        let block = &rest[..end];

        let d = settings_defaults();

        // (column name, expected token substring in the DEFAULT clause)
        let checks: &[(&str, String)] = &[
            (
                "auto_refetch_enabled",
                format!("DEFAULT {}", i64::from(d.auto_refetch_enabled)),
            ),
            (
                "refetch_interval_minutes",
                format!("DEFAULT {}", d.refetch_interval_minutes),
            ),
            (
                "auto_test_enabled",
                format!("DEFAULT {}", i64::from(d.auto_test_enabled)),
            ),
            (
                "test_interval_minutes",
                format!("DEFAULT {}", d.test_interval_minutes),
            ),
            (
                "test_current_server_enabled",
                format!("DEFAULT {}", i64::from(d.test_current_server_enabled)),
            ),
            (
                "test_current_server_interval_seconds",
                format!("DEFAULT {}", d.test_current_server_interval_seconds),
            ),
            ("test_timeout_ms", format!("DEFAULT {}", d.test_timeout_ms)),
            (
                "service_probe_body_bytes",
                format!("DEFAULT {}", d.service_probe_body_bytes),
            ),
            (
                "test_concurrency",
                format!("DEFAULT {}", d.test_concurrency),
            ),
            (
                "auto_reconnect_enabled",
                format!("DEFAULT {}", i64::from(d.auto_reconnect_enabled)),
            ),
            (
                "reconnect_cooldown_seconds",
                format!("DEFAULT {}", d.reconnect_cooldown_seconds),
            ),
            (
                "reconnect_instant_on_failed_test",
                format!("DEFAULT {}", i64::from(d.reconnect_instant_on_failed_test)),
            ),
            ("ping_url", format!("DEFAULT '{}'", d.ping_url)),
            (
                "local_proxy_port",
                format!("DEFAULT {}", d.local_proxy_port),
            ),
            (
                "proxy_exclusions",
                format!("DEFAULT '{}'", d.proxy_exclusions),
            ),
            (
                "system_proxy_enabled",
                format!("DEFAULT {}", i64::from(d.system_proxy_enabled)),
            ),
        ];

        for (column, token) in checks {
            let prefix = format!("{} ", column);
            let line = block
                .lines()
                .find(|l| l.trim_start().starts_with(prefix.as_str()))
                .unwrap_or_else(|| panic!("missing settings column {}", column));
            assert!(
                line.contains(token.as_str()),
                "settings.{} DEFAULT drift: expected `{}` in `{}`",
                column,
                token,
                line
            );
        }
    }

    /// Historical migrations introduce columns with defaults; those literals must
    /// stay equal to the authoritative JSON values.
    #[test]
    fn migration_defaults_match_embedded_json() {
        let migrations = include_str!("mod.rs");
        let d = settings_defaults();

        let checks: &[(&str, String)] = &[
            ("test_concurrency", format!("DEFAULT {}", d.test_concurrency)),
            (
                "reconnect_instant_on_failed_test",
                format!("DEFAULT {}", i64::from(d.reconnect_instant_on_failed_test)),
            ),
            (
                "test_current_server_enabled",
                format!("DEFAULT {}", i64::from(d.test_current_server_enabled)),
            ),
            (
                "test_current_server_interval_seconds",
                format!("DEFAULT {}", d.test_current_server_interval_seconds),
            ),
            (
                "service_probe_body_bytes",
                format!("DEFAULT {}", d.service_probe_body_bytes),
            ),
        ];

        for (column, token) in checks {
            let needle = format!("ADD COLUMN {} ", column);
            let line = migrations
                .lines()
                .find(|l| l.contains(needle.as_str()))
                .unwrap_or_else(|| panic!("missing migration for {}", column));
            assert!(
                line.contains(token.as_str()),
                "migration default for {} drifted: expected `{}` in `{}`",
                column,
                token,
                line
            );
        }
    }
}
