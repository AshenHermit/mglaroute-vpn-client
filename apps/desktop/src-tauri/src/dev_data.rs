//! Desktop debug-only isolation: resolve the production data directory
//! (unaffected by `dev_context()` overrides) and seed the dev DB from a
//! consistent read-only SQLite backup of the production DB on every dev launch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

#[derive(Debug)]
pub(crate) enum SeedError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
}

impl SeedError {
    pub(crate) fn safe_code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "sqlite_backup_failed",
            Self::Io(error) => crate::logging::io_code(error),
        }
    }
}

/// Production data dir (`dirs::data_dir()/<identifier>`), independent of the
/// `app_directories_override` set by `dev_context()`.
pub(crate) fn prod_data_dir() -> Option<PathBuf> {
    let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).ok()?;
    let identifier = config.get("identifier")?.as_str()?;
    Some(dirs::data_dir()?.join(identifier))
}

pub(crate) fn should_seed_from_prod() -> bool {
    !matches!(
        std::env::var("MGLAROUTE_DEV_KEEP_DB").as_deref(),
        Ok("1") | Ok("true")
    )
}

fn remove_dev_db_files(dev_db_path: &Path) -> Result<(), SeedError> {
    for suffix in ["", "-wal", "-shm"] {
        let path = if suffix.is_empty() {
            dev_db_path.to_path_buf()
        } else {
            PathBuf::from(format!("{}{}", dev_db_path.display(), suffix))
        };
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(SeedError::Io(error)),
        }
    }
    Ok(())
}

/// Copy a consistent snapshot of `prod_db_path` into `dev_db_path` using the
/// SQLite online backup API. The source is opened read-only; if it is missing
/// or locked, this returns `Err` without destroying an existing dev DB.
pub(crate) fn seed_dev_db(prod_db_path: &Path, dev_db_path: &Path) -> Result<(), SeedError> {
    if !prod_db_path.exists() {
        return Ok(());
    }
    let source = Connection::open_with_flags(
        prod_db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(SeedError::Sqlite)?;
    remove_dev_db_files(dev_db_path)?;
    let mut dest = Connection::open(dev_db_path).map_err(SeedError::Sqlite)?;
    rusqlite::backup::Backup::new(&source, &mut dest)
        .map_err(SeedError::Sqlite)?
        .run_to_completion(100, Duration::from_millis(10), None)
        .map_err(SeedError::Sqlite)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "{}-{}-{}",
            std::process::id(),
            tag,
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn seed_copies_rows_and_leaves_prod_unchanged() {
        let root = temp_dir("seed-copy");
        let prod_db = root.join("prod").join("client.db");
        let dev_db = root.join("dev").join("client.db");
        std::fs::create_dir_all(prod_db.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dev_db.parent().unwrap()).unwrap();
        {
            let conn = Connection::open(&prod_db).unwrap();
            conn.execute_batch(
                "CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT); INSERT INTO t (v) VALUES ('keep');",
            )
            .unwrap();
        }
        let prod_bytes_before = std::fs::read(&prod_db).unwrap();
        seed_dev_db(&prod_db, &dev_db).unwrap();
        assert_eq!(std::fs::read(&prod_db).unwrap(), prod_bytes_before);
        let conn = Connection::open(&dev_db).unwrap();
        let value: String = conn.query_row("SELECT v FROM t", [], |row| row.get(0)).unwrap();
        drop(conn);
        assert_eq!(value, "keep");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn seed_overwrites_stale_dev_db_and_cleans_wal_shm() {
        let root = temp_dir("seed-stale");
        let prod_db = root.join("prod").join("client.db");
        let dev_db = root.join("dev").join("client.db");
        std::fs::create_dir_all(prod_db.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dev_db.parent().unwrap()).unwrap();
        {
            let conn = Connection::open(&prod_db).unwrap();
            conn.execute_batch("CREATE TABLE prod_only (v TEXT); INSERT INTO prod_only VALUES ('prod');")
                .unwrap();
        }
        {
            let conn = Connection::open(&dev_db).unwrap();
            conn.execute_batch("CREATE TABLE stale_only (v TEXT); INSERT INTO stale_only VALUES ('stale');")
                .unwrap();
        }
        std::fs::write(format!("{}-wal", dev_db.display()), b"stale").unwrap();
        std::fs::write(format!("{}-shm", dev_db.display()), b"stale").unwrap();

        seed_dev_db(&prod_db, &dev_db).unwrap();
        assert!(!Path::new(&format!("{}-wal", dev_db.display())).exists());
        assert!(!Path::new(&format!("{}-shm", dev_db.display())).exists());
        let conn = Connection::open(&dev_db).unwrap();
        let value: String = conn
            .query_row("SELECT v FROM prod_only", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "prod");
        assert!(conn
            .prepare("SELECT 1 FROM sqlite_master WHERE name = 'stale_only'")
            .unwrap()
            .query([])
            .unwrap()
            .next()
            .unwrap()
            .is_none());
        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn seed_missing_prod_db_is_noop() {
        let root = temp_dir("seed-missing");
        let prod_db = root.join("prod").join("client.db");
        let dev_db = root.join("dev").join("client.db");
        std::fs::create_dir_all(dev_db.parent().unwrap()).unwrap();
        seed_dev_db(&prod_db, &dev_db).unwrap();
        assert!(!dev_db.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn seed_copies_wal_committed_transaction() {
        let root = temp_dir("seed-wal");
        let prod_db = root.join("prod").join("client.db");
        let dev_db = root.join("dev").join("client.db");
        std::fs::create_dir_all(prod_db.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dev_db.parent().unwrap()).unwrap();
        {
            let conn = Connection::open(&prod_db).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.execute_batch(
                "CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('committed-in-wal');",
            )
            .unwrap();
            // Keep prod connection open: committed WAL frame is not checkpointed.
            seed_dev_db(&prod_db, &dev_db).unwrap();
        }
        let conn = Connection::open(&dev_db).unwrap();
        let value: String = conn.query_row("SELECT v FROM t", [], |row| row.get(0)).unwrap();
        drop(conn);
        assert_eq!(value, "committed-in-wal");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn prod_data_dir_uses_bundle_identifier() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let identifier = config["identifier"].as_str().unwrap();
        assert_eq!(identifier, "com.mglaroute.client");
        let dir = prod_data_dir().unwrap();
        assert!(dir.ends_with(identifier), "{dir:?}");
        assert_eq!(dir.parent(), dirs::data_dir().as_deref());
    }
}
