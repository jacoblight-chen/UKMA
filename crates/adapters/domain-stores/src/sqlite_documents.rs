//! Live document persistence: the durable store behind the document domain's
//! [`DocumentPersistencePort`] (one SQLite file, WAL + busy timeout like the
//! other adapters in this crate).
//!
//! This is **not** the init cache (`.ukma/documents.db`, the scan store in
//! `ukma-adapter-sqlite`'s `documents` module):
//! that store holds the parse projection `ukma init` scanned, while this holds
//! the live index's committed mutations so an agent's knowledge survives a
//! restart. The two never share a file.
//!
//! Stated limits (same honesty as the other caches): the store is a durability
//! layer, not a second source of truth ??the artifact bytes on disk (or the
//! remote source) remain the origin, and a record whose JSON payload cannot be
//! read is a named [`DocumentPersistenceError::Corrupt`], never a silent skip.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use document_intelligence::media::{now_secs, rfc3339_utc};
use document_intelligence::service::{
    DocumentPersistenceError, DocumentPersistencePort, PersistedDocument,
};
use rusqlite::{params, Connection};

/// The schema version this module writes (`PRAGMA user_version`).
pub const LIVE_DOCUMENTS_SCHEMA_VERSION: i64 = 1;

/// Writer wait before a lock is an error (the shared-profile stance: readers
/// and writers coexist, a contended writer waits instead of failing fast).
const BUSY_TIMEOUT_MS: u64 = 5_000;

const LIVE_DOCUMENTS_DDL: &str = "
CREATE TABLE IF NOT EXISTS live_documents (
    tenant_id      TEXT NOT NULL,
    project_id     TEXT NOT NULL,
    document_id    TEXT NOT NULL,
    source_uri     TEXT NOT NULL,
    media_type     TEXT NOT NULL,
    content_hash   TEXT NOT NULL,
    revision       TEXT NOT NULL,
    language_hint  TEXT,
    artifact_ref   TEXT NOT NULL,
    completeness   TEXT NOT NULL,
    parser_id      TEXT NOT NULL,
    parser_version TEXT NOT NULL,
    blocks_json    TEXT NOT NULL,
    requirements_json TEXT NOT NULL,
    tags_json      TEXT NOT NULL,
    attrs_json     TEXT NOT NULL,
    artifact       BLOB NOT NULL,
    updated_at     TEXT NOT NULL,
    PRIMARY KEY (tenant_id, project_id, document_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS live_document_tombstones (
    tenant_id   TEXT NOT NULL,
    project_id  TEXT NOT NULL,
    document_id TEXT NOT NULL,
    removed_at  TEXT NOT NULL,
    PRIMARY KEY (tenant_id, project_id, document_id)
) WITHOUT ROWID;
";

/// Why the live document store could not be opened or used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LivePersistenceError {
    /// A filesystem operation failed.
    Io {
        /// What was attempted.
        action: &'static str,
        /// The path involved.
        path: PathBuf,
        /// Safe detail.
        detail: String,
    },
    /// A database operation failed.
    Db {
        /// The database file.
        path: PathBuf,
        /// Safe detail.
        detail: String,
    },
    /// The file was written by a newer schema version.
    Version {
        /// The database file.
        path: PathBuf,
        /// Safe detail.
        detail: String,
    },
    /// A stored payload could not be serialized or deserialized.
    Serialization {
        /// The record involved.
        document_id: String,
        /// Safe detail.
        detail: String,
    },
}

impl std::fmt::Display for LivePersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LivePersistenceError::Io {
                action,
                path,
                detail,
            } => {
                write!(
                    f,
                    "live document store {action} {}: {detail}",
                    path.display()
                )
            }
            LivePersistenceError::Db { path, detail } => {
                write!(f, "live document store {}: {detail}", path.display())
            }
            LivePersistenceError::Version { path, detail } => {
                write!(f, "live document store {}: {detail}", path.display())
            }
            LivePersistenceError::Serialization {
                document_id,
                detail,
            } => {
                write!(f, "live document record {document_id}: {detail}")
            }
        }
    }
}

impl std::error::Error for LivePersistenceError {}

impl From<LivePersistenceError> for DocumentPersistenceError {
    fn from(error: LivePersistenceError) -> Self {
        match error {
            // A record this build cannot read is corrupt; everything else is
            // the store being unavailable (down, locked, full, ??.
            LivePersistenceError::Serialization { .. } => DocumentPersistenceError::Corrupt {
                detail: error.to_string(),
            },
            other => DocumentPersistenceError::Unavailable {
                detail: other.to_string(),
            },
        }
    }
}

/// A [`DocumentPersistencePort`] backed by one SQLite file.
pub struct SqliteDocumentPersistence {
    path: PathBuf,
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for SqliteDocumentPersistence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteDocumentPersistence")
            .field("path", &self.path)
            .finish()
    }
}

impl SqliteDocumentPersistence {
    /// Open (creating if absent) the live document store at `path`.
    ///
    /// A newer schema is a typed [`LivePersistenceError::Version`] rather than
    /// a silent reset, so a downgrade never destroys a newer store.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, LivePersistenceError> {
        let path = path.into();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| LivePersistenceError::Io {
                action: "create",
                path: parent.to_path_buf(),
                detail: error.to_string(),
            })?;
        }
        let conn = Connection::open(&path).map_err(|error| db_error(&path, &error))?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
            .map_err(|error| db_error(&path, &error))?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|error| db_error(&path, &error))?;
        conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS as i64)
            .map_err(|error| db_error(&path, &error))?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|error| db_error(&path, &error))?;
        if version > LIVE_DOCUMENTS_SCHEMA_VERSION {
            return Err(LivePersistenceError::Version {
                path,
                detail: format!(
                    "schema_version {version} is newer than the supported \
                     {LIVE_DOCUMENTS_SCHEMA_VERSION}; delete the file or use a newer ukma"
                ),
            });
        }
        conn.execute_batch(LIVE_DOCUMENTS_DDL)
            .map_err(|error| db_error(&path, &error))?;
        conn.pragma_update(None, "user_version", LIVE_DOCUMENTS_SCHEMA_VERSION)
            .map_err(|error| db_error(&path, &error))?;
        Ok(Self {
            path,
            conn: Mutex::new(conn),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, LivePersistenceError> {
        self.conn.lock().map_err(|_| LivePersistenceError::Db {
            path: self.path.clone(),
            detail: "connection lock poisoned".into(),
        })
    }
}

impl DocumentPersistencePort for SqliteDocumentPersistence {
    fn put_document(&self, record: &PersistedDocument) -> Result<(), DocumentPersistenceError> {
        let conn = self.connection()?;
        let blocks_json = serde_json::to_string(&record.blocks).map_err(|error| {
            LivePersistenceError::Serialization {
                document_id: record.document_id.clone(),
                detail: error.to_string(),
            }
        })?;
        let requirements_json = serde_json::to_string(&record.requirements).map_err(|error| {
            LivePersistenceError::Serialization {
                document_id: record.document_id.clone(),
                detail: error.to_string(),
            }
        })?;
        let tags_json = serde_json::to_string(&record.tags).map_err(|error| {
            LivePersistenceError::Serialization {
                document_id: record.document_id.clone(),
                detail: error.to_string(),
            }
        })?;
        let attrs_json = serde_json::to_string(&record.attrs).map_err(|error| {
            LivePersistenceError::Serialization {
                document_id: record.document_id.clone(),
                detail: error.to_string(),
            }
        })?;
        conn.execute(
            "INSERT OR REPLACE INTO live_documents
                (tenant_id, project_id, document_id, source_uri, media_type,
                 content_hash, revision, language_hint, artifact_ref,
                 completeness, parser_id, parser_version, blocks_json,
                 requirements_json, tags_json, attrs_json, artifact, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                     ?14, ?15, ?16, ?17, ?18)",
            params![
                record.tenant_id,
                record.project_id,
                record.document_id,
                record.source.source_uri,
                record.source.media_type,
                record.source.content_hash,
                record.source.revision,
                record.source.language_hint,
                record.source.artifact_ref,
                record.completeness,
                record.parser_id,
                record.parser_version,
                blocks_json,
                requirements_json,
                tags_json,
                attrs_json,
                record.artifact.as_slice(),
                rfc3339_utc(now_secs()),
            ],
        )
        .map_err(|error| db_error(&self.path, &error))?;
        Ok(())
    }

    fn load_scope(
        &self,
        tenant_id: &str,
        project_id: &str,
    ) -> Result<Vec<PersistedDocument>, DocumentPersistenceError> {
        let conn = self.connection()?;
        let mut statement = conn
            .prepare(
                "SELECT document_id, source_uri, media_type, content_hash, revision,
                        language_hint, artifact_ref, completeness, parser_id,
                        parser_version, blocks_json, requirements_json, tags_json,
                        attrs_json, artifact
                 FROM live_documents
                 WHERE tenant_id = ?1 AND project_id = ?2
                 ORDER BY document_id",
            )
            .map_err(|error| db_error(&self.path, &error))?;
        // The payloads are deserialized outside the row closure so a corrupt
        // record can name itself (the row carries its own document id).
        let rows = statement
            .query_map(params![tenant_id, project_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, Vec<u8>>(14)?,
                ))
            })
            .map_err(|error| db_error(&self.path, &error))?;
        let mut records = Vec::new();
        for row in rows {
            let (
                document_id,
                source_uri,
                media_type,
                content_hash,
                revision,
                language_hint,
                artifact_ref,
                completeness,
                parser_id,
                parser_version,
                blocks_json,
                requirements_json,
                tags_json,
                attrs_json,
                artifact,
            ) = row.map_err(|error| db_error(&self.path, &error))?;
            let blocks: Vec<document_intelligence::domain::DocumentBlock> =
                serde_json::from_str(&blocks_json).map_err(|error| {
                    LivePersistenceError::Serialization {
                        document_id: document_id.clone(),
                        detail: error.to_string(),
                    }
                })?;
            let requirements: Vec<document_intelligence::domain::RequirementCandidate> =
                serde_json::from_str(&requirements_json).map_err(|error| {
                    LivePersistenceError::Serialization {
                        document_id: document_id.clone(),
                        detail: error.to_string(),
                    }
                })?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).map_err(|error| {
                LivePersistenceError::Serialization {
                    document_id: document_id.clone(),
                    detail: error.to_string(),
                }
            })?;
            let attrs: BTreeMap<String, String> =
                serde_json::from_str(&attrs_json).map_err(|error| {
                    LivePersistenceError::Serialization {
                        document_id: document_id.clone(),
                        detail: error.to_string(),
                    }
                })?;
            records.push(PersistedDocument {
                tenant_id: tenant_id.to_string(),
                project_id: project_id.to_string(),
                document_id,
                source: document_intelligence::domain::DocumentSource {
                    source_uri,
                    media_type,
                    content_hash,
                    revision,
                    language_hint,
                    artifact_ref,
                },
                completeness,
                parser_id,
                parser_version,
                blocks,
                requirements,
                tags,
                attrs,
                artifact,
            });
        }
        Ok(records)
    }

    fn put_tombstone(
        &self,
        tenant_id: &str,
        project_id: &str,
        document_id: &str,
    ) -> Result<(), DocumentPersistenceError> {
        let conn = self.connection()?;
        // INSERT OR IGNORE: a tombstone written twice (retry after a failed
        // flush) is the same fact, not an error.
        conn.execute(
            "INSERT OR IGNORE INTO live_document_tombstones
                (tenant_id, project_id, document_id, removed_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![tenant_id, project_id, document_id, rfc3339_utc(now_secs())],
        )
        .map_err(|error| db_error(&self.path, &error))?;
        Ok(())
    }

    fn load_tombstones(
        &self,
        tenant_id: &str,
        project_id: &str,
    ) -> Result<Vec<String>, DocumentPersistenceError> {
        let conn = self.connection()?;
        let mut statement = conn
            .prepare(
                "SELECT document_id FROM live_document_tombstones
                 WHERE tenant_id = ?1 AND project_id = ?2
                 ORDER BY document_id",
            )
            .map_err(|error| db_error(&self.path, &error))?;
        let rows = statement
            .query_map(params![tenant_id, project_id], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|error| db_error(&self.path, &error))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id.map_err(|error| db_error(&self.path, &error))?);
        }
        Ok(ids)
    }
}

fn db_error(path: &Path, error: &rusqlite::Error) -> LivePersistenceError {
    LivePersistenceError::Db {
        path: path.to_path_buf(),
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use document_intelligence::domain::{
        BlockKind, DocumentBlock, DocumentSource, NormativeStrength, ParseStatus,
        RequirementCandidate, RequirementStatus, Span, ValidationState,
    };
    use tempfile::TempDir;

    fn store(name: &str) -> (TempDir, SqliteDocumentPersistence) {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(name).join("documents-live.sqlite");
        let store = SqliteDocumentPersistence::open(&path).expect("opens store");
        (dir, store)
    }

    fn record(document_id: &str) -> PersistedDocument {
        PersistedDocument {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            document_id: document_id.into(),
            source: DocumentSource {
                source_uri: format!("docs/{document_id}.md"),
                media_type: "text/markdown".into(),
                content_hash: "sha256:abc".into(),
                revision: "rev-1".into(),
                language_hint: None,
                artifact_ref: format!("docs/{document_id}.md"),
            },
            blocks: vec![DocumentBlock {
                id: "block-1".into(),
                kind: BlockKind::Paragraph,
                text: Some("the system must persist every record".into()),
                parent_id: None,
                order: 0,
                span: Span {
                    line_start: 1,
                    line_end: 1,
                    byte_start: 0,
                    byte_end: 10,
                },
                level: None,
                language: None,
                parse_status: ParseStatus::Complete,
            }],
            requirements: vec![RequirementCandidate {
                id: "req-1".into(),
                requirement_id: None,
                text: "the system must persist every record".into(),
                normative_strength: NormativeStrength::Must,
                extracted_from: vec!["block-1|sha256:abc".into()],
                confidence: 90,
                verification: ValidationState::Unverified,
                status: RequirementStatus::Candidate,
                revision: "rev-1".into(),
                etag: "\"req-1-candidate\"".into(),
            }],
            completeness: "complete".into(),
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            tags: vec!["spec".to_string(), "v1".to_string()],
            attrs: BTreeMap::from([("owner".to_string(), "team".to_string())]),
            artifact: b"the system must persist every record".to_vec(),
        }
    }

    #[test]
    fn a_record_round_trips_through_the_store() {
        let (_dir, store) = store("roundtrip");
        store.put_document(&record("doc-1")).expect("writes");
        let records = store.load_scope("t1", "p1").expect("loads");
        assert_eq!(records.len(), 1);
        let loaded = &records[0];
        assert_eq!(loaded.document_id, "doc-1");
        assert_eq!(loaded.source.source_uri, "docs/doc-1.md");
        assert_eq!(loaded.blocks.len(), 1);
        assert_eq!(
            loaded.blocks[0].text.as_deref(),
            Some("the system must persist every record")
        );
        assert_eq!(loaded.requirements.len(), 1);
        assert_eq!(loaded.requirements[0].id, "req-1");
        assert_eq!(loaded.tags, vec!["spec".to_string(), "v1".to_string()]);
        assert_eq!(loaded.attrs["owner"], "team");
        assert_eq!(loaded.artifact, b"the system must persist every record");
        assert_eq!(loaded.completeness, "complete");
    }

    #[test]
    fn a_reingest_replaces_the_record() {
        let (_dir, store) = store("replace");
        store.put_document(&record("doc-1")).expect("writes");
        let mut updated = record("doc-1");
        updated.blocks[0].text = Some("the system must replace, not append".into());
        updated.source.revision = "rev-2".into();
        store.put_document(&updated).expect("rewrites");
        let records = store.load_scope("t1", "p1").expect("loads");
        assert_eq!(records.len(), 1, "the upsert replaces, never duplicates");
        assert_eq!(records[0].source.revision, "rev-2");
        assert_eq!(
            records[0].blocks[0].text.as_deref(),
            Some("the system must replace, not append")
        );
    }

    #[test]
    fn a_scope_never_sees_another_scope_records() {
        let (_dir, store) = store("isolation");
        store.put_document(&record("doc-1")).expect("writes");
        let mut other = record("doc-2");
        other.tenant_id = "t2".into();
        store.put_document(&other).expect("writes");
        let t1 = store.load_scope("t1", "p1").expect("loads");
        assert_eq!(t1.len(), 1);
        assert_eq!(t1[0].document_id, "doc-1");
        let t2 = store.load_scope("t2", "p1").expect("loads");
        assert_eq!(t2.len(), 1);
        assert_eq!(t2[0].document_id, "doc-2");
        let empty = store.load_scope("t3", "p3").expect("loads");
        assert!(empty.is_empty());
    }

    #[test]
    fn a_tombstone_is_durable_and_idempotent() {
        let (_dir, store) = store("tombstone");
        store
            .put_tombstone("t1", "p1", "doc-1")
            .expect("writes tombstone");
        // A retry (a failed flush re-writes) is the same fact, not an error.
        store
            .put_tombstone("t1", "p1", "doc-1")
            .expect("a repeated tombstone is ignored");
        let ids = store.load_tombstones("t1", "p1").expect("loads");
        assert_eq!(ids, vec!["doc-1".to_string()]);
        assert!(
            store.load_tombstones("t2", "p1").expect("loads").is_empty(),
            "tombstones do not leak across scopes"
        );
    }

    #[test]
    fn an_unreadable_payload_is_a_named_corrupt_error() {
        let (dir, store) = store("corrupt");
        store.put_document(&record("doc-1")).expect("writes");
        // Corrupt the stored blocks payload behind the adapter's back.
        {
            let conn = store.connection().expect("conn");
            conn.execute(
                "UPDATE live_documents SET blocks_json = '{not json' WHERE document_id = 'doc-1'",
                [],
            )
            .expect("corrupts");
        }
        let error = store
            .load_scope("t1", "p1")
            .expect_err("the corrupt record aborts the scope load");
        assert!(
            matches!(error, DocumentPersistenceError::Corrupt { .. }),
            "the refusal is a named Corrupt: {error:?}"
        );
        let _ = dir;
    }

    #[test]
    fn a_newer_schema_version_is_refused_not_reset() {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join("documents-live.sqlite");
        {
            let conn = Connection::open(&path).expect("creates");
            conn.execute_batch(LIVE_DOCUMENTS_DDL).expect("ddl");
            conn.pragma_update(None, "user_version", LIVE_DOCUMENTS_SCHEMA_VERSION + 1)
                .expect("bumps version");
        }
        let error = SqliteDocumentPersistence::open(&path).expect_err("refuses the newer file");
        assert!(
            matches!(error, LivePersistenceError::Version { .. }),
            "the refusal names the version: {error:?}"
        );
    }

    #[test]
    fn open_creates_the_parent_directory() {
        let dir = TempDir::new().expect("temp dir");
        let path = dir
            .path()
            .join("nested")
            .join("deep")
            .join("documents-live.sqlite");
        let store = SqliteDocumentPersistence::open(&path).expect("opens");
        assert!(path.exists(), "the file exists after open");
        assert!(store.load_scope("t1", "p1").expect("loads").is_empty());
    }
}
