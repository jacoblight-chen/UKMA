//! Document retrieval, manifest and parse preview.

use super::*;

impl DocumentService {
    /// `document.get_document`.
    pub fn get_document(
        &self,
        ctx: &RequestContext,
        request: &GetDocument,
    ) -> Result<DocumentView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let blocks = if request.include_blocks {
            build_page(index.blocks.clone(), &request.page)?
        } else {
            Page {
                items: Vec::new(),
                next_cursor: None,
            }
        };
        Ok(DocumentView {
            document_id: index.document_id.clone(),
            source: index.source.clone(),
            blocks,
            completeness: index.completeness.as_str().to_string(),
            etag: index.etag.clone(),
            media: index.media.clone(),
            tags: index.tags.iter().cloned().collect(),
            attrs: index.attrs.clone(),
        })
    }

    /// `document.download` — the download descriptor of one document's
    /// original artifact bytes (the OpenViking `download` parity). Read-only,
    /// `document:read`-gated. UKMA is content-addressed: the descriptor names
    /// the content address (`content_hash` / `artifact_ref`), the exact byte
    /// length and the media type, so a caller can fetch the bytes through
    /// whatever content surface the deployment exposes (WebDAV GET,
    /// `ArtifactPort::get`) instead of a presigned URL.
    pub fn download(
        &self,
        ctx: &RequestContext,
        request: &DocumentDownload,
    ) -> Result<DocumentDownloadView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let filename = index
            .source
            .source_uri
            .rsplit('/')
            .next()
            .filter(|segment| !segment.is_empty())
            .unwrap_or(index.document_id.as_str())
            .to_string();
        Ok(DocumentDownloadView {
            document_id: index.document_id.clone(),
            filename,
            media_type: index.source.media_type.clone(),
            size_bytes: index.artifact.len() as u64,
            content_hash: index.source.content_hash.clone(),
            artifact_ref: index.source.artifact_ref.clone(),
            etag: index.etag.clone(),
        })
    }

    /// `document.layers` (tripstream C1, ADR-090): the L0/L1/L2 layers of
    /// one parsed document. L0 is the document's first heading joined with
    /// its first paragraph, bounded (200 chars, word boundary); L1 is the
    /// first heading plus successive paragraphs, bounded (1000 chars, word
    /// boundary); L2 is the full block text in document order. A `None`
    /// level returns all three; a `Some(level)` returns only that layer.
    /// Read-only, `document:read`-gated.
    pub fn document_layers(
        &self,
        ctx: &RequestContext,
        request: &DocumentLayers,
    ) -> Result<DocumentLayersResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        // Text-bearing blocks in document order.
        let texts: Vec<&str> = index
            .blocks
            .iter()
            .filter_map(|block| block.text.as_deref())
            .collect();
        let (first_heading, first_paragraph): (Option<&str>, Option<&str>) = (
            index
                .blocks
                .iter()
                .find(|block| block.kind == BlockKind::Heading)
                .and_then(|block| block.text.as_deref()),
            index
                .blocks
                .iter()
                .find(|block| block.kind == BlockKind::Paragraph)
                .and_then(|block| block.text.as_deref()),
        );
        let level = request.level;
        let includes_l0 = level.is_none_or(|level| level == ContextLevel::Abstract);
        let includes_l1 = level.is_none_or(|level| level == ContextLevel::Overview);
        let includes_l2 = level.is_none_or(|level| level == ContextLevel::Detail);
        // L0: heading + first paragraph, one line, 200 chars, word boundary.
        let abstract_line = match (first_heading, first_paragraph) {
            (Some(heading), Some(paragraph)) => {
                Some(bounded_join(heading, paragraph, ABSTRACT_MAX_CHARS))
            }
            (Some(heading), None) => Some(bounded_cut(heading, ABSTRACT_MAX_CHARS)),
            (None, Some(paragraph)) => Some(bounded_cut(paragraph, ABSTRACT_MAX_CHARS)),
            (None, None) => None,
        };
        // L1: first heading + successive text blocks, 1000 chars, word
        // boundary (the upstream `.overview.md` layer, clean-room port).
        let mut joined = String::new();
        let push = |text: &str, joined: &mut String| {
            let combined = if joined.is_empty() {
                text.to_string()
            } else {
                format!("{joined} {text}")
            };
            *joined = bounded_cut(&combined, OVERVIEW_MAX_CHARS);
        };
        if let Some(heading) = first_heading {
            push(heading, &mut joined);
        }
        for text in &texts {
            if joined.len() >= OVERVIEW_MAX_CHARS {
                break;
            }
            push(text, &mut joined);
        }
        let overview = if joined.trim().is_empty() {
            None
        } else {
            Some(joined)
        };
        // L2: the full block text in document order.
        let content = (!texts.is_empty()).then(|| texts.join("\n\n"));
        Ok(DocumentLayersResult {
            document_id: request.document_id.clone(),
            level,
            abstract_line: includes_l0.then_some(abstract_line).flatten(),
            overview: includes_l1.then_some(overview).flatten(),
            content: includes_l2.then_some(content).flatten(),
            block_count: index.blocks.len() as u32,
        })
    }

    /// Parser identity, diagnostics and completeness of a committed document.
    pub fn document_manifest(
        &self,
        ctx: &RequestContext,
        document_id: &str,
    ) -> Result<DocumentManifest> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, document_id)?;
        Ok(DocumentManifest {
            document_id: index.document_id.clone(),
            parser_id: index.parser_id.clone(),
            parser_version: index.parser_version.clone(),
            completeness: index.completeness.as_str().to_string(),
            block_count: index.blocks.len() as u32,
            partial_ratio: index.partial_ratio(),
            diagnostics: index.diagnostics.clone(),
            etag: index.etag.clone(),
            generation: index.generation.clone(),
            media: index.media.clone(),
        })
    }

    // -- DAPI-05 -------------------------------------------------------------

    /// `document.parse_preview` — parse without persisting anything.
    pub fn parse_preview(
        &self,
        ctx: &RequestContext,
        request: &ParsePreview,
    ) -> Result<crate::domain::ParsedDocument> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_PREVIEW_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_PREVIEW_BYTES,
            });
        }
        let limits = ParseLimits {
            max_bytes: request.max_bytes.min(MAX_PREVIEW_BYTES),
            include_images: true,
        };
        let output = self.parser.parse(&request.source, &bytes, &limits)?;
        Ok(output.document)
    }

    // -- DAPI-06 -------------------------------------------------------------
}

/// Maximum length of an L0 abstract, in characters (ADR-090; mirrors
/// `memory-domain`'s `ABSTRACT_MAX_CHARS`).
const ABSTRACT_MAX_CHARS: usize = 200;
/// Maximum length of an L1 overview, in characters (ADR-090; mirrors
/// `memory-domain`'s `OVERVIEW_MAX_CHARS`).
const OVERVIEW_MAX_CHARS: usize = 1_000;

/// Cut `text` at a word boundary at or before `limit` chars (never
/// mid-token; ADR-090 INV).
fn bounded_cut(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    // Back off to the last whitespace at or before the boundary.
    let cut = text[..end].chars().rev().position(char::is_whitespace);
    let cut = match cut {
        Some(offset) => end - offset,
        None => end,
    };
    text[..cut].trim_end().to_string()
}

/// Join two pieces with a space, then cut (ADR-090 INV).
fn bounded_join(a: &str, b: &str, limit: usize) -> String {
    let joined = format!("{} {}", a.trim(), b.trim());
    bounded_cut(&joined, limit)
}

#[cfg(test)]
mod tests {
    use super::{bounded_cut, bounded_join};

    #[test]
    fn layers_bounded_cut_at_word_boundary() {
        let text = "alpha beta gamma delta epsilon";
        let cut = bounded_cut(text, 13);
        assert!(cut.len() <= 13);
        assert!(
            cut.ends_with('a') || cut.is_empty(),
            "cut at a word boundary, got `{cut}`"
        );
        assert!(!cut.ends_with(' '), "no trailing space, got `{cut}`");
    }

    #[test]
    fn layers_bounded_cut_short_text_is_untouched() {
        assert_eq!(bounded_cut("hello", 100), "hello");
    }

    #[test]
    fn layers_bounded_join_cuts_the_join() {
        let joined = bounded_join("alpha beta", "gamma delta", 13);
        assert!(joined.len() <= 13, "got `{joined}`");
        assert!(
            joined.starts_with("alpha"),
            "the heading leads, got `{joined}`"
        );
    }
}
