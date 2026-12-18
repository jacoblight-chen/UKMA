//! Edit/AI/curated/PR context assembly.

use super::*;

/// `code.get_read_context` (CAPI-40): hard output budget in rendered
/// characters. The request has no token budget (the CAPI-40 closed set
/// has no `CONTEXT_BUDGET_EXCEEDED`), so overflow is `RESOURCE_LIMIT`.
const READ_CONTEXT_MAX_CHARS: usize = 64_000;
/// Per-file symbol list cap.
const READ_CONTEXT_MAX_SYMBOLS: usize = 256;
/// Reference-walk cap (deduped names).
const READ_CONTEXT_MAX_REFS: usize = 128;
/// Import-list cap (deduped).
const READ_CONTEXT_MAX_IMPORTS: usize = 128;

impl CodeIntelligenceService {
    /// `code.get_edit_context`.
    pub fn get_edit_context(
        &self,
        ctx: &RequestContext,
        request: &EditContextQuery,
    ) -> CodeResult<EditContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_tokens == 0 {
            return Err(CodeError::ContextBudgetExceeded {
                required: 1,
                budget: 0,
            });
        }
        if request.target_refs.is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "target_refs",
                reason: "must name at least one symbol".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut blocks: Vec<ContextBlock> = Vec::new();
        let mut omitted_refs: Vec<String> = Vec::new();
        let mut total_tokens = 0u32;

        for symbol_id in &request.target_refs {
            let symbol = index
                .symbols
                .get(symbol_id)
                .ok_or_else(|| CodeError::NotFound {
                    resource: format!("symbol {symbol_id}"),
                })?;
            let path = path_of(&symbol.definition);
            self.authorizer.check_symbol(ctx, symbol)?;
            self.authorizer.check_path(ctx, path)?;
            let content = slice_lines(
                index
                    .sources
                    .get(path)
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );
            let token_count = estimate_tokens(&content);
            if token_count > request.max_tokens {
                if blocks.is_empty() {
                    return Err(CodeError::ContextBudgetExceeded {
                        required: token_count,
                        budget: request.max_tokens,
                    });
                }
                omitted_refs.push(symbol.id.clone());
                continue;
            }
            if total_tokens.saturating_add(token_count) > request.max_tokens {
                omitted_refs.push(symbol.id.clone());
                continue;
            }
            total_tokens += token_count;
            blocks.push(ContextBlock {
                symbol_id: symbol.id.clone(),
                content,
                token_count,
                evidence_ids: symbol.evidence_ids.clone(),
            });
        }

        Ok(EditContextResult {
            blocks,
            total_tokens,
            truncation: !omitted_refs.is_empty(),
            omitted_refs,
        })
    }

    // -- CAPI-12 -------------------------------------------------------------

    /// `code.get_ai_context`: intent-aware context assembly.
    pub fn get_ai_context(
        &self,
        ctx: &RequestContext,
        request: &AiContextQuery,
    ) -> CodeResult<AiContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_tokens == 0 {
            return Err(CodeError::ContextBudgetExceeded {
                required: 1,
                budget: 0,
            });
        }
        if request.target_refs.is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "target_refs",
                reason: "must name at least one symbol".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut sections: Vec<AiContextSection> = Vec::new();
        let mut total = 0u32;
        let mut truncated = false;

        for symbol_id in &request.target_refs {
            let symbol = index
                .symbols
                .get(symbol_id)
                .ok_or_else(|| CodeError::NotFound {
                    resource: format!("symbol {symbol_id}"),
                })?;
            self.authorizer.check_symbol(ctx, symbol)?;
            self.authorizer
                .check_path(ctx, path_of(&symbol.definition))?;
            let body = slice_lines(
                index
                    .sources
                    .get(path_of(&symbol.definition))
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );

            let parts: Vec<(String, String)> = match request.intent {
                ContextIntent::Explain => vec![(
                    "definition".to_string(),
                    format!(
                        "{}{}\n{body}",
                        symbol.name,
                        symbol.signature.clone().unwrap_or_default()
                    ),
                )],
                ContextIntent::Modify => {
                    let callers = incoming_names(index, &symbol.id, CodeEdgeKind::Calls, 3);
                    let refs = incoming_names(index, &symbol.id, CodeEdgeKind::References, 3);
                    vec![
                        (
                            "definition".to_string(),
                            format!(
                                "{}{}\n{body}",
                                symbol.name,
                                symbol.signature.clone().unwrap_or_default()
                            ),
                        ),
                        ("callers".to_string(), join_or("none", &callers)),
                        ("references".to_string(), join_or("none", &refs)),
                    ]
                }
                ContextIntent::Debug => {
                    let callers = incoming_names(index, &symbol.id, CodeEdgeKind::Calls, 3);
                    vec![
                        (
                            "definition".to_string(),
                            format!(
                                "{}{}\n{body}",
                                symbol.name,
                                symbol.signature.clone().unwrap_or_default()
                            ),
                        ),
                        ("callers".to_string(), join_or("none", &callers)),
                        (
                            "debug_hints".to_string(),
                            error_hints_of(&body)
                                .into_iter()
                                .take(5)
                                .collect::<Vec<_>>()
                                .join("; "),
                        ),
                    ]
                }
                ContextIntent::Test => {
                    let tests = related_test_names(index, &symbol.id, 5);
                    let refs = incoming_names(index, &symbol.id, CodeEdgeKind::References, 3);
                    vec![
                        ("tests".to_string(), join_or("no related tests", &tests)),
                        ("references".to_string(), join_or("none", &refs)),
                    ]
                }
            };

            for (section, content) in parts {
                let token_count = estimate_tokens(&content);
                if token_count > request.max_tokens {
                    if sections.is_empty() {
                        return Err(CodeError::ContextBudgetExceeded {
                            required: token_count,
                            budget: request.max_tokens,
                        });
                    }
                    truncated = true;
                    continue;
                }
                if total.saturating_add(token_count) > request.max_tokens {
                    truncated = true;
                    continue;
                }
                total += token_count;
                sections.push(AiContextSection {
                    section,
                    content,
                    token_count,
                });
            }
        }

        Ok(AiContextResult {
            intent: request.intent,
            sections,
            token_total: total,
            truncated,
        })
    }

    /// `code.get_curated_context`: hybrid (keyword + static-semantic) search
    /// over the symbol corpus for a natural-language query.
    pub fn get_curated_context(
        &self,
        ctx: &RequestContext,
        request: &CuratedContextQuery,
    ) -> CodeResult<CuratedContext> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 || request.max_results > 25 {
            return Err(CodeError::InvalidArgument {
                field: "max_results",
                reason: "must be in 1..=25".into(),
            });
        }
        if request.query.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "query",
                reason: "must be non-empty".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let policy = self.search_policy;
        let mut corpus: Vec<Vec<String>> = Vec::new();
        let mut order: Vec<String> = Vec::new();
        for symbol in index.symbols_in_path_order() {
            if self.authorizer.check_symbol(ctx, symbol).is_err() {
                continue;
            }
            let mut text = format!(
                "{} {} {}",
                symbol.name,
                symbol.qualified_name,
                symbol.signature.clone().unwrap_or_default()
            );
            if policy.full_body {
                // Pull the body from the indexed source via the definition
                // span (CodeGraph `--full-body-embedding`).
                let body = slice_lines(
                    index
                        .sources
                        .get(path_of(&symbol.definition))
                        .map(String::as_str)
                        .unwrap_or_default(),
                    symbol.definition.line_start,
                    symbol.definition.line_end,
                );
                if !body.is_empty() {
                    // Bound the full body to `FULL_BODY_MAX_CHARS` (W-3.17,
                    // ~40–50 lines); short bodies are returned unchanged.
                    text.push(' ');
                    text.push_str(embedding_engine::bound_full_body(&body));
                }
            }
            corpus.push(crate::search::tokenize_with(&text, policy));
            order.push(symbol.id.clone());
        }
        let hybrid = crate::search::HybridIndex::build_with_embedder(
            &corpus,
            policy,
            self.embedder.clone(),
            self.backend_mode,
        );
        let ranked = hybrid.rank_with(&request.query, policy);

        let mut matches: Vec<CuratedMatch> = Vec::new();
        let mut sections: Vec<String> = Vec::new();
        for (doc_index, score) in ranked.into_iter().take(request.max_results as usize) {
            let symbol = index
                .symbols
                .get(&order[doc_index])
                .expect("corpus order is consistent with the symbol list");
            let snippet = symbol
                .signature
                .clone()
                .unwrap_or_else(|| symbol.qualified_name.clone());
            sections.push(format!(
                "### {} ({})\n{}\n{score:.2}",
                symbol.qualified_name, symbol.language, snippet
            ));
            matches.push(CuratedMatch {
                symbol_id: symbol.id.clone(),
                name: symbol.name.clone(),
                kind: symbol.kind,
                language: symbol.language.clone(),
                score,
                snippet,
            });
        }
        Ok(CuratedContext {
            query: request.query.clone(),
            matches,
            sections,
        })
    }

    /// `code.pr_context`: one-call review — diff + blast radius + test gaps
    /// + complexity, in markdown or structured form.
    pub fn pr_context(
        &self,
        ctx: &RequestContext,
        request: &PrContextQuery,
    ) -> CodeResult<PrContextReport> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        check_bounds(request.max_depth, request.max_nodes)?;
        let mut state = self.lock();
        self.ensure_revision(
            ctx,
            &mut state,
            &request.repository_id,
            &request.base_revision,
        )?;
        self.ensure_revision(
            ctx,
            &mut state,
            &request.repository_id,
            &request.head_revision,
        )?;
        let from = self.index_for(ctx, &state, &request.repository_id, &request.base_revision)?;
        let to = self.index_for(ctx, &state, &request.repository_id, &request.head_revision)?;

        let (changed, signature_changes, body_changes) = symbol_diff_ids(from, to);

        // Blast radius: BFS over incoming edges per changed symbol.
        let mut impacted: Vec<(u32, String)> = Vec::new();
        for symbol_id in &changed {
            if !to.symbols.contains_key(symbol_id) {
                continue;
            }
            let mut depth = 1u32;
            let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            let mut frontier: Vec<String> = Vec::new();
            if let Some(positions) = to.incoming.get(symbol_id) {
                for position in positions {
                    if matches!(
                        to.edges[*position].kind,
                        CodeEdgeKind::Calls
                            | CodeEdgeKind::References
                            | CodeEdgeKind::DependsOn
                            | CodeEdgeKind::Implements
                    ) {
                        frontier.push(to.edges[*position].source.clone());
                    }
                }
            }
            while depth <= request.max_depth && !frontier.is_empty() {
                let mut next: Vec<String> = Vec::new();
                for current in &frontier {
                    if seen.insert(current.clone()) && impacted.len() < request.max_nodes as usize {
                        impacted.push((depth, current.clone()));
                    }
                    if let Some(positions) = to.incoming.get(current) {
                        for position in positions {
                            if matches!(
                                to.edges[*position].kind,
                                CodeEdgeKind::Calls
                                    | CodeEdgeKind::References
                                    | CodeEdgeKind::DependsOn
                                    | CodeEdgeKind::Implements
                            ) {
                                next.push(to.edges[*position].source.clone());
                            }
                        }
                    }
                }
                frontier = next;
                depth += 1;
            }
        }
        impacted.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
        let impacted_ids: Vec<String> = impacted.iter().map(|(_, id)| id.clone()).collect();

        // Test gaps: changed symbols without a related test candidate.
        let mut test_gaps: Vec<String> = Vec::new();
        for symbol_id in &changed {
            let target = to.symbols.get(symbol_id).cloned();
            let Some(target) = target else {
                test_gaps.push(symbol_id.clone());
                continue;
            };
            let target_name = target.name.to_ascii_lowercase();
            let mut covered = false;
            for test in to.symbols.values().filter(|s| looks_like_test(s)) {
                if test.name.to_ascii_lowercase().contains(&target_name)
                    || test
                        .qualified_name
                        .to_ascii_lowercase()
                        .contains(&target_name)
                    || path_of(&test.definition) == path_of(&target.definition)
                {
                    covered = true;
                    break;
                }
            }
            if !covered {
                test_gaps.push(symbol_id.clone());
            }
        }

        // Complexity of the changed functions (in the head revision).
        let mut complexity: Vec<ComplexityReport> = Vec::new();
        for symbol_id in &changed {
            if let Some(symbol) = to.symbols.get(symbol_id) {
                if matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) {
                    let body = slice_lines(
                        to.sources
                            .get(path_of(&symbol.definition))
                            .map(String::as_str)
                            .unwrap_or_default(),
                        symbol.definition.line_start,
                        symbol.definition.line_end,
                    );
                    complexity.push(complexity_report(symbol, &body));
                }
            }
        }

        let summary = if request.format == PrContextFormat::Markdown {
            render_pr_markdown(
                &request.base_revision,
                &request.head_revision,
                &changed,
                &impacted_ids,
                &test_gaps,
                &signature_changes,
            )
        } else {
            String::new()
        };

        Ok(PrContextReport {
            summary,
            changed: changed.clone(),
            impacted: impacted_ids,
            test_gaps,
            complexity,
            signature_changes,
            body_changes,
        })
    }

    // -- CAPI-40 (P3 wire shape W-1.2; knowledge-unification 4.2) ---------

    /// `code.get_read_context`: the `codegraph_explore` parity — verbatim
    /// source with line numbers, a bounded reference walk, and session
    /// dedup. Unlike `get_edit_context` there is no token budget in the
    /// request: the output is hard-capped and overflows are a
    /// `RESOURCE_LIMIT` (the CAPI-40 closed set has no
    /// `CONTEXT_BUDGET_EXCEEDED`, and no `NOT_FOUND`: a path or symbol
    /// that is not in the indexed revision yields an honest empty block).
    pub fn get_read_context(
        &self,
        ctx: &RequestContext,
        request: &GetReadContextQuery,
    ) -> CodeResult<ReadContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        // The CAPI-40 closed set has no INVALID_ARGUMENT: an out-of-band
        // depth is clamped, never refused.
        let depth = request.context_depth.unwrap_or(1).clamp(1, 3);
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        // Session dedup (knowledge-unification 4.2): the same principal
        // re-reading the same target in the same revision gets the cached
        // block (checked after the freshness check, so a stale revision
        // still refuses).
        let dedup_key = format!(
            "read-context|{}|{}|{}|{}|{}|{}|{}|{}",
            ctx.scope.tenant_id,
            ctx.scope.project_id,
            ctx.principal_id,
            request.repository_id,
            request.revision,
            request.path.as_deref().unwrap_or(""),
            request.symbol.as_deref().unwrap_or(""),
            depth
        );
        if let Some(cached) = state.read_context_cache.get(&dedup_key) {
            return Ok(cached.clone());
        }

        // Resolve the target. The contract has no file-exists
        // precondition, so an absent path is an honest empty block.
        let (file_path, source) = match (&request.path, &request.symbol) {
            (Some(path), _) => match index.sources.get(path) {
                Some(source) => (Some(path.clone()), Some(source.as_str())),
                None => (Some(path.clone()), None),
            },
            (None, Some(symbol)) => {
                let needle = symbol.to_ascii_lowercase();
                let found = index
                    .symbols
                    .values()
                    .find(|item| item.name == symbol.as_str())
                    .or_else(|| {
                        index
                            .symbols
                            .values()
                            .find(|item| item.qualified_name.to_ascii_lowercase().contains(&needle))
                    });
                match found {
                    Some(item) => {
                        let path = path_of(&item.definition).to_string();
                        let source = index.sources.get(&path).map(String::as_str);
                        (Some(path), source)
                    }
                    None => (None, None),
                }
            }
            (None, None) => (None, None),
        };

        let mut symbols: Vec<String> = Vec::new();
        let mut references: Vec<String> = Vec::new();
        let mut imports: Vec<String> = Vec::new();
        let mut context = String::new();

        if let (Some(path), Some(source)) = (&file_path, source) {
            // The file's own symbols, ordered by definition position.
            let mut file_symbols: Vec<&crate::Symbol> = index
                .symbols
                .values()
                .filter(|item| path_of(&item.definition) == path.as_str())
                .collect();
            file_symbols.sort_by(|a, b| {
                a.definition
                    .line_start
                    .cmp(&b.definition.line_start)
                    .then_with(|| a.name.cmp(&b.name))
            });
            symbols = file_symbols
                .iter()
                .map(|item| item.name.clone())
                .take(READ_CONTEXT_MAX_SYMBOLS)
                .collect();

            // A centred symbol is marked, like the codegraph explore
            // output.
            if let Some(wanted) = &request.symbol {
                let centered = file_symbols
                    .iter()
                    .find(|item| item.name == wanted.as_str())
                    .or_else(|| {
                        file_symbols
                            .iter()
                            .find(|item| item.qualified_name == wanted.as_str())
                    });
                if let Some(centered) = centered {
                    context.push_str(&format!(
                        "// center: {} [{}..{}]\n",
                        centered.qualified_name,
                        centered.definition.line_start,
                        centered.definition.line_end
                    ));
                }
            }

            // Verbatim source with line numbers (the codegraph read
            // format), under the hard output budget.
            for (offset, line) in source.lines().enumerate() {
                context.push_str(&format!("{}\t{}\n", offset + 1, line));
                if context.len() > READ_CONTEXT_MAX_CHARS {
                    return Err(CodeError::ResourceLimit {
                        detail: format!(
                            "the rendered context of {path} exceeds the {READ_CONTEXT_MAX_CHARS}-char budget"
                        ),
                    });
                }
            }

            // References: outgoing edges from the file's symbols,
            // depth-limited, deduped and sorted.
            let mut seen: std::collections::BTreeSet<String> =
                file_symbols.iter().map(|item| item.id.clone()).collect();
            let mut frontier = file_symbols.clone();
            for _ in 0..depth {
                let mut next: Vec<&crate::Symbol> = Vec::new();
                for item in &frontier {
                    if let Some(positions) = index.outgoing.get(&item.id) {
                        for position in positions {
                            let edge = &index.edges[*position];
                            if !matches!(
                                edge.kind,
                                crate::CodeEdgeKind::Calls
                                    | crate::CodeEdgeKind::References
                                    | crate::CodeEdgeKind::DependsOn
                                    | crate::CodeEdgeKind::Implements
                            ) {
                                continue;
                            }
                            let Some(target_id) = &edge.target else {
                                continue;
                            };
                            let Some(target) = index.symbols.get(target_id) else {
                                continue;
                            };
                            if seen.insert(target.id.clone()) {
                                references.push(target.name.clone());
                                next.push(target);
                            }
                        }
                    }
                }
                if references.len() >= READ_CONTEXT_MAX_REFS {
                    break;
                }
                frontier = next;
            }
            references.truncate(READ_CONTEXT_MAX_REFS);
            references.sort();
            references.dedup();

            // Imports: import edges from the file's symbols (their
            // import path, falling back to the imported symbol name).
            for item in &file_symbols {
                if let Some(positions) = index.outgoing.get(&item.id) {
                    for position in positions {
                        let edge = &index.edges[*position];
                        if edge.kind != crate::CodeEdgeKind::Imports {
                            continue;
                        }
                        let entry = edge.import_path.clone().unwrap_or_else(|| {
                            edge.target
                                .as_ref()
                                .and_then(|target_id| index.symbols.get(target_id))
                                .map(|target| target.name.clone())
                                .unwrap_or_default()
                        });
                        if !entry.is_empty() {
                            imports.push(entry);
                        }
                    }
                }
            }
            imports.sort();
            imports.dedup();
            imports.truncate(READ_CONTEXT_MAX_IMPORTS);
        } else if request.path.is_none() && request.symbol.is_none() {
            // A bare repository read: one line per indexed file, with its
            // symbol count, in path order.
            for path in index.sources.keys() {
                let count = index
                    .symbols
                    .values()
                    .filter(|item| path_of(&item.definition) == path.as_str())
                    .count();
                context.push_str(&format!("{path} — {count} symbols\n"));
                if context.len() > READ_CONTEXT_MAX_CHARS {
                    return Err(CodeError::ResourceLimit {
                        detail: format!(
                            "the repository overview of {} exceeds the {READ_CONTEXT_MAX_CHARS}-char budget",
                            request.repository_id
                        ),
                    });
                }
            }
        }

        let result = ReadContextResult {
            context,
            file_path,
            symbols,
            references,
            imports,
        };
        // Session dedup: the block is remembered for this session.
        state.read_context_cache.insert(dedup_key, result.clone());
        Ok(result)
    }
}

#[cfg(test)]
mod read_context_tests {
    use super::*;
    use crate::{
        CodeAnalysisManifest, CodeEdge, CodeEdgeKind, CodeLocation, EdgeResolution, Resolution,
        Symbol, SymbolKind, UnportedParser,
    };
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    fn ctx(scope: &ScopeRef, scopes: Vec<String>) -> RequestContext {
        RequestContext {
            request_id: "req-rc".into(),
            trace_id: "trace-rc".into(),
            scope: scope.clone(),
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
            project_id: "project-rc".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn manifest(_scope: &ScopeRef) -> CodeAnalysisManifest {
        CodeAnalysisManifest {
            repository_id: "repo-1".to_string(),
            commit_sha: "cafe1234".to_string(),
            parser_profile: "default".to_string(),
            indexed_files: 4,
            skipped_files: 0,
            diagnostics: Vec::new(),
            graph_generation: "gen-rc".to_string(),
        }
    }

    /// One indexed function symbol at `path` spanning `start`..=`end`.
    fn symbol(id: &str, name: &str, path: &str, start: u32, end: u32) -> Symbol {
        Symbol {
            id: id.to_string(),
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            definition: CodeLocation {
                file_id: path.to_string(),
                revision: "cafe1234".to_string(),
                line_start: start,
                line_end: end,
                qualified_name: None,
            },
            language: "rust".to_string(),
            resolution: Resolution::Resolved,
            signature: Some(format!("fn {name}()")),
            visibility: None,
            evidence_ids: Vec::new(),
        }
    }

    fn edge(source: &str, target: &str, kind: CodeEdgeKind) -> CodeEdge {
        CodeEdge {
            source: source.to_string(),
            target: Some(target.to_string()),
            kind,
            resolution: EdgeResolution::StaticExact,
            confidence: None,
            evidence_ids: Vec::new(),
            import_path: None,
        }
    }

    /// A service with one in-memory revision (four files, five functions,
    /// a `alpha → fetch → net` call chain) seeded directly into
    /// `state.revisions` (the read tests bypass the restore path).
    fn seeded() -> (CodeIntelligenceService, ScopeRef) {
        let service = CodeIntelligenceService::new(
            Arc::new(UnportedParser::new()),
            Arc::new(InMemorySources::new()),
        );
        let scope = self_scope("tenant-rc");
        let mut index = RevisionIndex {
            scope: scope.clone(),
            repository_id: "repo-1".to_string(),
            commit_sha: "cafe1234".to_string(),
            generation: "gen-rc".to_string(),
            etag: "etag-rc".to_string(),
            stale: false,
            manifest: manifest(&scope),
            symbols: std::collections::BTreeMap::new(),
            edges: Vec::new(),
            incoming: std::collections::BTreeMap::new(),
            outgoing: std::collections::BTreeMap::new(),
            sources: std::collections::BTreeMap::new(),
            sorted_symbol_ids: Vec::new(),
        };
        index.symbols.insert(
            "sym-alpha".to_string(),
            symbol("sym-alpha", "alpha", "src/lib.rs", 1, 3),
        );
        index.symbols.insert(
            "sym-helper".to_string(),
            symbol("sym-helper", "helper", "src/lib.rs", 4, 6),
        );
        index.symbols.insert(
            "sym-beta".to_string(),
            symbol("sym-beta", "beta_handler", "src/handlers.rs", 1, 3),
        );
        index.symbols.insert(
            "sym-fetch".to_string(),
            symbol("sym-fetch", "fetch", "src/remote.rs", 1, 3),
        );
        index.symbols.insert(
            "sym-net".to_string(),
            symbol("sym-net", "net", "src/net.rs", 1, 3),
        );
        index.sources.insert(
            "src/lib.rs".to_string(),
            "fn alpha() {\n    fetch()\n}\nfn helper() {\n    alpha()\n}\n".to_string(),
        );
        index.sources.insert(
            "src/handlers.rs".to_string(),
            "fn beta_handler() {\n    alpha()\n}\n".to_string(),
        );
        index.sources.insert(
            "src/remote.rs".to_string(),
            "fn fetch() {\n    net()\n}\n".to_string(),
        );
        index.sources.insert(
            "src/net.rs".to_string(),
            "fn net() {\n    1\n}\n".to_string(),
        );
        index
            .edges
            .push(edge("sym-helper", "sym-alpha", CodeEdgeKind::Calls));
        index
            .edges
            .push(edge("sym-beta", "sym-alpha", CodeEdgeKind::Calls));
        index
            .edges
            .push(edge("sym-alpha", "sym-fetch", CodeEdgeKind::Calls));
        index
            .edges
            .push(edge("sym-fetch", "sym-net", CodeEdgeKind::Calls));
        index.rebuild_adjacency();
        let label = RevisionKey::new(&scope, "repo-1", "cafe1234").label();
        service.lock().revisions.insert(label, index);
        (service, scope)
    }

    fn request(
        path: Option<String>,
        symbol: Option<String>,
        depth: Option<u32>,
    ) -> GetReadContextQuery {
        GetReadContextQuery {
            repository_id: "repo-1".into(),
            revision: "cafe1234".into(),
            path,
            symbol,
            context_depth: depth,
        }
    }

    /// CAPI-40: verbatim source with line numbers, the file's symbols,
    /// and the depth-1 reference walk.
    #[test]
    fn whole_file_context_is_numbered_verbatim_and_bounded() {
        let (service, scope) = seeded();
        let result = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), None, None),
            )
            .expect("the context");
        assert_eq!(result.file_path.as_deref(), Some("src/lib.rs"));
        assert!(
            result.context.starts_with("1\tfn alpha() {\n"),
            "line-numbered: {}",
            result.context
        );
        assert!(result.context.contains("2\t    fetch()"));
        assert_eq!(result.symbols, vec!["alpha", "helper"]);
        assert_eq!(
            result.references,
            vec!["fetch"],
            "depth 1 from the file's symbols"
        );
        assert!(result.imports.is_empty());
    }

    /// CAPI-40: a centred symbol is marked with its definition span.
    #[test]
    fn a_centred_symbol_is_marked_with_its_span() {
        let (service, scope) = seeded();
        let result = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), Some("helper".into()), None),
            )
            .expect("the context");
        assert!(
            result.context.starts_with("// center: helper [4..6]\n"),
            "{}",
            result.context
        );
    }

    /// CAPI-40: a symbol-only request resolves the file through the
    /// symbol index.
    #[test]
    fn symbol_only_resolves_the_file() {
        let (service, scope) = seeded();
        let result = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(None, Some("beta_handler".into()), None),
            )
            .expect("the context");
        assert_eq!(result.file_path.as_deref(), Some("src/handlers.rs"));
        assert_eq!(result.symbols, vec!["beta_handler"]);
        assert_eq!(result.references, vec!["alpha"]);
    }

    /// CAPI-40: a symbol that is not in the index yields an honest empty
    /// block (no NOT_FOUND in the closed set).
    #[test]
    fn an_unknown_symbol_is_an_empty_block_not_a_refusal() {
        let (service, scope) = seeded();
        let result = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(None, Some("no_such".into()), None),
            )
            .expect("the context");
        assert!(result.context.is_empty());
        assert!(result.file_path.is_none());
    }

    /// CAPI-40: a bare repository read is one line per indexed file.
    #[test]
    fn a_bare_repository_read_lists_every_file() {
        let (service, scope) = seeded();
        let result = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(None, None, None),
            )
            .expect("the context");
        assert!(
            result.context.contains("src/lib.rs — 2 symbols"),
            "{}",
            result.context
        );
        assert!(
            result.context.contains("src/net.rs — 1 symbols"),
            "{}",
            result.context
        );
        assert!(result.file_path.is_none());
    }

    /// CAPI-40: the depth clamp — an out-of-band depth is clamped (to 3),
    /// never refused (no INVALID_ARGUMENT in the closed set); the second
    /// level is then reachable.
    #[test]
    fn a_deep_request_walks_the_extra_level() {
        let (service, scope) = seeded();
        let shallow = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), None, Some(1)),
            )
            .expect("shallow");
        assert_eq!(shallow.references, vec!["fetch"]);
        let deep = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), None, Some(99)),
            )
            .expect("clamped, never refused");
        assert_eq!(deep.references, vec!["fetch", "net"], "depth 2 reaches net");
    }

    /// CAPI-40: an over-budget render is RESOURCE_LIMIT (the closed set
    /// has no CONTEXT_BUDGET_EXCEEDED).
    #[test]
    fn an_over_budget_render_is_a_resource_limit() {
        let (service, scope) = seeded();
        {
            let mut state = service.lock();
            let label = RevisionKey::new(&scope, "repo-1", "cafe1234").label();
            let index = state.revisions.get_mut(&label).expect("the revision");
            index
                .sources
                .insert("src/big.rs".to_string(), "line ".repeat(20_000));
        }
        let error = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/big.rs".into()), None, None),
            )
            .expect_err("over budget");
        assert!(
            matches!(error, CodeError::ResourceLimit { .. }),
            "got {error:?}"
        );
    }

    /// CAPI-40 (knowledge-unification 4.2): session dedup — a re-read is
    /// served from the cache (one render per session, per target), not
    /// re-rendered from a mutated source.
    #[test]
    fn a_re_read_is_served_from_the_session_cache() {
        let (service, scope) = seeded();
        let first = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), None, None),
            )
            .expect("first");
        assert_eq!(
            service.lock().read_context_cache.len(),
            1,
            "one cached block"
        );
        // Mutate the source behind the revision: the re-read must not
        // re-render (the session cache is the dedup contract).
        {
            let mut state = service.lock();
            let label = RevisionKey::new(&scope, "repo-1", "cafe1234").label();
            let index = state.revisions.get_mut(&label).expect("the revision");
            index
                .sources
                .insert("src/lib.rs".to_string(), "mutated\n".to_string());
        }
        let second = service
            .get_read_context(
                &ctx(&scope, vec!["code:read".into()]),
                &request(Some("src/lib.rs".into()), None, None),
            )
            .expect("second");
        assert_eq!(first, second, "the cached block is served, not re-rendered");
        assert!(
            second.context.contains("1\tfn alpha()"),
            "the pre-mutation render"
        );
    }

    /// CAPI-40: the scope gate (FORBIDDEN without `code:read`).
    #[test]
    fn a_missing_scope_is_refused() {
        let (service, scope) = seeded();
        let error = service
            .get_read_context(&ctx(&scope, Vec::new()), &request(None, None, None))
            .expect_err("refused");
        assert!(
            matches!(error, CodeError::Forbidden { .. }),
            "got {error:?}"
        );
    }
}
