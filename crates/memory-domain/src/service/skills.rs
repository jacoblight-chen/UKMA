//! Context compilation and skill/rule artifacts (MAPI-42..45).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::governance::MAX_COMPILE_ITEMS;
use super::*;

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
        let markdown = compiled.render();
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
        if request.body.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "body".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        let digest = crate::skill::skill_digest(&request.body);
        let (skill, created) = match state.skills.get(name) {
            Some(existing)
                if !existing.would_change(
                    &request.description,
                    &request.body,
                    &request.requires,
                ) =>
            {
                (existing.clone(), false)
            }
            Some(existing) => (
                crate::skill::Skill {
                    name: name.to_string(),
                    version: existing.version + 1,
                    description: request.description.clone(),
                    body: request.body.clone(),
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
                    body: request.body.clone(),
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
            now,
        )?;
        let (version, created) = match state.rules.get(&rule.rule_id) {
            Some(existing)
                if existing.expression == rule.expression && existing.action == rule.action =>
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
}
