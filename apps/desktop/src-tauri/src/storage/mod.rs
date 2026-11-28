pub mod models;
pub mod repos;
pub mod routing_repo;

use rusqlite::{Connection, Result};

pub fn migrate(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let mut version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == 1 {
        tx.execute_batch(
            "ALTER TABLE settings ADD COLUMN test_concurrency INTEGER NOT NULL DEFAULT 10;
             PRAGMA user_version = 2;",
        )?;
        version = 2;
    }
    let has_v2_routing: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master \
         WHERE type = 'table' AND name = 'routing_profiles') \
         AND EXISTS(SELECT 1 FROM sqlite_master \
         WHERE type = 'table' AND name = 'routing_rules')",
        [],
        |row| row.get(0),
    )?;
    if version == 2 && has_v2_routing {
        // `rusqlite` enables `foreign_keys`, so dropping the parent cascades
        // into `routing_rules`. Back rules up explicitly and restore them
        // after the rename instead of relying on a PRAGMA change.
        tx.execute_batch(
            "DROP INDEX IF EXISTS idx_routing_profiles_active;
             CREATE TABLE routing_profiles_v3 (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL UNIQUE,
               is_active INTEGER NOT NULL DEFAULT 0,
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
               updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             INSERT INTO routing_profiles_v3
               (id, name, is_active, sort, created_at, updated_at)
               SELECT id, name, is_active, sort, created_at, updated_at FROM routing_profiles;
             CREATE TEMP TABLE routing_rules_v3_backup AS
               SELECT id, profile_id, remark, enabled, outbound, domains, ips, sort,
                 created_at, updated_at FROM routing_rules;
             DROP TABLE routing_profiles;
             ALTER TABLE routing_profiles_v3 RENAME TO routing_profiles;
             INSERT INTO routing_rules
               (id, profile_id, remark, enabled, outbound, domains, ips, sort,
                created_at, updated_at)
               SELECT id, profile_id, remark, enabled, outbound, domains, ips, sort,
                 created_at, updated_at FROM routing_rules_v3_backup;
             DROP TABLE routing_rules_v3_backup;
             CREATE INDEX idx_routing_profiles_active ON routing_profiles(is_active);
             PRAGMA user_version = 3;",
        )?;
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::migrate;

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
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 3);
        let routing_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' \
                 AND name IN ('routing_profiles', 'routing_rules')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(routing_tables, 2);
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
    fn migrates_v2_routing_profiles_to_v3_without_data_loss() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("v2.db")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 2;
             CREATE TABLE settings (
               id INTEGER PRIMARY KEY CHECK (id = 1),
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
             INSERT INTO settings (id) VALUES (1);
             CREATE TABLE routing_profiles (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL UNIQUE,
               enabled INTEGER NOT NULL DEFAULT 1,
               is_active INTEGER NOT NULL DEFAULT 0,
               sort INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL DEFAULT 'x',
               updated_at TEXT NOT NULL DEFAULT 'x');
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
               created_at TEXT NOT NULL DEFAULT 'x',
               updated_at TEXT NOT NULL DEFAULT 'x');
             INSERT INTO routing_profiles
               (id, name, enabled, is_active, sort, created_at, updated_at)
               VALUES ('p1', 'alpha', 0, 1, 10, '2026-01-01T00:00:00.000Z', '2026-01-02T00:00:00.000Z');
             INSERT INTO routing_rules
               (id, profile_id, remark, enabled, outbound, domains, ips, sort, created_at, updated_at)
               VALUES ('r1', 'p1', 'keep', 1, 'block', '[\"example.com\"]', '[\"192.0.2.1\"]', 20,
                 '2026-01-03T00:00:00.000Z', '2026-01-04T00:00:00.000Z');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 3);
        let enabled_columns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('routing_profiles') WHERE name = 'enabled'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(enabled_columns, 0);
        let profile: (String, bool, i64, String, String) = conn
            .query_row(
                "SELECT name, is_active, sort, created_at, updated_at \
                 FROM routing_profiles WHERE id = 'p1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            profile,
            (
                "alpha".to_string(),
                true,
                10,
                "2026-01-01T00:00:00.000Z".to_string(),
                "2026-01-02T00:00:00.000Z".to_string(),
            )
        );
        let rule: (String, bool, String, String, String, i64) = conn
            .query_row(
                "SELECT remark, enabled, outbound, domains, ips, sort \
                 FROM routing_rules WHERE id = 'r1'",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            rule,
            (
                "keep".to_string(),
                true,
                "block".to_string(),
                "[\"example.com\"]".to_string(),
                "[\"192.0.2.1\"]".to_string(),
                20,
            )
        );
    }
}
