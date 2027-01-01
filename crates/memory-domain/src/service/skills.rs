//! Context compilation and skill/rule artifacts (MAPI-42..45).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::governance::MAX_COMPILE_ITEMS;
use super::*;

/// Rule matches for one record, in input order (M9-S14-T8).
pub type RuleMatchesByRecord = Vec<(String, Vec<(String, String)>)>;

impl MemoryService {
    // -- MAPI-45 -------------------------------------------------------------

    /// `memory.compile_context` ? compile the scope's memory into an artifact.
    ///
    /// Deterministic by construction (see [`crate::compile::compile`]): the same store and
    /// the same request produce the same bytes, which is what makes a compilation
    /// diffable and auditable. The artifact is addressed by its digest, so two
    /// runs that agree share an address and two runs that differ do not.
    pub fn compile_context(
        &self,
        ctx: &RequestContext,
        request: &CompileContext,
    ) -> Result<CompiledContextView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let kind = crate::compile::CompileKind::parse(request.kind.trim()).ok_or_else(|| {
            MemoryError::InvalidArgument {
                field: "kind".to_string(),
                reason: "must be one of `wiki`, `knowledge_graph`, `daily_report`".to_string(),
            }
        })?;
        let since = match request.since.as_deref() {
            Some(text) => Some(crate::time::parse_rfc3339(text)?),
            None => None,
        };
        let budget = request
            .max_items
            .unwrap_or(MAX_COMPILE_ITEMS)
            .clamp(1, MAX_COMPILE_ITEMS) as usize;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let state = self.lock();

        let mut records: Vec<crate::compile::CompileRecord> = Vec::new();
        for (id, item) in &state.items {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            let head = item.revisions.head();
            if since.is_some_and(|since| head.created_at < since) {
                continue;
            }
            records.push(crate::compile::CompileRecord {
                id: id.clone(),
                kind: item.kind.as_str().to_string(),
                record: item.revisions.clone(),
            });
        }
        let compiled = crate::compile::compile(kind, &records, budget);
        let markdown = self.authored_markdown(&compiled, &records)?;
        let digest = format!(
            "sha256:{}",
            <sha2::Sha256 as sha2::Digest>::digest(markdown.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        Ok(CompiledContextView {
            kind: kind.as_str().to_string(),
            uri: format!(
                "ukma://{}/{}/compile/{}/{}",
                requested.tenant_id,
                requested.project_id,
                kind.as_str(),
                &digest["sha256:".len()..][..16]
            ),
            title: compiled.title.clone(),
            markdown,
            sections: compiled
                .sections
                .iter()
                .map(|section| CompiledSectionView {
                    heading: section.heading.clone(),
                    body: section.body.clone(),
                    source_ids: section.source_ids.clone(),
                })
                .collect(),
            sources: compiled
                .sources
                .iter()
                .map(|source| CompiledSourceView {
                    memory_id: source.memory_id.clone(),
                    kind: source.kind.clone(),
                    revision: source.revision,
                })
                .collect(),
            skipped: compiled.skipped,
            digest,
            generated_at: crate::time::format_rfc3339(now),
        })
    }

    /// Serve the compiled context's markdown. With an LLM author attached
    /// (ADR-090) the model writes the narrative over the cited sources —
    /// one `(id, kind, text)` entry per source, in id order, where the
    /// text is the cited revision's content plus summary and key facts.
    /// The structured sections, source list and budget math stay
    /// deterministic, and the digest always covers the markdown actually
    /// served.
    ///
    /// Fail-closed (INV-06): without an author, or on any author error,
    /// the deterministic rendering is served — a quality regression,
    /// never a silent degradation.
    fn authored_markdown(
        &self,
        compiled: &crate::compile::CompiledContext,
        records: &[crate::compile::CompileRecord],
    ) -> Result<String> {
        let Some(author) = &self.compile_author else {
            return Ok(compiled.render());
        };
        let sources: Vec<(String, String, String)> = compiled
            .sources
            .iter()
            .map(|source| {
                let text = records
                    .iter()
                    .find(|record| record.id == source.memory_id)
                    .and_then(|record| record.record.revision(source.revision))
                    .map(|revision| {
                        let mut text = revision.content.clone();
                        if !revision.summary.is_empty() {
                            text.push_str("\n\n");
                            text.push_str(&revision.summary);
                        }
                        if !revision.key_facts.is_empty() {
                            text.push_str("\n\nKey facts: ");
                            text.push_str(&revision.key_facts.join("; "));
                        }
                        text
                    })
                    .unwrap_or_default();
                (source.memory_id.clone(), source.kind.clone(), text)
            })
            .collect();
        match author.author(&sources) {
            Ok(narrative) => Ok(format!("# {}\n\n{}", compiled.title, narrative)),
            // Fail-closed (INV-06): a port error serves the deterministic
            // rendering.
            Err(_) => Ok(compiled.render()),
        }
    }

    // -- MAPI-42..44 ---------------------------------------------------------

    /// `memory.skill_register` — store a skill artifact (ADR-072).
    ///
    /// Idempotent on `(name, digest)`: identical content returns the version
    /// already stored with `created: false`, so a plugin that re-registers on every
    /// start does not inflate the version.
    pub fn skill_register(
        &self,
        ctx: &RequestContext,
        request: &RegisterSkill,
    ) -> Result<SkillView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let name = request.name.trim();
        if name.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "name".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if name.contains('/') || name.contains(char::is_whitespace) {
            // The name is a path segment in the artifact URI; a separator here
            // would make two skills collide or escape their own prefix.
            return Err(MemoryError::InvalidArgument {
                field: "name".to_string(),
                reason: "must not contain `/` or whitespace".to_string(),
            });
        }
        // M9-S14-T5: resolve the canonical body. With `body_ref` the body is
        // read from the artifact store (and its content address verified);
        // without one the inline body is stored in the artifact store when one
        // is attached, so the canonical copy is durable rather than only in the
        // snapshot. Without an artifact store the inline body is the only copy
        // and is kept inline (in-memory mode).
        let resolved_body = match &request.body_ref {
            Some(reference) => {
                let artifacts =
                    self.artifacts
                        .as_ref()
                        .ok_or_else(|| MemoryError::CapabilityUnavailable {
                            capability: "artifact_store".to_string(),
                        })?;
                let bytes = artifacts.get(&ctx.scope, reference).map_err(|error| {
                    MemoryError::InvalidArgument {
                        field: "body_ref".to_string(),
                        reason: format!("cannot read skill body artifact: {error}"),
                    }
                })?;
                let text = String::from_utf8(bytes).map_err(|_| MemoryError::InvalidArgument {
                    field: "body_ref".to_string(),
                    reason: "skill body artifact is not valid UTF-8".to_string(),
                })?;
                let expected = format!("sha256:{}", crate::skill::skill_digest(&text));
                if &expected != reference {
                    return Err(MemoryError::InvalidArgument {
                        field: "body_ref".to_string(),
                        reason: "artifact hash does not match its content".to_string(),
                    });
                }
                if !request.body.trim().is_empty() && request.body != text {
                    return Err(MemoryError::InvalidArgument {
                        field: "body".to_string(),
                        reason: "disagrees with the artifact referenced by body_ref".to_string(),
                    });
                }
                text
            }
            None => request.body.clone(),
        };
        if resolved_body.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "body".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        // M9-S08-T8: a skill body is a write like any other, so the masking
        // policy applies to it. A body that is masked is re-stored as an
        // artifact of its masked form, so the durable copy never holds the
        // plaintext the mask removed.
        let body = self.mask_on_write(&mut state, "skill_body", &resolved_body)?;
        let masking_changed = body != resolved_body;
        let body_ref = match (&request.body_ref, self.artifacts.as_ref()) {
            (Some(reference), _) if !masking_changed => Some(reference.clone()),
            (_, Some(artifacts)) => Some(
                artifacts
                    .put_immutable(
                        &ctx.scope,
                        body.as_bytes(),
                        "text/markdown",
                        Retention::KeepForever,
                    )
                    .map_err(|error| MemoryError::InvalidArgument {
                        field: "body".to_string(),
                        reason: format!("cannot persist skill body artifact: {error}"),
                    })?
                    .hash,
            ),
            (None, None) => None,
            (Some(_), None) => unreachable!("body_ref resolution requires an artifact store"),
        };
        let digest = crate::skill::skill_digest(&body);
        let (skill, created) = match state.skills.get(name) {
            Some(existing)
                if !existing.would_change(&request.description, &body, &request.requires) =>
            {
                (existing.clone(), false)
            }
            Some(existing) => (
                crate::skill::Skill {
                    name: name.to_string(),
                    version: existing.version + 1,
                    description: request.description.clone(),
                    body: body.clone(),
                    body_ref: body_ref.clone(),
                    digest,
                    requires: request.requires.clone(),
                    created_at: existing.created_at,
                    updated_at: now,
                    deleted: false,
                },
                true,
            ),
            None => (
                crate::skill::Skill {
                    name: name.to_string(),
                    version: 1,
                    description: request.description.clone(),
                    body: body.clone(),
                    body_ref: body_ref.clone(),
                    digest,
                    requires: request.requires.clone(),
                    created_at: now,
                    updated_at: now,
                    deleted: false,
                },
                true,
            ),
        };
        // A skill is a document with a name: its L0/L1 sidecars are derived from
        // the description and the body, so progressive disclosure reaches it.
        let generation = state.generation + 1;
        state.summaries.insert(
            format!("skill:{name}"),
            crate::summary::SummarySidecar::build(
                format!("skill:{name}"),
                &skill.description,
                &[],
                &skill.body,
                now,
                generation,
            ),
        );
        state.skills.insert(name.to_string(), skill.clone());
        state.sequence += 1;
        state.generation += 1;
        // Phase 12 S11 (ADR-110): a register is a write, so it appends one
        // entry to the skill's append-only change history and marks the
        // derived find index stale (rebuilt on the next `skill_find`).
        // A no-op replay (`created == false`) appends nothing.
        if created {
            let writer = ctx
                .scope
                .agent_id
                .clone()
                .unwrap_or_else(|| ctx.principal_id.clone());
            let action = if skill.version == 1 {
                "registered".to_string()
            } else {
                "updated".to_string()
            };
            state
                .skill_audit_log
                .entry(skill.name.clone())
                .or_default()
                .push(SkillAuditRecord {
                    version: skill.version,
                    writer,
                    at: now,
                    action,
                });
            state.skill_index_stale = true;
        }
        Ok(SkillView {
            name: skill.name.clone(),
            version: skill.version,
            description: skill.description.clone(),
            uri: skill.uri(&requested.tenant_id, &requested.project_id),
            digest: skill.digest.clone(),
            requires: skill.requires.clone(),
            created_at: crate::time::format_rfc3339(skill.created_at),
            updated_at: crate::time::format_rfc3339(skill.updated_at),
            created,
        })
    }

    /// The canonical body of a registered skill (M9-S14-T5).
    ///
    /// When the skill was registered with an artifact-backed body this reads
    /// the artifact; otherwise it returns the inline body. A skill whose
    /// artifact has gone missing is `SOURCE_UNAVAILABLE`, never an empty body
    /// that a caller could mistake for content.
    pub fn skill_body(&self, ctx: &RequestContext, name: &str) -> Result<String> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let skill = state
            .skills
            .get(name)
            .filter(|skill| !skill.deleted)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("skill {name}"),
            })?;
        let Some(reference) = skill.body_ref.as_deref() else {
            return Ok(skill.body.clone());
        };
        let artifacts =
            self.artifacts
                .as_ref()
                .ok_or_else(|| MemoryError::CapabilityUnavailable {
                    capability: "artifact_store".to_string(),
                })?;
        let bytes =
            artifacts
                .get(&ctx.scope, reference)
                .map_err(|_| MemoryError::SourceUnavailable {
                    reference: reference.to_string(),
                })?;
        String::from_utf8(bytes).map_err(|_| MemoryError::SourceUnavailable {
            reference: reference.to_string(),
        })
    }

    /// `memory.skill_get` — describe: fetch the full `SKILL.md` text by name
    /// (C5 tripstream, ADR-091). Read-only. Returns the identity plus the
    /// **canonical body** (artifact-backed when `body_ref` is set, else the
    /// inline body, resolved under the same lock as the metadata read). A
    /// missing (or tombstoned) skill is `NOT_FOUND`; a missing artifact is
    /// `SOURCE_UNAVAILABLE`, never an empty body a caller could mistake for
    /// content.
    pub fn skill_get(&self, ctx: &RequestContext, request: &SkillGet) -> Result<SkillDetail> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let skill = state
            .skills
            .get(&request.name)
            .filter(|skill| !skill.deleted)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("skill {}", request.name),
            })?;
        let body = match skill.body_ref.as_deref() {
            Some(reference) => {
                let artifacts =
                    self.artifacts
                        .as_ref()
                        .ok_or_else(|| MemoryError::CapabilityUnavailable {
                            capability: "artifact_store".to_string(),
                        })?;
                let bytes = artifacts.get(&ctx.scope, reference).map_err(|_| {
                    MemoryError::SourceUnavailable {
                        reference: reference.to_string(),
                    }
                })?;
                String::from_utf8(bytes).map_err(|_| MemoryError::SourceUnavailable {
                    reference: reference.to_string(),
                })?
            }
            None => skill.body.clone(),
        };
        Ok(SkillDetail {
            name: skill.name.clone(),
            version: skill.version,
            description: skill.description.clone(),
            body,
            uri: skill.uri(&requested.tenant_id, &requested.project_id),
            digest: skill.digest.clone(),
            requires: skill.requires.clone(),
            created_at: crate::time::format_rfc3339(skill.created_at),
            updated_at: crate::time::format_rfc3339(skill.updated_at),
        })
    }

    /// `memory.skill_list` — every skill in the scope, name-ordered.
    pub fn skill_list(
        &self,
        ctx: &RequestContext,
        request: &ListSkills,
    ) -> Result<Page<SkillSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let items: Vec<SkillSummary> = state
            .skills
            .values()
            .filter(|skill| !skill.deleted)
            .map(|skill| SkillSummary {
                name: skill.name.clone(),
                version: skill.version,
                description: skill.description.clone(),
                uri: skill.uri(&requested.tenant_id, &requested.project_id),
            })
            .collect();
        build_page(items, &request.page)
    }

    // -- Phase 12 S11 (ADR-110): skill find / validate / audit --------------

    /// `memory.skill_find` — find live skills by text (ADR-110).
    ///
    /// Two-arm search with an honest label. When the embedding profile is
    /// wired and the corpus is embedded, the query is embedded and the live
    /// skills are ranked by cosine similarity (`mode: semantic`). Otherwise
    /// — offline, or on any embed failure — the query falls back to
    /// normalised token-overlap scoring (`mode: lexical`). A caller can always
    /// tell which arm produced the order.
    pub fn skill_find(&self, ctx: &RequestContext, request: &SkillFind) -> Result<SkillFindResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_results".to_string(),
                reason: "must be at least 1".to_string(),
            });
        }
        let max_results = request.max_results.clamp(1, SKILL_FIND_MAX_RESULTS);
        let requested = ItemScope::from_context(ctx);
        let mut state = self.lock();
        // Rebuild the derived projection on first use or after a mutation.
        if state.skill_index_stale || state.skill_index.is_empty() {
            self.rebuild_skill_index(&mut state);
        }
        // Semantic arm: embed the query, rank by cosine.
        if state.skill_index.has_vectors() {
            if let Some(port) = self.embedder.as_deref() {
                if let Ok(vectors) = port.embed(
                    &self.embedding_profile,
                    std::slice::from_ref(&request.query),
                ) {
                    if let Some(query_vector) = vectors.into_iter().next() {
                        let mut scored: Vec<(String, f64)> = Vec::new();
                        for name in state.skill_index.names() {
                            if let Some(entry) = state.skill_index.get(name.as_str()) {
                                if let Some(vector) = entry.vector() {
                                    let score = crate::skill::cosine(&query_vector, vector);
                                    if score > 0.0 {
                                        scored.push((name.clone(), score));
                                    }
                                }
                            }
                        }
                        if !scored.is_empty() {
                            scored.sort_by(|left, right| {
                                right
                                    .1
                                    .partial_cmp(&left.1)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                                    .then_with(|| left.0.cmp(&right.0))
                            });
                            return Ok(self.skill_find_hits(
                                &state,
                                &requested,
                                &scored,
                                max_results,
                                "semantic",
                            ));
                        }
                    }
                }
            }
        }
        // Lexical arm: normalised token-overlap score in `[0,1]`. The query
        // is tokenized with the same analyser the skill projection was built
        // with (FC-C4) and — when `[language] folding` is on — folded the same
        // way the projection folds (ML-B7), so the overlap compares like with
        // like.
        let folded_query;
        let query_ref: &str = if self.fold {
            folded_query = storage_ports::fold_diacritics(&request.query);
            &folded_query
        } else {
            &request.query
        };
        let query_tokens = crate::search::tokenize_with(query_ref, self.cjk_analyzer.as_deref());
        let distinct_query: std::collections::BTreeSet<&str> =
            query_tokens.iter().map(String::as_str).collect();
        let denominator = distinct_query.len().max(1) as f64;
        let mut scored: Vec<(String, f64)> = Vec::new();
        for name in state.skill_index.names() {
            let Some(entry) = state.skill_index.get(name.as_str()) else {
                continue;
            };
            let skill_tokens = entry.tokens();
            let overlap = distinct_query
                .iter()
                .filter(|wanted| skill_tokens.iter().any(|have| have.as_str() == **wanted))
                .count() as f64;
            if overlap > 0.0 {
                scored.push((name.clone(), overlap / denominator));
            }
        }
        scored.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.0.cmp(&right.0))
        });
        Ok(self.skill_find_hits(&state, &requested, &scored, max_results, "lexical"))
    }

    /// Build the `skill_find` hits: L0 from the sidecar (falling back to the
    /// description), the artifact `uri`, and the score. Clamped to
    /// `max_results`.
    fn skill_find_hits(
        &self,
        state: &ServiceState,
        requested: &ItemScope,
        scored: &[(String, f64)],
        max_results: u32,
        mode: &str,
    ) -> SkillFindResult {
        let hits: Vec<SkillFindHit> = scored
            .iter()
            .take(max_results as usize)
            .filter_map(|(name, score)| {
                let skill = state.skills.get(name).filter(|skill| !skill.deleted)?;
                let abstract_line = state
                    .summaries
                    .get(&format!("skill:{name}"))
                    .map(|sidecar| sidecar.abstract_line.clone())
                    .filter(|line| !line.is_empty())
                    .unwrap_or_else(|| skill.description.clone());
                Some(SkillFindHit {
                    name: name.clone(),
                    version: skill.version,
                    uri: skill.uri(&requested.tenant_id, &requested.project_id),
                    abstract_line,
                    score: *score,
                })
            })
            .collect();
        SkillFindResult {
            mode: mode.to_string(),
            hits,
        }
    }

    /// `memory.skill_validate` — deterministic schema validation of a `SKILL.md`
    /// (ADR-110). A document that fails is a 200 + `violations[]`, never an
    /// error code: the violations are structured and machine-readable.
    /// Nothing here calls a model.
    pub fn skill_validate(
        &self,
        ctx: &RequestContext,
        request: &SkillValidate,
    ) -> Result<SkillValidateResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.body.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "body".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let violations = crate::skill::validate_skill_markdown(&request.body);
        Ok(SkillValidateResult {
            valid: violations.is_empty(),
            violations,
        })
    }

    /// `memory.skill_audit` — the append-only change history of a skill
    /// (ADR-110). Ownership is the last writer. A skill with no history is
    /// `NOT_FOUND` (the history is only ever appended by `skill_register`).
    pub fn skill_audit(
        &self,
        ctx: &RequestContext,
        request: &SkillAudit,
    ) -> Result<SkillAuditResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let entries = state
            .skill_audit_log
            .get(&request.name)
            .filter(|entries| !entries.is_empty())
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("skill {} history", request.name),
            })?;
        let owner = entries
            .iter()
            .max_by_key(|entry| entry.version)
            .map(|entry| entry.writer.clone());
        let entries = entries
            .iter()
            .map(|entry| SkillAuditEntry {
                version: entry.version,
                writer: entry.writer.clone(),
                at: crate::time::format_rfc3339(entry.at),
                action: entry.action.clone(),
            })
            .collect();
        Ok(SkillAuditResult {
            name: request.name.clone(),
            owner,
            entries,
        })
    }

    /// `memory.rule_compile` — compile an expression into a recallable rule.
    ///
    /// A rule that does not compile is rejected here, which is the only moment a
    /// human can still fix it: `INVALID_ARGUMENT` names the field or clause.
    pub fn rule_compile(&self, ctx: &RequestContext, request: &CompileRule) -> Result<RuleView> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let now = self.now();
        let mut state = self.lock();
        let mut rule = crate::skill::compile_rule(
            request.name.trim(),
            &request.expression,
            &request.action,
            request.skill_ref.as_deref(),
            now,
        )?;
        // A referenced skill must exist in this scope and not be deleted: a rule
        // that recalls against a missing skill would fire with no target.
        if let Some(skill_name) = &rule.skill_ref {
            match state.skills.get(skill_name) {
                Some(skill) if !skill.deleted => {}
                _ => {
                    return Err(MemoryError::InvalidArgument {
                        field: "skill_ref".to_string(),
                        reason: format!("skill `{skill_name}` is not registered in this scope"),
                    });
                }
            }
        }
        let (version, created) = match state.rules.get(&rule.rule_id) {
            Some(existing)
                if existing.expression == rule.expression
                    && existing.action == rule.action
                    && existing.skill_ref == rule.skill_ref =>
            {
                (existing.version, false)
            }
            // A new expression supersedes: the version bumps and the compiled
            // clauses are the new ones, so old behaviour is never silently kept.
            Some(existing) => (existing.version + 1, true),
            None => (1, true),
        };
        rule.version = version;
        state.rules.insert(rule.rule_id.clone(), rule.clone());
        state.sequence += 1;
        state.generation += 1;
        // The derived `rule_search` projection goes stale on every mutation.
        state.rule_index_stale = true;
        Ok(RuleView {
            rule_id: rule.rule_id,
            name: rule.name,
            version: rule.version,
            expression: rule.expression,
            clauses: rule.clauses,
            action: rule.action,
            skill_ref: rule.skill_ref,
            created,
        })
    }

    /// `memory.rule_search` — deterministic condition evaluation over the
    /// recallable conditions produced by `rule_compile` (ADR-111).
    ///
    /// A rule is a hit when *every* clause holds for the query document;
    /// a clause over an unsupplied field is undecidable and cannot hold
    /// (fail-closed, INV-06). When `query.text` is supplied and an embedder
    /// is wired, the fuzzy arm also ranks rules by the similarity of the
    /// text to the rule's rendered conditions (`mode: hybrid`); offline
    /// the deterministic arm stands alone and the mode says so
    /// (`deterministic`). Every hit carries provenance: the rule id, the
    /// compiled version and the matched conditions.
    pub fn rule_search(
        &self,
        ctx: &RequestContext,
        request: &RuleSearch,
    ) -> Result<RuleSearchResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_results".to_string(),
                reason: "must be at least 1".to_string(),
            });
        }
        // W-2.14 (ADR-INT-002): the recall threshold is a probability; a
        // value outside [0, 1] is a named refusal (INVALID_ARGUMENT).
        let threshold = request.threshold;
        if !threshold.is_finite() || threshold < 0.0 || threshold > 1.0 {
            return Err(MemoryError::InvalidArgument {
                field: "threshold".to_string(),
                reason: "must be a probability in [0.0, 1.0]".to_string(),
            });
        }
        let max_results = request.max_results.clamp(1, RULE_SEARCH_MAX_RESULTS);
        let mut state = self.lock();
        // Rebuild the derived projection on first use or after a mutation.
        if state.rule_index_stale || state.rule_index.is_empty() {
            self.rebuild_rule_index(&mut state);
        }
        // Deterministic arm: every clause must hold for the query document.
        let mut hits: Vec<RuleSearchHit> = state
            .rules
            .values()
            .filter(|rule| crate::skill::rule_matches_query(rule, &request.query))
            .map(|rule| self.rule_search_hit(rule, 1.0))
            .collect();
        // Fuzzy arm: the hybrid arm runs only when the query carries text
        // and an embedder is wired; otherwise it does not run at all (and
        // the mode label says so).
        let text = request
            .query
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let hybrid = if let Some(text) = text {
            if state.rule_index.has_vectors() {
                if let Some(port) = self.embedder.as_deref() {
                    if let Ok(vectors) = port.embed(&self.embedding_profile, &[text.to_string()]) {
                        if let Some(query_vector) = vectors.into_iter().next() {
                            let determined: std::collections::BTreeSet<String> =
                                hits.iter().map(|hit| hit.rule_id.clone()).collect();
                            for rule_id in state.rule_index.rule_ids() {
                                // A full match outranks its own fuzzy arm: the
                                // rule appears once, at the full-match score.
                                if determined.contains(&rule_id) {
                                    continue;
                                }
                                let Some(entry) = state.rule_index.get(&rule_id) else {
                                    continue;
                                };
                                let Some(vector) = entry.vector() else {
                                    continue;
                                };
                                let score = crate::skill::cosine(&query_vector, vector);
                                // W-2.14 (ADR-INT-002): a fuzzy hit is
                                // recalled only at or above the threshold.
                                if score >= threshold {
                                    if let Some(rule) = state.rules.get(&rule_id) {
                                        hits.push(self.rule_search_hit(rule, score));
                                    }
                                }
                            }
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.rule_id.cmp(&right.rule_id))
        });
        hits.truncate(max_results as usize);
        Ok(RuleSearchResult {
            mode: if hybrid { "hybrid" } else { "deterministic" }.to_string(),
            hits,
        })
    }

    /// Build one `rule_search` hit: the provenance (the rule id, the
    /// compiled version and the matched conditions) plus the score.
    fn rule_search_hit(&self, rule: &crate::skill::Rule, score: f64) -> RuleSearchHit {
        RuleSearchHit {
            rule_id: rule.rule_id.clone(),
            version: rule.version,
            score,
            matched_conditions: rule
                .clauses
                .iter()
                .map(|clause| RuleCondition {
                    field: clause.field.as_str().to_string(),
                    op: clause.op.as_str().to_string(),
                    value: clause.value.clone(),
                })
                .collect(),
        }
    }

    /// Rules whose clauses all hold for a record, with their action tokens.
    ///
    /// Recall is on demand (ADR-072): a caller asks about a record it already has
    /// rather than every rule being injected into every prompt.
    pub fn rules_matching(
        &self,
        ctx: &RequestContext,
        memory: &Ref,
    ) -> Result<Vec<(String, String)>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let item = self.item(&state, &memory.id)?;
        self.require_item_scope(ctx, item)?;
        let head = item.revisions.head();
        let subject = crate::skill::RuleSubject {
            kind: item.kind.as_str(),
            language: &head_language(item),
            summary: &head.summary,
            content: &head.content,
            id: &item.revisions.id,
            trust: self
                .view(item, DetailLevel::Summary, u32::MAX, false)?
                .trust,
        };
        let mut matches: Vec<(String, String)> = state
            .rules
            .values()
            .filter(|rule| crate::skill::rule_matches(rule, &subject))
            .map(|rule| (rule.rule_id.clone(), rule.action.clone()))
            .collect();
        matches.sort();
        Ok(matches)
    }

    /// Every compiled rule, for a listing surface.
    pub fn rules(&self) -> Vec<crate::skill::Rule> {
        self.lock().rules.values().cloned().collect()
    }

    // -- M9-S14-T8: batch rule evaluation over a result set -------------------

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the batch form of rule matching (the single-record form is the one in use); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Evaluate all compiled rules against a set of records in one pass.
    ///
    /// Returns `(memory_id, matches)` pairs in the same order as the input, so
    /// a caller can attach rule actions to search results without re-locking per
    /// record. Records with no matching rules get an empty vec.
    pub fn rules_matching_batch(
        &self,
        ctx: &RequestContext,
        memory_ids: &[String],
    ) -> Result<RuleMatchesByRecord> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let mut results = Vec::with_capacity(memory_ids.len());
        for id in memory_ids {
            let item = self.item(&state, id)?;
            self.require_item_scope(ctx, item)?;
            let head = item.revisions.head();
            let subject = crate::skill::RuleSubject {
                kind: item.kind.as_str(),
                language: &head_language(item),
                summary: &head.summary,
                content: &head.content,
                id: &item.revisions.id,
                trust: self
                    .view(item, DetailLevel::Summary, u32::MAX, false)?
                    .trust,
            };
            let matches: Vec<(String, String)> = state
                .rules
                .values()
                .filter(|rule| crate::skill::rule_matches(rule, &subject))
                .map(|rule| (rule.rule_id.clone(), rule.action.clone()))
                .collect();
            results.push((id.clone(), matches));
        }
        Ok(results)
    }
}
