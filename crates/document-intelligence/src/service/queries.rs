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
            Page::of(index.blocks.clone(), &request.page)?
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
