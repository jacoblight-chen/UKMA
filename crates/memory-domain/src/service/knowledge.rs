//! Facts, folding, paging, reconsolidation and consolidation (MAPI-13..17, 23..25).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::lifecycle::{compression_stage_name, trust_of};
use super::*;

impl MemoryService {
    // -- MAPI-13 -------------------------------------------------------------

    /// `memory.fold` — fold sources into a `FoldedResult` without losing evidence.
    pub fn fold(&self, ctx: &RequestContext, request: &FoldMemory) -> Result<FoldedResult> {
        self.authorizer.require_scope(ctx, SCOPE_FOLD)?;
        let result = self.fold_internal(ctx, &request.input, request.model_score)?;
        // RM-E1: `memory.fold` declares `memory.folded`. The fold itself is a
        // pure computation (the result is the caller's to store), so the event
        // is the audit record that one was produced: closed payload, §40.6 —
        // counts and the fold level, never the folded text.
        let aggregate = result
            .source_refs
            .first()
            .cloned()
            .unwrap_or_else(|| format!("fold:{}", request.input.policy_id));
        self.record_event(
            "memory.folded",
            &aggregate,
            u64::from(result.fold_level),
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "policy_id": request.input.policy_id,
                "sources": result.source_refs.len(),
                "fold_level": result.fold_level,
                "forced_preserve": result.forced_preserve,
                "tokens": result.token_count,
            }),
        );
        Ok(result)
    }

    fn fold_internal(
        &self,
        ctx: &RequestContext,
        input: &FoldInput,
        model_score: Option<f64>,
    ) -> Result<FoldedResult> {
        if input.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "must name at least one source".to_string(),
            });
        }
        let mut sources: Vec<MemoryItem> = Vec::new();
        {
            let state = self.lock();
            for reference in &input.episode_refs {
                let item = self.item(&state, &reference.id)?;
                self.require_item_scope(ctx, item)?;
                sources.push(item.clone());
            }
        }
        Self::fold_sources(&sources, input, model_score)
    }

    /// Fold already-collected sources.
    ///
    /// Authorization happened before the call: `memory.fold` collected the
    /// sources through the caller's visibility, and `close_agent_scope` collects
    /// exactly the child scope it is sealing.
    pub(super) fn fold_sources(
        sources: &[MemoryItem],
        input: &FoldInput,
        model_score: Option<f64>,
    ) -> Result<FoldedResult> {
        if input.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "must name at least one source".to_string(),
            });
        }
        if input.max_tokens == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_tokens".to_string(),
                reason: "must be greater than zero".to_string(),
            });
        }
        if input.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }

        let mut rules: Vec<PreserveRule> = Vec::new();
        for item in sources {
            for rule in preserve_rules(item) {
                if !rules.contains(&rule) {
                    rules.push(rule);
                }
            }
        }
        rules.sort();
        let importance = sources.iter().map(item_importance).fold(0.0f64, f64::max);
        let decision = context_engine::folding::decide(importance, &rules, model_score);
        let forced_preserve = decision.forced_preserve;

        let mut facts: Vec<String> = Vec::new();
        let mut evidence: Vec<String> = Vec::new();
        let mut source_refs: Vec<String> = Vec::new();
        let mut summaries: Vec<String> = Vec::new();
        let mut trust_base = 1.0f64;
        let mut fold_level = 0u32;
        // §4.7 language-distribution analysis: count the sources' own language
        // tags. This is the fold's language fact — no estimation, no LLM.
        let mut language_counts: std::collections::BTreeMap<String, u32> =
            std::collections::BTreeMap::new();
        for item in sources {
            let head = item.revisions.head();
            source_refs.push(item.revisions.id.clone());
            summaries.push(head.summary.clone());
            *language_counts.entry(head_language(item)).or_insert(0) += 1;
            for fact in &head.key_facts {
                if !facts.contains(fact) {
                    facts.push(fact.clone());
                }
            }
            for item_evidence in &head.evidence {
                if !evidence.contains(&item_evidence.source_ref) {
                    evidence.push(item_evidence.source_ref.clone());
                }
            }
            trust_base = trust_base.min(trust_of(item));
            fold_level = fold_level.max(item.fold_level);
            if let Some(episode) = &item.episode {
                fold_level = fold_level.max(episode.fold_level);
            }
        }
        let fold_level = fold_level + 1;

        // No summariser ships with this build, so the digest is extractive: it
        // keeps every fact and every evidence reference instead of inventing
        // prose (§28.3 "return the uncompressed safe excerpt").
        let summary = if forced_preserve || facts.is_empty() {
            summaries.join("\n")
        } else {
            facts.join("; ")
        };
        let token_count = token_count(&summary);
        if token_count > input.max_tokens {
            return Err(MemoryError::PolicyDenied {
                reason: format!(
                    "cannot fold {} sources into {} tokens without dropping protected evidence",
                    sources.len(),
                    input.max_tokens
                ),
            });
        }
        // §4.7: per-language shares of the folded sources. Deterministic:
        // the dominant language is the largest group, ties break
        // alphabetically. `summary_secondary` stays empty — this build ships
        // no fold translation producer, and inventing one would fabricate
        // text the sources never carried.
        let total = sources.len() as f64;
        let language_distribution: std::collections::BTreeMap<String, f64> = language_counts
            .iter()
            .map(|(language, count)| (language.clone(), *count as f64 / total))
            .collect();
        let dominant_language = language_counts
            .iter()
            .max_by(|left, right| left.1.cmp(right.1).then_with(|| right.0.cmp(left.0)))
            .map(|(language, _)| language.clone());
        Ok(FoldedResult {
            summary,
            key_facts: facts,
            source_refs,
            fold_level,
            trust_score: fsrs::folded_trust(trust_base, fold_level),
            token_count,
            protected_evidence_refs: evidence,
            forced_preserve,
            summary_secondary: Vec::new(),
            language_distribution,
            dominant_language,
        })
    }

    // -- MAPI-14 -------------------------------------------------------------

    /// `memory.page_out` — move a block into a page with an integrity hash.
    pub fn page_out(&self, ctx: &RequestContext, request: &PageOut) -> Result<PagingReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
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
                reason: "protected blocks cannot be paged out (§22.4)".to_string(),
            });
        }
        if block.state != WorkingState::Active {
            return Err(MemoryError::StateConflict {
                resource: block.id.clone(),
                state: block.state.as_str().to_string(),
                operation: "page_out".to_string(),
            });
        }
        let payload = block.content.clone();
        let revision = block.revision;
        let block_etag = block.etag.clone();
        let scope = block.scope.clone();
        let block_id = block.id.clone();
        let sequence = state.next_sequence();
        let generation = state.next_generation();
        state.index_stale = true;
        let page_id = format!("page:{sequence}");
        let checksum = context_engine::paging::checksum(payload.as_bytes());
        let expires_at = time::add_hours(self.now(), PAGE_TTL_HOURS);
        state.pages.insert(
            page_id.clone(),
            PageRecord {
                page_id: page_id.clone(),
                block_id: block_id.clone(),
                scope,
                payload,
                checksum: checksum.clone(),
                memory_revision: revision,
                generation,
                expires_at,
                refcount: 1,
            },
        );
        if let Some(block) = state.blocks.get_mut(&block_id) {
            block.state = WorkingState::Paged;
            block.page_id = Some(page_id.clone());
        }
        let receipt = PagingReceipt {
            block: Ref::new(block_id.clone(), MemoryKind::Working, block_etag),
            page_ref: Some(Ref::new(
                page_id.clone(),
                MemoryKind::Working,
                checksum.clone(),
            )),
            status: PagingStatus::PagedOut,
            integrity_hash: checksum,
        };
        drop(state);
        // RM-E1: `memory.page_out` declares `memory.paged_out`. The event now
        // travels on the durable outbox (closed payload, §40.6 — ids only,
        // never the paged content).
        self.record_event(
            "memory.paged_out",
            &block_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "block_id": block_id,
                "page_id": page_id,
                "revision": revision,
            }),
        );
        Ok(receipt)
    }

    // -- MAPI-15 -------------------------------------------------------------

    /// `memory.page_in` — restore a block after re-authorising and hashing.
    pub fn page_in(&self, ctx: &RequestContext, request: &PageIn) -> Result<PageInResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        let page = state
            .pages
            .get(&request.page_ref.id)
            .cloned()
            .ok_or_else(|| MemoryError::SourceUnavailable {
                reference: request.page_ref.id.clone(),
            })?;
        let declared = self.now();
        if declared > page.expires_at {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (expired)", page.page_id),
            });
        }
        let requested = ItemScope::from_context(ctx);
        if !requested.same_sandbox(&page.scope) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", page.scope.tenant_id, page.scope.project_id),
            });
        }
        if request.expected_hash != page.checksum {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (integrity)", page.page_id),
            });
        }
        let actual = context_engine::paging::checksum(page.payload.as_bytes());
        if actual != page.checksum {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (hash mismatch)", page.page_id),
            });
        }
        let block =
            state
                .blocks
                .get_mut(&page.block_id)
                .ok_or_else(|| MemoryError::SourceUnavailable {
                    reference: page.block_id.clone(),
                })?;
        if block.revision != page.memory_revision {
            return Err(MemoryError::StaleReference {
                reference: format!("{}@{}", page.block_id, page.memory_revision),
            });
        }
        block.state = WorkingState::Active;
        block.page_id = None;
        let view = self.block_view(block);
        if let Some(stored) = state.pages.get_mut(&page.page_id) {
            stored.refcount += 1;
        }
        let receipt = PagingReceipt {
            block: Ref::new(
                page.block_id.clone(),
                MemoryKind::Working,
                page.checksum.clone(),
            ),
            page_ref: Some(Ref::new(
                page.page_id.clone(),
                MemoryKind::Working,
                page.checksum.clone(),
            )),
            status: PagingStatus::PagedIn,
            integrity_hash: page.checksum,
        };
        let block_id = page.block_id.clone();
        let page_id = page.page_id.clone();
        let revision = page.memory_revision;
        drop(state);
        // RM-E1: `memory.page_in` declares `memory.paged_in`. The event now
        // travels on the durable outbox (closed payload, §40.6 — ids only).
        self.record_event(
            "memory.paged_in",
            &block_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "block_id": block_id,
                "page_id": page_id,
                "revision": revision,
            }),
        );
        Ok(PageInResult {
            block: view,
            receipt,
        })
    }

    // -- MAPI-16 -------------------------------------------------------------

    /// `memory.begin_reconsolidation` — open a labile window on a record.
    pub fn begin_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &BeginReconsolidation,
    ) -> Result<crate::domain::ReconsolidationWindow> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let sequence = state.next_sequence();
        let now = self.now();
        let editor = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&request.fact.id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.fact.id),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        Self::check_etag(&request.expected_etag, item)?;
        if let Some(open) = item
            .windows
            .iter()
            .find(|window| window.state == crate::domain::WindowState::Open)
        {
            return Err(MemoryError::StateConflict {
                resource: request.fact.id.clone(),
                state: format!("window {}", open.window_id),
                operation: "begin_reconsolidation".to_string(),
            });
        }
        let head = item.revisions.head().clone();
        let window = Window::open(
            format!("rw:{sequence}"),
            item.revisions.id.clone(),
            &head,
            now,
            request.window_hours,
            ctx.scope
                .workspace_id
                .clone()
                .unwrap_or_else(|| "task-unspecified".to_string()),
            editor,
        )?;
        let view = window.view(item.kind);
        let window_id = view.window_id.clone();
        let memory_id = request.fact.id.clone();
        let revision = item.revisions.head().revision;
        item.windows.push(window);
        drop(state);
        // RM-E1: `memory.begin_reconsolidation` declares
        // `memory.reconsolidation.opened`. The event now travels on the durable
        // outbox (closed payload, §40.6 — ids only).
        self.record_event(
            "memory.reconsolidation.opened",
            &memory_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "memory_id": memory_id,
                "window_id": window_id,
                "revision": revision,
            }),
        );
        Ok(view)
    }

    // -- MAPI-17 -------------------------------------------------------------

    /// `memory.commit_reconsolidation` — append the revision inside the window.
    pub fn commit_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &CommitReconsolidation,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let item_id = state
            .items
            .iter()
            .find(|(_, item)| {
                item.windows
                    .iter()
                    .any(|window| window.window_id == request.window_id)
            })
            .map(|(id, _)| id.clone())
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("window {}", request.window_id),
            })?;
        let author = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&item_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {item_id}"),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        let head = item.revisions.head().clone();
        let position = item
            .windows
            .iter()
            .position(|window| window.window_id == request.window_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("window {}", request.window_id),
            })?;
        item.windows[position].check_commit(
            now,
            &request.expected_etag,
            &head,
            &request.evidence,
        )?;
        let revision =
            item.revisions
                .append(&request.patch, request.evidence.clone(), now, &author)?;
        let etag = revision.etag.clone();
        item.windows[position].commit();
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
        }
        let revision = item.revisions.head().revision;
        drop(state);
        // RM-E1a: the receipt already named `memory.reconsolidation.committed`;
        // the event now travels on the durable outbox (closed payload, §40.6 —
        // identity and shape only, never the revised text).
        self.record_event(
            "memory.reconsolidation.committed",
            &item_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "memory_id": item_id,
                "window_id": request.window_id,
                "revision": revision,
            }),
        );
        Ok(ChangeReceipt {
            resource_id: item_id,
            etag,
            changed: true,
            events: vec!["memory.reconsolidation.committed".to_string()],
        })
    }

    // -- MAPI-23 -------------------------------------------------------------

    /// `memory.forget` — tombstone a record and revoke every projection.
    /// `memory.context` (MAPI-26): live records relevant to a code path or
    /// symbol, ranked by trust.
    pub fn memory_context(
        &self,
        ctx: &RequestContext,
        request: &MemoryContextQuery,
    ) -> Result<MemoryContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let path = request
            .path
            .as_ref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        let symbol = request
            .symbol_id
            .as_ref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        if path.is_none() && symbol.is_none() {
            return Err(MemoryError::InvalidArgument {
                field: "path|symbol_id".to_string(),
                reason: "at least one of path or symbol_id is required".to_string(),
            });
        }
        if let Some(min_trust) = request.min_trust {
            if !min_trust.is_finite() || !(0.0..=1.0).contains(&min_trust) {
                return Err(MemoryError::InvalidArgument {
                    field: "min_trust".to_string(),
                    reason: "must be in [0,1]".to_string(),
                });
            }
        }
        let limit = if request.limit == 0 {
            20
        } else {
            request.limit
        };
        if limit > 100 {
            return Err(MemoryError::InvalidArgument {
                field: "limit".to_string(),
                reason: "must be in 1..=100".to_string(),
            });
        }
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let mut matches: Vec<MemoryContextMatch> = Vec::new();
        for item in state.items.values() {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            let text = item.text().to_lowercase();
            let on_path = path.as_ref().is_some_and(|needle| text.contains(needle));
            let on_symbol = symbol.as_ref().is_some_and(|needle| text.contains(needle));
            if !on_path && !on_symbol {
                continue;
            }
            let trust = trust_of(item);
            if request.min_trust.is_some_and(|min| trust < min) {
                continue;
            }
            let matched_on = match (on_path, on_symbol) {
                (true, true) => "path+symbol".to_string(),
                (true, false) => "path".to_string(),
                _ => "symbol".to_string(),
            };
            let head = item.revisions.head();
            matches.push(MemoryContextMatch {
                reference: Ref::new(item.revisions.id.clone(), item.kind, head.etag.clone()),
                kind: item.kind,
                trust,
                summary: head.summary.clone(),
                matched_on,
            });
        }
        matches.sort_by(|a, b| {
            b.trust
                .partial_cmp(&a.trust)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.reference.id.cmp(&b.reference.id))
        });
        let total = matches.len() as u32;
        matches.truncate(limit as usize);
        Ok(MemoryContextResult { matches, total })
    }

    /// `memory.list` (MAPI-27): cursor-paged listing of live records.
    pub fn list_memory(
        &self,
        ctx: &RequestContext,
        request: &ListMemoryQuery,
    ) -> Result<MemoryListPage> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.tenant_wide {
            // Gated: a `tenant_wide` list widens the sandbox check to
            // tenant/project, so it requires the elevated scope.
            self.authorizer.require_scope(ctx, SCOPE_TENANT_ADMIN)?;
        }
        request.page.validate()?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let visible: Vec<&MemoryItem> = state
            .items
            .values()
            .filter(|item| {
                !item.tombstoned && Self::visible_to_scoped(&requested, item, request.tenant_wide)
            })
            .filter(|item| request.kinds.is_empty() || request.kinds.contains(&item.kind))
            .collect();
        let total = visible.len() as u64;
        let mut ordered: Vec<MemoryListItem> = visible
            .iter()
            .map(|item| {
                let head = item.revisions.head();
                MemoryListItem {
                    reference: Ref::new(item.revisions.id.clone(), item.kind, head.etag.clone()),
                    kind: item.kind,
                    state: item.verification.as_str().to_string(),
                    trust: trust_of(item),
                    summary: head.summary.clone(),
                    version: head.revision.to_string(),
                    token_count: (head.content.chars().count() / 4) as u32,
                }
            })
            .collect();
        ordered.sort_by(|a, b| a.reference.id.cmp(&b.reference.id));
        let offset = request.page.offset()?;
        if offset > ordered.len() {
            return Err(MemoryError::CursorExpired {
                cursor: request.page.cursor.clone().unwrap_or_default(),
            });
        }
        let limit = request.page.limit as usize;
        let mut page: Vec<MemoryListItem> =
            ordered.into_iter().skip(offset).take(limit + 1).collect();
        let next_cursor = if page.len() > limit {
            page.truncate(limit);
            Some((offset + limit).to_string())
        } else {
            None
        };
        Ok(MemoryListPage {
            items: page,
            next_cursor,
            total,
        })
    }

    /// `memory.stats` (MAPI-28): per-store and per-verification-state counts
    /// over the live records visible to the caller.
    pub fn memory_stats(
        &self,
        ctx: &RequestContext,
        _request: &GetMemoryStats,
    ) -> Result<MemoryStats> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let stores: [MemoryKind; 4] = [
            MemoryKind::Working,
            MemoryKind::Episodic,
            MemoryKind::Semantic,
            MemoryKind::Procedural,
        ];
        let states: [VerificationState; 4] = [
            VerificationState::Unverified,
            VerificationState::Verified,
            VerificationState::Rejected,
            VerificationState::Stale,
        ];
        let mut by_kind = [0u64; 4];
        let mut by_verification = [0u64; 4];
        let mut total = 0u64;
        let mut folded = 0u64;
        for item in state.items.values() {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            total += 1;
            by_kind[Self::kind_index(item.kind)] += 1;
            by_verification[Self::verification_index(item.verification)] += 1;
            if item.fold_level > 0 {
                folded += 1;
            }
        }
        let working_blocks = state.blocks.len() as u64;
        Ok(MemoryStats {
            total,
            by_kind: stores
                .iter()
                .enumerate()
                .map(|(index, kind)| MemoryKindCount {
                    kind: *kind,
                    count: by_kind[index],
                })
                .collect(),
            by_verification: states
                .iter()
                .enumerate()
                .map(|(index, state)| MemoryVerificationCount {
                    state: *state,
                    count: by_verification[index],
                })
                .collect(),
            folded,
            working_blocks,
        })
    }

    fn kind_index(kind: MemoryKind) -> usize {
        match kind {
            MemoryKind::Working => 0,
            MemoryKind::Episodic => 1,
            MemoryKind::Semantic => 2,
            MemoryKind::Procedural => 3,
        }
    }

    fn verification_index(state: VerificationState) -> usize {
        match state {
            VerificationState::Unverified => 0,
            VerificationState::Verified => 1,
            VerificationState::Rejected => 2,
            VerificationState::Stale => 3,
        }
    }

    /// `memory.forget` (MAPI-25): tombstone a record with the §22.5 guards.
    pub fn forget(&self, ctx: &RequestContext, request: &ForgetMemory) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_FORGET)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let accepted_trace_links: Vec<String> = state
            .trace_links
            .get(&request.memory.id)
            .map(|links| links.iter().cloned().collect())
            .unwrap_or_default();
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
        if item
            .windows
            .iter()
            .any(|window| window.state == crate::domain::WindowState::Open)
        {
            return Err(MemoryError::PolicyDenied {
                reason: "a reconsolidation window is open; close it first (§23.4)".to_string(),
            });
        }
        let legal_hold = item
            .episode
            .as_ref()
            .map(|episode| episode.legal_hold)
            .unwrap_or(false);
        let active_job = item
            .episode
            .as_ref()
            .map(|episode| episode.active_job)
            .unwrap_or(false);
        let guards = DeletionGuards {
            legal_hold,
            retention_blocks: false,
            active_job,
            accepted_trace_links,
            regulation_blocks: false,
        };
        let revision = item.revisions.head().revision;
        let kind = item.kind;
        let reference = Ref::new(
            request.memory.id.clone(),
            kind,
            request.memory.revision.clone(),
        );
        // Build the receipt *before* mutating: a blocked deletion (legal hold,
        // active job, regulation) must leave the record untouched, so the
        // guards are evaluated first and the tombstone applied only on success.
        let outcome = deletion::build_receipt(
            reference,
            deletion::tombstone_revision(&request.memory.id, revision),
            &guards,
            Some(now + 30 * 86_400),
        )?;
        item.tombstoned = true;
        if let Some(episode) = item.episode.as_mut() {
            episode.state = crate::domain::EpisodeState::Tombstoned;
        }
        state.index_stale = true;
        for link in &outcome.stale_trace_links {
            state.stale_trace_links.insert(link.clone());
        }
        let memory_id = request.memory.id.clone();
        let deleted_links = outcome.stale_trace_links.len();
        drop(state);
        // RM-E1: `memory.forget` declares `memory.deleted`. The event now
        // travels on the durable outbox (closed payload, §40.6 — the id, the
        // reason's length and the link count, never the reason's text or the
        // record's content).
        self.record_event(
            "memory.deleted",
            &memory_id,
            revision,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "memory_id": memory_id,
                "revision": revision,
                "stale_trace_links": deleted_links,
            }),
        );
        Ok(outcome.receipt)
    }

    /// Mark an episodic record as pinned or held (§22.2 R6/R8).
    ///
    /// Pin and hold are policy decisions, not domain operations: on the wire they
    /// arrive through policy evaluation (P6/P7). This seam exists so a policy
    /// engine can apply them, and so the preservation rules are reachable and
    /// testable today.
    pub fn set_episode_protection(
        &self,
        ctx: &RequestContext,
        memory_id: &str,
        pinned: bool,
        legal_hold: bool,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let item = state
            .items
            .get_mut(memory_id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {memory_id}"),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        match item.episode.as_mut() {
            Some(episode) => {
                episode.pinned = pinned;
                episode.legal_hold = legal_hold;
                Ok(())
            }
            None => Err(MemoryError::StateConflict {
                resource: memory_id.to_string(),
                state: item.kind.as_str().to_string(),
                operation: "set_episode_protection".to_string(),
            }),
        }
    }

    /// Record an accepted `TraceLink` against a memory record.
    /// The link belongs to the traceability domain (P7); this seam only exists so
    /// a deletion can prove it never revokes an accepted link (§34.2).
    pub fn link_trace(&self, ctx: &RequestContext, memory_id: &str, trace_id: &str) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let item = self.item(&state, memory_id)?;
        self.require_item_scope(ctx, item)?;
        state
            .trace_links
            .entry(memory_id.to_string())
            .or_default()
            .insert(trace_id.to_string());
        Ok(())
    }

    /// Accepted trace links that became stale after a deletion.
    pub fn stale_trace_links(&self) -> Vec<String> {
        self.lock().stale_trace_links.iter().cloned().collect()
    }

    /// Accepted trace links still registered for a record.
    pub fn trace_links(&self, memory_id: &str) -> Vec<String> {
        self.lock()
            .trace_links
            .get(memory_id)
            .map(|links| links.iter().cloned().collect())
            .unwrap_or_default()
    }

    // -- MAPI-24 -------------------------------------------------------------

    /// `memory.evaluate_eviction` — plan (and optionally apply) an eviction.
    pub fn evaluate_eviction(
        &self,
        ctx: &RequestContext,
        request: &EvaluateEviction,
    ) -> Result<EvictionPlan> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let mut state = self.lock();
        let now = self.now();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &request.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        let depth = self.depth_of(&state, ctx);
        let budget = self.budget_for(&state, depth)?;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut references: BTreeMap<String, Ref> = BTreeMap::new();
        for block in state.blocks.values() {
            if block.state != WorkingState::Active
                || block.scope.session_id.as_deref() != Some(request.session_id.as_str())
                || block.scope.agent_id.as_deref() != Some(request.agent_id.as_str())
                || block.scope.tenant_id != requested.tenant_id
                || block.scope.project_id != requested.project_id
            {
                continue;
            }
            candidates.push(Candidate {
                id: block.id.clone(),
                tokens: block.token_count,
                relevance: block.priority.clamp(0.0, 1.0),
                age_days: ((now.saturating_sub(block.created_at)) as f64 / 86_400.0).max(0.0),
                importance: block.priority.clamp(0.0, 1.0),
                referenced: block.referenced,
                pinned: block.protected,
                protected: !block.preserve_rules.is_empty(),
                task_active: block.kind == BlockKind::TaskState,
            });
            references.insert(
                block.id.clone(),
                Ref::new(block.id.clone(), MemoryKind::Working, block.etag.clone()),
            );
        }
        candidates.sort_by(|left, right| left.id.cmp(&right.id));

        let used = Self::used_tokens(
            &state,
            &requested.tenant_id,
            &requested.project_id,
            &request.session_id,
            &request.agent_id,
        );
        let utilisation = if budget.wm == 0 {
            100u8
        } else {
            ((u64::from(used) * 100) / u64::from(budget.wm)).min(100) as u8
        };
        let stage = next_compression_stage(utilisation, depth);
        let stage_text = stage.map_or("no_compression_stage", compression_stage_name);

        let (ranked, shadow) = match request.policy_id.as_str() {
            POLICY_DETERMINISTIC => (
                DeterministicPolicy.rank(&candidates, request.required_tokens),
                None,
            ),
            POLICY_SHADOW_RL => {
                let policy = ShadowRlPolicy::new(true);
                policy.rank_with_shadow(&candidates, request.required_tokens, None)
            }
            other => {
                return Err(MemoryError::InvalidArgument {
                    field: "policy_id".to_string(),
                    reason: format!("unknown eviction policy `{other}`"),
                })
            }
        };
        let plan = EvictionPlan {
            candidates: candidates
                .iter()
                .map(|candidate| {
                    references
                        .get(&candidate.id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(candidate.id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            selected: ranked
                .selected
                .iter()
                .map(|id| {
                    references
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            protected: ranked
                .protected
                .iter()
                .map(|id| {
                    references
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            model_profile: shadow.as_ref().map(|_| "shadow-no-model".to_string()),
            deterministic_fallback: shadow.is_none(),
            overflow_safe_failure: ranked.overflow_safe_failure,
            policy_version: request.policy_id.clone(),
            decision_reason: format!(
                "{}; utilisation {utilisation}%, compression stage {stage_text}",
                ranked.reason
            ),
        };
        if !request.dry_run {
            if ranked.overflow_safe_failure {
                return Err(MemoryError::ContextOverflowSafeFailure {
                    required: request.required_tokens,
                    freeable: ranked.freed_tokens,
                });
            }
            for id in &ranked.selected {
                if let Some(block) = state.blocks.remove(id) {
                    let mut evicted = block;
                    evicted.state = WorkingState::Evicted;
                    state.evicted.insert(id.clone(), evicted);
                }
            }
        }
        let agent_id = request.agent_id.clone();
        let session_id = request.session_id.clone();
        let selected = plan.selected.len();
        let candidates = plan.candidates.len();
        let dry_run = request.dry_run;
        let policy_id = request.policy_id.clone();
        drop(state);
        // RM-E1: `memory.evaluate_eviction` declares `memory.eviction.planned`.
        // The event now travels on the durable outbox (closed payload, §40.6 —
        // ids and counts only, never a block's content).
        self.record_event(
            "memory.eviction.planned",
            &format!("eviction:{session_id}:{agent_id}"),
            selected as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "session_id": session_id,
                "agent_id": agent_id,
                "policy_id": policy_id,
                "candidates": candidates,
                "selected": selected,
                "planned": dry_run,
            }),
        );
        Ok(plan)
    }

    // -- MAPI-25 -------------------------------------------------------------

    /// `memory.get_budget` — report the budget and its current use.
    pub fn get_budget(
        &self,
        ctx: &RequestContext,
        request: &GetMemoryBudget,
    ) -> Result<BudgetView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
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
        let depth = self.depth_of(&state, ctx);
        let mut view = self.budget_for(&state, depth)?;
        view.used = Self::used_tokens(
            &state,
            &requested.tenant_id,
            &requested.project_id,
            &request.session_id,
            &request.agent_id,
        );
        Ok(view)
    }

    /// Run one maintenance sweep over every episodic record (§23.1–§23.2).
    ///
    /// The scheduled job that drives this belongs to P6 (`ttl_sweep`,
    /// `fsrs_refresh`); the pass itself is deterministic and idempotent.
    pub fn sweep(
        &self,
        privacy_delete: &[String],
        regulation_allows: bool,
    ) -> Result<Vec<(String, SweepDecision)>> {
        let mut state = self.lock();
        let now = self.now();
        let mut decisions = Vec::new();
        let mut purged = false;
        for (id, item) in state.items.iter_mut() {
            if item.tombstoned {
                continue;
            }
            let Some(episode) = item.episode.as_mut() else {
                continue;
            };
            let privacy = privacy_delete.iter().any(|target| target == id);
            let decision = episodic::decide_sweep(episode, now, privacy, regulation_allows)?;
            episodic::apply_sweep(episode, &decision)?;
            if decision.action == SweepAction::Purge {
                item.tombstoned = true;
                purged = true;
            }
            decisions.push((id.clone(), decision));
        }
        if purged {
            state.index_stale = true;
        }
        Ok(decisions)
    }
}

pub(super) fn fact_etag(id: &str, version: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(id.as_bytes());
    hasher.update([0u8]);
    hasher.update(version.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    format!("\"{out}\"")
}

pub(super) fn short_hash<S: AsRef<str>>(parts: &[S]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_ref().as_bytes());
        hasher.update([0u8]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}
