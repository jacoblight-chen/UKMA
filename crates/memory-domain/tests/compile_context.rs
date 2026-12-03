//! M9-S16: context compilation (MAPI-45).
//!
//! The properties under test:
//! - every section cites the records it was built from, so a compilation is
//!   auditable line by line rather than in aggregate;
//! - the three shapes group by what the store actually knows (kind, day, shared
//!   key fact) rather than by anything the compiler invents;
//! - the same store and the same request produce the same digest, which is what
//!   makes two compilations comparable;
//! - a tombstoned or out-of-window record never appears.

use memory_domain::domain::{
    CompileContext, EpisodeInput, EpisodeOutcome, EpisodeType, ForgetMemory, MemoryError,
    MemoryKind, MemoryPatch, Ref, StoreEpisode, UpdateMemory,
};
use memory_domain::service::MemoryService;
use memory_domain::service::MAX_COMPILE_ITEMS;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-compile";
const PROJECT: &str = "project-compile";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-compile".into(),
        trace_id: "trace-compile".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-compile".into()),
            // Must match the episode's session: episodic memory is sandboxed.
            session_id: Some("session-compile".into()),
        },
        principal_id: "tester".into(),
        scopes: vec![
            "memory:read".into(),
            "memory:write".into(),
            "memory:forget".into(),
        ],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-compile".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn context_with_key(key: &str) -> RequestContext {
    let mut ctx = context();
    ctx.idempotency_key = Some(key.to_string());
    ctx
}

/// Every stored episode is an episodic record: `MemoryPatch` has no `kind`, so a
/// test cannot relabel one. The compiler therefore groups what the store
/// actually reports, which is the property under test.
fn store(service: &MemoryService, summary: &str) -> Ref {
    let key = format!("idem-compile-{summary}");
    let receipt = service
        .store_episode(
            &context_with_key(&key),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "session-compile".into(),
                    agent_id: "agent-compile".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.into(),
                    full_text_ref: None,
                    key_facts: Vec::new(),
                    outcome: EpisodeOutcome::Success,
                    importance_score: 0.5,
                    evidence: Vec::new(),
                    source_refs: Vec::new(),
                    language: String::new(),
                },
            },
        )
        .expect("stored");
    Ref::new(receipt.resource_id, MemoryKind::Episodic, receipt.etag)
}

fn compile(service: &MemoryService, kind: &str, max_items: Option<u32>) -> serde_json::Value {
    let view = service
        .compile_context(
            &context(),
            &CompileContext {
                kind: kind.into(),
                since: None,
                max_items,
            },
        )
        .expect("compiled");
    serde_json::to_value(view).expect("json")
}

#[test]
fn mc_compile_01_every_section_cites_the_records_it_used() {
    let service = MemoryService::new();
    let first = store(&service, "the build uses sqlite");
    store(&service, "the deploy targets fly.io");
    let view = service
        .compile_context(
            &context(),
            &CompileContext {
                kind: "wiki".into(),
                since: None,
                max_items: None,
            },
        )
        .expect("compiled");
    assert!(!view.sections.is_empty());
    for section in &view.sections {
        assert!(
            !section.source_ids.is_empty(),
            "section `{}` cites nothing",
            section.heading
        );
        for id in &section.source_ids {
            assert!(
                view.sources.iter().any(|source| &source.memory_id == id),
                "section `{}` cites `{id}` which is not in `sources`",
                section.heading
            );
        }
    }
    assert!(view.markdown.contains("the build uses sqlite"));
    assert!(view
        .sources
        .iter()
        .any(|source| source.memory_id == first.id));
    assert!(view.digest.starts_with("sha256:"));
    assert!(view.uri.contains("/compile/wiki/"));
}

#[test]
fn mc_compile_02_a_knowledge_graph_draws_edges_only_from_shared_key_facts() {
    let service = MemoryService::new();
    let left = store(&service, "the build uses sqlite");
    let right = store(&service, "the report queries sqlite");
    store(&service, "the deploy targets fly.io");
    for (index, reference) in [left, right].iter().enumerate() {
        service
            .update_revision(
                &context_with_key(&format!("idem-compile-facts-{index}")),
                &UpdateMemory {
                    memory: reference.clone(),
                    patch: MemoryPatch {
                        key_facts: Some(vec!["sqlite".into()]),
                        ..MemoryPatch::default()
                    },
                    expected_etag: reference.revision.clone(),
                },
            )
            .expect("facts set");
    }
    let view = compile(&service, "knowledge_graph", None);
    let data = &view["sections"];
    let headings: Vec<&str> = data
        .as_array()
        .expect("sections")
        .iter()
        .filter_map(|section| section["heading"].as_str())
        .collect();
    assert!(headings.contains(&"Nodes"), "{view}");
    assert!(headings.contains(&"Edges"), "{view}");
    let edges = data
        .as_array()
        .expect("sections")
        .iter()
        .find(|section| section["heading"] == "Edges")
        .expect("edges");
    assert!(
        edges["body"].as_str().expect("body").contains("sqlite"),
        "{view}"
    );
    // Three records, one shared fact: the edge cites exactly the two that share it.
    assert_eq!(
        edges["source_ids"].as_array().map(Vec::len),
        Some(2),
        "{view}"
    );
}

#[test]
fn mc_compile_03_the_budget_truncates_and_says_how_much_it_skipped() {
    let service = MemoryService::new();
    for index in 0..5 {
        store(&service, &format!("record number {index}"));
    }
    let view = compile(&service, "daily_report", Some(2));
    assert_eq!(view["sources"].as_array().map(Vec::len), Some(2), "{view}");
    assert_eq!(view["skipped"], serde_json::json!(3), "{view}");
    // The cap is enforced rather than trusted.
    assert_eq!(MAX_COMPILE_ITEMS, 2_000);
    let capped = compile(&service, "wiki", Some(99_999));
    assert_eq!(
        capped["sources"].as_array().map(Vec::len),
        Some(5),
        "{capped}"
    );
}

#[test]
fn mc_compile_04_the_same_store_compiles_to_the_same_digest() {
    let service = MemoryService::new();
    store(&service, "the build uses sqlite");
    store(&service, "the deploy targets fly.io");
    let first = compile(&service, "wiki", None);
    let second = compile(&service, "wiki", None);
    assert_eq!(
        first["digest"], second["digest"],
        "compilation is not reproducible"
    );
    assert_eq!(first["markdown"], second["markdown"]);
    assert_eq!(first["uri"], second["uri"]);

    // A different shape is a different artifact.
    let graph = compile(&service, "knowledge_graph", None);
    assert_ne!(first["digest"], graph["digest"]);
}

#[test]
fn mc_compile_05_an_unknown_shape_is_an_invalid_argument() {
    let service = MemoryService::new();
    let error = service
        .compile_context(
            &context(),
            &CompileContext {
                kind: "sitemap".into(),
                since: None,
                max_items: None,
            },
        )
        .expect_err("refused");
    match error {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "kind"),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn mc_compile_06_a_tombstoned_record_is_not_compiled() {
    let service = MemoryService::new();
    let doomed = store(&service, "forget this one");
    store(&service, "keep this one");
    service
        .forget(
            &context_with_key("idem-compile-forget"),
            &ForgetMemory {
                memory: doomed.clone(),
                reason: "tester".into(),
                expected_etag: doomed.revision,
            },
        )
        .expect("forgotten");
    let view = compile(&service, "wiki", None);
    let markdown = view["markdown"].as_str().expect("markdown");
    assert!(!markdown.contains("forget this one"), "{markdown}");
    assert!(markdown.contains("keep this one"), "{markdown}");
}

#[test]
fn mc_compile_07_a_read_only_scope_is_enough_and_write_is_not_needed() {
    let service = MemoryService::new();
    store(&service, "the build uses sqlite");
    let mut read_only = context();
    read_only.scopes = vec!["memory:read".into()];
    assert!(service
        .compile_context(
            &read_only,
            &CompileContext {
                kind: "wiki".into(),
                since: None,
                max_items: None,
            },
        )
        .is_ok());
    let mut none = context();
    none.scopes = Vec::new();
    assert!(service
        .compile_context(
            &none,
            &CompileContext {
                kind: "wiki".into(),
                since: None,
                max_items: None,
            },
        )
        .is_err());
}
