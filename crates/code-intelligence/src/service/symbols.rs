//! Symbol lookup, references, routes and call/dependency queries.

use super::*;

impl CodeIntelligenceService {
    /// `code.get_symbol`.
    pub fn get_symbol(&self, ctx: &RequestContext, request: &GetSymbol) -> CodeResult<Symbol> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let index = self.index_containing(ctx, &state, &request.symbol_id)?;
        let symbol = index
            .symbols
            .get(&request.symbol_id)
            .cloned()
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, &symbol)?;
        Ok(symbol)
    }

    // -- CAPI-05 -------------------------------------------------------------

    /// `code.find_symbols`.
    pub fn find_symbols(
        &self,
        ctx: &RequestContext,
        request: &SymbolQuery,
    ) -> CodeResult<Page<Symbol>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        // ML-B4 (docs/UKMA_L0-L5_Multilingual_Plan.md): Unicode lowercase, not
        // ASCII — a symbol named `Größe` or `日本語関数` matches its own
        // lowercased query; ASCII lowercase left non-ASCII names unmatched.
        let needle = request.query.to_lowercase();
        let mut items: Vec<Symbol> = Vec::new();
        for symbol in index.symbols_in_path_order() {
            if !needle.is_empty()
                && !symbol.name.to_lowercase().contains(&needle)
                && !symbol.qualified_name.to_lowercase().contains(&needle)
            {
                continue;
            }
            if !request.kinds.is_empty() && !request.kinds.contains(&symbol.kind) {
                continue;
            }
            if let Some(language) = &request.language {
                if &symbol.language != language {
                    continue;
                }
            }
            if let Some(glob) = &request.path_glob {
                if !glob_match(glob, path_of(&symbol.definition)) {
                    continue;
                }
            }
            if self.authorizer.check_symbol(ctx, symbol).is_err() {
                continue;
            }
            items.push(symbol.clone());
        }
        build_page(items, &request.page)
    }

    // -- CAPI-34 / CAPI-35 (Phase 10) -----------------------------------------

    /// `code.list_routes` (CAPI-34, ADR-079): the framework route bindings of
    /// one revision, re-derived from the raw sources and resolved against the
    /// revision's complete symbol map (a handler defined in a later file still
    /// resolves). Content-addressed: each revision is bound to its own
    /// content.
    pub fn list_routes(
        &self,
        ctx: &RequestContext,
        request: &ListRoutesQuery,
    ) -> CodeResult<Page<RouteBinding>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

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
            // Navigation / markup links carry their own `navigation` id.
            drafts.extend(crate::frameworks::extract_navigation_drafts(path, content));
        }
        let bindings = drafts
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
            .filter(|binding| {
                request
                    .url_prefix
                    .as_deref()
                    .is_none_or(|prefix| binding.url_pattern.starts_with(prefix))
                    && request
                        .framework
                        .as_deref()
                        .is_none_or(|framework| binding.framework == framework)
            });
        build_page(bindings.collect(), &request.page)
    }

    /// `code.synthesized_edges` (CAPI-35, ADR-087 / INV-11): the
    /// dynamic-dispatch and cross-language bridge edges synthesized over one
    /// revision's raw sources, each labeled with its honesty level (never
    /// `static_exact`; a `None` target is unresolved by construction).
    pub fn synthesized_edges(
        &self,
        ctx: &RequestContext,
        repository_id: &str,
        revision: &str,
    ) -> CodeResult<SynthesisView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, repository_id, revision)?;
        let index = self.index_for(ctx, &state, repository_id, revision)?;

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
        let result = crate::synthesis::run(
            &crate::synthesis::default_synthesizers(),
            &context,
            std::time::Duration::from_millis(self.synthesis_budget_ms),
        );
        Ok(SynthesisView {
            edges: result.edges,
        })
    }

    // -- CAPI-06 -------------------------------------------------------------

    /// `code.find_references`.
    pub fn find_references(
        &self,
        ctx: &RequestContext,
        request: &ReferenceQuery,
    ) -> CodeResult<Page<ReferenceLocation>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let index = self.index_containing(ctx, &state, &request.symbol_id)?;
        let symbol = index
            .symbols
            .get(&request.symbol_id)
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, symbol)?;

        let mut items: Vec<ReferenceLocation> = Vec::new();
        if request.include_declaration {
            items.push(ReferenceLocation {
                symbol_id: symbol.id.clone(),
                location: symbol.definition.clone(),
                kind: CodeEdgeKind::Defines,
            });
        }
        for position in index
            .incoming
            .get(&request.symbol_id)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let edge = index.edge_at(*position);
            if edge.kind == CodeEdgeKind::Defines {
                continue;
            }
            if !request.relation_kinds.is_empty() && !request.relation_kinds.contains(&edge.kind) {
                continue;
            }
            let Some(source) = index.symbols.get(&edge.source) else {
                continue;
            };
            if self.authorizer.check_symbol(ctx, source).is_err() {
                continue;
            }
            items.push(ReferenceLocation {
                symbol_id: source.id.clone(),
                location: source.definition.clone(),
                kind: edge.kind,
            });
        }
        items.sort_by(|left, right| {
            (
                path_of(&left.location),
                left.location.line_start,
                &left.symbol_id,
            )
                .cmp(&(
                    path_of(&right.location),
                    right.location.line_start,
                    &right.symbol_id,
                ))
        });
        items.dedup_by(|left, right| left.symbol_id == right.symbol_id && left.kind == right.kind);
        build_page(items, &request.page)
    }

    // -- CAPI-07 / CAPI-08 / CAPI-09 ----------------------------------------

    /// `code.query_callers` (`direction = in`).
    pub fn query_callers(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        self.traverse(ctx, request, Direction::In)
    }

    /// `code.query_callees` (`direction = out`).
    pub fn query_callees(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        self.traverse(ctx, request, Direction::Out)
    }

    /// `code.query_dependencies` — outgoing `depends_on` / `imports` edges.
    pub fn query_dependencies(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        let allowed = [CodeEdgeKind::DependsOn, CodeEdgeKind::Imports];
        let kinds: Vec<CodeEdgeKind> = if request.edge_kinds.is_empty() {
            allowed.to_vec()
        } else {
            request.edge_kinds.clone()
        };
        if !kinds.iter().any(|kind| allowed.contains(kind)) {
            return Err(CodeError::InvalidArgument {
                field: "edge_kinds",
                reason: "code.query_dependencies needs `depends_on` or `imports`".into(),
            });
        }
        let mut narrowed = request.clone();
        narrowed.edge_kinds = kinds;
        self.traverse(ctx, &narrowed, Direction::Out)
    }

    fn traverse(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
        direction: Direction,
    ) -> CodeResult<Page<CodeEdge>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        check_bounds(request.max_depth, request.max_nodes)?;
        let state = self.lock();
        let index = self.index_containing(ctx, &state, &request.symbol_id)?;
        let start = index
            .symbols
            .get(&request.symbol_id)
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, start)?;

        let mut visited: Vec<String> = vec![request.symbol_id.clone()];
        let mut queue: Vec<(String, u32)> = vec![(request.symbol_id.clone(), 0)];
        let mut collected: Vec<CodeEdge> = Vec::new();
        let mut seen_edges: BTreeMap<(String, String, CodeEdgeKind), ()> = BTreeMap::new();

        while let Some((node, depth)) = queue.pop() {
            if depth >= request.max_depth {
                continue;
            }
            let positions: &[usize] = match direction {
                Direction::In => index
                    .incoming
                    .get(&node)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                Direction::Out => index
                    .outgoing
                    .get(&node)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            };
            for position in positions {
                let edge = index.edge_at(*position);
                // containment is structural, not a reference: it is never
                // followed by a caller/callee/dependency traversal
                if edge.kind == CodeEdgeKind::Defines {
                    continue;
                }
                if !request.edge_kinds.is_empty() && !request.edge_kinds.contains(&edge.kind) {
                    continue;
                }
                let neighbour = match direction {
                    Direction::In => edge.source.clone(),
                    Direction::Out => match &edge.target {
                        Some(target) => target.clone(),
                        None => continue,
                    },
                };
                let Some(symbol) = index.symbols.get(&neighbour) else {
                    continue;
                };
                if self.authorizer.check_symbol(ctx, symbol).is_err() {
                    continue;
                }
                let fingerprint = (
                    edge.source.clone(),
                    edge.target.clone().unwrap_or_default(),
                    edge.kind,
                );
                if seen_edges.insert(fingerprint, ()).is_none() {
                    collected.push(edge.clone());
                }
                if !visited.iter().any(|seen| seen == &neighbour) {
                    if visited.len() as u32 >= request.max_nodes {
                        return Err(CodeError::ResourceLimit {
                            detail: format!(
                                "traversal exceeded max_nodes={} at depth {}",
                                request.max_nodes,
                                depth + 1
                            ),
                        });
                    }
                    visited.push(neighbour.clone());
                    queue.push((neighbour, depth + 1));
                }
            }
        }
        collected.sort_by(|left, right| {
            (left.kind as u8, &left.source, &left.target).cmp(&(
                right.kind as u8,
                &right.source,
                &right.target,
            ))
        });
        build_page(collected, &request.page)
    }

    // -- CAPI-10 -------------------------------------------------------------

    /// `code.get_detailed_symbol` (CAPI-16): one symbol with its complexity
    /// (function/method kinds) and its direct call relationships.
    pub fn get_detailed_symbol(
        &self,
        ctx: &RequestContext,
        request: &GetDetailedSymbolQuery,
    ) -> CodeResult<DetailedSymbol> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        let symbol = index
            .symbols
            .get(&request.symbol_id)
            .cloned()
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, &symbol)?;

        let complexity = if matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) {
            let body = slice_lines(
                index
                    .sources
                    .get(path_of(&symbol.definition))
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );
            Some(complexity_report(&symbol, &body))
        } else {
            None
        };

        let mut callers: Vec<SymbolRef> = Vec::new();
        if let Some(positions) = index.incoming.get(&symbol.id) {
            for position in positions {
                let edge = &index.edges[*position];
                if edge.kind != CodeEdgeKind::Calls {
                    continue;
                }
                if let Some(referenced) = index.symbols.get(&edge.source) {
                    if self.authorizer.check_symbol(ctx, referenced).is_ok() {
                        callers.push(SymbolRef {
                            id: referenced.id.clone(),
                            name: referenced.name.clone(),
                        });
                    }
                }
            }
        }
        let mut callees: Vec<SymbolRef> = Vec::new();
        if let Some(positions) = index.outgoing.get(&symbol.id) {
            for position in positions {
                let edge = &index.edges[*position];
                if edge.kind != CodeEdgeKind::Calls {
                    continue;
                }
                if let Some(target_id) = &edge.target {
                    if let Some(referenced) = index.symbols.get(target_id) {
                        if self.authorizer.check_symbol(ctx, referenced).is_ok() {
                            callees.push(SymbolRef {
                                id: referenced.id.clone(),
                                name: referenced.name.clone(),
                            });
                        }
                    }
                }
            }
        }
        callers.sort_by(|left, right| left.id.cmp(&right.id));
        callees.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(DetailedSymbol {
            caller_count: callers.len() as u32,
            callee_count: callees.len() as u32,
            symbol,
            complexity,
            callers,
            callees,
        })
    }
}
