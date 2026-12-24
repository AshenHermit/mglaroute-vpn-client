//! Reconnect decision loop and independent scheduler loops.
//! Reads persisted samples only; never starts a probe or disconnects.

use chrono::{DateTime, Utc};
use std::time::Duration as StdDuration;

use tokio::time::{Instant, MissedTickBehavior};

use crate::commands::connection::{connect_impl, select_connect_profile};
use crate::commands::probe::ReconnectProgress;
use crate::commands::shared::emit_connection;
use crate::probe::scheduler::{
    should_auto_test, should_test_current_server, AUTO_TEST_TICK, CURRENT_SERVER_TEST_TICK,
};
use crate::reconnect::{decide_reconnect, manual_pin_blocks_switch, ReconnectDecision};
use crate::storage::models::Settings;
use crate::storage::repos::{profile_repo, settings_repo};

use super::{probe, AppState, CommandError, ConnectionStatus};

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
///
/// Uses the independent current-probe domain (`current_probe_permit` /
/// `start_current_probe` / `finish_current_probe`), so it runs even while the
/// mass cycle holds `probe_permit`. A second current tick while one is already
/// running skips: the guard is busy, no new core is spawned.
pub(crate) async fn current_server_test_tick(
    state: &AppState,
    schedule: &mut CurrentServerSchedule,
) -> bool {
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
    // Hold the guard across the whole probe: updater shutdown waits on this
    // domain, so dropping it before the await would let install proceed while a
    // temporary core is still in flight.
    let Ok(_current_permit) = state.current_probe_permit() else {
        crate::logging::debug_code("current_server_test", "current_probe_busy");
        return false;
    };
    let cancel = state.start_current_probe();
    schedule.last_started = Some(Instant::now());
    if let Err(error) = probe::run_current_impl(
        state,
        &profile_id,
        true,
        cancel,
        &ReconnectProgress::current(state.clone(), settings),
    )
    .await
    {
        crate::logging::debug_error("current_server_test", &error);
        crate::logging::warn_code("current_server_test", crate::logging::error_code(&error));
    }
    state.finish_current_probe();
    true
}

/// Periodic probe of the single connected server. Ticks once a second; the
/// user-facing `test_current_server_interval_seconds` gate owns when a run
/// starts. Owns the current-probe domain permit, independent of the mass cycle
/// (`probe_permit`), so it runs in parallel with the auto-test cycle and a
/// manual Run test. When the connected server drops or the feature is disabled
/// while a run is in flight, its cancel watch is flipped so the core stops.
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
    reconnect_target_with_pin(
        current_id,
        current_status,
        last_switch,
        settings,
        reconnect_candidates,
        now,
        None,
    )
}

/// Like [`reconnect_target`], but honors the session-only manual pin. The pin
/// suppresses only ordinary latency-based switches; failed/absent servers are
/// still eligible for failover through the other reconnect paths.
pub(crate) fn reconnect_target_with_pin(
    current_id: Option<&str>,
    current_status: ConnectionStatus,
    last_switch: Option<DateTime<Utc>>,
    settings: &Settings,
    reconnect_candidates: &[(String, u64, bool)],
    now: DateTime<Utc>,
    manual_profile_id: Option<&str>,
) -> Option<String> {
    if current_status != ConnectionStatus::Connected {
        return None;
    }
    if manual_pin_blocks_switch(current_id, manual_profile_id, reconnect_candidates) {
        return None;
    }
    match decide_reconnect(current_id, reconnect_candidates, settings, now, last_switch) {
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
    let manual_profile_id = state.manual_profile_id();
    let cycle_target = reconnect_target_with_pin(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
        manual_profile_id.as_deref(),
    );
    // Absent-server recovery is independent of probe cycles: when the connected
    // profile is no longer present+enabled (refetch marked it absent, or its
    // subscription was disabled or deleted) the tick picks the best persisted
    // replacement. Bypasses cooldown and never records `last_switch`.
    let missing_target = if current_status == ConnectionStatus::Connected {
        let conn = state.inner.conn.lock().await;
        match probe::best_persisted_missing_target(&conn, current_id.as_deref()) {
            Ok(target) => target,
            Err(_) => {
                // rusqlite messages can echo inputs; log a stable code only.
                crate::logging::warn_code("reconnect_loop", CommandError::Storage.code());
                return false;
            }
        }
    } else {
        None
    };
    if cycle_target.is_none() && missing_target.is_none() {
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
    // Recompute after the permit so a user-initiated Connect or a concurrent
    // probe switch is never overwritten. A still-valid cycle target keeps its
    // `last_switch` contract; the absent-server target is revalidated as
    // present+enabled and skips the cooldown write.
    let manual_profile_id = state.manual_profile_id();
    let cycle_target = reconnect_target_with_pin(
        current_id.as_deref(),
        current_status,
        last_switch,
        &settings,
        &reconnect_candidates,
        Utc::now(),
        manual_profile_id.as_deref(),
    );
    let missing_target = if cycle_target.is_none() {
        let conn = state.inner.conn.lock().await;
        match probe::best_persisted_missing_target(&conn, current_id.as_deref()) {
            Ok(target) => target,
            Err(_) => return false,
        }
    } else {
        None
    };
    let absent_recovery = cycle_target.is_none() && missing_target.is_some();
    let Some(profile_id) = cycle_target.or(missing_target) else {
        return false;
    };
    if absent_recovery {
        // Re-validate at switch time: a refetch may have changed the list while
        // this tick was waiting for the permit.
        let conn = state.inner.conn.lock().await;
        let eligible = match profile_repo::list_present_enabled(&conn) {
            Ok(profiles) => profiles.iter().any(|profile| profile.id == profile_id),
            Err(_) => return false,
        };
        if !eligible {
            return false;
        }
    }
    if let Err(error) = connect_impl(state, Some(profile_id)).await {
        crate::logging::debug_error("reconnect_loop", &error);
        crate::logging::warn_code("reconnect_loop", crate::logging::error_code(&error));
        return false;
    }
    if absent_recovery {
        // No cooldown write: recovery from a vanished server is not periodic
        // reconnection (matches `switch_if_current_missing`).
        return true;
    }
    let mut runtime = state.inner.runtime.lock().await;
    runtime.last_switch = Some(Utc::now());
    true
}

/// One recovery tick for an unexpectedly stopped connection. Returns `true`
/// when a recovery attempt succeeded. Gated on desired-on plus
/// `reconnect_instant_on_failed_test`, `Faulted`/`Disconnected` status, the
/// backoff deadline, a non-blocking connection permit, and a matching
/// generation. Emits `Reconnecting` only immediately before an attempt with
/// a validated target, then calls `connect_impl` (never `disconnect_impl`,
/// never a probe core). Success resets backoff; failure keeps the fault
/// state and grows the bounded delay.
pub(crate) async fn recovery_tick(state: &AppState, generation: u64) -> bool {
    if !state.desired_connected() {
        return false;
    }
    if state.recovery_generation() != generation {
        return false;
    }
    let settings = {
        let conn = state.inner.conn.lock().await;
        match settings_repo::get(&conn) {
            Ok(settings) => settings,
            Err(_) => {
                crate::logging::warn_code("recovery_loop", CommandError::Storage.code());
                return false;
            }
        }
    };
    if !settings.reconnect_instant_on_failed_test {
        return false;
    }
    let status = {
        let runtime = state.inner.runtime.lock().await;
        runtime.connection.status
    };
    if status != ConnectionStatus::Faulted && status != ConnectionStatus::Disconnected {
        return false;
    }
    if !state.recovery_due() {
        return false;
    }
    let Some(_permit) = state.try_connection_permit() else {
        // Stable code only: never log the candidate target or profile id.
        crate::logging::debug_code(
            "recovery_loop",
            CommandError::ConnectionBusy.code(),
        );
        return false;
    };
    // Revalidate after permit + generation: a manual Disconnect bumps the
    // generation and clears desired-on, so a stale tick must not proceed.
    if !state.desired_connected() || state.recovery_generation() != generation {
        return false;
    }
    let (profile_id, current_status) = {
        let runtime = state.inner.runtime.lock().await;
        (
            runtime.connection.profile_id.clone(),
            runtime.connection.status,
        )
    };
    if current_status != ConnectionStatus::Faulted
        && current_status != ConnectionStatus::Disconnected
    {
        return false;
    }
    // Prefer the previously connected profile when still present+enabled;
    // otherwise fall back to normal connect selection. Revalidation happens
    // against live present+enabled rows, so absent/disabled targets skip.
    let target = {
        let conn = state.inner.conn.lock().await;
        let preferred = state
            .manual_profile_id()
            .or_else(|| profile_id.clone())
            .and_then(|id| {
                select_connect_profile(&conn, Some(id))
                    .ok()
                    .flatten()
                    .map(|profile| profile.id)
            });
        if let Some(id) = preferred {
            Some(id)
        } else {
            match select_connect_profile(&conn, None) {
                Ok(profile) => profile.map(|profile| profile.id),
                Err(_) => {
                    // rusqlite messages can echo inputs; stable code only.
                    crate::logging::warn_code(
                        "recovery_loop",
                        CommandError::Storage.code(),
                    );
                    None
                }
            }
        }
    };
    let Some(target) = target else {
        crate::logging::debug_code(
            "recovery_loop",
            CommandError::NotFound.code(),
        );
        return false;
    };
    // Revalidate the chosen id is still present+enabled right before emit.
    let eligible = {
        let conn = state.inner.conn.lock().await;
        match profile_repo::list_present_enabled(&conn) {
            Ok(profiles) => profiles.iter().any(|profile| profile.id == target),
            Err(_) => {
                crate::logging::warn_code(
                    "recovery_loop",
                    CommandError::Storage.code(),
                );
                false
            }
        }
    };
    if !eligible {
        crate::logging::debug_code(
            "recovery_loop",
            CommandError::NotFound.code(),
        );
        return false;
    }
    if !state.desired_connected() || state.recovery_generation() != generation {
        return false;
    }
    {
        let mut runtime = state.inner.runtime.lock().await;
        runtime.connection.status = ConnectionStatus::Reconnecting;
        runtime.connection.profile_id = Some(target.clone());
        emit_connection(&runtime.connection);
    }
    match connect_impl(state, Some(target)).await {
        Ok(_) => {
            state.reset_recovery_backoff();
            true
        }
        Err(error) => {
            state.record_recovery_failure();
            // Early connect_impl errors propagate without mark_faulted, so the
            // status can still be Reconnecting and the next tick would gate
            // forever. Restore the pre-attempt retryable status (and emit)
            // only when connect_impl left it as Reconnecting; never override
            // a status it already changed (Faulted/Disconnected/Connected).
            {
                let mut runtime = state.inner.runtime.lock().await;
                if runtime.connection.status == ConnectionStatus::Reconnecting {
                    runtime.connection.status = current_status;
                    runtime.connection.profile_id = profile_id.clone();
                    emit_connection(&runtime.connection);
                }
            }
            crate::logging::debug_error("recovery_loop", &error);
            crate::logging::warn_code("recovery_loop", crate::logging::error_code(&error));
            false
        }
    }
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
        let _ = recovery_tick(&state, state.recovery_generation()).await;
    }
}

/// Cadence of the shade-action poll. Notification taps are user-paced, so
/// 1 s is invisible and costs one cheap plugin call per second.
pub const SHADE_ACTION_TICK: StdDuration = StdDuration::from_secs(1);

/// Poll the take_notification_action plugin command and run each shade
/// action through the same code paths the UI uses. On desktop the backend
/// always returns None, so this loop is a no-op. The loop only starts on
/// mobile (spawned from lib.rs under cfg(mobile)).
#[cfg(mobile)]
pub async fn shade_action_loop(state: AppState, app: tauri::AppHandle) {
    let mut ticker = tokio::time::interval(SHADE_ACTION_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let Some(action) = state.inner.vpn.take_notification_action() else {
            continue;
        };
        if action == crate::platform::vpn::mobile::SHADE_ACTION_STOP {
            break;
        }
        if action == crate::platform::vpn::mobile::SHADE_ACTION_TOGGLE {
            if let Err(error) = shade_toggle(&state).await {
                crate::logging::warn_code("shade_toggle", crate::logging::error_code(&error));
            }
            continue;
        }
        crate::logging::warn_code("shade_action", "unknown_action");
    }
    shade_stop(&state, app).await;
}

/// Toggle VPN from the shade: connected -> disconnect (desired-on cleared
/// before teardown, exactly like the UI command); otherwise connect with
/// the same selection the UI connect path uses (explicit last selection
/// first, then best passing persisted candidate — `connect_impl` with
/// `None` performs that selection). A busy slot or a failed connect leaves
/// state untouched; the caller logs the safe code.
async fn shade_toggle(state: &AppState) -> Result<(), CommandError> {
    let connected = {
        let runtime = state.inner.runtime.lock().await;
        matches!(
            runtime.connection.status,
            ConnectionStatus::Connected | ConnectionStatus::Reconnecting
        )
    };
    let _permit = state.connection_permit()?;
    if connected {
        state.set_desired_connected(false);
        crate::commands::connection::disconnect_impl(state).await?;
    } else {
        let result = connect_impl(state, None).await;
        if result.is_ok() {
            state.set_desired_connected(true);
        }
        result?;
    }
    Ok(())
}

/// Stop from the shade: claim the one-shot shutdown gate (a second tap is
/// a no-op), run the shared terminal cleanup (desired-on cleared, core
/// stopped, TUN closed, temp config removed), then exit the process. The
/// foreground service dies with the process, so the notification goes away
/// with it.
#[cfg(mobile)]
async fn shade_stop(state: &AppState, app: tauri::AppHandle) {
    if !crate::lifecycle::begin_shutdown() {
        return;
    }
    crate::lifecycle::cleanup(state, None).await;
    let _ = state.inner.vpn.stop();
    crate::lifecycle::begin_mobile_exit();
    app.exit(0);
}

#[cfg(all(test, mobile))]
mod tests {
    #[test]
    fn shade_stop_source_permits_exit_before_app_exit() {
        let source = include_str!("reconnect.rs");
        let body = source
            .split("async fn shade_stop(")
            .nth(1)
            .expect("shade_stop must exist");
        let latch = body
            .find("begin_mobile_exit()")
            .expect("shade_stop must permit mobile exit");
        let exit = body.find("app.exit(0)").expect("shade_stop must exit");
        assert!(latch < exit);
    }
}
