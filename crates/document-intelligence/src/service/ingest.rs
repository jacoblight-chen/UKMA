//! Document ingestion: submit/run/track/cancel jobs, idempotency.

use super::*;

impl DocumentService {
    /// `document.ingest` — accept and run an ingest job.
    pub fn ingest(&self, ctx: &RequestContext, request: &DocumentIngest) -> Result<JobHandle> {
        let handle = self.submit_ingest(ctx, request)?;
        if handle.stage == Stage::Queued.as_str() {
            self.run_ingest(ctx, &handle.job_id)?;
        }
        let state = self.lock();
        let job = state.jobs.get(&handle.job_id).map_err(map_job_error)?;
        Ok(JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
        })
    }

    /// Accept an ingest job without running it.
    pub fn submit_ingest(
        &self,
        ctx: &RequestContext,
        request: &DocumentIngest,
    ) -> Result<JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let format = request.source.validate_media_type()?;
        if !self.parser.supports(format) {
            return Err(DocumentError::UnsupportedMediaType {
                media_type: request.source.media_type.clone(),
            });
        }
        if !request.asynchronous {
            return Err(DocumentError::InvalidArgument {
                field: "asynchronous",
                reason: "document.ingest is asynchronous; pass `asynchronous: true` (§33.2)".into(),
            });
        }
        if request.parser_profile.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "parser_profile",
                reason: "must be non-empty".into(),
            });
        }
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_PREVIEW_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_PREVIEW_BYTES,
            });
        }

        let dedup_key = format!(
            "{}|{}|{}|{}|{}",
            ctx.scope.tenant_id,
            ctx.scope.project_id,
            request.source.artifact_ref,
            request.source.revision,
            request.parser_profile
        );

        let mut state = self.lock();
        if let Some(existing) = state.dedup.get(&dedup_key).cloned() {
            let joinable = state
                .jobs
                .get(&existing)
                .map(|job| !matches!(job.stage, Stage::Cancelled | Stage::Failed | Stage::Stale))
                .unwrap_or(false);
            if joinable {
                self.remember_idempotency(&mut state, ctx, &dedup_key, &existing)?;
                let job = state.jobs.get(&existing).map_err(map_job_error)?;
                return Ok(JobHandle {
                    job_id: job.job_id.clone(),
                    kind: job.kind.clone(),
                    stage: job.stage.as_str().to_string(),
                });
            }
        }
        self.remember_idempotency(&mut state, ctx, &dedup_key, "")?;

        let sequence = state.next_sequence();
        let job_id = format!("job-doc-{sequence}");
        state.jobs.submit(&job_id, "document.ingest");
        state.job_scopes.insert(job_id.clone(), ctx.scope.clone());
        state.dedup.insert(dedup_key.clone(), job_id.clone());
        state.job_requests.insert(job_id.clone(), request.clone());
        self.remember_idempotency(&mut state, ctx, &dedup_key, &job_id)?;
        let job = state.jobs.get(&job_id).map_err(map_job_error)?;
        let handle = JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
        };
        drop(state);
        // RM-E1: `document.ingest` declares `document.ingest.accepted` (the job
        // handle is the acceptance). Closed payload, §40.6 — ids and shape
        // only, never the artifact's content.
        self.publish(
            &ctx.scope,
            "document.ingest.accepted",
            &handle.job_id,
            1,
            serde_json::json!({
                "job_id": handle.job_id,
                "media_type": request.source.media_type,
                "parser_profile": request.parser_profile,
                "stage": handle.stage,
            }),
        );
        Ok(handle)
    }

    /// Drive a queued ingest job to completion. Idempotent.
    pub fn run_ingest(&self, ctx: &RequestContext, job_id: &str) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let (request, stage) = {
            let state = self.lock();
            let scope = state.job_scopes.get(job_id).cloned().ok_or_else(|| {
                DocumentError::JobNotFound {
                    job_id: job_id.to_string(),
                }
            })?;
            require_same_scope(ctx, &scope)?;
            let job = state.jobs.get(job_id).map_err(map_job_error)?;
            (state.job_requests.get(job_id).cloned(), job.stage)
        };
        let request = request.ok_or_else(|| DocumentError::JobNotFound {
            job_id: job_id.to_string(),
        })?;
        if stage != Stage::Queued {
            return self.job_view(ctx, job_id);
        }

        let bytes = self.sources.read(&request.source)?;
        let format = request.source.validate_media_type()?;
        {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Parsing)?;
        }
        let limits = ParseLimits {
            max_bytes: MAX_PREVIEW_BYTES,
            include_images: request.include_images,
        };
        let parsed = match self.parser.parse(&request.source, &bytes, &limits) {
            Ok(mut output) => {
                // M9-S15-T7: apply the derivation character budget.
                if let Some(max_chars) = request.max_characters {
                    let total: usize = output
                        .document
                        .blocks
                        .iter()
                        .map(|b| b.text.as_deref().map(|t| t.len()).unwrap_or(0))
                        .sum();
                    if total > max_chars {
                        let mut running = 0usize;
                        output.document.blocks.retain(|block| {
                            running += block.text.as_deref().map(|t| t.len()).unwrap_or(0);
                            running <= max_chars
                        });
                    }
                }
                output
            }
            Err(error) => {
                let mut state = self.lock();
                let _ = state.jobs.fail(job_id, &error.to_string());
                return Err(error);
            }
        };

        // U6 untrusted-input scan (opt-in): the ingested text passes the
        // injection-needle scan, and a hit is a named refusal (which needle
        // fired), never a silent drop. Off by default — the default ingest
        // posture is unchanged.
        if self.untrusted_scan {
            let text = parsed
                .document
                .blocks
                .iter()
                .filter_map(|block| block.text.as_deref())
                .collect::<Vec<_>>()
                .join("\n");
            if let Some(needle) = untrusted_gate::scan_injection(&text) {
                let mut state = self.lock();
                let _ = state.jobs.fail(
                    job_id,
                    &format!(
                        "untrusted content refused: the injection needle {needle:?} was found"
                    ),
                );
                return Err(DocumentError::SourceParseFailed {
                    message: format!(
                        "ingestion refused: the source matched the injection needle {needle:?} (U6 untrusted-input scan)"
                    ),
                });
            }
        }

        let generation = {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Staging)?;
            let sequence = state.next_sequence();
            let mut hasher = Sha256::new();
            hasher.update(
                format!(
                    "{}|{}|{}|{}",
                    ctx.scope.tenant_id,
                    ctx.scope.project_id,
                    parsed.document.document_id,
                    sequence
                )
                .as_bytes(),
            );
            let digest = hasher.finalize();
            let hex: String = digest[..8]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            format!("gen-{hex}")
        };

        // M9-S15-T8: if a media capability was requested, derive the media text
        // and append it to the blocks so the caller gets document + media in one step.
        let mut blocks = parsed.document.blocks.clone();
        if let Some(capability_token) = &request.media_capability {
            if let Some(capability) = crate::media::MediaCapability::parse(capability_token) {
                if let Some(media_port) = self.media.as_deref() {
                    if media_port.supports(capability) {
                        let spec = crate::media::MediaSpec {
                            capability,
                            media_type: request.source.media_type.as_str(),
                            language_hint: None,
                            max_cost_units: DEFAULT_MAX_COST_UNITS,
                        };
                        if let Ok(derivation) = media_port.describe(&spec, &bytes) {
                            blocks.push(crate::domain::DocumentBlock {
                                id: format!("media-block-{}", derivation.provider),
                                kind: crate::domain::BlockKind::Paragraph,
                                text: Some(derivation.text),
                                parent_id: None,
                                order: blocks.len() as u32,
                                span: crate::domain::Span {
                                    line_start: 0,
                                    line_end: 0,
                                    byte_start: 0,
                                    byte_end: 0,
                                },
                                level: None,
                                language: None,
                                parse_status: crate::domain::ParseStatus::Complete,
                            });
                        }
                    }
                }
            }
        }

        let block_count = blocks.len();
        let mut index = DocIndex {
            scope: ctx.scope.clone(),
            document_id: parsed.document.document_id.clone(),
            source: parsed.document.source.clone(),
            blocks,
            diagnostics: parsed.document.diagnostics.clone(),
            anchors: parsed.anchors.clone(),
            links: parsed.links.clone(),
            completeness: parsed.document.completeness,
            parser_id: parsed.document.parser_id.clone(),
            parser_version: parsed.document.parser_version.clone(),
            requirements: BTreeMap::new(),
            etag: format!("\"etag-{}-{}\"", parsed.document.document_id, block_count),
            stale: false,
            generation: generation.clone(),
            artifact: bytes,
            media: None,
            tags: BTreeSet::new(),
            attrs: BTreeMap::new(),
            unparsed_count: 0,
            metadata_revision: 0,
        };
        index.recompute_unparsed_count();
        // requirement extraction runs as part of the pipeline (EXTRACTING)
        index.requirements = self.extract_candidates(&index, EXTRACTOR_PROFILE)?;
        let _ = format;

        {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Committing)?;
            let document_id = index.document_id.clone();
            state.documents.insert(document_id.clone(), index);
            // The commit point: mark the document for the persistence flush
            // (the gateway drains the dirty set after the operation).
            state.dirty_docs.insert(document_id);
            state.generation.publish(&generation);
            state
                .job_documents
                .insert(job_id.to_string(), parsed.document.document_id.clone());
            advance_to(&mut state, job_id, Stage::Ready)?;
        }
        self.job_view(ctx, job_id)
    }

    fn remember_idempotency(
        &self,
        state: &mut ServiceState,
        ctx: &RequestContext,
        fingerprint: &str,
        job_id: &str,
    ) -> Result<()> {
        let Some(key) = &ctx.idempotency_key else {
            return Ok(());
        };
        match state.idempotency.get(key) {
            Some((stored, existing)) if stored == fingerprint => {
                if existing.is_empty() && !job_id.is_empty() {
                    state
                        .idempotency
                        .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                }
                Ok(())
            }
            Some(_) => Err(DocumentError::IdempotencyConflict { key: key.clone() }),
            None => {
                state
                    .idempotency
                    .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                Ok(())
            }
        }
    }

    // -- DAPI-02 / DAPI-03 ---------------------------------------------------

    /// `document.get_ingest_job`.
    pub fn get_ingest_job(&self, ctx: &RequestContext, request: &GetJob) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        self.job_view(ctx, &request.job_id)
    }

    fn job_view(&self, ctx: &RequestContext, job_id: &str) -> Result<JobView> {
        let state = self.lock();
        let job = state.jobs.get(job_id).map_err(map_job_error)?;
        let scope = state
            .job_scopes
            .get(job_id)
            .ok_or_else(|| DocumentError::JobNotFound {
                job_id: job_id.to_string(),
            })?;
        require_same_scope(ctx, scope)?;
        let result_ref = if job.outcome.commit == indexing_engine::CommitPhase::Committed {
            state.job_documents.get(job_id).cloned()
        } else {
            None
        };
        let partial_ratio = state
            .job_documents
            .get(job_id)
            .and_then(|document_id| state.documents.get(document_id))
            .filter(|index| index.completeness != DocCompleteness::Complete)
            .map(DocIndex::partial_ratio);
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: job.outcome.commit == indexing_engine::CommitPhase::Committed,
            result_ref,
            diagnostics: job.outcome.diagnostics.clone(),
            partial_ratio,
        })
    }

    /// `document.cancel_ingest_job`.
    pub fn cancel_ingest_job(&self, ctx: &RequestContext, request: &CancelJob) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let mut state = self.lock();
        let scope = state
            .job_scopes
            .get(&request.job_id)
            .cloned()
            .ok_or_else(|| DocumentError::JobNotFound {
                job_id: request.job_id.clone(),
            })?;
        require_same_scope(ctx, &scope)?;
        let job = state
            .jobs
            .cancel(&request.job_id, &request.reason)
            .map_err(map_job_error)?;
        let view = JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: false,
            result_ref: None,
            diagnostics: job.outcome.diagnostics.clone(),
            partial_ratio: None,
        };
        drop(state);
        // RM-E1: `document.cancel_ingest_job` declares
        // `document.ingest.cancelled`. Closed payload, §40.6 — ids and stage
        // only, never the cancellation reason's text.
        self.publish(
            &ctx.scope,
            "document.ingest.cancelled",
            &view.job_id,
            1,
            serde_json::json!({
                "job_id": view.job_id,
                "stage": view.stage,
            }),
        );
        Ok(view)
    }

    // -- DAPI-04 -------------------------------------------------------------

    pub(crate) fn extract_candidates(
        &self,
        index: &DocIndex,
        profile: &str,
    ) -> Result<BTreeMap<String, RequirementCandidate>> {
        if profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: profile.to_string(),
            });
        }
        let mut out: BTreeMap<String, RequirementCandidate> = BTreeMap::new();
        let mut ordinal = 0u32;
        for block in &index.blocks {
            let Some(text) = block.text.as_deref() else {
                continue;
            };
            if !matches!(
                block.kind,
                BlockKind::Paragraph | BlockKind::List | BlockKind::TableCell
            ) {
                continue;
            }
            // a requirement id introduced in the block applies to its normative
            // sentences, which are often separate sentences ("REQ-12 applies to?")
            let block_requirement_id = extract_requirement_id(text);
            for sentence in split_sentences(text) {
                let strength = normative_strength(&sentence);
                if strength == NormativeStrength::Unknown {
                    continue;
                }
                ordinal += 1;
                let mut hasher = Sha256::new();
                hasher.update(index.document_id.as_bytes());
                hasher.update(index.source.revision.as_bytes());
                hasher.update(ordinal.to_le_bytes());
                hasher.update(sentence.as_bytes());
                let digest = hasher.finalize();
                let hex: String = digest[..16]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let id = format!("req:v1:{hex}");
                let confidence = match strength {
                    NormativeStrength::Must => 90,
                    NormativeStrength::Should => 80,
                    NormativeStrength::May => 70,
                    NormativeStrength::Unknown => 50,
                };
                out.insert(
                    id.clone(),
                    RequirementCandidate {
                        requirement_id: extract_requirement_id(&sentence)
                            .or_else(|| block_requirement_id.clone()),
                        id: id.clone(),
                        text: sentence,
                        normative_strength: strength,
                        extracted_from: vec![format!("{}|{}", block.id, index.source.content_hash)],
                        confidence,
                        verification: ValidationState::Unverified,
                        status: RequirementStatus::Candidate,
                        revision: index.source.revision.clone(),
                        etag: format!("\"{id}-candidate\""),
                    },
                );
            }
        }
        Ok(out)
    }

    // -- Parity operations (CodeGraph gap closure) ---------------------------
}
