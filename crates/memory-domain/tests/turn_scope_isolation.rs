//! RM-B2: working-memory turns, token accounting and turn expiry belong to
//! ONE sandbox (tenant + project + session + agent).
//!
//! Two tenants that happen to call their session `"s1"` (the default, a
//! collision, or a deliberate choice) are two sandboxes: a turn in one must
//! neither expire the other's blocks nor let the other's blocks consume its
//! working-memory budget.
//!
//! - positive: a turn in the same sandbox still expires its own blocks;
//! - negative: the other tenant's blocks survive, and are not counted;
//! - authorization: the scope checks are unchanged (`SCOPE_WRITE`/`SCOPE_READ`);
//! - failure: the turn number of another tenant's request does not skip.

use context_engine::Reserves;
use memory_domain::domain::{
    BlockKind, GetMemoryBudget, ListWorkingBlocks, PageRequest, PutWorkingBlock, WorkingBlockInput,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const SESSION: &str = "s1";
const AGENT: &str = "agent-main";

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "principal".into(),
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

fn full(tenant: &str) -> RequestContext {
    context(
        tenant,
        &[
            "memory:read",
            "memory:write",
            "memory:manage",
            "memory:forget",
        ],
    )
}

fn service() -> MemoryService {
    MemoryService::new().with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
}

fn block_input(content: &str, expires_after_turns: Option<u32>) -> WorkingBlockInput {
    WorkingBlockInput {
        session_id: SESSION.into(),
        agent_id: AGENT.into(),
        block_type: BlockKind::ActiveContext,
        content: content.to_string(),
        language: "en".into(),
        priority: 0.5,
        protected: false,
        expires_after_turns,
    }
}

fn put(
    service: &MemoryService,
    ctx: &RequestContext,
    content: &str,
    expires_after_turns: Option<u32>,
) -> memory_domain::domain::Ref {
    service
        .put_working_block(
            ctx,
            &PutWorkingBlock {
                input: block_input(content, expires_after_turns),
                automatic: false,
            },
        )
        .expect("put working block")
}

fn listed_ids(service: &MemoryService, ctx: &RequestContext) -> Vec<String> {
    service
        .list_working_blocks(
            ctx,
            &ListWorkingBlocks {
                session_id: SESSION.into(),
                agent_id: AGENT.into(),
                page: PageRequest::new(50),
            },
        )
        .expect("list working blocks")
        .items
        .iter()
        .map(|view| view.reference.id.clone())
        .collect()
}

/// Positive: within one sandbox, advancing a turn expires a block whose
/// `expires_after_turns` has elapsed.
#[test]
fn a_turn_expires_the_blocks_of_its_own_sandbox() {
    let service = service();
    let a = full("tenant-a");
    let expiring = put(&service, &a, "expires next turn", Some(1));
    service.begin_turn(&a, SESSION, AGENT);
    assert!(
        !listed_ids(&service, &a).contains(&expiring.id),
        "the sandbox's own block expires on its turn"
    );
}

/// Negative: tenant-a's turn does not expire tenant-b's block, even though
/// both call their session `s1` and use the same agent.
#[test]
fn another_tenants_turn_never_expires_this_tenants_blocks() {
    let service = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    let mine = put(&service, &b, "b expires next turn", Some(1));

    service.begin_turn(&a, SESSION, AGENT);

    assert!(
        listed_ids(&service, &b).contains(&mine.id),
        "tenant-b's block is still active after tenant-a's turn"
    );
    // And tenant-b's own turn still expires it.
    service.begin_turn(&b, SESSION, AGENT);
    assert!(!listed_ids(&service, &b).contains(&mine.id));
}

/// Negative: another tenant's active blocks are not counted in this tenant's
/// `used` budget (the budget gate is per sandbox).
#[test]
fn another_tenants_blocks_do_not_consume_this_tenants_budget() {
    let service = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    put(&service, &b, "tenant b's working block", None);

    let budget_of = |ctx| {
        service
            .get_budget(
                ctx,
                &GetMemoryBudget {
                    agent_id: AGENT.into(),
                    session_id: SESSION.into(),
                },
            )
            .expect("budget")
    };
    assert_eq!(
        budget_of(&a).used,
        0,
        "tenant-b's block must not consume tenant-a's working budget"
    );
    assert!(budget_of(&b).used > 0, "tenant-b still sees its own block");

    put(&service, &a, "tenant a's working block", None);
    assert!(budget_of(&a).used > 0, "tenant-a's own block is counted");
}

/// Failure: the turn counter is per scope — tenant-a's turns do not skip
/// tenant-b's turn numbers.
#[test]
fn another_tenants_turns_do_not_skip_this_tenants_turn_number() {
    let service = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    assert_eq!(service.begin_turn(&a, SESSION, AGENT), 1);
    assert_eq!(service.begin_turn(&a, SESSION, AGENT), 2);
    assert_eq!(
        service.begin_turn(&b, SESSION, AGENT),
        1,
        "tenant-b starts its own turn sequence at 1"
    );
}

/// Authorization: the scope check still runs first — a caller without
/// `memory:write` cannot create blocks in another tenant's sandbox either.
#[test]
fn writes_still_require_the_write_scope() {
    let service = service();
    let reader = context("tenant-a", &["memory:read"]);
    let error = service
        .put_working_block(
            &reader,
            &PutWorkingBlock {
                input: block_input("no scope", None),
                automatic: false,
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "FORBIDDEN");
}
