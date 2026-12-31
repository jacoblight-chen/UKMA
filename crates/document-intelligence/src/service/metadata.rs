//! S09 (ADR-108): content metadata — `document.set_tags`,
//! `document.batch_set_tags`, `document.set_attrs`.
//!
//! Invariants the code enforces:
//! - the tag list is capped at 32 per URI and an attribute value at 4 KiB;
//!   a violation is a named `RESOURCE_LIMIT` (never a silent truncation);
//! - the `ukma.*` prefix is reserved for the deployment: a user write to it
//!   is `INVALID_SCHEMA` (a schema violation, not a content judgement);
//! - a batch is 1..=50 URIs; a per-URI failure is **contained** — recorded in
//!   the per-URI report with its registered error code and the batch
//!   continues, so partial success is never silent;
//! - a metadata change advances the document's revision identity (the etag):
//!   tags/attrs live in the document's revision, so a snapshot committed
//!   afterwards points at a revision distinct from the untagged one
//!   (the S05 cross-check);
//! - writes are `document:index`-gated and own-scope: a foreign-tenant
//!   context is refused before any write (the reindex rule).

use super::*;
use crate::domain::{
    BatchSetDocTags, BatchSetDocTagsDocResult, BatchSetDocTagsResult, SetDocAttrs,
    SetDocAttrsResult, SetDocTags, SetDocTagsResult,
};

/// The maximum number of tags per document (ADR-108).
pub const MAX_TAGS_PER_URI: usize = 32;
/// The maximum attribute value size in bytes (ADR-108): 4 KiB.
pub const MAX_ATTR_VALUE_BYTES: usize = 4 * 1024;
/// The maximum number of URIs per `batch_set_tags` call (ADR-108).
pub const MAX_BATCH_URIS: usize = 50;
/// The reserved metadata prefix (ADR-108): owned by the deployment.
pub const RESERVED_PREFIX: &str = "ukma.";

impl DocumentService {
    // -- S09: content metadata ------------------------------------------------

    /// `document.set_tags` (DAPI-META-01): replace one document's tags.
    pub fn set_document_tags(
        &self,
        ctx: &RequestContext,
        request: &SetDocTags,
    ) -> Result<SetDocTagsResult> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        Self::validate_tags(&request.tags)?;
        let (etag, tags, changed) =
            Self::apply_tags(self.lock(), ctx, &request.document_id, &request.tags)?;
        if changed {
            // RM-E1: `document.set_tags` declares `document.tags.updated`.
            // Closed payload, §40.6 — ids and a count only, never the tags'
            // text. A no-op re-set publishes nothing: nothing was updated.
            self.publish(
                &ctx.scope,
                "document.tags.updated",
                &request.document_id,
                1,
                serde_json::json!({
                    "document_id": request.document_id,
                    "tags": tags.len(),
                }),
            );
        }
        Ok(SetDocTagsResult {
            document_id: request.document_id.clone(),
            tags,
            etag,
            changed,
        })
    }

    /// `document.batch_set_tags` (DAPI-BATCH-META-01): set tags for 1..=50
    /// documents in one call. A per-URI failure is contained (recorded with
    /// its registered error code; the batch continues) — partial success is
    /// never silent.
    pub fn batch_set_document_tags(
        &self,
        ctx: &RequestContext,
        request: &BatchSetDocTags,
    ) -> Result<BatchSetDocTagsResult> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        if request.entries.is_empty() || request.entries.len() > MAX_BATCH_URIS {
            return Err(DocumentError::ResourceLimit {
                detail: format!(
                    "the batch is {} URIs, the limit is 1..={MAX_BATCH_URIS}",
                    request.entries.len()
                ),
            });
        }
        // Schema-level failures reject the whole batch before any write: a
        // partial write of a malformed request is worse than a clean refusal.
        for entry in &request.entries {
            Self::validate_tags(&entry.tags)?;
        }
        let total = request.entries.len() as u32;
        let mut succeeded = 0u32;
        let mut results = Vec::with_capacity(request.entries.len());
        for entry in &request.entries {
            match Self::apply_tags(self.lock(), ctx, &entry.document_id, &entry.tags) {
                Ok((etag, tags, changed)) => {
                    succeeded += 1;
                    if changed {
                        // RM-E1: one `document.tags.updated` per document whose
                        // tags actually changed (closed payload, §40.6).
                        self.publish(
                            &ctx.scope,
                            "document.tags.updated",
                            &entry.document_id,
                            1,
                            serde_json::json!({
                                "document_id": entry.document_id,
                                "tags": tags.len(),
                                "batch": true,
                            }),
                        );
                    }
                    results.push(BatchSetDocTagsDocResult {
                        document_id: entry.document_id.clone(),
                        status: "ok".to_string(),
                        error: None,
                        tags: Some(tags),
                        etag: Some(etag),
                    });
                }
                Err(error) => {
                    // Contained: name the failure (its registered code) and
                    // continue with the remaining URIs.
                    results.push(BatchSetDocTagsDocResult {
                        document_id: entry.document_id.clone(),
                        status: "failed".to_string(),
                        error: Some(error.code().to_string()),
                        tags: None,
                        etag: None,
                    });
                }
            }
        }
        Ok(BatchSetDocTagsResult {
            total,
            succeeded,
            failed: total - succeeded,
            results,
        })
    }

    /// `document.set_attrs` (DAPI-ATTRS-01): replace one document's
    /// attributes (an empty map clears them).
    pub fn set_document_attrs(
        &self,
        ctx: &RequestContext,
        request: &SetDocAttrs,
    ) -> Result<SetDocAttrsResult> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        Self::validate_attrs(&request.attrs)?;
        let (etag, attr_count, changed) = {
            let mut state = self.lock();
            let index = state
                .documents
                .get_mut(&request.document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("document {}", request.document_id),
                })?;
            require_same_scope(ctx, &index.scope)?;
            let changed = index.attrs != request.attrs;
            let etag = if changed {
                index.metadata_revision += 1;
                index.attrs = request.attrs.clone();
                // The minted etag **is** the document's etag from now on:
                // a later no-op (and `get_document`) must return the same
                // revision identity, not the pre-metadata base.
                let etag = Self::metadata_etag(index);
                index.etag = etag.clone();
                etag
            } else {
                index.etag.clone()
            };
            (etag, request.attrs.len() as u32, changed)
        };
        if changed {
            // A changed attribute set is a committed mutation: persist the
            // new shape (a no-op write leaves the dirty set alone).
            let mut state = self.lock();
            state.dirty_docs.insert(request.document_id.clone());
            drop(state);
            // RM-E1: `document.set_attrs` declares `document.attrs.updated`.
            // Closed payload, §40.6 — ids and a count only, never a value.
            self.publish(
                &ctx.scope,
                "document.attrs.updated",
                &request.document_id,
                1,
                serde_json::json!({
                    "document_id": request.document_id,
                    "attrs": attr_count,
                }),
            );
        }
        Ok(SetDocAttrsResult {
            document_id: request.document_id.clone(),
            attr_count,
            etag,
            changed,
        })
    }

    // -- shared metadata core --------------------------------------------------

    /// The document's revision identity after a metadata change: the etag
    /// carries the metadata revision, so a changed metadata set (and only a
    /// changed one) moves the revision.
    pub(super) fn metadata_etag(index: &DocIndex) -> String {
        format!(
            "\"etag-{}-{}-m{}\"",
            index.document_id,
            index.blocks.len(),
            index.metadata_revision
        )
    }

    /// Apply a tag set to one in-scope document: `NotFound` for a missing
    /// document (the batch contains it), the etag and the stored (sorted)
    /// tag list on success. A write of the same set is a no-op: the etag is
    /// unchanged.
    fn apply_tags(
        mut state: std::sync::MutexGuard<'_, ServiceState>,
        ctx: &RequestContext,
        document_id: &str,
        tags: &[String],
    ) -> Result<(String, Vec<String>, bool)> {
        let index =
            state
                .documents
                .get_mut(document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("document {document_id}"),
                })?;
        require_same_scope(ctx, &index.scope)?;
        let new_tags: BTreeSet<String> = tags.iter().cloned().collect();
        let changed = index.tags != new_tags;
        let etag = if changed {
            index.metadata_revision += 1;
            index.tags = new_tags;
            // The minted etag **is** the document's etag from now on: a
            // later no-op (and `get_document`) must return the same
            // revision identity, not the pre-metadata base.
            let etag = Self::metadata_etag(index);
            index.etag = etag.clone();
            etag
        } else {
            index.etag.clone()
        };
        let stored: Vec<String> = index.tags.iter().cloned().collect();
        if changed {
            // A changed tag set is a committed mutation: persist the new
            // shape (a no-op write leaves the dirty set alone).
            state.dirty_docs.insert(document_id.to_string());
        }
        Ok((etag, stored, changed))
    }

    /// The tag cap, the non-empty rule and the reserved prefix (T1).
    fn validate_tags(tags: &[String]) -> Result<()> {
        if tags.is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "tags",
                reason: "must carry at least one tag".to_string(),
            });
        }
        if tags.len() > MAX_TAGS_PER_URI {
            return Err(DocumentError::ResourceLimit {
                detail: format!(
                    "the tag list is {} entries, the limit is {MAX_TAGS_PER_URI}",
                    tags.len()
                ),
            });
        }
        for tag in tags {
            if tag.is_empty() {
                return Err(DocumentError::InvalidArgument {
                    field: "tags",
                    reason: "an empty tag".to_string(),
                });
            }
            if tag.starts_with(RESERVED_PREFIX) {
                return Err(DocumentError::ReservedPrefix { key: tag.clone() });
            }
        }
        Ok(())
    }

    /// The non-empty key rule, the reserved prefix and the 4 KiB value cap
    /// (T1).
    fn validate_attrs(attrs: &std::collections::BTreeMap<String, String>) -> Result<()> {
        for (key, value) in attrs {
            if key.is_empty() {
                return Err(DocumentError::InvalidArgument {
                    field: "attrs",
                    reason: "an empty key".to_string(),
                });
            }
            if key.starts_with(RESERVED_PREFIX) {
                return Err(DocumentError::ReservedPrefix { key: key.clone() });
            }
            if value.len() > MAX_ATTR_VALUE_BYTES {
                return Err(DocumentError::ResourceLimit {
                    detail: format!(
                        "attribute `{key}` is {} bytes, the limit is {MAX_ATTR_VALUE_BYTES}",
                        value.len()
                    ),
                });
            }
        }
        Ok(())
    }
}
