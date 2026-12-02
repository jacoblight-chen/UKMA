//! MC-HOOK-01..06: the lifecycle against a real memory domain (M9-S13).
//!
//! The properties under test:
//! - a start hook injects the top-k records and nothing more;
//! - a turn hook appends the pair in order, and records an extraction when given
//!   proposals;
//! - an end hook commits the session;
//! - a failing hook degrades instead of failing the agent;
//! - the budget bounds the injected block;
//! - a second install of the same plan is a no-op.

use std::sync::Arc;

use memory_domain::domain::{EpisodeInput, EpisodeOutcome, EpisodeType, StoreEpisode};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};
use ukma_hooks::{
    decode_event, install, plan_install, HookConfig, HookEvent, HookRunner, HookTarget,
    InstallReport, SuppliedProposal, Workspace,
};

const TENANT: &str = "tenant-hook";
const PROJECT: &str = "project-hook";
const SESSION: &str = "session-hook";
const AGENT: &str = "agent-hook";

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-hook".into(),
        trace_id: "trace-hook".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "hook-runner".into(),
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

fn write_context() -> RequestContext {
    context(&["memory:read", "memory:write"])
}

fn seeded(service: &MemoryService) {
    for summary in [
        "the deploy key rotates every friday",
        "staging listens on port 8081",
        "rollbacks run the previous release binary",
        "the on-call rota is published on mondays",
        "dashboards live in the ops workspace",
        "the build cache is per-branch",
    ] {
        service
            .store_episode(
                &write_context(),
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
                        source_refs: Vec::new(),
                        importance_score: 0.7,
                        language: "en".into(),
                        evidence: Vec::new(),
                    },
                },
            )
            .expect("store");
    }
}

fn runner(top_k: u32, max_inject_chars: usize) -> (Arc<MemoryService>, HookRunner) {
    let service = Arc::new(MemoryService::new());
    seeded(&service);
    let runner = HookRunner::new(Arc::clone(&service)).with_config(HookConfig {
        top_k,
        max_inject_chars,
        ..HookConfig::default()
    });
    (service, runner)
}

// MC-HOOK-01
#[test]
fn mc_hook_01_a_start_injects_at_most_top_k() {
    let (_service, runner) = runner(3, 4_000);
    let outcome = runner.run(
        &write_context(),
        &HookEvent::session_start(SESSION, "deploy key rotation"),
    );
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(outcome.event, "session_start");
    assert!(
        outcome.injected <= 3,
        "top_k bounds the injection, got {}",
        outcome.injected
    );
    assert!(outcome.injected >= 1, "the matching record is injected");
    let block = outcome.inject.expect("an injection block");
    assert!(
        block.contains("deploy key"),
        "the block names the record: {block}"
    );
    assert!(block.lines().count() <= 3);
}

// MC-HOOK-01 (no query, no injection)
#[test]
fn mc_hook_01_a_start_with_nothing_to_retrieve_injects_nothing() {
    let (_service, runner) = runner(3, 4_000);
    let mut event = HookEvent::session_start(SESSION, "x");
    event.user_message = Some("   ".into());
    let outcome = runner.run(&write_context(), &event);
    assert!(outcome.ok);
    assert_eq!(outcome.injected, 0);
    assert!(outcome.inject.is_none());
}

// MC-HOOK-05
#[test]
fn mc_hook_05_the_injected_block_respects_its_character_budget() {
    let (_service, runner) = runner(6, 40);
    let outcome = runner.run(
        &write_context(),
        &HookEvent::session_start(SESSION, "deploy key staging rollback"),
    );
    assert!(outcome.ok);
    let block = outcome.inject.unwrap_or_default();
    assert!(
        block.len() <= 40,
        "the budget bounds the block, got {} chars",
        block.len()
    );
    assert!(outcome.injected <= 6);
}

// MC-HOOK-02
#[test]
fn mc_hook_02_a_turn_is_appended_user_then_assistant() {
    let (service, runner) = runner(3, 4_000);
    let outcome = runner.run(
        &write_context(),
        &HookEvent::turn_end(SESSION, "what port is staging on", "8081"),
    );
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(outcome.appended, 2, "a turn is two records");

    let page = service
        .session_get(
            &write_context(),
            &memory_domain::domain::GetSession {
                session_id: SESSION.into(),
                include_turns: true,
            },
        )
        .expect("read back");
    assert_eq!(page.turn_count, 2);
    let turns = page.turns;
    assert_eq!(turns[0].role, "user");
    assert_eq!(turns[1].role, "assistant");
}

// MC-HOOK-02 (extraction)
#[test]
fn mc_hook_02_proposals_are_recorded_as_an_extraction() {
    let (_service, runner) = runner(3, 4_000);
    let proposals = vec![SuppliedProposal {
        key: "staging-port".into(),
        kind: "semantic".into(),
        confidence: 0.81,
        payload: serde_json::Map::from_iter([(
            "content".to_string(),
            serde_json::Value::String("staging listens on 8081".into()),
        )]),
    }];
    let outcome = runner.run_turn_end_with(
        &write_context(),
        &HookEvent::turn_end(SESSION, "what port is staging on", "8081"),
        &proposals,
    );
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(outcome.appended, 2);
    assert!(
        outcome.extraction_requested,
        "a supplied proposal is recorded as an extraction"
    );
}

// MC-HOOK-02 (a turn with no proposals records no extraction)
#[test]
fn mc_hook_02_a_turn_without_proposals_requests_no_extraction() {
    let (_service, runner) = runner(3, 4_000);
    let outcome = runner.run(
        &write_context(),
        &HookEvent::turn_end(SESSION, "hello", "hi"),
    );
    assert!(outcome.ok);
    assert_eq!(outcome.appended, 2);
    assert!(!outcome.extraction_requested);
}

// MC-HOOK-03
#[test]
fn mc_hook_03_an_end_commits_the_session() {
    let (service, runner) = runner(3, 4_000);
    runner.run(
        &write_context(),
        &HookEvent::turn_end(SESSION, "user text", "assistant text"),
    );
    let outcome = runner.run(&write_context(), &HookEvent::session_end(SESSION));
    assert!(outcome.ok, "{outcome:?}");
    assert!(outcome.committed, "the end hook commits");

    // ADR-064: a commit archives the range it committed and publishes an artifact;
    // the session record itself stays addressable.
    let view = service
        .session_get(
            &write_context(),
            &memory_domain::domain::GetSession {
                session_id: SESSION.into(),
                include_turns: false,
            },
        )
        .expect("read back");
    assert_eq!(view.archived_through, Some(1));
    assert!(
        view.archives
            .iter()
            .any(|uri| uri.starts_with("ukma://") && uri.contains("/archive/")),
        "the commit published an archive artifact: {view:?}"
    );
}

// MC-HOOK-04
#[test]
fn mc_hook_04_a_refused_scope_degrades_instead_of_failing() {
    let (_service, runner) = runner(3, 4_000);
    // A read-only principal cannot append: the hook reports it and the agent
    // continues with nothing recorded.
    let outcome = runner.run(
        &context(&["memory:read"]),
        &HookEvent::turn_end(SESSION, "user text", "assistant text"),
    );
    assert!(!outcome.ok, "the hook reports the refusal");
    assert_eq!(outcome.code.as_deref(), Some("FORBIDDEN"));
    assert!(!outcome.blocks_agent(), "the agent must not be stopped");
    assert!(outcome.reason.is_some());
}

#[test]
fn mc_hook_04_a_session_end_for_an_unknown_session_degrades() {
    let (_service, runner) = runner(3, 4_000);
    let outcome = runner.run(&write_context(), &HookEvent::session_end("never-opened"));
    assert!(!outcome.ok);
    assert!(outcome.code.is_some());
    assert!(!outcome.blocks_agent());
}

#[test]
fn mc_hook_04_an_error_event_is_reported_without_touching_memory() {
    let (service, runner) = runner(3, 4_000);
    let before = service.health_report().records;
    let outcome = runner.run(
        &write_context(),
        &HookEvent::error(SESSION, "the model returned 500"),
    );
    assert!(outcome.ok, "an error event is a report, not a repair");
    assert_eq!(
        outcome.reason.as_deref(),
        Some("the model returned 500"),
        "the failure text travels back for the plugin to log"
    );
    assert_eq!(
        service.health_report().records,
        before,
        "an error hook writes nothing into memory"
    );
}

#[test]
fn mc_hook_04_a_malformed_event_payload_degrades() {
    let outcome = decode_event("{\"event\":\"turn_end\"}").expect_err("missing session");
    assert!(!outcome.ok);
    assert_eq!(outcome.code.as_deref(), Some("INVALID_ARGUMENT"));
    assert!(!outcome.blocks_agent());
}

// MC-HOOK-06
#[test]
fn mc_hook_06_a_second_install_is_a_noop() {
    let plan = plan_install(HookTarget::ClaudeCode, "ukma");
    let mut workspace = VirtualWorkspace::default();
    let first = install(&plan, &mut workspace);
    assert!(first.ok() && !first.is_noop(), "the first install writes");
    let second = install(&plan, &mut workspace);
    assert!(second.ok());
    assert!(
        second.is_noop(),
        "a re-run must change nothing, got {second:?}"
    );
    // The written file is valid JSON with both keys.
    let settings: serde_json::Value =
        serde_json::from_str(workspace.get(".claude/settings.json").unwrap()).expect("json");
    assert!(settings["hooks"]["SessionStart"].is_array());
    let mcp: serde_json::Value =
        serde_json::from_str(workspace.get(".mcp.json").unwrap()).expect("json");
    assert_eq!(mcp["mcpServers"]["ukma"]["args"][0], "--mcp");
}

#[test]
fn mc_hook_06_every_target_installs_idempotently() {
    for target in [
        HookTarget::ClaudeCode,
        HookTarget::Copilot,
        HookTarget::Codex,
    ] {
        let plan = plan_install(target, "ukma");
        let mut workspace = VirtualWorkspace::default();
        assert!(install(&plan, &mut workspace).ok());
        let again: InstallReport = install(&plan, &mut workspace);
        assert!(
            again.is_noop(),
            "{} re-install changed something",
            target.as_str()
        );
    }
}

#[derive(Default)]
struct VirtualWorkspace {
    files: std::collections::BTreeMap<String, String>,
}

impl VirtualWorkspace {
    fn get(&self, path: &str) -> Option<&String> {
        self.files.get(path)
    }
}

impl Workspace for VirtualWorkspace {
    fn read(&self, path: &str) -> Option<String> {
        self.files.get(path).cloned()
    }

    fn write(&mut self, path: &str, content: &str) -> Result<(), String> {
        self.files.insert(path.to_string(), content.to_string());
        Ok(())
    }
}
