//! Edit/AI/curated/PR context assembly.

use super::*;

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

    // -- Phase 8 gap-closure operations (additive only) --------------------
}
