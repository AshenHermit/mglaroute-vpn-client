use serde::Serialize;
use tauri::State;

use super::{AppState, CommandError};
use crate::storage::models::Settings;
use crate::storage::repos::settings_repo;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPayload {
    pub auto_refetch_enabled: bool,
    pub refetch_interval_minutes: i64,
    pub auto_test_enabled: bool,
    pub test_interval_minutes: i64,
    pub test_current_server_enabled: bool,
    pub test_current_server_interval_seconds: i64,
    pub test_timeout_ms: i64,
    pub service_probe_body_bytes: i64,
    pub service_success_status_codes: String,
    #[serde(rename = "serviceDeepProbeEnabled")]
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

impl From<Settings> for SettingsPayload {
    fn from(value: Settings) -> Self {
        Self {
            auto_refetch_enabled: value.auto_refetch_enabled,
            refetch_interval_minutes: value.refetch_interval_minutes,
            auto_test_enabled: value.auto_test_enabled,
            test_interval_minutes: value.test_interval_minutes,
            test_current_server_enabled: value.test_current_server_enabled,
            test_current_server_interval_seconds: value.test_current_server_interval_seconds,
            test_timeout_ms: value.test_timeout_ms,
            service_probe_body_bytes: value.service_probe_body_bytes,
            service_success_status_codes: value.service_success_status_codes,
            service_probe_deep_enabled: value.service_probe_deep_enabled,
            test_concurrency: value.test_concurrency,
            auto_reconnect_enabled: value.auto_reconnect_enabled,
            reconnect_cooldown_seconds: value.reconnect_cooldown_seconds,
            reconnect_instant_on_failed_test: value.reconnect_instant_on_failed_test,
            ping_url: value.ping_url,
            local_proxy_port: value.local_proxy_port,
            proxy_exclusions: value.proxy_exclusions,
            system_proxy_enabled: value.system_proxy_enabled,
        }
    }
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<SettingsPayload, CommandError> {
    let conn = state.inner.conn.lock().await;
    Ok(settings_repo::get(&conn)?.into())
}

fn clamp_current_server_interval(input: i64) -> i64 {
    input.clamp(1, 86_400)
}

fn clamp_service_probe_body_bytes(input: i64) -> i64 {
    input.clamp(0, 1_048_576)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn settings_update(
    state: State<'_, AppState>,
    auto_refetch_enabled: Option<bool>,
    refetch_interval_minutes: Option<i64>,
    auto_test_enabled: Option<bool>,
    test_interval_minutes: Option<i64>,
    test_current_server_enabled: Option<bool>,
    test_current_server_interval_seconds: Option<i64>,
    test_timeout_ms: Option<i64>,
    service_probe_body_bytes: Option<i64>,
    service_success_status_codes: Option<String>,
    service_deep_probe_enabled: Option<bool>,
    test_concurrency: Option<i64>,
    auto_reconnect_enabled: Option<bool>,
    reconnect_cooldown_seconds: Option<i64>,
    reconnect_instant_on_failed_test: Option<bool>,
    ping_url: Option<String>,
    local_proxy_port: Option<i64>,
    proxy_exclusions: Option<String>,
    system_proxy_enabled: Option<bool>,
) -> Result<SettingsPayload, CommandError> {
    let _permit = state.permit()?;

    for value in [
        refetch_interval_minutes,
        test_interval_minutes,
        test_timeout_ms,
        reconnect_cooldown_seconds,
    ] {
        if value.is_some_and(|value| value <= 0) {
            return Err(CommandError::InvalidInput);
        }
    }
    if test_concurrency.is_some_and(|value| !(1..=20).contains(&value)) {
        return Err(CommandError::InvalidInput);
    }
    if local_proxy_port.is_some_and(|port| !(1..=65535).contains(&port)) {
        return Err(CommandError::InvalidInput);
    }

    let conn = state.inner.conn.lock().await;
    let mut value = settings_repo::get(&conn)?;
    let was_current_server_testing = value.test_current_server_enabled;
    if let Some(input) = auto_refetch_enabled {
        value.auto_refetch_enabled = input;
    }
    if let Some(input) = refetch_interval_minutes {
        value.refetch_interval_minutes = input;
    }
    if let Some(input) = auto_test_enabled {
        value.auto_test_enabled = input;
    }
    if let Some(input) = test_interval_minutes {
        value.test_interval_minutes = input;
    }
    if let Some(input) = test_current_server_enabled {
        value.test_current_server_enabled = input;
    }
    if let Some(input) = test_current_server_interval_seconds {
        value.test_current_server_interval_seconds = clamp_current_server_interval(input);
    }
    if let Some(input) = test_timeout_ms {
        value.test_timeout_ms = input;
    }
    if let Some(input) = service_probe_body_bytes {
        value.service_probe_body_bytes = clamp_service_probe_body_bytes(input);
    }
    if let Some(input) = service_success_status_codes {
        value.service_success_status_codes = input;
    }
    if let Some(input) = service_deep_probe_enabled {
        value.service_probe_deep_enabled = input;
    }
    if let Some(input) = test_concurrency {
        value.test_concurrency = input;
    }
    if let Some(input) = auto_reconnect_enabled {
        value.auto_reconnect_enabled = input;
    }
    if let Some(input) = reconnect_cooldown_seconds {
        value.reconnect_cooldown_seconds = input;
    }
    if let Some(input) = reconnect_instant_on_failed_test {
        value.reconnect_instant_on_failed_test = input;
    }
    if let Some(input) = ping_url {
        value.ping_url = input;
    }
    if let Some(input) = local_proxy_port {
        value.local_proxy_port = input;
    }
    if let Some(input) = proxy_exclusions {
        value.proxy_exclusions = input;
    }
    if let Some(input) = system_proxy_enabled {
        value.system_proxy_enabled = input;
    }
    settings_repo::update(&conn, &value)?;
    if !was_current_server_testing && value.test_current_server_enabled {
        state.reset_current_server_schedule();
    } else if was_current_server_testing && !value.test_current_server_enabled {
        // Feature turned off: stop any in-flight current-server probe. This is
        // the current domain's own cancel, independent of the mass cycle.
        state.cancel_current_probe();
    }
    Ok(value.into())
}

#[cfg(test)]
mod tests {
    use super::{clamp_current_server_interval, clamp_service_probe_body_bytes, SettingsPayload};
    use crate::storage::models::Settings;

    #[test]
    fn service_probe_body_bytes_patch_is_clamped() {
        assert_eq!(clamp_service_probe_body_bytes(-5), 0);
        assert_eq!(clamp_service_probe_body_bytes(0), 0);
        assert_eq!(clamp_service_probe_body_bytes(32768), 32768);
        assert_eq!(clamp_service_probe_body_bytes(1_048_577), 1_048_576);
    }

    #[test]
    fn current_server_interval_patch_is_clamped() {
        assert_eq!(clamp_current_server_interval(0), 1);
        assert_eq!(clamp_current_server_interval(-5), 1);
        assert_eq!(clamp_current_server_interval(30), 30);
        assert_eq!(clamp_current_server_interval(86_401), 86_400);
    }

    #[test]
    fn settings_payload_uses_contract_field_name_for_deep_probe() {
        let payload = SettingsPayload::from(Settings::default());
        let value = serde_json::to_value(payload).unwrap();

        assert_eq!(value["serviceDeepProbeEnabled"], serde_json::json!(true));
        assert!(value.get("serviceProbeDeepEnabled").is_none());
    }

    #[test]
    fn settings_update_arg_keys_match_contract_schema() {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../packages/contracts/src/schemas.ts"
        ));
        let schema_start = source
            .find("export const SettingsSchema = z.object({")
            .expect("SettingsSchema must exist");
        let schema_end = source[schema_start..]
            .find("});")
            .expect("SettingsSchema must close");
        let schema = &source[schema_start..schema_start + schema_end];
        let expected: std::collections::BTreeSet<String> = schema
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                let key = trimmed.split(':').next()?.trim();
                (!key.is_empty()
                    && !key.starts_with("//")
                    && key
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then(|| key.to_string())
            })
            .collect();

        let command = include_str!("settings.rs");
        let fn_start = command
            .find("pub async fn settings_update(")
            .expect("settings_update must exist");
        let fn_end = command[fn_start..]
            .find(") -> Result<SettingsPayload, CommandError>")
            .expect("settings_update signature must close");
        let signature = &command[fn_start..fn_start + fn_end];
        let mut actual = std::collections::BTreeSet::new();
        for line in signature.lines().skip(1) {
            let trimmed = line.trim();
            let Some(name) = trimmed.split(':').next().map(str::trim) else {
                continue;
            };
            if name == "state" {
                continue;
            }
            let mut camel = String::new();
            let mut upper = false;
            for c in name.chars() {
                if c == '_' {
                    upper = true;
                } else if upper {
                    camel.extend(c.to_uppercase());
                    upper = false;
                } else {
                    camel.push(c);
                }
            }
            if !camel.is_empty() {
                actual.insert(camel);
            }
        }

        assert_eq!(
            actual, expected,
            "settings_update Rust arg keys (camelCase) must match SettingsSchema keys"
        );
        assert!(actual.contains("serviceDeepProbeEnabled"));
    }
}
