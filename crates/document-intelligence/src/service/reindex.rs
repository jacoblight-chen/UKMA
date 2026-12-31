//! S08: `document.reindex` (synchronous, one document) and `system.reindex`
//! (job-based, checkpointed, cancellable system-wide reindex).
//!
//! Invariants the code enforces:
//! - `vector` mode re-parses the retained artifact bytes (no source read);
//!   `semantic`/`full` read the source and **fail closed** — a missing source
//!   is `SourceUnavailable`, never silently skipped;
//! - in a system reindex a per-document failure is contained: it is recorded and
//!   counted, and the walk continues with the remaining documents (never silent);
//! - the system reindex walks in-scope documents in `document_id` order, records
//!   a resume checkpoint, and honours the external cancel gate (it stops before
//!   the next document and leaves the job `Cancelled`).

use super::*;

/// Content metadata retained across a reindex (ADR-108): a reparse must
/// not drop it, and when it is present the re-indexed document's etag
/// carries the metadata revision, so the revision identity keeps
/// reflecting the metadata state.
#[derive(Clone)]
struct RetainedMetadata {
    tags: BTreeSet<String>,
    attrs: BTreeMap<String, String>,
    metadata_revision: u64,
}

impl DocumentService {
    // -- S08: reindex ---------------------------------------------------------

    /// `document.reindex` (DAPI-REINDEX-01): synchronously re-derive one indexed
    /// document. No job; the caller gets the result directly.
    pub fn document_reindex(
        &self,
        ctx: &RequestContext,
        request: &ReindexDocument,
    ) -> Result<ReindexResult> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        // Read the source, the previous content hash, the retained artifact
        // (for `vector` mode), the content metadata (it survives the reindex,
        // ADR-108) and the document's own scope before re-parsing.
        let (scope, source, old_content_hash, retained, metadata) = {
            let state = self.lock();
            let doc = state.documents.get(&request.document_id).ok_or_else(|| {
                DocumentError::NotFound {
                    resource: request.document_id.clone(),
                }
            })?;
            require_same_scope(ctx, &doc.scope)?;
            (
                doc.scope.clone(),
                doc.source.clone(),
                Self::content_hash(&doc.blocks),
                Some(doc.artifact.clone()),
                RetainedMetadata {
                    tags: doc.tags.clone(),
                    attrs: doc.attrs.clone(),
                    metadata_revision: doc.metadata_revision,
                },
            )
        };
        let (content_hash, block_count, generation) = self.reparse(
            &scope,
            &request.document_id,
            &source,
            request.mode,
            retained,
            metadata,
        )?;
        let changed = old_content_hash != content_hash;
        let result = ReindexResult {
            document_id: request.document_id.clone(),
            generation,
            mode: Self::mode_name(request.mode),
            block_count,
            changed,
            content_hash,
        };
        // RM-E1: `document.reindex` declares `document.index.rebuilt`. Closed
        // payload, §40.6 — ids, counts and the content hash, never the text.
        self.publish(
            &ctx.scope,
            "document.index.rebuilt",
            &result.document_id,
            1,
            serde_json::json!({
                "document_id": result.document_id,
                "generation": result.generation,
                "mode": result.mode,
                "block_count": result.block_count,
                "changed": result.changed,
                "content_hash": result.content_hash,
            }),
        );
        Ok(result)
    }

    /// `system.reindex` (SYS-REINDEX-01): re-derive every in-scope document.
    /// Job-based; walks in `document_id` order, records a checkpoint, and
    /// honours the external cancel gate.
    ///
    /// The synchronous convenience form: [`Self::begin_system_reindex`]
    /// submits the job and [`Self::complete_system_reindex`] walks it on the
    /// calling thread. The gateway runs the two halves apart (the receipt goes
    /// back immediately, the walk runs in the background) so a concurrent
    /// `system.cancel_job` can reach the job while it runs.
    pub fn system_reindex(
        &self,
        ctx: &RequestContext,
        request: &ReindexSystem,
    ) -> Result<ReindexReport> {
        let receipt = self.begin_system_reindex(ctx, request)?;
        let job_id = receipt.job_id.clone();
        self.complete_system_reindex(ctx, &job_id, request.mode)
    }

    /// `system.reindex` (SYS-REINDEX-01), first half: submit the job, snapshot
    /// the in-scope documents, and return the receipt (`state: "running"`).
    ///
    /// Starting a job resets the external cancel gate: a cancel that stopped a
    /// previous walk must not leak into this one. One service walks one system
    /// reindex at a time — a second `begin` while a walk runs replaces the
    /// pending list under its own job id and re-arms the gate.
    pub fn begin_system_reindex(
        &self,
        ctx: &RequestContext,
        request: &ReindexSystem,
    ) -> Result<ReindexReport> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        // Submit the job and collect the in-scope documents (in id order — the
        // `documents` map is a `BTreeMap`, so iteration is already sorted).
        let (job_id, in_scope) = {
            let mut state = self.lock();
            let job_id = format!("reindex-{}", state.next_sequence());
            state.jobs.submit(&job_id, "system.reindex");
            // Register the job's scope so the reindex job is introspectable
            // (and its final stage observable) like any other job.
            state.job_scopes.insert(job_id.clone(), ctx.scope.clone());
            let in_scope: Vec<String> = state
                .documents
                .iter()
                .filter(|(_, doc)| Self::scope_in(ctx, &doc.scope))
                .map(|(id, _)| id.clone())
                .collect();
            state
                .pending_reindexes
                .insert(job_id.clone(), in_scope.clone());
            (job_id, in_scope)
        };
        // A fresh walk starts with the gate cleared.
        if let Some(gate) = &self.cancel {
            gate.store(false, Ordering::SeqCst);
        }
        let _ = request;
        Ok(ReindexReport {
            job_id,
            total: in_scope.len() as u32,
            state: "running".to_string(),
            ..ReindexReport::default()
        })
    }

    /// `system.reindex` (SYS-REINDEX-01), second half: walk the begun job's
    /// in-scope documents to completion (or to the cancel gate) and return the
    /// final report (`state: "ready"` / `"cancelled"`).
    pub fn complete_system_reindex(
        &self,
        ctx: &RequestContext,
        job_id: &str,
        mode: ReindexMode,
    ) -> Result<ReindexReport> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let in_scope = {
            let mut state = self.lock();
            state
                .pending_reindexes
                .remove(job_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("system reindex job {job_id}"),
                })?
        };
        let mut report = ReindexReport {
            job_id: job_id.to_string(),
            total: in_scope.len() as u32,
            ..ReindexReport::default()
        };
        let mut checkpoint: Option<String> = None;
        for document_id in &in_scope {
            // The cancel gate is checked before each document: once set, the
            // reindex stops here and the job is left `Cancelled`.
            if self.cancel_requested() {
                self.cancel_job(job_id, "system.reindex cancelled");
                report.cancelled = true;
                break;
            }
            match self.reindex_one(ctx, document_id, mode) {
                Ok((content_hash, block_count)) => {
                    report.processed += 1;
                    checkpoint = Some(document_id.clone());
                    report.results.push(ReindexDocReport {
                        document_id: document_id.clone(),
                        status: "ok".to_string(),
                        error: None,
                        content_hash: Some(content_hash),
                        block_count: Some(block_count),
                    });
                }
                Err(error) => {
                    // Contained: record, count, and continue. A missing source is
                    // reported per document and never aborts the system reindex.
                    report.failed += 1;
                    checkpoint = Some(document_id.clone());
                    report.results.push(ReindexDocReport {
                        document_id: document_id.clone(),
                        status: "failed".to_string(),
                        error: Some(error.to_string()),
                        content_hash: None,
                        block_count: None,
                    });
                }
            }
        }
        // On completion (not cancelled) advance the job to `Ready`.
        if !report.cancelled {
            let mut state = self.lock();
            let _ = advance_to(&mut state, job_id, Stage::Ready);
            report.state = "ready".to_string();
        } else {
            report.state = "cancelled".to_string();
        }
        report.checkpoint = checkpoint;
        Ok(report)
    }

    /// Cancel a begun system reindex job by id: set the external cancel gate
    /// so a running walk stops before its next document, and mark the job
    /// cancelled in the job manager.
    ///
    /// Honest boundary: without an attached cancel gate ([`Self::with_cancel_signal`])
    /// a running walk cannot be stopped mid-flight — the job is still marked
    /// (its final advance to `Ready` is then refused for a cancelled job), but
    /// the documents already walked stay walked. Cancellation of a job that
    /// never began is accepted and recorded (the pending list simply never
    /// runs). This is the seam the gateway's authorized `system.cancel_job`
    /// calls; the gateway owns the authorization decision.
    pub fn cancel_system_reindex(&self, job_id: &str) {
        if let Some(gate) = &self.cancel {
            gate.store(true, Ordering::SeqCst);
        }
        self.cancel_job(job_id, "system.reindex cancelled via system.cancel_job");
    }

    /// Re-derive one in-scope document: obtain the bytes, re-parse, swap the
    /// index, and return the new content hash and block count. Errors (e.g. a
    /// missing source) are returned to the caller, not swallowed.
    fn reindex_one(
        &self,
        ctx: &RequestContext,
        document_id: &str,
        mode: ReindexMode,
    ) -> Result<(String, u32)> {
        let (scope, source, retained, metadata) = {
            let state = self.lock();
            let doc = state
                .documents
                .get(document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: document_id.to_string(),
                })?;
            (
                doc.scope.clone(),
                doc.source.clone(),
                Some(doc.artifact.clone()),
                RetainedMetadata {
                    tags: doc.tags.clone(),
                    attrs: doc.attrs.clone(),
                    metadata_revision: doc.metadata_revision,
                },
            )
        };
        let _ = ctx; // the document's own scope is authoritative, not the request's
        let (content_hash, block_count, _) =
            self.reparse(&scope, document_id, &source, mode, retained, metadata)?;
        Ok((content_hash, block_count))
    }

    /// The shared reindex core: obtain the bytes (`vector` = the retained
    /// artifact; otherwise a **fail-closed** source read), re-parse, mint a new
    /// generation, swap the index, and re-extract the requirements.
    fn reparse(
        &self,
        scope: &ScopeRef,
        document_id: &str,
        source: &DocumentSource,
        mode: ReindexMode,
        retained: Option<Vec<u8>>,
        metadata: RetainedMetadata,
    ) -> Result<(String, u32, String)> {
        let bytes = if mode == ReindexMode::Vector {
            match retained {
                Some(bytes) => bytes,
                // No retained artifact: fall back to a (fail-closed) source read.
                None => self.sources.read(source)?,
            }
        } else {
            self.sources.read(source)?
        };
        let format = source.validate_media_type()?;
        if !self.parser.supports(format) {
            return Err(DocumentError::UnsupportedMediaType {
                media_type: source.media_type.clone(),
            });
        }
        let limits = ParseLimits {
            max_bytes: MAX_PREVIEW_BYTES,
            include_images: true,
        };
        let parsed = self.parser.parse(source, &bytes, &limits)?;
        let sequence = {
            let mut state = self.lock();
            state.next_sequence()
        };
        let generation = Self::generation_for(scope, document_id, sequence);
        let content_hash = Self::content_hash(&parsed.document.blocks);
        let block_count = parsed.document.blocks.len() as u32;
        let mut index = DocIndex {
            scope: scope.clone(),
            document_id: document_id.to_string(),
            source: source.clone(),
            blocks: parsed.document.blocks.clone(),
            diagnostics: parsed.document.diagnostics.clone(),
            anchors: parsed.anchors.clone(),
            links: parsed.links.clone(),
            completeness: parsed.document.completeness,
            parser_id: self.parser.parser_id().to_string(),
            parser_version: self.parser.parser_version().to_string(),
            requirements: BTreeMap::new(),
            etag: format!("\"reindex-{document_id}-{block_count}\""),
            stale: false,
            generation: generation.clone(),
            artifact: bytes,
            media: None,
            // Content metadata survives the reindex: it is a separate layer
            // from the parsed blocks (ADR-108) — a reparse must not drop it.
            tags: metadata.tags,
            attrs: metadata.attrs,
            unparsed_count: 0,
            metadata_revision: metadata.metadata_revision,
        };
        index.recompute_unparsed_count();
        if index.metadata_revision > 0 {
            // The re-indexed document still carries content metadata, so its
            // revision identity keeps the metadata revision.
            index.etag = Self::metadata_etag(&index);
        }
        index.requirements = self.extract_candidates(&index, EXTRACTOR_PROFILE)?;
        let mut state = self.lock();
        state.documents.insert(document_id.to_string(), index);
        // A reindex replaces the document's content: persist the new shape.
        state.dirty_docs.insert(document_id.to_string());
        state.generation.publish(&generation);
        Ok((content_hash, block_count, generation))
    }

    /// Whether the external cancel gate is set.
    fn cancel_requested(&self) -> bool {
        match self.cancel.as_ref() {
            Some(gate) => gate.load(Ordering::SeqCst),
            None => false,
        }
    }

    /// Cancel the reindex job (legal while pre-commit; the stage is not yet
    /// terminal at this point).
    fn cancel_job(&self, job_id: &str, reason: &str) {
        let mut state = self.lock();
        let _ = state.jobs.cancel(job_id, reason);
    }

    /// Whether a document's scope is within the request scope. An `Option`
    /// request field that is `None` matches any value (a system op targets
    /// tenant/project, optionally narrowing to repo/workspace).
    fn scope_in(ctx: &RequestContext, scope: &ScopeRef) -> bool {
        let req = &ctx.scope;
        req.tenant_id == scope.tenant_id
            && req.project_id == scope.project_id
            && Self::option_in(req.repo_id.as_deref(), scope.repo_id.as_deref())
            && Self::option_in(req.workspace_id.as_deref(), scope.workspace_id.as_deref())
    }

    /// An `Option` request field that is `None` matches any value; a `Some`
    /// request field must equal the document's value (a `Some` request against
    /// a `None` document is a mismatch).
    fn option_in(requested: Option<&str>, actual: Option<&str>) -> bool {
        match (requested, actual) {
            (None, _) => true,
            (Some(r), Some(a)) => r == a,
            (Some(_), None) => false,
        }
    }

    /// The wire name of a reindex mode (matches the serde lowercase rename).
    fn mode_name(mode: ReindexMode) -> String {
        match mode {
            ReindexMode::Semantic => "semantic".to_string(),
            ReindexMode::Vector => "vector".to_string(),
            ReindexMode::Full => "full".to_string(),
        }
    }

    /// `gen-<hex8>` from `sha256(tenant|project|document_id|sequence)`.
    fn generation_for(scope: &ScopeRef, document_id: &str, sequence: u64) -> String {
        let mut hasher = Sha256::new();
        hasher.update(
            format!(
                "{}|{}|{}|{}",
                scope.tenant_id, scope.project_id, document_id, sequence
            )
            .as_bytes(),
        );
        let digest = hasher.finalize();
        let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        format!("gen-{hex}")
    }

    /// A stable `sha256` over the concatenated block texts (the content
    /// identity, independent of generation).
    fn content_hash(blocks: &[DocumentBlock]) -> String {
        let mut hasher = Sha256::new();
        for block in blocks {
            if let Some(text) = block.text.as_deref() {
                hasher.update(text.as_bytes());
            }
        }
        let digest = hasher.finalize();
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}
