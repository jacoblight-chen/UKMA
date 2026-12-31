//! Revision comparison, invalidation and source spans.

use super::*;

impl DocumentService {
    /// `document.compare_revisions`.
    pub fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &DocumentRevisionDiff,
    ) -> Result<DocDiff> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let from = lookup_document(ctx, &state, &request.from)?;
        let to = lookup_document(ctx, &state, &request.to)?;
        if from.source.source_uri != to.source.source_uri {
            return Err(DocumentError::SourceRevisionMismatch {
                requested: request.from.clone(),
                actual: request.to.clone(),
            });
        }
        let key = |block: &DocumentBlock| -> (BlockKind, String) {
            (block.kind, block.text.clone().unwrap_or_default())
        };
        let mut changes: Vec<DocChange> = Vec::new();
        let from_blocks: Vec<&DocumentBlock> = from.blocks.iter().collect();
        let to_blocks: Vec<&DocumentBlock> = to.blocks.iter().collect();
        let mut matched_to: Vec<bool> = vec![false; to_blocks.len()];

        for old in &from_blocks {
            let key_old = key(old);
            match to_blocks
                .iter()
                .enumerate()
                .find(|(position, new)| !matched_to[*position] && key(new) == key_old)
            {
                Some((position, new)) => {
                    matched_to[position] = true;
                    if old.order != new.order {
                        changes.push(DocChange {
                            kind: DocChangeKind::Moved,
                            old: Some((*old).clone()),
                            new: Some((*new).clone()),
                            evidence: vec![old.id.clone(), new.id.clone()],
                        });
                    }
                }
                None => changes.push(DocChange {
                    kind: DocChangeKind::Removed,
                    old: Some((*old).clone()),
                    new: None,
                    evidence: vec![old.id.clone()],
                }),
            }
        }
        for (position, new) in to_blocks.iter().enumerate() {
            if matched_to[position] {
                continue;
            }
            changes.push(DocChange {
                kind: DocChangeKind::Added,
                old: None,
                new: Some((*new).clone()),
                evidence: vec![new.id.clone()],
            });
        }
        // a same-position text change is a modification, not add+remove
        let removed: Vec<usize> = changes
            .iter()
            .enumerate()
            .filter(|(_, change)| change.kind == DocChangeKind::Removed)
            .map(|(position, _)| position)
            .collect();
        for position in removed {
            let old = changes[position]
                .old
                .clone()
                .unwrap_or_else(|| DocumentBlock {
                    id: String::new(),
                    kind: BlockKind::Other,
                    text: None,
                    parent_id: None,
                    order: 0,
                    span: Span::new(1, 1, 0, 0),
                    level: None,
                    language: None,
                    parse_status: ParseStatus::Complete,
                });
            let replacement = changes.iter().position(|change| {
                change.kind == DocChangeKind::Added
                    && change
                        .new
                        .as_ref()
                        .map(|new| new.order == old.order && new.kind == old.kind)
                        .unwrap_or(false)
            });
            if let Some(replacement_position) = replacement {
                let new = changes[replacement_position].new.clone();
                changes[position] = DocChange {
                    kind: DocChangeKind::Modified,
                    old: Some(old),
                    new: new.clone(),
                    evidence: new.map(|block| vec![block.id]).unwrap_or_default(),
                };
                changes.remove(replacement_position);
            }
        }
        changes.sort_by(|left, right| {
            let left_order = left
                .old
                .as_ref()
                .or(left.new.as_ref())
                .map(|block| block.order)
                .unwrap_or(0);
            let right_order = right
                .old
                .as_ref()
                .or(right.new.as_ref())
                .map(|block| block.order)
                .unwrap_or(0);
            (left_order, left.kind as u8).cmp(&(right_order, right.kind as u8))
        });
        let completeness = if from.completeness == DocCompleteness::Complete
            && to.completeness == DocCompleteness::Complete
        {
            "complete"
        } else {
            "partial"
        };
        Ok(DocDiff {
            from: request.from.clone(),
            to: request.to.clone(),
            changes,
            completeness: completeness.to_string(),
        })
    }

    // -- DAPI-13 -------------------------------------------------------------

    /// `document.invalidate_revision` — stale, never delete.
    pub fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateDocumentRevision,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX_ADMIN)?;
        let mut state = self.lock();
        let index = state
            .documents
            .get_mut(&request.document_id)
            .ok_or_else(|| DocumentError::NotFound {
                resource: format!("document {}", request.document_id),
            })?;
        require_same_scope(ctx, &index.scope)?;
        if index.etag != request.expected_etag {
            return Err(DocumentError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: index.etag.clone(),
            });
        }
        let changed = !index.stale;
        index.stale = true;
        let next_etag = format!("\"stale-{}\"", index.generation);
        index.etag = next_etag.clone();
        let events = if changed {
            vec!["document.revision.stale".to_string()]
        } else {
            Vec::new()
        };
        let generation = index.generation.clone();
        let document_id = request.document_id.clone();
        drop(state);
        // RM-E1: the receipt already named `document.revision.stale` when the
        // state actually changed; the event now also travels on the durable
        // outbox (closed payload, §40.6 — ids and shape only).
        if changed {
            self.publish(
                &ctx.scope,
                "document.revision.stale",
                &document_id,
                1,
                serde_json::json!({
                    "document_id": document_id,
                    "generation": generation,
                }),
            );
        }
        Ok(ChangeReceipt {
            resource_id: document_id,
            etag: next_etag,
            changed,
            events,
        })
    }

    // -- DAPI-14 -------------------------------------------------------------

    /// `document.get_source_span`.
    pub fn get_source_span(
        &self,
        ctx: &RequestContext,
        request: &GetSourceSpan,
    ) -> Result<SourceSpanView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.span.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let end = request.span.byte_end.min(index.artifact.len() as u64);
        if request.span.byte_start > index.artifact.len() as u64 {
            return Err(DocumentError::InvalidArgument {
                field: "span",
                reason: "span starts past the end of the artifact".into(),
            });
        }
        let length = end.saturating_sub(request.span.byte_start);
        let redacted = self
            .authorizer
            .redact(ctx, &index.document_id, &request.span)
            || length > request.max_bytes;
        let text = if redacted {
            None
        } else {
            let slice = &index.artifact[request.span.byte_start as usize..end as usize];
            Some(String::from_utf8_lossy(slice).to_string())
        };
        Ok(SourceSpanView {
            text,
            artifact_ref: index.source.artifact_ref.clone(),
            span: request.span.clone(),
            redacted,
        })
    }

    // -- extraction ----------------------------------------------------------
}
