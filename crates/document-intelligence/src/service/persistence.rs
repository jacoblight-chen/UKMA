//! The durability seam for the live document index.
//!
//! The live `DocIndex` map is process state: without a wired port the document
//! domain is the development profile — ingest answers, nothing survives the
//! process. Wiring a [`DocumentPersistencePort`] turns every committed mutation
//! into a durable record (the gateway flushes it after each successful mutating
//! operation, the M9-S01 boundary), and `restore_scope` replays a scope's
//! records at boot so an agent's knowledge outlives a restart.
//!
//! The port speaks plain domain types only (blocks, candidates, bytes): the
//! domain never learns that a database exists, and the adapter owns every
//! storage detail (schema, serialization, concurrency).

use super::*;

/// Why a persistence operation could not run. The port is database-agnostic:
/// the adapter maps its own storage errors into these two shapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentPersistenceError {
    /// The store could not be reached, written, or read.
    Unavailable {
        /// Safe detail naming the failure.
        detail: String,
    },
    /// The store holds a record this build cannot read (corrupt or newer).
    Corrupt {
        /// Safe detail naming the record.
        detail: String,
    },
}

impl std::fmt::Display for DocumentPersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocumentPersistenceError::Unavailable { detail } => {
                write!(f, "document store unavailable: {detail}")
            }
            DocumentPersistenceError::Corrupt { detail } => {
                write!(f, "document store record unreadable: {detail}")
            }
        }
    }
}

/// One live document record as the persistence port sees it — plain domain
/// types only, no storage shape.
#[derive(Debug, Clone)]
pub struct PersistedDocument {
    /// Owning tenant.
    pub tenant_id: String,
    /// Owning project.
    pub project_id: String,
    /// The document id the live index keys on.
    pub document_id: String,
    /// The source descriptor (URI, media type, hash, revision).
    pub source: DocumentSource,
    /// The parsed blocks.
    pub blocks: Vec<DocumentBlock>,
    /// The extracted requirement candidates.
    pub requirements: Vec<RequirementCandidate>,
    /// The completeness string (`complete` / `partial` / `unsupported`).
    pub completeness: String,
    /// The parser id recorded at commit time.
    pub parser_id: String,
    /// The parser version recorded at commit time.
    pub parser_version: String,
    /// Content metadata tags (ADR-108, S09).
    pub tags: Vec<String>,
    /// Content metadata attributes (ADR-108, S09).
    pub attrs: BTreeMap<String, String>,
    /// Retained artifact bytes for `get_source_span` (empty when the record
    /// carries none — the blocks still answer, the span view stays empty).
    pub artifact: Vec<u8>,
}

/// Port: durable storage for the live document index.
///
/// A deployment that wires one gets ingest durability across restarts; without
/// one the live index is process-scoped. The gateway flushes committed
/// mutations through the port (fail-open at the flush boundary, logged), and
/// the deployment replays a scope at boot with `restore_scope`.
pub trait DocumentPersistencePort: Send + Sync {
    /// Upsert one document record (a re-ingest of the same document replaces
    /// it — the import semantics are upsert, not append).
    fn put_document(
        &self,
        record: &PersistedDocument,
    ) -> std::result::Result<(), DocumentPersistenceError>;
    /// Load every record of one scope.
    fn load_scope(
        &self,
        tenant_id: &str,
        project_id: &str,
    ) -> std::result::Result<Vec<PersistedDocument>, DocumentPersistenceError>;
    /// Record that a document was removed, so a restart does not resurrect it.
    fn put_tombstone(
        &self,
        tenant_id: &str,
        project_id: &str,
        document_id: &str,
    ) -> std::result::Result<(), DocumentPersistenceError>;
    /// Load the removed document ids of one scope.
    fn load_tombstones(
        &self,
        tenant_id: &str,
        project_id: &str,
    ) -> std::result::Result<Vec<String>, DocumentPersistenceError>;
}

/// What a `restore_scope` pass placed into the live index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoreReport {
    /// Documents replayed into the live index.
    pub restored: usize,
    /// Tombstones honoured (removed documents that stay removed).
    pub tombstoned: usize,
}

impl DocumentService {
    /// Attach a persistence port after construction. The live index is built
    /// before the deployment knows its store, so the port is attachable; a
    /// second attach is refused (two stores would split the durability truth).
    ///
    /// Returns `true` when the port was attached, `false` when one is already
    /// attached.
    pub fn attach_persistence(&self, port: Arc<dyn DocumentPersistencePort>) -> bool {
        let mut slot = self
            .persistence
            .lock()
            .expect("document persistence slot poisoned");
        if slot.is_some() {
            return false;
        }
        *slot = Some(port);
        true
    }

    /// Whether a persistence port is attached (the gateway registers its
    /// post-commit flush on this).
    pub fn is_persistent(&self) -> bool {
        self.persistence
            .lock()
            .expect("document persistence slot poisoned")
            .is_some()
    }

    /// The attached port, if any.
    fn persistence_port(&self) -> Option<Arc<dyn DocumentPersistencePort>> {
        self.persistence
            .lock()
            .expect("document persistence slot poisoned")
            .clone()
    }

    /// Write every document mutated since the last flush through the port,
    /// then every pending tombstone. Returns how many records were written.
    ///
    /// The dirty sets are **taken** (not cloned-then-cleared) under the lock:
    /// a mutation that commits while the store write is in flight marks itself
    /// dirty again, so the next flush writes it — a clear-based flush would
    /// erase that mark and silently drop the mutation's durability. On any
    /// write failure every taken mark is put back, so the next flush retries
    /// the whole set (the upsert makes the retry safe). Without a port this is
    /// `Ok(0)` — the caller (the gateway) only registers the flush when one is
    /// attached.
    pub fn flush_persistence(&self) -> Result<usize> {
        let Some(port) = self.persistence_port() else {
            return Ok(0);
        };
        // Take the dirty sets under the lock and build the records from them,
        // then write outside the lock (a store write must never hold the
        // service lock).
        let (records, removed): (Vec<PersistedDocument>, BTreeMap<String, ScopeRef>) = {
            let mut state = self.lock();
            let dirty = std::mem::take(&mut state.dirty_docs);
            let records = dirty
                .iter()
                .filter_map(|id| state.documents.get(id).map(persisted_of))
                .collect();
            let removed = std::mem::take(&mut state.dirty_removed);
            (records, removed)
        };
        match write_persisted_records(port.as_ref(), &records, &removed) {
            Ok(()) => Ok(records.len() + removed.len()),
            Err(error) => {
                // Put every taken mark back so the next flush retries.
                let mut state = self.lock();
                for record in &records {
                    state.dirty_docs.insert(record.document_id.clone());
                }
                for (document_id, scope) in &removed {
                    state
                        .dirty_removed
                        .insert(document_id.clone(), scope.clone());
                }
                Err(error)
            }
        }
    }

    /// Replay one scope's persisted records into the live index at boot.
    ///
    /// Tombstoned documents stay removed (the deletion is observable across
    /// restarts). A record the domain cannot represent aborts the pass with a
    /// named error — records before it are already upserted, and `import_source`
    /// is an upsert, so re-running the pass after a fix is safe. Restored
    /// records are already persisted: they are dropped from the dirty set so
    /// the next flush does not rewrite them.
    ///
    /// Without an attached port this is `Ok(RestoreReport { 0, 0 })` — the same
    /// stance as the init-documents bridge for a root without the cache.
    pub fn restore_scope(&self, tenant_id: &str, project_id: &str) -> Result<RestoreReport> {
        let Some(port) = self.persistence_port() else {
            return Ok(RestoreReport {
                restored: 0,
                tombstoned: 0,
            });
        };
        let tombstones: BTreeSet<String> = port
            .load_tombstones(tenant_id, project_id)
            .map_err(|error| persistence_failed(&error))?
            .into_iter()
            .collect();
        let records = port
            .load_scope(tenant_id, project_id)
            .map_err(|error| persistence_failed(&error))?;
        let scope = ScopeRef {
            tenant_id: tenant_id.into(),
            project_id: project_id.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        };
        let mut restored = 0usize;
        for record in records {
            if tombstones.contains(&record.document_id) {
                continue;
            }
            let document_id = self.import_source(ImportedSource {
                document_id: record.document_id.clone(),
                scope: scope.clone(),
                source: record.source.clone(),
                blocks: record.blocks.clone(),
                requirements: record.requirements.clone(),
                parser_id: record.parser_id.clone(),
                parser_version: record.parser_version.clone(),
                completeness: record.completeness.clone(),
                tags: record.tags.clone(),
                attrs: record.attrs.clone(),
                artifact: record.artifact.clone(),
            })?;
            let mut state = self.lock();
            state.dirty_docs.remove(&document_id);
            restored += 1;
        }
        Ok(RestoreReport {
            restored,
            tombstoned: tombstones.len(),
        })
    }
}

/// Map one live index entry onto its persisted shape.
fn persisted_of(index: &DocIndex) -> PersistedDocument {
    PersistedDocument {
        tenant_id: index.scope.tenant_id.clone(),
        project_id: index.scope.project_id.clone(),
        document_id: index.document_id.clone(),
        source: index.source.clone(),
        blocks: index.blocks.clone(),
        requirements: index.requirements.values().cloned().collect(),
        completeness: index.completeness.as_str().to_string(),
        parser_id: index.parser_id.clone(),
        parser_version: index.parser_version.clone(),
        tags: index.tags.iter().cloned().collect(),
        attrs: index.attrs.clone(),
        artifact: index.artifact.clone(),
    }
}

/// Write the taken records and tombstones through the port. The first failure
/// stops the pass (the caller puts every mark back for the retry).
fn write_persisted_records(
    port: &dyn DocumentPersistencePort,
    records: &[PersistedDocument],
    removed: &BTreeMap<String, ScopeRef>,
) -> Result<()> {
    for record in records {
        port.put_document(record)
            .map_err(|error| persistence_failed(&error))?;
    }
    for (document_id, scope) in removed {
        port.put_tombstone(&scope.tenant_id, &scope.project_id, document_id)
            .map_err(|error| persistence_failed(&error))?;
    }
    Ok(())
}

/// Map a port error onto the service's error surface.
fn persistence_failed(error: &DocumentPersistenceError) -> DocumentError {
    DocumentError::PersistenceFailed {
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{BlockKind, DocSourceSummary, ListDocSources, ParseStatus, Span};
    use crate::parsers::DocumentParsers;
    use ukma_contracts::{Consistency, RequestContext};

    /// The fake store's state: records, tombstones and a failure switch.
    #[derive(Default)]
    struct FakeStore {
        documents: BTreeMap<String, PersistedDocument>,
        tombstones: BTreeMap<String, Vec<String>>,
        fail_puts: bool,
        puts: usize,
    }

    impl FakeStore {
        fn key(tenant: &str, project: &str, document: &str) -> String {
            format!("{tenant}/{project}/{document}")
        }
    }

    /// A port over interior mutability so the test can hold the service and
    /// the store at once.
    #[derive(Default)]
    struct SharedFakePort {
        inner: Mutex<FakeStore>,
    }

    impl DocumentPersistencePort for SharedFakePort {
        fn put_document(
            &self,
            record: &PersistedDocument,
        ) -> std::result::Result<(), DocumentPersistenceError> {
            let mut inner = self.inner.lock().expect("fake port poisoned");
            if inner.fail_puts {
                return Err(DocumentPersistenceError::Unavailable {
                    detail: "the fake store is down".into(),
                });
            }
            inner.puts += 1;
            inner.documents.insert(
                FakeStore::key(&record.tenant_id, &record.project_id, &record.document_id),
                record.clone(),
            );
            Ok(())
        }
        fn load_scope(
            &self,
            tenant_id: &str,
            project_id: &str,
        ) -> std::result::Result<Vec<PersistedDocument>, DocumentPersistenceError> {
            let inner = self.inner.lock().expect("fake port poisoned");
            Ok(inner
                .documents
                .iter()
                .filter(|(key, _)| key.starts_with(&format!("{tenant_id}/{project_id}/")))
                .map(|(_, record)| record.clone())
                .collect())
        }
        fn put_tombstone(
            &self,
            tenant_id: &str,
            project_id: &str,
            document_id: &str,
        ) -> std::result::Result<(), DocumentPersistenceError> {
            let mut inner = self.inner.lock().expect("fake port poisoned");
            if inner.fail_puts {
                return Err(DocumentPersistenceError::Unavailable {
                    detail: "the fake store is down".into(),
                });
            }
            inner
                .tombstones
                .entry(FakeStore::key(tenant_id, project_id, ""))
                .or_default()
                .push(document_id.to_string());
            Ok(())
        }
        fn load_tombstones(
            &self,
            tenant_id: &str,
            project_id: &str,
        ) -> std::result::Result<Vec<String>, DocumentPersistenceError> {
            let inner = self.inner.lock().expect("fake port poisoned");
            Ok(inner
                .tombstones
                .get(&FakeStore::key(tenant_id, project_id, ""))
                .cloned()
                .unwrap_or_default())
        }
    }

    fn service() -> (Arc<DocumentService>, Arc<SharedFakePort>) {
        let port = Arc::new(SharedFakePort::default());
        let service = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        );
        assert!(service.attach_persistence(Arc::clone(&port) as _));
        (Arc::new(service), port)
    }

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "req-persist".into(),
            trace_id: "trace-persist".into(),
            scope: ScopeRef {
                tenant_id: "t1".into(),
                project_id: "p1".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "tester".into(),
            scopes: vec!["document:read".into(), "document:index".into()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn imported(document_id: &str) -> ImportedSource {
        ImportedSource {
            document_id: document_id.into(),
            scope: ScopeRef {
                tenant_id: "t1".into(),
                project_id: "p1".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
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
                text: Some("the system must persist every import".into()),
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
            requirements: Vec::new(),
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            completeness: "complete".into(),
            tags: vec!["spec".to_string()],
            attrs: BTreeMap::from([("owner".to_string(), "team".to_string())]),
            artifact: b"the system must persist every import".to_vec(),
        }
    }

    #[test]
    fn a_second_attach_is_refused() {
        let service = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        );
        let port = Arc::new(SharedFakePort::default());
        assert!(service.attach_persistence(Arc::clone(&port) as _));
        assert!(
            !service.attach_persistence(Arc::clone(&port) as _),
            "a second store would split the durability truth"
        );
    }

    #[test]
    fn an_import_marks_the_document_dirty_and_a_flush_persists_it() {
        let (service, port) = service();
        service.import_source(imported("doc-1")).expect("imports");
        assert!(
            port.inner.lock().expect("fake").puts == 0,
            "the import alone does not write"
        );
        let written = service.flush_persistence().expect("flushes");
        assert_eq!(written, 1);
        let stored = port
            .inner
            .lock()
            .expect("fake")
            .documents
            .get("t1/p1/doc-1")
            .cloned()
            .expect("the record is stored");
        assert_eq!(stored.blocks.len(), 1);
        assert_eq!(stored.tags, vec!["spec".to_string()]);
        assert_eq!(stored.attrs["owner"], "team");
        assert!(!stored.artifact.is_empty(), "the bytes survive");
        // The dirty set is cleared: a second flush writes nothing.
        assert_eq!(service.flush_persistence().expect("flushes"), 0);
    }

    #[test]
    fn a_failed_flush_keeps_the_dirty_set_for_the_retry() {
        let (service, port) = service();
        service.import_source(imported("doc-2")).expect("imports");
        port.inner.lock().expect("fake").fail_puts = true;
        let error = service.flush_persistence().expect_err("the store is down");
        assert!(
            matches!(error, DocumentError::PersistenceFailed { .. }),
            "the refusal names the failure: {error:?}"
        );
        port.inner.lock().expect("fake").fail_puts = false;
        assert_eq!(
            service.flush_persistence().expect("retries"),
            1,
            "the dirty set survived the failure"
        );
    }

    #[test]
    fn a_restore_replays_the_scope_and_honours_tombstones() {
        let (_, port) = {
            let (service, port) = service();
            service.import_source(imported("doc-a")).expect("imports");
            service.import_source(imported("doc-b")).expect("imports");
            service.flush_persistence().expect("flushes");
            (service, port)
        };
        // A removal tombstone for doc-b, as a restart would see it.
        port.inner
            .lock()
            .expect("fake")
            .tombstones
            .insert("t1/p1/".into(), vec!["doc-b".to_string()]);

        // A fresh service over the same store: restore brings the scope back.
        let fresh = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        );
        assert!(fresh.attach_persistence(Arc::clone(&port) as _));
        let report = fresh.restore_scope("t1", "p1").expect("restores");
        assert_eq!(report.restored, 1, "doc-b is tombstoned, doc-a replays");
        assert_eq!(report.tombstoned, 1);
        let page = fresh
            .list_doc_sources(
                &ctx(),
                &ListDocSources {
                    page: crate::domain::PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("lists");
        let ids: Vec<&DocSourceSummary> = page.items.iter().collect();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].document_id, "doc-a");
    }

    #[test]
    fn a_restore_is_invisible_across_scopes() {
        let (service, _port) = service();
        service.import_source(imported("doc-c")).expect("imports");
        service.flush_persistence().expect("flushes");
        let other = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        );
        let report = other.restore_scope("t2", "p2").expect("restores");
        assert_eq!(report.restored, 0, "another scope sees nothing");
    }

    #[test]
    fn a_service_without_a_port_flushes_and_restores_as_noops() {
        let service = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        );
        assert!(!service.is_persistent());
        assert_eq!(service.flush_persistence().expect("noop flush"), 0);
        let report = service.restore_scope("t1", "p1").expect("noop restore");
        assert_eq!(report.restored, 0);
        assert_eq!(report.tombstoned, 0);
    }
}
