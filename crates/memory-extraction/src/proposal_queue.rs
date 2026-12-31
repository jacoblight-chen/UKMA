//! One-proposal-per-turn extractor behind a queue (M9-S13-T6).
//!
//! UNWIRED (2026-12-31, OP-C2): no production caller — this module is driven by
//! its own tests only. See `docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2.
//!
//! Prevents LLM overload by ensuring at most one extraction proposal is
//! processed per turn. Proposals that cannot be processed immediately are
//! queued and drained on subsequent turns or an explicit flush.

use crate::react_extractor::{ExtractionResult, ReactExtractor, TurnInput};
use intelligence_core::llm_provider::LlmProvider;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// A pending extraction request in the queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingExtraction {
    /// Session identifier.
    pub session_id: String,
    /// Turn index that triggered this extraction.
    pub turn_index: u32,
    /// Turns to extract from.
    pub turns: Vec<TurnInput>,
}

impl PendingExtraction {
    /// Create a new pending extraction.
    pub fn new(session_id: impl Into<String>, turn_index: u32, turns: Vec<TurnInput>) -> Self {
        Self {
            session_id: session_id.into(),
            turn_index,
            turns,
        }
    }
}

/// Configuration for the proposal queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposalQueueConfig {
    /// Maximum number of pending extractions before new ones are dropped.
    pub max_pending: usize,
    /// Whether to process one proposal per turn automatically.
    pub auto_drain_per_turn: bool,
}

impl Default for ProposalQueueConfig {
    fn default() -> Self {
        Self {
            max_pending: 8,
            auto_drain_per_turn: true,
        }
    }
}

/// The outcome of a queue drain operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrainOutcome {
    /// No proposals were pending.
    Empty,
    /// One proposal was processed successfully.
    Processed {
        /// The session the extraction belonged to.
        session_id: String,
        /// The result.
        result: ExtractionResult,
    },
    /// The proposal failed; it was removed from the queue.
    Failed {
        /// The session the extraction belonged to.
        session_id: String,
        /// Error description.
        error: String,
    },
}

/// A queue that processes at most one extraction proposal per drain.
///
/// This prevents LLM overload: even if many turns trigger extraction, only
/// one proposal is processed per turn. Remaining proposals wait for the next
/// turn or an explicit `drain_all`.
pub struct ProposalQueue {
    config: ProposalQueueConfig,
    extractor: Arc<ReactExtractor>,
    queue: Mutex<VecDeque<PendingExtraction>>,
}

impl ProposalQueue {
    /// Create a new queue.
    pub fn new(
        llm: Arc<dyn LlmProvider>,
        extractor: ReactExtractor,
        config: ProposalQueueConfig,
    ) -> Self {
        let _ = llm; // extractor already holds the LLM
        Self {
            config,
            extractor: Arc::new(extractor),
            queue: Mutex::new(VecDeque::new()),
        }
    }

    /// Enqueue a new extraction request. Returns `false` if the queue is full.
    pub fn enqueue(&self, request: PendingExtraction) -> bool {
        let mut queue = ukma_types::lock::lock_recover(&self.queue);
        if queue.len() >= self.config.max_pending {
            return false;
        }
        queue.push_back(request);
        true
    }

    /// Number of pending extractions.
    pub fn pending_count(&self) -> usize {
        ukma_types::lock::lock_recover(&self.queue).len()
    }

    /// Drain exactly one proposal (the oldest). If `auto_drain_per_turn` is
    /// false, this always returns `Empty` — use `drain_all` instead.
    pub fn drain_one(&self) -> DrainOutcome {
        if !self.config.auto_drain_per_turn {
            return DrainOutcome::Empty;
        }
        let request = match ukma_types::lock::lock_recover(&self.queue).pop_front() {
            Some(req) => req,
            None => return DrainOutcome::Empty,
        };
        match self.extractor.extract(&request.turns) {
            Ok(result) => DrainOutcome::Processed {
                session_id: request.session_id,
                result,
            },
            Err(error) => DrainOutcome::Failed {
                session_id: request.session_id,
                error: error.to_string(),
            },
        }
    }

    /// Drain all pending proposals. Returns results in FIFO order.
    pub fn drain_all(&self) -> Vec<DrainOutcome> {
        let mut outcomes = Vec::new();
        loop {
            let outcome = self.drain_one_forced();
            match outcome {
                DrainOutcome::Empty => break,
                _ => outcomes.push(outcome),
            }
        }
        outcomes
    }

    /// Internal: drain one regardless of auto_drain_per_turn.
    fn drain_one_forced(&self) -> DrainOutcome {
        let request = match ukma_types::lock::lock_recover(&self.queue).pop_front() {
            Some(req) => req,
            None => return DrainOutcome::Empty,
        };
        match self.extractor.extract(&request.turns) {
            Ok(result) => DrainOutcome::Processed {
                session_id: request.session_id,
                result,
            },
            Err(error) => DrainOutcome::Failed {
                session_id: request.session_id,
                error: error.to_string(),
            },
        }
    }

    /// Clear the queue without processing.
    pub fn clear(&self) {
        ukma_types::lock::lock_recover(&self.queue).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory_schema::ExtractionConfig;
    use intelligence_core::llm_provider::NullLlm;

    fn test_queue(max_pending: usize) -> ProposalQueue {
        let llm: Arc<dyn LlmProvider> = Arc::new(NullLlm::default());
        let extractor = ReactExtractor::new(Arc::clone(&llm), ExtractionConfig::default());
        ProposalQueue::new(
            Arc::clone(&llm),
            extractor,
            ProposalQueueConfig {
                max_pending,
                auto_drain_per_turn: true,
            },
        )
    }

    #[test]
    fn queue_buffers_and_drains_one_at_a_time() {
        let q = test_queue(4);
        let t = |i: u32| TurnInput {
            index: i,
            user_message: format!("u{i}"),
            assistant_message: format!("a{i}"),
        };
        assert!(q.enqueue(PendingExtraction::new("s1", 1, vec![t(1)])));
        assert!(q.enqueue(PendingExtraction::new("s1", 2, vec![t(2)])));
        assert_eq!(q.pending_count(), 2);

        let first = q.drain_one();
        assert!(matches!(first, DrainOutcome::Processed { .. }));
        assert_eq!(q.pending_count(), 1);

        let second = q.drain_one();
        assert!(matches!(second, DrainOutcome::Processed { .. }));
        assert_eq!(q.pending_count(), 0);

        let empty = q.drain_one();
        assert_eq!(empty, DrainOutcome::Empty);
    }

    #[test]
    fn queue_respects_max_pending() {
        let q = test_queue(2);
        let t = |i: u32| TurnInput {
            index: i,
            user_message: format!("u{i}"),
            assistant_message: format!("a{i}"),
        };
        assert!(q.enqueue(PendingExtraction::new("s", 1, vec![t(1)])));
        assert!(q.enqueue(PendingExtraction::new("s", 2, vec![t(2)])));
        // Third should be rejected.
        assert!(!q.enqueue(PendingExtraction::new("s", 3, vec![t(3)])));
        assert_eq!(q.pending_count(), 2);
    }

    #[test]
    fn drain_all_processes_everything_in_fifo_order() {
        let q = test_queue(8);
        let t = |i: u32| TurnInput {
            index: i,
            user_message: format!("u{i}"),
            assistant_message: format!("a{i}"),
        };
        q.enqueue(PendingExtraction::new("s1", 1, vec![t(1)]));
        q.enqueue(PendingExtraction::new("s2", 2, vec![t(2)]));
        q.enqueue(PendingExtraction::new("s3", 3, vec![t(3)]));

        let outcomes = q.drain_all();
        assert_eq!(outcomes.len(), 3);
        assert_eq!(q.pending_count(), 0);
        // Verify FIFO: first outcome is s1.
        match &outcomes[0] {
            DrainOutcome::Processed { session_id, .. } => assert_eq!(session_id, "s1"),
            other => panic!("expected Processed, got {other:?}"),
        }
    }

    #[test]
    fn auto_drain_disabled_returns_empty() {
        let llm: Arc<dyn LlmProvider> = Arc::new(NullLlm::default());
        let extractor = ReactExtractor::new(Arc::clone(&llm), ExtractionConfig::default());
        let q = ProposalQueue::new(
            Arc::clone(&llm),
            extractor,
            ProposalQueueConfig {
                max_pending: 4,
                auto_drain_per_turn: false,
            },
        );
        let t = TurnInput {
            index: 1,
            user_message: "hi".into(),
            assistant_message: "hello".into(),
        };
        q.enqueue(PendingExtraction::new("s", 1, vec![t]));
        assert_eq!(q.pending_count(), 1);
        // drain_one respects the flag.
        assert_eq!(q.drain_one(), DrainOutcome::Empty);
        // But drain_all still works (it uses forced drain).
        let outcomes = q.drain_all();
        assert_eq!(outcomes.len(), 1);
    }

    #[test]
    fn clear_removes_all_pending() {
        let q = test_queue(8);
        let t = TurnInput {
            index: 1,
            user_message: "hi".into(),
            assistant_message: "hello".into(),
        };
        q.enqueue(PendingExtraction::new("s", 1, vec![t.clone()]));
        q.enqueue(PendingExtraction::new("s", 2, vec![t]));
        assert_eq!(q.pending_count(), 2);
        q.clear();
        assert_eq!(q.pending_count(), 0);
    }
}
