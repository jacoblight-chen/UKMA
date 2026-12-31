//! Directory and file indexing entry points.

use super::*;

impl CodeIntelligenceService {
    /// `code.index_files`: partial indexing — extend a base revision with a
    /// small set of files, content-addressed into a new dirty revision
    /// (synchronous; the in-memory adapter makes no durability claim).
    pub fn index_files(
        &self,
        ctx: &RequestContext,
        request: &IndexFiles,
    ) -> CodeResult<IndexedRevision> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        if request.files.is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "files",
                reason: "must name at least one file".into(),
            });
        }
        if request.parser_profile.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "parser_profile",
                reason: "must be non-empty".into(),
            });
        }
        for file in &request.files {
            validate_file_path(&file.path)?;
        }
        let base = {
            let mut state = self.lock();
            self.ensure_revision(
                ctx,
                &mut state,
                &request.repository_id,
                &request.base_revision,
            )?;
            self.index_for(ctx, &state, &request.repository_id, &request.base_revision)?
                .clone()
        };

        // W-3.11: per-file transparent fallback — a *parse* failure (timeout /
        // cost budget / parser error) is skipped for that file only (the batch
        // continues). An unsupported language is still a request-level hard
        // error (unchanged). A batch in which no file could be parsed still
        // fails, so the index is never silently half-built.
        let mut parsed_files: Vec<(IndexFile, ParsedSource)> = Vec::new();
        let mut skipped = 0u64;
        let mut diagnostics: Vec<CodeDiagnostic> = Vec::new();
        for file in &request.files {
            let snapshot_file = SourceFile::new(&file.path, &file.content);
            let language =
                snapshot_file
                    .language()
                    .ok_or_else(|| CodeError::CapabilityUnavailable {
                        language: format!(
                            "unknown (no recognized source file {path})",
                            path = file.path
                        ),
                    })?;
            if self.parser.support(&language) != SupportLevel::Ported {
                return Err(CodeError::CapabilityUnavailable { language });
            }
            // W-3.11: worker recycling — recycle the worker if the budget says
            // it is due, before parsing this file.
            {
                let mut budget = self.parse_budget.lock().expect("parse budget poisoned");
                if budget.should_recycle() {
                    budget.record_recycle();
                }
            }
            // W-3.11: per-file parse timeout + cost budget.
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
            parsed_files.push((file.clone(), parsed));
        }
        if parsed_files.is_empty() {
            return Err(CodeError::SourceParseFailed {
                message: "no file could be parsed (all files fell back)".to_string(),
            });
        }

        // Content-addressed id: sha256(base id || path/content pairs), hex40.
        let mut hasher = Sha256::new();
        hasher.update(base.commit_sha.as_bytes());
        for (file, _) in &parsed_files {
            hasher.update(file.path.as_bytes());
            hasher.update([0]);
            hasher.update(file.content.as_bytes());
            hasher.update([0]);
        }
        let new_id: String = hasher
            .finalize()
            .iter()
            .take(20)
            .map(|byte| format!("{byte:02x}"))
            .collect();

        let mut index = base;
        index.commit_sha = new_id.clone();

        // Replace the touched files: drop their old symbols and edges.
        for (file, _) in &parsed_files {
            index
                .symbols
                .retain(|_, symbol| path_of(&symbol.definition) != file.path);
            index.edges.retain(|edge| {
                let source_path = index
                    .symbols
                    .get(&edge.source)
                    .map(|s| path_of(&s.definition));
                let target_path = edge
                    .target
                    .as_ref()
                    .and_then(|id| index.symbols.get(id).map(|s| path_of(&s.definition)));
                source_path != Some(file.path.as_str()) && target_path != Some(file.path.as_str())
            });
        }

        let repo_revision = RepoRevision {
            repository_id: request.repository_id.clone(),
            vcs: "git".to_string(),
            commit_sha: new_id.clone(),
            tree_sha: None,
            dirty_policy: DirtyPolicy::Reject,
        };
        for (file, parsed) in &parsed_files {
            index_parsed(&repo_revision, parsed, &mut index.symbols, &mut index.edges);
            index
                .sources
                .insert(file.path.clone(), file.content.clone());
        }
        index.manifest = CodeAnalysisManifest {
            repository_id: request.repository_id.clone(),
            commit_sha: new_id.clone(),
            parser_profile: request.parser_profile.clone(),
            indexed_files: index.sources.len() as u64,
            skipped_files: skipped,
            diagnostics,
            graph_generation: String::new(),
        };
        index.rebuild_adjacency();

        let mut state = self.lock();
        let key = RevisionKey::new(&ctx.scope, &request.repository_id, &new_id);
        let generation = key.generation(state.next_sequence());
        index.generation = generation.clone();
        index.manifest.graph_generation = generation.clone();
        state.revisions.insert(key.label(), index.clone());
        state.latest.insert(
            repository_latest_key(&ctx.scope, &request.repository_id),
            new_id.clone(),
        );
        state.generation.publish(&generation);
        let result = IndexedRevision {
            revision: new_id.clone(),
            base_revision: request.base_revision.clone(),
            indexed_files: request.files.len() as u32,
            total_files: index.sources.len() as u32,
            dirty: true,
        };
        let repository_id = request.repository_id.clone();
        let skipped_total = skipped;
        drop(state);
        // RM-E1: `code.index_files` / `code.index_directory` declare
        // `code.index.partial_committed` — a committed revision that skipped
        // files is exactly the partial case the event names. Closed payload,
        // §40.6 — ids and counts only, never a file's content.
        self.publish(
            &ctx.scope,
            "code.index.partial_committed",
            &result.revision,
            u64::from(result.indexed_files),
            serde_json::json!({
                "repository_id": repository_id,
                "base_revision": result.base_revision,
                "revision": result.revision,
                "indexed_files": result.indexed_files,
                "skipped_files": skipped_total,
            }),
        );
        Ok(result)
    }

    /// `code.index_directory` (CAPI-17): index every file of the base
    /// revision whose path starts with `path_prefix`. The actual indexing
    /// reuses the `index_files` pipeline verbatim.
    pub fn index_directory(
        &self,
        ctx: &RequestContext,
        request: &IndexDirectory,
    ) -> CodeResult<IndexedRevision> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        if request.path_prefix.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "path_prefix",
                reason: "must be non-empty".into(),
            });
        }
        if request.parser_profile.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "parser_profile",
                reason: "must be non-empty".into(),
            });
        }
        let base = {
            let mut state = self.lock();
            self.ensure_revision(
                ctx,
                &mut state,
                &request.repository_id,
                &request.base_revision,
            )?;
            self.index_for(ctx, &state, &request.repository_id, &request.base_revision)?
                .clone()
        };
        let selected: Vec<IndexFile> = base
            .sources
            .iter()
            .filter(|(path, _)| path.starts_with(&request.path_prefix))
            .map(|(path, content)| IndexFile {
                path: path.clone(),
                content: content.clone(),
            })
            .collect();
        if selected.is_empty() {
            return Err(CodeError::NotFound {
                resource: format!(
                    "files under `{}` in revision {}",
                    request.path_prefix, request.base_revision
                ),
            });
        }
        self.index_files(
            ctx,
            &IndexFiles {
                repository_id: request.repository_id.clone(),
                base_revision: request.base_revision.clone(),
                files: selected,
                parser_profile: request.parser_profile.clone(),
            },
        )
    }
}
