use super::*;

/// A `CompileAuthorPort` with scripted behaviour (ADR-065 port test double).
enum AuthorBehavior {
    Ok(String),
    Err,
}

struct ScriptedAuthor {
    behavior: AuthorBehavior,
}

impl CompileAuthorPort for ScriptedAuthor {
    fn author(&self, sources: &[(String, String, String)]) -> Result<String> {
        assert!(!sources.is_empty(), "the author must see the cited sources");
        match &self.behavior {
            AuthorBehavior::Ok(narrative) => Ok(narrative.clone()),
            AuthorBehavior::Err => Err(MemoryError::InvalidArgument {
                field: "author".into(),
                reason: "scripted failure".into(),
            }),
        }
    }
}

const NARRATIVE: &str = "Narrative authored by the model over the cited sources.";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-compile-author".into(),
        trace_id: "trace-compile-author".into(),
        scope: ukma_contracts::ScopeRef {
            tenant_id: "tenant-ca".into(),
            project_id: "project-ca".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: ukma_contracts::Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// A service with one visible semantic record, so a compilation has a
/// section to cite.
fn service_with_item() -> MemoryService {
    let service = MemoryService::new();
    let mut state = service.lock();
    state.items.insert(
        "item-1".into(),
        MemoryItem {
            kind: MemoryKind::Semantic,
            scope: ItemScope {
                tenant_id: "tenant-ca".into(),
                project_id: "project-ca".into(),
                session_id: None,
                agent_id: None,
            },
            revisions: MemoryRecord::new(
                "item-1",
                "Summary of the record",
                "Body of the record",
                Vec::new(),
                1_700_000_000,
                "tester",
            ),
            episode: None,
            windows: Vec::new(),
            tombstoned: false,
            verification: VerificationState::Unverified,
            fold_level: 0,
            translations: Vec::new(),
            user_signals: Vec::new(),
        },
    );
    drop(state);
    service
}

fn compile(
    request: &crate::domain::CompileContext,
    service: &MemoryService,
) -> CompiledContextView {
    service
        .compile_context(&context(), request)
        .expect("compilation")
}

fn request() -> crate::domain::CompileContext {
    crate::domain::CompileContext {
        kind: "wiki".into(),
        since: None,
        max_items: None,
    }
}

#[test]
fn without_an_author_the_compilation_is_deterministic() {
    let service = service_with_item();
    let view = compile(&request(), &service);
    assert!(view.markdown.starts_with("# "));
    assert!(!view.markdown.contains(NARRATIVE));
    // Two runs agree, byte for byte.
    let again = compile(&request(), &service);
    assert_eq!(view.markdown, again.markdown);
}

#[test]
fn an_attached_author_serves_the_narrative() {
    let service = service_with_item().with_compile_author(Arc::new(ScriptedAuthor {
        behavior: AuthorBehavior::Ok(NARRATIVE.to_string()),
    }));
    let view = compile(&request(), &service);
    assert_eq!(
        view.markdown,
        format!("# {}\n\n{}", view.title, NARRATIVE),
        "the narrative replaces the deterministic body"
    );
    assert!(view.markdown.contains(NARRATIVE));
}

#[test]
fn an_author_error_serves_the_deterministic_render() {
    let baseline = compile(&request(), &service_with_item());
    let service = service_with_item().with_compile_author(Arc::new(ScriptedAuthor {
        behavior: AuthorBehavior::Err,
    }));
    let view = compile(&request(), &service);
    assert_eq!(
        view.markdown, baseline.markdown,
        "INV-06: a port error falls back to the deterministic rendering"
    );
    assert!(!view.markdown.contains(NARRATIVE));
}
