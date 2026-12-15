//! Impact analysis and module-level dependency queries.

use super::*;

impl CodeIntelligenceService {
    /// `code.analyze_impact`.
    pub fn analyze_impact(
        &self,
        ctx: &RequestContext,
        request: &ImpactQuery,
    ) -> CodeResult<ImpactReport> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        check_bounds(request.max_depth, request.max_nodes)?;
        if request.changed.is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "changed",
                reason: "must name at least one symbol".into(),
            });
        }
        let state = self.lock();
        let index = self.index_containing(ctx, &state, &request.changed[0])?;
        if index.commit_sha != request.revision {
            return Err(CodeError::SourceRevisionMismatch {
                requested: request.revision.clone(),
                actual: index.commit_sha.clone(),
            });
        }
        for symbol_id in &request.changed {
            if !index.symbols.contains_key(symbol_id) {
                return Err(CodeError::NotFound {
                    resource: format!("symbol {symbol_id}"),
                });
            }
        }

        let kinds: Vec<CodeEdgeKind> = if request.edge_kinds.is_empty() {
            vec![
                CodeEdgeKind::Calls,
                CodeEdgeKind::References,
                CodeEdgeKind::Implements,
                CodeEdgeKind::DependsOn,
            ]
        } else {
            request.edge_kinds.clone()
        };

        let mut visited: BTreeMap<String, ()> =
            request.changed.iter().map(|id| (id.clone(), ())).collect();
        let mut queue: Vec<(String, u32, Vec<CodeEdge>)> = request
            .changed
            .iter()
            .map(|id| (id.clone(), 0u32, Vec::new()))
            .collect();
        let mut impacted: Vec<(u32, String)> = Vec::new();
        let mut paths: Vec<Vec<CodeEdge>> = Vec::new();
        let mut unresolved_dynamic_calls = 0u32;
        let mut saw_possible_call = false;
        let mut truncated = false;

        while let Some((node, depth, path)) = queue.pop() {
            if depth >= request.max_depth {
                truncated = true;
                continue;
            }
            let positions: &[usize] = index
                .incoming
                .get(&node)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for position in positions {
                let edge = index.edge_at(*position);
                if edge.kind == CodeEdgeKind::Defines {
                    continue;
                }
                if !kinds.contains(&edge.kind) {
                    continue;
                }
                if edge.kind == CodeEdgeKind::Calls {
                    match edge.resolution {
                        EdgeResolution::Unresolved => unresolved_dynamic_calls += 1,
                        EdgeResolution::StaticPossible => saw_possible_call = true,
                        EdgeResolution::StaticExact => {}
                    }
                }
                let Some(symbol) = index.symbols.get(&edge.source) else {
                    continue;
                };
                if self.authorizer.check_symbol(ctx, symbol).is_err() {
                    continue;
                }
                if visited.contains_key(&edge.source) {
                    continue;
                }
                if visited.len() as u32 >= request.max_nodes {
                    return Err(CodeError::ResourceLimit {
                        detail: format!("impact analysis exceeded max_nodes={}", request.max_nodes),
                    });
                }
                visited.insert(edge.source.clone(), ());
                let mut next_path = path.clone();
                next_path.push(edge.clone());
                impacted.push((depth + 1, edge.source.clone()));
                paths.push(next_path.clone());
                queue.push((edge.source.clone(), depth + 1, next_path));
            }
        }

        impacted.sort();
        let mut test_candidates: Vec<String> = Vec::new();
        if request.include_test_candidates {
            for (_, symbol_id) in &impacted {
                if let Some(symbol) = index.symbols.get(symbol_id) {
                    if looks_like_test(symbol) {
                        test_candidates.push(symbol_id.clone());
                    }
                }
            }
            test_candidates.sort();
        }

        // §32.1: a graph containing dynamic/possible calls must never be
        // presented as a complete call graph.
        let completeness = if truncated || unresolved_dynamic_calls > 0 || saw_possible_call {
            "partial"
        } else {
            "complete"
        };
        let mut evidence_ids: Vec<String> = paths
            .iter()
            .flat_map(|path| path.iter().flat_map(|edge| edge.evidence_ids.clone()))
            .collect();
        evidence_ids.sort();
        evidence_ids.dedup();

        Ok(ImpactReport {
            impacted: impacted.into_iter().map(|(_, id)| id).collect(),
            paths,
            test_candidates,
            unresolved_dynamic_calls,
            completeness: completeness.to_string(),
            evidence_ids,
        })
    }

    // -- CAPI-11 -------------------------------------------------------------

    /// `code.find_circular_deps`: DFS cycle detection over the module
    /// (file) graph built from `imports` / `depends_on` edges.
    pub fn find_circular_deps(
        &self,
        ctx: &RequestContext,
        request: &CircularDepsQuery,
    ) -> CodeResult<Page<CircularDependency>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let kinds: Vec<CodeEdgeKind> = if request.edge_kinds.is_empty() {
            vec![CodeEdgeKind::Imports, CodeEdgeKind::DependsOn]
        } else {
            request.edge_kinds.clone()
        };

        let path_of_symbol = |id: &str| {
            index
                .symbols
                .get(id)
                .map(|s| path_of(&s.definition).to_string())
        };

        let mut files: Vec<String> = index
            .symbols
            .values()
            .map(|s| path_of(&s.definition).to_string())
            .collect();
        files.sort();
        files.dedup();

        let mut graph: std::collections::BTreeMap<String, Vec<String>> = BTreeMap::new();
        for edge in &index.edges {
            if !kinds.contains(&edge.kind) {
                continue;
            }
            let Some(target) = &edge.target else {
                continue;
            };
            let (Some(source_path), Some(target_path)) =
                (path_of_symbol(&edge.source), path_of_symbol(target))
            else {
                continue;
            };
            if source_path != target_path {
                graph.entry(source_path).or_default().push(target_path);
            }
        }
        for neighbours in graph.values_mut() {
            neighbours.sort();
            neighbours.dedup();
        }

        let mut cycles: Vec<CircularDependency> = Vec::new();
        for root in &files {
            let mut stack: Vec<String> = Vec::new();
            let mut visited: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            let mut found = Vec::new();
            visit_cycles(root, &graph, &mut stack, &mut visited, &mut found);
            for cycle in found {
                cycles.push(CircularDependency {
                    files: cycle,
                    edge_kinds: kinds.to_vec(),
                });
            }
        }
        cycles.sort_by(|left, right| left.files.cmp(&right.files));
        cycles.dedup();
        build_page(cycles, &request.page)
    }

    /// `code.find_hot_paths`: functions ranked by distinct transitive caller
    /// count (reverse breadth-first search over `calls` edges).
    pub fn find_hot_paths(
        &self,
        ctx: &RequestContext,
        request: &HotPathsQuery,
    ) -> CodeResult<Vec<HotPath>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 || request.max_results > 100 {
            return Err(CodeError::InvalidArgument {
                field: "max_results",
                reason: "must be in 1..=100".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut items: Vec<HotPath> = Vec::new();
        for symbol in index
            .symbols
            .values()
            .filter(|s| matches!(s.kind, SymbolKind::Function | SymbolKind::Method))
        {
            let direct = index
                .incoming
                .get(&symbol.id)
                .map(|positions| {
                    positions
                        .iter()
                        .filter(|p| index.edges[**p].kind == CodeEdgeKind::Calls)
                        .count() as u32
                })
                .unwrap_or(0);
            let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            let mut frontier: Vec<String> = Vec::new();
            if let Some(positions) = index.incoming.get(&symbol.id) {
                for position in positions {
                    if index.edges[*position].kind == CodeEdgeKind::Calls {
                        frontier.push(index.edges[*position].source.clone());
                    }
                }
            }
            while let Some(current) = frontier.pop() {
                if !seen.insert(current.clone()) {
                    continue;
                }
                if let Some(positions) = index.incoming.get(&current) {
                    for position in positions {
                        if index.edges[*position].kind == CodeEdgeKind::Calls {
                            frontier.push(index.edges[*position].source.clone());
                        }
                    }
                }
            }
            seen.remove(&symbol.id);
            let transitive = seen.len() as u32;
            if (transitive > 0 || direct > 0) && self.authorizer.check_symbol(ctx, symbol).is_ok() {
                items.push(HotPath {
                    symbol_id: symbol.id.clone(),
                    name: symbol.name.clone(),
                    transitive_caller_count: transitive,
                    direct_caller_count: direct,
                });
            }
        }
        items.sort_by(|left, right| {
            right
                .transitive_caller_count
                .cmp(&left.transitive_caller_count)
                .then(left.symbol_id.cmp(&right.symbol_id))
        });
        items.truncate(request.max_results as usize);
        Ok(items)
    }

    /// `code.find_dead_imports`: an import is dead when no reference,
    /// dependency or implementation edge from the importing file names a
    /// symbol whose qualified name contains the imported module's last
    /// segment (documented heuristic, ADR-058).
    pub fn find_dead_imports(
        &self,
        ctx: &RequestContext,
        request: &DeadImportsQuery,
    ) -> CodeResult<Page<DeadImport>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut items: Vec<DeadImport> = Vec::new();
        for (position, edge) in index.edges.iter().enumerate() {
            if edge.kind != CodeEdgeKind::Imports {
                continue;
            }
            let Some(target) = &edge.target else {
                continue;
            };
            let segment = target.rsplit(['/', ':']).next().unwrap_or(target);
            let Some(source_symbol) = index.symbols.get(&edge.source) else {
                continue;
            };
            let source_path = path_of(&source_symbol.definition);
            let mut used = false;
            for (other_position, other) in index.edges.iter().enumerate() {
                if other_position == position
                    || !matches!(
                        other.kind,
                        CodeEdgeKind::References
                            | CodeEdgeKind::DependsOn
                            | CodeEdgeKind::Implements
                    )
                {
                    continue;
                }
                let Some(other_source) = index.symbols.get(&other.source) else {
                    continue;
                };
                if path_of(&other_source.definition) != source_path {
                    continue;
                }
                if let Some(other_target) =
                    other.target.as_ref().and_then(|id| index.symbols.get(id))
                {
                    let haystack = format!("{} {}", other_target.name, other_target.qualified_name)
                        .to_ascii_lowercase();
                    if haystack.contains(&segment.to_ascii_lowercase()) {
                        used = true;
                        break;
                    }
                }
            }
            if !used && self.authorizer.check_path(ctx, source_path).is_ok() {
                items.push(DeadImport {
                    importer_file: source_path.to_string(),
                    target: target.clone(),
                    edge_id: format!("edge-{position}"),
                });
            }
        }
        items.sort_by(|left, right| {
            left.importer_file
                .cmp(&right.importer_file)
                .then(left.edge_id.cmp(&right.edge_id))
        });
        build_page(items, &request.page)
    }

    /// `code.get_module_summary`: per-directory grouping of the symbol set.
    pub fn get_module_summary(
        &self,
        ctx: &RequestContext,
        request: &ModuleSummaryQuery,
    ) -> CodeResult<Page<ModuleSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut grouped: std::collections::BTreeMap<String, Vec<&Symbol>> = BTreeMap::new();
        for symbol in index.symbols.values() {
            let path = path_of(&symbol.definition);
            let module = module_directory(path);
            if let Some(prefix) = &request.path_prefix {
                if !module.starts_with(prefix) && path != prefix {
                    continue;
                }
            }
            grouped.entry(module).or_default().push(symbol);
        }

        let mut items: Vec<ModuleSummary> = Vec::new();
        for (module, symbols) in &grouped {
            let mut files: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            let mut languages: std::collections::BTreeMap<String, u32> = BTreeMap::new();
            let mut function_count = 0u32;
            let mut reports: Vec<ComplexityReport> = Vec::new();
            for symbol in symbols.iter() {
                files.insert(path_of(&symbol.definition).to_string());
                *languages.entry(symbol.language.clone()).or_default() += 1;
                if matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) {
                    function_count += 1;
                    let body = slice_lines(
                        index
                            .sources
                            .get(path_of(&symbol.definition))
                            .map(String::as_str)
                            .unwrap_or_default(),
                        symbol.definition.line_start,
                        symbol.definition.line_end,
                    );
                    reports.push(complexity_report(symbol, &body));
                }
            }
            reports.sort_by_key(|report| std::cmp::Reverse(report.cyclomatic));
            reports.truncate(5);
            if self.authorizer.check_path(ctx, module).is_err() {
                continue;
            }
            items.push(ModuleSummary {
                module: module.clone(),
                file_count: files.len() as u32,
                symbol_count: symbols.len() as u32,
                function_count,
                languages: languages
                    .into_iter()
                    .map(|(language, count)| crate::domain::LanguageCount { language, count })
                    .collect(),
                top_complex_functions: reports,
            });
        }
        build_page(items, &request.page)
    }

    /// `code.find_entry_points`: `main` functions, tests, and functions with
    /// zero incoming `calls` edges (documented heuristic, ADR-058).
    pub fn find_entry_points(
        &self,
        ctx: &RequestContext,
        request: &EntryPointsQuery,
    ) -> CodeResult<Page<EntryPoint>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut items: Vec<EntryPoint> = Vec::new();
        for symbol in index
            .symbols
            .values()
            .filter(|s| matches!(s.kind, SymbolKind::Function | SymbolKind::Method))
        {
            let kind = if is_main_function(symbol) {
                "main"
            } else if looks_like_test(symbol) {
                "test"
            } else {
                let has_callers = index
                    .incoming
                    .get(&symbol.id)
                    .map(|positions| {
                        positions
                            .iter()
                            .any(|p| index.edges[*p].kind == CodeEdgeKind::Calls)
                    })
                    .unwrap_or(false);
                if has_callers {
                    continue;
                }
                "root_callable"
            };
            let _ = self.authorizer.check_symbol(ctx, symbol);
            items.push(EntryPoint {
                symbol_id: symbol.id.clone(),
                name: symbol.name.clone(),
                kind: kind.to_string(),
                language: symbol.language.clone(),
            });
        }
        items.sort_by(|left, right| left.symbol_id.cmp(&right.symbol_id));
        build_page(items, &request.page)
    }

    /// `code.find_related_tests`: tests that reference, import, or share a
    /// name with the target symbol.
    pub fn find_related_tests(
        &self,
        ctx: &RequestContext,
        request: &RelatedTestsQuery,
    ) -> CodeResult<Page<RelatedTest>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let target = index
            .symbols
            .get(&request.symbol_id)
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("symbol {}", request.symbol_id),
            })?;
        self.authorizer.check_symbol(ctx, target)?;

        let target_name = target.name.to_ascii_lowercase();
        let mut items: Vec<RelatedTest> = Vec::new();
        for test in index.symbols.values().filter(|s| looks_like_test(s)) {
            let mut evidence: Vec<String> = Vec::new();
            for (position, edge) in index.edges.iter().enumerate() {
                if !matches!(
                    edge.kind,
                    CodeEdgeKind::References | CodeEdgeKind::DependsOn
                ) || edge.target.as_deref() != Some(&request.symbol_id)
                {
                    continue;
                }
                let Some(source) = index.symbols.get(&edge.source) else {
                    continue;
                };
                if looks_like_test(source) {
                    evidence.push(format!(
                        "edge-{position}: {} references target",
                        source.name
                    ));
                }
            }
            if test.name.to_ascii_lowercase().contains(&target_name)
                || test
                    .qualified_name
                    .to_ascii_lowercase()
                    .contains(&target_name)
            {
                evidence.push("name match".to_string());
            }
            if path_of(&test.definition) == path_of(&target.definition) {
                evidence.push("same file".to_string());
            }
            if evidence.is_empty() {
                continue;
            }
            let _ = self.authorizer.check_symbol(ctx, test);
            items.push(RelatedTest {
                symbol_id: test.id.clone(),
                name: test.name.clone(),
                evidence,
            });
        }
        items.sort_by(|left, right| left.symbol_id.cmp(&right.symbol_id));
        build_page(items, &request.page)
    }

    /// `code.find_importers` (CAPI-33): reverse import lookup by module
    /// name. An unknown module name is a valid empty page, not an error
    /// (upstream `find_by_imports` parity).
    pub fn find_importers(
        &self,
        ctx: &RequestContext,
        request: &FindImportersQuery,
    ) -> CodeResult<Page<ImporterMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        if request.module_name.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "module_name",
                reason: "must be non-empty".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        let needle = request.module_name.trim();
        let mut seen: BTreeSet<(String, String, u32)> = BTreeSet::new();
        let mut items: Vec<ImporterMatch> = Vec::new();
        for edge in &index.edges {
            if edge.kind != CodeEdgeKind::Imports {
                continue;
            }
            let Some(imported_module) = &edge.import_path else {
                continue;
            };
            let matched = match request.match_mode {
                ImportMatchMode::Exact => imported_module == needle,
                ImportMatchMode::Prefix => imported_module.starts_with(needle),
                ImportMatchMode::Contains => imported_module.contains(needle),
                ImportMatchMode::Fuzzy => imported_module
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase()),
            };
            if !matched {
                continue;
            }
            let Some(source_symbol) = index.symbols.get(&edge.source) else {
                continue;
            };
            let importer_file = path_of(&source_symbol.definition).to_string();
            if self.authorizer.check_path(ctx, &importer_file).is_err() {
                continue;
            }
            let line = edge
                .evidence_ids
                .first()
                .and_then(|evidence| evidence.rsplit(':').next())
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            if !seen.insert((importer_file.clone(), imported_module.clone(), line)) {
                continue;
            }
            items.push(ImporterMatch {
                importer_file,
                imported_module: imported_module.clone(),
                line,
                evidence: edge.evidence_ids.clone(),
            });
        }
        items.sort_by(|left, right| {
            left.importer_file
                .cmp(&right.importer_file)
                .then_with(|| left.imported_module.cmp(&right.imported_module))
                .then_with(|| left.line.cmp(&right.line))
        });
        build_page(items, &request.page)
    }

    /// `code.find_by_imports` (CAPI-42): find the modules that import the
    /// given module/symbol. An unknown target is a valid empty page, not
    /// an error (parity with `find_importers`).
    pub fn find_by_imports(
        &self,
        ctx: &RequestContext,
        request: &FindByImportsQuery,
    ) -> CodeResult<Page<ImportSource>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let limit = request.limit.unwrap_or(50).clamp(1, PageRequest::MAX_LIMIT);
        let page = PageRequest::new(limit);
        page.validate()?;
        if request.imported.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "imported",
                reason: "must be non-empty".into(),
            });
        }
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;
        let needle = request.imported.trim();
        let mut seen: BTreeSet<(String, String, u32)> = BTreeSet::new();
        let mut items: Vec<ImportSource> = Vec::new();
        for edge in &index.edges {
            if edge.kind != CodeEdgeKind::Imports {
                continue;
            }
            let Some(imported_module) = &edge.import_path else {
                continue;
            };
            if !imported_module.contains(needle) {
                continue;
            }
            let Some(source_symbol) = index.symbols.get(&edge.source) else {
                continue;
            };
            let file = path_of(&source_symbol.definition).to_string();
            if self.authorizer.check_path(ctx, &file).is_err() {
                continue;
            }
            let line = edge
                .evidence_ids
                .first()
                .and_then(|evidence| evidence.rsplit(':').next())
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            if !seen.insert((file.clone(), imported_module.clone(), line)) {
                continue;
            }
            items.push(ImportSource {
                file,
                line,
                imported: imported_module.clone(),
            });
        }
        items.sort_by(|left, right| {
            left.file
                .cmp(&right.file)
                .then_with(|| left.imported.cmp(&right.imported))
                .then_with(|| left.line.cmp(&right.line))
        });
        build_page(items, &page)
    }
}

// -- code.affected_cross_tier (W-3.3) ------------------------------------------

/// Hard cap of the cross-tier BFS depth (W-3.3: depth 5).
pub const CROSS_TIER_MAX_DEPTH: u32 = 5;

/// Edge kinds the cross-tier BFS follows.
fn cross_tier_follows(kind: CodeEdgeKind) -> bool {
    matches!(
        kind,
        CodeEdgeKind::Calls
            | CodeEdgeKind::References
            | CodeEdgeKind::Implements
            | CodeEdgeKind::DependsOn
    )
}

/// Classify the architecture tier of a symbol from its file path, language
/// and name (no stored metadata required).
///
/// Priority: infra -> persistence -> ui -> service -> domain (default).
pub fn classify_tier(symbol: &Symbol) -> Tier {
    let path = path_of(&symbol.definition)
        .to_ascii_lowercase()
        .replace('\\', "/");
    let name = symbol.name.to_ascii_lowercase();
    let lang = symbol.language.to_ascii_lowercase();

    let infra = lang == "dockerfile"
        || path.contains("dockerfile")
        || path.contains("docker-compose")
        || path.contains("/k8s/")
        || path.starts_with("k8s/")
        || path.contains("kubernetes")
        || path.contains("/helm/")
        || path.starts_with("helm/")
        || path.contains("/deploy/")
        || path.starts_with("deploy/")
        || path.contains("/ci/")
        || path.starts_with("ci/")
        || path.contains(".github/workflows")
        || path.contains("jenkinsfile")
        || path.contains("ansible");
    if infra {
        return Tier::Infra;
    }

    let persistence = lang == "sql"
        || lang == "mybatis"
        || path.contains("/db/")
        || path.starts_with("db/")
        || path.contains("database")
        || path.contains("/persistence/")
        || path.starts_with("persistence/")
        || path.contains("/migrations/")
        || path.starts_with("migrations/")
        || path.contains("/sql/")
        || path.starts_with("sql/")
        || name.contains("mapper")
        || name.contains("repository")
        || name.contains("repositories")
        || name.contains("dao");
    if persistence {
        return Tier::Persistence;
    }

    const UI_EXTENSIONS: &[&str] = &[
        ".vue",
        ".svelte",
        ".astro",
        ".razor",
        ".jsx",
        ".tsx",
        ".html",
        ".htm",
        ".twig",
        ".hbs",
        ".mustache",
        ".liquid",
    ];
    let ui = UI_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
        || path.contains("/ui/")
        || path.starts_with("ui/")
        || path.contains("/frontend/")
        || path.starts_with("frontend/")
        || path.contains("/web/")
        || path.starts_with("web/")
        || path.contains("/views/")
        || path.starts_with("views/")
        || path.contains("/components/")
        || path.starts_with("components/")
        || path.contains("/client/")
        || path.starts_with("client/");
    if ui {
        return Tier::Ui;
    }

    let service = path.contains("/services/")
        || path.starts_with("services/")
        || path.contains("/service/")
        || path.starts_with("service/")
        || path.contains("/api/")
        || path.starts_with("api/")
        || path.contains("/routes/")
        || path.starts_with("routes/")
        || path.contains("/handlers/")
        || path.starts_with("handlers/")
        || path.contains("/handler/")
        || path.starts_with("handler/")
        || path.contains("/controllers/")
        || path.starts_with("controllers/")
        || path.contains("/controller/")
        || path.starts_with("controller/")
        || path.contains("/grpc/")
        || path.starts_with("grpc/")
        || path.contains("/rest/")
        || path.starts_with("rest/")
        || name.contains("handler")
        || name.contains("controller")
        || name.contains("endpoint")
        || name.contains("route");
    if service {
        return Tier::Service;
    }

    Tier::Domain
}

impl CodeIntelligenceService {
    /// `code.affected_cross_tier` (W-3.3): which symbols in OTHER tiers
    /// are affected when `target` changes. A single cross-tier BFS over
    /// the upstream (incoming) edges with a hard depth cap of
    /// `CROSS_TIER_MAX_DEPTH`; tiers are classified from path/language
    /// name. Skipped tiers are not reported but the walk still expands
    /// through them so the effect keeps propagating.
    pub fn affected_cross_tier(
        &self,
        ctx: &RequestContext,
        request: &CrossTierQuery,
    ) -> CodeResult<CrossTierResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        // Target resolution: symbol id first, then a unique name match.
        let target = if let Some(by_id) = index.symbols.get(&request.target) {
            Some(by_id.clone())
        } else {
            let name_matches: Vec<&Symbol> = index
                .symbols
                .values()
                .filter(|symbol| {
                    symbol.name == request.target || symbol.qualified_name == request.target
                })
                .collect();
            if name_matches.is_empty() {
                None
            } else if name_matches.len() == 1 {
                Some(name_matches[0].clone())
            } else {
                return Err(CodeError::InvalidArgument {
                    field: "target",
                    reason: format!(
                        "target {} matches {} symbols; use a symbol id",
                        request.target,
                        name_matches.len()
                    ),
                });
            }
        };
        let Some(target) = target else {
            return Err(CodeError::NotFound {
                resource: format!("symbol {}", request.target),
            });
        };

        let target_tier = classify_tier(&target);

        // BFS over the upstream (incoming) edges, hard depth cap; each
        // symbol is recorded once, at its shallowest depth and with the
        // edge kind that reaches it first.
        let mut shallowest: BTreeMap<String, (u32, CodeEdgeKind)> = BTreeMap::new();
        let mut queue: Vec<(String, u32)> = vec![(target.id.clone(), 0)];
        while let Some((symbol_id, depth)) = queue.pop() {
            if depth >= CROSS_TIER_MAX_DEPTH {
                continue;
            }
            if shallowest.len() > MAX_TRAVERSAL_NODES as usize {
                break;
            }
            let Some(positions) = index.incoming.get(&symbol_id) else {
                continue;
            };
            for &position in positions {
                let edge = &index.edges[position];
                if !cross_tier_follows(edge.kind) {
                    continue;
                }
                if edge.source == target.id || shallowest.contains_key(&edge.source) {
                    continue;
                }
                shallowest.insert(edge.source.clone(), (depth + 1, edge.kind));
                queue.push((edge.source.clone(), depth + 1));
            }
        }

        let mut affected: Vec<CrossTierImpact> = Vec::new();
        for (symbol_id, (depth, kind)) in &shallowest {
            if symbol_id == &target.id {
                continue;
            }
            let Some(symbol) = index.symbols.get(symbol_id) else {
                continue;
            };
            let tier = classify_tier(symbol);
            if tier == target_tier || request.skip_tiers.contains(&tier) {
                continue;
            }
            let impact = if *kind == CodeEdgeKind::DependsOn {
                TierImpact::Breaking
            } else if *depth == 1 {
                TierImpact::Direct
            } else {
                TierImpact::Indirect
            };
            affected.push(CrossTierImpact {
                tier,
                symbol: Some(symbol.id.clone()),
                file: Some(path_of(&symbol.definition).to_string()),
                impact,
            });
        }
        affected.sort_by(|left, right| {
            left.tier
                .cmp(&right.tier)
                .then_with(|| left.symbol.cmp(&right.symbol))
        });
        let mut tiers_affected: Vec<Tier> = affected.iter().map(|item| item.tier).collect();
        tiers_affected.sort();
        tiers_affected.dedup();

        Ok(CrossTierResult {
            target: target.id,
            affected,
            tiers_affected,
        })
    }
}
