//! Skill domain lifecycle binding (`register_skill`).
//!
//! The `skill` domain exposes five operations: `skill.create` (SKILL-01),
//! `skill.update` (SKILL-02), `skill.remove` (SKILL-03), `skill.list`
//! (SKILL-04), `skill.read` (SKILL-05).
//!
//! **Named design decision (W-4.5):** the registered 5-op surface is
//! reconciled with the pure policy's *sole-mutation-entry* rule
//! (`retrieval_engine::skill_lifecycle::can_modify_skill` — only
//! `add_skill` may modify a skill; every other path is refused) as
//! follows:
//!
//! - `skill.create` is the **sole mutation (add) entry** — the surface
//!   counterpart of `add_skill`. Its `source` input is classified into one
//!   of the four sources by
//!   `retrieval_engine::skill_lifecycle::classify_add_skill_source`
//!   (data / git URL / GitHub tree URL / local one-time signed
//!   temp_upload); the classified kind is stored with the skill.
//! - `skill.update` and `skill.remove` are **refused by the gate**
//!   (`FORBIDDEN`, a named refusal): the sole-mutation-entry policy makes a
//!   skill immutable once added — it is replaced by adding a new version,
//!   not updated or removed in place. The refusal names the policy.
//! - `skill.list` / `skill.read` are read operations (they do not modify a
//!   skill, so they do not pass through the mutation gate).
//!
//! The pure policy lives in `retrieval_engine::skill_lifecycle` (the
//! sole-mutation-entry rule, the four-source classification, the channel
//! alignment — 11 enum / 9 registered — and the shared `skill` domain that
//! agent sharing and skill sharing share). This binding is that policy
//! driving the five live handlers — not a second copy of it.
//!
//! The development profile holds the skills in-process; the state does not
//! survive a restart — stated plainly, not hidden.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{decode, encode, Gateway, GatewayOutcome};
use retrieval_engine::skill_lifecycle::{can_modify_skill, classify_add_skill_source};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A stored skill (in-process; development profile).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillRecord {
    pub skill_id: String,
    pub name: String,
    /// The raw source as supplied by the caller.
    pub source: String,
    /// The classified source (the pure policy's `AddSkillSource` token).
    pub source_kind: String,
    pub content: String,
}

/// The in-process skill store (development profile: the state does not
/// survive a restart — stated plainly, not hidden).
#[derive(Debug, Default)]
pub struct SkillStore {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// The skills, keyed by skill id.
    skills: BTreeMap<String, SkillRecord>,
    /// Idempotent replay: key -> (request identity, stored result).
    idempotency: HashMap<String, (String, Value)>,
}

impl SkillStore {
    /// The sole mutation (add) entry: store a skill. The `source` is
    /// classified by the pure policy (`classify_add_skill_source`).
    fn skill_create(&self, request: &SkillCreateRequest) -> Result<SkillRecord, GatewayError> {
        let source = request.source.clone().unwrap_or_default();
        let kind = classify_add_skill_source(&source);
        let record = SkillRecord {
            skill_id: request.skill_id.clone(),
            name: request.name.clone(),
            source,
            source_kind: kind.as_str().to_string(),
            content: request.content.clone(),
        };
        let mut inner = ukma_types::lock::lock_recover(&self.inner);
        inner.skills.insert(record.skill_id.clone(), record.clone());
        Ok(record)
    }

    /// The sole-mutation-entry gate (the pure policy's `can_modify_skill`):
    /// only `add_skill` (the surface counterpart `skill.create`) may modify a
    /// skill; every other path is a named `FORBIDDEN` refusal.
    pub fn gate_check(&self, operation: &str) -> Result<(), GatewayError> {
        if !can_modify_skill(gate_token(operation)) {
            return Err(sole_mutation_entry_refusal(operation));
        }
        Ok(())
    }

    /// List the skills.
    pub fn skill_list(&self) -> Vec<SkillRecord> {
        let inner = ukma_types::lock::lock_recover(&self.inner);
        inner.skills.values().cloned().collect()
    }

    /// Read one skill (`NOT_FOUND` when absent).
    pub fn skill_read(&self, skill_id: &str) -> Result<SkillRecord, GatewayError> {
        let inner = ukma_types::lock::lock_recover(&self.inner);
        inner.skills.get(skill_id).cloned().ok_or_else(|| {
            GatewayError::new(
                "NOT_FOUND",
                format!("the skill {skill_id} was not found"),
                false,
            )
        })
    }

    /// Idempotency gate: `Ok(Some(result))` replays the stored result for a
    /// re-used key with the same request identity; `Err(IDEMPOTENCY_CONFLICT)`
    /// is the same key with a different request.
    pub fn idempotency_check(
        &self,
        key: &str,
        request_identity: &str,
    ) -> Result<Option<Value>, GatewayError> {
        if key.is_empty() {
            return Ok(None);
        }
        let inner = ukma_types::lock::lock_recover(&self.inner);
        match inner.idempotency.get(key) {
            Some((stored_identity, stored_result)) => {
                if stored_identity == request_identity {
                    Ok(Some(stored_result.clone()))
                } else {
                    Err(GatewayError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "the idempotency key was already used with a different request",
                        false,
                    ))
                }
            }
            None => Ok(None),
        }
    }

    /// Record a first-time idempotency key's result.
    pub fn idempotency_store(&self, key: &str, request_identity: &str, result: Value) {
        if key.is_empty() {
            return;
        }
        let mut inner = ukma_types::lock::lock_recover(&self.inner);
        inner
            .idempotency
            .insert(key.to_string(), (request_identity.to_string(), result));
    }
}

/// Wire the surface operation token onto the gate's canonical token.
/// `skill.create` is the surface counterpart of `add_skill` (the sole
/// mutation entry); `skill.update` / `skill.remove` are "other paths".
fn gate_token(operation: &str) -> &str {
    match operation {
        "skill.create" => "add_skill",
        other => other,
    }
}

/// The named refusal for a path the sole-mutation-entry policy forbids.
///
/// One wording for every refusal so `gate_check` and the `skill.update` /
/// `skill.remove` handlers can never drift.
fn sole_mutation_entry_refusal(operation: &str) -> GatewayError {
    GatewayError::new(
        "FORBIDDEN",
        format!(
            "{operation} is refused by the sole-mutation-entry policy \
             (W-4.5): only skill.create may add a skill; a skill is \
             immutable once added — replace it by adding a new version"
        ),
        false,
    )
}

/// The `skill.create` (SKILL-01) request.
#[derive(Debug, Clone, Deserialize, Serialize)]
struct SkillCreateRequest {
    skill_id: String,
    name: String,
    source: Option<String>,
    content: String,
}

/// The `skill.read` (SKILL-05) request.
#[derive(Debug, Clone, Deserialize)]
struct SkillReadRequest {
    skill_id: String,
}

/// Register the `skill` domain surface (the five operations, SKILL-01..05).
pub(crate) fn register_skill(gateway: &mut Gateway, store: &Arc<SkillStore>) -> Result<(), String> {
    // `skill.create` (SKILL-01): the sole mutation (add) entry — the source
    // is classified by the pure policy.
    let create = Arc::clone(store);
    gateway.register(
        "skill.create",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["skill:write"])?;
            // The gate: `skill.create` is the sole mutation entry (the
            // surface counterpart of `add_skill`).
            create.gate_check("skill.create")?;
            let request: SkillCreateRequest = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = create.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            let result = create.skill_create(&request)?;
            let data = encode(&result)?;
            create.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // `skill.update` (SKILL-02): refused by the sole-mutation-entry gate.
    let update = Arc::clone(store);
    gateway.register(
        "skill.update",
        Arc::new(move |ctx: &OpContext, _input: &Value| {
            ctx.require(&["skill:write"])?;
            // The gate refuses `skill.update` (an "other path"); the
            // `FORBIDDEN` refusal is the handler's outcome.
            update.gate_check("skill.update")?;
            // The gate refuses every path but `skill.create`. If that policy
            // ever changes this returns the same named refusal instead of
            // panicking the process (`unreachable!` in a request handler is a
            // remote-triggerable abort).
            Err(sole_mutation_entry_refusal("skill.update"))
        }),
    )?;

    // `skill.remove` (SKILL-03): refused by the sole-mutation-entry gate.
    let remove = Arc::clone(store);
    gateway.register(
        "skill.remove",
        Arc::new(move |ctx: &OpContext, _input: &Value| {
            ctx.require(&["skill:write"])?;
            // The gate refuses `skill.remove` (an "other path"); the
            // `FORBIDDEN` refusal is the handler's outcome.
            remove.gate_check("skill.remove")?;
            Err(sole_mutation_entry_refusal("skill.remove"))
        }),
    )?;

    // `skill.list` (SKILL-04).
    let list = Arc::clone(store);
    gateway.register(
        "skill.list",
        Arc::new(move |ctx: &OpContext, _input: &Value| {
            ctx.require(&["skill:read"])?;
            let result = list.skill_list();
            Ok(GatewayOutcome::data(encode(&result)?))
        }),
    )?;

    // `skill.read` (SKILL-05).
    let read = Arc::clone(store);
    gateway.register(
        "skill.read",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["skill:read"])?;
            let request: SkillReadRequest = decode(input)?;
            let result = read.skill_read(&request.skill_id)?;
            Ok(GatewayOutcome::data(encode(&result)?))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{Gateway, StaticScopes};
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    const READ: &str = "skill:read";
    const WRITE: &str = "skill:write";

    fn ctx(granted: Vec<String>, extra: impl Fn(&mut RequestContext)) -> RequestContext {
        let mut request = RequestContext {
            request_id: "req-skill".into(),
            trace_id: "trace-skill".into(),
            scope: ScopeRef {
                tenant_id: "tenant".into(),
                project_id: "project".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: granted.clone(),
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        };
        extra(&mut request);
        request
    }

    fn build_gateway(grants: &[&str]) -> Gateway {
        let store = Arc::new(SkillStore::default());
        let mut gateway = Gateway::new();
        register_skill(&mut gateway, &store).expect("the skill surface registers");
        let grants = StaticScopes::new().grant("principal", grants);
        gateway.with_scope_resolver(Arc::new(grants))
    }

    fn op(granted: Vec<String>, extra: impl Fn(&mut RequestContext)) -> OpContext {
        let request = ctx(granted.clone(), extra);
        OpContext::from_request(&request, granted)
    }

    fn keyed(key: &str) -> impl Fn(&mut RequestContext) + '_ {
        move |request: &mut RequestContext| request.idempotency_key = Some(key.to_string())
    }

    /// The full happy path: create (with a git URL source), read, list.
    #[test]
    fn skill_create_classifies_the_source_and_stores_the_kind() {
        let gateway = build_gateway(&[READ, WRITE]);
        let result = gateway
            .call(
                "skill.create",
                &op(vec![WRITE.into()], keyed("k-create")),
                &serde_json::json!({
                    "skill_id": "sk-1",
                    "name": "a skill",
                    "source": "git@github.com:acme/repo.git",
                    "content": "body"
                }),
            )
            .expect("a scoped skill.create");
        // The source is classified by the pure policy.
        assert_eq!(result.data["source_kind"], "git_url");
        assert_eq!(result.data["skill_id"], "sk-1");

        // A blank source is the `data` source.
        let result = gateway
            .call(
                "skill.create",
                &op(vec![WRITE.into()], keyed("k-create-2")),
                &serde_json::json!({
                    "skill_id": "sk-2",
                    "name": "inline",
                    "source": "",
                    "content": "inline body"
                }),
            )
            .expect("a scoped inline skill.create");
        assert_eq!(result.data["source_kind"], "data");

        // `skill.read` finds the created skill.
        let result = gateway
            .call(
                "skill.read",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({ "skill_id": "sk-1" }),
            )
            .expect("a scoped skill.read");
        assert_eq!(result.data["source_kind"], "git_url");
        assert_eq!(result.data["content"], "body");

        // `skill.list` returns the created skills.
        let result = gateway
            .call(
                "skill.list",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({}),
            )
            .expect("a scoped skill.list");
        assert_eq!(result.data.as_array().unwrap().len(), 2);
    }

    /// `skill.update` is refused by the sole-mutation-entry gate — the
    /// refusal is `FORBIDDEN` and names the policy (W-4.5).
    #[test]
    fn skill_update_is_refused_by_the_gate() {
        let gateway = build_gateway(&[READ, WRITE]);
        let error = gateway
            .call(
                "skill.update",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-upd".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({ "skill_id": "sk-1" }),
            )
            .unwrap_err();
        assert_eq!(error.code, "FORBIDDEN");
        assert!(
            error.safe_message.contains("sole-mutation-entry"),
            "the refusal names the policy: {}",
            error.safe_message
        );
    }

    /// `skill.remove` is refused by the sole-mutation-entry gate.
    #[test]
    fn skill_remove_is_refused_by_the_gate() {
        let gateway = build_gateway(&[READ, WRITE]);
        let error = gateway
            .call(
                "skill.remove",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-rm".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({ "skill_id": "sk-1" }),
            )
            .unwrap_err();
        assert_eq!(error.code, "FORBIDDEN");
        assert!(error.safe_message.contains("sole-mutation-entry"));
    }

    /// `skill.read` of an absent skill is `NOT_FOUND`.
    #[test]
    fn skill_read_of_an_absent_skill_is_not_found() {
        let gateway = build_gateway(&[READ, WRITE]);
        let error = gateway
            .call(
                "skill.read",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({ "skill_id": "absent" }),
            )
            .unwrap_err();
        assert_eq!(error.code, "NOT_FOUND");
    }

    /// `skill.create` is idempotent: a re-used key with the same request
    /// replays the stored result; the same key with a different request is
    /// `IDEMPOTENCY_CONFLICT`.
    #[test]
    fn skill_create_is_idempotent() {
        let gateway = build_gateway(&[READ, WRITE]);
        let first = gateway
            .call(
                "skill.create",
                &op(vec![WRITE.into()], keyed("k-idem")),
                &serde_json::json!({
                    "skill_id": "sk-9",
                    "name": "a",
                    "source": "data",
                    "content": "one"
                }),
            )
            .expect("first create");
        let replay = gateway
            .call(
                "skill.create",
                &op(vec![WRITE.into()], keyed("k-idem")),
                &serde_json::json!({
                    "skill_id": "sk-9",
                    "name": "a",
                    "source": "data",
                    "content": "one"
                }),
            )
            .expect("the replay of the same request");
        assert_eq!(first.data, replay.data);

        let error = gateway
            .call(
                "skill.create",
                &op(vec![WRITE.into()], keyed("k-idem")),
                &serde_json::json!({
                    "skill_id": "sk-9",
                    "name": "a",
                    "source": "data",
                    "content": "two"
                }),
            )
            .unwrap_err();
        assert_eq!(error.code, "IDEMPOTENCY_CONFLICT");
    }
}
