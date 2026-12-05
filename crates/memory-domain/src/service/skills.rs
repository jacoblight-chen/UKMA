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
    /// Deterministic by construction (see [`crate::compile`]): the same store and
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
        Page::of(items, &request.page)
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
