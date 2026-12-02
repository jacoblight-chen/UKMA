//! Agent hook plugin (P5-T2).
//!
//! Provides the integration seam between UKMA's memory service and
//! external agent runtimes (Claude Code, Copilot Agent, custom LLM loops).
//! The `AgentHook` trait defines the lifecycle callbacks; `UkmaAgentHook`
//! is the concrete implementation that routes through MemoryService.

use serde::{Deserialize, Serialize};

/// A message in an agent conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    /// Role: "user", "assistant", or "system".
    pub role: String,
    /// Message content.
    pub content: String,
}

/// Context to inject at the start of an agent turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnContext {
    /// Retrieved memory snippets to include in the prompt.
    pub memories: Vec<String>,
    /// Active procedures relevant to the task.
    pub procedures: Vec<String>,
    /// Active constraints/instructions.
    pub instructions: Vec<String>,
}

/// The result of a post-turn processing step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnResult {
    /// New memories extracted from this turn.
    pub new_memories: usize,
    /// Any warnings.
    pub warnings: Vec<String>,
}

/// The agent hook trait — implement this to integrate any agent runtime.
pub trait AgentHook: Send + Sync {
    /// Called before each agent turn. Returns context to inject.
    fn on_turn_start(&self, user_message: &str) -> Option<TurnContext>;

    /// Called after each agent turn completes.
    fn on_turn_end(&self, user_message: &str, assistant_response: &str) -> Option<TurnResult>;

    /// Called when the session starts.
    fn on_session_start(&self, session_id: &str);

    /// Called when the session ends.
    fn on_session_end(&self, session_id: &str);
}

/// A no-op hook for testing.
#[derive(Debug, Clone, Default)]
pub struct NullAgentHook;

impl AgentHook for NullAgentHook {
    fn on_turn_start(&self, _user_message: &str) -> Option<TurnContext> {
        None
    }
    fn on_turn_end(&self, _user_message: &str, _assistant_response: &str) -> Option<TurnResult> {
        None
    }
    fn on_session_start(&self, _session_id: &str) {}
    fn on_session_end(&self, _session_id: &str) {}
}

/// Configuration for the UKMA agent hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UkmaHookConfig {
    /// Maximum number of memories to retrieve per turn.
    pub max_memories_per_turn: usize,
    /// Minimum relevance score (0.0–1.0).
    pub min_relevance: f64,
    /// Whether to extract memories on turn end.
    pub extract_on_turn_end: bool,
    /// Whether to inject active procedures.
    pub inject_procedures: bool,
}

impl Default for UkmaHookConfig {
    fn default() -> Self {
        Self {
            max_memories_per_turn: 5,
            min_relevance: 0.3,
            extract_on_turn_end: true,
            inject_procedures: true,
        }
    }
}

/// A simple in-memory agent hook that logs interactions.
/// In production, this would delegate to MemoryService + ReactExtractor.
#[derive(Debug)]
pub struct LoggingAgentHook {
    config: UkmaHookConfig,
    turn_count: std::sync::atomic::AtomicU32,
}

impl LoggingAgentHook {
    /// Create with default configuration.
    pub fn new() -> Self {
        Self {
            config: UkmaHookConfig::default(),
            turn_count: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Create with custom configuration.
    pub fn with_config(config: UkmaHookConfig) -> Self {
        Self {
            config,
            turn_count: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Get the current turn count.
    pub fn turns(&self) -> u32 {
        self.turn_count.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Default for LoggingAgentHook {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentHook for LoggingAgentHook {
    fn on_turn_start(&self, _user_message: &str) -> Option<TurnContext> {
        let n = self
            .turn_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        // In a full implementation, this would query MemoryService
        // for relevant memories matching user_message.
        Some(TurnContext {
            memories: vec![format!("[context] turn {n}")],
            procedures: Vec::new(),
            instructions: Vec::new(),
        })
    }

    fn on_turn_end(&self, _user_message: &str, _assistant_response: &str) -> Option<TurnResult> {
        if !self.config.extract_on_turn_end {
            return None;
        }
        // In a full implementation, this would run ReactExtractor.
        Some(TurnResult {
            new_memories: 0,
            warnings: Vec::new(),
        })
    }

    fn on_session_start(&self, _session_id: &str) {
        self.turn_count
            .store(0, std::sync::atomic::Ordering::Relaxed);
    }

    fn on_session_end(&self, _session_id: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_hook_returns_none() {
        let hook = NullAgentHook;
        assert!(hook.on_turn_start("hello").is_none());
        assert!(hook.on_turn_end("hello", "world").is_none());
    }

    #[test]
    fn logging_hook_counts_turns() {
        let hook = LoggingAgentHook::new();
        assert_eq!(hook.turns(), 0);
        let ctx = hook.on_turn_start("hello");
        assert!(ctx.is_some());
        assert_eq!(hook.turns(), 1);
        hook.on_turn_end("hello", "world");
        assert_eq!(hook.turns(), 1);
    }

    #[test]
    fn logging_hook_respects_extract_disabled() {
        let hook = LoggingAgentHook::with_config(UkmaHookConfig {
            extract_on_turn_end: false,
            ..Default::default()
        });
        assert!(hook.on_turn_end("a", "b").is_none());
    }

    #[test]
    fn session_lifecycle_resets_count() {
        let hook = LoggingAgentHook::new();
        hook.on_session_start("s1");
        hook.on_turn_start("a");
        assert_eq!(hook.turns(), 1);
        hook.on_session_end("s1");
        hook.on_session_start("s2");
        assert_eq!(hook.turns(), 0);
    }
}
