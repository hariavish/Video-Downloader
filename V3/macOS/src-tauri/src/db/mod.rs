pub mod backup;
pub mod migrations;
pub mod repository;

use rusqlite::Connection;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Migration error: {0}")]
    Migration(#[from] migrations::MigrationError),
    #[error("Backup error: {0}")]
    Backup(#[from] backup::BackupError),
    #[error("Filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database lock poisoned")]
    LockPoisoned,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DbRecoveryStatus {
    Healthy,
    RestoredFromBackup {
        corrupt_archive: String,
        backup_used: String,
    },
    QuarantinedNoBackup {
        corrupt_archive: String,
    },
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    backup_dir: PathBuf,
    recovery_status: DbRecoveryStatus,
}

impl Database {
    /// Opens the authoritative SQLite database with WAL mode, integrity verification,
    /// corruption quarantine/backup recovery, and transactional migrations.
    pub fn open_or_recover(data_dir: &Path) -> Result<Self, DbError> {
        fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("grabber.db");
        let backup_dir = data_dir.join("backups");
        fs::create_dir_all(&backup_dir)?;

        let _ = backup::apply_pending_restore_if_present(data_dir, &db_path)?;

        let mut recovery_status = DbRecoveryStatus::Healthy;

        if db_path.exists() && !backup::verify_db_file(&db_path)? {
            let corrupt_archive = quarantine_corrupt_db(&db_path, data_dir)?;
            if let Some(valid_backup) = backup::find_latest_valid_backup(&backup_dir) {
                let staged = data_dir.join("grabber.db.restore.tmp");
                fs::copy(&valid_backup, &staged)?;
                if backup::verify_db_file(&staged)? {
                    fs::rename(&staged, &db_path)?;
                    recovery_status = DbRecoveryStatus::RestoredFromBackup {
                        corrupt_archive: corrupt_archive.display().to_string(),
                        backup_used: valid_backup.display().to_string(),
                    };
                } else {
                    let _ = fs::remove_file(&staged);
                    recovery_status = DbRecoveryStatus::QuarantinedNoBackup {
                        corrupt_archive: corrupt_archive.display().to_string(),
                    };
                }
            } else {
                recovery_status = DbRecoveryStatus::QuarantinedNoBackup {
                    corrupt_archive: corrupt_archive.display().to_string(),
                };
            }
        }

        let mut conn = Connection::open(&db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;

        migrations::run_migrations(&mut conn)?;

        // Ensure at least one verified WAL-safe backup exists after clean open/migration.
        if backup::find_latest_valid_backup(&backup_dir).is_none() {
            let _ = backup::create_wal_safe_backup(&conn, &backup_dir, 5);
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path,
            backup_dir,
            recovery_status,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    pub fn recovery_status(&self) -> &DbRecoveryStatus {
        &self.recovery_status
    }

    pub fn with_conn<T, F>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&Connection) -> Result<T, DbError>,
    {
        let guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        f(&guard)
    }

    pub fn with_tx<T, F>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T, DbError>,
    {
        let mut guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = guard.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn create_backup(&self) -> Result<PathBuf, DbError> {
        let guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        Ok(backup::create_wal_safe_backup(&guard, &self.backup_dir, 5)?)
    }

    pub fn check_integrity(&self) -> Result<bool, DbError> {
        let guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let res: String = guard.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        Ok(res == "ok")
    }

    pub fn checkpoint_wal(&self) -> Result<(), DbError> {
        let guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        guard.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

fn quarantine_corrupt_db(db_path: &Path, data_dir: &Path) -> Result<PathBuf, std::io::Error> {
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
    let quarantine_dir = data_dir.join("quarantine");
    fs::create_dir_all(&quarantine_dir)?;

    let archive = quarantine_dir.join(format!("grabber.db.corrupt.{ts}"));
    fs::rename(db_path, &archive)?;

    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", db_path.display(), suffix));
        if sidecar.exists() {
            let dest = quarantine_dir.join(format!("grabber.db{suffix}.corrupt.{ts}"));
            let _ = fs::rename(sidecar, dest);
        }
    }

    Ok(archive)
}
