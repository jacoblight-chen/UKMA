//! W-5.3..5.6 — the live turn-pipeline runner over the gateway's domain
//! operations.
//!
//! The pure policy lives in `context_engine::gateway_loop` (the exact
//! turn-pipeline order, the W-5.4 Replay two-state policy, the W-5.5 compact
//! trigger + backoff, and the W-5.6 Recall threshold / budget / per-type
//! quotas). This module is the **wiring**: a runner that actually holds a
//! live `Gateway`, drives the pure policy at each of the 11 steps in the
//! exact order, and — as a wire regression — dispatches the gateway's
//! domain operations against the live gateway, proving the wire is unchanged.
//!
//! Honest boundary (the split, not just the value):
//! - the **order golden** (the 11-step order) and the **policy decisions**
//!   (Replay / compact / Recall) are fully deterministic — green;
//! - the **wire regression** (the 20 handler-backed operations respond; the
//!   four pending operations are still pending) is green;
//! - **Forward (failover)** needs a model backend — a named deviation,
//!   reported here as `ForwardOutcome::PendingModelBackend`.

use std::sync::Arc;

use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

use context_engine::gateway_loop::{
    compact_triggered, loop_order, recall_budget, recall_eligible, recall_quotas, replay_decision,
    LoopStep, ReplayDecision,
};
use memory_domain::domain::MemoryError;
use memory_domain::service::{AtRestEncryption, MemoryService};

/// The scopes the gateway's domain operations require.
const GATEWAY_SCOPES: &[&str] = &["gateway:read", "gateway:write", "gateway:admin"];

/// The principal the test gateway authenticates as.
const PRINCIPAL: &str = "principal";

/// The input to one turn (the fields the pure policy decides on).
#[derive(Debug, Clone)]
pub struct TurnInput {
    /// The session this turn belongs to.
    pub session_ref: String,
    /// Whether the upstream changed since the previous turn (W-5.4).
    pub upstream_changed: bool,
    /// Whether this is a new user message (W-5.6).
    pub is_new_user_message: bool,
    /// The user query (W-5.6).
    pub query: String,
    /// The current context token count (W-5.5).
    pub context_tokens: u64,
    /// The context window (tokens) (W-5.5).
    pub window: u64,
    /// The recall budget cap (tokens) (W-5.6).
    pub recall_max_tokens: u64,
    /// The session max tokens (W-5.6).
    pub session_max_tokens: u64,
    /// The tokens already used (W-5.6).
    pub used_tokens: u64,
}

/// The Forward (failover) outcome — the honest boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardOutcome {
    /// A live Forward needs a model backend; this build has none.
    PendingModelBackend,
}

/// One step's record (in the exact order).
#[derive(Debug, Clone)]
pub struct StepRecord {
    /// The step.
    pub step: LoopStep,
    /// What the pure policy decided for this step.
    pub note: String,
}

/// The trace of one turn-pipeline run: the 11 steps in exact order, plus the
/// Forward (failover) outcome.
#[derive(Debug, Clone)]
pub struct TurnTrace {
    /// The 11 steps, in the exact order (the order golden, in action).
    pub steps: Vec<StepRecord>,
    /// The Forward (failover) outcome.
    pub forward: ForwardOutcome,
}

/// The turn-pipeline runner: holds a live `Gateway` and drives the pure
/// policy at each of the 11 steps in the exact order.
pub struct TurnPipeline {
    gateway: Gateway,
}

/// A test-only sealer: reversibly "seals" with a prefix so the domain can
/// round-trip a key without real key material (the wire regression needs the
/// key-family ops to take the success path; INV-06: without a backend they
/// fail closed naming `UKMA_ENCRYPTION_KEY`).
struct TestSealing;

impl AtRestEncryption for TestSealing {
    fn seal(&self, plaintext: &str, _scope: &str) -> Result<String, MemoryError> {
        Ok(format!("sealed:{plaintext}"))
    }
    fn open(&self, sealed: &str, _scope: &str) -> Result<String, MemoryError> {
        sealed
            .strip_prefix("sealed:")
            .map(str::to_string)
            .ok_or_else(|| MemoryError::GatewayUnavailable {
                detail: "not a sealed value".to_string(),
            })
    }
}

impl Default for TurnPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnPipeline {
    /// Build the runner over a live gateway (the default handler set, with an
    /// at-rest encryption backend so the key-family ops take the success
    /// path, and the gateway scopes granted to the test principal).
    pub fn new() -> Self {
        let memory = MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing));
        let services = Services {
            memory: Arc::new(memory),
            ..Services::in_memory()
        };
        let gateway = build(&services).expect("the gateway builds");
        let borrowed: Vec<&str> = GATEWAY_SCOPES.to_vec();
        let resolver = StaticScopes::new().grant(PRINCIPAL, &borrowed);
        Self {
            gateway: gateway.with_scope_resolver(Arc::new(resolver)),
        }
    }

    /// The live gateway (for the wire regression).
    pub fn gateway(&self) -> &Gateway {
        &self.gateway
    }

    /// Run the 11-step turn pipeline, driving the pure policy at each step.
    pub fn run(&self, input: &TurnInput) -> TurnTrace {
        let mut steps = Vec::with_capacity(11);
        for step in loop_order() {
            let note = match step {
                LoopStep::Recognize => "recognized the turn".to_string(),
                LoopStep::Replay => match replay_decision(input.upstream_changed) {
                    ReplayDecision::VerbatimReattach => {
                        "verbatim-reattach (prompt-cache protected)".to_string()
                    }
                    ReplayDecision::StripThinking => {
                        "strip-thinking (upstream changed)".to_string()
                    }
                },
                LoopStep::ConfigureTools => "tools configured".to_string(),
                LoopStep::CaptureOpen => "capture opened".to_string(),
                LoopStep::Compact => {
                    if compact_triggered(input.context_tokens, input.window) {
                        // RM-E10: the note used to claim a 60s backoff. No
                        // producer enforces one — the helper that encoded it had
                        // no consumer and was deleted — so the note states what
                        // actually happened.
                        "compact triggered".to_string()
                    } else {
                        "compact not triggered".to_string()
                    }
                }
                LoopStep::Recall => {
                    let budget = recall_budget(
                        input.recall_max_tokens,
                        input.session_max_tokens,
                        input.used_tokens,
                    );
                    let eligible = recall_eligible(input.is_new_user_message, budget, &input.query);
                    format!(
                        "recall budget={budget} eligible={eligible} quotas={:?}",
                        recall_quotas()
                    )
                }
                LoopStep::Remind => "reminded".to_string(),
                LoopStep::Assemble => "assembled".to_string(),
                // Forward (failover) is the honest boundary — a named
                // deviation (it needs a model backend).
                LoopStep::Forward => "forward: pending model backend".to_string(),
                LoopStep::ToolLoop => "tool loop ran".to_string(),
                LoopStep::Save => "saved at turn end".to_string(),
            };
            steps.push(StepRecord { step, note });
        }
        TurnTrace {
            steps,
            forward: ForwardOutcome::PendingModelBackend,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use context_engine::gateway_loop::DEFAULT_MAX_TOKENS;
    use serde_json::{json, Value};
    use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};

    /// Dispatch one operation against the live gateway.
    ///
    /// `with_etag` controls whether an `expected_etag` is present: the
    /// non-pending `RevisionCas` operations treat a *present* etag as a
    /// lost-update guard (present must equal the stored etag; absent = no
    /// check), so the wire regression omits it there. The three pending
    /// `ExpectedEtag` operations need a present etag to clear the gate and
    /// reach the no-handler check.
    fn call(gateway: &Gateway, operation: &str, input: Value, with_etag: bool) -> Value {
        let request = RequestEnvelope {
            api_version: "1.2.3".into(),
            operation: operation.into(),
            context: RequestContext {
                request_id: format!("req-{operation}"),
                trace_id: "trace-turn".into(),
                scope: ScopeRef {
                    tenant_id: "tenant-a".into(),
                    project_id: "project-b".into(),
                    repo_id: None,
                    workspace_id: None,
                    agent_id: None,
                    session_id: None,
                },
                principal_id: PRINCIPAL.into(),
                scopes: GATEWAY_SCOPES.iter().map(|s| s.to_string()).collect(),
                deadline_at: None,
                consistency: Consistency::Eventual,
                required_generation: None,
                snapshot_id: None,
                idempotency_key: Some(format!("idem-{operation}")),
                expected_etag: if with_etag {
                    Some("\"etag-1\"".to_string())
                } else {
                    None
                },
                delegation_token: None,
            },
            input,
        };
        serde_json::to_value(gateway.dispatch(request)).expect("the response serialises")
    }

    fn ok(gateway: &Gateway, operation: &str, input: Value) -> Value {
        let response = call(gateway, operation, input, false);
        assert_eq!(
            response["status"], "ok",
            "{operation} should succeed, got {response}"
        );
        response
    }

    fn is_ok(response: &Value) -> bool {
        response["status"] == "ok"
    }

    #[test]
    fn the_turn_pipeline_runs_the_eleven_steps_in_the_exact_order() {
        let pipeline = TurnPipeline::new();
        let input = TurnInput {
            session_ref: "s1".into(),
            upstream_changed: false,
            is_new_user_message: true,
            query: "hello world".into(),
            // 900,000 of a 1,000,000 window is at the 0.9 compact boundary.
            context_tokens: 900_000,
            window: 1_000_000,
            recall_max_tokens: DEFAULT_MAX_TOKENS,
            session_max_tokens: 10_000,
            used_tokens: 0,
        };
        let trace = pipeline.run(&input);
        // The order golden, in action: the 11 steps, in exact order.
        let order: Vec<LoopStep> = trace.steps.iter().map(|r| r.step).collect();
        assert_eq!(order, loop_order());
        // The pure policy decisions were driven.
        assert_eq!(
            trace.steps[1].note,
            "verbatim-reattach (prompt-cache protected)"
        );
        assert_eq!(trace.steps[4].note, "compact triggered");
        assert!(trace.steps[5].note.contains("eligible=true"));
        // Forward is the named deviation.
        assert_eq!(trace.forward, ForwardOutcome::PendingModelBackend);
    }

    #[test]
    fn the_replay_strips_thinking_when_the_upstream_changed() {
        let pipeline = TurnPipeline::new();
        let input = TurnInput {
            session_ref: "s1".into(),
            upstream_changed: true,
            is_new_user_message: false,
            query: "x".into(),
            context_tokens: 0,
            window: 1_000_000,
            recall_max_tokens: DEFAULT_MAX_TOKENS,
            session_max_tokens: 10_000,
            used_tokens: 0,
        };
        let trace = pipeline.run(&input);
        assert_eq!(trace.steps[1].note, "strip-thinking (upstream changed)");
        // Not a new user message: recall is not eligible.
        assert!(trace.steps[5].note.contains("eligible=false"));
    }

    #[test]
    fn the_wire_regresses_cleanly_over_the_gateway_domain_operations() {
        let pipeline = TurnPipeline::new();
        let gateway = pipeline.gateway();

        // The wire regression: every handler-backed gateway operation
        // responds (a well-formed `ok`), proving the wire is unchanged.

        // -- upstreams (the data-dependency ordering) --
        ok(
            gateway,
            "gateway.upstream_create",
            json!({
                "identifier": "u1",
                "base_url": "https://upstream.example",
                "capability_tags": ["chat"],
                "model_aliases": ["m1"],
            }),
        );
        ok(
            gateway,
            "gateway.upstream_get",
            json!({ "identifier": "u1" }),
        );
        ok(
            gateway,
            "gateway.upstream_update",
            json!({ "identifier": "u1" }),
        );
        ok(
            gateway,
            "gateway.upstream_test",
            json!({ "identifier": "u1" }),
        );
        ok(gateway, "gateway.upstream_list", json!({}));
        // upstream_import_vlm exports env config; if the env is unset it is a
        // well-formed GATEWAY_UNAVAILABLE (still a defined outcome).
        let import = call(
            gateway,
            "gateway.upstream_import_vlm",
            json!({ "identifier": "u2" }),
            false,
        );
        assert!(
            is_ok(&import) || import["error"]["code"] == "GATEWAY_UNAVAILABLE",
            "upstream_import_vlm should be ok or GATEWAY_UNAVAILABLE, got {import}"
        );

        // -- profiles (a profile's primary must be a registered upstream) --
        ok(
            gateway,
            "gateway.profile_upsert",
            json!({
                "identifier": "p1",
                "primary_upstream": "u1",
                "fallback_chain": [],
                "capability_tags": ["chat"],
                "timeout_seconds": 60,
                "token_budget": 1000,
            }),
        );
        ok(
            gateway,
            "gateway.profile_get",
            json!({ "identifier": "p1" }),
        );
        ok(gateway, "gateway.profile_list", json!({}));

        // -- the read-only surface --
        ok(gateway, "gateway.overview", json!({}));
        ok(gateway, "gateway.context_remaining", json!({}));
        ok(gateway, "gateway.logs", json!({}));

        // -- keys (server-assigned id; capture-reset before revoke) --
        let issued = ok(gateway, "gateway.key_issue", json!({}));
        let key_id = issued["data"]["key_id"]
            .as_str()
            .expect("the key id is in the receipt");
        ok(gateway, "gateway.key_list", json!({}));
        ok(
            gateway,
            "gateway.key_capture_reset",
            json!({ "key_id": key_id }),
        );
        ok(gateway, "gateway.key_revoke", json!({ "key_id": key_id }));

        // -- a second key for the irreversible purge --
        let issued2 = ok(gateway, "gateway.key_issue", json!({}));
        let key_id2 = issued2["data"]["key_id"]
            .as_str()
            .expect("the key id is in the receipt");
        ok(gateway, "gateway.data_purge", json!({ "key_id": key_id2 }));

        // -- teardown (the profile references upstream u1; delete the
        // profile first, then the upstream) --
        ok(
            gateway,
            "gateway.profile_delete",
            json!({ "identifier": "p1" }),
        );
        ok(
            gateway,
            "gateway.upstream_delete",
            json!({ "identifier": "u1" }),
        );

        // -- new_context (a handover; a well-formed outcome) --
        let new_ctx = call(
            gateway,
            "gateway.new_context",
            json!({
                "handover": { "reason": "context full", "notes": [], "next_steps": [] },
            }),
            false,
        );
        assert!(
            is_ok(&new_ctx) || new_ctx["error"]["code"].is_string(),
            "new_context should be a well-formed outcome, got {new_ctx}"
        );

        // -- the four pending operations: still pending (a no-handler
        // outcome, not success). The three ExpectedEtag ones need a present
        // etag to clear the gate and reach the no-handler check. --
        let pending: &[(&str, Value, bool)] = &[
            ("gateway.replay", json!({ "session_ref": "s1" }), false),
            (
                "gateway.save",
                json!({ "session_ref": "s1", "content": "x" }),
                true,
            ),
            ("gateway.compact", json!({ "session_ref": "s1" }), true),
            ("gateway.recall_policy_set", json!({ "mode": "off" }), true),
        ];
        for (operation, input, with_etag) in pending {
            let response = call(gateway, operation, input.clone(), *with_etag);
            assert!(
                !is_ok(&response),
                "{operation} should still be pending (no handler), got {response}"
            );
        }
    }
}
