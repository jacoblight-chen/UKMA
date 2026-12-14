//! W-3.22 acceptance goldens: `document.generate_architecture_doc` wired to
//! `ArchitectureFactsPort` <- code graph facts.
//!
//! The two states are pinned (C-4: a capability gap is reported, never
//! silently degraded):
//! - wired: the facts port (the code graph fills the rows) renders an exact
//!   markdown golden;
//! - unwired: the operation refuses with `MODEL_UNAVAILABLE` — never an
//!   empty or fabricated document.

use std::sync::Arc;

use document_intelligence::domain::Result as DocResult;
use document_intelligence::domain::{ArchitectureDoc, DocumentError, GenerateArchitectureDoc};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{
    ArchitectureFacts, ArchitectureFactsPort, DocumentService, InMemoryDocuments, SCOPE_ANALYZE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-1";
const PROJECT: &str = "project-1";

/// The code-graph-shaped facts the adapter renders: modules, entry points,
/// and hot paths (the same section order the gateway adapter produces).
#[derive(Debug, Default, Clone)]
struct CodeGraphFactsPort;

impl ArchitectureFactsPort for CodeGraphFactsPort {
    fn facts(&self, repository_id: &str, revision: &str) -> DocResult<ArchitectureFacts> {
        if repository_id.trim().is_empty() || revision.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "repository_id",
                reason: "must be non-empty".to_string(),
            });
        }
        Ok(ArchitectureFacts {
            section_titles: vec![
                "Modules".to_string(),
                "Entry points".to_string(),
                "Hot paths".to_string(),
            ],
            sections: vec![
                "- `core` (repo-1@abc123): 3 files, 12 symbols, 8 functions\n".to_string(),
                "- `main (function) — rust\n".to_string(),
                "- `core::run`: 5 transitive callers (2 direct)\n".to_string(),
            ],
        })
    }
}

/// A port whose code graph index is unavailable.
#[derive(Debug, Default, Clone)]
struct UnavailableCodeGraphPort;

impl ArchitectureFactsPort for UnavailableCodeGraphPort {
    fn facts(&self, _repository_id: &str, _revision: &str) -> DocResult<ArchitectureFacts> {
        Err(DocumentError::NotFound {
            resource: "code graph index".to_string(),
        })
    }
}

fn service() -> DocumentService {
    DocumentService::new(
        Arc::new(DocumentParsers::new()),
        Arc::new(InMemoryDocuments::new()),
    )
}

fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: TENANT.to_string(),
            project_id: PROJECT.to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: vec![SCOPE_ANALYZE.to_string()],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn request() -> GenerateArchitectureDoc {
    GenerateArchitectureDoc {
        repository_id: "repo-1".to_string(),
        revision: "abc123".to_string(),
        title: None,
    }
}

/// Wired state: the facts port (code graph facts) renders the document — the
/// exact markdown golden (title, provenance line, the three sections in
/// order).
#[test]
fn the_wired_state_renders_the_code_graph_facts_golden() {
    let svc = service().with_architecture_port(Arc::new(CodeGraphFactsPort));
    let ctx = ctx();
    let doc: ArchitectureDoc = svc
        .generate_architecture_doc(&ctx, &request())
        .expect("a wired facts port renders the document");
    let golden = "# Architecture: repo-1\n\n_Generated from `repo-1/abc123._\n\n\
                 ## Modules\n\n\
                 - `core` (repo-1@abc123): 3 files, 12 symbols, 8 functions\n\n\n\
                 ## Entry points\n\n\
                 - `main (function) — rust\n\n\n\
                 ## Hot paths\n\n\
                 - `core::run`: 5 transitive callers (2 direct)\n\n\n";
    assert_eq!(doc.markdown, golden);
    assert_eq!(
        doc.sections,
        vec![
            "Modules".to_string(),
            "Entry points".to_string(),
            "Hot paths".to_string()
        ]
    );
    assert_eq!(doc.source, "code_graph");
}

/// Unwired state: without a wired facts port the operation refuses with
/// `MODEL_UNAVAILABLE` — it never fabricates or silently degrades (C-4).
#[test]
fn the_unwired_state_refuses_with_model_unavailable() {
    let svc = service();
    let ctx = ctx();
    let error = svc
        .generate_architecture_doc(&ctx, &request())
        .expect_err("no wired facts port means no document");
    assert!(matches!(error, DocumentError::ModelUnavailable { .. }));
    assert_eq!(error.code(), "MODEL_UNAVAILABLE");
}

/// A wired port whose code graph index is unavailable propagates the real
/// error — never a fabricated document and never a silent empty one.
#[test]
fn an_unavailable_code_graph_propagates_the_real_error() {
    let svc = service().with_architecture_port(Arc::new(UnavailableCodeGraphPort));
    let ctx = ctx();
    let error = svc
        .generate_architecture_doc(&ctx, &request())
        .expect_err("an unavailable code graph is refused");
    assert!(matches!(error, DocumentError::NotFound { .. }));
}
