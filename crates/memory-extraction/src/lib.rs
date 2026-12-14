//! Memory extraction (ADR-065, M9-S04).
//!
//! This crate is the only place where an LLM touches memory. It sits **above**
//! `memory-domain`: it produces validated proposals and hands them to the domain,
//! never the other way round.
//!
//! Layering contract:
//! - `memory-domain` never calls an LLM and never depends on this crate;
//! - this crate depends on `memory-domain` (for the wire types) and on the
//!   `intelligence-core` ports (for `LlmProvider`);
//! - a failed extraction must leave existing memory byte-identical.

pub mod agent_hook;
pub mod batch_merger;
pub mod chat_agent;
pub mod compile_author;
pub mod compile_llm_policy;
pub mod consolidation_bridge;
pub mod consolidation_port;
pub mod extraction_service;
pub mod in_place_consolidation;
pub mod map_reduce_author;
pub mod memory_schema;
pub mod merge_engine;
pub mod model_compiler;
pub mod planner;
pub mod proposal_queue;
pub mod react_extractor;
pub mod reader_model;
pub mod session_hook;

pub use agent_hook::{hook_context, UkmaAgentHook};
pub use chat_agent::{ChatAgent, ChatAgentError, ChatTurnResult};
pub use compile_author::LlmCompileAuthor;
pub use consolidation_port::{ConsolidationDecision, LlmConsolidationPort};
pub use extraction_service::{
    ConfigSource, ExtractionFailure, ExtractionOutcome, ExtractionService, ExtractorConfig,
    MemoryProposal, ENV_API_KEY, ENV_BASE_URL, ENV_MODEL,
};
pub use map_reduce_author::MapReduceCompileAuthor;
pub use memory_schema::{ExtractionConfig, FieldDef, MemoryType, MemoryTypeSchema};
pub use model_compiler::{enabled_from_env as compile_model_enabled, ModelCompiler};
pub use planner::LlmPlanner;
pub use proposal_queue::{DrainOutcome, PendingExtraction, ProposalQueue, ProposalQueueConfig};
pub use react_extractor::{ExtractedMemory, ExtractionResult, ReactExtractor, TurnInput};
pub use reader_model::{
    LlmReaderModel, ReaderInput, ReaderModelError, ReaderModelPort, ReaderScore,
};
