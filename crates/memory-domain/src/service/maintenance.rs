//! Maintenance algorithms for the registered job kinds (M9-S05).
//!
//! A child module of `service` so the algorithms can read the canonical state
//! without exposing it. Each method is idempotent: running the same kind twice
//! at the same instant changes nothing the second time, which is what makes the
//! worker's retry and checkpoint logic safe.

use super::*;
use crate::fsrs;
use crate::jobs::JobKind;

/// One redundant candidate the domain offers to the consolidation port.
#[derive(Debug, Clone)]
pub struct ConsolidationCandidate {
    /// The record id.
    pub id: String,
    /// The full text a reader would see (body + summary + key facts).
    pub text: String,
}

/// The closed payload of a `system.pack.completed` event.
#[derive(Debug, Clone, Copy)]
pub struct PackCompleted<'a> {
    /// The pack's id.
    pub pack_id: &'a str,
    /// The pack kind (`backup` / `cutover` / `export` / `import`).
    pub kind: &'a str,
    /// `export` or `import`.
    pub direction: &'a str,
    /// The entry count in the manifest.
    pub entries: u64,
    /// The manifest digest.
    pub digest: &'a str,
    /// Whether the pack is encrypted.
    pub encrypted: bool,
    /// The revision the operation touched.
    pub revision: u64,
}

/// A consolidation engine the maintenance worker can call without the domain
/// calling a model itself (ADR-065). The domain selects the redundant
/// candidates from the canonical state; the port decides what to consolidate.
///
/// `candidates` are self-contained (id + text) so the port never reaches into
/// the canonical state. The port returns the number of records it
/// consolidated. An empty candidate set is a legitimate no-op.
pub trait ConsolidationPort: Send + Sync {
    fn consolidate(&self, candidates: &[ConsolidationCandidate], now: i64) -> Result<u64>;
}

/// What one maintenance run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceReport {
    /// Human-readable summary.
    pub summary: String,
    /// Items touched.
    pub touched: u64,
    /// Where the next run should resume.
    pub checkpoint: Option<String>,
}

/// Records smaller than this are never summarisation candidates.
const ENTROPY_MIN_BYTES: usize = 1024;

/// One approved translation offered to a [`crate::service::TranslationCachePort`]
/// for warming (ML-A6).
///
/// The cache is a derived projection: `translation_cache_warm` projects the
/// canonical approved translations (the `translations[]` of live items) into
/// seeds so a fresh process can rebuild the cache without an LLM and without
/// going back to the translation source. Every component of the cache key
/// travels in the seed; the cache skips a seed carrying a blank component
/// rather than storing it under a fabricated key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationSeed {
    /// `sha256:` hash of the source text.
    pub text_hash: String,
    /// Source language tag.
    pub source_lang: String,
    /// Target language tag.
    pub target_lang: String,
    /// Translator version that produced `translated_text`.
    pub translator_version: String,
    /// ACL scope (`tenant␟project`).
    pub acl_scope: String,
    /// Source revision (the item head etag at approval time).
    pub source_revision: String,
    /// The approved translated text.
    pub translated_text: String,
}

/// `sha256:<hex>` of a translation's source text — the cache key's
/// `text_hash`. One helper so the review-time `put` and the warm-time seed
/// compute the same hash for the same source text.
pub(super) fn translation_text_hash(text: &str) -> String {
    format!(
        "sha256:{}",
        <sha2::Sha256 as sha2::Digest>::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

impl MemoryService {
    /// Whether this build can actually run `kind`.
    ///
    /// Two kinds are gated on injected ports (the domain never calls a model,
    /// ADR-065): `consolidation` needs a `ConsolidationPort` and
    /// `translation_cache_warm` needs a `TranslationCachePort`. Availability is
    /// a fact about *this* service, not about the kind in general (INV-06).
    pub fn maintenance_available(&self, kind: JobKind) -> bool {
        match kind {
            JobKind::Consolidation => self.consolidation.is_some(),
            JobKind::TranslationCacheWarm => self.translation_cache.is_some(),
            // The watch state lives with the document service (ADR-084): the
            // worker's refresh runner is the real path. The domain never runs
            // it silently (INV-06).
            JobKind::WatchRefresh => false,
            _ => true,
        }
    }

    /// Why a kind is unavailable, phrased for an operator.
    pub fn maintenance_gap(&self, kind: JobKind) -> Option<&'static str> {
        match kind {
            JobKind::Consolidation if self.consolidation.is_none() => Some(
                "consolidation needs a ConsolidationPort; the domain never calls a model (ADR-065)",
            ),
            // ML-A6 (docs/UKMA_L0-L5_Multilingual_Plan.md): an implementation
            // now exists (`InMemoryTranslationCache`, fed by review_extraction),
            // but this service has none attached. The message names what is
            // missing — an attached cache — and points at the implementation.
            JobKind::TranslationCacheWarm if self.translation_cache.is_none() => Some(
                "no TranslationCachePort is attached: attach InMemoryTranslationCache (or a \
                 model-backed cache) to enable this kind (ML-A6)",
            ),
            JobKind::WatchRefresh => Some(
                "watch refresh runs in the document service (ADR-084); the domain never runs it silently",
            ),
            _ => None,
        }
    }

    /// Run one maintenance kind.
    pub fn run_maintenance(&self, kind: JobKind, now: i64) -> Result<MaintenanceReport> {
        match kind {
            JobKind::TtlSweep => {
                let decisions = self.sweep(&[], true)?;
                let touched = decisions.len() as u64;
                Ok(MaintenanceReport {
                    summary: format!("swept {touched} episodes"),
                    touched,
                    checkpoint: Some(format!("ttl_sweep:{touched}")),
                })
            }
            JobKind::FsrsRefresh => self.fsrs_refresh(now),
            JobKind::EntropyCandidateScan => self.entropy_candidate_scan(),
            JobKind::ReconsolidationClose => self.reconsolidation_close(now),
            JobKind::IndexRebuild => {
                let generation = self.rebuild_index_now();
                let documents = self.index_documents();
                // ADR-066: a rebuilt projection is published as a domain event,
                // so a follower knows which generation is now servable.
                self.record_event(
                    "index.projection.ready",
                    "index",
                    generation,
                    None,
                    serde_json::json!({
                        "generation": generation.to_string(),
                        "documents": documents,
                    }),
                );
                Ok(MaintenanceReport {
                    summary: format!(
                        "rebuilt retrieval index to generation {generation} ({documents} records)"
                    ),
                    touched: documents,
                    checkpoint: Some(format!("index_generation:{generation}")),
                })
            }
            JobKind::StaleKnowledgeRefScan => {
                let stale = self.stale_trace_links();
                Ok(MaintenanceReport {
                    summary: format!("{} stale trace links", stale.len()),
                    touched: stale.len() as u64,
                    checkpoint: Some(format!("stale_refs:{}", stale.len())),
                })
            }
            JobKind::ProcedureReview => {
                let waiting = self.procedures_awaiting_review()?;
                let touched = waiting.len() as u64;
                Ok(MaintenanceReport {
                    summary: format!("{touched} procedures await review"),
                    touched,
                    checkpoint: Some(format!("procedure_review:{touched}")),
                })
            }
            JobKind::Consolidation => self.run_consolidation(now),
            JobKind::TranslationCacheWarm => self.warm_translation_cache(now),
            // The watch state lives with the document service (ADR-084): the
            // worker's refresh runner is the real path. In the domain the job
            // is a loud refusal, never a silent no-op (INV-06).
            JobKind::WatchRefresh => Err(MemoryError::CapabilityUnavailable {
                capability: self
                    .maintenance_gap(JobKind::WatchRefresh)
                    .unwrap_or("no watch refresh runner is wired in this build")
                    .to_string(),
            }),
        }
    }

    /// Run one consolidation pass (ADR-065): the domain selects the redundant
    /// candidates, the injected `ConsolidationPort` decides what to merge.
    /// Idempotent: with no candidates the port is a no-op.
    fn run_consolidation(&self, now: i64) -> Result<MaintenanceReport> {
        let Some(port) = &self.consolidation else {
            return Err(MemoryError::CapabilityUnavailable {
                capability: self
                    .maintenance_gap(JobKind::Consolidation)
                    .unwrap_or("consolidation")
                    .to_string(),
            });
        };
        let candidates = self.entropy_candidates();
        let touched = port.consolidate(&candidates, now)?;
        Ok(MaintenanceReport {
            summary: format!("consolidated {touched} of {} candidates", candidates.len()),
            touched,
            checkpoint: Some(format!("consolidation:{touched}")),
        })
    }

    /// Warm the translation cache for the corpus's working language (ML-A6).
    ///
    /// The working language is the corpus's confident preferred language when
    /// there is one; otherwise the warm still runs with the historical `"en"`
    /// default. The *seeds* are the canonical approved translations: the cache
    /// is a derived projection, so a warm rebuilds it from `translations[]`
    /// (no LLM, no translation source — the card's "用已核准譯本預熱"). The
    /// count is the live entries for the asked language; the report names the
    /// language it warmed and how many approved translations were offered.
    fn warm_translation_cache(&self, now: i64) -> Result<MaintenanceReport> {
        let Some(port) = &self.translation_cache else {
            return Err(MemoryError::CapabilityUnavailable {
                capability: self
                    .maintenance_gap(JobKind::TranslationCacheWarm)
                    .unwrap_or("translation cache")
                    .to_string(),
            });
        };
        let language = self.working_language();
        let seeds = self.approved_translation_seeds();
        let touched = port.warm(&language, now, &seeds)?;
        Ok(MaintenanceReport {
            summary: format!(
                "warmed {touched} translation entries for `{language}` from {} approved translations",
                seeds.len()
            ),
            touched,
            checkpoint: Some(format!("translation_warm:{touched}")),
        })
    }

    /// Project the canonical approved translations into cache seeds (ML-A6).
    ///
    /// A translation is approved when it is attached to a live item with
    /// `verified = true` (the review gate is the authorization). The source
    /// text is the item head's **content** — the exact text
    /// `review_extraction` hashed when it fed the cache — and the revision is
    /// the head etag, so a warm reproduces the keys the review path wrote.
    /// The source language is the decided detection of that text, else the
    /// item's declared language (`head_language`) — the same rule the review
    /// path applies; an `und-*` candidate never becomes a source language.
    fn approved_translation_seeds(&self) -> Vec<TranslationSeed> {
        let state = self.lock();
        let mut seeds = Vec::new();
        for item in state.items.values() {
            if item.tombstoned || item.translations.is_empty() {
                continue;
            }
            let head = item.revisions.head();
            let source_lang = crate::language::decided_query_language(&head.content)
                .unwrap_or_else(|| head_language(item));
            let text_hash = translation_text_hash(&head.content);
            let acl_scope = format!("{}␟{}", item.scope.tenant_id, item.scope.project_id);
            for translation in &item.translations {
                if !translation.verified {
                    continue;
                }
                seeds.push(TranslationSeed {
                    text_hash: text_hash.clone(),
                    source_lang: source_lang.clone(),
                    target_lang: translation.language.clone(),
                    translator_version: translation.translator_version.clone(),
                    acl_scope: acl_scope.clone(),
                    source_revision: head.etag.clone(),
                    translated_text: translation.text.clone(),
                });
            }
        }
        seeds
    }

    /// The corpus's confident preferred language, or `"en"` (ML-A6).
    fn working_language(&self) -> String {
        let state = self.lock();
        let mut counts: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
        for item in state.items.values() {
            if item.tombstoned {
                continue;
            }
            let language = head_language(item);
            if !language.trim().is_empty() {
                *counts.entry(language).or_default() += 1;
            }
        }
        crate::language::confident_preferred_language(&counts, None)
            .map(|(language, _)| language)
            .unwrap_or_else(|| "en".to_string())
    }

    /// The records the entropy scan flags as redundant, self-contained
    /// (id + full text) so the port never reads canonical state (ADR-065).
    fn entropy_candidates(&self) -> Vec<ConsolidationCandidate> {
        let state = self.lock();
        let mut candidates = Vec::new();
        for (id, item) in state.items.iter() {
            if item.tombstoned || item.fold_level > 0 {
                continue;
            }
            let head = item.revisions.head();
            let mut text = head.content.clone();
            text.push_str(&head.summary);
            for fact in &head.key_facts {
                text.push_str(fact);
            }
            if text.len() < ENTROPY_MIN_BYTES {
                continue;
            }
            if fsrs::entropy_signal(text.as_bytes()).is_redundant() {
                candidates.push(ConsolidationCandidate {
                    id: id.clone(),
                    text,
                });
            }
        }
        candidates
    }

    /// Recompute every episode's active TTL from its real creation instant.
    ///
    /// Idempotent: the second run finds nothing to change.
    fn fsrs_refresh(&self, now: i64) -> Result<MaintenanceReport> {
        let mut state = self.lock();
        let mut touched = 0u64;
        for item in state.items.values_mut() {
            if item.tombstoned {
                continue;
            }
            let Some(episode) = item.episode.as_mut() else {
                continue;
            };
            let recomputed = fsrs::effective_active_until(episode.created_at, None, episode.depth);
            if recomputed != episode.active_until {
                episode.active_until = recomputed;
                touched += 1;
            }
            episode.last_review = now;
        }
        if touched > 0 {
            state.index_stale = true;
        }
        Ok(MaintenanceReport {
            summary: format!("refreshed {touched} episode TTLs"),
            touched,
            checkpoint: Some(format!("fsrs_refresh:{touched}")),
        })
    }

    /// Count records that are worth summarising. Read-only.
    fn entropy_candidate_scan(&self) -> Result<MaintenanceReport> {
        let state = self.lock();
        let mut candidates = 0u64;
        let mut bytes = 0usize;
        for item in state.items.values() {
            if item.tombstoned || item.fold_level > 0 {
                continue;
            }
            // The text of a record is its body plus everything a reader would
            // see next to it: an episode stores its substance in the summary and
            // key facts, so scanning only `content` would miss every episode.
            let head = item.revisions.head();
            let mut text = head.content.clone();
            text.push_str(&head.summary);
            for fact in &head.key_facts {
                text.push_str(fact);
            }
            if text.len() < ENTROPY_MIN_BYTES {
                continue;
            }
            if fsrs::entropy_signal(text.as_bytes()).is_redundant() {
                candidates += 1;
                bytes += text.len();
            }
        }
        Ok(MaintenanceReport {
            summary: format!(
                "{candidates} summarisation candidates ({bytes} bytes of redundant content)"
            ),
            touched: candidates,
            checkpoint: Some(format!("entropy_scan:{candidates}")),
        })
    }

    /// Tally every live episode into the §7.4 retention ladder stages.
    ///
    /// Read-only by design: the ladder is *advisory* — it answers "which
    /// episodes are due for key-facts compression or purge candidacy", while
    /// the actual state transitions stay with `decide_sweep` and its guards
    /// (a scan that purges would be a second, guard-less lifecycle path).
    /// `last_referenced_at` (not `last_review`) is the reference fact: the
    /// sweep refreshes `last_review` itself and would vouch for every record.
    ///
    /// Not a `JobKind`: the job registry is a closed set (§27.3); adding a
    /// kind is a registration-flow change, and this scan needs no worker
    /// scheduling to be useful — callers ask for the tally on demand.
    pub fn retention_ladder_scan(&self, now: i64) -> Result<MaintenanceReport> {
        let state = self.lock();
        let mut full = 0u64;
        let mut facts_only = 0u64;
        let mut purge_candidates = 0u64;
        let mut retained = 0u64;
        for item in state.items.values() {
            if item.tombstoned {
                continue;
            }
            let Some(episode) = item.episode.as_ref() else {
                continue;
            };
            if now < episode.created_at {
                // A clock skew is reported, never clamped (§23.1).
                return Err(MemoryError::InvalidInstant {
                    detail: format!(
                        "sweep instant {now} precedes creation of episode {}",
                        episode.id
                    ),
                });
            }
            let age_hours = (now - episode.created_at) as f64 / 3_600.0;
            let stage = fsrs::retention_stage(age_hours, episode.last_referenced_at, now).map_err(
                |error| MemoryError::InvalidInstant {
                    detail: format!("episode {}: {error}", episode.id),
                },
            )?;
            match stage {
                fsrs::RetentionStage::Full => full += 1,
                fsrs::RetentionStage::FactsOnly => facts_only += 1,
                fsrs::RetentionStage::PurgeCandidate => purge_candidates += 1,
                fsrs::RetentionStage::RetainedByReference => retained += 1,
            }
        }
        Ok(MaintenanceReport {
            summary: format!(
                "retention ladder: {full} full, {facts_only} facts-only, \
                 {purge_candidates} purge candidates, {retained} retained by reference"
            ),
            touched: facts_only + purge_candidates + retained,
            checkpoint: Some(format!(
                "retention_ladder:{full}:{facts_only}:{purge_candidates}:{retained}"
            )),
        })
    }

    /// Record that a consumer re-referenced an episode at `now` (FMA §7.4).
    ///
    /// The producer side of the ladder: without it `last_referenced_at` would
    /// be a field nobody writes, and every past-horizon episode would look
    /// unreferenced. The reference fact does not change searchable text or
    /// retrieval state, so it marks no index staleness.
    pub fn mark_episode_referenced(&self, id: &str, now: i64) -> Result<()> {
        let mut state = self.lock();
        let item = state
            .items
            .get_mut(id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: id.to_string(),
            })?;
        if item.tombstoned {
            return Err(MemoryError::StateConflict {
                resource: id.to_string(),
                state: "tombstoned".to_string(),
                operation: "mark_referenced".to_string(),
            });
        }
        let episode = item
            .episode
            .as_mut()
            .ok_or_else(|| MemoryError::StateConflict {
                resource: id.to_string(),
                state: "non-episodic".to_string(),
                operation: "mark_referenced".to_string(),
            })?;
        episode.mark_referenced(now)
    }

    /// Expire reconsolidation windows whose labile period has passed.
    fn reconsolidation_close(&self, now: i64) -> Result<MaintenanceReport> {
        let mut state = self.lock();
        let mut expired = 0u64;
        for item in state.items.values_mut() {
            for window in item.windows.iter_mut() {
                if window.state == crate::domain::WindowState::Open
                    && window.expire_if_due(now) == crate::domain::WindowState::Expired
                {
                    expired += 1;
                }
            }
        }
        if expired > 0 {
            state.index_stale = true;
        }
        Ok(MaintenanceReport {
            summary: format!("closed {expired} reconsolidation windows"),
            touched: expired,
            checkpoint: Some(format!("reconsolidation_close:{expired}")),
        })
    }
}
