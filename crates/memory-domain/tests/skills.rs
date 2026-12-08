//! M9-S14: skill artifacts and compiled rules (ADR-072).
//!
//! The properties that matter:
//! - a skill is a document, so re-registering identical content is a no-op and
//!   only new content bumps a version;
//! - a rule that does not compile is rejected at compile time, never at recall
//!   time, and a rule that does compile recalls by its own clauses;
//! - writing a skill or a rule is refused to a read-only principal.

use memory_domain::domain::{
    CompileRule, EpisodeInput, EpisodeOutcome, EpisodeType, ListSkills, MemoryError, MemoryKind,
    PageRequest, Ref, RegisterSkill, StoreEpisode,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-skill";
const PROJECT: &str = "project-skill";
const SESSION: &str = "session-skill";
const AGENT: &str = "agent-skill";

const ALL: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:procedure_write",
    "memory:manage",
];

fn context(scopes: &[&str]) -> RequestContext {
    context_with_key(scopes, "idem-skill")
}

fn context_with_key(scopes: &[&str], key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-skill".into(),
        trace_id: "trace-skill".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn store(service: &MemoryService, summary: &str) -> Ref {
    // Each store is its own request: the same key with a different payload is an
    // idempotency conflict, by design.
    let key = format!("idem-skill-{summary}");
    let receipt = service
        .store_episode(
            &context_with_key(ALL, &key),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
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
        .expect("episode stored");
    Ref::new(receipt.resource_id, MemoryKind::Episodic, receipt.etag)
}

fn skill(name: &str, description: &str, body: &str) -> RegisterSkill {
    RegisterSkill {
        name: name.into(),
        description: description.into(),
        body: body.into(),
        body_ref: None,
        requires: vec!["memory:read".into()],
    }
}

fn rule(name: &str, expression: &str) -> CompileRule {
    CompileRule {
        name: name.into(),
        expression: expression.into(),
        action: "flag_for_review".into(),
        skill_ref: None,
    }
}

fn rule_with_skill(name: &str, expression: &str, skill: &str) -> CompileRule {
    CompileRule {
        name: name.into(),
        expression: expression.into(),
        action: format!("skill:{skill}"),
        skill_ref: Some(skill.into()),
    }
}

#[test]
fn mc_skill_01_registering_identical_content_does_not_bump_the_version() {
    let service = MemoryService::new();
    let first = service
        .skill_register(
            &context(ALL),
            &skill("release-notes", "Draft notes", "# Body\n"),
        )
        .expect("registered");
    assert_eq!(first.version, 1);
    assert!(first.created);
    assert_eq!(
        first.uri,
        "ukma://tenant-skill/project-skill/skills/release-notes/SKILL.md"
    );

    let again = service
        .skill_register(
            &context(ALL),
            &skill("release-notes", "Draft notes", "# Body\n"),
        )
        .expect("re-registered");
    assert_eq!(again.version, 1);
    assert!(!again.created);
    assert_eq!(again.digest, first.digest);
}

#[test]
fn mc_skill_02_changing_the_body_bumps_the_version_and_the_digest() {
    let service = MemoryService::new();
    let first = service
        .skill_register(
            &context(ALL),
            &skill("release-notes", "Draft notes", "# Body\n"),
        )
        .expect("registered");
    let second = service
        .skill_register(
            &context(ALL),
            &skill("release-notes", "Draft notes", "# Body v2\n"),
        )
        .expect("re-registered");
    assert_eq!(second.version, 2);
    assert!(second.created);
    assert_ne!(second.digest, first.digest);
    // The creation instant is a property of the skill, not of the version.
    assert_eq!(second.created_at, first.created_at);
}

#[test]
fn mc_skill_03_listing_returns_registered_skills_in_name_order() {
    let service = MemoryService::new();
    for name in ["beta", "alpha"] {
        service
            .skill_register(&context(ALL), &skill(name, "d", "# B\n"))
            .expect("registered");
    }
    let page = service
        .skill_list(
            &context(ALL),
            &ListSkills {
                page: PageRequest {
                    cursor: None,
                    limit: 10,
                },
            },
        )
        .expect("listed");
    let names: Vec<&str> = page.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta"]);
    assert!(page.items.iter().all(|item| item.version == 1));
}

#[test]
fn mc_skill_04_a_malformed_name_is_refused() {
    let service = MemoryService::new();
    // A slash would make the artifact URI ambiguous between two skills.
    let err = service
        .skill_register(&context(ALL), &skill("release/notes", "d", "# B\n"))
        .expect_err("refused");
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "name"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn mc_skill_05_a_read_only_principal_cannot_write_skills_or_rules() {
    let service = MemoryService::new();
    let read_only = context(&["memory:read"]);
    assert!(service
        .skill_register(&read_only, &skill("release-notes", "d", "# B\n"))
        .is_err());
    assert!(service
        .rule_compile(&read_only, &rule("stale", "kind == decision"))
        .is_err());
}

#[test]
fn mc_skill_06_a_rule_compiles_into_clauses_and_recalls_by_them() {
    let service = MemoryService::new();
    let view = service
        .rule_compile(
            &context(ALL),
            &rule("decision-needs-review", "kind == decision && trust <= 0.4"),
        )
        .expect("compiled");
    assert_eq!(view.rule_id, "rule:decision-needs-review");
    assert_eq!(view.version, 1);
    assert_eq!(view.clauses.len(), 2);

    let record = store(&service, "The migration stays on sqlite.");
    let hits = service
        .rules_matching(&context(ALL), &record)
        .expect("recalled");
    // `kind != decision`, so this rule must not fire on an episodic record.
    assert!(hits.is_empty(), "unexpected matches: {hits:?}");
}

#[test]
fn mc_skill_06b_a_rule_fires_on_a_record_that_matches_every_clause() {
    let service = MemoryService::new();
    service
        .rule_compile(&context(ALL), &rule("episode-followup", "kind == episodic"))
        .expect("compiled");
    let record = store(&service, "The migration stays on sqlite.");
    let hits = service
        .rules_matching(&context(ALL), &record)
        .expect("recalled");
    assert_eq!(
        hits,
        vec![(
            "rule:episode-followup".to_string(),
            "flag_for_review".to_string()
        )]
    );
}

#[test]
fn mc_skill_07_a_rule_that_does_not_compile_is_refused_with_the_field() {
    let service = MemoryService::new();
    let err = service
        .rule_compile(&context(ALL), &rule("broken", "nosuchfield == x"))
        .expect_err("refused");
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "expression"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn mc_skill_08_recompiling_an_unchanged_rule_keeps_its_version() {
    let service = MemoryService::new();
    let first = service
        .rule_compile(&context(ALL), &rule("stale", "kind == decision"))
        .expect("compiled");
    let again = service
        .rule_compile(&context(ALL), &rule("stale", "kind == decision"))
        .expect("compiled");
    assert_eq!(again.version, first.version);
    assert!(!again.created);

    let third = service
        .rule_compile(&context(ALL), &rule("stale", "kind != decision"))
        .expect("compiled");
    assert_eq!(third.version, first.version + 1);
    assert!(third.created);
}

#[test]
fn mc_skill_09_skills_and_rules_survive_a_persistence_round_trip() {
    let service = MemoryService::new();
    service
        .skill_register(
            &context(ALL),
            &skill("release-notes", "Draft notes", "# Body\n"),
        )
        .expect("registered");
    service
        .rule_compile(&context(ALL), &rule("stale", "kind == decision"))
        .expect("compiled");
    let snapshot = service.snapshot_state();
    assert_eq!(snapshot.skills.len(), 1);
    assert_eq!(snapshot.rules.len(), 1);

    let restored = MemoryService::new();
    restored.apply_state(&snapshot);
    let page = restored
        .skill_list(
            &context(ALL),
            &ListSkills {
                page: PageRequest {
                    cursor: None,
                    limit: 10,
                },
            },
        )
        .expect("listed");
    assert_eq!(page.items.len(), 1);
    assert_eq!(restored.rules().len(), 1);
}

#[test]
fn mc_skill_t7_a_rule_action_references_a_registered_skill() {
    let service = MemoryService::new();
    service
        .skill_register(
            &context(ALL),
            &skill("draft-release-notes", "Draft release notes", "# Notes\n"),
        )
        .expect("registered");
    let view = service
        .rule_compile(
            &context(ALL),
            &rule_with_skill("needs-notes", "kind == episodic", "draft-release-notes"),
        )
        .expect("compiled");
    assert_eq!(view.skill_ref.as_deref(), Some("draft-release-notes"));
    assert_eq!(view.action, "skill:draft-release-notes");

    // A rule that references a skill that does not exist is refused at compile
    // time: it would fire with no target.
    let err = service
        .rule_compile(
            &context(ALL),
            &rule_with_skill("dangling", "kind == episodic", "no-such-skill"),
        )
        .expect_err("refused");
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "skill_ref"),
        other => panic!("unexpected error: {other:?}"),
    }

    // A malformed reference (a path separator) is also refused.
    let bad = CompileRule {
        name: "bad-ref".into(),
        expression: "kind == episodic".into(),
        action: "skill:x/y".into(),
        skill_ref: Some("x/y".into()),
    };
    let err = service
        .rule_compile(&context(ALL), &bad)
        .expect_err("refused");
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "skill_ref"),
        other => panic!("unexpected error: {other:?}"),
    }
}

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: Some(AGENT.into()),
        session_id: Some(SESSION.into()),
    }
}

#[test]
fn mc_skill_t5_a_skill_body_can_live_in_the_artifact_store() {
    use storage_ports::testing::InMemoryArtifact;
    use storage_ports::{ArtifactPort, Retention};

    let artifacts = std::sync::Arc::new(InMemoryArtifact::new());
    let service = MemoryService::new().with_artifacts(artifacts.clone());
    let body = "# Notes\n\ncanonical body in the store\n";
    let hash = artifacts
        .put_immutable(
            &scope(),
            body.as_bytes(),
            "text/markdown",
            Retention::KeepForever,
        )
        .expect("stored")
        .hash;
    let mut request = skill("stored", "Stored body", "");
    request.body_ref = Some(hash.clone());
    service
        .skill_register(&context(ALL), &request)
        .expect("registered");
    assert_eq!(
        service.skill_body(&context(ALL), "stored").expect("body"),
        body
    );

    // Re-registering the same artifact is a no-op on the version.
    let again = service
        .skill_register(&context(ALL), &request)
        .expect("re-registered");
    assert_eq!(again.version, 1);
    assert!(!again.created);
}

#[test]
fn mc_skill_t5_an_inline_body_is_persisted_to_the_artifact_store() {
    use storage_ports::testing::InMemoryArtifact;

    let service = MemoryService::new().with_artifacts(std::sync::Arc::new(InMemoryArtifact::new()));
    let body = "# Inline\n\nstored on write\n";
    let view = service
        .skill_register(&context(ALL), &skill("inline", "Inline body", body))
        .expect("registered");
    assert_eq!(view.version, 1);
    assert_eq!(
        service.skill_body(&context(ALL), "inline").expect("body"),
        body
    );
}

#[test]
fn mc_skill_t5_a_body_ref_without_an_artifact_store_is_unavailable() {
    let service = MemoryService::new();
    let mut request = skill("stored", "d", "");
    request.body_ref = Some("sha256:deadbeef".into());
    let err = service
        .skill_register(&context(ALL), &request)
        .expect_err("refused");
    assert_eq!(err.code(), "CAPABILITY_UNAVAILABLE");
}

#[test]
fn mc_skill_t5_a_body_ref_that_does_not_match_its_content_is_refused() {
    use storage_ports::testing::InMemoryArtifact;
    use storage_ports::{ArtifactPort, Retention};

    let artifacts = std::sync::Arc::new(InMemoryArtifact::new());
    let service = MemoryService::new().with_artifacts(artifacts.clone());
    let real_hash = artifacts
        .put_immutable(
            &scope(),
            b"real body",
            "text/markdown",
            Retention::KeepForever,
        )
        .expect("stored")
        .hash;
    // A reference to bytes that are not the claimed body.
    let mut request = skill("stored", "d", "");
    request.body_ref = Some(format!("sha256:{}", "0".repeat(64)));
    let err = service
        .skill_register(&context(ALL), &request)
        .expect_err("refused");
    assert_eq!(err.code(), "INVALID_ARGUMENT");

    // The honest reference verifies.
    let mut ok = skill("stored", "d", "real body");
    ok.body_ref = Some(real_hash);
    service
        .skill_register(&context(ALL), &ok)
        .expect("registered");
}

#[test]
fn c5_skill_registry_is_complete_and_describe_fetches_the_full_text() {
    // C5 tripstream (ADR-091; D7 = the skills registry lives under the
    // existing `memory.skill_*` surface, no new domain): register ->
    // describe (get) -> list -> resolve-by-intent (find). A skill is a
    // procedure the agent reads and follows, so `invoke` needs no op;
    // `get` is the describe capability that closes `SkillFindHit`'s
    // "fetch by the `uri`" gap.
    use memory_domain::domain::{SkillFind, SkillGet};

    let service = MemoryService::new();
    let body = "# Release notes\n\nDraft, then publish.\n";
    service
        .skill_register(&context(ALL), &skill("release-notes", "Draft notes", body))
        .expect("registered");

    // describe (skill_get): the full text plus the identity, gated by the
    // existing closed-set `memory:read` scope (no new scope).
    let detail = service
        .skill_get(
            &context(&["memory:read"]),
            &SkillGet {
                name: "release-notes".into(),
            },
        )
        .expect("described");
    assert_eq!(detail.name, "release-notes");
    assert_eq!(detail.version, 1);
    assert_eq!(detail.description, "Draft notes");
    assert_eq!(detail.body, body);
    assert_eq!(
        detail.uri,
        "ukma://tenant-skill/project-skill/skills/release-notes/SKILL.md"
    );
    assert_eq!(detail.digest, memory_domain::skill::skill_digest(body));

    // A missing skill is NOT_FOUND, never an empty body a caller could
    // mistake for content.
    let err = service
        .skill_get(
            &context(ALL),
            &SkillGet {
                name: "nope".into(),
            },
        )
        .expect_err("refused");
    assert_eq!(err.code(), "NOT_FOUND");

    // list: the registered skill is present.
    let page = service
        .skill_list(
            &context(ALL),
            &ListSkills {
                page: PageRequest {
                    cursor: None,
                    limit: 10,
                },
            },
        )
        .expect("listed");
    assert!(page.items.iter().any(|item| item.name == "release-notes"));

    // resolve-by-intent (skill_find): the skill is discoverable by its text.
    let found = service
        .skill_find(
            &context(ALL),
            &SkillFind {
                query: "Draft notes".into(),
                max_results: 5,
            },
        )
        .expect("found");
    assert!(found.hits.iter().any(|hit| hit.name == "release-notes"));
}
