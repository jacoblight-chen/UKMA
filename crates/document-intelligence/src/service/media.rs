//! Media description and derivation indexing (ADR-073).

use super::*;

impl DocumentService {
    /// `document.describe_media` ? derive text from a media artifact (ADR-073).
    ///
    /// The order of the checks is the contract: the capability is resolved before
    /// anything is read, so a deployment with no OCR never touches the bytes of
    /// an image it cannot describe, and a caller learns `CAPABILITY_UNAVAILABLE`
    /// rather than receiving an empty document.
    pub fn describe_media(
        &self,
        ctx: &RequestContext,
        request: &DescribeMedia,
    ) -> Result<MediaDescription> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let capability = MediaCapability::parse(request.capability.trim()).ok_or_else(|| {
            DocumentError::InvalidArgument {
                field: "capability",
                reason: "must be one of `ocr`, `transcription`, `description`".into(),
            }
        })?;
        require_accepted(capability, &request.source.media_type)?;

        let (Some(provider), Some(artifacts)) = (self.media.as_ref(), self.derived.as_ref()) else {
            // No provider is wired: an empty string would look like a successful
            // read of a blank image, which is the failure mode ADR-073 forbids.
            return Err(capability_unavailable(capability));
        };
        if !provider.supports(capability) {
            return Err(capability_unavailable(capability));
        }

        let ceiling = request.max_cost_units.unwrap_or(DEFAULT_MAX_COST_UNITS);
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_MEDIA_BYTES,
            });
        }

        let spec = MediaSpec {
            capability,
            media_type: &request.source.media_type,
            language_hint: request.source.language_hint.as_deref(),
            max_cost_units: ceiling,
        };
        let derivation = provider.describe(&spec, &bytes)?;
        if derivation.cost_units > ceiling {
            return Err(DocumentError::CostCeilingExceeded {
                ceiling,
                actual: derivation.cost_units,
            });
        }
        if derivation.text.trim().is_empty() {
            return Err(DocumentError::SourceParseFailed {
                message: format!(
                    "the `{}` provider ({}) returned no text",
                    capability.as_str(),
                    derivation.provider
                ),
            });
        }

        let artifact_ref =
            derived_artifact_ref(&request.source.content_hash, capability, &derivation.model);
        let derived_hash = artifacts.put_text(&artifact_ref, &derivation.text)?;
        let produced_at = rfc3339_utc(now_secs());
        let provenance = MediaProvenance {
            capability: capability.as_str().to_string(),
            provider: derivation.provider.clone(),
            model: derivation.model.clone(),
            source_hash: request.source.content_hash.clone(),
            artifact_ref: artifact_ref.clone(),
            produced_at: produced_at.clone(),
        };
        // Index the derivation, so "did the OCR text become searchable?" has an
        // answer: it is a document like any other, with its provenance recorded
        // rather than inferred from the text.
        let document_id =
            self.index_derivation(ctx, &artifact_ref, &derivation.text, provenance)?;
        Ok(MediaDescription {
            capability: capability.as_str().to_string(),
            document_id,
            truncated: derivation.truncated,
            text: derivation.text,
            artifact_ref,
            derived_hash,
            source_hash: request.source.content_hash.clone(),
            derived_media_type: capability.derived_media_type().to_string(),
            provider: derivation.provider,
            model: derivation.model,
            cost_units: derivation.cost_units,
            produced_at,
        })
    }

    /// Parse a derivation as markdown and publish it into the document index.
    fn index_derivation(
        &self,
        ctx: &RequestContext,
        artifact_ref: &str,
        text: &str,
        provenance: MediaProvenance,
    ) -> Result<String> {
        let (_, project) = (ctx.scope.tenant_id.as_str(), ctx.scope.project_id.as_str());
        let source = DocumentSource {
            source_uri: format!("ukma://{project}/derived/{artifact_ref}"),
            media_type: "text/markdown".to_string(),
            content_hash: format!("sha256:{}", crate::media::sha256_hex(text.as_bytes())),
            revision: provenance.produced_at.clone(),
            language_hint: None,
            artifact_ref: artifact_ref.to_string(),
        };
        let limits = ParseLimits {
            max_bytes: MAX_PREVIEW_BYTES,
            include_images: false,
        };
        let parsed = self.parser.parse(&source, text.as_bytes(), &limits)?;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let etag = format!(
            "\"etag-{}-{}\"",
            parsed.document.document_id,
            parsed.document.blocks.len()
        );
        // The derived document is live state like any other: mark it for the
        // persistence flush.
        state.dirty_docs.insert(parsed.document.document_id.clone());
        state.documents.insert(
            parsed.document.document_id.clone(),
            DocIndex {
                scope: ctx.scope.clone(),
                document_id: parsed.document.document_id.clone(),
                source,
                blocks: parsed.document.blocks.clone(),
                diagnostics: parsed.document.diagnostics.clone(),
                anchors: parsed.anchors.clone(),
                links: parsed.links.clone(),
                completeness: parsed.document.completeness,
                parser_id: parsed.document.parser_id.clone(),
                parser_version: parsed.document.parser_version.clone(),
                requirements: BTreeMap::new(),
                etag,
                stale: false,
                generation: format!("gen-derived-{sequence}"),
                artifact: text.as_bytes().to_vec(),
                media: Some(provenance),
                tags: BTreeSet::new(),
                attrs: BTreeMap::new(),
                unparsed_count: parsed
                    .document
                    .blocks
                    .iter()
                    .filter(|b| b.parse_status != ParseStatus::Complete)
                    .count() as u32,
                metadata_revision: 0,
            },
        );
        Ok(parsed.document.document_id)
    }
}
