//! Revision comparison and invalidation (stale-not-delete).

use super::*;

impl CodeIntelligenceService {
    /// `code.compare_revisions`.
    pub fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &CodeRevisionDiff,
    ) -> CodeResult<Page<CodeChange>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(
            ctx,
            &mut state,
            &request.repository_id,
            &request.from_revision,
        )?;
        self.ensure_revision(
            ctx,
            &mut state,
            &request.repository_id,
            &request.to_revision,
        )?;
        let from = self.index_for(ctx, &state, &request.repository_id, &request.from_revision)?;
        let to = self.index_for(ctx, &state, &request.repository_id, &request.to_revision)?;

        let key_of = |symbol: &Symbol| -> (String, String, String) {
            (
                path_of(&symbol.definition).to_string(),
                symbol.qualified_name.clone(),
                format!("{:?}", symbol.kind),
            )
        };
        let from_symbols: BTreeMap<(String, String, String), &Symbol> = from
            .symbols
            .values()
            .map(|symbol| (key_of(symbol), symbol))
            .collect();
        let to_symbols: BTreeMap<(String, String, String), &Symbol> = to
            .symbols
            .values()
            .map(|symbol| (key_of(symbol), symbol))
            .collect();

        let mut changes: Vec<CodeChange> = Vec::new();
        for (key, old) in &from_symbols {
            match to_symbols.get(key) {
                None => changes.push(CodeChange {
                    change_kind: ChangeKind::Removed,
                    old_symbol: Some((*old).clone()),
                    new_symbol: None,
                    evidence_ids: old.evidence_ids.clone(),
                }),
                Some(new) => {
                    if old.signature != new.signature || old.definition != new.definition {
                        changes.push(CodeChange {
                            change_kind: ChangeKind::Modified,
                            old_symbol: Some((*old).clone()),
                            new_symbol: Some((*new).clone()),
                            evidence_ids: new.evidence_ids.clone(),
                        });
                    }
                }
            }
        }
        for (key, new) in &to_symbols {
            if !from_symbols.contains_key(key) {
                changes.push(CodeChange {
                    change_kind: ChangeKind::Added,
                    old_symbol: None,
                    new_symbol: Some((*new).clone()),
                    evidence_ids: new.evidence_ids.clone(),
                });
            }
        }
        changes.sort_by(|left, right| {
            let left_old = left.old_symbol.as_ref().or(left.new_symbol.as_ref());
            let right_old = right.old_symbol.as_ref().or(right.new_symbol.as_ref());
            match (left_old, right_old) {
                (Some(a), Some(b)) => (
                    path_of(&a.definition),
                    &a.qualified_name,
                    left.change_kind as u8,
                )
                    .cmp(&(
                        path_of(&b.definition),
                        &b.qualified_name,
                        right.change_kind as u8,
                    )),
                _ => std::cmp::Ordering::Equal,
            }
        });
        build_page(changes, &request.page)
    }

    // -- CAPI-13 -------------------------------------------------------------

    /// `code.invalidate_revision` — mark a revision stale without deleting the
    /// historical content (§32.2, §32.3).
    pub fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateCodeRevision,
    ) -> CodeResult<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX_ADMIN)?;
        let label = {
            let state = self.lock();
            // deliberately no freshness gate: re-invalidating a stale revision
            // must report `changed: false` instead of failing
            let index = lookup_index(ctx, &state, &request.repository_id, &request.revision)?;
            RevisionKey::new(&index.scope, &index.repository_id, &index.commit_sha).label()
        };
        let mut state = self.lock();
        let index =
            state
                .revisions
                .get_mut(&label)
                .ok_or_else(|| CodeError::SourceUnavailable {
                    revision: request.revision.clone(),
                })?;
        if index.etag != request.expected_etag {
            return Err(CodeError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: index.etag.clone(),
            });
        }
        let changed = !index.stale;
        index.stale = true;
        // The historical content stays; only the freshness marker and the etag
        // move, so a later re-analysis can supersede this revision.
        let next_etag = format!("\"stale-{}\"", index.generation);
        index.etag = next_etag.clone();
        let mut events = Vec::new();
        if changed {
            events.push("code.revision.stale".to_string());
        }
        let generation = index.generation.clone();
        let repository_id = request.repository_id.clone();
        drop(state);
        // RM-E1: the receipt already named `code.revision.stale` when the state
        // actually changed; the event now also travels on the durable outbox
        // (closed payload, §40.6 — ids and shape only).
        if changed {
            self.publish(
                &ctx.scope,
                "code.revision.stale",
                &label,
                1,
                serde_json::json!({
                    "repository_id": repository_id,
                    "revision": request.revision,
                    "generation": generation,
                }),
            );
        }
        Ok(ChangeReceipt {
            resource_id: label,
            etag: next_etag,
            changed,
            events,
        })
    }

    // -- internal lookups ----------------------------------------------------

    /// Register a revision index on demand before a read lookup, when the
    /// source port registered a snapshot for the (alias-resolved)
    /// revision: one parse, then served for the life of the process. This
    /// is what lets a fresh gateway built over an indexed tree (the
    /// `--index-cwd` CLI flow) answer reads without a separate
    /// `code.analyze_repository` call — the revision index and the job
    /// registry are per-process, so a second invocation of the tool (a
    /// second GitHub Action step) cannot inherit the first invocation's
    /// analysis; the indexed tree is the only record it can rebuild from.
    /// A source port without the snapshot (the default gateway) reports
    /// the revision as not found, exactly as before.
    pub(crate) fn ensure_revision(
        &self,
        ctx: &RequestContext,
        state: &mut ServiceState,
        repository_id: &str,
        revision: &str,
    ) -> CodeResult<()> {
        let resolved = self.sources.resolve(revision);
        let label = RevisionKey::new(&ctx.scope, repository_id, &resolved).label();
        if state.revisions.contains_key(&label) {
            return Ok(());
        }
        if self
            .materialize_revision(ctx, state, repository_id, &resolved)?
            .is_none()
        {
            return Err(CodeError::NotFound {
                resource: format!("revision {revision} of repository {repository_id}"),
            });
        }
        Ok(())
    }

    pub(crate) fn index_for<'a>(
        &self,
        ctx: &RequestContext,
        state: &'a ServiceState,
        repository_id: &str,
        revision: &str,
    ) -> CodeResult<&'a RevisionIndex> {
        // Aliases (e.g. `@cwd`) resolve at the service layer so every
        // transport (HTTP, CLI, MCP) resolves them identically.
        let resolved = self.sources.resolve(revision);
        let key = RevisionKey::new(&ctx.scope, repository_id, &resolved).label();
        let index = state
            .revisions
            .get(&key)
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("revision {revision} of repository {repository_id}"),
            })?;
        require_same_scope(ctx, &index.scope)?;
        check_fresh(ctx, index)?;
        Ok(index)
    }

    pub(crate) fn index_containing<'a>(
        &self,
        ctx: &RequestContext,
        state: &'a ServiceState,
        symbol_id: &str,
    ) -> CodeResult<&'a RevisionIndex> {
        let mut matches: Vec<&RevisionIndex> = state
            .revisions
            .values()
            .filter(|index| {
                index.scope.tenant_id == ctx.scope.tenant_id
                    && index.scope.project_id == ctx.scope.project_id
                    && index.symbols.contains_key(symbol_id)
            })
            .collect();
        matches.sort_by(|left, right| left.commit_sha.cmp(&right.commit_sha));
        let index = matches.pop().ok_or_else(|| CodeError::NotFound {
            resource: format!("symbol {symbol_id}"),
        })?;
        check_fresh(ctx, index)?;
        Ok(index)
    }
}
