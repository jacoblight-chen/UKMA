//! Search, retrieve, update and the fact/conflict operations (MAPI-01..09).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::governance::ROOT_PURGE_AFTER_DAYS;
use super::*;

impl MemoryService {
    /// The scope a `memory.remember` record lands in.
    ///
    /// The requested target scope (lifted from the two-field wire scope) must
    /// be the caller's own tenant/project: anything else is
    /// `CROSS_SCOPE_DENIED` — the same rule every other write applies. A
    /// request without a target scope lands in the caller's scope.
    pub(super) fn remember_target_scope(
        ctx: &RequestContext,
        requested: Option<&traceability_engine::domain::ScopeRef>,
    ) -> Result<ukma_contracts::ScopeRef> {
        let Some(local) = requested else {
            return Ok(ctx.scope.clone());
        };
        if local.tenant_id != ctx.scope.tenant_id || local.project_id != ctx.scope.project_id {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: format!("{}/{}", local.tenant_id, local.project_id),
            });
        }
        Ok(ukma_contracts::ScopeRef {
            tenant_id: local.tenant_id.clone(),
            project_id: local.project_id.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        })
    }

    // -- MAPI-01 -------------------------------------------------------------

    /// `memory.open_agent_scope` — open a sub-agent scope with attenuated rights.
    pub fn open_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &OpenAgentScope,
    ) -> Result<AgentScopeView> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        let grant = &request.grant;
        if let Some(session_id) = &ctx.scope.session_id {
            if session_id != &grant.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: grant.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        let mut parent = self.delegation.authority(ctx);
        let mut state = self.lock();
        parent.depth = self.depth_of(&state, ctx);
        let expires_at = scope::validate_grant(&parent, grant)?;
        scope::check_concurrency(
            state
                .scopes
                .values()
                .filter(|record| {
                    !record.closed
                        && record.parent.tenant_id == parent.tenant_id
                        && !record.status.is_terminal()
                })
                .count(),
        )?;
        let budget = self.budget_for(&state, grant.depth)?;
        if grant.max_context_tokens > budget.agent_budget {
            return Err(MemoryError::ContextBudgetExceeded {
                requested: grant.max_context_tokens,
                remaining: budget.agent_budget,
            });
        }
        let scope_id = scope::scope_key(&parent.tenant_id, &grant.child_agent_id, &grant.task_id);
        if state.scopes.contains_key(&scope_id) {
            return Err(MemoryError::StateConflict {
                resource: scope_id,
                state: "already_open".to_string(),
                operation: "open_agent_scope".to_string(),
            });
        }
        let child_agent = grant.child_agent_id.clone();
        let depth = u64::from(grant.depth);
        state.scopes.insert(
            scope_id.clone(),
            ScopeRecord {
                grant: grant.clone(),
                parent: parent.clone(),
                status: AgentStatus::Starting,
                opened_at: self.now(),
                closed: false,
                evidence_refs: Vec::new(),
            },
        );
        let key = format!("{}:{}", parent.tenant_id, parent.agent_instance_id);
        if let Some(turn) = state.turns.get_mut(&key) {
            turn.running_children += 1;
        } else {
            state.turns.insert(
                key,
                TurnState {
                    turn: 0,
                    automatic_in_turn: 0,
                    running_children: 1,
                },
            );
        }
        let task_id = grant.task_id.clone();
        let max_context_tokens = grant.max_context_tokens;
        drop(state);
        // RM-E1: `memory.open_agent_scope` declares `memory.scope.opened`.
        // The event now travels on the durable outbox (closed payload, §40.6 —
        // ids and numbers only).
        self.record_event(
            "memory.scope.opened",
            &scope_id,
            depth,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "scope_id": scope_id,
                "child_agent_id": child_agent,
                "task_id": task_id,
                "depth": depth,
                "max_context_tokens": max_context_tokens,
            }),
        );
        Ok(AgentScopeView {
            scope_id,
            expires_at: format_rfc3339(expires_at),
        })
    }
    /// Drive the lifecycle of an open scope (runtime seam, §26.4).
    pub fn transition_scope(
        &self,
        ctx: &RequestContext,
        scope_id: &str,
        next: AgentStatus,
    ) -> Result<AgentStatus> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        let mut state = self.lock();
        let record = state
            .scopes
            .get_mut(scope_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("scope {scope_id}"),
            })?;
        if record.parent.tenant_id != ctx.scope.tenant_id {
            return Err(MemoryError::CrossScopeDenied {
                requested: scope_id.to_string(),
                actual: format!("tenant:{}", ctx.scope.tenant_id),
            });
        }
        record.status = scope::transition_status(record.status, next)?;
        Ok(record.status)
    }

    // -- MAPI-02 -------------------------------------------------------------

    /// `memory.close_agent_scope` — seal a child scope and hand over a folded result.
    pub fn close_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &CloseAgentScope,
    ) -> Result<CloseScopeResult> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let (grant, already_closed, status) = {
            let state = self.lock();
            let record =
                state
                    .scopes
                    .get(&request.scope_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: format!("scope {}", request.scope_id),
                    })?;
            if record.parent.tenant_id != ctx.scope.tenant_id
                || ctx.scope.agent_id.as_deref() != Some(record.grant.parent_agent_id.as_str())
            {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.scope_id.clone(),
                    actual: format!("tenant:{}", ctx.scope.tenant_id),
                });
            }
            (record.grant.clone(), record.closed, record.status)
        };
        if already_closed {
            return Ok(CloseScopeResult {
                closed: false,
                folded_result: None,
                status,
                evidence_refs: Vec::new(),
            });
        }

        let mut evidence_refs: Vec<String> = Vec::new();
        let folded_result = if request.fold_on_close {
            let refs: Vec<Ref> = {
                let state = self.lock();
                state
                    .items
                    .values()
                    .filter(|item| {
                        !item.tombstoned
                            && item.scope.agent_id.as_deref() == Some(grant.child_agent_id.as_str())
                            && item.scope.session_id.as_deref() == Some(grant.session_id.as_str())
                    })
                    .map(|item| item.reference())
                    .collect()
            };
            if refs.is_empty() {
                None
            } else {
                let source_refs: Vec<String> =
                    refs.iter().map(|reference| reference.id.clone()).collect();
                let fold_input = FoldInput {
                    episode_refs: refs,
                    policy_id: "close-scope".to_string(),
                    max_tokens: grant.max_context_tokens,
                    target_agent_id: grant.parent_agent_id.clone(),
                };
                let sources: Vec<MemoryItem> = {
                    let state = self.lock();
                    fold_input
                        .episode_refs
                        .iter()
                        .filter_map(|reference| state.items.get(&reference.id).cloned())
                        .collect()
                };
                let result = MemoryService::fold_sources(&sources, &fold_input, None)?;
                evidence_refs = result.protected_evidence_refs.clone();
                let _ = source_refs;
                Some(result)
            }
        } else {
            None
        };

        let mut state = self.lock();
        let record =
            state
                .scopes
                .get_mut(&request.scope_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("scope {}", request.scope_id),
                })?;
        let terminal = if record.status.is_terminal() {
            record.status
        } else {
            let running = if record.status == AgentStatus::Starting {
                scope::transition_status(record.status, AgentStatus::Running)?
            } else {
                record.status
            };
            scope::transition_status(running, AgentStatus::Partial)?
        };
        record.status = scope::transition_status(terminal, AgentStatus::Folding)?;
        record.status = scope::transition_status(AgentStatus::Folding, AgentStatus::Sealed)?;
        record.closed = true;
        record.evidence_refs = evidence_refs.clone();
        let status = record.status;
        let key = format!(
            "{}:{}",
            record.parent.tenant_id, record.grant.parent_agent_id
        );
        let child_agent = record.grant.child_agent_id.clone();
        if let Some(turn) = state.turns.get_mut(&key) {
            turn.running_children = turn.running_children.saturating_sub(1);
        }
        let scope_ref = request.scope_id.clone();
        let folded = folded_result.is_some();
        drop(state);
        // RM-E1: `memory.close_agent_scope` declares `memory.scope.closed`.
        // The event now travels on the durable outbox (closed payload, §40.6 —
        // ids and flags only, never the folded text).
        self.record_event(
            "memory.scope.closed",
            &scope_ref,
            1,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "scope_id": scope_ref,
                "child_agent_id": child_agent,
                "status": format!("{status:?}").to_lowercase(),
                "folded": folded,
                "evidence_refs": evidence_refs.len(),
            }),
        );
        Ok(CloseScopeResult {
            closed: true,
            folded_result,
            status,
            evidence_refs,
        })
    }

    // -- MAPI-03 -------------------------------------------------------------

    /// `memory.put_working_block` — write a working-memory block inside the budget.
    pub fn put_working_block(
        &self,
        ctx: &RequestContext,
        request: &PutWorkingBlock,
    ) -> Result<Ref> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        if input.session_id.trim().is_empty() || input.agent_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.session_id".to_string(),
                reason: "session and agent ids must be non-empty".to_string(),
            });
        }
        if input.content.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.content".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if input.language.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.language".to_string(),
                reason: "must be a BCP-47 tag".to_string(),
            });
        }
        if !input.priority.is_finite() || !(0.0..=1.0).contains(&input.priority) {
            return Err(MemoryError::InvalidArgument {
                field: "input.priority".to_string(),
                reason: format!("must be in [0,1], got {}", input.priority),
            });
        }
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        // RM-B1: the tenant/project prefix is applied once, at the gateway
        // projection (`OpContext::to_request_context`), so the replay ledger
        // shared by every operation holds ONE key shape. Taking the key as
        // projected — never a second prefix of its own — keeps this site and
        // the other 56 lookup/insert sites on the same string.
        let idem_key = ctx.idempotency_key.clone();
        if let Some(session_id) = &requested.session_id {
            if session_id != &input.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &input.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        // Idempotent replay (§3.3): same key + same parameters → replay
        // the original block without allocating a new one; same key +
        // different parameters → IDEMPOTENCY_CONFLICT. The key is scoped
        // by (tenant, project); the fingerprint covers the semantic input
        // only — request/trace ids never enter it, so resubmissions with
        // fresh ids still replay.
        let fingerprint = request_fingerprint(
            "memory.put_working_block",
            &format!(
                "{}|{}|{:?}|{}|{}|{}|{}|{:?}|{}",
                input.session_id,
                input.agent_id,
                input.block_type,
                input.content,
                input.language,
                input.priority,
                input.protected,
                input.expires_after_turns,
                request.automatic
            ),
        );
        if let Some(key) = &idem_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict {
                        key: ctx.idempotency_key.clone().unwrap_or_default(),
                    });
                }
                return Ok(Ref::new(
                    previous.resource_id.clone(),
                    MemoryKind::Working,
                    previous.etag.clone(),
                ));
            }
        }
        let depth = self.depth_of(&state, ctx);
        let budget = self.budget_for(&state, depth)?;
        let used = Self::used_tokens(
            &state,
            &requested.tenant_id,
            &requested.project_id,
            &input.session_id,
            &input.agent_id,
        );
        // Mask PII on write when privacy is enabled (M9-S08): the stored text
        // and the budget it consumes are both the masked content.
        let content = self.mask_on_write(&mut state, "content", &input.content)?;
        let tokens = token_count(&content);
        let remaining = budget.wm.saturating_sub(used);
        check_allocation(remaining, tokens)?;

        let turn_key = Self::turn_key(
            &requested.tenant_id,
            &requested.project_id,
            &input.session_id,
            &input.agent_id,
        );
        if request.automatic {
            let turn = state.turns.entry(turn_key.clone()).or_default();
            if turn.automatic_in_turn >= crate::domain::MAX_BLOCKS_PER_TURN {
                return Err(MemoryError::ResourceLimit {
                    detail: format!(
                        "at most {} automatic blocks per turn (§21.2)",
                        crate::domain::MAX_BLOCKS_PER_TURN
                    ),
                });
            }
            turn.automatic_in_turn += 1;
        }
        let current_turn = state.turns.entry(turn_key).or_default().turn;
        let sequence = state.next_sequence();
        let block_id = format!(
            "wmb:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let etag = block_etag(&block_id, 1);
        let block = Block {
            id: block_id.clone(),
            scope: ItemScope {
                session_id: Some(input.session_id.clone()),
                agent_id: Some(input.agent_id.clone()),
                ..requested
            },
            kind: input.block_type,
            content: content.clone(),
            language: input.language.clone(),
            priority: input.priority,
            protected: input.protected,
            preserve_rules: if input.protected {
                vec![PreserveRule::UserPin]
            } else {
                Vec::new()
            },
            expires_after_turns: input.expires_after_turns,
            state: WorkingState::Staged,
            revision: 1,
            etag: etag.clone(),
            token_count: tokens,
            created_at: self.now(),
            page_id: None,
            evidence_refs: Vec::new(),
            automatic: request.automatic,
            turn: current_turn,
            referenced: false,
        };
        state.blocks.insert(block_id.clone(), block);
        if let Some(block) = state.blocks.get_mut(&block_id) {
            block.state = WorkingState::Active;
        }
        if let Some(key) = idem_key {
            state.idempotency.insert(
                key,
                IdempotentOutcome {
                    fingerprint,
                    resource_id: block_id.clone(),
                    etag: etag.clone(),
                },
            );
        }
        drop(state);
        // ADR-066: every mutation is published on the durable outbox. The
        // payload carries identity and shape only — never the block's content
        // (closed payload, §40.6).
        self.record_event(
            "memory.working.updated",
            &block_id,
            sequence,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "block_id": block_id,
                "block_type": format!("{:?}", input.block_type),
                "session_id": input.session_id,
                "agent_id": input.agent_id,
                "language": input.language,
                "priority": input.priority,
                "protected": input.protected,
                "automatic": request.automatic,
                "revision": 1,
            }),
        );
        Ok(Ref::new(block_id, MemoryKind::Working, etag))
    }

    /// Start a new turn for a session/agent pair in the caller's scope.
    ///
    /// Blocks written with `expires_after_turns = n` leave working memory once
    /// `n` turns have elapsed (§21.2), and the automatic-block cap of the turn
    /// is reset.
    ///
    /// RM-B2: the turn belongs to one sandbox — the scope leads the turn key
    /// and the expiry scan, so a turn of tenant-a's session `s1` never
    /// advances or expires tenant-b's session `s1`.
    pub fn begin_turn(&self, ctx: &RequestContext, session_id: &str, agent_id: &str) -> u64 {
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let key = Self::turn_key(
            &requested.tenant_id,
            &requested.project_id,
            session_id,
            agent_id,
        );
        let turn = state.turns.entry(key).or_default();
        turn.turn += 1;
        turn.automatic_in_turn = 0;
        let current = turn.turn;
        let mut expired: Vec<String> = Vec::new();
        for block in state.blocks.values() {
            if block.scope.session_id.as_deref() != Some(session_id)
                || block.scope.agent_id.as_deref() != Some(agent_id)
                || block.scope.tenant_id != requested.tenant_id
                || block.scope.project_id != requested.project_id
                || block.state != WorkingState::Active
            {
                continue;
            }
            if let Some(limit) = block.expires_after_turns {
                if current.saturating_sub(block.turn) >= u64::from(limit) {
                    expired.push(block.id.clone());
                }
            }
        }
        for id in expired {
            if let Some(mut block) = state.blocks.remove(&id) {
                block.state = WorkingState::Evicted;
                state.evicted.insert(id, block);
            }
        }
        current
    }

    // -- MAPI-04 -------------------------------------------------------------

    /// `memory.list_working_blocks` — list the blocks of one sandbox.
    pub fn list_working_blocks(
        &self,
        ctx: &RequestContext,
        request: &ListWorkingBlocks,
    ) -> Result<Page<MemoryView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &request.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &request.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        let mut blocks: Vec<&Block> = state
            .blocks
            .iter()
            .filter(|(_, block)| {
                block.state == WorkingState::Active
                    && block.scope.session_id.as_deref() == Some(request.session_id.as_str())
                    && block.scope.agent_id.as_deref() == Some(request.agent_id.as_str())
                    && block.scope.tenant_id == requested.tenant_id
                    && block.scope.project_id == requested.project_id
            })
            .map(|(_, block)| block)
            .collect();
        blocks.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.etag.cmp(&right.etag))
        });
        let views: Vec<MemoryView> = blocks
            .into_iter()
            .map(|block| self.block_view(block))
            .collect();
        build_page(views, &request.page)
    }

    /// Turn on which the block was written.
    pub fn block_turn(&self, block_id: &str) -> Option<u64> {
        self.lock().blocks.get(block_id).map(|block| block.turn)
    }

    /// Whether a block was written automatically by the runtime.
    pub fn block_is_automatic(&self, block_id: &str) -> Option<bool> {
        self.lock()
            .blocks
            .get(block_id)
            .map(|block| block.automatic)
    }

    /// Evidence references attached to a block.
    pub fn block_evidence(&self, block_id: &str) -> Vec<String> {
        self.lock()
            .blocks
            .get(block_id)
            .map(|block| block.evidence_refs.clone())
            .unwrap_or_default()
    }

    /// Instant the page stops being openable.
    pub fn page_expires_at(&self, page_id: &str) -> Option<i64> {
        self.lock().pages.get(page_id).map(|page| page.expires_at)
    }

    /// Index generation the page was written under.
    pub fn page_generation(&self, page_id: &str) -> Option<String> {
        self.lock()
            .pages
            .get(page_id)
            .map(|page| page.generation.clone())
    }

    /// Instant the scope was opened.
    pub fn scope_opened_at(&self, scope_id: &str) -> Option<i64> {
        self.lock()
            .scopes
            .get(scope_id)
            .map(|record| record.opened_at)
    }

    pub(super) fn block_view(&self, block: &Block) -> MemoryView {
        MemoryView {
            reference: Ref::new(block.id.clone(), MemoryKind::Working, block.etag.clone()),
            kind: MemoryKind::Working,
            state: block.state.as_str().to_string(),
            summary: Some(block.content.clone()),
            content: Some(block.content.clone()),
            evidence: Vec::new(),
            trust: block.priority.clamp(0.0, 1.0),
            version: block.etag.clone(),
            token_count: block.token_count,
            folded: block.kind == BlockKind::FoldedResult,
            language: block.language.clone(),
            abstract_line: None,
            overview: None,
            freshness: None,
            key_facts: Vec::new(),
            redacted: false,
        }
    }

    // -- MAPI-05 -------------------------------------------------------------

    /// `memory.remove_working_block` — remove a block, refusing protected ones.
    pub fn remove_working_block(
        &self,
        ctx: &RequestContext,
        request: &RemoveWorkingBlock,
    ) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let block = state
            .blocks
            .get(&request.block.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("block {}", request.block.id),
            })?;
        if !requested.same_tenant_project(&block.scope) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", block.scope.tenant_id, block.scope.project_id),
            });
        }
        if block.protected || !block.preserve_rules.is_empty() {
            return Err(MemoryError::PolicyDenied {
                reason: "block is protected by a preserve rule (§22.2 R1–R8)".to_string(),
            });
        }
        if request.expected_etag != block.etag {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: block.etag.clone(),
            });
        }
        let revision = block.revision;
        let reference = Ref::new(
            request.block.id.clone(),
            MemoryKind::Working,
            block.etag.clone(),
        );
        let mut removed =
            state
                .blocks
                .remove(&request.block.id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("block {}", request.block.id),
                })?;
        removed.state = WorkingState::Evicted;
        let tombstone = deletion::tombstone_revision(&request.block.id, revision);
        state.evicted.insert(request.block.id.clone(), removed);
        drop(state);
        let outcome =
            deletion::build_receipt(reference, tombstone, &DeletionGuards::default(), None)?;
        // ADR-066: the removal is a domain event like any other mutation.
        self.record_event(
            "memory.working.removed",
            &request.block.id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "block_id": request.block.id,
                "revision": revision,
                "tombstone": true,
            }),
        );
        Ok(outcome.receipt)
    }

    // -- MAPI-06 -------------------------------------------------------------

    /// `memory.store_episode` — persist an episode under idempotency.
    pub fn store_episode(
        &self,
        ctx: &RequestContext,
        request: &StoreEpisode,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        if input.session_id.trim().is_empty() || input.agent_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.session_id".to_string(),
                reason: "session and agent ids must be non-empty".to_string(),
            });
        }
        if input.summary.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.summary".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if !input.importance_score.is_finite() || !(0.0..=1.0).contains(&input.importance_score) {
            return Err(MemoryError::InvalidArgument {
                field: "input.importance_score".to_string(),
                reason: format!("must be in [0,1], got {}", input.importance_score),
            });
        }
        if input.agent_depth > scope::MAX_DEPTH {
            return Err(MemoryError::PolicyDenied {
                reason: format!(
                    "agent_depth {} exceeds max_depth {} (§26.4)",
                    input.agent_depth,
                    scope::MAX_DEPTH
                ),
            });
        }
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &input.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &input.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        for item in &input.evidence {
            item.validate()?;
        }
        let mut state = self.lock();
        // M9-S08-T8: an episode summary is a write like any other, so the
        // masking policy applies to it. Masking before the idempotency
        // fingerprint means a retry of the same plaintext is still one request.
        let masked_summary = self.mask_on_write(&mut state, "summary", &input.summary)?;
        // RM-B4: key facts are user text like the summary — they are masked
        // on write too, and a masking failure refuses the whole write (never
        // silently keeps the plaintext). The masked form is what the
        // fingerprint covers and what lands in the episode, so the plaintext
        // never reaches a stored field or a hash of one.
        let masked_key_facts: Vec<String> = input
            .key_facts
            .iter()
            .map(|fact| self.mask_on_write(&mut state, "key_fact", fact))
            .collect::<Result<Vec<String>>>()?;
        let fingerprint = request_fingerprint(
            "memory.store_episode",
            &format!(
                "{}|{}|{}|{}|{:?}",
                input.session_id,
                input.agent_id,
                masked_summary,
                masked_key_facts.join("\u{1f}"),
                input.episode_type
            ),
        );
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                return Ok(ChangeReceipt {
                    resource_id: previous.resource_id.clone(),
                    etag: previous.etag.clone(),
                    changed: false,
                    events: Vec::new(),
                });
            }
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let sequence = state.next_sequence();
        let id = format!(
            "mem:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let mut revisions = MemoryRecord::new(
            id.clone(),
            masked_summary.clone(),
            String::new(),
            input.evidence.clone(),
            now,
            input.agent_id.clone(),
        );
        if !masked_key_facts.is_empty() {
            revisions.append(
                &MemoryPatch {
                    key_facts: Some(masked_key_facts.clone()),
                    ..MemoryPatch::default()
                },
                Vec::new(),
                now,
                &input.agent_id,
            )?;
        }
        let etag = revisions.head().etag.clone();
        let episode = Episode {
            id: id.clone(),
            session_id: input.session_id.clone(),
            task_id: ctx
                .scope
                .workspace_id
                .clone()
                .unwrap_or_else(|| "task-unspecified".to_string()),
            agent_id: input.agent_id.clone(),
            depth: input.agent_depth,
            created_at: now,
            episode_type: input.episode_type,
            summary: masked_summary.clone(),
            full_text_ref: input.full_text_ref.clone(),
            key_facts: masked_key_facts.clone(),
            outcome: input.outcome,
            importance_score: input.importance_score,
            fold_level: 0,
            parent_episode_id: None,
            source_refs: input.source_refs.clone(),
            trust: Trust::default(),
            state: crate::domain::EpisodeState::Active,
            held_from: None,
            active_until: fsrs::effective_active_until(now, None, input.agent_depth),
            purge_after: now + ROOT_PURGE_AFTER_DAYS * 86_400,
            fsrs: FsrsState::default(),
            last_review: now,
            last_referenced_at: None,
            legal_hold: false,
            pinned: false,
            pending_review: false,
            active_job: false,
            protected_refs: Vec::new(),
            language: input.language.clone(),
        };
        episode.validate()?;
        state.items.insert(
            id.clone(),
            MemoryItem {
                kind: MemoryKind::Episodic,
                scope: ItemScope {
                    session_id: Some(input.session_id.clone()),
                    agent_id: Some(input.agent_id.clone()),
                    ..requested
                },
                revisions,
                episode: Some(episode),
                windows: Vec::new(),
                tombstoned: false,
                verification: VerificationState::Unverified,
                fold_level: 0,
                translations: Vec::new(),
                user_signals: Vec::new(),
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: id.clone(),
                    etag: etag.clone(),
                },
            );
        }
        drop(state);
        // ADR-066: the receipt already names `memory.episode.committed`; the
        // event now really travels on the durable outbox. The summary never
        // enters the payload (closed payload, §40.6).
        self.record_event(
            "memory.episode.committed",
            &id,
            sequence,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "episode_id": id,
                "session_id": input.session_id,
                "agent_id": input.agent_id,
                "episode_type": format!("{:?}", input.episode_type),
                "importance_score": input.importance_score,
            }),
        );
        Ok(ChangeReceipt {
            resource_id: id,
            etag,
            changed: true,
            events: vec!["memory.episode.committed".to_string()],
        })
    }

    // -- MAPI-07 -------------------------------------------------------------

    /// `memory.search` — search every store the caller may read.
    ///
    /// Small corpora are scanned directly (exact BM25 statistics over the visible
    /// set). Above [`search::MAX_CANDIDATES`] records the candidate index selects
    /// the documents that contain a query term first, so the resource limit applies
    /// to **matches** rather than to the whole store, and a 1M-record corpus stays
    /// queryable.
    pub fn search(&self, ctx: &RequestContext, request: &SearchMemory) -> Result<Page<MemoryView>> {
        self.search_with_report(ctx, request).map(|(page, _)| page)
    }

    /// ML-C1 (docs/UKMA_L0-L5_Multilingual_Plan.md): `search` plus the internal
    /// `ChannelReport`. The report is **not** a wire field (the v1.2.3 response
    /// schema has no `report`); it exists so an operator — and the same-process
    /// tests — can see which channels ran and which were skipped with why
    /// (graph / temporal / cross-language), never disguised as an empty result.
    #[doc(hidden)]
    pub fn search_with_report(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<(Page<MemoryView>, search::ChannelReport)> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.query.tenant_wide {
            // Gated: a `tenant_wide` search widens the sandbox check to
            // tenant/project, so it requires the elevated scope.
            self.authorizer.require_scope(ctx, SCOPE_TENANT_ADMIN)?;
        }
        search::validate_query(&request.query)?;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        // FC-C4: the query is tokenized with the same analyser the index was
        // rebuilt with, so CJK terms compare like with like.
        // ML-B7: fold the query when folding is enabled, matching the index's
        // folded document tokens so `café` (indexed) meets `cafe` (queried).
        let folded_query;
        let query_ref: &str = if self.fold {
            folded_query = storage_ports::fold_diacritics(&request.query.query);
            &folded_query
        } else {
            &request.query.query
        };
        let query_tokens = search::tokenize_with(query_ref, self.cjk_analyzer.as_deref());

        // RM-F4: the embedder is I/O (a model call) and the shared service
        // state is one lock — the query vector is computed BEFORE the lock is
        // taken, so one slow embedder cannot block every other request. The
        // rebuild has to settle first: it also embeds (ADR-071), and the
        // "does the index carry vectors" answer that gates the out-of-lock
        // decision must be the answer the scoring block below sees. The vector
        // channel still runs only when the index carries vectors.
        let rerank_off = request
            .query
            .rerank
            .as_deref()
            .is_some_and(|policy| policy.eq_ignore_ascii_case("off"));
        let index_has_vectors = {
            let mut state = self.lock();
            if state.index_stale || state.index.is_empty() {
                // One rebuild per mutation burst, never per query (ADR-071).
                self.rebuild_index(&mut state);
            }
            state.index.has_vectors()
        };
        let query_embedding: Option<std::result::Result<Vec<Vec<f32>>, String>> =
            if rerank_off || !index_has_vectors {
                None
            } else {
                self.embedder.as_deref().map(|port| {
                    port.embed(
                        &self.embedding_profile,
                        std::slice::from_ref(&request.query.query),
                    )
                    .map_err(|error| error.to_string())
                })
            };

        let (docs, channels) = {
            let mut state = self.lock();
            if state.index_stale || state.index.is_empty() {
                // A mutation landed while the query was being embedded; the
                // index is brought forward here (the query vector still ranks
                // against the current generation below).
                self.rebuild_index(&mut state);
            }
            // ADR-067/ADR-071: `namespaces` narrows the partitions considered;
            // an empty list means "the caller's own namespace".
            let namespaces = &request.query.namespaces;
            let in_namespace = |tenant: &str, project: &str| -> bool {
                // A namespace can never widen the caller's tenant (§40.7).
                if tenant != requested.tenant_id {
                    return false;
                }
                if namespaces.is_empty() {
                    return true;
                }
                namespaces.iter().any(|prefix| {
                    let trimmed = prefix.trim_end_matches('/');
                    let full = format!("{tenant}/{project}");
                    trimmed == full || trimmed == tenant || full.starts_with(&format!("{trimmed}/"))
                })
            };
            let (mut candidate_ids, overflow) = if namespaces.is_empty() {
                state.index.candidates(
                    &query_tokens,
                    &requested.tenant_id,
                    Some(&requested.project_id),
                )
            } else {
                state
                    .index
                    .candidates_multi(&query_tokens, &|tenant, project| {
                        in_namespace(tenant, project)
                    })
            };
            if overflow {
                return Err(MemoryError::ResourceLimit {
                    detail: format!(
                        "the query matches more than {} records; narrow it with filters",
                        search::MAX_CANDIDATES
                    ),
                });
            }
            candidate_ids.retain(|id| {
                state.items.get(id).is_some_and(|item| {
                    !item.tombstoned
                        && Self::visible_to_scoped(&requested, item, request.query.tenant_wide)
                })
            });

            let mut report = search::ChannelReport::default();
            let per_channel = request
                .query
                .max_results
                .saturating_mul(4)
                .clamp(request.query.max_results, search::MAX_RESULTS)
                as usize;
            let lexical = state
                .index
                .bm25_rank(&query_tokens, &candidate_ids, per_channel);
            report.executed.push("lexical");

            // Vector channel: embed the *query only*; the corpus was embedded at
            // index time (ADR-071). The embedding itself was computed above,
            // outside the lock (RM-F4).
            let mut vector = Vec::new();
            if rerank_off {
                report.skipped.push((
                    "vector",
                    "rerank=off: the caller asked for lexical scoring only".to_string(),
                ));
            } else if !state.index.has_vectors() {
                report.skipped.push((
                    "vector",
                    "no embedding profile configured; lexical channel is authoritative".to_string(),
                ));
            } else if let Some(embedding) = query_embedding {
                match embedding {
                    Ok(vectors) if vectors.len() == 1 => {
                        let scope_ids: Vec<String> = candidate_ids.clone();
                        // FC-C2: Matryoshka two-stage retrieval when the index
                        // carries a coarse recall space (256d coarse recall →
                        // full-dimension re-score); single-stage indexes keep
                        // the historical path unchanged.
                        let coarse = state.index.coarse_dimension();
                        match state.index.two_stage_vector_rank(
                            &vectors[0],
                            &scope_ids,
                            per_channel,
                        ) {
                            Some(ranked) => {
                                if let Some(coarse_dim) = coarse {
                                    let full_dim = state.index.vector_dimension();
                                    report.defaults.push((
                                        "two_stage_vector",
                                        format!(
                                            "coarse {coarse_dim}d recall -> {full_dim}d full-dimension re-score; the truncated stage never ships as a final score"
                                        ),
                                    ));
                                }
                                vector = ranked;
                            }
                            None => {
                                vector =
                                    state
                                        .index
                                        .vector_rank(&vectors[0], &scope_ids, per_channel);
                            }
                        }
                        report.executed.push("vector");
                    }
                    Ok(_) => report.skipped.push((
                        "vector",
                        "embedding port returned an unexpected number of query vectors".into(),
                    )),
                    Err(error) => report
                        .skipped
                        .push(("vector", format!("MODEL_UNAVAILABLE: {error}"))),
                }
            } else if self.embedder.is_some() {
                // RM-F4: the vector was computed before the lock, so an absent
                // one here with a live embedder means the index changed while
                // the query was being embedded (a mutation made it stale):
                // reported as the race it is, not as a missing model.
                report.skipped.push((
                    "vector",
                    "the index changed while the query was being embedded; retry the search"
                        .to_string(),
                ));
            } else {
                report.skipped.push((
                    "vector",
                    "embedding profile registered without a live embedder".to_string(),
                ));
            }

            // ML-C1 (docs/UKMA_L0-L5_Multilingual_Plan.md): the planner runs on
            // the query/adapter hints and its executed/skipped set is merged
            // into the *internal* report (no new wire field). A channel that
            // cannot run is reported, never disguised as an empty result
            // (§24.1). The `vector` and `bm25` strategies are already reported
            // above with a precise reason (the lexical channel IS the bm25
            // channel), so only the strategies this path does not otherwise
            // account for are merged: graph, temporal and cross-language.
            // `is_mixed_script` collapses Hiragana/Katakana into one family
            // (2027-01-01 fix): a Japanese query is not a multilingual query.
            let multilingual = crate::language::is_mixed_script(&request.query.query);
            let plan = retrieval_engine::plan(retrieval_engine::QueryHints {
                exact_identifier: false,
                vector_available: state.index.has_vectors() && self.embedder.is_some(),
                // The memory search path carries no graph or temporal channel.
                graph_available: false,
                temporal_available: false,
                bm25_available: true,
                // No cross-lingual index implementation exists (named, not faked).
                cross_lingual_available: false,
                multilingual,
            });
            for strategy in &plan.executed {
                let name = strategy.as_str();
                if name == "vector" || name == "bm25" {
                    continue;
                }
                if !report.executed.contains(&name) {
                    report.executed.push(name);
                }
            }
            for (strategy, reason) in &plan.skipped {
                let name = strategy.as_str();
                if name == "vector" || name == "bm25" {
                    continue;
                }
                if !report.skipped.iter().any(|(existing, _)| *existing == name) {
                    report.skipped.push((name, (*reason).to_string()));
                }
            }

            // Build the bounded candidate documents used for filtering/scoring.
            let mut ids: BTreeSet<&String> = candidate_ids.iter().collect();
            ids.extend(vector.iter().map(|(id, _)| id));
            let mut docs = Vec::with_capacity(ids.len());
            for id in ids {
                let Some(item) = state.items.get(id) else {
                    continue;
                };
                // A `tenant_wide` read widens this check to tenant/project too,
                // matching the candidate `retain` above (MAPI-31).
                if item.tombstoned
                    || !Self::visible_to_scoped(&requested, item, request.query.tenant_wide)
                {
                    continue;
                }
                let head = item.revisions.head();
                docs.push(SearchDocument {
                    id: id.clone(),
                    kind: item.kind,
                    text: item.text(),
                    created_at: head.created_at,
                    trust: self
                        .view(item, DetailLevel::Summary, u32::MAX, false)?
                        .trust,
                    importance: item_importance(item),
                    language: head_language(item),
                    folded: item.fold_level > 0,
                    token_count: token_count(&item.text()),
                });
            }
            let channels = search::Channels {
                lexical,
                vector,
                report,
            };
            (docs, channels)
        };

        // FMA §10.6: a confident language preference reorders results. The
        // counts come from the visible corpus itself (the honest proxy this
        // layer holds; the session-turn history lives one level up) and the
        // threshold gate lives in `confident_preferred_language` — a weak
        // prior yields `None`, i.e. no reordering.
        let preferred = Self::confident_language_preference(&docs);
        // ML-A1: the decided detection of the query text (tag + basis) sits
        // between the declared language and the learned preference in the
        // effective-language chain (und-* and undetermined answers gate to
        // `None`).
        let detected = crate::language::decided_query_detection(&request.query.query);
        let mut outcome = search::rerank_and_fuse_with(
            &request.query,
            &docs,
            channels,
            now,
            preferred.as_deref(),
            detected
                .as_ref()
                .map(|detection| (detection.tag.as_str(), detection.basis)),
        )?;
        // ADR-071: an optional cross-encoder pass over the fused head.
        //
        // A reranker that cannot run is a quality regression, not an error: the
        // fused order stands and the report records the skip, so a caller can
        // tell "reranked" from "fused" without guessing.
        // `rerank_off` was resolved before the lock (RM-F4) and applies to both
        // the vector channel and this pass.
        if !rerank_off {
            if let Some(reranker) = self.reranker.as_deref() {
                let head = outcome.hits.len().min(MAX_RERANK_CANDIDATES);
                if head > 0 {
                    let texts: BTreeMap<&str, &str> = docs
                        .iter()
                        .map(|doc| (doc.id.as_str(), doc.text.as_str()))
                        .collect();
                    let candidates: Vec<(String, String)> = outcome.hits[..head]
                        .iter()
                        .map(|hit| {
                            (
                                hit.id.clone(),
                                texts
                                    .get(hit.id.as_str())
                                    .copied()
                                    .unwrap_or_default()
                                    .to_string(),
                            )
                        })
                        .collect();
                    match reranker.rerank(
                        &self.embedding_profile,
                        &request.query.query,
                        &candidates,
                    ) {
                        Ok(ranked) => {
                            let mut reordered: Vec<search::RankedHit> = Vec::new();
                            for (id, score) in ranked {
                                if let Some(position) =
                                    outcome.hits.iter().position(|hit| hit.id == id)
                                {
                                    let mut hit = outcome.hits.remove(position);
                                    hit.score = score;
                                    hit.channel_ranks
                                        .insert("rerank".to_string(), reordered.len() + 1);
                                    reordered.push(hit);
                                }
                            }
                            // A record the reranker did not score keeps its
                            // fused position; dropping it would hide a match.
                            reordered.append(&mut outcome.hits);
                            outcome.hits = reordered;
                            outcome.report.executed.push("rerank");
                        }
                        Err(error) => outcome
                            .report
                            .skipped
                            .push(("rerank", format!("MODEL_UNAVAILABLE: {error}"))),
                    }
                }
            }
        }
        let mut views = Vec::new();
        let state = self.lock();
        for hit in outcome.hits {
            let item = state
                .items
                .get(&hit.id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("memory {}", hit.id),
                })?;
            views.push(self.view(item, request.query.detail, request.query.max_tokens, false)?);
        }
        let page = build_page(views, &PageRequest::new(request.query.max_results))?;
        Ok((page, outcome.report))
    }

    /// `memory.search` with the plan it ran (ADR-071).
    ///
    /// With `plan: true` the planner decides what to retrieve: a request with no
    /// retrieval intent returns no hits at all instead of embedding a greeting,
    /// and each planned query is run and reported separately. The per-query
    /// rankings are merged with the same RRF constant the channels use, so a
    /// record found by two queries outranks a record found by one.
    ///
    /// With `plan: false` this is `search` plus an empty report — the wire stays
    /// exactly v1.2.3.
    pub fn search_detailed(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<(Page<MemoryView>, crate::query_plan::SearchReport)> {
        use crate::query_plan::{QueryResult, SearchReport};
        if !request.query.plan {
            return Ok((self.search(ctx, request)?, SearchReport::default()));
        }
        let plan = self.planner.plan(&request.query.query);
        if plan.is_empty() {
            // No retrieval intent. An empty page is the answer, and the reason
            // travels with it so a caller can tell "nothing matched" from
            // "nothing was asked".
            let page = Page {
                items: Vec::new(),
                next_cursor: None,
            };
            return Ok((
                page,
                SearchReport {
                    plan: Some(plan),
                    query_results: Vec::new(),
                    merged: 0,
                },
            ));
        }

        // M9-S10-T6: fold the per-query search into one pass. The index is
        // rebuilt once (not per query), and every planned query's candidates are
        // collected from that single index state before scoring. This removes
        // the N× lock acquisition and N× index rebuild of the naive loop while
        // keeping the RRF merge identical.
        let all_query_tokens: Vec<Vec<String>> = plan
            .queries
            .iter()
            .map(|q| {
                // ML-B7: fold each planned query when folding is enabled, so
                // every planned query meets the index's folded tokens the same
                // way the single-query path does.
                let folded;
                let text_ref: &str = if self.fold {
                    folded = storage_ports::fold_diacritics(&q.text);
                    &folded
                } else {
                    &q.text
                };
                search::tokenize_with(text_ref, self.cjk_analyzer.as_deref())
            })
            .collect();

        // RM-F4: every planned query's vector is computed BEFORE the lock is
        // taken — the embedder is I/O, and holding the shared state across it
        // would block every other request (the `search` path does the same).
        let rerank_off = request
            .query
            .rerank
            .as_deref()
            .is_some_and(|policy| policy.eq_ignore_ascii_case("off"));
        let index_has_vectors = {
            let mut state = self.lock();
            if state.index_stale || state.index.is_empty() {
                self.rebuild_index(&mut state);
            }
            state.index.has_vectors()
        };
        let planned_embeddings: Vec<Option<std::result::Result<Vec<Vec<f32>>, String>>> = plan
            .queries
            .iter()
            .map(|planned| {
                if rerank_off || !index_has_vectors {
                    None
                } else {
                    self.embedder.as_deref().map(|port| {
                        port.embed(&self.embedding_profile, std::slice::from_ref(&planned.text))
                            .map_err(|error| error.to_string())
                    })
                }
            })
            .collect();

        let (docs, per_query_channels) = {
            let mut state = self.lock();
            if state.index_stale || state.index.is_empty() {
                self.rebuild_index(&mut state);
            }
            let requested_scope = ItemScope::from_context(ctx);
            let namespaces = &request.query.namespaces;
            let in_namespace = |tenant: &str, project: &str| -> bool {
                if tenant != requested_scope.tenant_id {
                    return false;
                }
                if namespaces.is_empty() {
                    return true;
                }
                namespaces.iter().any(|prefix| {
                    let trimmed = prefix.trim_end_matches('/');
                    let full = format!("{tenant}/{project}");
                    trimmed == full || trimmed == tenant || full.starts_with(&format!("{trimmed}/"))
                })
            };

            // Collect candidates for every query in one pass over the index.
            let mut all_candidate_ids: BTreeSet<String> = BTreeSet::new();
            let mut per_query_candidates: Vec<(Vec<String>, bool)> =
                Vec::with_capacity(all_query_tokens.len());
            for tokens in &all_query_tokens {
                let (candidate_ids, overflow) = if namespaces.is_empty() {
                    state.index.candidates(
                        tokens,
                        &requested_scope.tenant_id,
                        Some(&requested_scope.project_id),
                    )
                } else {
                    state
                        .index
                        .candidates_multi(tokens, &|tenant, project| in_namespace(tenant, project))
                };
                if overflow {
                    return Err(MemoryError::ResourceLimit {
                        detail: format!(
                            "a planned query matches more than {} records; narrow it with filters",
                            search::MAX_CANDIDATES
                        ),
                    });
                }
                let visible: Vec<String> = candidate_ids
                    .into_iter()
                    .filter(|id| {
                        state.items.get(id).is_some_and(|item| {
                            !item.tombstoned
                                && Self::visible_to_scoped(
                                    &requested_scope,
                                    item,
                                    request.query.tenant_wide,
                                )
                        })
                    })
                    .collect();
                all_candidate_ids.extend(visible.iter().cloned());
                per_query_candidates.push((visible, false));
            }

            // Build the document set once, shared by every query's scoring.
            let mut docs = Vec::with_capacity(all_candidate_ids.len());
            for id in &all_candidate_ids {
                let Some(item) = state.items.get(id) else {
                    continue;
                };
                if item.tombstoned
                    || !Self::visible_to_scoped(&requested_scope, item, request.query.tenant_wide)
                {
                    continue;
                }
                let head = item.revisions.head();
                docs.push(SearchDocument {
                    id: id.clone(),
                    kind: item.kind,
                    text: item.text(),
                    created_at: head.created_at,
                    trust: self
                        .view(item, DetailLevel::Summary, u32::MAX, false)?
                        .trust,
                    importance: item_importance(item),
                    language: head_language(item),
                    folded: item.fold_level > 0,
                    token_count: token_count(&item.text()),
                });
            }

            // Score each query against the shared doc set.
            let per_channel_cap = request
                .query
                .max_results
                .saturating_mul(4)
                .clamp(request.query.max_results, search::MAX_RESULTS)
                as usize;

            let mut per_query_channels: Vec<search::Channels> =
                Vec::with_capacity(all_query_tokens.len());
            for (position, (tokens, (candidates, _))) in all_query_tokens
                .iter()
                .zip(per_query_candidates.iter())
                .enumerate()
            {
                let lexical = state.index.bm25_rank(tokens, candidates, per_channel_cap);
                let mut vector = Vec::new();
                let mut report = search::ChannelReport::default();
                report.executed.push("lexical");
                if !rerank_off && state.index.has_vectors() {
                    if let Some(embedding) = planned_embeddings.get(position).cloned().flatten() {
                        match embedding {
                            Ok(vectors) if vectors.len() == 1 => {
                                vector = state.index.vector_rank(
                                    &vectors[0],
                                    candidates,
                                    per_channel_cap,
                                );
                                report.executed.push("vector");
                            }
                            Ok(_) => report
                                .skipped
                                .push(("vector", "unexpected vector count".into())),
                            Err(error) => report
                                .skipped
                                .push(("vector", format!("MODEL_UNAVAILABLE: {error}"))),
                        }
                    }
                } else if !rerank_off && !state.index.has_vectors() {
                    report
                        .skipped
                        .push(("vector", "no embedding profile configured".into()));
                }
                per_query_channels.push(search::Channels {
                    lexical,
                    vector,
                    report,
                });
            }
            (docs, per_query_channels)
        };

        // Fuse each query's channels, then merge the per-query rankings with RRF.
        let now = self.now();
        let preferred = Self::confident_language_preference(&docs);
        let mut scores: BTreeMap<String, f64> = BTreeMap::new();
        let mut views: BTreeMap<String, MemoryView> = BTreeMap::new();
        let mut query_results: Vec<QueryResult> = Vec::new();
        for (query, channels) in plan.queries.iter().zip(per_query_channels.iter()) {
            // ML-A1: per-subquery decided detection (a plan can rewrite the
            // text, so the detection belongs to the subquery, not the plan).
            let detected = crate::language::decided_query_detection(&query.text);
            let outcome = search::rerank_and_fuse_with(
                &crate::domain::MemoryQuery {
                    query: query.text.clone(),
                    plan: false,
                    ..request.query.clone()
                },
                &docs,
                channels.clone(),
                now,
                preferred.as_deref(),
                detected
                    .as_ref()
                    .map(|detection| (detection.tag.as_str(), detection.basis)),
            )?;
            for (rank, hit) in outcome.hits.iter().enumerate() {
                let id = hit.id.clone();
                *scores.entry(id.clone()).or_default() +=
                    query.weight / (crate::query_plan::PLAN_RRF_K + rank as f64 + 1.0);
            }
            query_results.push(QueryResult {
                kind: query.kind,
                text: query.text.clone(),
                weight: query.weight,
                hits: outcome.hits.len(),
            });
        }
        // Resolve the merged ids to views in one pass.
        let state = self.lock();
        for id in scores.keys() {
            if views.contains_key(id) {
                continue;
            }
            let item = state.items.get(id).ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {id}"),
            })?;
            views.insert(
                id.clone(),
                self.view(item, request.query.detail, request.query.max_tokens, false)?,
            );
        }

        let mut ordered: Vec<(String, f64)> = scores.into_iter().collect();
        // A score tie breaks on the record id so the page is deterministic.
        ordered.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        // Calibrated score threshold (MC-RETRIEVE-04): when the floor is
        // enabled, a record survives only if its merged score is at least
        // `score_floor` of the best record's score. The floor is applied before
        // the `max_results` truncate so a filtered page is not backfilled with
        // below-floor records. The best record always survives.
        if self.score_floor > 0.0 {
            if let Some((_, best)) = ordered.first() {
                if *best > 0.0 {
                    let floor = best * self.score_floor;
                    ordered.retain(|(_, score)| *score >= floor);
                }
            }
        }
        ordered.truncate(request.query.max_results as usize);
        let items: Vec<MemoryView> = ordered
            .iter()
            .filter_map(|(id, _)| views.get(id).cloned())
            .collect();
        let merged = items.len();
        Ok((
            Page {
                items,
                next_cursor: None,
            },
            SearchReport {
                plan: Some(plan),
                query_results,
                merged,
            },
        ))
    }

    // -- MAPI-08 -------------------------------------------------------------

    /// `memory.retrieve` — read one record at the requested detail.
    pub fn retrieve(&self, ctx: &RequestContext, request: &RetrieveMemory) -> Result<MemoryView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_tokens == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_tokens".to_string(),
                reason: "must be greater than zero".to_string(),
            });
        }
        let state = self.lock();
        let item = self.item(&state, &request.memory.id)?;
        self.require_item_scope(ctx, item)?;
        self.view(item, request.detail, request.max_tokens, false)
    }

    /// `memory.layers` (tripstream C1, ADR-090): the L0/L1/L2 layers of one
    /// record. L0/L1 are the deterministic sidecar derivation (ADR-067:
    /// extractive, never model-generated, byte-identically recomputable);
    /// L2 is the record body. A `None` level returns all three; a
    /// `Some(level)` returns only that layer. Read-only, `memory:read`-gated.
    pub fn memory_layers(
        &self,
        ctx: &RequestContext,
        request: &MemoryLayers,
    ) -> Result<MemoryLayersResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let item = self.item(&state, &request.memory.id)?;
        self.require_item_scope(ctx, item)?;
        let head = item.revisions.head();
        // L0/L1 are derived, not looked up (ADR-067): the sidecar is
        // deterministic, so a read never depends on a prior refresh.
        let (abstract_line, overview, freshness) =
            crate::summary::summarise(&head.summary, &head.key_facts, &head.content);
        let level = request.level;
        let includes_l0 = level.is_none_or(|level| level == ContextLevel::Abstract);
        let includes_l2 = level.is_none_or(|level| level == ContextLevel::Detail);
        let includes_l1 = level.is_none_or(|level| level == ContextLevel::Overview);
        Ok(MemoryLayersResult {
            memory_id: request.memory.id.clone(),
            level,
            abstract_line: includes_l0.then_some(abstract_line),
            overview: includes_l1.then_some(overview),
            content: includes_l2.then_some(head.content.clone()),
            redacted: false,
            // The freshness block describes the L0/L1 sidecar only.
            freshness: (includes_l0 || includes_l1).then_some(freshness),
        })
    }

    // -- MAPI-09 -------------------------------------------------------------

    /// `memory.update_revision` — append an immutable revision.
    pub fn update_revision(
        &self,
        ctx: &RequestContext,
        request: &UpdateMemory,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        request.patch.validate()?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let author = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&request.memory.id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.memory.id),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        Self::check_etag(&request.expected_etag, item)?;
        let revision = item
            .revisions
            .append(&request.patch, Vec::new(), now, &author)?;
        let etag = revision.etag.clone();
        if let Some(episode) = item.episode.as_mut() {
            if let Some(summary) = &request.patch.summary {
                episode.summary = summary.clone();
            }
            if let Some(facts) = &request.patch.key_facts {
                episode.key_facts = facts.clone();
            }
            if let Some(importance) = request.patch.importance_score {
                episode.importance_score = importance;
            }
            if let Some(trust) = request.patch.trust {
                episode.trust = trust;
            }
            if let Some(language) = &request.patch.language {
                episode.language = language.clone();
            }
        }
        let revision = item.revisions.head().revision;
        state.index_stale = true;
        let memory_id = request.memory.id.clone();
        drop(state);
        // RM-E1a: the receipt already named `memory.revision.committed`; the
        // event now travels on the durable outbox (closed payload, §40.6 —
        // identity and shape only, never the revised text).
        self.record_event(
            "memory.revision.committed",
            &memory_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "memory_id": memory_id,
                "revision": revision,
            }),
        );
        Ok(ChangeReceipt {
            resource_id: memory_id,
            etag,
            changed: true,
            events: vec!["memory.revision.committed".to_string()],
        })
    }

    /// `memory.validity_set` (W-2.3, ADR-INT-004 U2): set the bi-temporal
    /// validity of a memory record. The valid-time state is recorded against
    /// the current head revision; the transaction-time history is the
    /// append-only revision chain. Provenance maps onto the asserted revision
    /// plus the head evidence refs. The validity never flows into FSRS.
    pub fn validity_set(
        &self,
        ctx: &RequestContext,
        request: &ValiditySet,
    ) -> Result<ValiditySetResult> {
        self.authorizer.require_scope(ctx, SCOPE_REVIEW)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let item = state
            .items
            .get_mut(&request.memory_ref)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.memory_ref),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        if let Some(expected) = &ctx.expected_etag {
            Self::check_etag(expected, item)?;
        }
        let head_revision = item.revisions.head().revision;
        let evidence_refs = item
            .revisions
            .head()
            .evidence
            .iter()
            .map(|evidence| evidence.source_ref.clone())
            .collect::<Vec<_>>();
        if let Some(expected_revision) = request.revision {
            if expected_revision != i64::try_from(head_revision).unwrap_or(-1) {
                return Err(MemoryError::EtagMismatch {
                    expected: expected_revision.to_string(),
                    actual: head_revision.to_string(),
                });
            }
        }
        item.revisions.append_validity(
            request.applicable,
            request.reason.clone(),
            now,
            evidence_refs,
        );
        state.index_stale = true;
        Ok(ValiditySetResult {
            memory_ref: request.memory_ref.clone(),
            applicable: request.applicable,
            revision: head_revision,
        })
    }
}

/// The confident language preference of a visible corpus (FMA §10.6).
///
/// Counts the language of every document the caller can actually see; the
/// threshold gate (and the explicit-setting rule) lives in
/// [`crate::language::confident_preferred_language`], so a weak prior yields
/// `None` and the ranking is untouched. Empty language tags are not counted:
/// a record that does not declare a language cannot vote for one.
fn confident_corpus_language_preference(docs: &[search::SearchDocument]) -> Option<String> {
    let mut counts: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for doc in docs {
        let language = doc.language.trim();
        if language.is_empty() {
            continue;
        }
        *counts.entry(language.to_string()).or_default() += 1;
    }
    crate::language::confident_preferred_language(&counts, None)
        .map(|(language, _probability)| language)
}

impl MemoryService {
    fn confident_language_preference(docs: &[search::SearchDocument]) -> Option<String> {
        confident_corpus_language_preference(docs)
    }
}
