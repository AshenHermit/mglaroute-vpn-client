pub mod models;
pub mod repos;
pub mod routing_repo;

use rusqlite::{Connection, Result};

// Historical migration defaults are intentionally frozen compatibility fallbacks:
// changing them would alter behavior for existing databases. defaults.json is
// authoritative; runtime rows get explicit values from Settings::default().
pub fn migrate(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == 1 {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN test_concurrency INTEGER NOT NULL DEFAULT 10;
             PRAGMA user_version = 2;",
        )?;
    }
    let has_settings_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'settings')",
        [],
        |row| row.get(0),
    )?;
    let has_instant_failover = if has_settings_table {
        let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "reconnect_instant_on_failed_test" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_settings_table && !has_instant_failover {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if version < 3 {
        tx.execute_batch("PRAGMA user_version = 3;")?;
    }
    let has_current_server_test = if has_settings_table {
        let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "test_current_server_interval_seconds" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_settings_table && !has_current_server_test {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN test_current_server_enabled INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE settings ADD COLUMN test_current_server_interval_seconds INTEGER NOT NULL DEFAULT 30;",
        )?;
    }
    if version < 4 {
        tx.execute_batch("PRAGMA user_version = 4;")?;
    }
    let has_service_body_bytes = if has_settings_table {
        let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "service_probe_body_bytes" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_settings_table && !has_service_body_bytes {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768;",
        )?;
    }
    if version < 5 {
        tx.execute_batch("PRAGMA user_version = 5;")?;
    }
    let has_service_results_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'profile_service_results')",
        [],
        |row| row.get(0),
    )?;
    if has_service_results_table {
        let mut stmt = tx.prepare("PRAGMA table_info(profile_service_results)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = 0usize;
        for name in columns {
            match name?.as_str() {
                "latency_ms" | "failure_code" | "message" => found += 1,
                _ => {}
            }
        }
        drop(stmt);
        if found < 3 {
            tx.execute_batch(
                "ALTER TABLE profile_service_results ADD COLUMN latency_ms INTEGER;
                 ALTER TABLE profile_service_results ADD COLUMN failure_code TEXT;
                 ALTER TABLE profile_service_results ADD COLUMN message TEXT;",
            )?;
        }
    }
    let has_success_status_codes = if has_settings_table {
        let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "service_success_status_codes" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_settings_table && !has_success_status_codes {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN service_success_status_codes TEXT NOT NULL DEFAULT '';",
        )?;
    }
    let has_service_deep_probe = if has_settings_table {
        let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "service_probe_deep_enabled" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_settings_table && !has_service_deep_probe {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1;",
        )?;
    }
    tx.execute_batch("PRAGMA user_version = 8;")?;
    let has_routing_profiles_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'routing_profiles')",
        [],
        |row| row.get(0),
    )?;
    let has_profile_enabled = if has_routing_profiles_table {
        let mut stmt = tx.prepare("PRAGMA table_info(routing_profiles)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "enabled" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_routing_profiles_table && has_profile_enabled {
        // Profile-level `enabled` is gone; activation alone selects the profile.
        // The old table is renamed away first (not dropped) so `routing_rules`'
        // ON DELETE CASCADE never fires; rules are re-pointed and both tables are
        // rebuilt in one transaction.
        tx.execute_batch(
            "PRAGMA defer_foreign_keys = ON;
             ALTER TABLE routing_profiles RENAME TO routing_profiles_v8;
             CREATE TABLE routing_profiles (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL UNIQUE,
               is_active INTEGER NOT NULL DEFAULT 0,
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             INSERT INTO routing_profiles (id, name, is_active, sort, created_at, updated_at)
               SELECT id, name, is_active, sort, created_at, updated_at FROM routing_profiles_v8;
             CREATE TABLE routing_rules_v9 (
               id TEXT PRIMARY KEY,
               profile_id TEXT NOT NULL REFERENCES routing_profiles(id) ON DELETE CASCADE,
               remark TEXT NOT NULL DEFAULT '',
               enabled INTEGER NOT NULL DEFAULT 1,
               outbound TEXT NOT NULL CHECK (outbound IN ('proxy','direct','block')),
               domains TEXT NOT NULL DEFAULT '[]',
               ips TEXT NOT NULL DEFAULT '[]',
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             INSERT INTO routing_rules_v9
               (id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at)
               SELECT id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at
               FROM routing_rules;
             DROP TABLE routing_rules;
             ALTER TABLE routing_rules_v9 RENAME TO routing_rules;
             DROP TABLE routing_profiles_v8;
             DROP INDEX IF EXISTS idx_routing_profiles_active;
             CREATE INDEX IF NOT EXISTS idx_routing_profiles_active ON routing_profiles(is_active);
             CREATE INDEX IF NOT EXISTS idx_routing_rules_profile_sort ON routing_rules(profile_id, sort, id);",
        )?;
    }
    tx.execute_batch("PRAGMA user_version = 9;")?;
    let has_catch_all = if has_routing_profiles_table {
        let mut stmt = tx.prepare("PRAGMA table_info(routing_profiles)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in columns {
            if name? == "catch_all_outbound" {
                found = true;
                break;
            }
        }
        found
    } else {
        false
    };
    if has_routing_profiles_table && !has_catch_all {
        tx.execute_batch(
            "ALTER TABLE routing_profiles ADD COLUMN catch_all_outbound TEXT NOT NULL DEFAULT 'proxy' CHECK (catch_all_outbound IN ('proxy','direct'));",
        )?;
    }
    tx.execute_batch("PRAGMA user_version = 10;")?;
    let has_profiles_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'profiles')",
        [],
        |row| row.get(0),
    )?;
    if has_profiles_table {
        let mut stmt = tx.prepare("PRAGMA table_info(profiles)")?;
        let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut has_blacklisted = false;
        for name in columns {
            if name? == "blacklisted" {
                has_blacklisted = true;
                break;
            }
        }
        drop(stmt);
        if !has_blacklisted {
            tx.execute_batch(
                "ALTER TABLE profiles ADD COLUMN blacklisted INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
    }
    let has_profile_tags_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'profile_tags')",
        [],
        |row| row.get(0),
    )?;
    if !has_profile_tags_table {
        tx.execute_batch(
            "CREATE TABLE profile_tags (
                profile_id TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
                tag TEXT NOT NULL,
                PRIMARY KEY (profile_id, tag)
             );
             CREATE INDEX IF NOT EXISTS idx_profile_tags_tag ON profile_tags(tag);",
        )?;
    }
    tx.execute_batch("PRAGMA user_version = 11;")?;
    tx.execute_batch(include_str!("schema.sql"))?;
    // Seed the "RU blocked only" preset (inactive, direct catch-all) only on an
    // empty profiles table: existing users must never gain an auto-activated
    // or surprising extra profile.
    let profile_count: i64 = tx.query_row("SELECT COUNT(*) FROM routing_profiles", [], |row| row.get(0))?;
    if profile_count == 0 {
        tx.execute_batch(
            "INSERT INTO routing_profiles (id, name, is_active, sort, catch_all_outbound, created_at, updated_at)
             VALUES ('routing-ru-blocked-only', 'RU blocked only', 0, 10, 'direct',
                     strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));
             INSERT INTO routing_rules (id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at)
             VALUES ('routing-ru-blocked-only-rule-1', 'routing-ru-blocked-only', 'RU blocked domains', 1, 'proxy', '[\"geosite:ru-blocked\"]', '[]', 10,
                     strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));
             INSERT INTO routing_rules (id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at)
             VALUES ('routing-ru-blocked-only-rule-2', 'routing-ru-blocked-only', 'RU-only-inside domains', 1, 'direct', '[\"geosite:ru-available-only-inside\"]', '[]', 20,
                     strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));",
        )?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::migrate;

    #[test]
    fn migrates_v10_profiles_to_tags_and_blacklist() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS profile_tags;
             ALTER TABLE profiles DROP COLUMN blacklisted;
             PRAGMA user_version = 10;",
        )
        .unwrap();
        migrate(&conn).unwrap();

        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let has_table: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'profile_tags')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(has_table);
        let has_column = conn
            .prepare("PRAGMA table_info(profiles)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .any(|name| name.unwrap() == "blacklisted");
        assert!(has_column);
    }

    #[test]
    fn migrates_v1_settings_to_test_concurrency() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v1.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, 11);
        let value: i64 = conn
            .query_row(
                "SELECT test_concurrency FROM settings WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, 10);
    }

    #[test]
    fn migration_tolerates_existing_instant_failover_column() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v3-with-column.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 3;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let value: i64 = conn
            .query_row(
                "SELECT service_probe_body_bytes FROM settings WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, 32768);
    }

    #[test]
    fn migrates_v2_settings_to_instant_failover() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v2.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 2;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, 11);
        let value: i64 = conn
            .query_row(
                "SELECT reconnect_instant_on_failed_test FROM settings WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, 0);
    }

    #[test]
    fn migrates_v3_settings_to_current_server_test() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v3.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 3;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let settings = super::repos::settings_repo::get(&conn).unwrap();
        assert!(!settings.test_current_server_enabled);
        assert_eq!(settings.test_current_server_interval_seconds, 30);
    }

    #[test]
    fn stored_zero_current_server_interval_reads_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v3-zero.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 3;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
               test_current_server_enabled INTEGER NOT NULL DEFAULT 0,
               test_current_server_interval_seconds INTEGER NOT NULL DEFAULT 0,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let settings = super::repos::settings_repo::get(&conn).unwrap();
        assert_eq!(settings.test_current_server_interval_seconds, 1);
    }

    #[test]
    fn migrates_v5_service_results_to_detail_columns() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v5-service-results.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 5;
             CREATE TABLE profile_service_results (
               profile_id TEXT NOT NULL,
               service_profile_id TEXT NOT NULL,
               reachable INTEGER NOT NULL,
               checked_at TEXT NOT NULL,
               PRIMARY KEY (profile_id, service_profile_id));
             INSERT INTO profile_service_results (profile_id, service_profile_id, reachable, checked_at)
             VALUES ('p-1', 'svc-1', 1, '2026-12-09T00:00:00Z');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let result = super::repos::profile_repo::list_service_results(&conn).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].latency_ms, None);
        assert_eq!(result[0].failure_code, None);
        assert_eq!(result[0].message, None);

        let checked_at = chrono::Utc::now();
        super::repos::profile_repo::upsert_service_result(
            &conn,
            "p-1",
            "svc-1",
            false,
            Some(123),
            Some("body_too_short"),
            Some("Response body was too short"),
            checked_at,
        )
        .unwrap();
        let result = super::repos::profile_repo::list_service_results(&conn).unwrap();
        assert_eq!(result[0].latency_ms, Some(123));
        assert_eq!(result[0].failure_code.as_deref(), Some("body_too_short"));
        assert_eq!(result[0].message.as_deref(), Some("Response body was too short"));
    }

    #[test]
    fn migrates_v6_settings_to_success_status_codes() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v6.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 6;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768,
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
               test_current_server_enabled INTEGER NOT NULL DEFAULT 0,
               test_current_server_interval_seconds INTEGER NOT NULL DEFAULT 30,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();

        migrate(&conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let value: String = conn
            .query_row(
                "SELECT service_success_status_codes FROM settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(value, "");

        // Migration is idempotent on an already-current database.
        migrate(&conn).unwrap();
        let value: String = conn
            .query_row(
                "SELECT service_success_status_codes FROM settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(value, "");
    }

    #[test]
    fn migrates_v7_settings_to_service_probe_deep_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v7-service-deep.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 7;
             CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
               auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
               refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
               auto_test_enabled INTEGER NOT NULL DEFAULT 0,
               test_interval_minutes INTEGER NOT NULL DEFAULT 15,
               test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
               service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768,
               service_success_status_codes TEXT NOT NULL DEFAULT '',
               test_concurrency INTEGER NOT NULL DEFAULT 10,
               auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
               reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
               reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
               test_current_server_enabled INTEGER NOT NULL DEFAULT 0,
               test_current_server_interval_seconds INTEGER NOT NULL DEFAULT 30,
               ping_url TEXT NOT NULL DEFAULT 'x',
               local_proxy_port INTEGER NOT NULL DEFAULT 10808,
               proxy_exclusions TEXT NOT NULL DEFAULT '[]',
               system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO settings (id) VALUES (1);",
        )
        .unwrap();

        migrate(&conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let value: i64 = conn
            .query_row(
                "SELECT service_probe_deep_enabled FROM settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 11);
        assert_eq!(value, 1);

        migrate(&conn).unwrap();
        let value: i64 = conn
            .query_row(
                "SELECT service_probe_deep_enabled FROM settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(value, 1);
    }

    #[test]
    fn migrates_v8_routing_profiles_drop_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v8-routing.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 8;
             CREATE TABLE routing_profiles (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL UNIQUE,
               enabled INTEGER NOT NULL DEFAULT 1,
               is_active INTEGER NOT NULL DEFAULT 0,
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             CREATE INDEX idx_routing_profiles_active ON routing_profiles(is_active, enabled);
             CREATE TABLE routing_rules (
               id TEXT PRIMARY KEY,
               profile_id TEXT NOT NULL REFERENCES routing_profiles(id) ON DELETE CASCADE,
               remark TEXT NOT NULL DEFAULT '',
               enabled INTEGER NOT NULL DEFAULT 1,
               outbound TEXT NOT NULL CHECK (outbound IN ('proxy','direct','block')),
               domains TEXT NOT NULL DEFAULT '[]',
               ips TEXT NOT NULL DEFAULT '[]',
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             INSERT INTO routing_profiles (id, name, enabled, is_active, sort, created_at, updated_at)
             VALUES ('rtp-1', 'alpha', 0, 1, 10,
                     '2026-12-01T00:00:00.000Z', '2026-12-02T00:00:00.000Z');
             INSERT INTO routing_rules
               (id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at)
             VALUES ('rtr-1', 'rtp-1', 'keep', 1, 'proxy', '[\"example.com\"]', '[]', 10,
                     '2026-12-03T00:00:00.000Z', '2026-12-04T00:00:00.000Z');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 11);

        let mut stmt = conn.prepare("PRAGMA table_info(routing_profiles)").unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(|name| name.unwrap())
            .collect();
        assert!(!columns.iter().any(|name| name == "enabled"));
        assert!(columns.iter().any(|name| name == "is_active"));

        let profile = super::routing_repo::get_profile(&conn, "rtp-1")
            .unwrap()
            .expect("profile survives migration");
        assert_eq!(profile.name, "alpha");
        assert!(profile.is_active);
        assert_eq!(profile.catch_all_outbound, "proxy");
        assert_eq!(profile.sort, 10);
        assert_eq!(
            profile.created_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "2026-12-01T00:00:00.000Z"
        );
        assert_eq!(
            profile.updated_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "2026-12-02T00:00:00.000Z"
        );

        let rule = super::routing_repo::get_rule(&conn, "rtr-1")
            .unwrap()
            .expect("rule survives migration");
        assert_eq!(rule.remark, "keep");
        assert!(rule.enabled);
        assert_eq!(rule.outbound, "proxy");
        assert_eq!(rule.domains, "[\"example.com\"]");
        assert_eq!(rule.sort, 10);

        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(violations, 0);

        // Migration is idempotent on an already-current database.
        migrate(&conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 11);
        assert!(super::routing_repo::get_profile(&conn, "rtp-1")
            .unwrap()
            .is_some());
        // Existing profiles: preset must NOT be seeded.
        assert!(super::routing_repo::get_profile(&conn, "routing-ru-blocked-only")
            .unwrap()
            .is_none());
    }

    #[test]
    fn seeds_ru_blocked_preset_on_empty_profiles_table() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("fresh.db")).unwrap();
        migrate(&conn).unwrap();

        let preset = super::routing_repo::get_profile(&conn, "routing-ru-blocked-only")
            .unwrap()
            .expect("preset seeded on empty table");
        assert_eq!(preset.name, "RU blocked only");
        assert!(!preset.is_active);
        assert_eq!(preset.catch_all_outbound, "direct");

        let rules = super::routing_repo::list_rules(&conn, "routing-ru-blocked-only").unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].outbound, "proxy");
        assert_eq!(rules[0].domains, "[\"geosite:ru-blocked\"]");
        assert!(rules[0].enabled);
        assert_eq!(rules[1].outbound, "direct");
        assert_eq!(rules[1].domains, "[\"geosite:ru-available-only-inside\"]");
        assert!(rules[1].enabled);
        assert!(rules[0].sort < rules[1].sort);

        // Idempotent: second migrate does not duplicate the preset.
        migrate(&conn).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM routing_profiles", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
}
