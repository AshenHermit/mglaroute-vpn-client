//! Scheduler gates for auto-refetch and auto-test ticks.

use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use tokio::time::Instant;

use crate::storage::models::{Settings, Subscription};

/// Eligibility gate for one subscription on a periodic refetch tick.
/// A subscription never fetched is eligible when both flags permit it.
pub fn should_refetch(sub: &Subscription, now: DateTime<Utc>, enabled: bool) -> bool {
    if !enabled || sub.auto_refetch_minutes <= 0 {
        return false;
    }
    match sub.last_fetched_at {
        Some(last_fetched_at) => {
            now.signed_duration_since(last_fetched_at)
                >= Duration::minutes(sub.auto_refetch_minutes)
        }
        None => true,
    }
}

/// One-minute polling cadence of the auto-test loop. The user-facing interval
/// is enforced by [`should_auto_test`], so 15 minutes means 15 once-per-minute
/// checks, never a test every minute.
pub const AUTO_TEST_TICK: StdDuration = StdDuration::from_secs(60);

/// One-second polling cadence of the periodic current-server test loop. The
/// user-facing interval is enforced by [`should_test_current_server`].
pub const CURRENT_SERVER_TEST_TICK: StdDuration = StdDuration::from_secs(1);

/// Eligibility gate for one current-server test tick.
pub fn should_test_current_server(
    settings: &Settings,
    connected: bool,
    proxy_on: bool,
    last_started: Option<Instant>,
    now: Instant,
) -> bool {
    if !settings.test_current_server_enabled || !connected || !proxy_on {
        return false;
    }
    match last_started {
        None => true,
        Some(last) => {
            let seconds = settings.test_current_server_interval_seconds.clamp(1, 86_400);
            let interval = StdDuration::from_secs(seconds as u64);
            now.checked_duration_since(last)
                .map(|elapsed| elapsed >= interval)
                .unwrap_or(false)
        }
    }
}

/// Eligibility gate for one auto-test tick. The first eligible tick starts a
/// cycle immediately; afterwards a cycle starts only after the full configured
/// interval has elapsed. A zero/negative stored interval means "every tick"
/// (15 minutes is the normal default in storage).
pub fn should_auto_test(settings: &Settings, last_started: Option<Instant>, now: Instant) -> bool {
    if !settings.auto_test_enabled {
        return false;
    }
    match last_started {
        None => true,
        Some(last) => {
            let interval = StdDuration::from_secs(settings.test_interval_minutes.max(0) as u64 * 60);
            now.checked_duration_since(last)
                .map(|elapsed| elapsed >= interval)
                .unwrap_or(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-11-25T00:00:00.000Z";

    fn auto_test_settings(enabled: bool, interval_minutes: i64) -> Settings {
        Settings {
            auto_test_enabled: enabled,
            test_interval_minutes: interval_minutes,
            ..Default::default()
        }
    }

    fn current_server_settings(enabled: bool, interval_seconds: i64) -> Settings {
        Settings {
            test_current_server_enabled: enabled,
            test_current_server_interval_seconds: interval_seconds,
            ..Default::default()
        }
    }

    fn utc(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("parse timestamp")
            .with_timezone(&Utc)
    }

    fn subscription(interval_minutes: i64, last_fetched_at: Option<DateTime<Utc>>) -> Subscription {
        Subscription {
            id: "sub-1".to_string(),
            name: "test".to_string(),
            url: "https://example.test/sub".to_string(),
            enabled: true,
            auto_refetch_minutes: interval_minutes,
            last_fetched_at,
            ..Default::default()
        }
    }

    #[test]
    fn refetch_gate_requires_both_flags() {
        let now = utc(NOW);
        let ten_minutes_ago = now - Duration::minutes(10);
        let fourteen_minutes_ago = now - Duration::minutes(14);
        let fifteen_minutes_ago = now - Duration::minutes(15);

        assert!(!should_refetch(
            &subscription(15, Some(ten_minutes_ago)),
            now,
            false
        ));
        assert!(!should_refetch(
            &subscription(0, Some(ten_minutes_ago)),
            now,
            true
        ));
        assert!(!should_refetch(
            &subscription(15, Some(fourteen_minutes_ago)),
            now,
            true
        ));
        assert!(should_refetch(
            &subscription(15, Some(fifteen_minutes_ago)),
            now,
            true
        ));
        assert!(should_refetch(&subscription(15, None), now, true));
    }

    #[test]
    fn auto_test_gate_waits_for_the_configured_interval() {
        let now = Instant::now();
        let settings = auto_test_settings(true, 15);

        assert!(should_auto_test(&settings, None, now));
        assert!(!should_auto_test(
            &settings,
            Some(now - StdDuration::from_secs(14 * 60)),
            now
        ));
        assert!(should_auto_test(
            &settings,
            Some(now - StdDuration::from_secs(15 * 60)),
            now
        ));
        assert!(should_auto_test(
            &auto_test_settings(true, 0),
            Some(now - StdDuration::from_secs(16 * 60)),
            now
        ));
        assert!(!should_auto_test(
            &auto_test_settings(false, 15),
            None,
            now
        ));
    }

    #[test]
    fn current_server_test_gate_requires_connected_and_proxy() {
        let now = Instant::now();
        let settings = current_server_settings(true, 30);
        assert!(should_test_current_server(&settings, true, true, None, now));
        assert!(!should_test_current_server(&settings, false, true, None, now));
        assert!(!should_test_current_server(&settings, true, false, None, now));
        assert!(!should_test_current_server(
            &current_server_settings(false, 30),
            true,
            true,
            None,
            now
        ));
    }

    #[test]
    fn current_server_test_gate_waits_for_the_configured_interval() {
        let now = Instant::now();
        let settings = current_server_settings(true, 30);
        assert!(!should_test_current_server(
            &settings,
            true,
            true,
            Some(now - StdDuration::from_secs(29)),
            now
        ));
        assert!(should_test_current_server(
            &settings,
            true,
            true,
            Some(now - StdDuration::from_secs(30)),
            now
        ));
        assert!(should_test_current_server(
            &current_server_settings(true, 0),
            true,
            true,
            Some(now - StdDuration::from_secs(1)),
            now
        ));
    }
}
