//! Document source listing and removal (DAPI-15 tombstones).

use super::*;

impl DocumentService {
    /// `document.list_doc_sources`.
    pub fn list_doc_sources(
        &self,
        ctx: &RequestContext,
        request: &ListDocSources,
    ) -> Result<Page<DocSourceSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let mut items: Vec<DocSourceSummary> = Vec::new();
        for index in state.documents.values() {
            if index.scope.tenant_id != ctx.scope.tenant_id
                || index.scope.project_id != ctx.scope.project_id
            {
                continue;
            }
            items.push(DocSourceSummary {
                document_id: index.document_id.clone(),
                source_uri: index.source.source_uri.clone(),
                media_type: index.source.media_type.clone(),
                revision: index.source.revision.clone(),
                language_hint: index.source.language_hint.clone(),
                parser_id: index.parser_id.clone(),
                block_count: index.blocks.len() as u32,
                stale: index.stale,
            });
        }
        items.sort_by(|left, right| left.document_id.cmp(&right.document_id));
        build_page(items, &request.page)
    }

    /// `document.remove_source` (DAPI-15): remove an ingested document
    /// source. Durable tombstone semantics (mirrors `memory.forget`):
    /// - the removal is idempotent per idempotency key (replay returns the
    ///   recorded receipt with `deleted = false`);
    /// - a repeated removal without the key is `ALREADY_DELETED`;
    /// - a queued/running job on the document is `DELETION_BLOCKED`.
    pub fn remove_source(
        &self,
        ctx: &RequestContext,
        request: &RemoveDocSource,
    ) -> Result<DocDeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX_ADMIN)?;
        if request.document_id.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "document_id",
                reason: "must be non-empty".into(),
            });
        }
        let mut hasher = Sha256::new();
        hasher.update(b"remove_source|");
        hasher.update(request.document_id.as_bytes());
        let fingerprint: String = hasher
            .finalize()
            .iter()
            .take(12)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut state = self.lock();

        // Idempotent replay: same key + same fingerprint -> the tombstone is
        // the source of truth for the receipt.
        if let Some(key) = &ctx.idempotency_key {
            match state.idempotency.get(key) {
                Some((stored, _)) if stored == &fingerprint => {
                    let tombstone = state.removed.get(&request.document_id).ok_or_else(|| {
                        DocumentError::NotFound {
                            resource: format!("document {}", request.document_id),
                        }
                    })?;
                    if tombstone.scope.tenant_id != ctx.scope.tenant_id
                        || tombstone.scope.project_id != ctx.scope.project_id
                    {
                        return Err(DocumentError::NotFound {
                            resource: format!("document {}", request.document_id),
                        });
                    }
                    return Ok(DocDeletionReceipt {
                        document_id: request.document_id.clone(),
                        removed_blocks: tombstone.block_count,
                        deleted: false,
                    });
                }
                Some(_) => return Err(DocumentError::IdempotencyConflict { key: key.clone() }),
                None => {}
            }
        }

        // A tombstoned document: the cross-scope check preserves tenant
        // isolation (cross-scope callers see NOT_FOUND, never the tombstone).
        if let Some(tombstone) = state.removed.get(&request.document_id) {
            if tombstone.scope.tenant_id != ctx.scope.tenant_id
                || tombstone.scope.project_id != ctx.scope.project_id
            {
                return Err(DocumentError::NotFound {
                    resource: format!("document {}", request.document_id),
                });
            }
            return Err(DocumentError::AlreadyDeleted {
                document_id: request.document_id.clone(),
            });
        }
        let index =
            state
                .documents
                .get(&request.document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("document {}", request.document_id),
                })?;
        if index.scope.tenant_id != ctx.scope.tenant_id
            || index.scope.project_id != ctx.scope.project_id
        {
            // Cross-scope: existence is never leaked.
            return Err(DocumentError::NotFound {
                resource: format!("document {}", request.document_id),
            });
        }
        // A queued/running re-ingest of the same artifact blocks the removal
        // (its commit would resurrect the document).
        let artifact_ref = index.source.artifact_ref.clone();
        let blocked = state.job_requests.iter().any(|(job_id, request)| {
            if request.source.artifact_ref != artifact_ref {
                return false;
            }
            state
                .jobs
                .get(job_id)
                .map(|job| {
                    matches!(
                        job.stage,
                        Stage::Queued
                            | Stage::Parsing
                            | Stage::Extracting
                            | Stage::Resolving
                            | Stage::Staging
                            | Stage::Committing
                            | Stage::Indexing
                    )
                })
                .unwrap_or(false)
        });
        if blocked {
            return Err(DocumentError::DeletionBlocked {
                document_id: request.document_id.clone(),
            });
        }

        let block_count = index.blocks.len() as u32;
        let scope = index.scope.clone();
        state.documents.remove(&request.document_id);
        state.sequence += 1;
        // The removal is a committed mutation: the tombstone must reach the
        // persistence port so a restart does not resurrect the document.
        state
            .dirty_removed
            .insert(request.document_id.clone(), scope.clone());
        state.removed.insert(
            request.document_id.clone(),
            RemovedDoc { scope, block_count },
        );
        if let Some(key) = &ctx.idempotency_key {
            state
                .idempotency
                .insert(key.clone(), (fingerprint, String::new()));
        }
        Ok(DocDeletionReceipt {
            document_id: request.document_id.clone(),
            removed_blocks: block_count,
            deleted: true,
        })
    }

    // -- DAPI-18 -------------------------------------------------------------
}
