//! Maintenance algorithms for the registered job kinds (M9-S05).
//!
//! A child module of `service` so the algorithms can read the canonical state
//! without exposing it. Each method is idempotent: running the same kind twice
//! at the same instant changes nothing the second time, which is what makes the
//! worker's retry and checkpoint logic safe.

use super::*;
use crate::fsrs;
use crate::jobs::JobKind;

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

impl MemoryService {
    /// Whether this build can actually run `kind`.
    ///
    /// Two kinds stay unavailable on purpose: `consolidation` needs an
    /// extraction port (the domain never calls a model, ADR-065) and
    /// `translation_cache_warm` needs a translation cache port that this build
    /// does not wire. Reporting them is the honest answer (INV-06).
    pub fn maintenance_available(kind: JobKind) -> bool {
        !matches!(kind, JobKind::Consolidation | JobKind::TranslationCacheWarm)
    }

    /// Why a kind is unavailable, phrased for an operator.
    pub fn maintenance_gap(kind: JobKind) -> Option<&'static str> {
        match kind {
            JobKind::Consolidation => Some(
                "consolidation needs an extraction port; the domain never calls a model (ADR-065)",
            ),
            JobKind::TranslationCacheWarm => {
                Some("no translation cache port is wired in this build")
            }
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
            other => Err(MemoryError::CapabilityUnavailable {
                capability: Self::maintenance_gap(other)
                    .unwrap_or("maintenance algorithm")
                    .to_string(),
            }),
        }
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
