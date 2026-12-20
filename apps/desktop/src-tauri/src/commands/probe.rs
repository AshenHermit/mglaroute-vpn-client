use std::collections::HashSet;

use chrono::{DateTime, Utc};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use tauri::State;
use tokio::sync::watch;

use super::connection::connect_impl;
use super::{AppState, CommandError, ConnectionStatus};
use crate::probe::cycle::{
    persist_probe_samples, probe_cycle_detached, PersistOptions, ProbeOutcome, ProbeProgress,
    ProbeScope, ProbeServerEvent, ProbeServerStatus, ProbeServiceResult, TauriProgress,
    XrayProbeTransport,
};
use crate::reconnect::{
    best_excluding_current, decide_reconnect, is_failed_sample, manual_pin_blocks_switch,
    ReconnectDecision,
};
use crate::storage::models::{Profile, Settings};
use crate::storage::repos::{profile_repo, service_profile_repo, settings_repo};

/// Last saved check of one enabled service for a server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileServiceResultPayload {
    pub service_profile_id: String,
    pub name: String,
    pub reachable: bool,
    pub latency_ms: Option<i64>,
    pub failure_code: Option<String>,
    pub message: Option<String>,
    pub checked_at: Option<DateTime<Utc>>,
}

/// CamelCase mirror of the TS `Profile` contract.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePayload {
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
    pub service_results: Vec<ProfileServiceResultPayload>,
    pub tags: Vec<String>,
    pub blacklisted: bool,
    pub sort_index: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Profile> for ProfilePayload {
    fn from(value: Profile) -> Self {
        Self {
            id: value.id,
            subscription_id: value.subscription_id,
            server_id: value.server_id,
            link: value.link,
            remarks: value.remarks,
            protocol: value.protocol,
            address: value.address,
            port: value.port,
            raw_config: value.raw_config,
            present: value.present,
            latency_ms: value.latency_ms,
            reachable: value.reachable,
            checked_at: value.checked_at,
            service_results: Vec::new(),
            tags: value.tags,
            blacklisted: value.blacklisted,
            sort_index: value.sort_index,
            created_at: value.created_at,
            updated_at: value.updated_at,
        }
    }
}

/// Profile payloads enriched with last saved results for enabled services.
/// Blacklisted rows stay in the list so the dedicated Blacklisted view can
/// render them; every selection path excludes them separately.
pub(crate) fn build_profile_payloads(conn: &Connection) -> rusqlite::Result<Vec<ProfilePayload>> {
    build_profile_payloads_from(conn, true)
}

/// Payload builder for mutation commands, which must return the updated row
/// even after it becomes blacklisted.
pub(crate) fn build_profile_payloads_all(
    conn: &Connection,
) -> rusqlite::Result<Vec<ProfilePayload>> {
    build_profile_payloads(conn)
}

fn build_profile_payloads_from(
    conn: &Connection,
    include_blacklisted: bool,
) -> rusqlite::Result<Vec<ProfilePayload>> {
    let services = service_profile_repo::list_enabled(conn)?;
    let results = profile_repo::list_service_results(conn)?;
    let profiles = if include_blacklisted {
        profile_repo::list_present_all(conn)?
    } else {
        profile_repo::list_present(conn)?
    };
    Ok(profiles
        .into_iter()
        .map(|profile| {
            let mut payload = ProfilePayload::from(profile.clone());
            payload.service_results = services
                .iter()
                .map(|service| {
                    let saved = results.iter().find(|result| {
                        result.profile_id == profile.id && result.service_profile_id == service.id
                    });
                    let (failure_code, message) = match saved {
                        None => (
                            Some("not_tested".to_string()),
                            Some("No saved result for this service".to_string()),
                        ),
                        Some(result) if result.reachable => (None, None),
                        Some(result) => (
                            Some(
                                result
                                    .failure_code
                                    .as_deref()
                                    .unwrap_or("request_failed")
                                    .to_string(),
                            ),
                            Some(
                                result
                                    .message
                                    .as_deref()
                                    .unwrap_or("Service request failed")
                                    .to_string(),
                            ),
                        ),
                    };
                    ProfileServiceResultPayload {
                        service_profile_id: service.id.clone(),
                        name: service.name.clone(),
                        reachable: saved.map(|result| result.reachable).unwrap_or(false),
                        latency_ms: saved.and_then(|result| result.latency_ms),
                        failure_code,
                        message,
                        checked_at: saved.map(|result| result.checked_at),
                    }
                })
                .collect();
            payload
        })
        .collect())
}

/// Reconnect candidates from persisted probe results: `(id, delay, passes_all)`.
/// A candidate needs a positive delay and a reachable result for every active
/// service profile. An empty active set means delay alone decides.
pub fn candidates(conn: &Connection) -> rusqlite::Result<Vec<(String, u64, bool)>> {
    let profiles = profile_repo::list_present_enabled(conn)?;
    let services = service_profile_repo::list_enabled(conn)?;
    let results = profile_repo::list_service_results(conn)?;
    let active: HashSet<&str> = services.iter().map(|service| service.id.as_str()).collect();

    Ok(profiles
        .into_iter()
        .map(|profile| {
            let latency = profile
                .latency_ms
                .filter(|value| *value > 0)
                .map(|value| value as u64);
            let passes = latency.is_some()
                && active.iter().all(|service_id| {
                    results.iter().any(|result| {
                        result.profile_id == profile.id
                            && result.service_profile_id == *service_id
                            && result.reachable
                    })
                });
            (
                profile.id,
                latency.unwrap_or(u64::MAX),
                passes,
            )
        })
        .collect())
}

/// Best persisted replacement when the connected server is no longer present
/// and enabled. Passing candidates (positive delay plus every enabled service
/// profile) win first; with none, any present+enabled profile with a positive
/// delay is used. The current id is never a target and `u64::MAX` sentinels are
/// excluded. Lowest delay wins, id breaks ties. `None` keeps the live
/// connection up.
pub(crate) fn best_persisted_missing_target(
    conn: &Connection,
    current_id: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let Some(current_id) = current_id else {
        return Ok(None);
    };
    let pool = candidates(conn)?;
    // `candidates()` is built from `list_present_enabled`, so membership means
    // the connected profile is still present+enabled. Its stored latency may be
    // a `u64::MAX` failed sentinel — that must not count as "vanished".
    let still_present = pool.iter().any(|(id, _, _)| id == current_id);
    if still_present {
        return Ok(None);
    }
    let best = best_excluding_current(&pool, Some(current_id));
    if best.is_some() {
        return Ok(best);
    }
    // Fallback: any present+enabled profile with a positive delay, even when it
    // fails an enabled service profile. Stale results are acceptable here; the
    // next probe cycle re-sorts.
    Ok(pool
        .into_iter()
        .filter(|(id, latency, _)| id.as_str() != current_id && *latency < u64::MAX)
        .min_by(|left, right| (left.1, left.0.as_str()).cmp(&(right.1, right.0.as_str())))
        .map(|(id, _, _)| id))
}

/// Emergency target when the connected server vanished from the active feed
/// and a fresh probe result is usable. Uses the current sample for the probed
/// server and persisted samples for everyone else; no cooldown and no
/// disconnect — that belongs to the caller.
pub(crate) fn missing_server_target(
    conn: &Connection,
    current_id: Option<&str>,
    event: &ProbeServerEvent,
) -> rusqlite::Result<Option<String>> {
    let Some(current_id) = current_id else {
        return Ok(None);
    };
    if profile_repo::list_present_enabled(conn)?
        .iter()
        .any(|profile| profile.id == current_id)
    {
        return Ok(None);
    }
    if event.status != ProbeServerStatus::Done {
        return Ok(None);
    }
    let Some(latency) = event.latency_ms.filter(|value| *value > 0) else {
        return Ok(None);
    };
    let services = service_profile_repo::list_enabled(conn)?;
    if !services.iter().all(|service| {
        event.service_results.iter().any(|result: &ProbeServiceResult| {
            result.service_profile_id == service.id && result.reachable
        })
    }) {
        return Ok(None);
    }

    let mut pool = candidates(conn)?;
    if let Some(entry) = pool.iter_mut().find(|(id, _, _)| id == &event.profile_id) {
        *entry = (event.profile_id.clone(), latency, true);
    }
    Ok(pool
        .into_iter()
        .filter(|(_, latency, passes)| *passes && *latency < u64::MAX)
        .min_by(|left, right| (left.1, &left.0).cmp(&(right.1, &right.0)))
        .map(|(id, _, _)| id))
}

/// Best passing server by ascending delay, then id; `None` if nothing passes.
pub fn best_eligible_profile(conn: &Connection) -> rusqlite::Result<Option<Profile>> {
    let passing: HashSet<String> = candidates(conn)?
        .into_iter()
        .filter(|(_, _, passes)| *passes)
        .map(|(id, _, _)| id)
        .collect();

    Ok(profile_repo::list_present_enabled(conn)?
        .into_iter()
        .filter(|profile| passing.contains(&profile.id))
        .min_by(|left, right| {
            (
                left.latency_ms.unwrap_or(i64::MAX),
                left.id.as_str(),
            )
                .cmp(&(
                    right.latency_ms.unwrap_or(i64::MAX),
                    right.id.as_str(),
                ))
        }))
}

/// Takes the connection permit itself so a probe tick can never race a manual
/// Connect: when the slot is busy the tick is skipped with `Ok(())`. The
/// `auto_reconnect_enabled` gate, the `Connected` gate and recording
/// `last_switch` belong here; the pure decision function owns neither.
pub(crate) async fn apply_reconnect(
    state: &AppState,
    settings: &Settings,
    candidates: &[(String, u64, bool)],
    now: DateTime<Utc>,
) -> Result<(), CommandError> {
    let Some(_permit) = state.try_connection_permit() else {
        return Ok(());
    };
    if !settings.auto_reconnect_enabled {
        return Ok(());
    }

    let (current_id, current_status, last_switch) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
            runtime.last_switch,
        )
    };
    if current_status != ConnectionStatus::Connected {
        return Ok(());
    }
    let manual_profile_id = state.manual_profile_id();
    if manual_pin_blocks_switch(
        current_id.as_deref(),
        manual_profile_id.as_deref(),
        candidates,
    ) {
        return Ok(());
    }

    match decide_reconnect(
        current_id.as_deref(),
        candidates,
        settings,
        now,
        last_switch,
    ) {
        ReconnectDecision::Switch { profile_id } => {
            connect_impl(state, Some(profile_id)).await?;
            // Cooldown starts when the switch actually happened, not when the
            // decision was computed (the 1 s loop may pass a stale timestamp).
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(Utc::now());
        }
        ReconnectDecision::None => {}
    }
    Ok(())
}

/// Cheap gates and target selection for one per-server event, computed before
/// the connection permit is touched. `failed_test` selects the instant switch
/// path; otherwise the vanished-server path is evaluated. Both need a live
/// connection and a concrete target before a switch is even attempted.
/// `record_fresh` (mass cycle only) appends passing samples to
/// `fresh_reconnect_candidates`; the current-server probe passes `false` so it
/// never mutates the mass cycle's candidate set.
///
/// This is the sole target-selection entry point for both instant-failover and
/// vanished-server switches: `switch_if_current_missing` and
/// `reconnect_on_failed_test` are thin delegates, and `ReconnectProgress`
/// calls this function directly. Gate table:
///
/// | settings flag | lifecycle `status` | event is current | event failed | → plan |
/// | --- | --- | --- | --- | --- |
/// | `reconnect_instant_on_failed_test=false` | `Connected` | yes | yes | `None` |
/// | same, `auto_reconnect_enabled=false` | `Connected` | yes | yes | instant target (cached-only when `record_fresh=false`) |
/// | `true` | `Faulted`/`Disconnected` | any | yes | `None` |
/// | `true` | `Connected` | no | yes | `None` |
/// | `true`, enabled service missing/unreachable, or candidate missing/disabled | `Connected` | yes | yes | `None` |
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProbeSwitchPlan {
    current_id: Option<String>,
    target: String,
    failed_test: bool,
}

async fn probe_switch_plan(
    state: &AppState,
    settings: &Settings,
    event: &ProbeServerEvent,
    failed_test: bool,
    record_fresh: bool,
) -> Result<Option<ProbeSwitchPlan>, CommandError> {
    if event.status != ProbeServerStatus::Done && event.status != ProbeServerStatus::Failed {
        return Ok(None);
    }
    let fresh_sample = event.latency_ms.unwrap_or(0) > 0;
    let current_id = {
        let runtime = state.inner.runtime.lock().await;
        if runtime.connection.status != ConnectionStatus::Connected {
            return Ok(None);
        }
        runtime.connection.profile_id.clone()
    };
    if failed_test {
        if !settings.reconnect_instant_on_failed_test
            || current_id.as_deref() != Some(event.profile_id.as_str())
        {
            return Ok(None);
        }
        let enabled_ids: HashSet<String> = {
            let conn = state.inner.conn.lock().await;
            service_profile_repo::list_enabled(&conn)?
                .into_iter()
                .map(|service| service.id)
                .collect()
        };
        if !is_failed_sample(event, Some(&enabled_ids)) {
            return Ok(None);
        }
        // Current failed. Pick best from samples already received in this
        // cycle, bypassing SQLite (new samples are persisted only at the end).
        // A single-profile cycle has no other fresh sample, so fall back to the
        // last passing results cached for the other servers. The current-scope
        // probe (`record_fresh` = false) never reads the mass cycle's
        // candidates: it uses cached SQLite results only.
        let mut samples = if record_fresh {
            state
                .inner
                .fresh_reconnect_candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let conn = state.inner.conn.lock().await;
        let cached = candidates(&conn).unwrap_or_default();
        drop(conn);
        for cached in cached {
            if !samples.iter().any(|(id, _, _)| id == &cached.0) {
                samples.push(cached);
            }
        }
        let target = best_excluding_current(&samples, current_id.as_deref());
        return Ok(target.map(|target| ProbeSwitchPlan {
            current_id,
            target,
            failed_test: true,
        }));
    }

    let fresh_passing = if fresh_sample {
        let service_results: HashSet<&str> = event
            .service_results
            .iter()
            .filter(|result| result.reachable)
            .map(|result| result.service_profile_id.as_str())
            .collect();
        let conn = state.inner.conn.lock().await;
        service_profile_repo::list_enabled(&conn)?
            .iter()
            .all(|service| service_results.contains(service.id.as_str()))
    } else {
        false
    };
    // Only servers probed in the current cycle are eligible. A fresh sample
    // must also still belong to an active subscription before it can become a
    // reconnect target.
    if record_fresh && fresh_passing {
        let still_enabled = {
            let conn = state.inner.conn.lock().await;
            profile_repo::list_present_enabled(&conn)?
                .iter()
                .any(|profile| profile.id == event.profile_id)
        };
        if still_enabled {
            state
                .inner
                .fresh_reconnect_candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get_or_insert_with(Vec::new)
                .push((
                    event.profile_id.clone(),
                    u64::try_from(event.latency_ms.unwrap_or(0)).unwrap_or(u64::MAX),
                    true,
                ));
        }
    }

    if !settings.auto_reconnect_enabled {
        return Ok(None);
    }
    let missing = {
        let conn = state.inner.conn.lock().await;
        !profile_repo::list_present_enabled(&conn)?
            .iter()
            .any(|profile| Some(profile.id.as_str()) == current_id.as_deref())
    };
    if !missing {
        return Ok(None);
    }
    Ok(state
        .inner
        .fresh_reconnect_candidates
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|samples| best_excluding_current(samples, current_id.as_deref()))
        .map(|target| ProbeSwitchPlan {
            current_id,
            target,
            failed_test: false,
        }))
}

/// Take the connection permit only for a real switch, then re-read the live
/// connection state so a concurrent connect cannot be overwritten. No permit
/// is held while a no-op decision is made.
async fn apply_probe_switch_plan(
    state: &AppState,
    plan: ProbeSwitchPlan,
) -> Result<(), CommandError> {
    let Some(_permit) = state.try_connection_permit() else {
        return Ok(());
    };
    let still_current = {
        let runtime = state.inner.runtime.lock().await;
        runtime.connection.status == ConnectionStatus::Connected
            && runtime.connection.profile_id.as_deref() == plan.current_id.as_deref()
    };
    if !still_current {
        return Ok(());
    }
    // Re-validate at switch time: a refetch may disable the subscription or
    // remove the server while the plan was waiting for the permit.
    {
        let conn = state.inner.conn.lock().await;
        let eligible = profile_repo::list_present_enabled(&conn)?
            .iter()
            .any(|profile| profile.id == plan.target);
        if !eligible {
            return Ok(());
        }
    }
    connect_impl(state, Some(plan.target)).await?;
    if plan.failed_test {
        let mut runtime = state.inner.runtime.lock().await;
        runtime.last_switch = Some(Utc::now());
    }
    Ok(())
}

/// Switch immediately when the connected server has disappeared from the
/// active feed and this probe sample can name a usable replacement. Never
/// disconnects first and never records `last_switch` — the cooldown is for
/// periodic reconnection, not for recovering from a vanished server.
///
/// Delegate of `probe_switch_plan(.., false, true)` + `apply_probe_switch_plan`;
/// kept for test call-site compatibility only.
pub(crate) async fn switch_if_current_missing(
    state: &AppState,
    settings: &Settings,
    event: &ProbeServerEvent,
) -> Result<(), CommandError> {
    let Some(plan) = probe_switch_plan(state, settings, event, false, true).await? else {
        return Ok(());
    };
    apply_probe_switch_plan(state, plan).await
}

/// Switch away from the connected server when its just-finished probe sample
/// failed, ignoring the reconnect cooldown. Never disconnects: with no passing
/// candidate the live connection is kept. `last_switch` advances only after a
/// successful switch.
///
/// Delegate of `probe_switch_plan(.., true, true)` + `apply_probe_switch_plan`;
/// kept for test call-site compatibility only.
pub(crate) async fn reconnect_on_failed_test(
    state: &AppState,
    settings: &Settings,
    event: &ProbeServerEvent,
) -> Result<(), CommandError> {
    let Some(plan) = probe_switch_plan(state, settings, event, true, true).await? else {
        return Ok(());
    };
    apply_probe_switch_plan(state, plan).await
}

/// Adapts a probe cycle to trigger both absent-server and failed-test switches
/// on every usable per-server event (not only at `probe-finished`), while
/// keeping the exact Tauri event payloads. The switch runs detached from the
/// probe so it can take the connection permit without delaying the cycle.
pub struct ReconnectProgress {
    state: AppState,
    settings: Settings,
    /// When `true` (mass cycle), passing samples are appended to
    /// `fresh_reconnect_candidates`. The current-server probe sets this `false`
    /// so it never mutates the mass cycle's candidate set; its instant failover
    /// still reads the cached SQLite candidates.
    record_fresh_candidates: bool,
    /// Current probes emit a row-patch-only `probe-server` event and no run-level
    /// progress/finished events, so testing the live server cannot mark other
    /// rows `not tested yet`.
    scope: ProbeScope,
    /// Current terminal events wait here until the sample and service details
    /// are in SQLite, so a `profile_list` refresh sees authoritative details.
    pending_current_events: std::sync::Mutex<Vec<ProbeServerEvent>>,
}

impl ReconnectProgress {
    /// Mass-cycle adapter: records passing samples into the shared candidate set.
    pub(crate) fn new(state: AppState, settings: Settings) -> Self {
        Self {
            state,
            settings,
            record_fresh_candidates: true,
            scope: ProbeScope::Mass,
            pending_current_events: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Current-server adapter: read-only against `fresh_reconnect_candidates`.
    pub(crate) fn current(state: AppState, settings: Settings) -> Self {
        Self {
            state,
            settings,
            record_fresh_candidates: false,
            scope: ProbeScope::Current,
            pending_current_events: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn emit_current(&self, event: &ProbeServerEvent) {
        let mut scoped = event.clone();
        scoped.scope = ProbeScope::Current;
        crate::state::emit("probe-server", scoped);
    }

    fn release_current(&self, dispatch_reconnect: bool) {
        if self.scope != ProbeScope::Current {
            return;
        }
        let pending: Vec<_> = std::mem::take(
            &mut *self
                .pending_current_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        for event in pending {
            // On persist failure the samples were not saved: surface only
            // cancellation (which carries no result data) and drop
            // Done/Failed, which would make the UI claim persistence.
            if !dispatch_reconnect && event.status != ProbeServerStatus::Cancelled {
                continue;
            }
            let reconnectable = dispatch_reconnect
                && matches!(
                    event.status,
                    ProbeServerStatus::Done | ProbeServerStatus::Failed
                );
            self.emit_current(&event);
            if reconnectable {
                Self::dispatch_terminal(
                    self.state.clone(),
                    self.settings.clone(),
                    self.record_fresh_candidates,
                    event,
                );
            }
        }
    }

    fn dispatch_terminal(
        state: AppState,
        settings: Settings,
        record_fresh: bool,
        event: ProbeServerEvent,
    ) {
        if event.status != ProbeServerStatus::Done && event.status != ProbeServerStatus::Failed {
            return;
        }
        // One task owns both decisions: both target sets are computed before
        // the permit is touched, so a no-op decision can never consume the
        // permit and suppress the other switch for the same event.
        tokio::spawn(async move {
            let instant =
                match probe_switch_plan(&state, &settings, &event, true, record_fresh).await {
                    Ok(plan) => plan,
                    Err(error) => {
                        crate::logging::debug_error("reconnect_on_failed_test", &error);
                        crate::logging::warn_code(
                            "reconnect_on_failed_test",
                            crate::logging::error_code(&error),
                        );
                        return;
                    }
                };
            let missing =
                match probe_switch_plan(&state, &settings, &event, false, record_fresh).await {
                    Ok(plan) => plan,
                    Err(error) => {
                        crate::logging::debug_error("switch_if_current_missing", &error);
                        crate::logging::warn_code(
                            "switch_if_current_missing",
                            crate::logging::error_code(&error),
                        );
                        return;
                    }
                };
            let Some(plan) = instant.or(missing) else {
                return;
            };
            let op = if plan.failed_test {
                "reconnect_on_failed_test"
            } else {
                "switch_if_current_missing"
            };
            if let Err(error) = apply_probe_switch_plan(&state, plan).await {
                crate::logging::debug_error(op, &error);
                crate::logging::warn_code(op, crate::logging::error_code(&error));
            }
        });
    }
}

impl ProbeProgress for ReconnectProgress {
    fn on_server(&self, event: &ProbeServerEvent) {
        match self.scope {
            ProbeScope::Mass => {
                ProbeProgress::on_server(&TauriProgress, event);
                Self::dispatch_terminal(
                    self.state.clone(),
                    self.settings.clone(),
                    self.record_fresh_candidates,
                    event.clone(),
                );
            }
            ProbeScope::Current => match event.status {
                ProbeServerStatus::Testing => self.emit_current(event),
                ProbeServerStatus::Done
                | ProbeServerStatus::Failed
                | ProbeServerStatus::Cancelled => {
                    self.pending_current_events
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(event.clone());
                }
            },
        }
    }

    fn on_progress(&self, tested: usize, total: usize) {
        if self.scope == ProbeScope::Mass {
            ProbeProgress::on_progress(&TauriProgress, tested, total);
        }
    }

    fn on_cancelled(&self) {
        if self.scope == ProbeScope::Mass {
            ProbeProgress::on_cancelled(&TauriProgress);
        }
    }

    fn on_persisted(&self) {
        self.release_current(true);
    }

    fn on_persist_failed(&self) {
        self.release_current(false);
    }

    fn on_finished(&self, outcome: &ProbeOutcome) {
        if self.scope == ProbeScope::Mass {
            ProbeProgress::on_finished(&TauriProgress, outcome);
        }
    }
}

/// Caller holds the probe permit. Auto-reconnect is gated by `apply_reconnect`
/// (manual runs pass `false`); the last-switch timestamp is recorded here after
/// a successful switch — the pure `decide_reconnect` function owns neither.
/// On any error a terminal `probe-finished` is emitted so the UI cannot remain
/// stuck in Testing... with Run disabled; success emits it in
/// `persist_probe_samples`, so the two paths never duplicate the event.
pub(crate) async fn run_impl(
    state: &AppState,
    apply_reconnect: bool,
    cancel: watch::Receiver<bool>,
    progress: &dyn ProbeProgress,
) -> Result<ProbeOutcome, CommandError> {
    let result = run_impl_inner(state, apply_reconnect, cancel, progress).await;
    if result.is_err() {
        progress.on_finished(&ProbeOutcome {
            tested: 0,
            sorted: 0,
            finished_at: Utc::now(),
            cancelled: false,
        });
    }
    result
}

async fn run_impl_inner(
    state: &AppState,
    apply_reconnect: bool,
    cancel: watch::Receiver<bool>,
    progress: &dyn ProbeProgress,
) -> Result<ProbeOutcome, CommandError> {
    let (settings, profiles, services) = {
        let conn = state.inner.conn.lock().await;
        (
            settings_repo::get(&conn)?,
            profile_repo::list_present_enabled(&conn)?,
            service_profile_repo::list_enabled(&conn)?,
        )
    };
    run_profiles_impl(
        state,
        settings,
        profiles,
        services,
        apply_reconnect,
        cancel,
        progress,
        true,
    )
    .await
}

async fn run_profiles_impl(
    state: &AppState,
    settings: Settings,
    profiles: Vec<Profile>,
    services: Vec<crate::storage::models::ServiceProfile>,
    apply_reconnect: bool,
    cancel: watch::Receiver<bool>,
    progress: &dyn ProbeProgress,
    sort: bool,
) -> Result<ProbeOutcome, CommandError> {
    // Android: APK resources are assets, not filesystem paths. Stage geo dat
    // into the app dir and resolve the executable nativeLibraryDir for
    // `libxray.so`; a probe can run before any Connect, so it stages here too.
    let asset_dir = state
        .inner
        .asset_dir
        .clone()
        .unwrap_or_else(|| state.inner.config_dir.join("binaries"));
    let binaries_dir = match state.inner.vpn.stage_assets(&asset_dir) {
        Ok(Some(native_lib_dir)) => {
            state.inner.launcher.set_binaries_dir(Some(native_lib_dir.clone()));
            Some(native_lib_dir)
        }
        Ok(None) => None,
        Err(error) => {
            crate::logging::debug_error("probe_stage_assets", &error);
            return Err(crate::platform::vpn::map_vpn_error(error));
        }
    };
    let geo_dir = Some(asset_dir);

    let samples = probe_cycle_detached(
        &profiles,
        &services,
        &settings,
        &XrayProbeTransport,
        progress,
        cancel.clone(),
        state.inner.temp_dir.as_deref(),
        binaries_dir.as_deref(),
        geo_dir.as_deref(),
    )
    .await?;
    let cancelled = *cancel.borrow();

    let outcome = {
        let mut conn = state.inner.conn.lock().await;
        persist_probe_samples(
            &mut conn,
            &samples,
            progress,
            PersistOptions {
                sort: sort && !cancelled,
                cancelled,
            },
        )?
    };

    if apply_reconnect && settings.auto_reconnect_enabled {
        let reconnect_candidates = state.fresh_reconnect_candidates();
        if let Err(error) =
            super::probe::apply_reconnect(state, &settings, &reconnect_candidates, Utc::now()).await
        {
            crate::logging::debug_error("apply_reconnect", &error);
            crate::logging::warn_code("apply_reconnect", crate::logging::error_code(&error));
        }
    }

    Ok(outcome)
}

/// Probe exactly one connected profile. Used by the periodic current-server
/// loop; the caller holds the current-probe permit and owns the current cancel
/// watch. Passing samples are never recorded into `fresh_reconnect_candidates`
/// (that set belongs to the mass cycle); instant failover still reads the cached
/// SQLite candidates via [`ReconnectProgress::current`].
pub(crate) async fn run_current_impl(
    state: &AppState,
    profile_id: &str,
    apply_reconnect: bool,
    cancel: watch::Receiver<bool>,
    progress: &dyn ProbeProgress,
) -> Result<ProbeOutcome, CommandError> {
    let inputs = async {
        let conn = state.inner.conn.lock().await;
        let settings = settings_repo::get(&conn)?;
        let profile = profile_repo::list_present_enabled(&conn)?
            .into_iter()
            .find(|profile| profile.id == profile_id);
        Ok::<_, CommandError>((settings, profile, service_profile_repo::list_enabled(&conn)?))
    }
    .await;
    let result = match inputs {
        Ok((settings, Some(profile), services)) => {
            run_profiles_impl(
                state,
                settings,
                vec![profile],
                services,
                apply_reconnect,
                cancel,
                progress,
                false,
            )
            .await
        }
        Ok((_, None, _)) => {
            let outcome = ProbeOutcome {
                tested: 0,
                sorted: 0,
                finished_at: Utc::now(),
                cancelled: false,
            };
            progress.on_finished(&outcome);
            Ok(outcome)
        }
        Err(error) => Err(error),
    };
    if result.is_err() {
        progress.on_finished(&ProbeOutcome {
            tested: 0,
            sorted: 0,
            finished_at: Utc::now(),
            cancelled: false,
        });
    }
    result
}

#[tauri::command]
pub async fn probe_run(state: State<'_, AppState>) -> Result<ProbeOutcome, CommandError> {
    let _permit = state.probe_permit()?;
    let cancel = state.start_probe();
    let result = async {
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn)?
        };
        run_impl(
            &state,
            false,
            cancel,
            &ReconnectProgress::new(AppState::clone(&state), settings),
        )
        .await
    }
    .await;
    state.finish_probe();
    result
}

/// Accept a stop request only while a probe cycle owns the probe permit.
/// Flips the watch flag and returns `true`; `probe-cancelled` is emitted here
/// exactly once, on the first accepted request of this cycle. Idle callers get
/// `false` and no event.
// Sync on purpose: Tauri rejects an async command with a borrowed `State`
// unless it returns `Result`. The IPC payload stays a plain boolean.
#[tauri::command]
pub fn probe_cancel(state: State<'_, AppState>) -> bool {
    // Hold the running-flag lock across the check and the send so a stop
    // observed for cycle A cannot land after A's `finish_probe()` and B's
    // `start_probe()`, cancelling the freshly started cycle B.
    let running = state
        .inner
        .probe_running
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !*running {
        return false;
    }
    // `send_replace` is atomic: racing stop requests emit at most one event.
    let already_cancelled = state.inner.probe_cancel_tx.send_replace(true);
    if !already_cancelled {
        crate::state::emit("probe-cancelled", json!({}));
    }
    true
}

#[tauri::command]
pub async fn profile_list(
    state: State<'_, AppState>,
) -> Result<Vec<ProfilePayload>, CommandError> {
    let conn = state.inner.conn.lock().await;
    Ok(build_profile_payloads(&conn)?)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use chrono::{DateTime, Utc};
    use rusqlite::Connection;

    use super::*;
    use crate::commands::{CoreHandle, CoreLauncher};
    use crate::probe::cycle::ProbeSample;
    use crate::core::snapshot::ConfigSnapshot;
    use crate::platform::proxy::{InMemoryProxy, PreviousProxy};
    use crate::storage::migrate;

    struct FakeLauncher {
        stopped: Arc<AtomicBool>,
    }

    impl CoreLauncher for FakeLauncher {
        fn launch(
            &self,
            _snapshot: &ConfigSnapshot,
        ) -> std::result::Result<Box<dyn CoreHandle>, String> {
            Ok(Box::new(FakeHandle {
                stopped: self.stopped.clone(),
            }))
        }
    }

    struct FakeHandle {
        stopped: Arc<AtomicBool>,
    }

    impl CoreHandle for FakeHandle {
        fn stop(&mut self) -> std::result::Result<(), String> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn try_wait(&mut self) -> std::result::Result<bool, String> {
            Ok(false)
        }
    }

    fn conn_with_profiles() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        migrate(&conn).expect("migrate");
        conn.execute(
            "INSERT INTO subscriptions (id, name, url, enabled, status, auto_refetch_minutes, sort) \
             VALUES ('sub-1', 'test', 'https://example.test/sub', 1, 'active', 15, 0)",
            [],
        )
        .expect("insert subscription");
        for id in ["current", "fast"] {
            conn.execute(
                "INSERT INTO profiles (id, subscription_id, server_id, link, present, raw_config, sort_index) \
                 VALUES (?1, 'sub-1', ?1, ?2, 1, '{}', 0)",
                rusqlite::params![id, format!("vless://uuid@node.example.com:443#{id}")],
            )
            .expect("insert profile");
        }
        conn
    }

    #[test]
    fn present_current_with_failed_result_is_not_an_absent_recovery_target() {
        let conn = conn_with_profiles();
        // Current is still present+enabled but has no positive delay; `fast`
        // has a passing stored sample. Presence, not result freshness, decides
        // whether the connected server vanished.
        profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
            .expect("seed passing fast");
        assert_eq!(
            best_persisted_missing_target(&conn, Some("current"))
                .expect("best missing target"),
            None
        );
    }

    #[test]
    fn failed_median_stored_as_none_or_zero_is_not_candidate() {
        let conn = conn_with_profiles();
        profile_repo::set_result(&conn, "current", None, false, Utc::now())
            .expect("seed failed current");
        profile_repo::set_result(&conn, "fast", Some(0), false, Utc::now())
            .expect("seed zero-median failure");

        let entries = candidates(&conn).expect("candidate rows");
        assert!(entries.iter().all(|(_, _, passes)| !*passes));
        assert!(entries.iter().all(|(_, latency, _)| *latency == u64::MAX));
        assert_eq!(best_excluding_current(&entries, Some("current")), None);
    }

    #[test]
    fn profile_payload_includes_enabled_service_results() {
        let conn = conn_with_profiles();
        conn.execute(
            r#"INSERT INTO service_profiles
             (id, name, test_urls, is_enabled, is_default, created_at, updated_at)
             VALUES ('svc-active', 'Active service', '["https://service.test"]', 1, 0, '2026-12-09T00:00:00Z', '2026-12-09T00:00:00Z'),
                    ('svc-off', 'Disabled service', '["https://off.test"]', 0, 0, '2026-12-09T00:00:00Z', '2026-12-09T00:00:00Z')"#,
            [],
        )
        .expect("insert services");
        profile_repo::upsert_service_result(
            &conn,
            "current",
            "svc-active",
            false,
            Some(123),
            Some("body_too_short"),
            Some("Response body was too short"),
            Utc::now(),
        )
        .expect("insert service result");

        let payloads = build_profile_payloads(&conn).expect("build payloads");
        let current = payloads
            .iter()
            .find(|profile| profile.id == "current")
            .expect("current profile");
        assert_eq!(current.service_results.len(), 1);
        let result = &current.service_results[0];
        assert_eq!(result.name, "Active service");
        assert_eq!(result.latency_ms, Some(123));
        assert_eq!(result.failure_code.as_deref(), Some("body_too_short"));
        assert_eq!(result.message.as_deref(), Some("Response body was too short"));
        assert!(result.checked_at.is_some());
    }

    #[test]
    fn profile_payload_marks_missing_enabled_result_not_tested() {
        let conn = conn_with_profiles();
        conn.execute(
            r#"INSERT INTO service_profiles
             (id, name, test_urls, is_enabled, is_default, created_at, updated_at)
             VALUES ('svc-active', 'Active service', '["https://service.test"]', 1, 0, '2026-12-09T00:00:00Z', '2026-12-09T00:00:00Z')"#,
            [],
        )
        .expect("insert service");
        let payloads = build_profile_payloads(&conn).expect("build payloads");
        let result = &payloads[0].service_results[0];
        assert!(!result.reachable);
        assert_eq!(result.failure_code.as_deref(), Some("not_tested"));
        assert_eq!(result.message.as_deref(), Some("No saved result for this service"));
        assert_eq!(result.latency_ms, None);
        assert_eq!(result.checked_at, None);
    }

    fn done_event(id: &str, latency: Option<u64>) -> ProbeServerEvent {
        ProbeServerEvent {
            profile_id: id.to_string(),
            status: ProbeServerStatus::Done,
            latency_ms: latency,
            service_results: vec![],
            ..Default::default()
        }
    }

    fn failed_event(id: &str) -> ProbeServerEvent {
        done_event(id, None)
    }

    async fn prepare_connected(
        state: &AppState,
        profile_id: &str,
        port: u16,
        stopped: Arc<AtomicBool>,
    ) {
        let config_path = state
            .inner
            .config_dir
            .join(format!("xray-{profile_id}-{port}.json"));
        std::fs::write(&config_path, "{}").expect("write temp config");
        let mut runtime = state.inner.runtime.lock().await;
        runtime.proxy.apply(port, &[]).expect("apply proxy");
        runtime.child = Some(Box::new(FakeHandle {
            stopped: stopped.clone(),
        }));
        runtime.previous = Some(PreviousProxy::Manual {
            server: "proxy.example:8080".to_string(),
            override_list: "<local>".to_string(),
        });
        runtime.config_path = Some(config_path);
        runtime.connection = crate::commands::ConnectionStatePayload {
            status: ConnectionStatus::Connected,
            profile_id: Some(profile_id.to_string()),
            proxy_port: Some(port),
        };
    }

    async fn setup(
        flag: bool,
    ) -> (
        tempfile::TempDir,
        TcpListener,
        AppState,
        Settings,
        Arc<AtomicBool>,
        DateTime<Utc>,
        u16,
    ) {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = Settings::default();
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_instant_on_failed_test = flag;
        settings.reconnect_cooldown_seconds = 3600;
        settings_repo::update(&conn, &settings).expect("update settings");
        profile_repo::set_result(&conn, "current", None, false, Utc::now())
            .expect("seed failed current");
        profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
            .expect("seed passing fast");
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        let now = Utc::now();
        (dir, listener, state, settings, stopped, now, port)
    }

    #[tokio::test]
    async fn failed_test_switches_ignoring_cooldown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let now = Utc::now();
        let mut settings = Settings::default();
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_instant_on_failed_test = true;
        settings.reconnect_cooldown_seconds = 3600;
        settings_repo::update(&conn, &settings).expect("update settings");
        profile_repo::set_result(&conn, "fast", Some(1), true, Utc::now())
            .expect("seed stale persisted fast");
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher { stopped: stopped.clone() }),
        );
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }
        state.start_probe();
        {
            let mut candidates = state
                .inner
                .fresh_reconnect_candidates
                .lock()
                .expect("lock fresh candidates");
            candidates
                .as_mut()
                .expect("cycle candidates")
                .push(("fast".to_string(), 5, true));
        }

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("instant switch");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("fast"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        assert!(runtime.last_switch.is_some_and(|value| value > now));
    }

    #[tokio::test]
    async fn failed_test_no_switch_when_flag_off() {
        let (_dir, _listener, state, settings, stopped, now, port) = setup(false).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("flag gate skips");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
        assert_eq!(runtime.last_switch, Some(now));
    }

    #[tokio::test]
    async fn failed_test_no_switch_for_other_server() {
        let (_dir, _listener, state, settings, stopped, now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }
        let _probe_cancel = state.start_probe();

        reconnect_on_failed_test(&state, &settings, &failed_event("other"))
            .await
            .expect("other-server event skips");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
        assert_eq!(runtime.last_switch, Some(now));
    }

    #[tokio::test]
    async fn failed_test_no_switch_without_candidate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let mut settings = Settings::default();
        settings.local_proxy_port = i64::from(port);
        settings.system_proxy_enabled = true;
        settings.auto_reconnect_enabled = true;
        settings.reconnect_instant_on_failed_test = true;
        settings.reconnect_cooldown_seconds = 3600;
        settings_repo::update(&conn, &settings).expect("update settings");
        profile_repo::set_result(&conn, "current", None, false, Utc::now())
            .expect("seed failed current");
        profile_repo::set_result(&conn, "fast", None, false, Utc::now())
            .expect("seed failed fast");
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped).await;

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("no candidate skips");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
    }

    #[tokio::test]
    async fn failed_test_requires_connected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let mut settings = Settings::default();
        settings.auto_reconnect_enabled = true;
        settings.reconnect_instant_on_failed_test = true;
        settings_repo::update(&conn, &settings).expect("update settings");
        profile_repo::set_result(&conn, "current", None, false, Utc::now())
            .expect("seed failed current");
        profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
            .expect("seed passing fast");
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("disconnected gate skips");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Disconnected);
        assert!(runtime.connection.profile_id.is_none());
    }

    #[tokio::test]
    async fn failed_test_switches_when_auto_reconnect_is_disabled() {
        let (_dir, _listener, state, mut settings, stopped, _now, port) = setup(true).await;
        settings.auto_reconnect_enabled = false;
        prepare_connected(&state, "current", port, stopped).await;

        let plan = probe_switch_plan(&state, &settings, &failed_event("current"), true, false)
            .await
            .expect("instant failed-test plan");

        assert_eq!(
            plan,
            Some(ProbeSwitchPlan {
                current_id: Some("current".to_string()),
                target: "fast".to_string(),
                failed_test: true,
            })
        );
    }

    #[tokio::test]
    async fn failed_test_requires_connected_and_matching_profile() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;

        let mismatched = probe_switch_plan(
            &state,
            &settings,
            &failed_event("other"),
            true,
            false,
        )
        .await
        .expect("mismatched event plan");
        assert!(mismatched.is_none());

        for status in [ConnectionStatus::Faulted, ConnectionStatus::Disconnected] {
            state.inner.runtime.lock().await.connection.status = status;
            let plan = probe_switch_plan(
                &state,
                &settings,
                &failed_event("current"),
                true,
                false,
            )
            .await
            .expect("non-connected plan");
            assert!(plan.is_none(), "status {status:?} must not switch");
        }
    }

    #[tokio::test]
    async fn failed_test_rejects_missing_enabled_service_and_disabled_candidate() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            conn.execute(
                "INSERT INTO service_profiles (id, name, test_urls, is_enabled, is_default, created_at, updated_at) \
                 VALUES ('svc-enabled', 'Enabled service', '[]', 1, 0, '2026-12-11T00:00:00Z', '2026-12-11T00:00:00Z')",
                [],
            )
            .expect("insert enabled service");
            conn.execute("UPDATE subscriptions SET enabled = 0 WHERE id = 'sub-1'", [])
                .expect("disable candidate subscription");
        }

        for service_results in [
            vec![],
            vec![crate::probe::cycle::ProbeServiceResult {
                service_profile_id: "svc-enabled".to_string(),
                reachable: false,
                latency_ms: None,
                failure_code: None,
                message: None,
            }],
        ] {
            let mut event = failed_event("current");
            event.service_results = service_results;
            let plan = probe_switch_plan(&state, &settings, &event, true, false)
                .await
                .expect("failed sample plan");
            assert!(plan.is_none(), "missing/unreachable service or disabled target");
        }
    }

    #[tokio::test]
    async fn current_probe_uses_cached_candidates_not_mass_fresh_samples() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            profile_repo::set_result(&conn, "fast", None, false, Utc::now())
                .expect("seed failed cached candidate");
        }
        *state
            .inner
            .fresh_reconnect_candidates
            .lock()
            .expect("fresh candidate lock") = Some(vec![("fast".to_string(), 1, true)]);

        let plan = probe_switch_plan(&state, &settings, &failed_event("current"), true, false)
            .await
            .expect("current-scope plan");

        assert!(plan.is_none(), "current-only probe must ignore mass samples");
    }

    #[tokio::test]
    async fn fresh_candidate_requires_active_subscription() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        let _probe_cancel = state.start_probe();
        {
            let conn = state.inner.conn.lock().await;
            conn.execute(
                "UPDATE subscriptions SET enabled = 0 WHERE id = 'sub-1'",
                [],
            )
            .expect("disable subscription");
        }

        let plan = probe_switch_plan(
            &state,
            &settings,
            &done_event("fast", Some(5)),
            false,
            true,
        )
        .await
        .expect("plan");
        assert!(plan.is_none());
    }

    #[tokio::test]
    async fn instant_switch_uses_fresh_event_samples_not_sqlite() {
        let (_dir, _listener, state, settings, stopped, now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }
        let _probe_cancel = state.start_probe();
        {
            let conn = state.inner.conn.lock().await;
            profile_repo::set_result(&conn, "fast", Some(817), true, Utc::now())
                .expect("seed stale persisted fast");
        }
        let fresh_fast = ProbeServerEvent {
            profile_id: "fast".to_string(),
            status: ProbeServerStatus::Done,
            latency_ms: Some(34),
            service_results: vec![],
            ..Default::default()
        };
        let plan = probe_switch_plan(&state, &settings, &fresh_fast, false, true)
            .await
            .expect("fresh sample plan");
        assert!(plan.is_none(), "current is still present");
        assert_eq!(
            state.fresh_reconnect_candidates(),
            vec![("fast".to_string(), 34, true)],
            "instant failover must record the event median, not the cached delay"
        );

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("instant switch");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("fast"));
    }

    /// The current-server probe must not mutate the mass cycle's
    /// `fresh_reconnect_candidates`: a passing sample with `record_fresh=false`
    /// leaves the shared set untouched, while the mass cycle still records it.
    #[tokio::test]
    async fn current_probe_does_not_record_fresh_candidates() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        let _mass_cancel = state.start_probe();
        // A passing sample for a non-connected server with `record_fresh=false`
        // (current-server path) must not append to the candidate set.
        let _ = probe_switch_plan(&state, &settings, &done_event("fast", Some(34)), false, false)
            .await
            .expect("read-only plan");
        assert!(
            state.fresh_reconnect_candidates().is_empty(),
            "current probe must not write mass candidates: {:?}",
            state.fresh_reconnect_candidates()
        );
        // The mass cycle (record_fresh=true) still records its median sample.
        let _ = probe_switch_plan(&state, &settings, &done_event("fast", Some(817)), false, true)
            .await
            .expect("mass plan");
        assert_eq!(
            state.fresh_reconnect_candidates(),
            vec![("fast".to_string(), 817, true)],
            "mass cycle records the passing sample"
        );
    }

    /// A no-op decision must not consume the permit and suppress a real switch:
    /// both plans are computed while the permit is already held by someone
    /// else, then applied after it is released.
    #[tokio::test]
    async fn apply_probe_switch_plan_checks_subscription_at_switch_time() {
        let (_dir, _listener, state, _settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            conn.execute(
                "UPDATE subscriptions SET enabled = 0 WHERE id = 'sub-1'",
                [],
            )
            .expect("disable subscription");
        }
        let plan = ProbeSwitchPlan {
            current_id: Some("current".to_string()),
            target: "fast".to_string(),
            failed_test: false,
        };

        apply_probe_switch_plan(&state, plan)
            .await
            .expect("disabled target is a no-op");

        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
    }

    #[tokio::test]
    async fn missing_switch_uses_fresh_samples_not_sqlite() {
        let (_dir, _listener, state, settings, stopped, _now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            conn.execute(
                "INSERT INTO profiles (id, subscription_id, server_id, link, present, raw_config, sort_index) \
                 VALUES ('stale', 'sub-1', 'stale', 'vless://uuid@node.example.com:443#stale', 1, '{}', 1)",
                [],
            )
            .expect("insert stale profile");
            conn.execute(
                "UPDATE profiles SET present = 0 WHERE id = 'current'",
                [],
            )
            .expect("remove current from active feed");
            profile_repo::set_result(&conn, "stale", Some(1), true, Utc::now())
                .expect("seed stale passing result");
        }
        let _cancel = state.start_probe();
        {
            let mut candidates = state
                .inner
                .fresh_reconnect_candidates
                .lock()
                .expect("lock fresh candidates");
            candidates
                .as_mut()
                .expect("cycle candidates")
                .push(("fast".to_string(), 100, true));
        }

        let plan = probe_switch_plan(&state, &settings, &done_event("fast", Some(100)), false, true)
            .await
            .expect("missing target plan");
        assert!(plan.is_some());
        assert_eq!(
            plan.expect("target").target,
            "fast",
            "stale SQLite candidate must not win"
        );
    }

    #[tokio::test]
    async fn probe_switch_plans_survive_noop_permit_holder() {
        let (_dir, _listener, state, settings, stopped, now, port) = setup(true).await;
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(now);
        }
        let _probe_cancel = state.start_probe();
        {
            let mut candidates = state
                .inner
                .fresh_reconnect_candidates
                .lock()
                .expect("lock fresh candidates");
            candidates
                .as_mut()
                .expect("cycle candidates")
                .push(("fast".to_string(), 5, true));
        }
        let permit = state.connection_permit().expect("hold connection permit");
        let instant = probe_switch_plan(&state, &settings, &failed_event("current"), true, true)
            .await
            .expect("instant plan before permit");
        let missing = probe_switch_plan(&state, &settings, &failed_event("current"), false, true)
            .await
            .expect("missing plan before permit");
        assert_eq!(instant.as_ref().map(|plan| plan.target.as_str()), Some("fast"));
        assert!(missing.is_none());
        drop(permit);
        apply_probe_switch_plan(&state, instant.expect("instant target"))
            .await
            .expect("apply instant switch later");
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("fast"));
        assert!(runtime.last_switch.is_some_and(|value| value > now));
        drop(runtime);

        // Absent-server switch survives the failed-test task choosing a no-op.
        let (_dir2, _listener2, state2, settings2, stopped2, _, port2) = setup(true).await;
        prepare_connected(&state2, "current", port2, stopped2).await;
        let _probe_cancel2 = state2.start_probe();
        {
            let mut candidates = state2
                .inner
                .fresh_reconnect_candidates
                .lock()
                .expect("lock fresh candidates");
            candidates
                .as_mut()
                .expect("cycle candidates")
                .push(("fast".to_string(), 5, true));
        }
        {
            let conn = state2.inner.conn.lock().await;
            conn.execute("DELETE FROM profiles WHERE id = 'current'", [])
                .expect("remove current from feed");
        }
        let permit2 = state2.connection_permit().expect("hold connection permit");
        let instant2 = probe_switch_plan(&state2, &settings2, &done_event("other", Some(5)), true, true)
            .await
            .expect("instant no-op before permit");
        let missing2 = probe_switch_plan(&state2, &settings2, &done_event("other", Some(5)), false, true)
            .await
            .expect("missing plan before permit");
        assert!(instant2.is_none());
        assert_eq!(
            missing2.as_ref().map(|plan| plan.target.as_str()),
            Some("fast")
        );
        drop(permit2);
        apply_probe_switch_plan(&state2, missing2.expect("missing target"))
            .await
            .expect("apply missing switch later");
        let runtime2 = state2.inner.runtime.lock().await;
        assert_eq!(runtime2.connection.profile_id.as_deref(), Some("fast"));
        assert_eq!(
            runtime2.connection.status,
            ConnectionStatus::Connected
        );
    }

    #[tokio::test]
    async fn current_probe_skips_absent_profile() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        let (_tx, rx) = tokio::sync::watch::channel(false);
        let outcome = run_current_impl(&state, "missing", false, rx, &TauriProgress)
            .await
            .expect("skip absent profile");
        assert_eq!(outcome.tested, 0);
        assert_eq!(outcome.sorted, 0);
        assert!(!stopped.load(Ordering::SeqCst));
    }

    #[derive(Default)]
    struct RecordingProgress {
        finished: Arc<std::sync::Mutex<Vec<ProbeOutcome>>>,
        servers: Arc<std::sync::Mutex<Vec<ProbeServerEvent>>>,
    }

    impl ProbeProgress for RecordingProgress {
        fn on_server(&self, event: &ProbeServerEvent) {
            self.servers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(event.clone());
        }
        fn on_progress(&self, _tested: usize, _total: usize) {}
        fn on_cancelled(&self) {}
        fn on_finished(&self, outcome: &ProbeOutcome) {
            self.finished
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(outcome.clone());
        }
    }

    #[tokio::test]
    async fn run_current_impl_probes_only_target_without_sorting() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped.clone()).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.auto_reconnect_enabled = true;
            settings.reconnect_instant_on_failed_test = true;
            settings.reconnect_cooldown_seconds = 3600;
            settings_repo::update(&conn, &settings).expect("update settings");
        }

        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.test_timeout_ms = 10;
            settings.ping_url = "http://127.0.0.1:1/generate_204".to_string();
            settings_repo::update(&conn, &settings).expect("update settings");
            profile_repo::set_result(&conn, "current", Some(99), true, Utc::now())
                .expect("seed current");
            profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
                .expect("seed fast");
            profile_repo::sort_all(&conn, &["current".to_string(), "fast".to_string()])
                .expect("seed sort order");
        }
        let _listener = listener;
        let progress = RecordingProgress::default();
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let outcome = run_current_impl(&state, "current", true, rx, &progress)
            .await
            .expect("single current probe");
        assert_eq!(outcome.tested, 1, "outcome tested: {outcome:?}");
        assert_eq!(outcome.sorted, 0);
        let server_events = progress
            .servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(
            server_events
                .iter()
                .all(|event| event.profile_id == "current"),
            "server events: {server_events:?}"
        );
        assert_eq!(server_events.len(), 2, "server events: {server_events:?}");
        assert_eq!(
            server_events.last().map(|event| &event.status),
            Some(&ProbeServerStatus::Failed),
            "server events: {server_events:?}"
        );
        drop(server_events);
        let stopped_flag = stopped.load(Ordering::SeqCst);

        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
        }

        let conn = state.inner.conn.lock().await;
        let rows = profile_repo::list_present_enabled(&conn).expect("list profiles");
        let current = rows
            .iter()
            .find(|profile| profile.id == "current")
            .expect("current profile");
        let fast = rows
            .iter()
            .find(|profile| profile.id == "fast")
            .expect("fast profile");
        assert_eq!(current.sort_index, 10);
        assert_eq!(fast.sort_index, 20);
        assert_ne!(current.latency_ms, Some(99));
        assert_eq!(fast.latency_ms, Some(5));
    }

    #[tokio::test]
    async fn failed_current_server_probe_switches_to_cached_passing_server_without_auto_reconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped.clone()).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.local_proxy_port = i64::from(port);
            settings.system_proxy_enabled = true;
            settings.auto_reconnect_enabled = false;
            settings.reconnect_instant_on_failed_test = true;
            settings.reconnect_cooldown_seconds = 3600;
            settings.test_timeout_ms = 10;
            settings.ping_url = "http://127.0.0.1:1/generate_204".to_string();
            settings_repo::update(&conn, &settings).expect("update settings");
            profile_repo::set_result(&conn, "current", Some(99), true, Utc::now())
                .expect("seed current");
            profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
                .expect("seed fast");
        }
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(Utc::now());
        }
        let _listener = listener;
        let cancel = state.start_probe();
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let outcome = run_current_impl(
            &state,
            "current",
            true,
            cancel,
            &ReconnectProgress::current(state.clone(), settings),
        )
        .await
        .expect("current server probe");
        state.finish_probe();
        assert_eq!(outcome.tested, 1, "outcome: {outcome:?}");

        // The detached switch task races the probe teardown; poll the live
        // runtime instead of sleeping a fixed duration.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let profile_id = state
                .inner
                .runtime
                .lock()
                .await
                .connection
                .profile_id
                .clone();
            if profile_id.as_deref() == Some("fast") {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "current server stayed {profile_id:?} after failed probe; expected switch to fast"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn failed_probe_event_uses_cached_candidates_ignoring_cooldown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(Utc::now());
        }
        let settings = Settings {
            local_proxy_port: i64::from(port),
            system_proxy_enabled: true,
            auto_reconnect_enabled: true,
            reconnect_instant_on_failed_test: true,
            reconnect_cooldown_seconds: 3600,
            ..Settings::default()
        };
        {
            let conn = state.inner.conn.lock().await;
            settings_repo::update(&conn, &settings).expect("update settings");
            profile_repo::set_result(&conn, "current", Some(99), true, Utc::now())
                .expect("seed cached current");
            profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
                .expect("seed cached fast");
        }

        reconnect_on_failed_test(&state, &settings, &failed_event("current"))
            .await
            .expect("instant failover from cached candidates");

        let _listener = listener;
        let runtime = state.inner.runtime.lock().await;
        assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
        assert_eq!(runtime.connection.profile_id.as_deref(), Some("fast"));
    }

    #[tokio::test]
    async fn run_current_impl_failed_probe_sample_persists_without_sorting() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped.clone()).await;
        {
            let mut runtime = state.inner.runtime.lock().await;
            runtime.last_switch = Some(Utc::now());
        }
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.auto_reconnect_enabled = true;
            settings.reconnect_instant_on_failed_test = true;
            settings.reconnect_cooldown_seconds = 3600;
            settings_repo::update(&conn, &settings).expect("update settings");
            profile_repo::set_result(&conn, "fast", Some(5), true, Utc::now())
                .expect("seed cached fast");
        }
        let _listener = listener;
        let progress = RecordingProgress::default();
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let outcome = run_current_impl(&state, "current", true, rx, &progress)
            .await
            .expect("single current probe");
        assert_eq!(outcome.tested, 1, "outcome tested: {outcome:?}");
        assert_eq!(outcome.sorted, 0);
        assert!(!stopped.load(Ordering::SeqCst));

        {
            let runtime = state.inner.runtime.lock().await;
            assert_eq!(runtime.connection.status, ConnectionStatus::Connected);
            assert_eq!(runtime.connection.profile_id.as_deref(), Some("current"));
        }

        let conn = state.inner.conn.lock().await;
        let rows = profile_repo::list_present_enabled(&conn).expect("list profiles");
        let current = rows
            .iter()
            .find(|profile| profile.id == "current")
            .expect("current profile");
        let fast = rows
            .iter()
            .find(|profile| profile.id == "fast")
            .expect("fast profile");
        assert_eq!(current.sort_index, 0);
        assert_eq!(fast.sort_index, 0);
        assert_ne!(current.latency_ms, Some(99));
        assert_eq!(fast.latency_ms, Some(5));
    }

    #[tokio::test]
    async fn run_current_impl_emits_immediate_testing_then_buffered_terminal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.test_timeout_ms = 10;
            settings.ping_url = "http://127.0.0.1:1/generate_204".to_string();
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let _listener = listener;
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let progress = ReconnectProgress::current(state.clone(), settings);
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let outcome = run_current_impl(&state, "current", false, rx, &progress)
            .await
            .expect("single current probe");
        assert_eq!(outcome.tested, 1);

        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 2, "events: {events:?}");
        assert_eq!(server_events[0].1["status"], "testing");
        assert_eq!(server_events[0].1["scope"], "current");
        assert_eq!(server_events[1].1["status"], "failed");
        assert_eq!(server_events[1].1["scope"], "current");
        assert!(!events.iter().any(|(name, _)| name == "probe-finished"));
        assert!(!events.iter().any(|(name, _)| name == "probe-progress"));
    }

    #[tokio::test]
    async fn current_done_terminal_is_buffered_until_persisted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::new(
            conn_with_profiles(),
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let inner = ReconnectProgress::current(state, settings);
        let progress = DeferredPersistProgress {
            inner: &inner,
            deferred: AtomicBool::new(false),
        };
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Testing,
            ..Default::default()
        });
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Done,
            latency_ms: Some(5),
            ..Default::default()
        });
        progress.on_persisted();

        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 1, "events before persisted: {events:?}");
        assert_eq!(server_events[0].1["status"], "testing");

        progress.flush();
        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 2, "events after persisted: {events:?}");
        assert_eq!(server_events[1].1["status"], "done");
        assert_eq!(server_events[1].1["scope"], "current");
        assert_eq!(server_events[1].1["latencyMs"], 5);
        assert!(!events.iter().any(|(name, _)| name == "probe-finished"));
        assert!(!events.iter().any(|(name, _)| name == "probe-progress"));
        assert!(!events.iter().any(|(name, _)| name == "probe-cancelled"));
    }

    #[tokio::test]
    async fn current_cancelled_terminal_is_buffered_without_reconnect() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::new(
            conn_with_profiles(),
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let inner = ReconnectProgress::current(state, settings);
        let progress = DeferredPersistProgress {
            inner: &inner,
            deferred: AtomicBool::new(false),
        };
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Testing,
            ..Default::default()
        });
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Cancelled,
            ..Default::default()
        });
        progress.on_persisted();

        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 1, "events before persisted: {events:?}");
        assert_eq!(server_events[0].1["status"], "testing");

        progress.flush();
        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 2, "events after persisted: {events:?}");
        assert_eq!(server_events[1].1["status"], "cancelled");
        assert_eq!(server_events[1].1["scope"], "current");
        assert!(!events.iter().any(|(name, _)| name == "probe-finished"));
        assert!(!events.iter().any(|(name, _)| name == "probe-progress"));
        assert!(!events.iter().any(|(name, _)| name == "probe-cancelled"));
    }

    #[tokio::test]
    async fn current_cancel_hook_does_not_emit_probe_cancelled() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::new(
            conn_with_profiles(),
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let progress = ReconnectProgress::current(state, settings);
        progress.on_cancelled();

        let events = recorder.events();
        assert!(
            !events.iter().any(|(name, _)| name == "probe-cancelled"),
            "events: {events:?}"
        );
    }

    #[tokio::test]
    async fn current_terminal_is_dropped_when_persistence_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::new(
            conn_with_profiles(),
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        {
            let conn = state.inner.conn.lock().await;
            conn.execute(
                "CREATE TRIGGER fail_profile_persist BEFORE UPDATE ON profiles \
                 BEGIN SELECT RAISE(ABORT, 'persistence failure'); END",
                [],
            )
            .expect("create trigger");
        }
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let progress = ReconnectProgress::current(state.clone(), settings);
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Testing,
            ..Default::default()
        });
        progress.on_server(&ProbeServerEvent {
            profile_id: "current".to_string(),
            status: ProbeServerStatus::Failed,
            ..Default::default()
        });

        let sample = ProbeSample {
            profile_id: "current".to_string(),
            latency_ms: None,
            service_results: Vec::new(),
        };
        let error = {
            let mut conn = state.inner.conn.lock().await;
            persist_probe_samples(
                &mut conn,
                &[sample],
                &progress,
                PersistOptions {
                    sort: false,
                    cancelled: false,
                },
            )
            .expect_err("persistence failure")
        };
        assert!(matches!(error, crate::probe::cycle::ProbeError::Storage(_)));

        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 1, "events: {events:?}");
        assert_eq!(server_events[0].1["status"], "testing");
        assert_eq!(server_events[0].1["scope"], "current");
        assert!(!events.iter().any(|(name, _)| name == "probe-finished"));
        assert!(!events.iter().any(|(name, _)| name == "probe-progress"));
        assert!(!events.iter().any(|(name, _)| name == "probe-cancelled"));
    }

    struct DeferredPersistProgress<'a> {
        inner: &'a dyn ProbeProgress,
        deferred: AtomicBool,
    }

    impl DeferredPersistProgress<'_> {
        fn flush(&self) {
            if self.deferred.swap(false, Ordering::SeqCst) {
                self.inner.on_persisted();
            }
        }
    }

    impl ProbeProgress for DeferredPersistProgress<'_> {
        fn on_server(&self, event: &ProbeServerEvent) {
            self.inner.on_server(event);
        }
        fn on_progress(&self, tested: usize, total: usize) {
            self.inner.on_progress(tested, total);
        }
        fn on_cancelled(&self) {
            self.inner.on_cancelled();
        }
        fn on_persisted(&self) {
            self.deferred.store(true, Ordering::SeqCst);
        }
        fn on_finished(&self, outcome: &ProbeOutcome) {
            self.inner.on_finished(outcome);
        }
    }

    #[tokio::test]
    async fn current_reconnect_progress_buffers_terminal_event_until_persisted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let stopped = Arc::new(AtomicBool::new(false));
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: stopped.clone(),
            }),
        );
        prepare_connected(&state, "current", port, stopped).await;
        {
            let conn = state.inner.conn.lock().await;
            let mut settings = settings_repo::get(&conn).expect("settings");
            settings.test_timeout_ms = 10;
            settings.ping_url = "http://127.0.0.1:1/generate_204".to_string();
            settings_repo::update(&conn, &settings).expect("update settings");
        }
        let _listener = listener;
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let settings = {
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn).expect("settings")
        };
        let inner = ReconnectProgress::current(state.clone(), settings);
        let progress = DeferredPersistProgress {
            inner: &inner,
            deferred: AtomicBool::new(false),
        };
        let (_tx, rx) = tokio::sync::watch::channel(false);
        let outcome = run_current_impl(&state, "current", false, rx, &progress)
            .await
            .expect("single current probe");
        assert_eq!(outcome.tested, 1);

        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 1, "events before persisted: {events:?}");
        assert_eq!(server_events[0].1["status"], "testing");
        assert_eq!(server_events[0].1["scope"], "current");

        progress.flush();
        let events = recorder.events();
        let server_events: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == "probe-server")
            .collect();
        assert_eq!(server_events.len(), 2, "events after persisted: {events:?}");
        assert_eq!(server_events[1].1["status"], "failed");
        assert_eq!(server_events[1].1["scope"], "current");
        assert!(!events.iter().any(|(name, _)| name == "probe-finished"));
        assert!(!events.iter().any(|(name, _)| name == "probe-progress"));
    }

    #[tokio::test]
    async fn run_current_impl_skips_absent_profile_without_server_event() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = conn_with_profiles();
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let progress = RecordingProgress::default();
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let outcome = run_current_impl(&state, "missing", false, rx, &progress)
            .await
            .expect("skip absent profile");
        assert_eq!(outcome.tested, 0);
        assert!(
            progress
                .servers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
        );
        assert_eq!(
            progress
                .finished
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len(),
            1,
            "absent profile uses the existing error terminal path"
        );
    }

    #[tokio::test]
    async fn run_current_impl_emits_one_terminal_event_on_input_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = Connection::open_in_memory().expect("open in-memory db");
        // No schema: `settings_repo::get` fails before any core starts.
        let state = AppState::new(
            conn,
            dir.path().to_path_buf(),
            Box::new(InMemoryProxy::new(PreviousProxy::Direct)),
            Box::new(FakeLauncher {
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        );
        let recorder = Arc::new(crate::state::RecordingEventSink::new());
        crate::state::set_event_sink(recorder.clone());
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let error = run_current_impl(&state, "current", false, rx, &crate::probe::cycle::TauriProgress)
            .await
            .expect_err("input error from current probe");
        assert!(matches!(error, CommandError::Storage));
        let events = recorder.events();
        assert!(
            !events.iter().any(|(name, _)| name == "probe-server"),
            "events: {events:?}"
        );
        assert!(
            !events.iter().any(|(name, _)| name == "probe-progress"),
            "events: {events:?}"
        );
        assert!(
            !events.iter().any(|(name, _)| name == "probe-cancelled"),
            "events: {events:?}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|(name, _)| name == "probe-finished")
                .count(),
            1,
            "events: {events:?}"
        );
    }
}
