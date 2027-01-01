//! Document block search.

use super::*;

impl DocumentService {
    /// `document.search`.
    pub fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchDocument,
    ) -> Result<Page<SearchHit>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        if request.tenant_id != ctx.scope.tenant_id || request.project_id != ctx.scope.project_id {
            return Err(DocumentError::CrossScopeDenied {
                requested: format!("{}/{}", request.tenant_id, request.project_id),
                actual: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            });
        }
        // ML-B3 (docs/UKMA_L0-L5_Multilingual_Plan.md): Unicode lowercase, not
        // ASCII — a query or block in German (`Ä`/`ä`), Turkish (`İ`), Japanese
        // or Chinese folds consistently. ASCII lowercasing left non-ASCII
        // terms unmatched against their own lowercased text.
        let terms: Vec<String> = request
            .query
            .split_whitespace()
            .map(|term| term.to_lowercase())
            .collect();
        if terms.is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "query",
                reason: "must contain at least one term".into(),
            });
        }
        let state = self.lock();
        let mut hits: Vec<SearchHit> = Vec::new();
        for index in state.documents.values() {
            if index.scope.tenant_id != ctx.scope.tenant_id
                || index.scope.project_id != ctx.scope.project_id
            {
                continue;
            }
            check_fresh(ctx, index)?;
            if !request.document_refs.is_empty()
                && !request.document_refs.contains(&index.document_id)
            {
                continue;
            }
            // ML-D1 (docs/UKMA_L0-L5_Multilingual_Plan.md): the language filter
            // (`document.search.languages` fulfillment — it was a silent no-op).
            // A document's language is the caller-declared `language_hint`,
            // normalised with the shallow ML-A2 rule (trim / lowercase /
            // `_`→`-`); matching is exact after normalisation (no prefix
            // matching — that is the `[WIRE]` deviation ML-A2 recorded, so
            // `zh` does not match a `zh-Hant` document). A document with **no**
            // hint has no language and never matches a language-filtered search
            // (fail-closed: the honest absence, never "matches everything").
            // Auto-detection is out of scope for this crate (no detector here;
            // "don't guess" — §12.1). An empty `languages` is a no-op (existing
            // callers are unaffected).
            if !request.languages.is_empty() {
                let doc_lang = index
                    .source
                    .language_hint
                    .as_deref()
                    .map(storage_ports::normalize_language_tag);
                let matches = doc_lang.as_deref().is_some_and(|doc_lang| {
                    request
                        .languages
                        .iter()
                        .any(|wanted| storage_ports::normalize_language_tag(wanted) == doc_lang)
                });
                if !matches {
                    continue;
                }
            }
            // Content metadata filter (ADR-108, S09): AND semantics — a
            // document matches only when it carries **all** of the requested
            // tags and **all** of the requested `key = value` pairs. An empty
            // filter is a no-op (existing callers are unaffected).
            if !request.tags.is_empty() && !request.tags.iter().all(|tag| index.tags.contains(tag))
            {
                continue;
            }
            if !request.attrs.is_empty()
                && !request
                    .attrs
                    .iter()
                    .all(|(key, value)| index.attrs.get(key).is_some_and(|stored| stored == value))
            {
                continue;
            }
            for block in &index.blocks {
                let Some(text) = block.text.as_deref() else {
                    continue;
                };
                if !request.block_kinds.is_empty() && !request.block_kinds.contains(&block.kind) {
                    continue;
                }
                let lower = text.to_lowercase();
                let matched = terms.iter().filter(|term| lower.contains(*term)).count();
                if matched == 0 {
                    continue;
                }
                hits.push(SearchHit {
                    document_id: index.document_id.clone(),
                    block_id: block.id.clone(),
                    kind: block.kind,
                    snippet: text.chars().take(200).collect(),
                    span: block.span.clone(),
                    score: ((matched * 100) / terms.len()) as u8,
                });
            }
        }
        hits.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.document_id.cmp(&right.document_id))
                .then_with(|| left.span.byte_start.cmp(&right.span.byte_start))
        });
        build_page(hits, &request.page)
    }

    // -- DAPI-07 -------------------------------------------------------------
}
