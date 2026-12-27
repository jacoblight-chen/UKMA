//! Forget, eviction, budget, procedures and context (MAPI-10..12, 18..22).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::knowledge::{fact_etag, short_hash};
use super::*;

impl MemoryService {
    fn require_fact_scope(
        &self,
        ctx: &RequestContext,
        fact: &crate::facts::SemanticFact,
    ) -> Result<()> {
        // Facts carry a tenant/project in their id prefix; the caller must be in
        // the same tenant and project (§34.3).
        let expected = format!("fact:{}:{}:", ctx.scope.tenant_id, ctx.scope.project_id);
        if fact.id.starts_with(&expected) {
            Ok(())
        } else {
            Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: fact.id.clone(),
            })
        }
    }

    fn fact_view(&self, fact: &crate::facts::SemanticFact) -> MemoryView {
        let summary = format!("{} {} {}", fact.subject, fact.predicate, fact.object);
        let (abstract_line, overview, freshness) = crate::summary::summarise(&summary, &[], "");
        MemoryView {
            reference: Ref::new(
                fact.id.clone(),
                MemoryKind::Semantic,
                fact_etag(&fact.id, fact.version),
            ),
            kind: MemoryKind::Semantic,
            state: fact.verification.as_str().to_string(),
            summary: Some(summary.clone()),
            content: Some(summary),
            evidence: fact.evidence.clone(),
            trust: fact.confidence.clamp(0.0, 1.0),
            version: fact_etag(&fact.id, fact.version),
            token_count: token_count(&format!(
                "{} {} {}",
                fact.subject, fact.predicate, fact.object
            )),
            folded: false,
            language: fact.language.clone(),
            redacted: false,
            abstract_line: Some(abstract_line),
            overview: Some(overview),
            freshness: Some(freshness),
            key_facts: Vec::new(),
        }
    }

    fn promotion_frozen(state: &ServiceState, fact: &crate::facts::SemanticFact) -> bool {
        let groups: BTreeSet<&str> = fact
            .evidence
            .iter()
            .map(|item| item.source_group.as_str())
            .collect();
        state
            .quarantines
            .values()
            .any(|record| record.active && groups.contains(record.source_group.as_str()))
    }

    /// Evaluate a source observation and quarantine it when a poison signal fires.
    ///
    /// This is the seam the ingestion path calls; on the wire the poison decision
    /// arrives through the policy layer (§26.3).
    pub fn quarantine_source(
        &self,
        ctx: &RequestContext,
        observation: &crate::poisoning::SourceObservation,
    ) -> Result<crate::poisoning::QuarantineRecord> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let decision = crate::poisoning::evaluate(observation)?;
        if !decision.quarantined {
            return Err(MemoryError::InvalidArgument {
                field: "observation".to_string(),
                reason: "no poison signal fired".to_string(),
            });
        }
        let now = self.now();
        let record = crate::poisoning::QuarantineRecord::open(
            observation.source_group.clone(),
            &decision,
            now,
        )?;
        let mut state = self.lock();
        state
            .quarantines
            .insert(observation.source_group.clone(), record.clone());
        Ok(record)
    }

    /// Lift a quarantine after an audited offline review.
    pub fn restore_source(
        &self,
        ctx: &RequestContext,
        source_group: &str,
        reviewer: &str,
        reason: &str,
        snapshot_ref: &str,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let now = self.now();
        let mut state = self.lock();
        let record =
            state
                .quarantines
                .get_mut(source_group)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("quarantine {source_group}"),
                })?;
        record.restore(reviewer, reason, snapshot_ref, now)
    }

    /// Whether a source group is currently quarantined.
    pub fn is_quarantined(&self, source_group: &str) -> bool {
        self.lock()
            .quarantines
            .get(source_group)
            .map(|record| record.active)
            .unwrap_or(false)
    }

    // -- MAPI-10 -------------------------------------------------------------

    /// `memory.propose_fact` — record an evidence-backed claim as a candidate.
    pub fn propose_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ProposeFact,
    ) -> Result<Ref> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let id = format!(
            "fact:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let fact = crate::facts::SemanticFact {
            id: id.clone(),
            subject: input.subject.id.clone(),
            predicate: input.predicate.clone(),
            object: input.object.clone(),
            qualifier: None,
            language: input.language.clone(),
            translations: Vec::new(),
            confidence: input.confidence,
            evidence: input.evidence.clone(),
            verification: VerificationState::Unverified,
            contradicted_by: BTreeSet::new(),
            version: 1,
            created_at: self.now(),
            last_verified_at: None,
            legal_hold: false,
        };
        fact.validate()?;
        let etag = fact_etag(&id, fact.version);
        state.facts.insert(id.clone(), fact);
        Ok(Ref::new(id, MemoryKind::Semantic, etag))
    }

    // -- MAPI-11 -------------------------------------------------------------

    /// `memory.verify_fact` — independent review of a candidate claim.
    pub fn verify_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::VerifyFact,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_REVIEW)?;
        let mut state = self.lock();
        let now = self.now();
        let scope_marker = format!("fact:{}:{}:", ctx.scope.tenant_id, ctx.scope.project_id);
        let snapshot =
            state
                .facts
                .get(&request.fact.id)
                .cloned()
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("fact {}", request.fact.id),
                })?;
        if !snapshot.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: snapshot.id.clone(),
            });
        }
        let actual_etag = fact_etag(&snapshot.id, snapshot.version);
        if request.expected_etag != actual_etag {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: actual_etag,
            });
        }
        if MemoryService::promotion_frozen(&state, &snapshot) {
            return Err(MemoryError::PolicyDenied {
                reason: "the source group is quarantined; promotion is frozen (§26.3)".to_string(),
            });
        }
        // Derive contradictions from the rest of the store before reviewing, so a
        // conflicting claim cannot be verified by accident.
        let mut contradicted: BTreeSet<String> = BTreeSet::new();
        let others: Vec<crate::facts::SemanticFact> = state
            .facts
            .values()
            .filter(|candidate| candidate.id != snapshot.id)
            .cloned()
            .collect();
        for other in others.iter() {
            if crate::facts::classify(&snapshot, other, crate::facts::THETA_ALIGN)
                == crate::facts::ClaimRelation::Contradicts
            {
                contradicted.insert(other.id.clone());
            }
        }
        let fact = state
            .facts
            .get_mut(&request.fact.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("fact {}", request.fact.id),
            })?;
        fact.contradicted_by = contradicted;
        let decision = match request.decision {
            crate::domain::FactDecision::Verify => crate::facts::ReviewDecision::Verify,
            crate::domain::FactDecision::Reject => crate::facts::ReviewDecision::Reject,
        };
        let outcome = crate::facts::verify(fact, &request.evidence_ids, decision, now)?;
        let etag = fact_etag(&fact.id, fact.version);
        Ok(ChangeReceipt {
            resource_id: request.fact.id.clone(),
            etag,
            changed: outcome.changed,
            events: vec!["memory.fact.reviewed".to_string()],
        })
    }

    // -- MAPI-12 -------------------------------------------------------------
    /// `memory.find_conflicts` — claims that contradict the given fact.
    pub fn find_conflicts(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::FindConflicts,
    ) -> Result<Page<MemoryView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 || request.max_results > crate::search::MAX_RESULTS {
            return Err(MemoryError::InvalidArgument {
                field: "max_results".to_string(),
                reason: format!("must be in 1..={}", crate::search::MAX_RESULTS),
            });
        }
        let state = self.lock();
        let target = state
            .facts
            .get(&request.fact.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("fact {}", request.fact.id),
            })?;
        self.require_fact_scope(ctx, target)?;
        let candidates: Vec<crate::facts::SemanticFact> = state
            .facts
            .values()
            .filter(|candidate| {
                candidate.id.starts_with(&format!(
                    "fact:{}:{}:",
                    ctx.scope.tenant_id, ctx.scope.project_id
                ))
            })
            .cloned()
            .collect();
        let conflicts =
            crate::facts::find_conflicts(target, candidates.iter(), request.max_results as usize)?;
        let views: Vec<MemoryView> = conflicts
            .into_iter()
            .map(|conflict| self.fact_view(conflict))
            .collect();
        build_page(views, &PageRequest::new(request.max_results))
    }

    // -- MAPI-18 -------------------------------------------------------------

    /// `memory.consolidate` — run the nine-stage pipeline over the given episodes.
    pub fn consolidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::Consolidate,
    ) -> Result<crate::domain::JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_CONSOLIDATE)?;
        if !request.asynchronous {
            return Err(MemoryError::InvalidArgument {
                field: "asynchronous".to_string(),
                reason: "memory.consolidate is asynchronous; pass `asynchronous: true` (§34.2)"
                    .to_string(),
            });
        }
        if request.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "at least one episode is required".to_string(),
            });
        }
        if request.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        for reference in &request.episode_refs {
            let item = self.item(&state, &reference.id)?;
            self.require_item_scope(ctx, item)?;
        }
        let sequence = state.next_sequence();
        let job_id = format!("job:consolidation:{}:{}", ctx.scope.tenant_id, sequence);
        let mut pipeline = crate::consolidation::ConsolidationPipeline::new(job_id.clone());
        let source_ids: Vec<String> = request
            .episode_refs
            .iter()
            .map(|reference| reference.id.clone())
            .collect();
        let candidates: Vec<String> = state
            .facts
            .values()
            .filter(|fact| {
                fact.id.starts_with(&format!(
                    "fact:{}:{}:",
                    ctx.scope.tenant_id, ctx.scope.project_id
                )) && fact.verification == VerificationState::Unverified
            })
            .map(|fact| fact.id.clone())
            .collect();
        let mut promoted: Vec<String> = Vec::new();
        // Merge groups of identical claims, produced by the Align stage and
        // calibrated in Calibrate (§27.1). Empty until Align runs.
        let mut merge_groups: Vec<Vec<String>> = Vec::new();

        for stage in crate::consolidation::Stage::ALL {
            let input_hash = short_hash(&[
                "consolidation",
                &job_id,
                stage.as_str(),
                &source_ids.join(","),
            ]);
            let outcome = match stage {
                crate::consolidation::Stage::Cluster => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&source_ids),
                    }
                }
                crate::consolidation::Stage::ExtractFacts => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&candidates),
                    }
                }
                crate::consolidation::Stage::Align => {
                    // Real merge plan: candidates whose normalized
                    // (subject, predicate, object) coincide are claims of one
                    // proposition and merge candidates (§27.1). The plan is
                    // carried to Calibrate, which turns it into confidences.
                    let mut groups: std::collections::BTreeMap<String, Vec<String>> =
                        std::collections::BTreeMap::new();
                    for id in &candidates {
                        let Some(fact) = state.facts.get(id) else {
                            continue;
                        };
                        let key = format!(
                            "{}|{}|{}",
                            fact.subject.trim().to_lowercase(),
                            fact.predicate.trim().to_lowercase(),
                            fact.object.trim().to_lowercase()
                        );
                        groups.entry(key).or_default().push(id.clone());
                    }
                    merge_groups = groups
                        .into_values()
                        .filter(|group| group.len() > 1)
                        .collect();
                    let plan_tokens: Vec<String> =
                        merge_groups.iter().map(|group| group.join("~")).collect();
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&plan_tokens),
                    }
                }
                crate::consolidation::Stage::DetectContradictions => {
                    let mut pairs: Vec<String> = Vec::new();
                    for left in &candidates {
                        let Some(target) = state.facts.get(left) else {
                            continue;
                        };
                        let others: Vec<crate::facts::SemanticFact> = candidates
                            .iter()
                            .filter(|id| *id != left)
                            .filter_map(|id| state.facts.get(id).cloned())
                            .collect();
                        for conflict in crate::facts::find_conflicts(
                            target,
                            others.iter(),
                            crate::search::MAX_RESULTS as usize,
                        )? {
                            pairs.push(format!("{}~{}", left, conflict.id));
                        }
                    }
                    let mut frozen = false;
                    for id in &candidates {
                        if let Some(fact) = state.facts.get(id) {
                            if MemoryService::promotion_frozen(&state, fact) {
                                frozen = true;
                            }
                        }
                    }
                    if frozen {
                        crate::consolidation::StageOutcome::Quarantined {
                            reason: "a source group is quarantined (§26.3)".to_string(),
                        }
                    } else {
                        crate::consolidation::StageOutcome::Completed {
                            output_hash: short_hash(&pairs),
                        }
                    }
                }
                crate::consolidation::Stage::Calibrate => {
                    // Turn the Align merge plan into calibrated confidences
                    // (§25.4): an uncontested group merges with the
                    // independent-source formula `1 - ∏(1 - cᵢ)`; a group
                    // whose members disagree on the qualifier calibrates
                    // conservatively to its weakest member; and when that
                    // calibration drops more than 30% below the strongest
                    // source, the group is a false friend and stays split
                    // (the claims are never merged into one).
                    let mut plan: Vec<String> = Vec::new();
                    let mut splits: Vec<String> = Vec::new();
                    for group in &merge_groups {
                        let facts: Vec<&crate::facts::SemanticFact> =
                            group.iter().filter_map(|id| state.facts.get(id)).collect();
                        if facts.len() < 2 {
                            continue;
                        }
                        let confidences: Vec<f64> =
                            facts.iter().map(|fact| fact.confidence).collect();
                        let primary = confidences
                            .iter()
                            .cloned()
                            .fold(f64::NEG_INFINITY, f64::max);
                        // A qualifier disagreement inside the group makes it
                        // contested: `classify` with a maximal similarity
                        // separates Equivalent from Contradicts on qualifiers.
                        let contested = facts.iter().any(|left| {
                            facts.iter().any(|right| {
                                left.id != right.id
                                    && crate::facts::classify(left, right, 1.0)
                                        == crate::facts::ClaimRelation::Contradicts
                            })
                        });
                        let merged = crate::facts::merge_confidence(&confidences)?;
                        let calibrated = if contested {
                            confidences.iter().cloned().fold(f64::INFINITY, f64::min)
                        } else {
                            merged
                        };
                        let guard = crate::facts::false_friend_check(primary, calibrated);
                        if guard.split {
                            splits.push(group.join("~"));
                        } else {
                            plan.push(format!("{}={calibrated:.4}", group.join("~")));
                        }
                    }
                    let mut tokens = plan;
                    tokens.extend(splits);
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&tokens),
                    }
                }
                crate::consolidation::Stage::Promote => {
                    let mut promoted_now = Vec::new();
                    for id in &candidates {
                        let Some(fact) = state.facts.get(id).cloned() else {
                            continue;
                        };
                        let gate = crate::facts::promotion_gate(&fact, None);
                        if gate.allowed {
                            if let Some(stored) = state.facts.get_mut(id) {
                                stored.verification = VerificationState::Verified;
                                stored.last_verified_at = Some(self.now());
                                stored.version += 1;
                            }
                            promoted_now.push(id.clone());
                        }
                    }
                    promoted = promoted_now.clone();
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&promoted_now),
                    }
                }
                crate::consolidation::Stage::WarmCache => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["warm-cache", &promoted.join(",")]),
                    }
                }
                crate::consolidation::Stage::OptimizeGraph => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["graph", &state.facts.len().to_string()]),
                    }
                }
                crate::consolidation::Stage::Rescore => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["rescore", &promoted.join(",")]),
                    }
                }
            };
            pipeline.run_stage(stage, &input_hash, |_stage, _input| outcome)?;
            if pipeline.status().is_terminal() {
                break;
            }
        }
        let handle = crate::domain::JobHandle {
            job_id: job_id.clone(),
            kind: "memory.consolidation".to_string(),
            stage: pipeline.status().as_str().to_string(),
        };
        state.pipelines.insert(job_id, pipeline);
        Ok(handle)
    }

    // -- MAPI-19 -------------------------------------------------------------

    /// `memory.get_consolidation_job` — live view of a consolidation job.
    pub fn get_consolidation_job(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::GetMemoryJob,
    ) -> Result<crate::domain::JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let expected = format!("job:consolidation:{}:", ctx.scope.tenant_id);
        if !request.job_id.starts_with(&expected) {
            return Err(MemoryError::NotFound {
                resource: format!("job {}", request.job_id),
            });
        }
        let state = self.lock();
        let pipeline =
            state
                .pipelines
                .get(&request.job_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("job {}", request.job_id),
                })?;
        Ok(crate::domain::JobView {
            job_id: request.job_id.clone(),
            kind: "memory.consolidation".to_string(),
            stage: pipeline.status().as_str().to_string(),
            canonical_committed: pipeline.semantic_committed(),
            diagnostics: pipeline.diagnostics().to_vec(),
        })
    }

    // -- MAPI-20 -------------------------------------------------------------

    /// `memory.register_procedure_candidate` — learn a candidate procedure.
    pub fn register_procedure_candidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RegisterProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let draft = &request.draft;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let id = format!(
            "procedure:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let mut procedure = crate::procedures::Procedure::learn(
            id.clone(),
            draft.name.clone(),
            draft.language.clone(),
            draft.evidence.clone(),
            draft
                .source_episodes
                .iter()
                .map(|reference| reference.id.clone())
                .collect(),
        )?;
        procedure.steps = draft.steps.clone();
        procedure.preconditions = draft.preconditions.clone();
        procedure.tool_scope = draft.permissions.clone();
        let view = crate::domain::ProcedureView {
            reference: Ref::new(
                id.clone(),
                MemoryKind::Procedural,
                fact_etag(&id, procedure.version),
            ),
            state: procedure.state,
            success_rate: procedure.success_rate(),
            run_count: procedure.calls,
            permissions: procedure.tool_scope.clone(),
            evidence: procedure.evidence.clone(),
        };
        state.procedures.insert(id, procedure);
        Ok(view)
    }

    // -- MAPI-21 -------------------------------------------------------------

    /// `memory.review_procedure` — activate, refine or disable a procedure.
    pub fn review_procedure(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ReviewProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_REVIEW)?;
        let now = self.now();
        let mut state = self.lock();
        let procedure = state
            .procedures
            .get_mut(&request.procedure.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("procedure {}", request.procedure.id),
            })?;
        let scope_marker = format!(
            "procedure:{}:{}:",
            ctx.scope.tenant_id, ctx.scope.project_id
        );
        if !procedure.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: procedure.id.clone(),
            });
        }
        let actual = fact_etag(&procedure.id, procedure.version);
        if request.expected_etag != actual {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual,
            });
        }
        let decision = match request.decision {
            crate::domain::ProcedureDecision::Activate => {
                crate::procedures::ProcedureReview::Activate
            }
            crate::domain::ProcedureDecision::Refine => crate::procedures::ProcedureReview::Refine,
            crate::domain::ProcedureDecision::Disable => {
                crate::procedures::ProcedureReview::Disable
            }
        };
        if decision == crate::procedures::ProcedureReview::Activate
            && procedure.state == ProcedureState::Candidate
        {
            if !procedure.consolidation_ready() {
                return Err(MemoryError::PolicyDenied {
                    reason: format!(
                        "the procedure needs REVIEW_REQUIRED consolidation first: {} runs at {:.2} success (§27.2)",
                        procedure.calls,
                        procedure.raw_success_rate()
                    ),
                });
            }
            let outcome = procedure.consolidate(now)?;
            if outcome != crate::procedures::ConsolidationDecision::Approved {
                return Err(MemoryError::PolicyDenied {
                    reason: "the procedure needs REVIEW_REQUIRED consolidation first (§27.2)"
                        .to_string(),
                });
            }
        }
        procedure.review(decision, now)?;
        Ok(crate::domain::ProcedureView {
            reference: Ref::new(
                procedure.id.clone(),
                MemoryKind::Procedural,
                fact_etag(&procedure.id, procedure.version),
            ),
            state: procedure.state,
            success_rate: procedure.success_rate(),
            run_count: procedure.calls,
            permissions: procedure.tool_scope.clone(),
            evidence: procedure.evidence.clone(),
        })
    }

    // -- MAPI-22 -------------------------------------------------------------

    /// `memory.record_procedure_outcome` — record a run and detect drift.
    pub fn record_procedure_outcome(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RecordProcedureOutcome,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let mut state = self.lock();
        let procedure = state
            .procedures
            .get_mut(&request.procedure.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("procedure {}", request.procedure.id),
            })?;
        let scope_marker = format!(
            "procedure:{}:{}:",
            ctx.scope.tenant_id, ctx.scope.project_id
        );
        if !procedure.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: procedure.id.clone(),
            });
        }
        let actual = fact_etag(&procedure.id, procedure.version);
        if request.expected_etag != actual {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual,
            });
        }
        for item in &request.evidence {
            item.validate()?;
        }
        procedure.record_outcome(request.success)?;
        if procedure.needs_refinement() && procedure.state == ProcedureState::Active {
            procedure.state = ProcedureState::Refining;
        }
        let etag = fact_etag(&procedure.id, procedure.version);
        Ok(ChangeReceipt {
            resource_id: request.procedure.id.clone(),
            etag,
            changed: true,
            events: vec!["memory.procedure.outcome".to_string()],
        })
    }
}

pub(super) fn compression_stage_name(stage: CompressionStage) -> &'static str {
    match stage {
        CompressionStage::RingReplacement => "ring_safety_replacement",
        CompressionStage::EpisodeSummary => "full_text_to_summary",
        CompressionStage::Facts => "summary_to_facts",
        CompressionStage::BlockFolding => "fold_low_weight_blocks",
        CompressionStage::PolicyEviction => "policy_gated_eviction",
    }
}

pub(super) fn trust_of(item: &MemoryItem) -> f64 {
    item.episode
        .as_ref()
        .map(|episode| episode.trust.rank())
        .unwrap_or(0.5)
}

// ---------------------------------------------------------------------------
// §37 port
// ---------------------------------------------------------------------------

#[allow(async_fn_in_trait)]
/// The §37 `FractalMemoryPort`.
///
/// The advanced operations of §24/§27 (MAPI-10..12, 18..22) are part of
/// the contract and are fully implemented in `MemoryService`.
pub trait FractalMemoryPort: Send + Sync {
    /// MAPI-01.
    async fn open_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &OpenAgentScope,
    ) -> Result<AgentScopeView>;
    /// MAPI-02.
    async fn close_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &CloseAgentScope,
    ) -> Result<CloseScopeResult>;
    /// MAPI-03.
    async fn put_working_block(
        &self,
        ctx: &RequestContext,
        request: &PutWorkingBlock,
    ) -> Result<Ref>;
    /// MAPI-04.
    async fn list_working_blocks(
        &self,
        ctx: &RequestContext,
        request: &ListWorkingBlocks,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-05.
    async fn remove_working_block(
        &self,
        ctx: &RequestContext,
        request: &RemoveWorkingBlock,
    ) -> Result<DeletionReceipt>;
    /// MAPI-06.
    async fn store_episode(
        &self,
        ctx: &RequestContext,
        request: &StoreEpisode,
    ) -> Result<ChangeReceipt>;
    /// MAPI-07.
    async fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-08.
    async fn retrieve(&self, ctx: &RequestContext, request: &RetrieveMemory) -> Result<MemoryView>;
    /// MAPI-09.
    async fn update_revision(
        &self,
        ctx: &RequestContext,
        request: &UpdateMemory,
    ) -> Result<ChangeReceipt>;
    /// MAPI-10.
    async fn propose_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ProposeFact,
    ) -> Result<Ref>;
    /// MAPI-11.
    async fn verify_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::VerifyFact,
    ) -> Result<ChangeReceipt>;
    /// MAPI-12.
    async fn find_conflicts(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::FindConflicts,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-13.
    async fn fold(&self, ctx: &RequestContext, request: &FoldMemory) -> Result<FoldedResult>;
    /// MAPI-14.
    async fn page_out(&self, ctx: &RequestContext, request: &PageOut) -> Result<PagingReceipt>;
    /// MAPI-15.
    async fn page_in(
        &self,
        ctx: &RequestContext,
        request: &PageIn,
    ) -> Result<crate::domain::PageInResult>;
    /// MAPI-16.
    async fn begin_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &BeginReconsolidation,
    ) -> Result<crate::domain::ReconsolidationWindow>;
    /// MAPI-17.
    async fn commit_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &CommitReconsolidation,
    ) -> Result<ChangeReceipt>;
    /// MAPI-18.
    async fn consolidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::Consolidate,
    ) -> Result<crate::domain::JobHandle>;
    /// MAPI-19.
    async fn get_consolidation_job(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::GetMemoryJob,
    ) -> Result<crate::domain::JobView>;
    /// MAPI-20.
    async fn register_procedure_candidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RegisterProcedure,
    ) -> Result<crate::domain::ProcedureView>;
    /// MAPI-21.
    async fn review_procedure(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ReviewProcedure,
    ) -> Result<crate::domain::ProcedureView>;
    /// MAPI-22.
    async fn record_procedure_outcome(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RecordProcedureOutcome,
    ) -> Result<ChangeReceipt>;
    /// MAPI-23.
    async fn forget(&self, ctx: &RequestContext, request: &ForgetMemory)
        -> Result<DeletionReceipt>;
    /// MAPI-24.
    async fn evaluate_eviction(
        &self,
        ctx: &RequestContext,
        request: &EvaluateEviction,
    ) -> Result<EvictionPlan>;
    /// MAPI-25.
    async fn get_budget(
        &self,
        ctx: &RequestContext,
        request: &GetMemoryBudget,
    ) -> Result<BudgetView>;
}
