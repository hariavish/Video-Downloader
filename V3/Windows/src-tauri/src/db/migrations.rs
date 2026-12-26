use rusqlite::Connection;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("SQLite migration error at version {version}: {source}")]
    Sqlite {
        version: i64,
        #[source]
        source: rusqlite::Error,
    },
}

struct Migration {
    version: i64,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: r#"
        CREATE TABLE IF NOT EXISTS playlist_groups (
            id TEXT PRIMARY KEY,
            source_url TEXT NOT NULL,
            title TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS removed_batches (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            description TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            undone_at INTEGER
        );

        CREATE TABLE IF NOT EXISTS tasks (
            id TEXT PRIMARY KEY,
            url TEXT NOT NULL,
            canonical_url TEXT NOT NULL,
            media_key TEXT NOT NULL,
            output_kind TEXT NOT NULL,
            engine TEXT NOT NULL,
            state TEXT NOT NULL,
            prior_state TEXT,
            title TEXT NOT NULL,
            uploader TEXT,
            thumbnail_url TEXT,
            duration_secs INTEGER,
            quality TEXT NOT NULL,
            format_ext TEXT NOT NULL,
            save_dir TEXT NOT NULL,
            temp_dir TEXT NOT NULL,
            final_path TEXT,
            file_missing INTEGER NOT NULL DEFAULT 0,
            playlist_group_id TEXT REFERENCES playlist_groups(id) ON DELETE SET NULL,
            playlist_index INTEGER,
            queue_order INTEGER NOT NULL,
            progress REAL NOT NULL DEFAULT 0.0,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            total_bytes INTEGER,
            speed_bps INTEGER NOT NULL DEFAULT 0,
            eta_secs INTEGER,
            attempt_count INTEGER NOT NULL DEFAULT 0,
            max_retries INTEGER NOT NULL DEFAULT 3,
            error_code TEXT,
            error_message TEXT,
            error_details TEXT,
            is_retryable INTEGER NOT NULL DEFAULT 0,
            removed_batch_id TEXT REFERENCES removed_batches(id) ON DELETE SET NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            started_at INTEGER,
            completed_at INTEGER
        );

        CREATE INDEX IF NOT EXISTS idx_tasks_state_order ON tasks(state, queue_order);
        CREATE INDEX IF NOT EXISTS idx_tasks_playlist_group ON tasks(playlist_group_id, playlist_index);
        CREATE INDEX IF NOT EXISTS idx_tasks_removed_batch ON tasks(removed_batch_id);
        CREATE INDEX IF NOT EXISTS idx_tasks_media_key ON tasks(media_key, output_kind);

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
    "#,
    },
    Migration {
        version: 2,
        sql: r#"
        ALTER TABLE tasks ADD COLUMN metadata_json TEXT;
        ALTER TABLE tasks ADD COLUMN save_subtitles INTEGER NOT NULL DEFAULT 0;
    "#,
    },
    Migration {
        version: 3,
        sql: r#"
        ALTER TABLE tasks ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE tasks ADD COLUMN scheduled_start_at INTEGER;
        ALTER TABLE tasks ADD COLUMN hidden_from_queue INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX IF NOT EXISTS idx_tasks_priority_order ON tasks(state, priority DESC, queue_order ASC);
    "#,
    },
];

/// Runs all pending schema migrations inside individual transactions.
pub fn run_migrations(conn: &mut Connection) -> Result<(), MigrationError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
        );",
    )
    .map_err(|source| MigrationError::Sqlite { version: 0, source })?;

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|source| MigrationError::Sqlite { version: 0, source })?;

    for migration in MIGRATIONS {
        if migration.version <= current_version {
            continue;
        }
        let tx = conn
            .transaction()
            .map_err(|source| MigrationError::Sqlite {
                version: migration.version,
                source,
            })?;
        tx.execute_batch(migration.sql)
            .map_err(|source| MigrationError::Sqlite {
                version: migration.version,
                source,
            })?;
        let now = chrono::Utc::now().timestamp_millis();
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![migration.version, now],
        )
        .map_err(|source| MigrationError::Sqlite {
            version: migration.version,
            source,
        })?;
        tx.commit().map_err(|source| MigrationError::Sqlite {
            version: migration.version,
            source,
        })?;
    }

    Ok(())
}
