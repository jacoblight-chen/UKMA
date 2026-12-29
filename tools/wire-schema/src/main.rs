//! Emits the wire payload JSON Schemas for the four domain crates.
//!
//! The schemas in `contracts/schema/v1/wire.schema.json` are *generated* from
//! the Rust request/response types that the MCP gateway actually decodes and
//! encodes, so the published contract cannot drift from the implementation
//! (ADR-058). Run `cargo run -p ukma-wire-schema` to regenerate and
//! `cargo run -p ukma-wire-schema -- --check` to verify.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use schemars::{schema_for, JsonSchema};
use serde_json::{json, Map, Value};

use code_intelligence as ci;
use database_intelligence as dbi;
use document_intelligence as di;
use memory_domain as mem;
use traceability_engine as tr;

/// Registry path, relative to the crate directory (used by the tests).
#[cfg(test)]
const REGISTRY: &str = "../../contracts/api/operation-registry.yaml";
/// Output path, relative to the crate directory when run through `cargo run`.
const OUTPUT: &str = "contracts/schema/v1/wire.schema.json";

macro_rules! wire_table {
    ($m:ident) => {
        $m! {
        ("code.analyze_complexity", "request", ci::domain::ComplexityQuery),
        ("code.analyze_complexity", "response", Vec<ci::domain::ComplexityReport>),
        ("code.analyze_impact", "request", ci::domain::ImpactQuery),
        ("code.analyze_impact", "response", ci::domain::ImpactReport),
        ("code.analyze_repository", "request", ci::domain::AnalyzeRepository),
        ("code.analyze_repository", "response", ci::domain::JobHandle),
        ("code.find_by_signature", "request", ci::domain::SignatureQuery),
        ("code.find_by_signature", "response", ci::domain::Page<ci::Symbol>),
        ("code.find_circular_deps", "request", ci::domain::CircularDepsQuery),
        ("code.find_circular_deps", "response", ci::domain::Page<ci::domain::CircularDependency>),
        ("code.find_dead_imports", "request", ci::domain::DeadImportsQuery),
        ("code.find_dead_imports", "response", ci::domain::Page<ci::domain::DeadImport>),
        ("code.find_entry_points", "request", ci::domain::EntryPointsQuery),
        ("code.find_entry_points", "response", ci::domain::Page<ci::domain::EntryPoint>),
        ("code.find_hot_paths", "request", ci::domain::HotPathsQuery),
        ("code.find_hot_paths", "response", Vec<ci::domain::HotPath>),
        ("code.find_related_tests", "request", ci::domain::RelatedTestsQuery),
        ("code.find_related_tests", "response", ci::domain::Page<ci::domain::RelatedTest>),
        ("code.get_ai_context", "request", ci::domain::AiContextQuery),
        ("code.get_ai_context", "response", ci::domain::AiContextResult),
        ("code.get_curated_context", "request", ci::domain::CuratedContextQuery),
        ("code.get_curated_context", "response", ci::domain::CuratedContext),
        ("code.get_module_summary", "request", ci::domain::ModuleSummaryQuery),
        ("code.get_module_summary", "response", ci::domain::Page<ci::domain::ModuleSummary>),
        ("code.index_files", "request", ci::domain::IndexFiles),
        ("code.index_files", "response", ci::domain::IndexedRevision),
        ("code.parse_file", "request", ci::domain::ParseFile),
        ("code.parse_file", "response", ci::ParsedSource),
        ("code.pr_context", "request", ci::domain::PrContextQuery),
        ("code.pr_context", "response", ci::domain::PrContextReport),
        ("code.search_by_error", "request", ci::domain::ErrorSearchQuery),
        ("code.search_by_error", "response", ci::domain::Page<ci::domain::ErrorMatch>),
        ("code.search_by_pattern", "request", ci::domain::PatternSearchQuery),
        ("code.search_by_pattern", "response", ci::domain::Page<ci::domain::PatternMatch>),
        // CodeGraph parity (Phase 8 gap closure).
        ("code.find_implementors", "request", ci::domain::FindImplementorsQuery),
        ("code.find_implementors", "response", ci::domain::Page<ci::domain::ImplementorMatch>),
        ("code.traverse", "request", ci::domain::TraverseQuery),
        ("code.traverse", "response", ci::domain::TraverseResult),
        ("code.get_detailed_symbol", "request", ci::domain::GetDetailedSymbolQuery),
        ("code.get_detailed_symbol", "response", ci::domain::DetailedSymbol),
        ("code.index_directory", "request", ci::domain::IndexDirectory),
        ("code.index_directory", "response", ci::domain::IndexedRevision),
        ("code.export_graph", "request", ci::domain::ExportGraphQuery),
        ("code.export_graph", "response", ci::domain::GraphExport),
        ("code.find_importers", "request", ci::domain::FindImportersQuery),
        ("code.find_importers", "response", ci::domain::Page<ci::domain::ImporterMatch>),
        // ADR-079 / ADR-092 (CAPI-34 / CAPI-35): route bindings + graph status.
        ("code.list_routes", "request", ci::domain::ListRoutesQuery),
        ("code.list_routes", "response", ci::domain::Page<ci::domain::RouteBinding>),
        ("code.graph_status", "request", ci::domain::GraphStatusQuery),
        ("code.graph_status", "response", ci::domain::GraphStatusView),
        // Gap-fill batch (2026-12-17: cross-project agent coverage, CAPI-57..62 / SYS-41..48).
        ("code.list_file_tree", "request", ci::domain::FileTreeQuery),
        ("code.list_file_tree", "response", ci::domain::FileTreeResult),
        ("code.control_flow", "request", ci::domain::ControlFlowQuery),
        ("code.control_flow", "response", ci::domain::ControlFlowReport),
        ("hooks.prompt_inject", "request", ci::domain::HookPromptInjectQuery),
        ("hooks.prompt_inject", "response", ci::domain::HookPromptInjectResult),
        ("code.cancel_analysis_job", "request", ci::domain::CancelJob),
        ("code.cancel_analysis_job", "response", ci::domain::JobView),
        ("code.compare_revisions", "request", ci::domain::CodeRevisionDiff),
        ("code.compare_revisions", "response", ci::domain::Page<ci::domain::CodeChange>),
        ("code.find_references", "request", ci::domain::ReferenceQuery),
        ("code.find_references", "response", ci::domain::Page<ci::domain::ReferenceLocation>),
        ("code.find_symbols", "request", ci::domain::SymbolQuery),
        ("code.find_symbols", "response", ci::domain::Page<ci::Symbol>),
        ("code.get_analysis_job", "request", ci::domain::GetJob),
        ("code.get_analysis_job", "response", ci::domain::JobView),
        ("code.get_edit_context", "request", ci::domain::EditContextQuery),
        ("code.get_edit_context", "response", ci::domain::EditContextResult),
        ("code.get_symbol", "request", ci::domain::GetSymbol),
        ("code.get_symbol", "response", ci::Symbol),
        ("code.invalidate_revision", "request", ci::domain::InvalidateCodeRevision),
        ("code.invalidate_revision", "response", ci::domain::ChangeReceipt),
        ("code.query_callees", "request", ci::domain::TraversalQuery),
        ("code.query_callees", "response", ci::domain::Page<ci::CodeEdge>),
        ("code.query_callers", "request", ci::domain::TraversalQuery),
        ("code.query_callers", "response", ci::domain::Page<ci::CodeEdge>),
        ("code.query_dependencies", "request", ci::domain::TraversalQuery),
        ("code.query_dependencies", "response", ci::domain::Page<ci::CodeEdge>),        // W-1.2 contract batch (P3 wire shapes; the implementations land in P3).
        ("code.get_read_context", "request", ci::domain::GetReadContextQuery),
        ("code.get_read_context", "response", ci::domain::ReadContextResult),
        ("code.affected_cross_tier", "request", ci::domain::CrossTierQuery),
        ("code.affected_cross_tier", "response", ci::domain::CrossTierResult),
        ("code.dead_code", "request", ci::domain::DeadCodeQuery),
        ("code.dead_code", "response", ci::domain::Page<ci::domain::DeadCodeItem>),
        ("code.find_by_imports", "request", ci::domain::FindByImportsQuery),
        ("code.find_by_imports", "response", ci::domain::Page<ci::domain::ImportSource>),
        ("code.parameter_flow", "request", ci::domain::ParameterFlowQuery),
        ("code.parameter_flow", "response", ci::domain::ParameterFlowResult),
        ("code.mining_history", "request", ci::domain::MiningHistoryQuery),
        ("code.mining_history", "response", ci::domain::MiningHistoryResult),
        ("code.mining_history_file", "request", ci::domain::MiningHistoryFileQuery),
        ("code.mining_history_file", "response", ci::domain::MiningHistoryFileResult),
        ("code.search_git_history", "request", ci::domain::GitHistorySearchQuery),
        ("code.search_git_history", "response", ci::domain::Page<ci::domain::GitHistoryMatch>),
        ("code.change_classify", "request", ci::domain::ChangeClassifyQuery),
        ("code.change_classify", "response", ci::domain::ChangeClassifyResult),
        ("code.branch_rescan", "request", ci::domain::BranchRescanQuery),
        ("code.branch_rescan", "response", ci::domain::BranchRescanResult),
        // `ee::EmbeddingModelProfile` is a registry extension type (W-1.12),
        // not a registered operation payload, so it has no wire-table row
        // (SCHEMA_CLOSED: no unregistered operation id is minted for it).
        // Database Intelligence (DBAPI-01..06): connections, profiles, grounded queries.
        ("database.connect", "request", dbi::domain::DatabaseConnect),
        ("database.connect", "response", dbi::domain::ConnectionAck),
        ("database.connections", "request", dbi::domain::DatabaseConnections),
        ("database.connections", "response", dbi::domain::ConnectionListView),
        ("database.disconnect", "request", dbi::domain::DatabaseDisconnect),
        ("database.disconnect", "response", dbi::domain::DatabaseAck),
        ("database.generate", "request", dbi::domain::DatabaseGenerate),
        ("database.generate", "response", dbi::domain::GeneratedContent),
        ("database.profile", "request", dbi::domain::DatabaseProfileQuery),
        ("database.profile", "response", dbi::domain::DatabaseProfile),
        ("database.query", "request", dbi::domain::DatabaseQuery),
        ("database.query", "response", dbi::domain::QueryExecution),
        ("compile.compile", "request", mem::domain::Compile),
        ("compile.compile", "response", mem::domain::CompileResult),
        ("compile.memory_consolidate", "request", mem::domain::CompileMemoryConsolidate),
        ("compile.memory_consolidate", "response", mem::domain::CompileMemoryConsolidateResult),
        ("document.design_gaps", "request", di::domain::DesignGapsQuery),
        ("document.design_gaps", "response", di::domain::DesignGapsResult),
        ("document.verify_design", "request", di::domain::VerifyDesignQuery),
        ("document.verify_design", "response", di::domain::VerifyDesignResult),
        ("gateway.compact", "request", mem::domain::GatewayCompact),
        ("gateway.compact", "response", mem::domain::GatewayCompactResult),
        ("gateway.recall_policy_set", "request", mem::domain::GatewayRecallPolicySet),
        ("gateway.recall_policy_set", "response", mem::domain::GatewayPolicyAck),
        ("gateway.replay", "request", mem::domain::GatewayReplay),
        ("gateway.replay", "response", mem::domain::GatewayReplayResult),
        ("gateway.save", "request", mem::domain::GatewaySave),
        ("gateway.save", "response", mem::domain::GatewaySaveResult),
        ("hooks.ingest_source", "request", mem::domain::HookIngestSource),
        ("hooks.ingest_source", "response", mem::domain::HookIngestSourceResult),
        // The kanban domain (W-1.4 Class-B, clean-room: no upstream
        // reference implementation; the wire shapes are the canonical
        // contract, the state machine lives in the handler).
        ("kanban.board_create", "request", mem::domain::KanbanBoardCreateRequest),
        ("kanban.board_create", "response", mem::domain::KanbanBoardCreateResult),
        ("kanban.board_list", "request", mem::domain::KanbanBoardListRequest),
        ("kanban.board_list", "response", mem::domain::KanbanBoardListResult),
        ("kanban.card_create", "request", mem::domain::KanbanCardCreateRequest),
        ("kanban.card_create", "response", mem::domain::KanbanCardCreateResult),
        ("kanban.card_get", "request", mem::domain::KanbanCardGetRequest),
        ("kanban.card_get", "response", mem::domain::KanbanCardGetResult),
        ("kanban.card_transition", "request", mem::domain::KanbanCardTransitionRequest),
        ("kanban.card_transition", "response", mem::domain::KanbanCardTransitionResult),
        ("mcp_tool.register", "request", mem::domain::McpToolRegister),
        ("mcp_tool.register", "response", mem::domain::McpToolAck),
        ("mcp_tool.find", "request", mem::domain::McpToolFind),
        ("mcp_tool.find", "response", mem::domain::McpToolFindResult),
        ("mcp_tool.invoke", "request", mem::domain::McpToolInvoke),
        ("mcp_tool.invoke", "response", mem::domain::McpToolInvokeResult),
        ("mcp_tool.unregister", "request", mem::domain::McpToolUnregister),
        ("mcp_tool.unregister", "response", mem::domain::McpToolAck),
        ("memory.code_link", "request", mem::domain::MemoryCodeLink),
        ("memory.code_link", "response", mem::domain::LinkAck),
        ("memory.code_unlink", "request", mem::domain::MemoryCodeUnlink),
        ("memory.code_unlink", "response", mem::domain::LinkAck),
        ("memory.merge_gate", "request", mem::domain::MergeGate),
        ("memory.merge_gate", "response", mem::domain::MergeGateResult),
        ("memory.recall_policy_set", "request", mem::domain::RecallPolicySet),
        ("memory.recall_policy_set", "response", mem::domain::RecallPolicySetResult),
        ("memory.remember", "request", mem::domain::Remember),
        ("memory.remember", "response", mem::domain::RememberResult),
        ("memory.session_auto_commit_policy_set", "request", mem::domain::SessionAutoCommitPolicySet),
        ("memory.session_auto_commit_policy_set", "response", mem::domain::SessionAutoCommitPolicySetResult),
        ("memory.validity_set", "request", mem::domain::ValiditySet),
        ("memory.validity_set", "response", mem::domain::ValiditySetResult),
        ("namespace.abstract_generate", "request", mem::domain::AbstractGenerate),
        ("namespace.abstract_generate", "response", mem::domain::AbstractGenerateResult),
        ("namespace.abstract_status", "request", mem::domain::AbstractStatus),
        ("namespace.abstract_status", "response", mem::domain::AbstractStatusResult),
        ("namespace.acl_get", "request", mem::domain::AclGet),
        ("namespace.acl_get", "response", mem::domain::AclGetResult),
        ("namespace.acl_set", "request", mem::domain::AclSet),
        ("namespace.acl_set", "response", mem::domain::AclSetResult),
        ("namespace.bootstrap_inject", "request", mem::domain::BootstrapInject),
        ("namespace.bootstrap_inject", "response", mem::domain::BootstrapInjectResult),
        ("namespace.glob", "request", mem::domain::NamespaceGlob),
        ("namespace.glob", "response", mem::domain::NamespaceGlobResult),
        ("namespace.render_path_vars", "request", mem::domain::RenderPathVars),
        ("namespace.render_path_vars", "response", mem::domain::RenderPathVarsResult),
        ("skill.create", "request", mem::domain::SkillCreate),
        ("skill.create", "response", mem::domain::SkillRecord),
        ("skill.list", "request", mem::domain::SkillList),
        ("skill.list", "response", mem::domain::SkillListResult),
        ("skill.read", "request", mem::domain::SkillRead),
        ("skill.read", "response", mem::domain::SkillRecord),
        ("skill.remove", "request", mem::domain::SkillRemove),
        ("skill.remove", "response", mem::domain::SkillRecord),
        ("skill.update", "request", mem::domain::SkillUpdate),
        ("skill.update", "response", mem::domain::SkillRecord),
        ("system.run_tool", "request", mem::domain::RunTool),
        ("system.run_tool", "response", mem::domain::RunToolResult),
        ("traceability.derivation_get", "request", tr::domain::DerivationGet),
        ("traceability.derivation_get", "response", tr::domain::DerivationProvenance),
        ("traceability.derivation_record", "request", tr::domain::DerivationRecord),
        ("traceability.derivation_record", "response", tr::domain::DerivationProvenance),
        ("traceability.design_verify", "request", tr::domain::DesignVerify),
        ("traceability.design_verify", "response", tr::domain::DesignVerifyResult),
        ("traceability.revalidation_policy_set", "request", tr::domain::RevalidationPolicySet),
        ("traceability.revalidation_policy_set", "response", tr::domain::PolicySetResult),        ("document.cancel_ingest_job", "request", di::domain::CancelJob),
        ("document.cancel_ingest_job", "response", di::domain::JobView),
        ("document.compare_revisions", "request", di::domain::DocumentRevisionDiff),
        ("document.compare_revisions", "response", di::domain::DocDiff),
        ("document.extract_relations", "request", di::domain::ExtractRelations),
        ("document.extract_relations", "response", di::domain::Page<di::domain::ExtractedRelation>),
        ("document.extract_requirements", "request", di::domain::ExtractRequirements),
        ("document.extract_requirements", "response", di::domain::Page<di::domain::RequirementCandidate>),
        ("document.get_document", "request", di::domain::GetDocument),
        ("document.get_document", "response", di::domain::DocumentView),
        ("document.download", "request", di::domain::DocumentDownload),
        ("document.download", "response", di::domain::DocumentDownloadView),
        ("document.get_ingest_job", "request", di::domain::GetJob),
        ("document.get_ingest_job", "response", di::domain::JobView),
        ("document.get_source_span", "request", di::domain::GetSourceSpan),
        ("document.get_source_span", "response", di::domain::SourceSpanView),
        ("document.generate_architecture_doc", "request", di::domain::GenerateArchitectureDoc),
        ("document.generate_architecture_doc", "response", di::domain::ArchitectureDoc),
        ("document.ingest", "request", di::domain::DocumentIngest),
        ("document.ingest", "response", di::domain::JobHandle),
        ("document.invalidate_revision", "request", di::domain::InvalidateDocumentRevision),
        ("document.invalidate_revision", "response", di::domain::ChangeReceipt),
        ("document.list_doc_sources", "request", di::domain::ListDocSources),
        ("document.list_doc_sources", "response", di::domain::Page<di::domain::DocSourceSummary>),
        ("document.list_requirements", "request", di::domain::ListRequirements),
        ("document.list_requirements", "response", di::domain::Page<di::domain::RequirementCandidate>),
        ("document.parse_preview", "request", di::domain::ParsePreview),
        ("document.parse_preview", "response", di::domain::ParsedDocument),
        ("document.review_requirement", "request", di::domain::ReviewRequirement),
        ("document.review_requirement", "response", di::domain::RequirementReviewResult),
        ("document.search", "request", di::domain::SearchDocument),
        ("document.search", "response", di::domain::Page<di::domain::SearchHit>),
        ("document.verify_consistency", "request", di::domain::VerifyConsistency),
        ("document.verify_consistency", "response", di::domain::ConsistencyReport),
        ("document.remove_source", "request", di::domain::RemoveDocSource),
        ("document.remove_source", "response", di::domain::DocDeletionReceipt),
        ("document.describe_media", "request", di::domain::DescribeMedia),
        ("document.describe_media", "response", di::domain::MediaDescription),
        ("document.reindex", "request", di::domain::ReindexDocument),
        ("document.reindex", "response", di::domain::ReindexResult),
        ("system.reindex", "request", di::domain::ReindexSystem),
        ("system.reindex", "response", di::domain::ReindexReport),
        // ADR-084 (S11): the document watch surface.
        ("document.watch", "request", di::domain::DocumentWatch),
        ("document.watch", "response", di::service::WatchView),
        ("document.unwatch", "request", di::domain::DocumentUnwatch),
        ("document.unwatch", "response", di::domain::DocumentUnwatchReceipt),
        ("document.watch_list", "request", di::domain::DocumentWatchList),
        ("document.watch_list", "response", di::domain::DocumentWatchListResult),
        // S12-S09 (G-209, ADR-108): content metadata.
        ("document.set_tags", "request", di::domain::SetDocTags),
        ("document.set_tags", "response", di::domain::SetDocTagsResult),
        ("document.batch_set_tags", "request", di::domain::BatchSetDocTags),
        ("document.batch_set_tags", "response", di::domain::BatchSetDocTagsResult),
        ("document.set_attrs", "request", di::domain::SetDocAttrs),
        ("document.set_attrs", "response", di::domain::SetDocAttrsResult),
        // ADR-090 (tripstream C1): layered context (L0/L1/L2).
        ("document.layers", "request", di::domain::DocumentLayers),
        ("document.layers", "response", di::domain::DocumentLayersResult),
        ("memory.begin_reconsolidation", "request", mem::domain::BeginReconsolidation),
        ("memory.begin_reconsolidation", "response", mem::domain::ReconsolidationWindow),
        // ADR-093 (Track C parity): the chat surface, one turn per call.
        ("memory.chat", "request", mem::domain::ChatTurn),
        ("memory.chat", "response", mem::domain::ChatTurnView),
        ("memory.close_agent_scope", "request", mem::domain::CloseAgentScope),
        ("memory.close_agent_scope", "response", mem::domain::CloseScopeResult),
        ("memory.commit_reconsolidation", "request", mem::domain::CommitReconsolidation),
        ("memory.commit_reconsolidation", "response", mem::domain::ChangeReceipt),
        ("memory.consolidate", "request", mem::domain::Consolidate),
        ("memory.consolidate", "response", mem::domain::JobHandle),
        ("memory.evaluate_eviction", "request", mem::domain::EvaluateEviction),
        ("memory.evaluate_eviction", "response", mem::domain::EvictionPlan),
        ("memory.find_conflicts", "request", mem::domain::FindConflicts),
        ("memory.find_conflicts", "response", mem::domain::Page<mem::domain::MemoryView>),
        ("memory.fold", "request", mem::domain::FoldMemory),
        ("memory.fold", "response", mem::domain::FoldedResult),
        ("memory.forget", "request", mem::domain::ForgetMemory),
        ("memory.forget", "response", mem::domain::DeletionReceipt),
        ("memory.get_budget", "request", mem::domain::GetMemoryBudget),
        ("memory.get_budget", "response", mem::domain::BudgetView),
        ("memory.get_consolidation_job", "request", mem::domain::GetMemoryJob),
        ("memory.get_consolidation_job", "response", mem::domain::JobView),
        ("memory.list_working_blocks", "request", mem::domain::ListWorkingBlocks),
        ("memory.list_working_blocks", "response", mem::domain::Page<mem::domain::MemoryView>),
        ("memory.open_agent_scope", "request", mem::domain::OpenAgentScope),
        ("memory.open_agent_scope", "response", mem::domain::AgentScopeView),
        ("memory.page_in", "request", mem::domain::PageIn),
        ("memory.page_in", "response", mem::domain::PageInResult),
        ("memory.page_out", "request", mem::domain::PageOut),
        ("memory.page_out", "response", mem::domain::PagingReceipt),
        ("memory.propose_fact", "request", mem::domain::ProposeFact),
        ("memory.propose_fact", "response", mem::domain::Ref),
        ("memory.put_working_block", "request", mem::domain::PutWorkingBlock),
        ("memory.put_working_block", "response", mem::domain::Ref),
        ("memory.record_procedure_outcome", "request", mem::domain::RecordProcedureOutcome),
        ("memory.record_procedure_outcome", "response", mem::domain::ChangeReceipt),
        ("memory.register_procedure_candidate", "request", mem::domain::RegisterProcedure),
        ("memory.register_procedure_candidate", "response", mem::domain::ProcedureView),
        ("memory.remove_working_block", "request", mem::domain::RemoveWorkingBlock),
        ("memory.remove_working_block", "response", mem::domain::DeletionReceipt),
        ("memory.retrieve", "request", mem::domain::RetrieveMemory),
        ("memory.retrieve", "response", mem::domain::MemoryView),
        ("memory.review_procedure", "request", mem::domain::ReviewProcedure),
        ("memory.review_procedure", "response", mem::domain::ProcedureView),
        ("memory.search", "request", mem::domain::SearchMemory),
        ("memory.search", "response", mem::domain::Page<mem::domain::MemoryView>),
        ("memory.store_episode", "request", mem::domain::StoreEpisode),
        ("memory.store_episode", "response", mem::domain::ChangeReceipt),
        ("memory.update_revision", "request", mem::domain::UpdateMemory),
        ("memory.update_revision", "response", mem::domain::ChangeReceipt),
        ("memory.verify_fact", "request", mem::domain::VerifyFact),
        ("memory.verify_fact", "response", mem::domain::ChangeReceipt),
        ("memory.context", "request", mem::domain::MemoryContextQuery),
        ("memory.context", "response", mem::domain::MemoryContextResult),
        ("memory.list", "request", mem::domain::ListMemoryQuery),
        ("memory.list", "response", mem::domain::MemoryListPage),
        ("memory.session_append", "request", mem::domain::AppendTurn),
        ("memory.session_append", "response", mem::domain::TurnReceipt),
        ("memory.session_get", "request", mem::domain::GetSession),
        ("memory.session_get", "response", mem::domain::SessionView),
        ("memory.session_list", "request", mem::domain::ListSessions),
        ("memory.session_list", "response", mem::domain::Page<mem::domain::SessionSummary>),
        ("memory.session_commit", "request", mem::domain::CommitSession),
        ("memory.session_commit", "response", mem::domain::SessionCommit),
        ("memory.session_delete", "request", mem::domain::DeleteSession),
        ("memory.session_delete", "response", mem::domain::SessionDeletionReceipt),
        ("memory.extract", "request", mem::domain::StoreExtraction),
    ("memory.extract", "response", mem::domain::ExtractionReceipt),
    ("memory.review_extraction", "request", mem::domain::ReviewExtraction),
    ("memory.review_extraction", "response", mem::domain::ReviewReceipt),
    ("memory.diff", "request", mem::domain::ExtractionDiffRequest),
    ("memory.diff", "response", mem::domain::ExtractionDiff),
    ("memory.refresh_summary", "request", mem::domain::RefreshSummary),
    ("memory.refresh_summary", "response", mem::domain::SummaryRefreshReceipt),
    // MAPI-54 (FMA §3.5): explicit user feedback on a memory item.
    ("memory.user_signal_record", "request", mem::domain::UserSignalRecord),
    ("memory.user_signal_record", "response", mem::domain::UserSignalReceipt),
    ("memory.privacy_upsert", "request", mem::domain::PrivacyUpsert),
    ("memory.privacy_upsert", "response", mem::domain::PrivacyEntryView),
    ("memory.privacy_get", "request", mem::domain::PrivacyGet),
    ("memory.privacy_get", "response", mem::domain::PrivacyEntry),
    ("memory.privacy_activate", "request", mem::domain::PrivacyActivate),
    ("memory.privacy_activate", "response", mem::domain::PrivacyStateView),
    ("memory.privacy_scan", "request", mem::domain::PrivacyScan),
    ("memory.privacy_scan", "response", mem::domain::PrivacyScanResult),
    ("memory.rule_compile", "request", mem::domain::CompileRule),
    ("memory.rule_compile", "response", mem::domain::RuleView),
    ("memory.skill_list", "request", mem::domain::ListSkills),
    ("memory.skill_list", "response", mem::domain::Page<mem::domain::SkillSummary>),
    ("memory.skill_register", "request", mem::domain::RegisterSkill),
    ("memory.skill_register", "response", mem::domain::SkillView),
    // C5 (tripstream P3, ADR-091): skill describe (fetch the full SKILL.md).
    ("memory.skill_get", "request", mem::domain::SkillGet),
    ("memory.skill_get", "response", mem::domain::SkillDetail),
    // Phase 12 S11 (ADR-110): skill find / validate / audit.
    ("memory.skill_find", "request", mem::domain::SkillFind),
    ("memory.skill_find", "response", mem::domain::SkillFindResult),
    ("memory.skill_validate", "request", mem::domain::SkillValidate),
    ("memory.skill_validate", "response", mem::domain::SkillValidateResult),
    ("memory.skill_audit", "request", mem::domain::SkillAudit),
    ("memory.skill_audit", "response", mem::domain::SkillAuditResult),
    // Phase 12 S12 (ADR-111): rule search.
    ("memory.rule_search", "request", mem::domain::RuleSearch),
    ("memory.rule_search", "response", mem::domain::RuleSearchResult),
    ("memory.compile_context", "request", mem::domain::CompileContext),
    ("memory.compile_context", "response", mem::domain::CompiledContextView),
    ("memory.stats", "request", mem::domain::GetMemoryStats),
        ("memory.stats", "response", mem::domain::MemoryStats),
    // ADR-090 (tripstream C1): layered context (L0/L1/L2).
    ("memory.layers", "request", mem::domain::MemoryLayers),
    ("memory.layers", "response", mem::domain::MemoryLayersResult),
    // ADR-080 / ADR-081 / ADR-097 (S12): namespaces, live context, peers.
    ("namespace.write", "request", mem::domain::NamespaceWrite),
    ("namespace.write", "response", mem::domain::NamespaceWriteReceipt),
    ("namespace.edit", "request", mem::domain::NamespaceEdit),
    ("namespace.edit", "response", mem::domain::NamespaceEditReceipt),
    ("namespace.move", "request", mem::domain::NamespaceMove),
    ("namespace.move", "response", mem::domain::NamespaceMoveReceipt),
    ("namespace.remove", "request", mem::domain::NamespaceRemove),
    ("namespace.remove", "response", mem::domain::DeletionReceipt),
    // ADR-109 (Phase 12, S12-S10): FS completion.
    ("namespace.copy", "request", mem::domain::NamespaceCopy),
    ("namespace.copy", "response", mem::domain::NamespaceCopyReceipt),
    ("namespace.mkdir", "request", mem::domain::NamespaceMkdir),
    ("namespace.mkdir", "response", mem::domain::NamespaceMkdirReceipt),
    ("namespace.set_attrs", "request", mem::domain::NamespaceSetAttrs),
    ("namespace.set_attrs", "response", mem::domain::NamespaceSetAttrsResult),
    ("namespace.get_attrs", "request", mem::domain::NamespaceGetAttrs),
    ("namespace.get_attrs", "response", mem::domain::NamespaceGetAttrsResult),
    // tripstream C2 (ADR-089): read-only virtual-FS semantics.
    ("namespace.resolve", "request", mem::domain::NamespaceResolve),
    ("namespace.resolve", "response", mem::domain::NamespaceResolveResult),
    ("namespace.classify", "request", mem::domain::NamespaceClassify),
    ("namespace.classify", "response", mem::domain::NamespaceClassifyResult),
    ("namespace.relative", "request", mem::domain::NamespaceRelative),
    ("namespace.relative", "response", mem::domain::NamespaceRelativeResult),
    ("live.register", "request", mem::domain::LiveRegister),
    ("live.register", "response", mem::domain::LiveNodeView),
    ("live.unregister", "request", mem::domain::LiveUnregister),
    ("live.unregister", "response", mem::domain::DeletionReceipt),
    ("live.list", "request", mem::domain::LiveList),
    ("live.list", "response", mem::domain::Page<mem::domain::LiveNodeView>),
    ("live.status", "request", mem::domain::LiveStatus),
    ("live.status", "response", mem::domain::LiveNodeStatus),
    ("live.sync", "request", mem::domain::LiveSync),
    ("live.sync", "response", mem::domain::LiveSyncResult),
    ("live.find", "request", mem::domain::LiveFind),
    ("live.find", "response", mem::domain::Page<mem::domain::LiveToolMatch>),
    ("live.invoke", "request", mem::domain::LiveInvoke),
    ("live.invoke", "response", mem::domain::LiveInvokeResult),
    ("live.mount", "request", mem::domain::LiveMount),
    ("live.mount", "response", mem::domain::LiveMountView),
    ("live.unmount", "request", mem::domain::LiveUnmount),
    ("live.unmount", "response", mem::domain::DeletionReceipt),
    ("live.mounts", "request", mem::domain::LiveMounts),
    ("live.mounts", "response", mem::domain::Page<mem::domain::LiveMountView>),
    ("peers.share", "request", mem::domain::PeerShare),
    ("peers.share", "response", mem::domain::PeerShareReceipt),
    ("peers.list", "request", mem::domain::PeerList),
    ("peers.list", "response", mem::domain::PeerGrantList),
    ("peers.revoke", "request", mem::domain::PeerRevoke),
    ("peers.revoke", "response", mem::domain::PeerRevokeReceipt),
    ("peers.status", "request", mem::domain::PeerStatus),
    ("peers.status", "response", mem::domain::PeerStatusView),
        // Phase 12 S01 (ADR-101): gateway upstream CRUD.
        ("gateway.upstream_create", "request", mem::domain::UpstreamCreate),
        ("gateway.upstream_create", "response", mem::domain::UpstreamCreateReceipt),
        ("gateway.upstream_list", "request", mem::domain::UpstreamList),
        ("gateway.upstream_list", "response", mem::domain::UpstreamListResult),
        ("gateway.upstream_get", "request", mem::domain::UpstreamGet),
        ("gateway.upstream_get", "response", mem::domain::UpstreamView),
        ("gateway.upstream_update", "request", mem::domain::UpstreamUpdate),
        ("gateway.upstream_update", "response", mem::domain::UpstreamUpdateReceipt),
        ("gateway.upstream_delete", "request", mem::domain::UpstreamDelete),
        ("gateway.upstream_delete", "response", mem::domain::UpstreamDeleteReceipt),
        ("gateway.upstream_test", "request", mem::domain::UpstreamTest),
        ("gateway.upstream_test", "response", mem::domain::UpstreamTestResult),
        ("gateway.upstream_import_vlm", "request", mem::domain::UpstreamImportVlm),
        ("gateway.upstream_import_vlm", "response", mem::domain::UpstreamCreateReceipt),
        // Phase 12 S02 (ADR-102): context profiles + overview.
        ("gateway.profile_upsert", "request", mem::domain::ProfileUpsert),
        ("gateway.profile_upsert", "response", mem::domain::ProfileUpsertReceipt),
        ("gateway.profile_list", "request", mem::domain::ProfileList),
        ("gateway.profile_list", "response", mem::domain::ProfileListResult),
        ("gateway.profile_get", "request", mem::domain::ProfileGet),
        ("gateway.profile_get", "response", mem::domain::ProfileGetResult),
        ("gateway.profile_delete", "request", mem::domain::ProfileDelete),
        ("gateway.profile_delete", "response", mem::domain::ProfileDeleteReceipt),
        ("gateway.overview", "request", mem::domain::OverviewRequest),
        ("gateway.overview", "response", mem::domain::OverviewResult),
        // Gap-fill batch (2026-12-17: cross-project agent coverage, CAPI-57..62).
        ("namespace.read", "request", mem::domain::NamespaceReadQuery),
        ("namespace.read", "response", mem::domain::NamespaceReadResult),
        ("gateway.new_context", "request", mem::domain::GatewayNewContext),
        ("gateway.new_context", "response", mem::domain::GatewayNewContextResult),
        ("gateway.context_remaining", "request", mem::domain::GatewayContextRemainingRequest),
        ("gateway.context_remaining", "response", mem::domain::GatewayContextRemaining),
        // Phase 12 S03 (ADR-103): keys + capture + logs + data purge.
        ("gateway.key_issue", "request", mem::domain::KeyIssue),
        ("gateway.key_issue", "response", mem::domain::KeyIssueReceipt),
        ("gateway.key_list", "request", mem::domain::KeyList),
        ("gateway.key_list", "response", mem::domain::KeyListResult),
        ("gateway.key_revoke", "request", mem::domain::KeyRevoke),
        ("gateway.key_revoke", "response", mem::domain::KeyRevokeReceipt),
        ("gateway.key_capture_reset", "request", mem::domain::KeyCaptureReset),
        ("gateway.key_capture_reset", "response", mem::domain::KeyCaptureResetReceipt),
        ("gateway.logs", "request", mem::domain::LogsRequest),
        ("gateway.logs", "response", mem::domain::LogsResult),
        ("gateway.data_purge", "request", mem::domain::DataPurge),
        ("gateway.data_purge", "response", mem::domain::DataPurgeReceipt),
        // ADR-098 (S11-S10): local history import.
        ("memory.import_history", "request", mem::domain::HistoryImport),
        ("memory.import_history", "response", mem::domain::HistoryImportReceipt),
    ("traceability.accept_link", "request", tr::domain::AcceptLink),
        ("traceability.accept_link", "response", tr::domain::TraceLink),
        ("traceability.analyze_change_impact", "request", tr::domain::TraceImpactQuery),
        ("traceability.analyze_change_impact", "response", tr::domain::TraceImpact),
        ("traceability.compare_revisions", "request", tr::domain::TraceRevisionDiff),
        ("traceability.compare_revisions", "response", tr::domain::TraceRevisionDiffResult),
        ("traceability.explain_with_evidence", "request", tr::domain::ExplainEvidence),
        ("traceability.explain_with_evidence", "response", tr::domain::EvidenceReport),
        ("traceability.find_design_gaps", "request", tr::domain::GapQuery),
        ("traceability.find_design_gaps", "response", tr::domain::GapReport),
        ("traceability.get_link", "request", tr::domain::GetLink),
        ("traceability.get_link", "response", tr::domain::TraceLink),
        ("traceability.get_revalidation_job", "request", tr::domain::GetTraceJob),
        ("traceability.get_revalidation_job", "response", tr::domain::JobView),
        ("traceability.list_links", "request", tr::domain::ListLinks),
        ("traceability.list_links", "response", tr::domain::Page<tr::domain::TraceLink>),
        ("traceability.propose_link", "request", tr::domain::ProposeLink),
        ("traceability.propose_link", "response", tr::domain::TraceLink),
        ("traceability.query_coverage", "request", tr::domain::CoverageQuery),
        ("traceability.query_coverage", "response", tr::domain::CoverageReport),
        ("traceability.revalidate_stale", "request", tr::domain::RevalidateStale),
        ("traceability.revalidate_stale", "response", tr::domain::JobHandle),
        ("traceability.revoke_link", "request", tr::domain::RevokeLink),
        ("traceability.revoke_link", "response", tr::domain::TraceLink),
        ("traceability.validate_link", "request", tr::domain::ValidateLink),
        ("traceability.validate_link", "response", tr::domain::TraceLink),
        // CodeGraph Pro (27 analyzers; 10 code + 17 security).
        ("pro.analyze_coupling", "request", ci::pro::ProRevisionRequest),
        ("pro.analyze_coupling", "response", ci::pro::ProReport),
        ("pro.find_unused_code", "request", ci::pro::ProRevisionRequest),
        ("pro.find_unused_code", "response", ci::pro::ProReport),
        ("pro.find_duplicates", "request", ci::pro::ProRevisionRequest),
        ("pro.find_duplicates", "response", ci::pro::ProReport),
        ("pro.find_similar", "request", ci::pro::ProRevisionRequest),
        ("pro.find_similar", "response", ci::pro::ProReport),
        ("pro.cluster_symbols", "request", ci::pro::ProRevisionRequest),
        ("pro.cluster_symbols", "response", ci::pro::ProReport),
        ("pro.compare_symbols", "request", ci::pro::ProCompareSymbolsRequest),
        ("pro.compare_symbols", "response", ci::pro::ProReport),
        ("pro.cross_project_search", "request", ci::pro::ProQueryRequest),
        ("pro.cross_project_search", "response", ci::pro::ProReport),
        ("pro.mine_git_history", "request", ci::pro::ProRevisionRequest),
        ("pro.mine_git_history", "response", ci::pro::ProReport),
        ("pro.mine_git_history_for_file", "request", ci::pro::ProFileRequest),
        ("pro.mine_git_history_for_file", "response", ci::pro::ProReport),
        ("pro.search_git_history", "request", ci::pro::ProQueryRequest),
        ("pro.search_git_history", "response", ci::pro::ProReport),
        ("pro.scan_security", "request", ci::pro::ProRevisionRequest),
        ("pro.scan_security", "response", ci::pro::ProReport),
        ("pro.security_control_flow", "request", ci::pro::ProRevisionRequest),
        ("pro.security_control_flow", "response", ci::pro::ProReport),
        ("pro.security_trace_data_flow", "request", ci::pro::ProRevisionRequest),
        ("pro.security_trace_data_flow", "response", ci::pro::ProReport),
        ("pro.security_generate_sbom", "request", ci::pro::ProRevisionRequest),
        ("pro.security_generate_sbom", "response", ci::pro::ProReport),
        ("pro.security_audit_deps", "request", ci::pro::ProRevisionRequest),
        ("pro.security_audit_deps", "response", ci::pro::ProReport),
        ("pro.security_check_unchecked_returns", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_unchecked_returns", "response", ci::pro::ProReport),
        ("pro.security_check_resource_leaks", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_resource_leaks", "response", ci::pro::ProReport),
        ("pro.security_check_misconfig", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_misconfig", "response", ci::pro::ProReport),
        ("pro.security_check_input_validation", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_input_validation", "response", ci::pro::ProReport),
        ("pro.security_check_error_exposure", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_error_exposure", "response", ci::pro::ProReport),
        ("pro.security_scan_iac", "request", ci::pro::ProRevisionRequest),
        ("pro.security_scan_iac", "response", ci::pro::ProReport),
        ("pro.security_check_licenses", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_licenses", "response", ci::pro::ProReport),
        ("pro.security_check_secrets_entropy", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_secrets_entropy", "response", ci::pro::ProReport),
        ("pro.security_detect_injection", "request", ci::pro::ProRevisionRequest),
        ("pro.security_detect_injection", "response", ci::pro::ProReport),
        ("pro.security_check_search_path", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_search_path", "response", ci::pro::ProReport),
        ("pro.security_check_crypto", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_crypto", "response", ci::pro::ProReport),
        ("pro.security_export_sarif", "request", ci::pro::ProRevisionRequest),
        ("pro.security_export_sarif", "response", ci::pro::ProReport),
        ("pro.security_orchestrated_scan", "request", ci::pro::ProOrchestratedScanRequest),
        ("pro.security_orchestrated_scan", "response", ci::pro::ProReport),
        ("pro.security_codeql_warmup", "request", ci::pro::ProRevisionRequest),
        ("pro.security_codeql_warmup", "response", ci::pro::ProReport),
        // Tier-3 bounty detectors (A-r2 gap closure: the 8 ops of the docs'
        // 35-tool set, now registered as real pro ops).
        ("pro.security_check_integer_overflow", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_integer_overflow", "response", ci::pro::ProReport),
        ("pro.security_check_null_deref", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_null_deref", "response", ci::pro::ProReport),
        ("pro.security_check_ssrf", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_ssrf", "response", ci::pro::ProReport),
        ("pro.security_check_idor", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_idor", "response", ci::pro::ProReport),
        ("pro.security_check_fail_open_verify", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_fail_open_verify", "response", ci::pro::ProReport),
        ("pro.security_check_fd_path_asymmetry", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_fd_path_asymmetry", "response", ci::pro::ProReport),
        ("pro.security_check_path_join_absolute_rhs", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_path_join_absolute_rhs", "response", ci::pro::ProReport),
        ("pro.security_check_rest_handler_missing_auth", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_rest_handler_missing_auth", "response", ci::pro::ProReport),
        // W-1.4 Class-B: the 4 harness-only Tier-3 detectors (clean-room;
        // the upstream ships zero-finding stub case files only).
        ("pro.security_check_jwt_completeness", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_jwt_completeness", "response", ci::pro::ProReport),
        ("pro.security_check_trust_anchor_source", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_trust_anchor_source", "response", ci::pro::ProReport),
        ("pro.security_check_default_crypto", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_default_crypto", "response", ci::pro::ProReport),
        ("pro.security_check_encoding_mismatch", "request", ci::pro::ProRevisionRequest),
        ("pro.security_check_encoding_mismatch", "response", ci::pro::ProReport),
        // ADR-094 (Track C parity): authorization code + PKCE (S256).
        ("oauth.client_register", "request", mem::domain::ClientRegister),
        ("oauth.client_register", "response", mem::domain::ClientRegisterReceipt),
        ("oauth.client_list", "request", mem::domain::ClientList),
        ("oauth.client_list", "response", mem::domain::ClientListResult),
        ("oauth.authorize", "request", mem::domain::Authorize),
        ("oauth.authorize", "response", mem::domain::AuthorizeReceipt),
        ("oauth.token", "request", mem::domain::TokenExchange),
        ("oauth.token", "response", mem::domain::TokenReceipt),
        ("oauth.verify", "request", mem::domain::TokenVerify),
        ("oauth.verify", "response", mem::domain::TokenVerifyResult),
        }
    };
}

macro_rules! collect {
    ($(($op:literal, $role:literal, $ty:ty)),* $(,)?) => {
        /// Every `(operation, role, type)` triple the gateway serves.
        fn wire_types() -> Vec<(&'static str, &'static str, String, Value)> {
            vec![
                $((
                    $op,
                    $role,
                    <$ty as JsonSchema>::schema_name().to_string(),
                    serde_json::to_value(schema_for!($ty)).expect("wire schema serialises"),
                )),*
            ]
        }
    };
}

wire_table!(collect);

fn rewrite_refs(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get("$ref") {
                if let Some(rest) = text.strip_prefix("#/definitions/") {
                    map.insert("$ref".to_string(), Value::String(format!("#/$defs/{rest}")));
                }
            }
            for child in map.values_mut() {
                rewrite_refs(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rewrite_refs),
        _ => {}
    }
}

/// Builds the generated schema document.
///
/// # Errors
/// Returns an error when two distinct Rust types claim the same definition
/// name, which would silently overwrite one of the two schemas.
pub fn build() -> Result<Value, String> {
    let mut defs: BTreeMap<String, Value> = BTreeMap::new();
    let mut operations = Map::new();
    for (operation, role, name, mut root) in wire_types() {
        let definitions = root
            .get("definitions")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(object) = root.as_object_mut() {
            object.remove("definitions");
            object.remove("$schema");
        }
        let mut candidates: Vec<(String, Value)> = definitions.into_iter().collect();
        candidates.push((name.clone(), root));
        for (def_name, mut schema) in candidates {
            rewrite_refs(&mut schema);
            if let Some(object) = schema.as_object_mut() {
                // `title` is present on nested definitions but not on roots; the
                // key already carries the type name, so drop it for a stable shape.
                object.remove("title");
            }
            if let Some(existing) = defs.get(&def_name) {
                if existing != &schema {
                    return Err(format!(
                        "definition `{def_name}` is claimed by two different Rust types\n  existing: {}\n  incoming: {}",
                        serde_json::to_string(existing).unwrap(),
                        serde_json::to_string(&schema).unwrap(),
                    ));
                }
            }
            defs.insert(def_name, schema);
        }
        let entry = operations
            .entry(operation.to_string())
            .or_insert_with(|| json!({}));
        entry[role] = Value::String(name);
    }
    Ok(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://schemas.ukma.dev/v1/wire.schema.json",
        "title": "UKMA v1 wire payload types",
        "$comment": "Generated from the Rust domain types by tools/wire-schema. Do not edit by hand.",
        "$defs": defs,
        "x-operations": operations,
    }))
}

fn main() -> ExitCode {
    let value = match build() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    let path = Path::new(OUTPUT);
    let check = std::env::args().any(|arg| arg == "--check");
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&value).expect("schema renders")
    );
    if check {
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        let same = serde_json::from_str::<Value>(&existing).is_ok_and(|parsed| parsed == value);
        if same {
            println!("wire schema up to date ({path:?})");
            ExitCode::SUCCESS
        } else {
            eprintln!("wire schema drifted; run `cargo run -p ukma-wire-schema`");
            ExitCode::FAILURE
        }
    } else {
        match std::fs::write(path, rendered) {
            Ok(()) => {
                println!("wrote {path:?}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("cannot write {path:?}: {error}");
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn registry_ids() -> Vec<String> {
        let raw = std::fs::read_to_string(REGISTRY).expect("operation registry is readable");
        let parsed: serde_yaml::Value = serde_yaml::from_str(&raw).expect("registry parses");
        parsed
            .get("operations")
            .and_then(|ops| ops.as_sequence())
            .expect("registry has operations")
            .iter()
            .filter_map(|op| op.get("operation_id").and_then(|id| id.as_str()))
            .map(str::to_string)
            .filter(|id| !id.starts_with("system."))
            .collect()
    }

    #[test]
    fn checked_in_schema_matches_the_rust_types() {
        let generated = build().expect("wire schema builds");
        let raw = std::fs::read_to_string("../../contracts/schema/v1/wire.schema.json")
            .expect("wire schema is checked in");
        let checked_in: Value = serde_json::from_str(&raw).expect("wire schema parses");
        assert_eq!(
            generated, checked_in,
            "contracts/schema/v1/wire.schema.json drifted; run `cargo run -p ukma-wire-schema`"
        );
    }

    #[test]
    fn every_domain_operation_has_both_wire_types() {
        let document = build().expect("wire schema builds");
        let operations = document
            .get("x-operations")
            .and_then(Value::as_object)
            .expect("x-operations present");
        let ids = registry_ids();
        let wire_operations: BTreeSet<&str> = wire_types()
            .into_iter()
            .filter(|(operation, _, _, _)| !operation.starts_with("system."))
            .map(|(operation, _, _, _)| operation)
            .collect();
        assert_eq!(
            ids.len(),
            wire_operations.len(),
            "every non-system registry operation must have wire types"
        );
        for id in ids {
            let entry = operations
                .get(&id)
                .unwrap_or_else(|| panic!("{id} has no wire types"));
            for role in ["request", "response"] {
                let name = entry
                    .get(role)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{id}: missing {role}"));
                assert!(
                    document["$defs"].get(name).is_some(),
                    "{id}: {role} type `{name}` is not in $defs"
                );
            }
        }
    }

    #[test]
    fn generated_schemas_carry_no_placeholders() {
        let rendered = serde_json::to_string(&build().expect("wire schema builds")).unwrap();
        for needle in ["UNRESOLVED", "NOT CLOSED", "PROVISIONAL"] {
            assert!(
                !rendered.contains(needle),
                "generated schema still says {needle}"
            );
        }
        assert!(
            !rendered.contains("#/definitions/"),
            "unrewritten definition ref"
        );
    }

    fn collect_refs(value: &Value, out: &mut BTreeSet<String>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    if let Some(name) = reference.strip_prefix("#/$defs/") {
                        out.insert(name.to_string());
                    }
                }
                for child in map.values() {
                    collect_refs(child, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| collect_refs(item, out)),
            _ => {}
        }
    }

    #[test]
    fn every_definition_is_reachable_from_an_operation() {
        let document = build().expect("wire schema builds");
        let defs = document["$defs"].as_object().expect("$defs present");
        let mut pending: Vec<String> = Vec::new();
        for entry in document["x-operations"]
            .as_object()
            .expect("x-operations present")
            .values()
        {
            for role in ["request", "response"] {
                if let Some(name) = entry.get(role).and_then(Value::as_str) {
                    pending.push(name.to_string());
                }
            }
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(schema) = defs.get(&name) {
                let mut refs = BTreeSet::new();
                collect_refs(schema, &mut refs);
                pending.extend(refs);
            }
        }
        for name in defs.keys() {
            assert!(seen.contains(name), "definition `{name}` is unreachable");
        }
    }
}
