//! Fractal Memory domain: canonical types (§21, §34.1), FSRS/TTL (§23),
//! folding and eviction (§22), paging and reconsolidation (§23.4), agent scopes
//! (§26.4), trust (§26.1), facts and conflicts (§25.4, §27.1), the nine-stage
//! consolidation pipeline (§27.1), procedures (§27.2), poisoning defence
//! (§26.3), multilingual gates (§25), maintenance jobs (§27.3), entropy
//! summarisation (§23.3), deletion (§34) and the 25 memory operations.
//!
//! Normative source: `docs/UKMA_v0.2.0_Full_Spec.md`.
//!
//! Constraints that apply to this crate from day one:
//! - MUST NOT depend on any database SDK or vendor backend crate (ADR-021).
//! - MUST NOT define a second public API registry or error enum (ADR-034, ADR-035).
//! - The context budget and the folding/eviction/paging algorithms come from
//!   `context-engine`; BM25, cosine and RRF come from `retrieval-engine`. This
//!   crate never carries a second implementation of any of them.
//! - Capability gaps MUST be reported, never silently degraded (ADR-022).

pub mod code_link_bridge;
pub mod compile;
pub mod consolidation;
pub mod deletion;
pub mod domain;
mod domain_privacy;
pub mod entropy;
pub mod episodic;
pub mod extraction;
pub mod facts;
pub mod fsrs;
pub mod index;
pub mod jobs;
pub mod language;
pub mod persistence;
pub mod poisoning;
pub mod procedures;
pub mod query_plan;
pub mod reconsolidation;
pub mod scope;
pub mod search;
pub mod semantic;
pub mod service;
pub mod session;
pub mod skill;
pub mod skill_source;
pub mod source_guard;
pub mod summary;
pub mod time;
pub mod translation_cache;
pub mod trust;
pub mod validity;

pub use compile::{
    compile, CompileKind, CompileRecord, CompiledContext, CompiledSection, CompiledSource,
};
pub use domain::{
    BudgetView, ChangeReceipt, DeletionReceipt, EpisodeOutcome, EpisodeState, EpisodeType,
    EvictionPlan, FoldedResult, MemoryError, MemoryKind, MemoryPatch, MemoryQuery, MemoryView,
    Page, ProcedureState, ProcedureView, Ref, Result, Trust, WorkingState,
};
pub use episodic::{Episode, SweepAction, SweepDecision};
pub use extraction::{ExtractionRecord, ExtractionState, ProposalDecision, ProposalRecord};
pub use facts::{
    decide_group, false_friend_check, gated_relation, merge_confidence, promotion_score,
    ClaimRelation, FalseFriendCheck, GroupDecision, PromotionGate, SemanticFact, UserSignal,
    FALSE_FRIEND_DROP, PROMOTION_SCORE_THRESHOLD,
};
pub use fsrs::{FsrsState, RetentionError, RetentionGate, RetentionStage};
pub use procedures::{Procedure, ProcedureReview};
pub use query_plan::{
    HeuristicPlanner, Intent, PlannedQuery, QueryKind, QueryPlan, QueryPlanner, QueryResult,
    SearchReport, MAX_PLANNED_QUERIES, PLAN_RRF_K,
};
pub use reconsolidation::{MemoryRecord, MemoryRevision, Window};
pub use service::{FixedClock, FractalMemoryPort, MemoryService, SystemClock};
pub use skill::{
    compile_rule, describe_rule, rule_matches, skill_digest, Rule, RuleClause, RuleField, RuleOp,
    RuleSubject, Skill,
};
pub use skill_source::{
    deny_direct_local_skill_input, describe_skill_sources, is_git_skill_source, is_inside_repo,
    parse_git_skill_source, resolve_skill_names, walk_skill_dirs, SkillDir, SkillGitSource,
};
pub use source_guard::{
    is_full_commit_sha, is_git_repo_url, is_network_source, looks_like_local_path,
    normalize_bearer, parse_git_source_url, validate_skill_name, validate_skill_subdir,
    ParsedGitSource, MAX_SKILL_NAME_LENGTH,
};
pub use summary::{Freshness, SummarySidecar, ABSTRACT_MAX_CHARS, OVERVIEW_MAX_CHARS};
pub use trust::{AuthzDecision, BetaState, KalmanState, TrustColumns, TrustRank};
