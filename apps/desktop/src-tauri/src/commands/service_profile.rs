use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::State;

use super::{AppState, CommandError};
use crate::service_profiles::{canonical_test_urls_json, decode_test_urls, validate_test_urls};
use crate::storage::models::{ServiceProfile, ServiceTestUrl};
use crate::storage::repos::service_profile_repo;

/// Command payload exposes canonical rich test URLs; the DB still stores JSON
/// text internally.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceProfilePayload {
    pub id: String,
    pub name: String,
    pub test_urls: Vec<ServiceTestUrl>,
    pub is_enabled: bool,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<ServiceProfile> for ServiceProfilePayload {
    fn from(value: ServiceProfile) -> Self {
        Self {
            id: value.id,
            name: value.name,
            test_urls: decode_test_urls(&value.test_urls),
            is_enabled: value.is_enabled,
            is_default: value.is_default,
            created_at: value.created_at,
            updated_at: value.updated_at,
        }
    }
}

/// Reject blank names at the command boundary. Trimming keeps the DB free of
/// whitespace-only names and matches the dialog's own validation.
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
}

fn new_id(name: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update(nanos.to_le_bytes());
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("svc-{digest}")
}

#[tauri::command]
pub async fn service_profile_list(
    state: State<'_, AppState>,
) -> Result<Vec<ServiceProfilePayload>, CommandError> {
    let conn = state.inner.conn.lock().await;
    let rows = service_profile_repo::list(&conn)?;
    Ok(rows.into_iter().map(ServiceProfilePayload::from).collect())
}

#[tauri::command]
pub async fn service_profile_create(
    state: State<'_, AppState>,
    name: String,
    test_urls: Vec<ServiceTestUrl>,
) -> Result<ServiceProfilePayload, CommandError> {
    let _permit = state.permit()?;
    if !valid_name(&name) || !validate_test_urls(&test_urls) {
        return Err(CommandError::InvalidInput);
    }
    let name = name.trim().to_string();

    let conn = state.inner.conn.lock().await;
    if service_profile_repo::exists_by_name(&conn, &name)? {
        return Err(CommandError::InvalidInput);
    }
    let value = ServiceProfile {
        id: new_id(&name),
        name,
        test_urls: canonical_test_urls_json(&test_urls).map_err(|_| CommandError::InvalidInput)?,
        is_enabled: true,
        is_default: false,
        ..Default::default()
    };
    service_profile_repo::insert(&conn, &value)?;
    Ok(value.into())
}

#[tauri::command]
pub async fn service_profile_update(
    state: State<'_, AppState>,
    id: String,
    name: Option<String>,
    test_urls: Option<Vec<ServiceTestUrl>>,
    is_enabled: Option<bool>,
    is_default: Option<bool>,
) -> Result<ServiceProfilePayload, CommandError> {
    let _permit = state.permit()?;
    let name = match name {
        Some(name) if valid_name(&name) => Some(name.trim().to_string()),
        Some(_) => return Err(CommandError::InvalidInput),
        None => None,
    };
    if let Some(urls) = test_urls.as_deref() {
        if !validate_test_urls(urls) {
            return Err(CommandError::InvalidInput);
        }
    }

    let conn = state.inner.conn.lock().await;
    let mut value = service_profile_repo::get(&conn, &id)?.ok_or(CommandError::NotFound)?;
    if let Some(name) = name {
        value.name = name;
    }
    if let Some(urls) = test_urls {
        value.test_urls =
            canonical_test_urls_json(&urls).map_err(|_| CommandError::InvalidInput)?;
    }
    if let Some(enabled) = is_enabled {
        value.is_enabled = enabled;
    }
    if let Some(default) = is_default {
        value.is_default = default;
    }
    let duplicate_name = service_profile_repo::list(&conn)?
        .iter()
        .any(|other| other.id != value.id && other.name == value.name);
    if duplicate_name {
        return Err(CommandError::InvalidInput);
    }
    service_profile_repo::update(&conn, &value)?;
    Ok(value.into())
}

#[tauri::command]
pub async fn service_profile_remove(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    let _permit = state.permit()?;
    let conn = state.inner.conn.lock().await;
    if service_profile_repo::get(&conn, &id)?.is_none() {
        return Err(CommandError::NotFound);
    }
    service_profile_repo::remove(&conn, &id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_name;

    #[test]
    fn command_name_validation_rejects_trimmed_empty() {
        assert!(valid_name("YouTube"));
        assert!(!valid_name(""));
        assert!(!valid_name("   "));
        assert!(!valid_name("\t\n "));
    }
}
