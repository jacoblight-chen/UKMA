//! W-3.5 analysis operations: dead-code detection (`code.dead_code`,
//! CAPI-43), transitive type-hierarchy implementors (`code.find_implementors`,
//! CAPI-28) and parameter data-flow tracing (`code.parameter_flow`, CAPI-44).

use super::*;

/// Maximum number of descendant implementors a single hierarchy query may
/// return (TS `implementations` parity: the walk is capped so a huge
/// hierarchy cannot exhaust the response).
pub const MAX_DESCENDANTS: u32 = 1000;
/// Maximum hops a parameter flow may follow through call edges.
pub const FLOW_MAX_DEPTH: u32 = 5;
/// Maximum nodes a parameter flow may visit (bounded walk).
pub const FLOW_MAX_NODES: u32 = 1000;

/// Edge kinds that count as a real "use" of a symbol (dead-code and
/// dead-import judgment). `imports` alone never make a target live: an
/// import is a declaration, not a use.
fn use_family(kind: CodeEdgeKind) -> bool {
    matches!(
        kind,
        CodeEdgeKind::Calls | CodeEdgeKind::References | CodeEdgeKind::Implements
    )
}

impl CodeIntelligenceService {
    /// `code.find_implementors` (CAPI-28 / CAPI-14 parity, W-3.5): the
    /// symbols that implement `target` — `implements` edges, plus
    /// class/interface `references` (the extractor's fallback for
    /// languages without a dedicated implements construct) — **transitively**
    /// (the implementors of the implementors, i.e. the whole type
    /// hierarchy below `target`), capped at `MAX_DESCENDANTS` total
    /// descendants.
    pub fn find_implementors(
        &self,
        ctx: &RequestContext,
        request: &FindImplementorsQuery,
    ) -> CodeResult<Page<ImplementorMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        let target = index
            .symbols
            .get(&request.target_symbol_id)
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.target_symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, target)?;

        // BFS over the incoming implements edges (plus the class-like
        // references fallback) from the target downward. `seen` keeps the
        // walk cycle-free; the cap stops both collection and expansion.
        let mut matches: BTreeMap<String, (Symbol, Vec<String>)> = BTreeMap::new();
        let mut frontier: Vec<String> = vec![request.target_symbol_id.clone()];
        let mut seen: BTreeSet<String> = BTreeSet::new();
        seen.insert(request.target_symbol_id.clone());
        let cap = MAX_DESCENDANTS as usize;
        while matches.len() < cap {
            let Some(node) = frontier.pop() else {
                break;
            };
            let Some(positions) = index.incoming.get(&node) else {
                continue;
            };
            for &position in positions {
                // The cap binds mid-loop, not just at the top of the BFS.
                if matches.len() >= cap {
                    break;
                }
                let edge = &index.edges[position];
                let is_implements = edge.kind == CodeEdgeKind::Implements;
                let is_reference = edge.kind == CodeEdgeKind::References;
                if !is_implements && !is_reference {
                    continue;
                }
                let Some(symbol) = index.symbols.get(&edge.source) else {
                    continue;
                };
                // The reference fallback only counts class-like symbols.
                if is_reference && !matches!(symbol.kind, SymbolKind::Class | SymbolKind::Interface)
                {
                    continue;
                }
                if self.authorizer.check_symbol(ctx, symbol).is_err() {
                    continue;
                }
                let entry = matches
                    .entry(symbol.id.clone())
                    .or_insert_with(|| (symbol.clone(), Vec::new()));
                for evidence in &edge.evidence_ids {
                    if !entry.1.contains(evidence) {
                        entry.1.push(evidence.clone());
                    }
                }
                if matches.len() < cap && seen.insert(symbol.id.clone()) {
                    frontier.push(symbol.id.clone());
                }
            }
        }
        let items: Vec<ImplementorMatch> = matches
            .into_iter()
            .map(|(_, (symbol, evidence))| ImplementorMatch {
                symbol_id: symbol.id,
                name: symbol.name,
                language: symbol.language,
                evidence,
            })
            .collect();
        build_page(items, &request.page)
    }

    /// `code.dead_code` (CAPI-43): symbols with no incoming "use" edge —
    /// nothing calls, references or implements them. A symbol is dead
    /// when the use family (`calls`/`references`/`implements`) reaches it
    /// zero times; entry points named `main` are excluded by definition.
    /// Dead imports are `imports` edges whose target is itself dead.
    pub fn dead_code(
        &self,
        ctx: &RequestContext,
        request: &DeadCodeQuery,
    ) -> CodeResult<Page<DeadCodeItem>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        // Incoming use-family edge count per symbol (import edges never
        // count as a use).
        let mut used: BTreeMap<String, u32> = BTreeMap::new();
        for edge in &index.edges {
            if !use_family(edge.kind) {
                continue;
            }
            if let Some(target) = &edge.target {
                *used.entry(target.clone()).or_insert(0) += 1;
            }
        }

        let kind_rank = |kind: DeadCodeKind| match kind {
            DeadCodeKind::Function => 0u8,
            DeadCodeKind::Class => 1,
            DeadCodeKind::Variable => 2,
            DeadCodeKind::Import => 3,
        };

        // Candidate kind per symbol kind (modules and `Other` are not
        // dead-code candidates).
        let candidate_kind = |symbol: &Symbol| -> Option<DeadCodeKind> {
            match symbol.kind {
                SymbolKind::Function | SymbolKind::Method => Some(DeadCodeKind::Function),
                SymbolKind::Class
                | SymbolKind::Struct
                | SymbolKind::Trait
                | SymbolKind::Interface
                | SymbolKind::Enum => Some(DeadCodeKind::Class),
                SymbolKind::Variable | SymbolKind::Constant | SymbolKind::Field => {
                    Some(DeadCodeKind::Variable)
                }
                _ => None,
            }
        };

        let mut items: Vec<(u8, DeadCodeItem)> = Vec::new();

        // Symbol-based kinds (function / class / variable).
        for symbol in index.symbols.values() {
            // Entry points are never dead code.
            if symbol.name == "main" {
                continue;
            }
            let Some(kind) = candidate_kind(symbol) else {
                continue;
            };
            if let Some(wanted) = request.kind {
                if wanted != kind {
                    continue;
                }
            }
            if used.get(&symbol.id).copied().unwrap_or(0) > 0 {
                continue;
            }
            if self.authorizer.check_symbol(ctx, symbol).is_err() {
                continue;
            }
            items.push((
                kind_rank(kind),
                DeadCodeItem {
                    kind,
                    symbol: symbol.name.clone(),
                    file: Some(path_of(&symbol.definition).to_string()),
                    line: Some(symbol.definition.line_start),
                },
            ));
        }

        // Import kind: an import edge is dead when its target has no
        // incoming use-family edge (the import is the only reference).
        for edge in &index.edges {
            if edge.kind != CodeEdgeKind::Imports {
                continue;
            }
            if let Some(wanted) = request.kind {
                if wanted != DeadCodeKind::Import {
                    break;
                }
            }
            let Some(target) = &edge.target else {
                continue;
            };
            if used.get(target).copied().unwrap_or(0) > 0 {
                continue;
            }
            let Some(target_symbol) = index.symbols.get(target) else {
                continue;
            };
            if self.authorizer.check_symbol(ctx, target_symbol).is_err() {
                continue;
            }
            let Some(source) = index.symbols.get(&edge.source) else {
                continue;
            };
            let name = edge
                .import_path
                .clone()
                .unwrap_or_else(|| target_symbol.name.clone());
            items.push((
                kind_rank(DeadCodeKind::Import),
                DeadCodeItem {
                    kind: DeadCodeKind::Import,
                    symbol: name,
                    // The import statement lives in the importing symbol.
                    file: Some(path_of(&source.definition).to_string()),
                    line: Some(source.definition.line_start),
                },
            ));
        }

        items.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.symbol.cmp(&right.1.symbol))
                .then_with(|| left.1.file.cmp(&right.1.file))
                .then_with(|| left.1.line.cmp(&right.1.line))
        });
        let items: Vec<DeadCodeItem> = items.into_iter().map(|(_, item)| item).collect();
        build_page(items, &request.page)
    }

    /// `code.parameter_flow` (CAPI-44): trace a parameter through the
    /// call graph. The index has no argument-level data (honest model,
    /// INV-11 spirit), so the flow is the call chain the parameter can
    /// travel through: `forward` follows outgoing `calls` edges (callee
    /// to its callees), `backward` follows incoming `calls` edges (callee
    /// to its callers). Sinks are the chain leaves with no further call
    /// in the flow direction. An unknown symbol yields an empty flow, not
    /// an error (CAPI-44 registers no `NOT_FOUND`).
    pub fn parameter_flow(
        &self,
        ctx: &RequestContext,
        request: &ParameterFlowQuery,
    ) -> CodeResult<ParameterFlowResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.parameter.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "parameter",
                reason: "must be non-empty".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        // Start resolution: symbol id first, then a unique name match.
        let start: Option<&Symbol> = index.symbols.get(&request.symbol).or_else(|| {
            let name_matches: Vec<&Symbol> = index
                .symbols
                .values()
                .filter(|symbol| symbol.name == request.symbol)
                .collect();
            if name_matches.len() == 1 {
                Some(name_matches[0])
            } else {
                None
            }
        });
        let Some(start) = start else {
            // Unknown symbol: an empty flow, not an error.
            return Ok(ParameterFlowResult {
                symbol: request.symbol.clone(),
                parameter: request.parameter.clone(),
                flows: Vec::new(),
                sinks: Vec::new(),
            });
        };
        self.authorizer.check_symbol(ctx, start)?;

        let backward = matches!(request.direction, Some(FlowDirection::Backward));
        // The adjacency a hop follows: outgoing edges leave the node,
        // incoming edges arrive at it.
        let adjacency: &BTreeMap<String, Vec<usize>> = if backward {
            &index.incoming
        } else {
            &index.outgoing
        };

        let mut visited: BTreeSet<String> = BTreeSet::new();
        visited.insert(start.id.clone());
        let mut queue: Vec<(String, u32)> = vec![(start.id.clone(), 0)];
        let mut steps: Vec<FlowStep> = Vec::new();
        let mut seen_steps: BTreeSet<(String, String)> = BTreeSet::new();
        let mut sinks: Vec<String> = Vec::new();

        while let Some((node, depth)) = queue.pop() {
            if depth >= FLOW_MAX_DEPTH {
                continue;
            }
            let neighbors: Vec<(String, &CodeEdge)> = adjacency
                .get(&node)
                .map(|positions| {
                    positions
                        .iter()
                        .filter(|&&position| index.edges[position].kind == CodeEdgeKind::Calls)
                        .map(|&position| {
                            let edge = &index.edges[position];
                            let neighbor = if backward {
                                edge.source.clone()
                            } else {
                                edge.target.clone().unwrap_or_default()
                            };
                            (neighbor, edge)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if neighbors.is_empty() {
                let Some(symbol) = index.symbols.get(&node) else {
                    continue;
                };
                sinks.push(symbol.name.clone());
                continue;
            }
            for (neighbor, edge) in neighbors {
                if neighbor.is_empty() {
                    continue;
                }
                let Some(from_symbol) = index.symbols.get(&node) else {
                    continue;
                };
                let Some(to_symbol) = index.symbols.get(&neighbor) else {
                    continue;
                };
                // The call site lives in the edge source's definition.
                let Some(call_site) = index.symbols.get(&edge.source) else {
                    continue;
                };
                let key = (from_symbol.name.clone(), to_symbol.name.clone());
                if seen_steps.insert(key) {
                    steps.push(FlowStep {
                        from_symbol: from_symbol.name.clone(),
                        to_symbol: to_symbol.name.clone(),
                        file: Some(path_of(&call_site.definition).to_string()),
                        line: Some(call_site.definition.line_start),
                    });
                }
                if visited.insert(neighbor.clone()) && visited.len() <= FLOW_MAX_NODES as usize {
                    queue.push((neighbor, depth + 1));
                }
            }
        }
        sinks.sort();
        sinks.dedup();

        Ok(ParameterFlowResult {
            symbol: request.symbol.clone(),
            parameter: request.parameter.clone(),
            flows: steps,
            sinks,
        })
    }
}
