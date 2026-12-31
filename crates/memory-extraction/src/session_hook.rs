//! Session commit hook (P3-T6, §7.5).
//!
//! UNWIRED (2026-12-31, OP-C2): no production caller — the pipeline below is
//! driven by its own tests only; the shipped path is a caller submitting
//! `memory.extract`. See `docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2.
//!
//! Hooks into the session lifecycle to trigger extraction at the right
//! moments: on turn completion, on session close, and on explicit flush.
//! Coordinates the ReactExtractor → BatchMerger → MemoryService pipeline.

use crate::batch_merger::BatchMerger;
use crate::memory_schema::ExtractionConfig;
use crate::react_extractor::{ReactExtractor, TurnInput};
use intelligence_core::llm_provider::LlmProvider;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Configuration for the session commit hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitHookConfig {
    /// Extract after every N turns (0 = only on session close).
    pub extract_every_n_turns: u32,
    /// Whether to extract on session close.
    pub extract_on_close: bool,
    /// Maximum turns to look back for context.
    pub context_window: usize,
}

impl Default for CommitHookConfig {
    fn default() -> Self {
        Self {
            extract_every_n_turns: 5,
            extract_on_close: true,
            context_window: 10,
        }
    }
}

/// A recorded turn in the session buffer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BufferedTurn {
    /// Turn index.
    pub index: u32,
    /// User message.
    pub user_message: String,
    /// Assistant response.
    pub assistant_message: String,
    /// Timestamp (epoch millis).
    pub timestamp_ms: u64,
}

/// The session commit hook.
pub struct SessionCommitHook {
    config: CommitHookConfig,
    extractor: Arc<ReactExtractor>,
    #[allow(dead_code)]
    batch_merger: BatchMerger,
    buffer: Mutex<Vec<BufferedTurn>>,
    turn_count: Mutex<u32>,
}

impl SessionCommitHook {
    /// Create a new hook.
    pub fn new(
        llm: Arc<dyn LlmProvider>,
        extraction_config: ExtractionConfig,
        commit_config: CommitHookConfig,
    ) -> Self {
        let extractor = Arc::new(ReactExtractor::new(llm, extraction_config));
        Self {
            config: commit_config,
            extractor,
            batch_merger: BatchMerger::new(),
            buffer: Mutex::new(Vec::new()),
            turn_count: Mutex::new(0),
        }
    }

    /// Record a completed turn. Triggers extraction if configured.
    pub fn on_turn_complete(
        &self,
        user_message: impl Into<String>,
        assistant_message: impl Into<String>,
    ) -> Option<crate::react_extractor::ExtractionResult> {
        let mut count = ukma_types::lock::lock_recover(&self.turn_count);
        *count += 1;
        let turn_num = *count;

        let mut buffer = ukma_types::lock::lock_recover(&self.buffer);
        buffer.push(BufferedTurn {
            index: turn_num,
            user_message: user_message.into(),
            assistant_message: assistant_message.into(),
            timestamp_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        });

        // Trim buffer to context window.
        while buffer.len() > self.config.context_window {
            buffer.remove(0);
        }

        // Check if we should extract now.
        if self.config.extract_every_n_turns == 0 {
            return None;
        }
        if !turn_num.is_multiple_of(self.config.extract_every_n_turns) {
            return None;
        }

        // Build turn inputs from buffer.
        let turns: Vec<TurnInput> = buffer
            .iter()
            .map(|t| TurnInput {
                index: t.index,
                user_message: t.user_message.clone(),
                assistant_message: t.assistant_message.clone(),
            })
            .collect();

        drop(buffer);
        self.extractor.extract(&turns).ok()
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the unwired extraction pipeline (OP-C2); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Trigger extraction on session close.
    pub fn on_session_close(&self) -> Option<crate::react_extractor::ExtractionResult> {
        if !self.config.extract_on_close {
            return None;
        }
        let buffer = ukma_types::lock::lock_recover(&self.buffer);
        if buffer.is_empty() {
            return None;
        }
        let turns: Vec<TurnInput> = buffer
            .iter()
            .map(|t| TurnInput {
                index: t.index,
                user_message: t.user_message.clone(),
                assistant_message: t.assistant_message.clone(),
            })
            .collect();
        drop(buffer);
        self.extractor.extract(&turns).ok()
    }

    /// Explicitly flush: extract all buffered turns.
    pub fn flush(&self) -> Option<crate::react_extractor::ExtractionResult> {
        let buffer = ukma_types::lock::lock_recover(&self.buffer);
        if buffer.is_empty() {
            return None;
        }
        let turns: Vec<TurnInput> = buffer
            .iter()
            .map(|t| TurnInput {
                index: t.index,
                user_message: t.user_message.clone(),
                assistant_message: t.assistant_message.clone(),
            })
            .collect();
        drop(buffer);
        self.extractor.extract(&turns).ok()
    }

    /// Get the number of buffered turns.
    pub fn buffered_turns(&self) -> usize {
        ukma_types::lock::lock_recover(&self.buffer).len()
    }

    /// Clear the buffer without extracting.
    pub fn clear_buffer(&self) {
        ukma_types::lock::lock_recover(&self.buffer).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::NullLlm;

    #[test]
    fn hook_buffers_turns() {
        let llm = Arc::new(NullLlm::default());
        let hook = SessionCommitHook::new(
            llm,
            ExtractionConfig::default(),
            CommitHookConfig {
                extract_every_n_turns: 0,
                extract_on_close: false,
                context_window: 10,
            },
        );
        assert_eq!(hook.buffered_turns(), 0);
        hook.on_turn_complete("hello", "hi");
        assert_eq!(hook.buffered_turns(), 1);
        hook.on_turn_complete("how are you", "good");
        assert_eq!(hook.buffered_turns(), 2);
    }

    #[test]
    fn hook_triggers_extraction_at_interval() {
        let llm = Arc::new(NullLlm::default());
        let hook = SessionCommitHook::new(
            llm,
            ExtractionConfig::default(),
            CommitHookConfig {
                extract_every_n_turns: 2,
                extract_on_close: true,
                context_window: 10,
            },
        );
        // First turn: no extraction (1 % 2 != 0).
        let result = hook.on_turn_complete("a", "b");
        assert!(result.is_none());
        // Second turn: extraction triggered.
        let result = hook.on_turn_complete("c", "d");
        assert!(result.is_some());
    }

    #[test]
    fn hook_flush_extracts_all() {
        let llm = Arc::new(NullLlm::default());
        let hook = SessionCommitHook::new(
            llm,
            ExtractionConfig::default(),
            CommitHookConfig {
                extract_every_n_turns: 0,
                extract_on_close: false,
                context_window: 10,
            },
        );
        hook.on_turn_complete("x", "y");
        let result = hook.flush();
        assert!(result.is_some());
    }

    #[test]
    fn hook_clear_buffer() {
        let llm = Arc::new(NullLlm::default());
        let hook = SessionCommitHook::new(
            llm,
            ExtractionConfig::default(),
            CommitHookConfig::default(),
        );
        hook.on_turn_complete("a", "b");
        assert_eq!(hook.buffered_turns(), 1);
        hook.clear_buffer();
        assert_eq!(hook.buffered_turns(), 0);
    }
}
