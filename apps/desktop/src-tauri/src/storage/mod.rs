pub mod models;
pub mod repos;
pub mod routing_repo;

use rusqlite::{Connection, Result};

// Historical migration defaults are intentionally frozen: changing them would alter
// behavior for existing databases. models.rs::migration_defaults_match_embedded_json
// guards that these literals still match defaults.json (the columns never change default).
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
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, 5);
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
        assert_eq!(version, 5);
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
        assert_eq!(version, 5);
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
        assert_eq!(version, 5);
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
}
