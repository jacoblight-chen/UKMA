//! Privacy, summary sidecars and extraction review (MAPI-34..41).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::*;

/// ML-A6: one accepted translation queued for the cache feed (the source text
/// and its language, the translated language and text, and the source
/// revision). Grouped into a struct so `cache_translation` stays within the
/// argument-count lint.
struct TranslationFeed {
    source_text: String,
    source_lang: String,
    translated_lang: String,
    translated_text: String,
    translator_version: String,
    revision: String,
}

impl MemoryService {
    // -- MAPI-38..41 ---------------------------------------------------------

    /// `memory.privacy_upsert` ? catalogue a value and return its placeholder.
    pub fn privacy_upsert(
        &self,
        ctx: &RequestContext,
        request: &PrivacyUpsert,
    ) -> Result<PrivacyEntryView> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let category = ukma_privacy::Category::parse(&request.category).ok_or_else(|| {
            MemoryError::PrivacyConfigInvalid {
                detail: format!("unknown category `{}`", request.category),
            }
        })?;
        let now = self.now();
        let mut state = self.lock();
        let catalog = &mut state.privacy;
        let placeholder = catalog
            .upsert(category, &request.field, &request.value, now)
            .map_err(|error| MemoryError::PrivacyConfigInvalid {
                detail: error.to_string(),
            })?;
        let key = ukma_privacy::key_of(&request.value);
        let version = catalog.entry(&key).map(|entry| entry.version).unwrap_or(1);
        let catalog_version = catalog.version();
        // ADR-069: a catalogue change is an auditable domain event. The value
        // itself is never in the payload (closed payload, §40.6) — only its
        // identity and version.
        let category_str = category.as_str();
        let field = request.field.clone();
        let rev = state.next_sequence();
        self.record_event(
            "memory.privacy.updated",
            &key,
            rev,
            None,
            serde_json::json!({
                "category": category_str,
                "field": field,
                "version": version,
                "catalog_version": catalog_version,
            }),
        );
        Ok(PrivacyEntryView {
            key,
            category: category_str.to_string(),
            placeholder,
            version,
            catalog_version,
        })
    }

    /// `memory.privacy_get` ? read one catalog entry.
    pub fn privacy_get(&self, ctx: &RequestContext, request: &PrivacyGet) -> Result<PrivacyEntry> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let entry = state
            .privacy
            .entry(&request.key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("privacy entry {}", request.key),
            })?;
        // The value is only returned when the caller asked for it: a catalog read
        // is otherwise a metadata read.
        let value = if request.raw {
            Some(entry.value.clone())
        } else {
            None
        };
        Ok(PrivacyEntry {
            key: entry.key.clone(),
            category: entry.category.as_str().to_string(),
            value,
            fields: entry.fields.clone(),
            version: entry.version,
        })
    }

    /// `memory.privacy_activate` ? turn masking on or off for this scope.
    pub fn privacy_activate(
        &self,
        ctx: &RequestContext,
        request: &PrivacyActivate,
    ) -> Result<PrivacyStateView> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        // M9-S08-T7: an activation may carry a policy patch. A patch is
        // validated before it is applied, so a broken custom rule cannot leave
        // the scope half-configured.
        if let Some(patch) = &request.config {
            let mut config = state.privacy_config.clone();
            if let Some(min_length) = patch.min_length {
                config.min_length = min_length as usize;
            }
            if let Some(tokens) = &patch.categories {
                let mut categories = Vec::with_capacity(tokens.len());
                for token in tokens {
                    let category = ukma_privacy::Category::parse(token).ok_or_else(|| {
                        MemoryError::PrivacyConfigInvalid {
                            detail: format!("unknown category `{token}`"),
                        }
                    })?;
                    categories.push(category);
                }
                config.categories = categories;
            }
            if let Some(literals) = &patch.literals {
                config.literals = literals.clone();
            }
            if let Some(never_mask) = &patch.never_mask {
                config.never_mask = never_mask.clone();
            }
            if let Some(rules) = &patch.custom_rules {
                config.custom_rules = rules
                    .iter()
                    .map(|rule| ukma_privacy::CustomRule {
                        name: rule.name.clone(),
                        pattern: rule.pattern.clone(),
                    })
                    .collect();
            }
            config
                .validate()
                .map_err(|error| MemoryError::PrivacyConfigInvalid {
                    detail: error.to_string(),
                })?;
            state.privacy_config = config;
        }
        state.privacy_enabled = request.enabled;
        let enabled = state.privacy_enabled;
        let catalog_version = state.privacy.version();
        let entries = state.privacy.len() as u64;
        // ADR-069: turning masking on/off is an auditable domain event.
        let rev = state.next_sequence();
        self.record_event(
            "memory.privacy.updated",
            "privacy-activation",
            rev,
            None,
            serde_json::json!({
                "enabled": enabled,
                "catalog_version": catalog_version,
                "entries": entries,
            }),
        );
        Ok(PrivacyStateView {
            enabled,
            catalog_version,
            entries,
        })
    }

    /// `memory.privacy_scan` ? report *where* sensitive values are, not what.
    pub fn privacy_scan(
        &self,
        ctx: &RequestContext,
        request: &PrivacyScan,
    ) -> Result<PrivacyScanResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let config = &state.privacy_config;
        let detections: Vec<PrivacyDetectionView> = ukma_privacy::detect(&request.text, config)
            .into_iter()
            .map(|detection| PrivacyDetectionView {
                category: detection.category.as_str().to_string(),
                offset: detection.offset as u32,
                length: detection.value.len() as u32,
            })
            .collect();
        Ok(PrivacyScanResult {
            count: detections.len() as u32,
            detections,
        })
    }

    /// Mask a field of text when masking is active.
    ///
    /// A masking failure is an error, never a silent plaintext write.
    pub(super) fn mask_on_write(
        &self,
        state: &mut ServiceState,
        field: &str,
        text: &str,
    ) -> Result<String> {
        if !state.privacy_enabled {
            return Ok(text.to_string());
        }
        let config = &state.privacy_config;
        let now = self.now();
        let catalog = &mut state.privacy;
        catalog
            .mask(field, text, config, now)
            .map(|masked| masked.text)
            .map_err(|error| MemoryError::PrivacyConfigInvalid {
                detail: error.to_string(),
            })
    }

    // -- MAPI-37 -------------------------------------------------------------

    /// `memory.refresh_summary` ? regenerate the L0/L1 sidecars.
    ///
    /// Idempotent for a given record state: the generator is deterministic, so a
    /// second call rewrites the same text and only advances the generation.
    pub fn refresh_summary(
        &self,
        ctx: &RequestContext,
        request: &RefreshSummary,
    ) -> Result<SummaryRefreshReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let cap = request.max_records.unwrap_or(200).min(MAX_SUMMARY_RECORDS);
        let now = self.now();
        let mut state = self.lock();
        let targets: Vec<String> = if request.memory_ids.is_empty() {
            let mut visible: Vec<String> = state
                .items
                .iter()
                .filter(|(_, item)| !item.tombstoned && Self::visible_to(&requested, item))
                .map(|(id, _)| id.clone())
                .collect();
            visible.sort();
            visible.truncate(cap as usize);
            visible
        } else {
            request
                .memory_ids
                .iter()
                .take(cap as usize)
                .cloned()
                .collect()
        };
        let mut summaries = Vec::new();
        let mut skipped = 0u32;
        for id in targets {
            let Some(item) = state.items.get(&id) else {
                skipped += 1;
                continue;
            };
            if item.tombstoned || !Self::visible_to(&requested, item) {
                skipped += 1;
                continue;
            }
            let head = item.revisions.head();
            let generation = state
                .summaries
                .get(&id)
                .map(|sidecar| sidecar.generation + 1)
                .unwrap_or(1);
            let sidecar = crate::summary::SummarySidecar::build(
                id.clone(),
                &head.summary,
                &head.key_facts,
                &head.content,
                now,
                generation,
            );
            summaries.push(SummaryView {
                memory_id: id.clone(),
                abstract_line: sidecar.abstract_line.clone(),
                overview: sidecar.overview.clone(),
                generation: sidecar.generation,
                generated_at: crate::time::format_rfc3339(sidecar.generated_at),
                freshness: sidecar.freshness,
            });
            state.summaries.insert(id, sidecar);
        }
        let refreshed = summaries.len() as u64;
        // ADR-067: regenerating sidecars is an auditable domain event.
        let rev = state.next_sequence();
        self.record_event(
            "memory.summary.refreshed",
            "summary-refresh",
            rev,
            None,
            serde_json::json!({
                "refreshed": refreshed,
                "skipped": skipped,
            }),
        );
        Ok(SummaryRefreshReceipt { summaries, skipped })
    }

    // -- MAPI-54 -------------------------------------------------------------

    /// `memory.user_signal_record` ? persist one explicit user-feedback
    /// signal on a memory item (§3.5).
    ///
    /// Append-only: the signal is ranking input a promotion review reads, and
    /// never rewrites content, verification state or ACLs. An unknown,
    /// tombstoned or out-of-scope item is a `NotFound` — the signal surface
    /// does not confirm what exists outside the caller's visibility.
    pub fn user_signal_record(
        &self,
        ctx: &RequestContext,
        request: &UserSignalRecord,
    ) -> Result<UserSignalReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        let item = state
            .items
            .get_mut(&request.memory_id)
            .filter(|item| !item.tombstoned && Self::visible_to(&requested, item))
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory item {}", request.memory_id),
            })?;
        item.user_signals.push(crate::facts::UserSignalEntry {
            signal: request.signal,
            note: request.note.clone(),
            recorded_at: now,
        });
        // Explicit user feedback is ranking input a promotion review reads, so
        // the write is auditable like any other state change (§40.6). The
        // event carries the closed {operation_id, memory_id, signal} set — the
        // free-text note stays on the item, where the same visibility rules
        // apply, and never travels on the outbox.
        let signals_recorded = item.user_signals.len() as u32;
        let rev = state.next_sequence();
        self.record_event(
            "memory.user_signal.recorded",
            &request.memory_id,
            rev,
            None,
            serde_json::json!({
                "operation_id": "memory.user_signal_record",
                "memory_id": request.memory_id,
                "signal": request.signal,
            }),
        );
        Ok(UserSignalReceipt {
            memory_id: request.memory_id.clone(),
            signal: request.signal,
            signals_recorded,
        })
    }

    // -- MAPI-34 -------------------------------------------------------------

    /// `memory.extract` ? record what an extractor proposed.
    ///
    /// This never edits memory: the proposals are inert until
    /// `memory.review_extraction` accepts one. Recording is therefore safe to
    /// retry and safe to do before a human looks at the result.
    pub fn store_extraction(
        &self,
        ctx: &RequestContext,
        request: &StoreExtraction,
    ) -> Result<ExtractionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let source = request.source.trim();
        if source.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "source".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let now = self.now();
        let sequence = state.next_sequence();
        let extraction_id = format!(
            "ext:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let mut proposals = Vec::with_capacity(request.proposals.len());
        for (ordinal, proposal) in request.proposals.iter().enumerate() {
            let kind = crate::domain::MemoryKind::parse(&proposal.kind).ok_or_else(|| {
                MemoryError::InvalidArgument {
                    field: format!("proposals[{ordinal}].kind"),
                    reason: format!("unknown memory kind `{}`", proposal.kind),
                }
            })?;
            proposals.push(crate::extraction::ProposalRecord {
                proposal_id: format!("{extraction_id}:{ordinal}"),
                kind,
                key: proposal.key.clone(),
                payload: serde_json::Value::Object(proposal.payload.clone()),
                confidence: proposal.confidence,
                decision: crate::extraction::ProposalDecision::Pending,
                item_id: None,
                item_etag: None,
                reason: None,
                translation: proposal.translation.clone(),
            });
        }
        let record = crate::extraction::ExtractionRecord::new(
            extraction_id.clone(),
            requested.tenant_id.clone(),
            requested.project_id.clone(),
            requested.agent_id.clone().unwrap_or_default(),
            source,
            request.session_id.clone(),
            proposals,
            now,
        )?;
        let etag = record.etag();
        let proposal_ids = record
            .proposals
            .iter()
            .map(|proposal| proposal.proposal_id.clone())
            .collect();
        let pending = record.proposals.len() as u32;
        let state_token = record.state().as_str().to_string();
        state.extractions.insert(extraction_id.clone(), record);
        // ADR-065: recording a proposal is an auditable domain event. The
        // proposals are inert until review, so the event carries counts only.
        let source_owned = source.to_string();
        let rev = state.next_sequence();
        self.record_event(
            "memory.extraction.proposed",
            &extraction_id,
            rev,
            None,
            serde_json::json!({
                "tenant_id": requested.tenant_id,
                "project_id": requested.project_id,
                "source": source_owned,
                "session_id": request.session_id,
                "proposal_count": pending,
            }),
        );
        Ok(ExtractionReceipt {
            extraction_id,
            proposal_ids,
            pending,
            state: state_token,
            etag,
        })
    }

    // -- MAPI-36 -------------------------------------------------------------

    /// `memory.diff` ? what reviewing this extraction would change.
    ///
    /// Read-only and side-effect free: the diff is computed against the current
    /// canonical item store without writing anything.
    pub fn extraction_diff(
        &self,
        ctx: &RequestContext,
        request: &ExtractionDiffRequest,
    ) -> Result<ExtractionDiff> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let record = Self::extraction_of(&state, &requested, &request.extraction_id)?;
        let entries = record
            .proposals
            .iter()
            .map(|proposal| {
                let existing =
                    Self::live_item_for(&state, &requested, proposal.kind, &proposal.key);
                let body = proposal.body();
                match existing {
                    None => ExtractionDiffEntry {
                        proposal_id: proposal.proposal_id.clone(),
                        kind: proposal.kind.as_str().to_string(),
                        key: proposal.key.clone(),
                        change: "create".to_string(),
                        before_etag: None,
                        after_digest: crate::session::digest_of(&body),
                    },
                    Some((_, item)) => {
                        let head = item.revisions.head();
                        let after_digest = crate::session::digest_of(&body);
                        let change = if head.content == body {
                            "noop"
                        } else {
                            "update"
                        };
                        ExtractionDiffEntry {
                            proposal_id: proposal.proposal_id.clone(),
                            kind: proposal.kind.as_str().to_string(),
                            key: proposal.key.clone(),
                            change: change.to_string(),
                            before_etag: Some(head.etag.clone()),
                            after_digest,
                        }
                    }
                }
            })
            .filter(|entry| {
                // A decided proposal is not part of a *prospective* diff.
                record
                    .proposal(&entry.proposal_id)
                    .map(|proposal| {
                        proposal.decision == crate::extraction::ProposalDecision::Pending
                    })
                    .unwrap_or(false)
            })
            .collect();
        Ok(ExtractionDiff {
            extraction_id: record.extraction_id.clone(),
            state: record.state().as_str().to_string(),
            entries,
        })
    }

    /// ML-A6: feed one accepted translation into the translation cache.
    ///
    /// This is a *derived-projection* write: a cache that refuses (a
    /// read-only port) or fails does **not** fail the review — the canonical
    /// `translations[]` attachment is the record, and a full warm rebuilds
    /// the cache. The key follows §25.4: text hash + language pair +
    /// translator version + ACL scope + source revision.
    fn cache_translation(&self, feed: &TranslationFeed, scope: &ItemScope, now: i64) {
        let Some(port) = self.translation_cache.as_ref() else {
            return;
        };
        let text_hash = super::maintenance::translation_text_hash(&feed.source_text);
        let Ok(key) = crate::language::TranslationCacheKey::new(
            text_hash,
            &feed.source_lang,
            &feed.translated_lang,
            &feed.translator_version,
            format!("{}␟{}", scope.tenant_id, scope.project_id),
            &feed.revision,
        ) else {
            // An incomplete key is not cached; the canonical attachment stands.
            return;
        };
        let _ = port.put(&key, &feed.translated_text, now);
    }

    // -- MAPI-35 -------------------------------------------------------------

    /// `memory.review_extraction` ? accept or reject proposals.
    ///
    /// Accepting promotes the proposal into the canonical item store through the
    /// same revision machinery as every other write, and records the item and
    /// its head etag on the proposal so the decision is auditable. Rejecting
    /// leaves memory byte-identical.
    pub fn review_extraction(
        &self,
        ctx: &RequestContext,
        request: &ReviewExtraction,
    ) -> Result<ReviewReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.decisions.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "decisions".to_string(),
                reason: "must contain at least one decision".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let fingerprint = request_fingerprint(
            "memory.review_extraction",
            &format!("{:?}", request.decisions),
        );
        let mut state = self.lock();
        // Idempotency: same key + a different fingerprint is a conflict; the
        // same fingerprint replays the stored receipt byte-identical.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                return state.review_receipts.get(key).cloned().ok_or_else(|| {
                    MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    }
                });
            }
        }
        Self::extraction_of(&state, &requested, &request.extraction_id)?;
        let author = requested
            .agent_id
            .clone()
            .unwrap_or_else(|| "extraction-reviewer".to_string());

        // Validate every decision before changing anything, so a bad request
        // cannot leave a half-reviewed extraction behind.
        for decision in &request.decisions {
            let record = state
                .extractions
                .get(&request.extraction_id)
                .expect("extraction visible");
            let proposal =
                record
                    .proposal(&decision.proposal_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: format!("proposal {}", decision.proposal_id),
                    })?;
            if proposal.decision != crate::extraction::ProposalDecision::Pending {
                return Err(MemoryError::StateConflict {
                    resource: format!("proposal {}", decision.proposal_id),
                    state: proposal.decision.as_str().to_string(),
                    operation: "decide".to_string(),
                });
            }
        }
        if state
            .extractions
            .get(&request.extraction_id)
            .map(|record| record.proposals.len())
            .unwrap_or(0)
            < request.decisions.len()
        {
            return Err(MemoryError::InvalidArgument {
                field: "decisions".to_string(),
                reason: "more decisions than proposals".to_string(),
            });
        }

        let mut applied: Vec<AppliedProposal> = Vec::new();
        let mut rejected = 0u32;
        for decision in &request.decisions {
            let record = state
                .extractions
                .get(&request.extraction_id)
                .expect("extraction visible");
            let proposal = record
                .proposal(&decision.proposal_id)
                .expect("proposal validated")
                .clone();
            if !decision.accept {
                let record = state
                    .extractions
                    .get_mut(&request.extraction_id)
                    .expect("extraction visible");
                record.reject(&decision.proposal_id, decision.reason.clone(), now)?;
                rejected += 1;
                continue;
            }
            let body = proposal.body();
            // ML-A6: the cache feed needs the source text, and both branches
            // below move `body` into the revision machinery — take the clone
            // here (reviews are gated and rare; one clone is negligible).
            let source_for_cache = body.clone();
            let sequence = state.next_sequence();
            // ML-A6: the accepted translation to feed the cache after the
            // match (source text, source language, translated language,
            // translated text, revision).
            let mut fed_translation: Option<TranslationFeed> = None;
            let target = Self::live_item_for(&state, &requested, proposal.kind, &proposal.key)
                .map(|(id, _)| id.clone());
            let (item_id, etag, change) = match target {
                Some(item_id) => {
                    let item = state.items.get_mut(&item_id).expect("item visible");
                    let patch = MemoryPatch {
                        summary: Some(proposal.key.clone()),
                        content: Some(body),
                        ..MemoryPatch::default()
                    };
                    item.revisions.append(&patch, Vec::new(), now, &author)?;
                    // An accepted translation attaches to the updated item
                    // too; a repeat of the same language is not duplicated.
                    // `state.index_stale` is set after the borrow ends.
                    let mut translation_attached = false;
                    if let Some(translation) = &proposal.translation {
                        let duplicate = item
                            .translations
                            .iter()
                            .any(|existing| existing.language == translation.language);
                        if !duplicate {
                            item.translations.push(crate::facts::Translation {
                                language: translation.language.clone(),
                                text: translation.text.clone(),
                                verified: true,
                                translator_version: translation.translator_version.clone(),
                            });
                            translation_attached = true;
                        }
                    }
                    let etag = item.revisions.head().etag.clone();
                    // ML-A6: feed the accepted translation to the cache (a
                    // derived projection; a refusal here never fails the
                    // review — the canonical attachment above is the record).
                    // Captured before `state.index_stale` ends the `item`
                    // borrow, so `head_language(item)` still sees the item.
                    if translation_attached {
                        if let Some(translation) = &proposal.translation {
                            // ML-A6: the source language follows the same rule
                            // the warm projection uses (decided detection of
                            // the body, else the item's declared language), so a
                            // warm rebuilds the same cache key. Never an
                            // `und-*` candidate (the ML-A1 hard rule).
                            let source_lang =
                                crate::language::decided_query_language(&source_for_cache)
                                    .unwrap_or_else(|| head_language(item));
                            fed_translation = Some(TranslationFeed {
                                source_text: source_for_cache,
                                source_lang,
                                translated_lang: translation.language.clone(),
                                translated_text: translation.text.clone(),
                                translator_version: translation.translator_version.clone(),
                                revision: etag.clone(),
                            });
                        }
                    }
                    if translation_attached {
                        state.index_stale = true;
                    }
                    (item_id, etag, "updated")
                }
                None => {
                    let item_id = format!(
                        "mem:{}:{}:{}",
                        requested.tenant_id, requested.project_id, sequence
                    );
                    let revisions = MemoryRecord::new(
                        item_id.clone(),
                        proposal.key.clone(),
                        body,
                        Vec::new(),
                        now,
                        author.clone(),
                    );
                    let etag = revisions.head().etag.clone();
                    // The extractor-proposed translation, when present, is
                    // stored beside the claim (§25.4): the review gate is the
                    // authorization, and the original text is never replaced.
                    let translations = proposal
                        .translation
                        .as_ref()
                        .map(|translation| {
                            vec![crate::facts::Translation {
                                language: translation.language.clone(),
                                text: translation.text.clone(),
                                verified: true,
                                translator_version: translation.translator_version.clone(),
                            }]
                        })
                        .unwrap_or_default();
                    // ML-A6: a created item's translation feeds the cache too
                    // (the source text is the claim body just stored).
                    if let Some(translation) = &proposal.translation {
                        // A created item is a non-episode, so its declared
                        // language (`head_language`) is the `"en"` fallback;
                        // the decided detection of the body wins when there is
                        // one — the same rule the warm projection applies.
                        let source_lang =
                            crate::language::decided_query_language(&source_for_cache)
                                .unwrap_or_else(|| "en".to_string());
                        fed_translation = Some(TranslationFeed {
                            source_text: source_for_cache,
                            source_lang,
                            translated_lang: translation.language.clone(),
                            translated_text: translation.text.clone(),
                            translator_version: translation.translator_version.clone(),
                            revision: etag.clone(),
                        });
                    }
                    state.items.insert(
                        item_id.clone(),
                        MemoryItem {
                            kind: proposal.kind,
                            scope: requested.clone(),
                            revisions,
                            episode: None,
                            windows: Vec::new(),
                            tombstoned: false,
                            verification: VerificationState::Unverified,
                            fold_level: 0,
                            translations,
                            user_signals: Vec::new(),
                        },
                    );
                    (item_id, etag, "created")
                }
            };
            // ML-A6: flush the accepted translation to the cache. A refusal
            // (a read-only cache) is not an error here: the translation is
            // canonically attached to the item above, and the cache is a
            // derived projection that a full warm rebuilds.
            if let Some(feed) = fed_translation.take() {
                self.cache_translation(&feed, &requested, now);
            }
            let record = state
                .extractions
                .get_mut(&request.extraction_id)
                .expect("extraction visible");
            record.accept(&decision.proposal_id, item_id.clone(), etag.clone(), now)?;
            applied.push(AppliedProposal {
                proposal_id: decision.proposal_id.clone(),
                item_id,
                etag,
                change: change.to_string(),
            });
        }
        let extraction_id = request.extraction_id.clone();
        let accepted = applied.len() as u32;
        // ADR-065: a review decision is an auditable domain event; it carries
        // counts only, never the promoted content.
        let rev = state.next_sequence();
        self.record_event(
            "memory.extraction.reviewed",
            &extraction_id,
            rev,
            None,
            serde_json::json!({
                "accepted": accepted,
                "rejected": rejected,
            }),
        );
        let (state_token, etag) = {
            let record = state
                .extractions
                .get(&extraction_id)
                .expect("extraction visible");
            (record.state().as_str().to_string(), record.etag())
        };
        let receipt = ReviewReceipt {
            extraction_id,
            accepted,
            rejected,
            applied,
            state: state_token,
            etag,
        };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: receipt.extraction_id.clone(),
                    etag: receipt.etag.clone(),
                },
            );
            state
                .review_receipts
                .insert(idem_key.clone(), receipt.clone());
        }
        Ok(receipt)
    }

    /// `memory.merge_gate` (U9 merge safety, ADR-INT-014 / §4.14): gate a
    /// proposed merge of `candidate_fact_ids` into the target claim.
    ///
    /// Read-only (registry `events: []`): it never mutates memory — it checks
    /// the assertable U9 invariants and returns the verdict. A merge is
    /// allowed only when all three hold:
    /// - **no drop / no generalize**: the target claim stays in the merged
    ///   set (`facts_reduced` is the violation; a generalized replacement
    ///   necessarily removes the more-specific target, so it is the same
    ///   assertable check);
    /// - **no weaken**: the merged confidence is not below the target's
    ///   (`confidence_reduced` is the violation);
    /// - **same identity**: every candidate fact shares the target's subject
    ///   (a cross-identity merge is refused even when the other two hold).
    ///
    /// A missing target or candidate fact is a `NOT_FOUND` (the gate reads
    /// each candidate's identity from the store).
    pub fn merge_gate(&self, ctx: &RequestContext, request: &MergeGate) -> Result<MergeGateResult> {
        self.authorizer.require_scope(ctx, SCOPE_CONSOLIDATE)?;
        let state = self.lock();
        // RM-B3: both the target and every candidate are looked up through the
        // scope — an id belonging to another tenant/project is `NOT_FOUND`,
        // never a claim whose subject/confidence this verdict would reveal.
        let target = super::fact_scope::scoped_fact(&state, ctx, &request.target_ref)?;
        // Same identity: each candidate fact is read from the store (its
        // identity is its `subject`) and must match the target's.
        let mut cross_identity = false;
        for id in &request.candidate_fact_ids {
            let candidate = super::fact_scope::scoped_fact(&state, ctx, id)?;
            if candidate.subject != target.subject {
                cross_identity = true;
            }
        }
        // No drop / no generalize: the target claim must remain in the merged
        // set. A generalized replacement drops the more-specific target, so it
        // is the same assertable check.
        let facts_reduced = !request.candidate_fact_ids.contains(&request.target_ref);
        // No weaken: the merged confidence must not be below the target's.
        let confidence_reduced = match request.candidate_confidence {
            Some(confidence) => confidence < target.confidence,
            None => false,
        };
        let allowed = !facts_reduced && !confidence_reduced && !cross_identity;
        Ok(MergeGateResult {
            target_ref: request.target_ref.clone(),
            allowed,
            facts_reduced,
            confidence_reduced,
        })
    }

    /// Extraction visible to the caller.
    fn extraction_of<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        extraction_id: &str,
    ) -> Result<&'a crate::extraction::ExtractionRecord> {
        state
            .extractions
            .get(extraction_id)
            .filter(|record| {
                record.tenant_id == requested.tenant_id && record.project_id == requested.project_id
            })
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("extraction {extraction_id}"),
            })
    }

    /// Live item that a proposal of `kind` named `key` would land on.
    ///
    /// A claim is identified by `(tenant, project, kind, summary)`. An item in
    /// the caller's own session takes precedence over a project-wide one so a
    /// session-scoped extraction never rewrites another agent's record.
    fn live_item_for<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        kind: crate::domain::MemoryKind,
        key: &str,
    ) -> Option<(&'a String, &'a MemoryItem)> {
        let mut exact: Option<(&String, &MemoryItem)> = None;
        let mut fallback: Option<(&String, &MemoryItem)> = None;
        for (id, item) in &state.items {
            if item.kind != kind
                || item.tombstoned
                || item.scope.tenant_id != requested.tenant_id
                || item.scope.project_id != requested.project_id
                || item.revisions.head().summary != key
            {
                continue;
            }
            let same_session = item.scope.session_id == requested.session_id
                && item.scope.agent_id == requested.agent_id;
            if same_session && exact.is_none() {
                exact = Some((id, item));
            } else if fallback.is_none() {
                fallback = Some((id, item));
            }
        }
        exact.or(fallback)
    }
}

/// Records one `memory.refresh_summary` call may rewrite.
pub const MAX_SUMMARY_RECORDS: u32 = 200;

/// Largest record budget `memory.compile_context` will honour.
///
/// A compilation is a document a human reads: past a few thousand records it has
/// stopped being that, so the budget is capped rather than trusted.
pub const MAX_COMPILE_ITEMS: u32 = 2_000;

/// Default purge horizon of a root episode, in days (configuration default).
pub const ROOT_PURGE_AFTER_DAYS: i64 = 30;
