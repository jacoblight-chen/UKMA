//! Document-cache adapter: the `.ukma/documents.db` store behind
//! `ukma init`'s document stage (2B of the init documents decision).
//!
//! The code snapshot (`.ukma/index.db`) stays text-only: `FileRow.content` is
//! a `String` and the code revision is a hash over text pairs, so binary
//! document formats (PDF text layers, DOCX containers) never enter it. This
//! adapter is the *separate* persistence for parsed document records: the
//! scan that feeds it applies relaxed rules (document formats are in scope),
//! the parse results are stored as the domain's own serialized shapes, and
//! the record set carries its own content-addressed revision.
//!
//! Stated limits (same honesty as the snapshot cache): the database is a
//! **cache** — deleting it loses no information, only work — and a file
//! written by a newer schema version is refused rather than silently reset.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection, OptionalExtension};
use storage_ports::snapshot::CacheError;

/// The schema version this module writes (`PRAGMA user_version`).
pub const DOCUMENTS_SCHEMA_VERSION: i64 = 1;

const DOCUMENTS_DDL: &str = "
CREATE TABLE IF NOT EXISTS documents_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS document_records (
    path             TEXT PRIMARY KEY,
    media_type       TEXT NOT NULL,
    size             INTEGER NOT NULL,
    sha256           TEXT NOT NULL,
    revision         TEXT NOT NULL,
    document_id      TEXT NOT NULL,
    completeness     TEXT NOT NULL,
    parser_id        TEXT NOT NULL,
    parser_version   TEXT NOT NULL,
    block_count      INTEGER NOT NULL,
    blocks_json      TEXT NOT NULL,
    requirements_json TEXT NOT NULL,
    created_at       TEXT NOT NULL
) WITHOUT ROWID;
";

/// One persisted document record: the parse projection of one artifact.
///
/// The payload columns are the domain's own serialized shapes (JSON), so this
/// adapter stays ignorant of the document domain's types — the same opaque-
/// payload rule [`storage_ports::snapshot::ParseCache`] follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRecord {
    /// Repo-relative path with `/` separators (the record's key).
    pub path: String,
    /// Media type the parser consumed.
    pub media_type: String,
    /// Artifact size in bytes.
    pub size: u64,
    /// SHA-256 of the artifact bytes (64 hex characters).
    pub sha256: String,
    /// The document revision this record was parsed from.
    pub revision: String,
    /// The domain document id the parse produced.
    pub document_id: String,
    /// Completeness of the parsed document (`complete` / `partial`).
    pub completeness: String,
    /// Parser id recorded by the domain.
    pub parser_id: String,
    /// Parser version recorded by the domain.
    pub parser_version: String,
    /// Number of blocks in `blocks_json`.
    pub block_count: u32,
    /// Serialized blocks (the domain's `DocumentBlock` list).
    pub blocks_json: String,
    /// Serialized requirement candidates (empty when the analysis gate was
    /// closed — an absent gate must not be confusable with "no candidates").
    pub requirements_json: String,
    /// When the record was written (RFC 3339).
    pub created_at: String,
}

/// A [`SnapshotStore`]-shaped document cache backed by one SQLite file.
pub struct SqliteDocumentCache {
    path: PathBuf,
    conn: Mutex<Connection>,
}

impl SqliteDocumentCache {
    /// Open (creating if absent) the document cache at `path`.
    ///
    /// A newer schema is a typed [`CacheError::Version`] rather than a silent
    /// reset, so a downgrade never destroys a newer cache.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, CacheError> {
        let path = path.into();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| CacheError::Io {
                action: "create".into(),
                path: parent.to_path_buf(),
                detail: error.to_string(),
            })?;
        }
        let conn = Connection::open(&path).map_err(|error| db_error(&path, &error))?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
            .map_err(|error| db_error(&path, &error))?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|error| db_error(&path, &error))?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|error| db_error(&path, &error))?;
        if version > DOCUMENTS_SCHEMA_VERSION {
            return Err(CacheError::Version {
                path,
                detail: format!(
                    "schema_version {version} is newer than the supported \
                     {DOCUMENTS_SCHEMA_VERSION}; delete the file or use a newer ukma"
                ),
            });
        }
        conn.execute_batch(DOCUMENTS_DDL)
            .map_err(|error| db_error(&path, &error))?;
        conn.pragma_update(None, "user_version", DOCUMENTS_SCHEMA_VERSION)
            .map_err(|error| db_error(&path, &error))?;
        Ok(Self {
            path,
            conn: Mutex::new(conn),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, CacheError> {
        self.conn.lock().map_err(|_| {
            CacheError::Invalid(format!(
                "document cache {}: connection lock poisoned",
                self.path.display()
            ))
        })
    }

    /// Insert or replace one record.
    pub fn upsert(&self, record: &DocRecord) -> Result<(), CacheError> {
        let conn = self.connection()?;
        conn.execute(
            "INSERT OR REPLACE INTO document_records
                (path, media_type, size, sha256, revision, document_id,
                 completeness, parser_id, parser_version, block_count,
                 blocks_json, requirements_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                record.path,
                record.media_type,
                record.size as i64,
                record.sha256,
                record.revision,
                record.document_id,
                record.completeness,
                record.parser_id,
                record.parser_version,
                record.block_count as i64,
                record.blocks_json,
                record.requirements_json,
                record.created_at,
            ],
        )
        .map_err(|error| db_error(&self.path, &error))?;
        Ok(())
    }

    /// One record by path, when present.
    pub fn record(&self, path: &str) -> Result<Option<DocRecord>, CacheError> {
        let conn = self.connection()?;
        conn.query_row(
            "SELECT path, media_type, size, sha256, revision, document_id,
                    completeness, parser_id, parser_version, block_count,
                    blocks_json, requirements_json, created_at
             FROM document_records WHERE path = ?1",
            params![path],
            |row| {
                Ok(DocRecord {
                    path: row.get(0)?,
                    media_type: row.get(1)?,
                    size: row.get::<_, i64>(2)? as u64,
                    sha256: row.get(3)?,
                    revision: row.get(4)?,
                    document_id: row.get(5)?,
                    completeness: row.get(6)?,
                    parser_id: row.get(7)?,
                    parser_version: row.get(8)?,
                    block_count: row.get::<_, i64>(9)? as u32,
                    blocks_json: row.get(10)?,
                    requirements_json: row.get(11)?,
                    created_at: row.get(12)?,
                })
            },
        )
        .optional()
        .map_err(|error| db_error(&self.path, &error))
    }

    /// Every record, ordered by path.
    pub fn records(&self) -> Result<Vec<DocRecord>, CacheError> {
        let conn = self.connection()?;
        let mut statement = conn
            .prepare(
                "SELECT path, media_type, size, sha256, revision, document_id,
                        completeness, parser_id, parser_version, block_count,
                        blocks_json, requirements_json, created_at
                 FROM document_records ORDER BY path",
            )
            .map_err(|error| db_error(&self.path, &error))?;
        let rows = statement
            .query_map([], |row| {
                Ok(DocRecord {
                    path: row.get(0)?,
                    media_type: row.get(1)?,
                    size: row.get::<_, i64>(2)? as u64,
                    sha256: row.get(3)?,
                    revision: row.get(4)?,
                    document_id: row.get(5)?,
                    completeness: row.get(6)?,
                    parser_id: row.get(7)?,
                    parser_version: row.get(8)?,
                    block_count: row.get::<_, i64>(9)? as u32,
                    blocks_json: row.get(10)?,
                    requirements_json: row.get(11)?,
                    created_at: row.get(12)?,
                })
            })
            .map_err(|error| db_error(&self.path, &error))?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|error| db_error(&self.path, &error))?);
        }
        Ok(records)
    }

    /// Delete the records whose path is not in `keep`; returns how many were
    /// removed (the tombstone side of an incremental run).
    ///
    /// RM-C1: the keep-set is materialised once into a TEMP table inside a
    /// single transaction. The previous chunked `NOT IN (…, chunk, …)` ran one
    /// DELETE per chunk, so the second chunk's DELETE removed the rows the
    /// first chunk had just protected — any keep-set larger than one chunk
    /// silently lost data.
    pub fn delete_except(&self, keep: &[String]) -> Result<usize, CacheError> {
        let mut conn = self.connection()?;
        if keep.is_empty() {
            return conn
                .execute("DELETE FROM document_records", [])
                .map_err(|error| db_error(&self.path, &error));
        }
        let transaction = conn
            .transaction()
            .map_err(|error| db_error(&self.path, &error))?;
        transaction
            .execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS keep_paths (path TEXT PRIMARY KEY);
                 DELETE FROM keep_paths;",
            )
            .map_err(|error| db_error(&self.path, &error))?;
        {
            let mut insert = transaction
                .prepare("INSERT OR IGNORE INTO keep_paths (path) VALUES (?1)")
                .map_err(|error| db_error(&self.path, &error))?;
            for path in keep {
                insert
                    .execute(params![path])
                    .map_err(|error| db_error(&self.path, &error))?;
            }
        }
        let removed = transaction
            .execute(
                "DELETE FROM document_records WHERE path NOT IN (SELECT path FROM keep_paths)",
                [],
            )
            .map_err(|error| db_error(&self.path, &error))?;
        transaction
            .execute_batch("DROP TABLE IF EXISTS keep_paths;")
            .map_err(|error| db_error(&self.path, &error))?;
        transaction
            .commit()
            .map_err(|error| db_error(&self.path, &error))?;
        Ok(removed)
    }

    /// Replace one meta value.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), CacheError> {
        let conn = self.connection()?;
        conn.execute(
            "INSERT OR REPLACE INTO documents_meta (key, value) VALUES (?1, ?2)",
            params![key, value],
        )
        .map_err(|error| db_error(&self.path, &error))?;
        Ok(())
    }

    /// One meta value, when present.
    pub fn meta(&self, key: &str) -> Result<Option<String>, CacheError> {
        let conn = self.connection()?;
        conn.query_row(
            "SELECT value FROM documents_meta WHERE key = ?1",
            params![key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| db_error(&self.path, &error))
    }

    /// Drop every record and meta value (a scope change resets the cache).
    pub fn reset(&self) -> Result<(), CacheError> {
        let conn = self.connection()?;
        conn.execute_batch("DELETE FROM document_records; DELETE FROM documents_meta;")
            .map_err(|error| db_error(&self.path, &error))?;
        Ok(())
    }
}

impl std::fmt::Debug for SqliteDocumentCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteDocumentCache")
            .field("path", &self.path)
            .finish()
    }
}

fn db_error(path: &Path, error: &rusqlite::Error) -> CacheError {
    CacheError::Db {
        path: path.to_path_buf(),
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        // Windows path rules: a test *thread name* can contain `:`, which is
        // illegal in a path — sanitize it.
        let thread = std::thread::current();
        let safe: String = thread
            .name()
            .unwrap_or("test")
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        path.push(format!("ukma-docs-{safe}-{name}-{}.db", std::process::id()));
        path
    }

    fn sample(path: &str) -> DocRecord {
        DocRecord {
            path: path.to_string(),
            media_type: "text/markdown".to_string(),
            size: 10,
            sha256: "a".repeat(64),
            revision: "b".repeat(40),
            document_id: "doc-1".to_string(),
            completeness: "complete".to_string(),
            parser_id: "ukma-markdown".to_string(),
            parser_version: "document/1".to_string(),
            block_count: 1,
            blocks_json: "[{\"id\":\"b1\"}]".to_string(),
            requirements_json: "[]".to_string(),
            created_at: "2026-12-26T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn a_record_round_trips_through_upsert_and_record() {
        let path = temp_path("roundtrip.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        cache.upsert(&sample("docs/a.md")).unwrap();
        let read = cache.record("docs/a.md").unwrap().unwrap();
        assert_eq!(read.path, "docs/a.md");
        assert_eq!(read.block_count, 1);
        assert_eq!(read.blocks_json, "[{\"id\":\"b1\"}]");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_upsert_replaces_the_record_for_the_same_path() {
        let path = temp_path("replace.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        let mut record = sample("docs/a.md");
        cache.upsert(&record).unwrap();
        record.block_count = 7;
        record.sha256 = "c".repeat(64);
        cache.upsert(&record).unwrap();
        let read = cache.record("docs/a.md").unwrap().unwrap();
        assert_eq!(read.block_count, 7);
        assert_eq!(cache.records().unwrap().len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn delete_except_keeps_the_listed_paths_and_removes_the_rest() {
        let path = temp_path("delete.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        cache.upsert(&sample("docs/a.md")).unwrap();
        cache.upsert(&sample("docs/b.md")).unwrap();
        cache
            .upsert(&DocRecord {
                path: "docs/c.md".to_string(),
                ..sample("docs/c.md")
            })
            .unwrap();
        let removed = cache.delete_except(&["docs/a.md".to_string()]).unwrap();
        assert_eq!(removed, 2);
        assert!(cache.record("docs/a.md").unwrap().is_some());
        assert!(cache.record("docs/b.md").unwrap().is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_large_keep_set_keeps_every_listed_path() {
        // RM-C1: a keep-set larger than one chunk used to lose data — the
        // second chunk's DELETE removed the rows the first chunk protected.
        let path = temp_path("large-delete.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        let keep: Vec<String> = (0..1200)
            .map(|index| format!("docs/keep-{index}.md"))
            .collect();
        for entry in &keep {
            cache.upsert(&sample(entry)).unwrap();
        }
        cache.upsert(&sample("docs/drop-1.md")).unwrap();
        cache.upsert(&sample("docs/drop-2.md")).unwrap();

        let removed = cache.delete_except(&keep).unwrap();
        assert_eq!(removed, 2, "only the two unlisted records are removed");
        assert_eq!(cache.records().unwrap().len(), 1200);
        for entry in &keep {
            assert!(cache.record(entry).unwrap().is_some(), "kept {entry}");
        }
        assert!(cache.record("docs/drop-1.md").unwrap().is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_empty_keep_list_clears_every_record() {
        let path = temp_path("clear.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        cache.upsert(&sample("docs/a.md")).unwrap();
        let removed = cache.delete_except(&[]).unwrap();
        assert_eq!(removed, 1);
        assert!(cache.records().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn meta_round_trips_and_reset_clears_both_tables() {
        let path = temp_path("meta.db");
        let cache = SqliteDocumentCache::open(&path).unwrap();
        cache.set_meta("revision", "x").unwrap();
        cache.upsert(&sample("docs/a.md")).unwrap();
        assert_eq!(cache.meta("revision").unwrap().as_deref(), Some("x"));
        cache.reset().unwrap();
        assert!(cache.meta("revision").unwrap().is_none());
        assert!(cache.records().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_newer_schema_file_is_refused_not_reset() {
        let path = temp_path("version.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(DOCUMENTS_DDL).unwrap();
            conn.pragma_update(None, "user_version", DOCUMENTS_SCHEMA_VERSION + 1)
                .unwrap();
        }
        let error = SqliteDocumentCache::open(&path).unwrap_err();
        assert!(matches!(error, CacheError::Version { .. }), "got {error:?}");
        let _ = std::fs::remove_file(&path);
    }
}
