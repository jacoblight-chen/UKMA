//! Persistence round trip for the state that used to be dropped on restart
//! (2026-12-31 L0–L5 inventory): `remembered` records and the two policies
//! must survive a save/load cycle.

use memory_domain::domain::{
    RecallMode, RecallPolicySet, Remember, RememberKind, SessionAutoCommitPolicySet,
    SessionAutoCommitTrigger,
};
use memory_domain::persistence::MemoryPersistence;
use memory_domain::service::MemoryService;
use storage_ports::testing::InMemoryMetadata;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-rt";
const PROJECT: &str = "project-rt";

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-rt".into(),
        trace_id: "trace-rt".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn writer() -> RequestContext {
    context(&["memory:read", "memory:write"])
}

fn manager() -> RequestContext {
    context(&["memory:manage", "memory:session_manage"])
}

fn round_trip(service: &MemoryService) -> MemoryService {
    let snapshot = service.snapshot_state();
    let port = InMemoryMetadata::new();
    let scope = ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    };
    let persistence = MemoryPersistence::new(scope);
    persistence.save(&port, &snapshot).expect("saved");
    let loaded = persistence.load(&port).expect("loaded").expect("state");
    let restored = MemoryService::new();
    restored.apply_state(&loaded);
    restored
}

#[test]
fn remember_records_survive_a_restart() {
    let service = MemoryService::new();
    let ctx = writer();
    let request = Remember {
        content: "the deploy target is eu-west-1".into(),
        kind: RememberKind::Semantic,
        confidence: Some(0.9),
        scope: None,
    };
    let first = service.remember(&ctx, &request).expect("remember");

    // After a restart the same (scope, kind, content) is still one record:
    // re-recording it bumps the version and returns the same ref.
    let restored = round_trip(&service);
    let second = restored.remember(&ctx, &request).expect("remember again");
    assert_eq!(
        second.memory_ref, first.memory_ref,
        "the remembered record must survive the round trip (dedup by ref)"
    );
}

#[test]
fn the_policies_survive_a_restart() {
    let service = MemoryService::new();
    let ctx = manager();
    let first = service
        .recall_policy_set(
            &ctx,
            &RecallPolicySet {
                mode: RecallMode::Relevance,
                fallback_allowed: Some(true),
            },
        )
        .expect("set recall policy");
    assert_eq!(first.version, 1);
    let first_commit = service
        .session_auto_commit_policy_set(
            &ctx,
            &SessionAutoCommitPolicySet {
                enabled: true,
                trigger: SessionAutoCommitTrigger::TurnEnd,
                min_turns: Some(2),
            },
        )
        .expect("set session auto-commit policy");
    assert_eq!(first_commit.version, 1);

    // A restart keeps the policy (and its version): setting the same values
    // again bumps to 2 rather than starting over at 1.
    let restored = round_trip(&service);
    let second = restored
        .recall_policy_set(
            &ctx,
            &RecallPolicySet {
                mode: RecallMode::Relevance,
                fallback_allowed: Some(true),
            },
        )
        .expect("set recall policy after restart");
    assert_eq!(second.version, 2, "the recall policy survived the restart");
    let second_commit = restored
        .session_auto_commit_policy_set(
            &ctx,
            &SessionAutoCommitPolicySet {
                enabled: true,
                trigger: SessionAutoCommitTrigger::TurnEnd,
                min_turns: Some(2),
            },
        )
        .expect("set session auto-commit policy after restart");
    assert_eq!(
        second_commit.version, 2,
        "the session auto-commit policy survived the restart"
    );
}
