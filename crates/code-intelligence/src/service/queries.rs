//! Pattern/error/signature search queries.

use super::*;

impl CodeIntelligenceService {
    /// `code.search_by_pattern`: regex search over names, signatures, bodies
    /// and doc comments (first hit per field, documented).
    pub fn search_by_pattern(
        &self,
        ctx: &RequestContext,
        request: &PatternSearchQuery,
    ) -> CodeResult<Page<PatternMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let regex =
            regex::Regex::new(&request.pattern).map_err(|_| CodeError::InvalidArgument {
                field: "pattern",
                reason: "invalid regex".into(),
            })?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let want =
            |scope: PatternScope, field: PatternScope| scope == PatternScope::All || scope == field;

        let mut items: Vec<PatternMatch> = Vec::new();
        for symbol in index.symbols_in_path_order() {
            if self.authorizer.check_symbol(ctx, symbol).is_err() {
                continue;
            }
            if want(request.scope, PatternScope::Name) && regex.is_match(&symbol.name) {
                items.push(PatternMatch {
                    symbol_id: symbol.id.clone(),
                    name: symbol.name.clone(),
                    matched_field: "name".to_string(),
                    line: 0,
                    snippet: symbol.name.clone(),
                });
            }
            if want(request.scope, PatternScope::Signature) {
                if let Some(signature) = &symbol.signature {
                    if let Some(position) = regex.find(signature) {
                        let line = symbol.definition.line_start
                            + signature[..position.start()].lines().count() as u32;
                        items.push(PatternMatch {
                            symbol_id: symbol.id.clone(),
                            name: symbol.name.clone(),
                            matched_field: "signature".to_string(),
                            line,
                            snippet: signature
                                .split_whitespace()
                                .take(8)
                                .collect::<Vec<_>>()
                                .join(" "),
                        });
                    }
                }
            }
            let body = slice_lines(
                index
                    .sources
                    .get(path_of(&symbol.definition))
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );
            if want(request.scope, PatternScope::Body) {
                for (offset, line) in body.lines().enumerate() {
                    if regex.is_match(line) {
                        items.push(PatternMatch {
                            symbol_id: symbol.id.clone(),
                            name: symbol.name.clone(),
                            matched_field: "body".to_string(),
                            line: symbol.definition.line_start + offset as u32,
                            snippet: line.trim().chars().take(120).collect(),
                        });
                        break;
                    }
                }
            }
            if want(request.scope, PatternScope::Doc) {
                for (offset, line) in body.lines().enumerate() {
                    let trimmed = line.trim_start();
                    let is_doc = trimmed.starts_with("///")
                        || trimmed.starts_with("//!")
                        || trimmed.starts_with("#")
                        || trimmed.starts_with("*")
                        || trimmed.starts_with("<!--");
                    if is_doc && regex.is_match(trimmed) {
                        items.push(PatternMatch {
                            symbol_id: symbol.id.clone(),
                            name: symbol.name.clone(),
                            matched_field: "doc".to_string(),
                            line: symbol.definition.line_start + offset as u32,
                            snippet: trimmed.chars().take(120).collect(),
                        });
                        break;
                    }
                }
            }
        }
        build_page(items, &request.page)
    }

    /// `code.search_by_error`: keyword scan of function bodies for error
    /// raising / catching / handling sites (documented heuristic, ADR-058).
    pub fn search_by_error(
        &self,
        ctx: &RequestContext,
        request: &ErrorSearchQuery,
    ) -> CodeResult<Page<ErrorMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut items: Vec<ErrorMatch> = Vec::new();
        for symbol in index
            .symbols
            .values()
            .filter(|s| matches!(s.kind, SymbolKind::Function | SymbolKind::Method))
        {
            let body = slice_lines(
                index
                    .sources
                    .get(path_of(&symbol.definition))
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );
            for (offset, line) in body.lines().enumerate() {
                let lower = line.to_ascii_lowercase();
                let line_number = symbol.definition.line_start + offset as u32;
                for (keyword, role) in [
                    ("throw", "throws"),
                    ("raise", "throws"),
                    ("panic", "throws"),
                ] {
                    if let Some(position) = lower.find(keyword) {
                        let rest = line[position + keyword.len()..]
                            .trim_start()
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
                            .collect::<String>();
                        if request.error_types.is_empty()
                            || request
                                .error_types
                                .iter()
                                .any(|t| lower.contains(&t.to_ascii_lowercase()))
                        {
                            items.push(ErrorMatch {
                                symbol_id: symbol.id.clone(),
                                role: role.to_string(),
                                matched: if rest.is_empty() {
                                    keyword.to_string()
                                } else {
                                    rest
                                },
                                line: line_number,
                            });
                        }
                        break;
                    }
                }
                for (keyword, role) in [
                    ("catch", "catches"),
                    ("except", "catches"),
                    ("rescue", "catches"),
                ] {
                    if lower.contains(keyword) {
                        if request.error_types.is_empty()
                            || request
                                .error_types
                                .iter()
                                .any(|t| lower.contains(&t.to_ascii_lowercase()))
                        {
                            items.push(ErrorMatch {
                                symbol_id: symbol.id.clone(),
                                role: role.to_string(),
                                matched: keyword.to_string(),
                                line: line_number,
                            });
                        }
                        break;
                    }
                }
                if (lower.contains("recover") || lower.trim_start().starts_with('?'))
                    && (request.error_types.is_empty()
                        || request
                            .error_types
                            .iter()
                            .any(|t| lower.contains(&t.to_ascii_lowercase())))
                {
                    items.push(ErrorMatch {
                        symbol_id: symbol.id.clone(),
                        role: "handles".to_string(),
                        matched: "recover".to_string(),
                        line: line_number,
                    });
                }
            }
        }
        items.sort_by(|left, right| {
            left.symbol_id
                .cmp(&right.symbol_id)
                .then(left.line.cmp(&right.line))
                .then(left.matched.cmp(&right.matched))
        });
        build_page(items, &request.page)
    }

    /// `code.find_by_signature`: signature-shape search (top-level parameter
    /// count, return type substring, modifier keywords — documented
    /// heuristic, ADR-058).
    pub fn find_by_signature(
        &self,
        ctx: &RequestContext,
        request: &SignatureQuery,
    ) -> CodeResult<Page<Symbol>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let mut state = self.lock();
        self.ensure_revision(ctx, &mut state, &request.repository_id, &request.revision)?;
        let index = self.index_for(ctx, &state, &request.repository_id, &request.revision)?;

        let mut items: Vec<Symbol> = Vec::new();
        for symbol in index.symbols_in_path_order() {
            let Some(signature) = &symbol.signature else {
                continue;
            };
            let (param_count, return_type) = signature_shape(signature);
            if let Some(wanted) = request.param_count {
                if param_count != wanted {
                    continue;
                }
            }
            if let Some(wanted) = &request.return_type {
                if !return_type
                    .to_ascii_lowercase()
                    .contains(&wanted.to_ascii_lowercase())
                {
                    continue;
                }
            }
            let lower = signature.to_ascii_lowercase();
            if request.modifiers.iter().any(|modifier| {
                !lower
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|word| word == modifier.to_ascii_lowercase().as_str())
            }) {
                continue;
            }
            if self.authorizer.check_symbol(ctx, symbol).is_err() {
                continue;
            }
            items.push(symbol.clone());
        }
        build_page(items, &request.page)
    }

    /// `code.parse_file` (CAPI-39): parse one source file without indexing.
    ///
    /// A pure read over caller-supplied content: no revision is read or
    /// written. The language is the explicit `language` override when set,
    /// else the extension-derived one; a file with neither is a named
    /// `INVALID_ARGUMENT`, and an unported language is the parser's named
    /// `CAPABILITY_UNAVAILABLE`.
    pub fn parse_file(
        &self,
        ctx: &RequestContext,
        request: &ParseFile,
    ) -> CodeResult<ParsedSource> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.path.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "path",
                reason: "must be non-empty".into(),
            });
        }
        let language = request
            .language
            .as_deref()
            .map(str::trim)
            .filter(|language| !language.is_empty())
            .map(str::to_string)
            .or_else(|| SourceFile::new(&request.path, "").language())
            .ok_or_else(|| CodeError::InvalidArgument {
                field: "path",
                reason: "no language override and no recognised file extension".into(),
            })?;
        self.parser
            .parse(&request.path, &language, &request.content)
    }
}
