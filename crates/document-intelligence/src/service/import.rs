//! Imported document sources: the seam for document records that live
//! outside the live ingest path — e.g. the `.ukma/documents.db` cache
//! `ukma init` writes, which a server reads at boot and imports here.
//!
//! The domain sees plain types only (blocks, candidates, artifact bytes);
//! where a record came from is the bridge's business, never the domain's.
//! The import is an upsert: the bridge re-runs on every boot, so a changed
//! record must become visible, not be refused.

use super::*;

/// One document to place into the live service without re-running ingest.
#[derive(Clone)]
pub struct ImportedSource {
    /// The document id the record carries (the import keys on it).
    pub document_id: String,
    /// The scope the document belongs to.
    pub scope: ScopeRef,
    /// The source descriptor (URI, media type, hash, revision).
    pub source: DocumentSource,
    /// The parsed blocks.
    pub blocks: Vec<DocumentBlock>,
    /// The requirement candidates extracted at scan time.
    pub requirements: Vec<RequirementCandidate>,
    /// The parser id recorded at scan time.
    pub parser_id: String,
    /// The parser version recorded at scan time.
    pub parser_version: String,
    /// The record's completeness string
    /// (`complete` / `partial` / `unsupported`).
    pub completeness: String,
    /// Artifact bytes retained for `get_source_span` (empty when the record
    /// carries none — the blocks still answer, the span view stays empty).
    pub artifact: Vec<u8>,
    /// Content metadata tags (ADR-108, S09); empty when the record carries
    /// none.
    pub tags: Vec<String>,
    /// Content metadata attributes (ADR-108, S09); empty when the record
    /// carries none.
    pub attrs: BTreeMap<String, String>,
}

impl DocumentService {
    /// Place an imported document into the live index; returns the document id.
    ///
    /// An empty id or source URI, or a completeness the domain does not know,
    /// is refused with `InvalidArgument` naming the field — a record that
    /// cannot be represented is never half-imported.
    pub fn import_source(&self, imported: ImportedSource) -> Result<String> {
        if imported.document_id.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "document_id",
                reason: "must be non-empty".into(),
            });
        }
        if imported.source.source_uri.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "source_uri",
                reason: "must be non-empty".into(),
            });
        }
        let completeness = match imported.completeness.as_str() {
            "complete" => DocCompleteness::Complete,
            "partial" => DocCompleteness::Partial,
            "unsupported" => DocCompleteness::Unsupported,
            other => {
                return Err(DocumentError::InvalidArgument {
                    field: "completeness",
                    reason: format!("unknown value {other:?}"),
                })
            }
        };
        let mut requirements: BTreeMap<String, RequirementCandidate> = BTreeMap::new();
        for candidate in imported.requirements {
            requirements.insert(candidate.id.clone(), candidate);
        }
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let mut hasher = Sha256::new();
        hasher.update(
            format!(
                "import|{}|{}|{}|{}",
                imported.scope.tenant_id, imported.scope.project_id, imported.document_id, sequence
            )
            .as_bytes(),
        );
        let hex: String = hasher
            .finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let generation = format!("gen-{hex}");
        let block_count = imported.blocks.len();
        let mut index = DocIndex {
            scope: imported.scope.clone(),
            document_id: imported.document_id.clone(),
            source: imported.source.clone(),
            blocks: imported.blocks,
            diagnostics: Vec::new(),
            anchors: Vec::new(),
            links: Vec::new(),
            completeness,
            parser_id: imported.parser_id,
            parser_version: imported.parser_version,
            requirements,
            etag: format!("\"etag-{}-{}\"", imported.document_id, block_count),
            stale: false,
            generation: generation.clone(),
            artifact: imported.artifact,
            media: None,
            tags: imported.tags.iter().cloned().collect(),
            attrs: imported.attrs.clone(),
            unparsed_count: 0,
            metadata_revision: 0,
        };
        index.recompute_unparsed_count();
        let document_id = index.document_id.clone();
        state.documents.insert(document_id.clone(), index);
        // An import is a committed mutation: mark it for the persistence
        // flush so a runtime import survives a restart like an ingest does.
        state.dirty_docs.insert(document_id.clone());
        state.generation.publish(&generation);
        Ok(document_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::PageRequest;
    use crate::domain::{
        BlockKind, NormativeStrength, ParseStatus, RequirementStatus, ValidationState,
    };
    use crate::parsers::DocumentParsers;
    use crate::service::InMemoryDocuments;
    use ukma_contracts::{Consistency, RequestContext};

    fn service() -> DocumentService {
        DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )
    }

    fn ctx(tenant: &str, project: &str, scopes: &[&str]) -> RequestContext {
        RequestContext {
            request_id: "req-import".into(),
            trace_id: "trace-import".into(),
            scope: ScopeRef {
                tenant_id: tenant.into(),
                project_id: project.into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "importer".into(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn read_ctx() -> RequestContext {
        ctx("t1", "p1", &["document:read", "document:index"])
    }

    fn block(id: &str, text: &str) -> DocumentBlock {
        DocumentBlock {
            id: id.into(),
            kind: BlockKind::Paragraph,
            text: Some(text.into()),
            parent_id: None,
            order: 0,
            span: Span {
                line_start: 1,
                line_end: 1,
                byte_start: 0,
                byte_end: text.len() as u64,
            },
            level: None,
            language: None,
            parse_status: ParseStatus::Complete,
        }
    }

    fn candidate(id: &str) -> RequirementCandidate {
        RequirementCandidate {
            id: id.into(),
            requirement_id: None,
            text: format!("the system must keep {id}"),
            normative_strength: NormativeStrength::Must,
            extracted_from: vec!["block-1|hash".into()],
            confidence: 80,
            verification: ValidationState::Unverified,
            status: RequirementStatus::Candidate,
            revision: "rev-1".into(),
            etag: format!("\"{id}-candidate\""),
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
                source_uri: "docs/spec.md".into(),
                media_type: "text/markdown".into(),
                content_hash: "sha256:abc".into(),
                revision: "rev-1".into(),
                language_hint: None,
                artifact_ref: "docs/spec.md".into(),
            },
            blocks: vec![block("block-1", "the system must log every import")],
            requirements: vec![candidate("IMP-1")],
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            completeness: "complete".into(),
            tags: Vec::new(),
            attrs: BTreeMap::new(),
            artifact: b"the system must log every import".to_vec(),
        }
    }

    #[test]
    fn an_imported_document_is_listed_and_readable() {
        let service = service();
        let id = service.import_source(imported("doc-1")).expect("imports");
        let page = service
            .list_doc_sources(
                &read_ctx(),
                &ListDocSources {
                    page: PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("lists");
        assert_eq!(page.items.len(), 1);
        let summary = &page.items[0];
        assert_eq!(summary.document_id, id);
        assert_eq!(summary.source_uri, "docs/spec.md");
        assert_eq!(summary.media_type, "text/markdown");
        assert_eq!(summary.block_count, 1);
        assert_eq!(summary.revision, "rev-1");

        let view = service
            .get_document(
                &read_ctx(),
                &GetDocument {
                    document_id: id.clone(),
                    include_blocks: true,
                    page: PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("reads back");
        assert_eq!(view.blocks.items.len(), 1);
        assert_eq!(view.completeness, "complete");
    }

    #[test]
    fn imported_requirements_appear_in_the_listing() {
        let service = service();
        let id = service.import_source(imported("doc-2")).expect("imports");
        let page = service
            .list_requirements(
                &read_ctx(),
                &ListRequirements {
                    document_id: id,
                    statuses: Vec::new(),
                    page: PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("lists");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, "IMP-1");
        assert_eq!(page.items[0].status, RequirementStatus::Candidate);
        assert_eq!(page.items[0].verification, ValidationState::Unverified);
    }

    #[test]
    fn an_unknown_completeness_is_refused_by_field() {
        let service = service();
        let mut record = imported("doc-3");
        record.completeness = "mostly-fine".into();
        let error = service.import_source(record).expect_err("refuses");
        match error {
            DocumentError::InvalidArgument { field, .. } => assert_eq!(field, "completeness"),
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_document_id_is_refused() {
        let service = service();
        let mut record = imported("   ");
        record.document_id = "  ".into();
        let error = service.import_source(record).expect_err("refuses");
        match error {
            DocumentError::InvalidArgument { field, .. } => assert_eq!(field, "document_id"),
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn an_import_is_invisible_across_scopes() {
        let service = service();
        service.import_source(imported("doc-4")).expect("imports");
        let other = ctx("t2", "p2", &["document:read"]);
        let page = service
            .list_doc_sources(
                &other,
                &ListDocSources {
                    page: PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("lists");
        assert!(page.items.is_empty());
    }

    #[test]
    fn a_reimport_replaces_the_record() {
        let service = service();
        let mut record = imported("doc-5");
        service.import_source(record.clone()).expect("imports");
        record
            .blocks
            .push(block("block-2", "and the import must be idempotent"));
        service.import_source(record).expect("re-imports");
        let page = service
            .list_doc_sources(
                &read_ctx(),
                &ListDocSources {
                    page: PageRequest {
                        cursor: None,
                        limit: 10,
                    },
                },
            )
            .expect("lists");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].block_count, 2);
    }
}
