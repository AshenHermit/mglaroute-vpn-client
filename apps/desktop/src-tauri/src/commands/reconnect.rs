//! Reconnect decision loop and independent scheduler loops.
//! Reads persisted samples only; never starts a probe or disconnects.

use std::time::Duration as StdDuration;
use chrono::{DateTime, Utc};

use tokio::time::{Instant, MissedTickBehavior};

use crate::commands::connection::connect_impl;
use crate::commands::probe::ReconnectProgress;
use crate::probe::scheduler::{
    should_auto_test, should_test_current_server, AUTO_TEST_TICK, CURRENT_SERVER_TEST_TICK,
};
use crate::reconnect::{decide_reconnect, ReconnectDecision};
use crate::storage::models::Settings;
use crate::storage::repos::settings_repo;

use super::{
     probe, AppState, CommandError, ConnectionStatus,
};

/// Decision cadence for the independent reconnect loop. Deliberately much
/// shorter than the probe cadence: this loop only re-evaluates persisted
/// samples and never starts a probe or a disconnect.
pub const RECONNECT_TICK: StdDuration = StdDuration::from_secs(1);

/// Periodic auto-test loop. Ticks once a minute, but the user-facing
/// `test_interval_minutes` gate owns when a cycle starts. An overdue cycle
/// cancels the previous one through `start_probe()` so a stale stop cannot land
/// in the next cycle; `probe::run_impl` owns the reconnect decision and records
/// the switch timestamp.
pub async fn auto_test_loop(state: AppState) {
    let mut ticker = tokio::time::interval(AUTO_TEST_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    let mut last_started: Option<Instant> = None;
    loop {
        ticker.tick().await;
        let Ok(settings) = ({
            let conn = state.inner.conn.lock().await;
            settings_repo::get(&conn)
        }) else {
            continue;
        };
        if !should_auto_test(&settings, last_started, Instant::now()) {
            continue;
        }
        if state.probe_permit().is_err() {
            // Manual Run test or another cycle owns the domain. Ownership stays
            // with its starter; the next scheduled tick can try again.
            continue;
        }
        // start_probe resets the cancel flag under the same lock as probe_cancel,
        // so a stale stop cannot land in the freshly started cycle.
        let cancel = state.start_probe();
        last_started = Some(Instant::now());
        if let Err(error) = probe::run_impl(
            &state,
            true,
            cancel,
            &ReconnectProgress::new(state.clone(), settings),
        )
        .await
        {
            crate::logging::debug_error("auto_test", &error);
            crate::logging::warn_code("auto_test", crate::logging::error_code(&error));
        }
        state.finish_probe();
    }
}

#[derive(Default)]
pub(crate) struct CurrentServerSchedule {
    pub(crate) last_started: Option<Instant>,
    generation: u64,
}

/// One tick of the periodic current-server test. Returns `true` when a probe
/// was started. Gating failures leave `last_started` untouched so the next tick
/// can start immediately once the conditions are met again. A settings update
/// that enables the feature bumps the generation and clears the old timestamp.
pub(crate) async fn current_server_test_tick(state: &AppState, schedule: &mut CurrentServerSchedule) -> bool {
    let generation = state.current_server_schedule_generation();
    if schedule.generation != generation {
        schedule.last_started = None;
        schedule.generation = generation;
    }
    let settings = {
        let conn = state.inner.conn.lock().await;
        let Ok(settings) = settings_repo::get(&conn) else {
            return false;
        };
        settings
    };
    let (connected, profile_id) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.status == ConnectionStatus::Connected,
            runtime.connection.profile_id.clone(),
        )
    };
    if !should_test_current_server(
        &settings,
        connected,
        settings.system_proxy_enabled,
        schedule.last_started,
        Instant::now(),
    ) {
        return false;
    }
    let Some(profile_id) = profile_id else {
        return false;
    };
    if state.probe_permit().is_err() {
        return false;
    }
    let cancel = state.start_probe();
    schedule.last_started = Some(Instant::now());
    if let Err(error) = probe::run_current_impl(
        state,
        &profile_id,
        true,
        cancel,
        &ReconnectProgress::new(state.clone(), settings),
    )
    .await
    {
        crate::logging::debug_error("current_server_test", &error);
        crate::logging::warn_code(
            "current_server_test",
            crate::logging::error_code(&error),
        );
    }
    state.finish_probe();
    true
}

/// Periodic probe of the single connected server. Ticks once a second; the
/// user-facing `test_current_server_interval_seconds` gate owns when a run
/// starts. Shares the probe permit with manual and mass auto-tests.
pub async fn current_server_test_loop(state: AppState) {
    let mut ticker = tokio::time::interval(CURRENT_SERVER_TEST_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    let mut schedule = CurrentServerSchedule::default();
    loop {
        ticker.tick().await;
        current_server_test_tick(&state, &mut schedule).await;
    }
}

/// Resolve a reconnect target from one runtime snapshot. Called both before
/// taking the connection permit (cheap early exit) and again after it (to
/// re-check cooldown against a possible concurrent switch).
pub(crate) fn reconnect_target(
    current_id: Option<&str>,
    current_status: ConnectionStatus,
    last_switch: Option<DateTime<Utc>>,
    settings: &Settings,
    reconnect_candidates: &[(String, u64, bool)],
    now: DateTime<Utc>,
) -> Option<String> {
    if current_status != ConnectionStatus::Connected {
        return None;
    }
    match decide_reconnect(
        current_id,
        reconnect_candidates,
        settings,
        now,
        last_switch,
    ) {
        ReconnectDecision::Switch { profile_id } => Some(profile_id),
        ReconnectDecision::None => None,
    }
}

/// One reconnect tick. Returns `true` only when a switch was started. Kept
/// separate from the timer so the gate and timestamp behaviour can be tested
/// deterministically. No probe or disconnect path is used.
pub(crate) async fn reconnect_tick(state: &AppState) -> bool {
    let settings = {
        let conn = state.inner.conn.lock().await;
        match settings_repo::get(&conn) {
            Ok(settings) => settings,
            Err(_) => {
                // rusqlite messages can echo inputs; log a stable code only.
                crate::logging::warn_code("reconnect_loop", CommandError::Storage.code());
                return false;
            }
        }
    };
    if !settings.auto_reconnect_enabled {
        return false;
    }

    let (current_id, current_status, last_switch) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
            runtime.last_switch,
        )
    };

    // Only servers passing the current probe cycle are eligible. Outside a
    // cycle the pool is empty, so persisted results from an older run cannot
    // move the connection.
    let reconnect_candidates = state.fresh_reconnect_candidates();
    if reconnect_target(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
    )
    .is_none()
    {
        return false;
    }

    // Re-read before the permit: another switch may have completed while this
    // tick read the DB, and a probe cycle can persist new samples at any time.
    let Some(_permit) = state.try_connection_permit() else {
        return false;
    };
    let (current_id, current_status, last_switch) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
            runtime.last_switch,
        )
    };
    let Some(profile_id) = reconnect_target(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
    ) else {
        return false;
    };
    if let Err(error) = connect_impl(state, Some(profile_id)).await {
        crate::logging::debug_error("reconnect_loop", &error);
        crate::logging::warn_code("reconnect_loop", crate::logging::error_code(&error));
        return false;
    }
    let mut runtime = state.inner.runtime.lock().await;
    runtime.last_switch = Some(Utc::now());
    true
}

/// Independent one-second reconnect decision loop. Re-evaluates persisted
/// candidates against the current connection and cooldown; it never probes,
/// never disconnects, and only switches while auto-reconnect is enabled and a
/// passing candidate exists. A busy connection slot skips the tick rather than
/// stealing the permit from a manual command.
pub async fn reconnect_loop(state: AppState) {
    let mut ticker = tokio::time::interval(RECONNECT_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let _ = reconnect_tick(&state).await;
    }
}

