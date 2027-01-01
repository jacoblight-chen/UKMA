//! Durable full-text store for the SQLite profile.
//!
//! Indexed documents live in a real SQL table (`fts_doc`) inside real
//! transactions, so the index survives process restarts and is inspectable by
//! any SQLite tool. Search runs over an in-process BM25 index that is loaded
//! from the table at open (the same scoring semantics as the reference
//! in-memory adapter — the documents, not the scoring, became durable).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};
use storage_ports::capabilities::{
    AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::error::{io_error, PortResult, StorageError};
use storage_ports::testing::InMemoryFullText;
use storage_ports::{validate_scope, FullTextDoc, FullTextPort};
use ukma_contracts::ScopeRef;

/// The DDL of the full-text table (idempotent).
const DDL: &str = "
CREATE TABLE IF NOT EXISTS fts_doc (
    scope    TEXT NOT NULL,
    analyzer TEXT NOT NULL,
    id       TEXT NOT NULL,
    revision TEXT NOT NULL,
    fields   TEXT NOT NULL,
    PRIMARY KEY (scope, analyzer, id)
);
";

fn internal(message: impl Into<String>) -> StorageError {
    StorageError::Internal(message.into())
}

fn lock_error() -> StorageError {
    StorageError::Internal("sqlite full-text store lock poisoned".to_string())
}

fn to_internal(error: rusqlite::Error) -> StorageError {
    StorageError::Internal(format!("sqlite: {error}"))
}

fn scope_key(scope: &ScopeRef) -> String {
    storage_ports::scope_key(scope)
}

/// Rewrite legacy three-component `fts_doc` scope keys to the canonical
/// six-component key (RM-C2; one-time, idempotent). `OR IGNORE` keeps a
/// collision visible as an un-migrated row rather than overwriting the
/// canonical row.
fn rekey_legacy_fts_scopes(connection: &Connection) -> std::result::Result<usize, rusqlite::Error> {
    let mut migrated = 0;
    let legacy: Vec<String> = {
        let mut statement = connection.prepare("SELECT DISTINCT scope FROM fts_doc")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.filter_map(std::result::Result::ok)
            .filter(|scope| storage_ports::rekey_legacy_scope_key(scope).is_some())
            .collect()
    };
    for old in legacy {
        let Some(new) = storage_ports::rekey_legacy_scope_key(&old) else {
            continue;
        };
        migrated += connection.execute(
            "UPDATE OR IGNORE fts_doc SET scope = ?1 WHERE scope = ?2",
            params![new, old],
        )?;
    }
    Ok(migrated)
}

/// Durable full-text store: `FullTextPort` over a SQL table with an
/// in-process search index loaded at open.
pub struct SqliteFullTextStore {
    connection: Mutex<Connection>,
    index: Mutex<InMemoryFullText>,
}

impl SqliteFullTextStore {
    /// Open (creating if absent) the store and load the index from disk.
    pub fn open(path: impl AsRef<Path>) -> PortResult<Self> {
        let path = path.as_ref().to_path_buf();
        let connection = Connection::open(&path).map_err(|error| {
            io_error(
                &path,
                std::io::Error::other(format!("cannot open sqlite full-text store: {error}")),
            )
        })?;
        crate::configure_connection(&connection).map_err(to_internal)?;
        connection.execute_batch(DDL).map_err(to_internal)?;
        rekey_legacy_fts_scopes(&connection).map_err(to_internal)?;
        let store = Self {
            connection: Mutex::new(connection),
            index: Mutex::new(InMemoryFullText::new()),
        };
        store.load_index()?;
        Ok(store)
    }

    /// Load the durable table into the in-process index.
    fn load_index(&self) -> PortResult<()> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let rows: Vec<(String, String, String, String, String)> = connection
            .prepare("SELECT scope, analyzer, id, revision, fields FROM fts_doc")
            .map_err(to_internal)?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .map_err(to_internal)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(to_internal)?;
        drop(connection);
        let index = self.index.lock().map_err(|_| lock_error())?;
        for (scope, analyzer, id, revision, fields) in rows {
            // RM-C2: unpack the SAME shape the store writes — the six-field
            // canonical key, with the legacy three-field key rekeyed by the
            // shared rule. Writing a row under six fields and reading it back
            // as three dropped workspace/agent/session, so after a restart the
            // scope match never fired again (a silent search miss).
            let canonical = storage_ports::rekey_legacy_scope_key(&scope).unwrap_or(scope);
            let scope_ref = storage_ports::scope_from_key(&canonical).ok_or_else(|| {
                internal(format!(
                    "stored full-text scope `{canonical}` is not a canonical scope key"
                ))
            })?;
            let fields: BTreeMap<String, String> =
                serde_json::from_str(&fields).map_err(|error| {
                    internal(format!("stored full-text fields are not JSON: {error}"))
                })?;
            index.index(
                &scope_ref,
                &analyzer,
                &FullTextDoc {
                    id,
                    revision,
                    fields,
                },
            )?;
        }
        Ok(())
    }
}

impl FullTextPort for SqliteFullTextStore {
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()> {
        validate_scope(scope)?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "INSERT INTO fts_doc (scope, analyzer, id, revision, fields) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(scope, analyzer, id) DO UPDATE SET
                     revision = excluded.revision,
                     fields = excluded.fields",
                params![
                    scope_key(scope),
                    analyzer,
                    doc.id,
                    doc.revision,
                    serde_json::to_string(&doc.fields)
                        .map_err(|error| internal(format!("cannot serialize fields for `{}`: {error}", doc.id)))?
                ],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        drop(connection);
        self.index
            .lock()
            .map_err(|_| lock_error())?
            .index(scope, analyzer, doc)
    }

    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "DELETE FROM fts_doc WHERE scope = ?1 AND analyzer = ?2 AND id = ?3",
                params![scope_key(scope), analyzer, id],
            )
            .map_err(to_internal)?;
        drop(connection);
        self.index
            .lock()
            .map_err(|_| lock_error())?
            .delete(scope, analyzer, id)
    }

    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<storage_ports::FullTextHit>> {
        validate_scope(scope)?;
        self.index
            .lock()
            .map_err(|_| lock_error())?
            .search(scope, analyzer, field, query, limit)
    }

    fn analyzers(&self) -> Vec<String> {
        // The trait signature cannot return an error; a poisoned lock is
        // unrecoverable and panics (the same contract as the engine's
        // count helpers).
        ukma_types::lock::lock_recover(&self.index).analyzers()
    }
}

impl CapabilityProbe for SqliteFullTextStore {
    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            adapter_id: "sqlite-fulltext".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Sql,
            logical_contract_version: "1.2.3".to_string(),
            adapter_schema_version: "1".to_string(),
            supported_ports: vec!["FullTextPort".to_string()],
            transaction_scope: TransactionScope::SingleKey,
            atomic_batch: false,
            write_idempotency: false,
            compare_and_swap: false,
            typed_key_equality: false,
            snapshot_reads: false,
            acl_filtering: true,
            stable_cursor: false,
            native_graph_traversal: false,
            vector_filters: false,
            // Honest ids (ML-B2): the engine is `InMemoryFullText`
            // (Unicode-lowercase + CJK bigrams), not ICU/jieba.
            fulltext_analyzers: vec!["unicode-lower-v1".to_string(), "cjk-bigram-v1".to_string()],
            durable_outbox: false,
            durable_canonical_transaction: false,
            delete_tombstone: false,
            backup_restore: false,
            max_batch_size: 1000,
            available: true,
            unavailable_reason: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("ukma-sqlite-fts-{}-{tag}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
        path
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    fn scope(tenant: &str, project: &str) -> ScopeRef {
        ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: project.to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn doc(id: &str, body: &str) -> FullTextDoc {
        FullTextDoc {
            id: id.into(),
            revision: "r1".into(),
            fields: BTreeMap::from([("body".to_string(), body.to_string())]),
        }
    }

    #[test]
    fn indexed_documents_survive_a_restart() {
        let path = temp_path("persist");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteFullTextStore::open(&path).unwrap();
            store
                .index(
                    &scope,
                    "icu-v1",
                    &doc("d1", "the graph engine stores nodes"),
                )
                .unwrap();
            store
                .index(
                    &scope,
                    "icu-v1",
                    &doc("d2", "vector search scans embeddings"),
                )
                .unwrap();
        }
        let store = SqliteFullTextStore::open(&path).unwrap();
        assert_eq!(
            store
                .search(&scope, "icu-v1", None, "graph", 10)
                .unwrap()
                .len(),
            1,
            "the graph document must survive a restart"
        );
        assert_eq!(
            store
                .search(&scope, "icu-v1", Some("body"), "embeddings", 10)
                .unwrap()
                .len(),
            1,
            "fielded search must work after a restart"
        );
        cleanup(&path);
    }

    #[test]
    fn a_six_dimension_scope_survives_a_restart() {
        // RM-C2: writing a row under six fields and replaying it as three
        // dropped workspace/agent/session, so the scope match never fired
        // again after a restart (a silent search miss).
        let path = temp_path("six-dim");
        let scope = ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-1".into(),
            repo_id: Some("repo-1".into()),
            workspace_id: Some("ws-1".into()),
            agent_id: Some("agent-1".into()),
            session_id: Some("session-1".into()),
        };
        {
            let store = SqliteFullTextStore::open(&path).unwrap();
            store
                .index(
                    &scope,
                    "icu-v1",
                    &doc("d1", "the graph engine stores nodes"),
                )
                .unwrap();
        }
        let store = SqliteFullTextStore::open(&path).unwrap();
        assert_eq!(
            store
                .search(&scope, "icu-v1", None, "graph", 10)
                .unwrap()
                .len(),
            1,
            "the six-dimension scope must still match after a restart"
        );
        cleanup(&path);
    }

    #[test]
    fn a_legacy_three_part_scope_row_is_rekeyed_on_open() {
        // Negative path: a row written before the six-field key is rekeyed on
        // open, still matches, and survives a second open unchanged.
        let path = temp_path("legacy");
        {
            let connection = Connection::open(&path).unwrap();
            connection.execute_batch(DDL).unwrap();
            let legacy_scope = "tenant-a\u{1f}project-1\u{1f}";
            let fields = serde_json::json!({ "body": "the graph engine stores nodes" }).to_string();
            connection
                .execute(
                    "INSERT INTO fts_doc (scope, analyzer, id, revision, fields)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![legacy_scope, "icu-v1", "d1", "r1", fields],
                )
                .unwrap();
        }
        let scope = scope("tenant-a", "project-1");
        let store = SqliteFullTextStore::open(&path).unwrap();
        assert_eq!(
            store
                .search(&scope, "icu-v1", None, "graph", 10)
                .unwrap()
                .len(),
            1,
            "the legacy row is readable under the canonical scope"
        );
        let connection = Connection::open(&path).unwrap();
        let stored: String = connection
            .query_row("SELECT scope FROM fts_doc", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, storage_ports::scope_key(&scope));
        drop(connection);
        drop(store);
        // A second open is idempotent: still one row, same key.
        let reopened = SqliteFullTextStore::open(&path).unwrap();
        assert_eq!(
            reopened
                .search(&scope, "icu-v1", None, "graph", 10)
                .unwrap()
                .len(),
            1
        );
        cleanup(&path);
    }

    #[test]
    fn deletes_persist_across_reopen() {
        let path = temp_path("delete");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteFullTextStore::open(&path).unwrap();
            store
                .index(&scope, "icu-v1", &doc("gone", "ephemeral content"))
                .unwrap();
            store.delete(&scope, "icu-v1", "gone").unwrap();
        }
        let store = SqliteFullTextStore::open(&path).unwrap();
        assert!(store
            .search(&scope, "icu-v1", None, "ephemeral", 10)
            .unwrap()
            .is_empty());
        cleanup(&path);
    }

    #[test]
    fn reindex_replaces_the_stored_revision() {
        let path = temp_path("reindex");
        let scope = scope("tenant-a", "project-1");
        let store = SqliteFullTextStore::open(&path).unwrap();
        store
            .index(&scope, "icu-v1", &doc("d1", "old text"))
            .unwrap();
        let mut updated = doc("d1", "brand new text");
        updated.revision = "r2".into();
        store.index(&scope, "icu-v1", &updated).unwrap();
        let hits = store.search(&scope, "icu-v1", None, "brand", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].revision, "r2",
            "the revision must follow the document"
        );
        cleanup(&path);
    }

    #[test]
    fn negative_paths_refuse_instead_of_degrading() {
        let path = temp_path("negative");
        let sc = scope("tenant-a", "project-1");
        let store = SqliteFullTextStore::open(&path).unwrap();
        store.index(&sc, "icu-v1", &doc("d1", "content")).unwrap();
        // limit = 0 is an invalid argument.
        assert!(matches!(
            store.search(&sc, "icu-v1", None, "content", 0),
            Err(StorageError::InvalidArgument { .. })
        ));
        // An empty scope is refused at the boundary.
        let empty = scope("", "project-1");
        assert!(store.index(&empty, "icu-v1", &doc("d2", "x")).is_err());
        cleanup(&path);
    }

    #[test]
    fn scopes_are_isolated_and_never_leak() {
        let path = temp_path("scope");
        let own = scope("tenant-a", "project-1");
        let foreign = scope("tenant-z", "project-1");
        let store = SqliteFullTextStore::open(&path).unwrap();
        store
            .index(&own, "icu-v1", &doc("d1", "secret project content"))
            .unwrap();
        assert!(store
            .search(&foreign, "icu-v1", None, "secret", 10)
            .unwrap()
            .is_empty());
        cleanup(&path);
    }
}
