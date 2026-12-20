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
    pub service_success_status_codes: String,
    pub service_probe_deep_enabled: bool,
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
    pub blacklisted: bool,
    pub tags: Vec<String>,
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
            blacklisted: false,
            tags: Vec::new(),
            latency_ms: None,
            reachable: false,
            checked_at: None,
            sort_index: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Rich per-URL service probe settings embedded in `ServiceProfile.test_urls`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceTestUrl {
    pub url: String,
    #[serde(default = "default_deep_probe")]
    pub deep_probe: bool,
    #[serde(default)]
    pub custom_bytes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_bytes: Option<i64>,
    #[serde(default)]
    pub custom_success_codes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_codes: Option<String>,
}

fn default_deep_probe() -> bool {
    true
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
    pub latency_ms: Option<i64>,
    pub failure_code: Option<String>,
    pub message: Option<String>,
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
    pub service_success_status_codes: String,
    pub service_probe_deep_enabled: bool,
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
            service_success_status_codes: d.service_success_status_codes,
            service_probe_deep_enabled: d.service_probe_deep_enabled,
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
    pub is_active: bool,
    pub sort: i64,
    pub catch_all_outbound: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for RoutingProfile {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: String::new(),
            name: String::new(),
            is_active: false,
            sort: 0,
            catch_all_outbound: "proxy".to_string(),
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
    }

    #[test]
    fn embedded_defaults_parse() {
        let d = settings_defaults();
        assert!(d.refetch_interval_minutes > 0);
        assert!(d.test_interval_minutes > 0);
        assert!(d.test_current_server_interval_seconds > 0);
        assert!(d.test_timeout_ms > 0);
        assert!(d.test_concurrency > 0);
        assert!(d.local_proxy_port > 0);
        assert!(!d.ping_url.is_empty());
        let settings = Settings::default();
        assert_eq!(settings.refetch_interval_minutes, d.refetch_interval_minutes);
        assert_eq!(settings.test_concurrency, d.test_concurrency);
        assert_eq!(settings.ping_url, d.ping_url);
    }
}
