//! Server tag and blacklist commands. Tags are normalized in Rust before they
//! reach SQLite; blacklist changes are hard exclusions for every selection
//! path. No tag text, URL, credential or raw config enters logs or events.

use serde::Deserialize;
use tauri::State;

use super::connection::{connect_impl, disconnect_impl};
use super::probe::{best_eligible_profile, build_profile_payloads_all, ProfilePayload};
use super::{AppState, CommandError};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagMutationPayload {
    pub id: String,
    pub tag: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagsSetPayload {
    pub id: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlacklistPayload {
    pub id: String,
    pub blacklisted: bool,
}

/// Contract accepts at most 64 characters and 20 tags; whitespace is trimmed,
/// blank tags dropped and duplicates removed in first-seen order.
pub(crate) fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_string();
        if tag.is_empty()
            || tag.chars().count() > 64
            || result.len() >= 20
            || result.contains(&tag)
        {
            continue;
        }
        result.push(tag);
    }
    result
}

fn find_payload(conn: &rusqlite::Connection, id: &str) -> Result<ProfilePayload, CommandError> {
    build_profile_payloads_all(conn)?
        .into_iter()
        .find(|payload| payload.id == id)
        .ok_or(CommandError::NotFound)
}

fn ensure_profile_exists(conn: &rusqlite::Connection, id: &str) -> Result<(), CommandError> {
    let exists = crate::storage::repos::profile_repo::list_present_all(conn)?
        .iter()
        .any(|profile| profile.id == id);
    if exists {
        Ok(())
    } else {
        Err(CommandError::NotFound)
    }
}

pub(crate) async fn server_tag_add_impl(
    state: &AppState,
    payload: TagMutationPayload,
) -> Result<ProfilePayload, CommandError> {
    let _permit = state.permit()?;
    let tags = normalize_tags(vec![payload.tag]);
    let tag = tags.into_iter().next().ok_or(CommandError::InvalidInput)?;
    let conn = state.inner.conn.lock().await;
    ensure_profile_exists(&conn, &payload.id)?;
    crate::storage::repos::profile_repo::add_tag(&conn, &payload.id, &tag)?;
    find_payload(&conn, &payload.id)
}

pub(crate) async fn server_tag_remove_impl(
    state: &AppState,
    payload: TagMutationPayload,
) -> Result<ProfilePayload, CommandError> {
    let _permit = state.permit()?;
    let tag = payload.tag.trim();
    if tag.is_empty() || tag.chars().count() > 64 {
        return Err(CommandError::InvalidInput);
    }
    let conn = state.inner.conn.lock().await;
    ensure_profile_exists(&conn, &payload.id)?;
    crate::storage::repos::profile_repo::remove_tag(&conn, &payload.id, tag)?;
    find_payload(&conn, &payload.id)
}

pub(crate) async fn server_tags_set_impl(
    state: &AppState,
    payload: TagsSetPayload,
) -> Result<ProfilePayload, CommandError> {
    let _permit = state.permit()?;
    let tags = normalize_tags(payload.tags);
    let conn = state.inner.conn.lock().await;
    ensure_profile_exists(&conn, &payload.id)?;
    crate::storage::repos::profile_repo::set_tags(&conn, &payload.id, &tags)?;
    find_payload(&conn, &payload.id)
}

pub(crate) async fn server_tags_list_impl(state: &AppState) -> Result<Vec<String>, CommandError> {
    let conn = state.inner.conn.lock().await;
    Ok(crate::storage::repos::profile_repo::all_tags(&conn)?)
}

pub(crate) async fn server_blacklist_set_impl(
    state: &AppState,
    payload: BlacklistPayload,
) -> Result<ProfilePayload, CommandError> {
    let _permit = state.permit()?;
    let conn = state.inner.conn.lock().await;
    ensure_profile_exists(&conn, &payload.id)?;
    crate::storage::repos::profile_repo::set_blacklisted(&conn, &payload.id, payload.blacklisted)?;
    drop(conn);

    if payload.blacklisted {
        let current = state.inner.runtime.lock().await.connection.profile_id.clone();
        if current.as_deref() == Some(payload.id.as_str()) {
            let Some(_connection_permit) = state.try_connection_permit() else {
                return Err(CommandError::ConnectionBusy);
            };
            state.clear_manual_profile();
            let target = {
                let conn = state.inner.conn.lock().await;
                best_eligible_profile(&conn)?
            };
            let result: Result<(), CommandError> = match target {
                Some(profile) => {
                    let target_id = profile.id;
                    connect_impl(state, Some(target_id.clone())).await?;
                    state.pin_manual_profile(Some(target_id));
                    state.set_desired_connected(true);
                    Ok(())
                }
                None => {
                    disconnect_impl(state).await?;
                    state.set_desired_connected(false);
                    Ok(())
                }
            };
            result?;
        }
    }

    let conn = state.inner.conn.lock().await;
    find_payload(&conn, &payload.id)
}

#[tauri::command]
pub async fn server_tag_add(
    state: State<'_, AppState>,
    id: String,
    tag: String,
) -> Result<ProfilePayload, CommandError> {
    server_tag_add_impl(&state, TagMutationPayload { id, tag }).await
}

#[tauri::command]
pub async fn server_tag_remove(
    state: State<'_, AppState>,
    id: String,
    tag: String,
) -> Result<ProfilePayload, CommandError> {
    server_tag_remove_impl(&state, TagMutationPayload { id, tag }).await
}

#[tauri::command]
pub async fn server_tags_set(
    state: State<'_, AppState>,
    id: String,
    tags: Vec<String>,
) -> Result<ProfilePayload, CommandError> {
    server_tags_set_impl(&state, TagsSetPayload { id, tags }).await
}

#[tauri::command]
pub async fn server_tags_list(
    state: State<'_, AppState>,
) -> Result<Vec<String>, CommandError> {
    server_tags_list_impl(&state).await
}

#[tauri::command]
pub async fn server_blacklist_set(
    state: State<'_, AppState>,
    id: String,
    blacklisted: bool,
) -> Result<ProfilePayload, CommandError> {
    server_blacklist_set_impl(&state, BlacklistPayload { id, blacklisted }).await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{DateTime, Utc};
    use rusqlite::Connection;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::connection::select_connect_profile;
    use crate::commands::probe::{
        best_persisted_missing_target, build_profile_payloads, candidates,
    };
    use crate::commands::{ConnectionStatus, CoreHandle, CoreLauncher};
    use crate::core::snapshot::ConfigSnapshot;
    use crate::platform::proxy::{InMemoryProxy, PreviousProxy};
    use crate::storage::migrate;
    use crate::storage::models::{Profile, ServiceProfile, Subscription};
    use crate::storage::repos::{
        profile_repo, service_profile_repo, settings_repo, subscription_repo,
    };

    struct FakeLauncher;

    impl CoreLauncher for FakeLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            Ok(Box::new(FakeHandle))
        }
    }

    struct FakeHandle;

    impl CoreHandle for FakeHandle {
        fn stop(&mut self) -> std::result::Result<(), String> {
            Ok(())
        }

        fn try_wait(&mut self) -> std::result::Result<bool, String> {
            Ok(false)
        }
    }

    fn conn_with_profiles() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        subscription_repo::insert(
            &conn,
            &Subscription {
                id: "sub-1".to_string(),
                name: "test".to_string(),
                url: "https://example.test/sub".to_string(),
                enabled: true,
                ..Default::default()
            },
        )
        .expect("insert subscription");
        for id in ["p-fast", "p-slow"] {
            profile_repo::upsert_many(
                &conn,
                &[Profile {
                    id: id.to_string(),
                    subscription_id: "sub-1".to_string(),
                    server_id: id.to_string(),
                    link: format!("vless://uuid@node.example.com:443#{id}"),
                    latency_ms: Some(if id == "p-fast" { 10 } else { 40 }),
                    ..Default::default()
                }],
            )
            .expect("insert profile");
        }
        service_profile_repo::insert(
            &conn,
            &ServiceProfile {
                id: "svc-1".to_string(),
                name: "active".to_string(),
                test_urls: r#"["https://service.test"]"#.to_string(),
                is_enabled: true,
                ..Default::default()
            },
        )
        .expect("insert service profile");
        profile_repo::set_result(
            &conn,
            "p-fast",
            Some(10u64),
            true,
            DateTime::<Utc>::from_timestamp(0, 0).expect("timestamp"),
        )
        .expect("seed passing result");
        profile_repo::upsert_service_result(
            &conn,
            "p-fast",
            "svc-1",
            true,
            Some(5),
            None,
            None,
            DateTime::<Utc>::from_timestamp(0, 0).expect("timestamp"),
        )
        .expect("seed passing service result");
        profile_repo::upsert_service_result(
            &conn,
            "p-slow",
            "svc-1",
            true,
            Some(5),
            None,
            None,
            DateTime::<Utc>::from_timestamp(0, 0).expect("timestamp"),
        )
        .expect("seed slow passing service result");
        conn
    }

    fn state_with(conn: Connection) -> (AppState, TempDir) {
        let dir = TempDir::new().expect("temp dir");
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher),
        );
        (state, dir)
    }

    #[test]
    fn normalize_tags_trims_drops_blanks_and_deduplicates() {
        let tags = normalize_tags(vec![
            " a ".to_string(),
            "a".to_string(),
            "".to_string(),
            "b".to_string(),
        ]);
        assert_eq!(tags, vec!["a".to_string(), "b".to_string()]);

        let multibyte = "я".repeat(64);
        assert_eq!(normalize_tags(vec![multibyte.clone()]), vec![multibyte]);
        assert!(normalize_tags(vec!["я".repeat(65)]).is_empty());
    }

    #[test]
    fn normalize_tags_dedups_case_sensitively_caps_at_twenty() {
        let mut input = vec!["a".to_string(), "A".to_string(), " a ".to_string()];
        input.extend((0..25).map(|index| format!("tag-{index}")));
        let tags = normalize_tags(input);
        assert_eq!(tags.len(), 20);
        assert_eq!(&tags[..3], &["a".to_string(), "A".to_string(), "tag-0".to_string()]);
        assert!(!tags.contains(&"tag-20".to_string()));
    }

    #[tokio::test]
    async fn tag_commands_persist_and_return_updated_payload() {
        let conn = conn_with_profiles();
        let (state, _dir) = state_with(conn);
        let added = server_tag_add_impl(
            &state,
            TagMutationPayload {
                id: "p-fast".to_string(),
                tag: " work ".to_string(),
            },
        )
        .await
        .expect("add tag");
        assert_eq!(added.tags, vec!["work".to_string()]);
        let set = server_tags_set_impl(
            &state,
            TagsSetPayload {
                id: "p-fast".to_string(),
                tags: vec!["home".to_string(), " work ".to_string()],
            },
        )
        .await
        .expect("set tags");
        assert_eq!(set.tags, vec!["home".to_string(), "work".to_string()]);
        let removed = server_tag_remove_impl(
            &state,
            TagMutationPayload {
                id: "p-fast".to_string(),
                tag: "home".to_string(),
            },
        )
        .await
        .expect("remove tag");
        assert_eq!(removed.tags, vec!["work".to_string()]);
        let all = server_tags_list_impl(&state).await.expect("list tags");
        assert_eq!(all, vec!["work".to_string()]);
    }

    #[tokio::test]
    async fn tag_write_reports_storage_error() {
        let conn = conn_with_profiles();
        conn.execute_batch("DROP TABLE profile_tags;")
            .expect("drop tag table");
        let (state, _dir) = state_with(conn);
        let result = server_tag_add_impl(
            &state,
            TagMutationPayload {
                id: "p-fast".to_string(),
                tag: "work".to_string(),
            },
        )
        .await;
        assert_eq!(result.err(), Some(CommandError::Storage));
    }

    #[tokio::test]
    async fn blacklist_set_preserves_tags_and_results_and_excludes_selection() {
        let conn = conn_with_profiles();
        profile_repo::set_tags(&conn, "p-fast", &["work".to_string()]).expect("seed tag");
        let (state, _dir) = state_with(conn);
        let payload = server_blacklist_set_impl(
            &state,
            BlacklistPayload {
                id: "p-fast".to_string(),
                blacklisted: true,
            },
        )
        .await
        .expect("blacklist");
        assert!(payload.blacklisted);
        assert_eq!(payload.tags, vec!["work".to_string()]);
        assert_eq!(payload.latency_ms, Some(10));
        let conn = state.inner.conn.lock().await;
        let list = build_profile_payloads(&conn).expect("payloads");
        assert!(list.iter().any(|profile| profile.id == "p-fast" && profile.blacklisted));
        assert!(!candidates(&conn)
            .expect("candidates")
            .iter()
            .any(|(id, _, _)| id == "p-fast"));
        assert_eq!(
            best_eligible_profile(&conn).expect("best").map(|p| p.id),
            Some("p-slow".to_string())
        );
        assert_eq!(
            best_persisted_missing_target(&conn, Some("p-fast")).expect("missing target"),
            Some("p-slow".to_string())
        );
        assert_eq!(
            select_connect_profile(&conn, Some("p-fast".to_string())).expect("select"),
            None
        );
    }

    #[tokio::test]
    async fn blacklisting_connected_server_switches_to_best_eligible() {
        let conn = conn_with_profiles();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        {
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.local_proxy_port = i64::from(port);
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let (state, _dir) = state_with(conn);
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.connection.profile_id = Some("p-fast".to_string());
            runtime.connection.status = ConnectionStatus::Connected;
        }
        state.pin_manual_profile(Some("p-fast".to_string()));
        let _ = server_blacklist_set_impl(
            &state,
            BlacklistPayload {
                id: "p-fast".to_string(),
                blacklisted: true,
            },
        )
        .await
        .expect("blacklist connected");
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-slow"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        drop(runtime);
        assert_eq!(state.manual_profile_id().as_deref(), Some("p-slow"));
        assert!(state.desired_connected());
    }

    #[test]
    fn profile_list_payloads_include_blacklisted_rows_for_dedicated_view() {
        let conn = conn_with_profiles();
        profile_repo::set_blacklisted(&conn, "p-slow", true).expect("set blacklisted");
        let payloads = build_profile_payloads(&conn).expect("payloads");
        let ids: Vec<&str> = payloads.iter().map(|payload| payload.id.as_str()).collect();
        assert_eq!(ids, vec!["p-fast", "p-slow"]);
    }

    #[tokio::test]
    async fn busy_connection_permit_commits_blacklist_but_leaves_session() {
        let conn = conn_with_profiles();
        let (state, _dir) = state_with(conn);
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.connection.profile_id = Some("p-fast".to_string());
            runtime.connection.status = ConnectionStatus::Connected;
        }
        let permit = state.connection_permit().expect("hold connection permit");
        let result: Result<ProfilePayload, CommandError> = server_blacklist_set_impl(
            &state,
            BlacklistPayload {
                id: "p-fast".to_string(),
                blacklisted: true,
            },
        )
        .await;
        assert_eq!(result.err(), Some(CommandError::ConnectionBusy));
        drop(permit);
        let conn = state.inner.conn.lock().await;
        assert!(profile_repo::blacklisted(&conn, "p-fast").expect("blacklisted"));
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("p-fast"));
    }
}
