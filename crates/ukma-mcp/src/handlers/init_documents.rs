//! The init-documents bridge (feature `init-docs`): import the document
//! scan `ukma init` recorded in `.ukma/documents.db` into the gateway's live
//! document service at boot, so the studio's Documents console shows the
//! init results instead of an empty page.
//!
//! The bridge lives in the assembly layer and speaks only plain domain
//! types: the document domain never learns that a database exists (the
//! `import_source` seam takes blocks, candidates and bytes), and
//! `.ukma/documents.db` keeps its identity as a **cache** — deleting it
//! loses work, not truth, and the next `ukma init` simply re-imports.
//!
//! The imported records carry no tenant/project of their own (the CLI scan
//! is scope-less); they land in the `default`/`default` scope, the same
//! scope the CLI's own ingest context uses and the studio's default page.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use document_intelligence::domain::{DocumentBlock, DocumentSource, RequirementCandidate};
use document_intelligence::service::{DocumentService, ImportedSource};
use ukma_contracts::ScopeRef;

/// The scope the bridge imports into (`default`/`default`, matching the
/// CLI's ingest context and the studio's default page).
pub fn init_document_scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "default".into(),
        project_id: "default".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

/// Import the init document cache at `<root>/.ukma/documents.db` into
/// `document`. Returns how many records were imported; a root without the
/// cache is `Ok(0)` (nothing was scanned — that is not an error), while a
/// cache that exists but cannot be read is a named error.
pub fn import_init_documents(
    document: &Arc<DocumentService>,
    root: &Path,
) -> Result<usize, String> {
    let db = root.join(".ukma").join("documents.db");
    if !db.exists() {
        return Ok(0);
    }
    let cache = ukma_adapter_sqlite::documents::SqliteDocumentCache::open(&db)
        .map_err(|error| format!("opening {}: {error}", db.display()))?;
    let records = cache
        .records()
        .map_err(|error| format!("reading {}: {error}", db.display()))?;
    let scope = init_document_scope();
    let mut imported = 0usize;
    for record in records {
        let blocks: Vec<DocumentBlock> = serde_json::from_str(&record.blocks_json)
            .map_err(|error| format!("record {}: {error}", record.path))?;
        let requirements: Vec<RequirementCandidate> =
            serde_json::from_str(&record.requirements_json)
                .map_err(|error| format!("record {}: {error}", record.path))?;
        document
            .import_source(ImportedSource {
                document_id: record.document_id.clone(),
                scope: scope.clone(),
                source: DocumentSource {
                    source_uri: record.path.clone(),
                    media_type: record.media_type.clone(),
                    content_hash: format!("sha256:{}", record.sha256),
                    revision: record.revision.clone(),
                    language_hint: None,
                    // The cache stores the parse projection, not the bytes;
                    // the relative path is the artifact identity (the same
                    // one `ukma init` ingested under).
                    artifact_ref: record.path.clone(),
                },
                blocks,
                requirements,
                parser_id: record.parser_id.clone(),
                parser_version: record.parser_version.clone(),
                completeness: record.completeness.clone(),
                // The cache keeps no artifact bytes, so a source-span read
                // answers with the blocks alone — stated, not faked.
                artifact: Vec::new(),
                // The init cache is a parse projection: it carries no content
                // metadata of its own (ADR-108 metadata is a live-layer write).
                tags: Vec::new(),
                attrs: BTreeMap::new(),
            })
            .map_err(|error| format!("importing {}: {error}", record.path))?;
        imported += 1;
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use document_intelligence::domain::{DocSourceSummary, ListDocSources, PageRequest};
    use document_intelligence::parsers::DocumentParsers;
    use document_intelligence::service::InMemoryDocuments;
    use ukma_adapter_sqlite::documents::{DocRecord, SqliteDocumentCache};
    use ukma_contracts::{Consistency, RequestContext};

    fn live_service() -> Arc<DocumentService> {
        Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        ))
    }

    fn read_ctx() -> RequestContext {
        RequestContext {
            request_id: "req-bridge".into(),
            trace_id: "trace-bridge".into(),
            scope: init_document_scope(),
            principal_id: "bridge".into(),
            scopes: vec!["document:read".into()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir();
        // A test *thread name* can contain `:`, which is illegal in a Windows
        // path — sanitize it.
        let safe: String = std::thread::current()
            .name()
            .unwrap_or("test")
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() || ch == '_' || ch == '-' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let dir = path.join(format!("ukma-bridge-{safe}-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".ukma")).expect("scratch dir");
        dir
    }

    fn record(path: &str) -> DocRecord {
        DocRecord {
            path: path.into(),
            media_type: "text/markdown".into(),
            size: 42,
            sha256: "a".repeat(64),
            revision: "rev-bridge".into(),
            document_id: format!("doc-{path}"),
            completeness: "complete".into(),
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            block_count: 1,
            blocks_json: r#"[{"id":"b1","kind":"paragraph","text":"the system must import cleanly","parent_id":null,"order":0,"span":{"line_start":1,"line_end":1,"byte_start":0,"byte_end":10},"level":null,"language":null,"parse_status":"complete"}]"#.into(),
            requirements_json: "[]".into(),
            created_at: "2026-12-26T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_root_without_the_cache_imports_nothing() {
        let root = scratch("empty");
        let imported = import_init_documents(&live_service(), &root).expect("no error");
        assert_eq!(imported, 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_init_scan_becomes_visible_through_the_service() {
        let root = scratch("import");
        let cache = SqliteDocumentCache::open(root.join(".ukma").join("documents.db"))
            .expect("opens cache");
        cache
            .upsert(&record("docs/spec.md"))
            .expect("writes record");
        let document = live_service();
        let imported = import_init_documents(&document, &root).expect("imports");
        assert_eq!(imported, 1);
        let page = document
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
        let summary: &DocSourceSummary = &page.items[0];
        assert_eq!(summary.source_uri, "docs/spec.md");
        assert_eq!(summary.revision, "rev-bridge");
        assert_eq!(summary.block_count, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_record_with_broken_json_is_a_named_error() {
        let root = scratch("broken");
        let cache = SqliteDocumentCache::open(root.join(".ukma").join("documents.db"))
            .expect("opens cache");
        let mut broken = record("docs/bad.md");
        broken.blocks_json = "{not json".into();
        cache.upsert(&broken).expect("writes record");
        let error = import_init_documents(&live_service(), &root).expect_err("refuses to import");
        assert!(
            error.contains("docs/bad.md"),
            "the refusal names the record: {error}"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
