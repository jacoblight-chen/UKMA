//! Complexity reporting.

use super::*;

impl CodeIntelligenceService {
    /// `code.analyze_complexity`: deterministic keyword-based cyclomatic
    /// complexity with a breakdown. The heuristics are registered in ADR-058:
    /// `if/else/match/switch/when/case` count as branches, loop keywords as
    /// loops, and exception keywords as exception handling; nesting is the
    /// maximum brace depth.
    pub fn analyze_complexity(
        &self,
        ctx: &RequestContext,
        request: &ComplexityQuery,
    ) -> CodeResult<Vec<ComplexityReport>> {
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

        let mut candidates: Vec<&Symbol> = index
            .symbols
            .values()
            .filter(|s| matches!(s.kind, SymbolKind::Function | SymbolKind::Method))
            .collect();
        if !request.symbol_ids.is_empty() {
            candidates.retain(|s| request.symbol_ids.contains(&s.id));
        }
        candidates.sort_by(|left, right| left.id.cmp(&right.id));
        if request.symbol_ids.is_empty() {
            candidates.truncate(request.max_results as usize);
        }

        let mut items: Vec<ComplexityReport> = Vec::new();
        for symbol in candidates {
            self.authorizer.check_symbol(ctx, symbol)?;
            let body = slice_lines(
                index
                    .sources
                    .get(path_of(&symbol.definition))
                    .map(String::as_str)
                    .unwrap_or_default(),
                symbol.definition.line_start,
                symbol.definition.line_end,
            );
            items.push(complexity_report(symbol, &body));
        }
        Ok(items)
    }
}
