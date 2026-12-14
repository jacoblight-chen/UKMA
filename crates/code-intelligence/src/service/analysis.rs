//! Repository analysis: submit/run/track jobs, graph status, manifests.

use super::*;

/// Optimistic concurrency token of a job's state. The monotonic
/// `updated_seq` rotates it on every stage transition, so a
/// `cancel_analysis_job` carrying an etag from a stale read is rejected
/// with `ETAG_MISMATCH` (the caller must re-read the job).
pub(crate) fn job_etag(job: &indexing_engine::Job) -> String {
    format!("\"job-{}-v{}\"", job.job_id, job.outcome.updated_seq)
}

impl CodeIntelligenceService {
    /// `code.analyze_repository` ? accept the analysis and run it to completion.
    ///
    /// A gateway with a worker pool calls [`Self::submit_analysis`] and
    /// [`Self::run_analysis`] separately; this convenience method is what the
    /// in-process reference deployment uses.
    pub fn analyze_repository(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
    ) -> CodeResult<JobHandle> {
        let handle = self.submit_analysis(ctx, request)?;
        if handle.stage == Stage::Queued.as_str() {
            self.run_analysis(ctx, &handle.job_id)?;
        }
        let state = self.lock();
        let job = state.jobs.get(&handle.job_id).map_err(map_job_error)?;
        Ok(JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            etag: job_etag(job),
        })
    }

    /// Accept an analysis job without running it (`asynchronous: true` semantics).
    pub fn submit_analysis(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
    ) -> CodeResult<JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        // An alias registered on the source port (for example `@cwd`) is
        // resolved to its concrete revision before validation, so every
        // transport can use the alias.
        let request = AnalyzeRepository {
            revision: self.resolve_revision(&request.revision),
            ..request.clone()
        };
        request.revision.validate()?;
        if !request.asynchronous {
            return Err(CodeError::InvalidArgument {
                field: "asynchronous",
                reason:
                    "code.analyze_repository is asynchronous; pass `asynchronous: true` (§32.2)"
                        .into(),
            });
        }
        if request.parser_profile.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "parser_profile",
                reason: "must be non-empty".into(),
            });
        }
        let snapshot = self.sources.snapshot(&request.revision)?;
        if snapshot.dirty && request.revision.dirty_policy == DirtyPolicy::Reject {
            return Err(CodeError::SourceUnavailable {
                revision: request.revision.commit_sha.clone(),
            });
        }
        self.require_parseable(&snapshot, &request)?;

        let dedup_key = format!(
            "{}|{}|{}|{}|{}|{}",
            ctx.scope.tenant_id,
            ctx.scope.project_id,
            request.revision.repository_id,
            request.revision.commit_sha,
            request.parser_profile,
            options_fingerprint(&request.include_globs, &request.exclude_globs)
        );

        let mut state = self.lock();
        if let Some(existing) = state.dedup.get(&dedup_key).cloned() {
            // Only a job that is still running, or that succeeded, may be joined.
            // A cancelled or failed job must not block a legitimate retry.
            let joinable = state
                .jobs
                .get(&existing)
                .map(|job| !matches!(job.stage, Stage::Cancelled | Stage::Failed | Stage::Stale))
                .unwrap_or(false);
            if joinable {
                self.remember_idempotency(&mut state, ctx, &dedup_key, &existing)?;
                let job = state.jobs.get(&existing).map_err(map_job_error)?;
                return Ok(JobHandle {
                    job_id: job.job_id.clone(),
                    kind: job.kind.clone(),
                    stage: job.stage.as_str().to_string(),
                    etag: job_etag(job),
                });
            }
        }
        self.remember_idempotency(&mut state, ctx, &dedup_key, "")?;

        let sequence = state.next_sequence();
        let job_id = format!("job-code-{sequence}");
        state.jobs.submit(&job_id, "code.analyze_repository");
        state.job_scopes.insert(job_id.clone(), ctx.scope.clone());
        state.dedup.insert(dedup_key.clone(), job_id.clone());
        state.job_requests.insert(job_id.clone(), request.clone());
        self.remember_idempotency(&mut state, ctx, &dedup_key, &job_id)?;
        let job = state.jobs.get(&job_id).map_err(map_job_error)?;
        Ok(JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            etag: job_etag(job),
        })
    }

    /// Drive a queued job to completion. Idempotent: a job past `QUEUED` is
    /// returned as-is, so a cancelled or failed job is never resurrected.
    pub fn run_analysis(&self, ctx: &RequestContext, job_id: &str) -> CodeResult<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let (request, stage) =
            {
                let state = self.lock();
                let scope = state.job_scopes.get(job_id).cloned().ok_or_else(|| {
                    CodeError::JobNotFound {
                        job_id: job_id.to_string(),
                    }
                })?;
                require_same_scope(ctx, &scope)?;
                let job = state.jobs.get(job_id).map_err(map_job_error)?;
                (state.job_requests.get(job_id).cloned(), job.stage)
            };
        let request = request.ok_or_else(|| CodeError::JobNotFound {
            job_id: job_id.to_string(),
        })?;
        if stage != Stage::Queued {
            return self.job_view(ctx, job_id);
        }

        let snapshot = self.sources.snapshot(&request.revision)?;
        let discovered = discover(&snapshot, &request.include_globs, &request.exclude_globs);
        let parseable: Vec<&SourceFile> = discovered
            .iter()
            .filter(|file| {
                file.language()
                    .map(|language| self.parser.support(&language) == SupportLevel::Ported)
                    .unwrap_or(false)
            })
            .copied()
            .collect();

        // S03 (ADR-092): a matching persisted revision is served without
        // re-parsing; a mismatched candidate is a hard failure, never a
        // silent in-memory fallback.
        let restored = if let Some(store) = &self.graph_store {
            self.try_restore(ctx, &request, &parseable, store)?
        } else {
            None
        };
        let (mut index, diagnostics) = match restored {
            Some(index) => {
                let mut state = self.lock();
                advance_to(&mut state, job_id, Stage::Parsing)?;
                state.restored_revisions += 1;
                state.restored_nodes += index.symbols.len() as u64;
                state.restored_edges += index.edges.len() as u64;
                (index, Vec::new())
            }
            None => {
                {
                    let mut state = self.lock();
                    advance_to(&mut state, job_id, Stage::Parsing)?;
                }
                let built = self.build_revision(ctx, &request, &snapshot, &discovered, &parseable);
                match built {
                    Ok(value) => value,
                    Err(error) => {
                        let mut state = self.lock();
                        let _ = state.jobs.fail(job_id, &error.to_string());
                        return Err(error);
                    }
                }
            }
        };

        let (generation, revision_label) = {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Staging)?;
            let sequence = state.next_sequence();
            let key = RevisionKey::new(
                &ctx.scope,
                &request.revision.repository_id,
                &request.revision.commit_sha,
            );
            let generation = key.generation(sequence);
            let label = key.label();
            state
                .job_revisions
                .insert(job_id.to_string(), label.clone());
            (generation, label)
        };
        index.generation = generation.clone();
        index.manifest.graph_generation = generation.clone();
        index.manifest.diagnostics = diagnostics;

        {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Committing)?;
            state.revisions.insert(revision_label, index.clone());
            state.latest.insert(
                repository_latest_key(&ctx.scope, &index.repository_id),
                index.commit_sha.clone(),
            );
            state.generation.publish(&generation);
            // S03 (ADR-092): the revision is canonical; persist it before
            // the job reaches Ready. A fenced writer or a storage failure
            // fails the job, never a silent in-memory-only commit.
            if let Some(store) = &self.graph_store {
                if let Err(error) = self.persist_revision(ctx, &index, store) {
                    let _ = state.jobs.fail(job_id, &error.to_string());
                    return Err(error);
                }
            }
            advance_to(&mut state, job_id, Stage::Ready)?;
        }
        self.job_view(ctx, job_id)
    }

    fn require_parseable(
        &self,
        snapshot: &SourceSnapshot,
        request: &AnalyzeRepository,
    ) -> CodeResult<()> {
        let discovered = discover(snapshot, &request.include_globs, &request.exclude_globs);
        let parseable = discovered.iter().any(|file| {
            file.language()
                .map(|language| self.parser.support(&language) == SupportLevel::Ported)
                .unwrap_or(false)
        });
        if parseable {
            return Ok(());
        }
        let mut languages: Vec<String> = discovered
            .iter()
            .filter_map(|file| file.language())
            .collect();
        languages.sort();
        languages.dedup();
        Err(CodeError::CapabilityUnavailable {
            language: if languages.is_empty() {
                "unknown (no recognized source file in the revision)".to_string()
            } else {
                languages.join(",")
            },
        })
    }

    fn remember_idempotency(
        &self,
        state: &mut ServiceState,
        ctx: &RequestContext,
        fingerprint: &str,
        job_id: &str,
    ) -> CodeResult<()> {
        let Some(key) = &ctx.idempotency_key else {
            return Ok(());
        };
        match state.idempotency.get(key) {
            Some((stored, existing)) if stored == fingerprint => {
                if existing.is_empty() && !job_id.is_empty() {
                    state
                        .idempotency
                        .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                }
                Ok(())
            }
            Some(_) => Err(CodeError::IdempotencyConflict { key: key.clone() }),
            None => {
                state
                    .idempotency
                    .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                Ok(())
            }
        }
    }

    fn build_revision(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
        _snapshot: &SourceSnapshot,
        discovered: &[&SourceFile],
        parseable: &[&SourceFile],
    ) -> CodeResult<(RevisionIndex, Vec<CodeDiagnostic>)> {
        let mut symbols: BTreeMap<String, Symbol> = BTreeMap::new();
        let mut edges: Vec<CodeEdge> = Vec::new();
        let mut sources: BTreeMap<String, String> = BTreeMap::new();
        let mut diagnostics: Vec<CodeDiagnostic> = Vec::new();
        let mut skipped = 0u64;

        for file in discovered {
            let Some(language) = file.language() else {
                skipped += 1;
                diagnostics.push(CodeDiagnostic {
                    severity: crate::DiagnosticSeverity::Info,
                    code: "CAPABILITY_UNAVAILABLE".to_string(),
                    message: format!("{}: no language for this extension", file.path),
                });
                continue;
            };
            if !parseable
                .iter()
                .any(|candidate| candidate.path == file.path)
            {
                skipped += 1;
                diagnostics.push(CodeDiagnostic {
                    severity: crate::DiagnosticSeverity::Warning,
                    code: "CAPABILITY_UNAVAILABLE".to_string(),
                    message: format!("{}: no ported grammar for {}", file.path, language),
                });
                continue;
            }
            // W-3.11: worker recycling — if the budget says a recycle is due,
            // recycle the worker before parsing this file.
            {
                let mut budget = self.parse_budget.lock().expect("parse budget poisoned");
                if budget.should_recycle() {
                    budget.record_recycle();
                }
            }
            // W-3.11: per-file parse timeout + cost budget. Measure the elapsed
            // time and estimate the cost (the symbol count of a successful
            // parse; a failed parse produced no symbols).
            let start = std::time::Instant::now();
            let parse_result = self.parser.parse(&file.path, &language, &file.content);
            let elapsed_ms = start.elapsed().as_millis() as u64;
            let cost = match &parse_result {
                Ok(parsed) => parsed.symbols.len() as u64,
                Err(_) => 0,
            };
            let decision = self
                .parse_budget
                .lock()
                .expect("parse budget poisoned")
                .observe_parse(elapsed_ms, cost);
            // W-3.11: per-file transparent fallback — a parse failure, or a file
            // that trips the timeout / cost budget, is skipped for *that file
            // only*: the batch continues (it is not a whole-batch failure). A
            // batch in which no symbol could be extracted at all still fails,
            // so the index is never silently empty.
            if parse_result.is_err() || decision.fallback {
                let code = if parse_result.is_err() {
                    "PARSE_FAILED"
                } else if decision.state == ParseBudgetState::TimeoutFallback {
                    "PARSE_TIMEOUT"
                } else {
                    "PARSE_BUDGET"
                };
                skipped += 1;
                diagnostics.push(CodeDiagnostic {
                    severity: crate::DiagnosticSeverity::Warning,
                    code: code.to_string(),
                    message: format!("{}: per-file parse fallback ({code})", file.path),
                });
                continue;
            }
            let parsed = parse_result.expect("checked for Err above");
            diagnostics.extend(parsed.diagnostics.iter().cloned());
            sources.insert(file.path.clone(), file.content.clone());
            index_parsed(&request.revision, &parsed, &mut symbols, &mut edges);
        }

        if symbols.is_empty() {
            return Err(CodeError::SourceParseFailed {
                message: "no symbol could be extracted from the revision".to_string(),
            });
        }
        let unresolved = edges
            .iter()
            .filter(|edge| edge.resolution == EdgeResolution::Unresolved)
            .count();
        if unresolved > 0 {
            diagnostics.push(CodeDiagnostic {
                severity: crate::DiagnosticSeverity::Info,
                code: "UNRESOLVED_REFERENCE".to_string(),
                message: format!("{unresolved} reference(s) could not be resolved"),
            });
        }
        let manifest = CodeAnalysisManifest {
            repository_id: request.revision.repository_id.clone(),
            commit_sha: request.revision.commit_sha.clone(),
            parser_profile: request.parser_profile.clone(),
            indexed_files: sources.len() as u64,
            skipped_files: skipped,
            diagnostics: Vec::new(),
            graph_generation: String::new(),
        };
        let mut index = RevisionIndex {
            scope: ctx.scope.clone(),
            repository_id: request.revision.repository_id.clone(),
            commit_sha: request.revision.commit_sha.clone(),
            generation: String::new(),
            etag: format!("\"etag-{}-{}\"", request.revision.commit_sha, sources.len()),
            stale: false,
            manifest,
            symbols,
            edges,
            incoming: BTreeMap::new(),
            outgoing: BTreeMap::new(),
            sources,
            sorted_symbol_ids: Vec::new(),
        };
        index.rebuild_adjacency();
        Ok((index, diagnostics))
    }

    /// Materialize a revision index on demand from a registered source
    /// snapshot: the read-side counterpart of [`Self::run_analysis`], the
    /// same discover / parse / build / commit sequence without the job
    /// lifecycle. The index is registered under the *requested*
    /// repository id (the source port keys snapshots by commit sha only),
    /// so every repository id the caller binds the revision to works on a
    /// fresh gateway. `None` — the caller reports the revision as not
    /// found — when the source port has no snapshot for the resolved
    /// revision, or when no source file carries a ported grammar; a
    /// parser failure is a hard failure of the read, like an analysis
    /// failure (never a silently empty index).
    pub(crate) fn materialize_revision(
        &self,
        ctx: &RequestContext,
        state: &mut ServiceState,
        repository_id: &str,
        resolved: &str,
    ) -> CodeResult<Option<RevisionIndex>> {
        let repo_revision = RepoRevision {
            repository_id: repository_id.to_string(),
            vcs: "git".to_string(),
            commit_sha: resolved.to_string(),
            tree_sha: None,
            dirty_policy: DirtyPolicy::Snapshot,
        };
        let snapshot = match self.sources.snapshot(&repo_revision) {
            Ok(snapshot) => snapshot,
            // A port without the snapshot: the revision stays unregistered.
            Err(_) => return Ok(None),
        };
        let discovered = discover(&snapshot, &[], &[]);
        let parseable: Vec<&SourceFile> = discovered
            .iter()
            .filter(|file| {
                file.language()
                    .map(|language| self.parser.support(&language) == SupportLevel::Ported)
                    .unwrap_or(false)
            })
            .copied()
            .collect();
        if parseable.is_empty() {
            return Ok(None);
        }
        let request = AnalyzeRepository {
            revision: repo_revision,
            parser_profile: "default".to_string(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            asynchronous: true,
        };
        let (mut index, diagnostics) =
            self.build_revision(ctx, &request, &snapshot, &discovered, &parseable)?;
        let key = RevisionKey::new(&ctx.scope, repository_id, resolved);
        let generation = key.generation(state.next_sequence());
        index.generation = generation.clone();
        index.manifest.graph_generation = generation.clone();
        index.manifest.diagnostics = diagnostics;
        state.revisions.insert(key.label(), index.clone());
        state.latest.insert(
            repository_latest_key(&ctx.scope, &index.repository_id),
            index.commit_sha.clone(),
        );
        state.generation.publish(&generation);
        Ok(Some(index))
    }

    // -- S03 (ADR-092): the persistent shared code graph ----------------------

    /// Serve a matching persisted revision without re-parsing.
    ///
    /// A candidate is a hard `GRAPH_RESTORE_INCOMPLETE` failure on a schema
    /// version, fingerprint, or scope mismatch — never a silent in-memory
    /// fallback. A *stale* payload, or a source-set mismatch (only parsed
    /// files are recorded, so a discovery set with unparseable files can
    /// never match) is a deliberate re-parse, not an error.
    fn try_restore(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
        parseable: &[&SourceFile],
        store: &Arc<dyn CodeGraphStore>,
    ) -> CodeResult<Option<RevisionIndex>> {
        let Some(payload) = store.load_revision(
            &ctx.scope,
            &request.revision.repository_id,
            &request.revision.commit_sha,
        )?
        else {
            return Ok(None);
        };
        if payload.schema != PERSISTED_REVISION_SCHEMA {
            return Err(CodeError::GraphRestoreIncomplete {
                reason: format!(
                    "persisted schema {} does not match the supported schema {PERSISTED_REVISION_SCHEMA}",
                    payload.schema
                ),
            });
        }
        if !payload.verify_fingerprint() {
            return Err(CodeError::GraphRestoreIncomplete {
                reason: "persisted fingerprint does not match the payload content".to_string(),
            });
        }
        if payload.scope.tenant_id != ctx.scope.tenant_id
            || payload.scope.project_id != ctx.scope.project_id
        {
            return Err(CodeError::GraphRestoreIncomplete {
                reason: "persisted revision belongs to a different scope".to_string(),
            });
        }
        let parseable_paths: BTreeSet<String> =
            parseable.iter().map(|file| file.path.clone()).collect();
        if payload.stale || !payload.sources.keys().eq(&parseable_paths) {
            // A historical record (stale-not-delete): re-parse and
            // re-persist.
            return Ok(None);
        }
        let mut symbols: BTreeMap<String, Symbol> = BTreeMap::new();
        for symbol in payload.symbols {
            symbols.insert(symbol.id.clone(), symbol);
        }
        let sources = payload.sources.clone();
        let mut index = RevisionIndex {
            scope: ctx.scope.clone(),
            repository_id: request.revision.repository_id.clone(),
            commit_sha: request.revision.commit_sha.clone(),
            generation: payload.generation.clone(),
            etag: format!("\"etag-{}-{}\"", request.revision.commit_sha, sources.len()),
            stale: false,
            manifest: payload.manifest.clone(),
            symbols,
            edges: payload.edges.clone(),
            incoming: BTreeMap::new(),
            outgoing: BTreeMap::new(),
            sources,
            sorted_symbol_ids: Vec::new(),
        };
        index.rebuild_adjacency();
        Ok(Some(index))
    }

    /// Persist a committed revision to the shared graph.
    ///
    /// The writer lease is claimed per scope (monotonic token); the save
    /// is create-or-replace under the current lease (the CAS gate serves
    /// external writers); the outbox append plus ack are idempotent, so a
    /// `kill -9` between them replays the same payload (at-least-once).
    fn persist_revision(
        &self,
        ctx: &RequestContext,
        index: &RevisionIndex,
        store: &Arc<dyn CodeGraphStore>,
    ) -> CodeResult<()> {
        let files: Vec<(String, String, String)> = index
            .sources
            .iter()
            .map(|(path, content)| {
                let language = SourceFile::new(path, content)
                    .language()
                    .unwrap_or_else(|| "unknown".to_string());
                (path.clone(), language, content.clone())
            })
            .collect();
        let context = crate::synthesis::SynthesisContext {
            symbols: &index.symbols,
            files: &files,
        };
        let synthesis = crate::synthesis::run(
            &crate::synthesis::default_synthesizers(),
            &context,
            std::time::Duration::from_millis(self.synthesis_budget_ms),
        );
        let payload = PersistedCodeRevision {
            schema: PERSISTED_REVISION_SCHEMA,
            scope: ctx.scope.clone(),
            repository_id: index.repository_id.clone(),
            revision_id: index.commit_sha.clone(),
            generation: index.generation.clone(),
            fingerprint: String::new(),
            stale: false,
            manifest: index.manifest.clone(),
            symbols: index.symbols.values().cloned().collect(),
            edges: index.edges.clone(),
            routes: self.routes_of(index),
            synthesized: synthesis.edges,
            synthesis_elapsed_ms: synthesis.elapsed_ms,
            synthesis_deferred: synthesis.deferred,
            sources: index.sources.clone(),
        }
        .with_fingerprint();
        let lease = store.claim_writer(&ctx.scope, "ukma-analyze")?;
        store.save_revision(&ctx.scope, &lease, &payload, None)?;
        store.outbox_append(&ctx.scope, &payload)?;
        store.outbox_ack(&ctx.scope, &payload.revision_id)?;
        Ok(())
    }

    /// The framework route bindings of a revision's sources: the same
    /// extraction `code.list_routes` runs, unfiltered.
    fn routes_of(&self, index: &RevisionIndex) -> Vec<RouteBinding> {
        let mut drafts: Vec<crate::frameworks::RouteDraft> = Vec::new();
        for (path, content) in &index.sources {
            if let Some(language) = SourceFile::new(path, content).language() {
                if let Some(framework) =
                    crate::frameworks::detect_framework(&language, path, content)
                {
                    drafts.extend(crate::frameworks::extract_route_drafts(
                        path, &language, content, framework,
                    ));
                }
            }
            drafts.extend(crate::frameworks::extract_navigation_drafts(path, content));
        }
        drafts
            .into_iter()
            .map(|draft| {
                crate::frameworks::resolve(draft, &|name| {
                    index
                        .symbols
                        .values()
                        .find(|symbol| symbol.name == name)
                        .map(|symbol| symbol.id.clone())
                })
            })
            .collect()
    }

    // -- CAPI-35 ------------------------------------------------------------

    /// `code.graph_status` (CAPI-35, S03, ADR-092): the shared graph's
    /// state. Without a store the capability is honestly unavailable
    /// (`CAPABILITY_UNAVAILABLE`), never a fake zero.
    pub fn graph_status(
        &self,
        ctx: &RequestContext,
        request: &GraphStatusQuery,
    ) -> CodeResult<GraphStatusView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let store = self
            .graph_store
            .as_ref()
            .ok_or_else(|| CodeError::CapabilityUnavailable {
                language: "no code graph store is wired in this build".to_string(),
            })?;
        let (in_memory, counters) = {
            let state = self.lock();
            let in_memory = if let Some(repository) = &request.repository_id {
                state
                    .revisions
                    .values()
                    .filter(|index| &index.repository_id == repository)
                    .count() as u64
            } else {
                state.revisions.len() as u64
            };
            (
                in_memory,
                (
                    state.restored_revisions,
                    state.restored_nodes,
                    state.restored_edges,
                ),
            )
        };
        let persisted = store.revision_count(&ctx.scope, request.repository_id.as_deref())?;
        let outbox_pending = store.outbox_pending(&ctx.scope)?.len() as u64;
        Ok(GraphStatusView {
            repository_id: request.repository_id.clone(),
            backend: store.backend().to_string(),
            persisted_revisions: persisted,
            in_memory_revisions: in_memory,
            pending_restore: persisted.saturating_sub(in_memory),
            restored_revisions: counters.0,
            restored_nodes: counters.1,
            restored_edges: counters.2,
            outbox_pending,
        })
    }

    // -- CAPI-02 / CAPI-03 ---------------------------------------------------

    /// `code.get_analysis_job`.
    pub fn get_analysis_job(&self, ctx: &RequestContext, request: &GetJob) -> CodeResult<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        self.job_view(ctx, &request.job_id)
    }

    fn job_view(&self, ctx: &RequestContext, job_id: &str) -> CodeResult<JobView> {
        let state = self.lock();
        let job = state.jobs.get(job_id).map_err(map_job_error)?;
        let scope = state
            .job_scopes
            .get(job_id)
            .ok_or_else(|| CodeError::JobNotFound {
                job_id: job_id.to_string(),
            })?;
        require_same_scope(ctx, scope)?;
        let result_ref = if job.outcome.commit == indexing_engine::CommitPhase::Committed {
            state.job_revisions.get(job_id).cloned()
        } else {
            None
        };
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: job.outcome.commit == indexing_engine::CommitPhase::Committed,
            result_ref,
            diagnostics: job.outcome.diagnostics.clone(),
            etag: job_etag(job),
        })
    }

    /// Authoritative manifest of a committed analysis job.
    pub fn analysis_manifest(
        &self,
        ctx: &RequestContext,
        job_id: &str,
    ) -> CodeResult<CodeAnalysisManifest> {
        let view = self.get_analysis_job(
            ctx,
            &GetJob {
                job_id: job_id.to_string(),
            },
        )?;
        let label = view.result_ref.ok_or_else(|| CodeError::IndexNotReady {
            revision: job_id.to_string(),
        })?;
        let state = self.lock();
        let index = state
            .revisions
            .get(&label)
            .ok_or_else(|| CodeError::IndexNotReady {
                revision: label.clone(),
            })?;
        Ok(index.manifest.clone())
    }

    /// `code.cancel_analysis_job`.
    ///
    /// When the caller supplies an `expected_etag` (the registry gates the
    /// operation with `Concurrency::ExpectedEtag`, so every transport
    /// carries one; it reaches the service through the envelope context
    /// or inline in the input), it is compared against the job's current
    /// state token and a stale one is rejected with `ETAG_MISMATCH` —
    /// the job may have advanced since the caller's read. Without an
    /// etag (direct service calls, e.g. unit tests) the check is skipped:
    /// presence is the gate's job, comparison is the service's.
    pub fn cancel_analysis_job(
        &self,
        ctx: &RequestContext,
        request: &CancelJob,
    ) -> CodeResult<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let mut state = self.lock();
        let scope = state
            .job_scopes
            .get(&request.job_id)
            .cloned()
            .ok_or_else(|| CodeError::JobNotFound {
                job_id: request.job_id.clone(),
            })?;
        require_same_scope(ctx, &scope)?;
        let current = job_etag(state.jobs.get(&request.job_id).map_err(map_job_error)?);
        if let Some(expected) = &ctx.expected_etag {
            if expected.as_str() != current {
                return Err(CodeError::EtagMismatch {
                    expected: expected.clone(),
                    actual: current,
                });
            }
        }
        let job = state
            .jobs
            .cancel(&request.job_id, &request.reason)
            .map_err(map_job_error)?;
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: false,
            result_ref: None,
            diagnostics: job.outcome.diagnostics.clone(),
            etag: job_etag(&job),
        })
    }

    // -- CAPI-04 -------------------------------------------------------------
}
#[cfg(test)]
mod s03_tests {
    use super::*;
    use crate::persistence::{InMemoryCodeGraphStore, PERSISTED_REVISION_SCHEMA};
    use crate::UnportedParser;
    use ukma_contracts::{Consistency, RequestContext};

    fn ctx(scope: ScopeRef, scopes: Vec<String>) -> RequestContext {
        RequestContext {
            request_id: "req-s03".into(),
            trace_id: "trace-s03".into(),
            scope,
            principal_id: "tester".into(),
            scopes,
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn self_scope(tenant: &str) -> ScopeRef {
        ScopeRef {
            tenant_id: tenant.into(),
            project_id: "project-s03".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn request() -> AnalyzeRepository {
        AnalyzeRepository {
            revision: RepoRevision::git("repo-1", "cafe1234"),
            parser_profile: "default".into(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            asynchronous: true,
        }
    }

    fn minimal_payload(scope: ScopeRef) -> crate::persistence::PersistedCodeRevision {
        crate::persistence::PersistedCodeRevision {
            schema: PERSISTED_REVISION_SCHEMA,
            scope,
            repository_id: "repo-1".to_string(),
            revision_id: "cafe1234".to_string(),
            generation: "gen-test".to_string(),
            fingerprint: String::new(),
            stale: false,
            manifest: CodeAnalysisManifest {
                repository_id: "repo-1".to_string(),
                commit_sha: "cafe1234".to_string(),
                parser_profile: "default".to_string(),
                indexed_files: 1,
                skipped_files: 0,
                diagnostics: Vec::new(),
                graph_generation: "gen-test".to_string(),
            },
            symbols: Vec::new(),
            edges: Vec::new(),
            routes: Vec::new(),
            synthesized: Vec::new(),
            synthesis_elapsed_ms: 0,
            synthesis_deferred: 0,
            sources: BTreeMap::new(),
        }
        .with_fingerprint()
    }

    /// Service carrying the store (the test keeps the other Arc).
    /// A fresh store as the port.
    fn port() -> Arc<dyn CodeGraphStore> {
        Arc::new(InMemoryCodeGraphStore::new())
    }

    /// Service carrying the store (the test keeps the other Arc).
    fn service_with(store: &Arc<dyn CodeGraphStore>) -> CodeIntelligenceService {
        CodeIntelligenceService::new(
            Arc::new(UnportedParser::new()),
            Arc::new(InMemorySources::new()),
        )
        .with_graph_store(Arc::clone(store))
    }

    /// Seed the store and return it as the port the service carries.
    fn seeded(store: Arc<dyn CodeGraphStore>) -> Arc<dyn CodeGraphStore> {
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload
            .sources
            .insert("src/lib.rs".to_string(), "fn alpha() {}\n".to_string());
        let payload = payload.with_fingerprint();
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        store
    }

    fn parseable() -> SourceFile {
        SourceFile::new("src/lib.rs", "fn alpha() {}\n")
    }

    /// The happy path: a matching candidate (schema + fingerprint + scope +
    /// source set) restores without re-parsing.
    #[test]
    fn a_matching_candidate_restores_without_reparse() {
        let store = seeded(port());
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let restored = service
            .try_restore(
                &ctx(scope.clone(), vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect("no hard failure")
            .expect("a matching candidate restores");
        assert_eq!(restored.commit_sha, "cafe1234");
        assert_eq!(restored.sources.len(), 1);
    }

    /// An absent candidate is a re-parse, not an error.
    #[test]
    fn an_absent_candidate_is_a_reparse() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let restored = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect("no hard failure");
        assert!(restored.is_none(), "absent means re-parse");
    }

    /// A schema-version mismatch is a hard failure (never a fallback).
    #[test]
    fn a_schema_mismatch_is_a_hard_restore_failure() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload.schema = PERSISTED_REVISION_SCHEMA + 1;
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let error = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect_err("a schema mismatch hard-fails");
        assert!(
            matches!(error, CodeError::GraphRestoreIncomplete { .. }),
            "schema mismatch: {error:?}"
        );
    }

    /// A fingerprint mismatch is a hard failure (never a fallback).
    #[test]
    fn a_fingerprint_mismatch_is_a_hard_restore_failure() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let payload = minimal_payload(scope.clone());
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        // Corrupt the stored content in place: change a field without
        // recomputing the fingerprint, then replace the stored payload
        // (create-or-replace). The stored fingerprint is now stale.
        let loaded = store
            .load_revision(&scope, "repo-1", "cafe1234")
            .expect("load")
            .expect("present");
        let mut corrupted = loaded;
        corrupted
            .sources
            .insert("src/lib.rs".to_string(), "fn alpha() {}\n".to_string());
        store
            .save_revision(&scope, &lease, &corrupted, None)
            .expect("corrupted content replaces");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let error = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect_err("a fingerprint mismatch hard-fails");
        assert!(
            matches!(error, CodeError::GraphRestoreIncomplete { .. }),
            "fingerprint mismatch: {error:?}"
        );
    }

    /// A scope mismatch is a hard failure.
    #[test]
    fn a_scope_mismatch_is_a_hard_restore_failure() {
        let store = port();
        let service = service_with(&store);
        // The payload's scope field names another tenant, but the row is
        // stored under the requesting scope's key, so it is found on load
        // and refused on the scope check.
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(self_scope("tenant-other"));
        payload
            .sources
            .insert("src/lib.rs".to_string(), "fn alpha() {}\n".to_string());
        let payload = payload.with_fingerprint();
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let error = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect_err("a scope mismatch hard-fails");
        assert!(
            matches!(error, CodeError::GraphRestoreIncomplete { .. }),
            "scope mismatch: {error:?}"
        );
    }

    /// A stale payload is a re-parse (stale-not-delete), not an error.
    #[test]
    fn a_stale_payload_is_a_reparse_not_an_error() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload
            .sources
            .insert("src/lib.rs".to_string(), "fn alpha() {}\n".to_string());
        payload.stale = true;
        let payload = payload.with_fingerprint();
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let restored = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect("a stale payload is not an error");
        assert!(restored.is_none(), "stale means re-parse");
    }

    /// A source-set mismatch (only parsed files are recorded) is a
    /// deliberate re-parse, not an error.
    #[test]
    fn a_source_set_mismatch_is_a_reparse_not_an_error() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload
            .sources
            .insert("src/other.rs".to_string(), "fn beta() {}\n".to_string());
        let payload = payload.with_fingerprint();
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        let file = parseable();
        let parseable: Vec<&SourceFile> = vec![&file];
        let restored = service
            .try_restore(
                &ctx(scope, vec!["code:index".into()]),
                &request(),
                &parseable,
                &store,
            )
            .expect("a source-set mismatch is not an error");
        assert!(restored.is_none(), "a mismatched source set means re-parse");
    }

    /// Without a store, the status is honestly unavailable.
    #[test]
    fn graph_status_without_a_store_is_capability_unavailable() {
        let service = CodeIntelligenceService::new(
            Arc::new(UnportedParser::new()),
            Arc::new(InMemorySources::new()),
        );
        let scope = self_scope("tenant-s03");
        let error = service
            .graph_status(
                &ctx(scope, vec!["code:read".into()]),
                &GraphStatusQuery::default(),
            )
            .expect_err("no store: unavailable");
        assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
    }

    /// A caller without `code:read` is refused (authorization).
    #[test]
    fn graph_status_without_the_read_scope_is_refused() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let error = service
            .graph_status(
                &ctx(scope, vec!["code:index".into()]),
                &GraphStatusQuery::default(),
            )
            .expect_err("refused");
        assert_eq!(error.code(), "FORBIDDEN");
    }

    /// The status reports the backend and a consistent zero state.
    #[test]
    fn graph_status_reports_the_backend_and_zero_state() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let view = service
            .graph_status(
                &ctx(scope, vec!["code:read".into()]),
                &GraphStatusQuery::default(),
            )
            .expect("status");
        assert_eq!(view.backend, "memory");
        assert_eq!(view.persisted_revisions, 0);
        assert_eq!(view.in_memory_revisions, 0);
        assert_eq!(view.pending_restore, 0);
        assert_eq!(view.outbox_pending, 0);
    }
}
