use rusqlite::{backup::Backup, Connection, OpenFlags};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("SQLite backup error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Filesystem backup error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Backup verification failed integrity check")]
    IntegrityFailed,
}

/// Checks whether a SQLite database file exists and passes bounded header inspection +
/// `PRAGMA quick_check` + basic schema accessibility. Never loads the full file into memory
/// and never treats a truncated, symlinked, or corrupt file as valid.
pub fn verify_db_file(path: &Path) -> Result<bool, BackupError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(BackupError::Io(e)),
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() < 100 {
        // A valid SQLite file header alone is 100 bytes; symlinks are not valid backup files.
        return Ok(false);
    }

    let mut file = File::open(path)?;
    let mut header = [0u8; 16];
    if file.read_exact(&mut header).is_err() || &header != b"SQLite format 3\0" {
        return Ok(false);
    }
    drop(file);

    let conn = match Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(c) => c,
        Err(_) => return Ok(false),
    };

    let check: Result<String, _> = conn.query_row("PRAGMA quick_check", [], |row| row.get(0));
    let Ok(result) = check else {
        return Ok(false);
    };
    if result != "ok" {
        return Ok(false);
    }

    // Ensure sqlite_master and our schema table (if initialized) are readable.
    let table_count: Result<i64, _> = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table'",
        [],
        |row| row.get(0),
    );
    Ok(matches!(table_count, Ok(n) if n >= 1))
}

/// Creates a WAL-safe, consistent snapshot using SQLite's Online Backup API,
/// verifies the resulting backup file's integrity, and rotates old backups safely.
pub fn create_wal_safe_backup(
    source_conn: &Connection,
    backup_dir: &Path,
    max_backups: usize,
) -> Result<PathBuf, BackupError> {
    fs::create_dir_all(backup_dir)?;
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
    let unique_id = uuid::Uuid::new_v4().simple().to_string();
    let temp_path = backup_dir.join(format!("grabber-{ts}-{}.db.tmp", &unique_id[..8]));

    let mut final_path = backup_dir.join(format!("grabber-{ts}.db.bak"));
    if final_path.exists() {
        for seq in 1..=99u32 {
            let cand = backup_dir.join(format!("grabber-{ts}-{seq:02}.db.bak"));
            if !cand.exists() {
                final_path = cand;
                break;
            }
        }
    }

    {
        let mut dest_conn = Connection::open(&temp_path)?;
        {
            let backup = Backup::new(source_conn, &mut dest_conn)?;
            backup.run_to_completion(64, Duration::from_millis(5), None)?;
        }
        // Switch the snapshot out of WAL mode so the backup is a single self-contained file
        // and does not emit -wal/-shm sidecar files during verification or restore.
        let _ = dest_conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;");
    }

    if !verify_db_file(&temp_path)? {
        remove_with_sidecars(&temp_path);
        return Err(BackupError::IntegrityFailed);
    }

    remove_sidecars_only(&temp_path);
    fs::rename(&temp_path, &final_path)?;
    remove_sidecars_only(&final_path);
    prune_old_backups(backup_dir, max_backups.max(1))?;
    Ok(final_path)
}

fn remove_sidecars_only(db_file: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = PathBuf::from(format!("{}{}", db_file.display(), suffix));
        let _ = fs::remove_file(sidecar);
    }
}

fn remove_with_sidecars(db_file: &Path) {
    let _ = fs::remove_file(db_file);
    remove_sidecars_only(db_file);
}

/// Returns all verified backups sorted newest-first.
pub fn find_latest_valid_backup(backup_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(backup_dir).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("grabber-") && n.ends_with(".db.bak"))
                .unwrap_or(false)
        })
        .collect();

    // Filenames contain YYYYMMDD-HHMMSS-mmm, so reverse lexicographical order is newest-first.
    candidates.sort();
    candidates.reverse();

    for cand in candidates {
        if matches!(verify_db_file(&cand), Ok(true)) {
            return Some(cand);
        }
    }
    None
}

fn prune_old_backups(backup_dir: &Path, max_backups: usize) -> Result<(), BackupError> {
    let keep_limit = max_backups.max(1);
    let mut backups: Vec<PathBuf> = fs::read_dir(backup_dir)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("grabber-") && n.ends_with(".db.bak"))
                .unwrap_or(false)
        })
        .collect();

    backups.sort();
    backups.reverse();

    // Only delete older backups beyond keep_limit while ensuring at least one verified backup survives.
    let valid_count = backups
        .iter()
        .filter(|p| matches!(verify_db_file(p), Ok(true)))
        .count();
    let mut kept_valid = 0usize;

    for cand in backups {
        let is_valid = matches!(verify_db_file(&cand), Ok(true));
        if is_valid {
            if kept_valid < keep_limit {
                kept_valid += 1;
                continue;
            }
            if valid_count <= 1 || kept_valid == 0 {
                continue;
            }
            remove_with_sidecars(&cand);
        } else if valid_count > 0 {
            // Clean up invalid leftovers only when at least one valid backup exists.
            remove_with_sidecars(&cand);
        }
    }
    Ok(())
}

/// Validates `src_backup` and atomically stages it at `data_dir/pending_restore.db`
/// so next launch can apply it safely with rollback protection.
pub fn stage_pending_restore(src_backup: &Path, data_dir: &Path) -> Result<PathBuf, BackupError> {
    if !verify_db_file(src_backup)? {
        return Err(BackupError::IntegrityFailed);
    }
    fs::create_dir_all(data_dir)?;
    let staged_tmp = data_dir.join("pending_restore.db.tmp");
    let pending = data_dir.join("pending_restore.db");
    remove_with_sidecars(&staged_tmp);
    fs::copy(src_backup, &staged_tmp)?;
    if !verify_db_file(&staged_tmp)? {
        remove_with_sidecars(&staged_tmp);
        return Err(BackupError::IntegrityFailed);
    }
    remove_sidecars_only(&staged_tmp);
    if pending.exists() {
        remove_with_sidecars(&pending);
    }
    fs::rename(&staged_tmp, &pending)?;
    remove_sidecars_only(&pending);
    Ok(pending)
}

/// Safely applies a staged `pending_restore.db` (or recovers from an interrupted prior restore
/// using `grabber.db.pre_restore.tmp`) before opening SQLite.
/// Returns `Ok(Some(applied_path))` if a staged restore succeeded cleanly.
pub fn apply_pending_restore_if_present(
    data_dir: &Path,
    db_path: &Path,
) -> Result<Option<PathBuf>, BackupError> {
    let pending_tmp = data_dir.join("pending_restore.db.tmp");
    if pending_tmp.exists() {
        remove_with_sidecars(&pending_tmp);
    }

    let pre_restore = data_dir.join("grabber.db.pre_restore.tmp");
    let pending = data_dir.join("pending_restore.db");

    // 1. Recover cleanly if a previous restore crashed mid-swap and left pre_restore behind.
    if pre_restore.exists() {
        let db_ok = db_path.exists() && verify_db_file(db_path).unwrap_or(false);
        if !db_ok && verify_db_file(&pre_restore).unwrap_or(false) {
            remove_with_sidecars(db_path);
            fs::rename(&pre_restore, db_path)?;
            remove_sidecars_only(db_path);
        } else if db_ok {
            remove_with_sidecars(&pre_restore);
        }
    }

    if !pending.exists() {
        return Ok(None);
    }

    // 2. Reject/quarantine any corrupt staged restore image before touching grabber.db.
    if !verify_db_file(&pending)? {
        let quarantine = data_dir.join("quarantine");
        let _ = fs::create_dir_all(&quarantine);
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let bad_dest = quarantine.join(format!("pending_restore.corrupt.{ts}"));
        let _ = fs::rename(&pending, bad_dest);
        remove_sidecars_only(&pending);
        return Ok(None);
    }

    // 3. Stash current grabber.db cleanly for rollback while swapping pending_restore.db into place.
    let stashed_old = if db_path.exists() {
        remove_with_sidecars(&pre_restore);
        fs::rename(db_path, &pre_restore)?;
        remove_sidecars_only(db_path);
        true
    } else {
        false
    };

    if let Err(e) = fs::rename(&pending, db_path) {
        if stashed_old && pre_restore.exists() {
            let _ = fs::rename(&pre_restore, db_path);
        }
        return Err(BackupError::Io(e));
    }
    remove_sidecars_only(db_path);

    if !verify_db_file(db_path).unwrap_or(false) {
        remove_with_sidecars(db_path);
        if stashed_old && pre_restore.exists() {
            let _ = fs::rename(&pre_restore, db_path);
        }
        return Err(BackupError::IntegrityFailed);
    }

    if stashed_old {
        remove_with_sidecars(&pre_restore);
    }
    Ok(Some(db_path.to_path_buf()))
}
