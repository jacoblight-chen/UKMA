// GENERATED FILE — do not edit by hand.
// Source: contracts/api/operation-registry.yaml (spec §41.1).
// Regenerate: python scripts/gen_contracts.py
package ukma

import "encoding/json"

// OperationId is a canonical operation id from the registry (spec §41.1).
type OperationId string

// OperationSpec is the fully declared contract of one operation (spec §41.1).
type OperationSpec struct {
	// ID is the canonical operation id, e.g. `code.find_symbols`.
	ID OperationId
	// URI is the canonical operation URI, e.g. `ukma.code.find_symbols.v1`.
	URI string
	// MCP is the registry-derived MCP tool name.
	MCP string
	// Scopes are the required authorization scopes (deny-by-default).
	Scopes []string
	// Idempotency is `required` or `not_required`.
	Idempotency string
}

// OPERATIONS is the registry-derived spec table (single source: the registry).
var OPERATIONS = []OperationSpec{
	{ID: "code.analyze_repository", URI: "ukma.code.analyze_repository.v1", MCP: "ukma_code_analyze_repository_v1", Scopes: []string{"code:index"}, Idempotency: "required"},
	{ID: "code.get_analysis_job", URI: "ukma.code.get_analysis_job.v1", MCP: "ukma_code_get_analysis_job_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.cancel_analysis_job", URI: "ukma.code.cancel_analysis_job.v1", MCP: "ukma_code_cancel_analysis_job_v1", Scopes: []string{"code:index"}, Idempotency: "required"},
	{ID: "code.get_symbol", URI: "ukma.code.get_symbol.v1", MCP: "ukma_code_get_symbol_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_symbols", URI: "ukma.code.find_symbols.v1", MCP: "ukma_code_find_symbols_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_references", URI: "ukma.code.find_references.v1", MCP: "ukma_code_find_references_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.query_callers", URI: "ukma.code.query_callers.v1", MCP: "ukma_code_query_callers_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.query_callees", URI: "ukma.code.query_callees.v1", MCP: "ukma_code_query_callees_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.query_dependencies", URI: "ukma.code.query_dependencies.v1", MCP: "ukma_code_query_dependencies_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.analyze_impact", URI: "ukma.code.analyze_impact.v1", MCP: "ukma_code_analyze_impact_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.get_read_context", URI: "ukma.code.get_read_context.v1", MCP: "ukma_code_get_read_context_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.affected_cross_tier", URI: "ukma.code.affected_cross_tier.v1", MCP: "ukma_code_affected_cross_tier_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_by_imports", URI: "ukma.code.find_by_imports.v1", MCP: "ukma_code_find_by_imports_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.dead_code", URI: "ukma.code.dead_code.v1", MCP: "ukma_code_dead_code_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.parameter_flow", URI: "ukma.code.parameter_flow.v1", MCP: "ukma_code_parameter_flow_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.change_classify", URI: "ukma.code.change_classify.v1", MCP: "ukma_code_change_classify_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.mining_history", URI: "ukma.code.mining_history.v1", MCP: "ukma_code_mining_history_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.mining_history_file", URI: "ukma.code.mining_history_file.v1", MCP: "ukma_code_mining_history_file_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.search_git_history", URI: "ukma.code.search_git_history.v1", MCP: "ukma_code_search_git_history_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.branch_rescan", URI: "ukma.code.branch_rescan.v1", MCP: "ukma_code_branch_rescan_v1", Scopes: []string{"code:index"}, Idempotency: "required"},
	{ID: "code.get_edit_context", URI: "ukma.code.get_edit_context.v1", MCP: "ukma_code_get_edit_context_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.compare_revisions", URI: "ukma.code.compare_revisions.v1", MCP: "ukma_code_compare_revisions_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.invalidate_revision", URI: "ukma.code.invalidate_revision.v1", MCP: "ukma_code_invalidate_revision_v1", Scopes: []string{"code:index_admin"}, Idempotency: "required"},
	{ID: "compile.compile", URI: "ukma.compile.compile.v1", MCP: "ukma_compile_compile_v1", Scopes: []string{"compile:write"}, Idempotency: "required"},
	{ID: "compile.memory_consolidate", URI: "ukma.compile.memory_consolidate.v1", MCP: "ukma_compile_memory_consolidate_v1", Scopes: []string{"compile:write"}, Idempotency: "required"},
	{ID: "document.ingest", URI: "ukma.document.ingest.v1", MCP: "ukma_document_ingest_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.reindex", URI: "ukma.document.reindex.v1", MCP: "ukma_document_reindex_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.set_tags", URI: "ukma.document.set_tags.v1", MCP: "ukma_document_set_tags_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.batch_set_tags", URI: "ukma.document.batch_set_tags.v1", MCP: "ukma_document_batch_set_tags_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.set_attrs", URI: "ukma.document.set_attrs.v1", MCP: "ukma_document_set_attrs_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.get_ingest_job", URI: "ukma.document.get_ingest_job.v1", MCP: "ukma_document_get_ingest_job_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.cancel_ingest_job", URI: "ukma.document.cancel_ingest_job.v1", MCP: "ukma_document_cancel_ingest_job_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.get_document", URI: "ukma.document.get_document.v1", MCP: "ukma_document_get_document_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.parse_preview", URI: "ukma.document.parse_preview.v1", MCP: "ukma_document_parse_preview_v1", Scopes: []string{"document:analyze"}, Idempotency: "not_required"},
	{ID: "document.search", URI: "ukma.document.search.v1", MCP: "ukma_document_search_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.extract_requirements", URI: "ukma.document.extract_requirements.v1", MCP: "ukma_document_extract_requirements_v1", Scopes: []string{"document:analyze"}, Idempotency: "required"},
	{ID: "document.extract_relations", URI: "ukma.document.extract_relations.v1", MCP: "ukma_document_extract_relations_v1", Scopes: []string{"document:analyze"}, Idempotency: "required"},
	{ID: "document.review_requirement", URI: "ukma.document.review_requirement.v1", MCP: "ukma_document_review_requirement_v1", Scopes: []string{"document:review"}, Idempotency: "required"},
	{ID: "document.list_requirements", URI: "ukma.document.list_requirements.v1", MCP: "ukma_document_list_requirements_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.verify_consistency", URI: "ukma.document.verify_consistency.v1", MCP: "ukma_document_verify_consistency_v1", Scopes: []string{"document:analyze"}, Idempotency: "not_required"},
	{ID: "document.compare_revisions", URI: "ukma.document.compare_revisions.v1", MCP: "ukma_document_compare_revisions_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.invalidate_revision", URI: "ukma.document.invalidate_revision.v1", MCP: "ukma_document_invalidate_revision_v1", Scopes: []string{"document:index_admin"}, Idempotency: "required"},
	{ID: "document.get_source_span", URI: "ukma.document.get_source_span.v1", MCP: "ukma_document_get_source_span_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.describe_media", URI: "ukma.document.describe_media.v1", MCP: "ukma_document_describe_media_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "memory.open_agent_scope", URI: "ukma.memory.open_agent_scope.v1", MCP: "ukma_memory_open_agent_scope_v1", Scopes: []string{"memory:delegate"}, Idempotency: "required"},
	{ID: "memory.close_agent_scope", URI: "ukma.memory.close_agent_scope.v1", MCP: "ukma_memory_close_agent_scope_v1", Scopes: []string{"memory:delegate"}, Idempotency: "required"},
	{ID: "memory.put_working_block", URI: "ukma.memory.put_working_block.v1", MCP: "ukma_memory_put_working_block_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.list_working_blocks", URI: "ukma.memory.list_working_blocks.v1", MCP: "ukma_memory_list_working_blocks_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.remove_working_block", URI: "ukma.memory.remove_working_block.v1", MCP: "ukma_memory_remove_working_block_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.store_episode", URI: "ukma.memory.store_episode.v1", MCP: "ukma_memory_store_episode_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.search", URI: "ukma.memory.search.v1", MCP: "ukma_memory_search_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.retrieve", URI: "ukma.memory.retrieve.v1", MCP: "ukma_memory_retrieve_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.update_revision", URI: "ukma.memory.update_revision.v1", MCP: "ukma_memory_update_revision_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.propose_fact", URI: "ukma.memory.propose_fact.v1", MCP: "ukma_memory_propose_fact_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.code_link", URI: "ukma.memory.code_link.v1", MCP: "ukma_memory_code_link_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.code_unlink", URI: "ukma.memory.code_unlink.v1", MCP: "ukma_memory_code_unlink_v1", Scopes: []string{"memory:forget"}, Idempotency: "required"},
	{ID: "memory.validity_set", URI: "ukma.memory.validity_set.v1", MCP: "ukma_memory_validity_set_v1", Scopes: []string{"memory:review"}, Idempotency: "required"},
	{ID: "memory.recall_policy_set", URI: "ukma.memory.recall_policy_set.v1", MCP: "ukma_memory_recall_policy_set_v1", Scopes: []string{"memory:manage"}, Idempotency: "required"},
	{ID: "memory.merge_gate", URI: "ukma.memory.merge_gate.v1", MCP: "ukma_memory_merge_gate_v1", Scopes: []string{"memory:consolidate"}, Idempotency: "not_required"},
	{ID: "memory.remember", URI: "ukma.memory.remember.v1", MCP: "ukma_memory_remember_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.session_auto_commit_policy_set", URI: "ukma.memory.session_auto_commit_policy_set.v1", MCP: "ukma_memory_session_auto_commit_policy_set_v1", Scopes: []string{"memory:session_manage"}, Idempotency: "required"},
	{ID: "memory.verify_fact", URI: "ukma.memory.verify_fact.v1", MCP: "ukma_memory_verify_fact_v1", Scopes: []string{"memory:review"}, Idempotency: "required"},
	{ID: "memory.find_conflicts", URI: "ukma.memory.find_conflicts.v1", MCP: "ukma_memory_find_conflicts_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.fold", URI: "ukma.memory.fold.v1", MCP: "ukma_memory_fold_v1", Scopes: []string{"memory:fold"}, Idempotency: "required"},
	{ID: "memory.page_out", URI: "ukma.memory.page_out.v1", MCP: "ukma_memory_page_out_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.page_in", URI: "ukma.memory.page_in.v1", MCP: "ukma_memory_page_in_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.begin_reconsolidation", URI: "ukma.memory.begin_reconsolidation.v1", MCP: "ukma_memory_begin_reconsolidation_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.commit_reconsolidation", URI: "ukma.memory.commit_reconsolidation.v1", MCP: "ukma_memory_commit_reconsolidation_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.consolidate", URI: "ukma.memory.consolidate.v1", MCP: "ukma_memory_consolidate_v1", Scopes: []string{"memory:consolidate"}, Idempotency: "required"},
	{ID: "memory.get_consolidation_job", URI: "ukma.memory.get_consolidation_job.v1", MCP: "ukma_memory_get_consolidation_job_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.register_procedure_candidate", URI: "ukma.memory.register_procedure_candidate.v1", MCP: "ukma_memory_register_procedure_candidate_v1", Scopes: []string{"memory:procedure_write"}, Idempotency: "required"},
	{ID: "memory.review_procedure", URI: "ukma.memory.review_procedure.v1", MCP: "ukma_memory_review_procedure_v1", Scopes: []string{"memory:procedure_review"}, Idempotency: "required"},
	{ID: "memory.record_procedure_outcome", URI: "ukma.memory.record_procedure_outcome.v1", MCP: "ukma_memory_record_procedure_outcome_v1", Scopes: []string{"memory:procedure_write"}, Idempotency: "required"},
	{ID: "memory.forget", URI: "ukma.memory.forget.v1", MCP: "ukma_memory_forget_v1", Scopes: []string{"memory:forget"}, Idempotency: "required"},
	{ID: "memory.evaluate_eviction", URI: "ukma.memory.evaluate_eviction.v1", MCP: "ukma_memory_evaluate_eviction_v1", Scopes: []string{"memory:manage"}, Idempotency: "not_required"},
	{ID: "memory.get_budget", URI: "ukma.memory.get_budget.v1", MCP: "ukma_memory_get_budget_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.chat", URI: "ukma.memory.chat.v1", MCP: "ukma_memory_chat_v1", Scopes: []string{"memory:read"}, Idempotency: "required"},
	{ID: "traceability.propose_link", URI: "ukma.traceability.propose_link.v1", MCP: "ukma_traceability_propose_link_v1", Scopes: []string{"trace:write"}, Idempotency: "required"},
	{ID: "traceability.validate_link", URI: "ukma.traceability.validate_link.v1", MCP: "ukma_traceability_validate_link_v1", Scopes: []string{"trace:verify"}, Idempotency: "required"},
	{ID: "traceability.accept_link", URI: "ukma.traceability.accept_link.v1", MCP: "ukma_traceability_accept_link_v1", Scopes: []string{"trace:approve"}, Idempotency: "required"},
	{ID: "traceability.revoke_link", URI: "ukma.traceability.revoke_link.v1", MCP: "ukma_traceability_revoke_link_v1", Scopes: []string{"trace:approve"}, Idempotency: "required"},
	{ID: "traceability.get_link", URI: "ukma.traceability.get_link.v1", MCP: "ukma_traceability_get_link_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.list_links", URI: "ukma.traceability.list_links.v1", MCP: "ukma_traceability_list_links_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.query_coverage", URI: "ukma.traceability.query_coverage.v1", MCP: "ukma_traceability_query_coverage_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.analyze_change_impact", URI: "ukma.traceability.analyze_change_impact.v1", MCP: "ukma_traceability_analyze_change_impact_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.find_design_gaps", URI: "ukma.traceability.find_design_gaps.v1", MCP: "ukma_traceability_find_design_gaps_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.compare_revisions", URI: "ukma.traceability.compare_revisions.v1", MCP: "ukma_traceability_compare_revisions_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.explain_with_evidence", URI: "ukma.traceability.explain_with_evidence.v1", MCP: "ukma_traceability_explain_with_evidence_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.revalidate_stale", URI: "ukma.traceability.revalidate_stale.v1", MCP: "ukma_traceability_revalidate_stale_v1", Scopes: []string{"trace:verify"}, Idempotency: "required"},
	{ID: "traceability.get_revalidation_job", URI: "ukma.traceability.get_revalidation_job.v1", MCP: "ukma_traceability_get_revalidation_job_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.revalidation_policy_set", URI: "ukma.traceability.revalidation_policy_set.v1", MCP: "ukma_traceability_revalidation_policy_set_v1", Scopes: []string{"trace:approve"}, Idempotency: "required"},
	{ID: "traceability.derivation_record", URI: "ukma.traceability.derivation_record.v1", MCP: "ukma_traceability_derivation_record_v1", Scopes: []string{"trace:approve"}, Idempotency: "required"},
	{ID: "traceability.derivation_get", URI: "ukma.traceability.derivation_get.v1", MCP: "ukma_traceability_derivation_get_v1", Scopes: []string{"trace:read"}, Idempotency: "not_required"},
	{ID: "traceability.design_verify", URI: "ukma.traceability.design_verify.v1", MCP: "ukma_traceability_design_verify_v1", Scopes: []string{"trace:read", "trace:write"}, Idempotency: "not_required"},
	{ID: "system.capabilities", URI: "ukma.system.capabilities.v1", MCP: "ukma_system_capabilities_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.get_operation", URI: "ukma.system.get_operation.v1", MCP: "ukma_system_get_operation_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.get_job", URI: "ukma.system.get_job.v1", MCP: "ukma_system_get_job_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.cancel_job", URI: "ukma.system.cancel_job.v1", MCP: "ukma_system_cancel_job_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.reindex", URI: "ukma.system.reindex.v1", MCP: "ukma_system_reindex_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "code.get_ai_context", URI: "ukma.code.get_ai_context.v1", MCP: "ukma_code_get_ai_context_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.get_curated_context", URI: "ukma.code.get_curated_context.v1", MCP: "ukma_code_get_curated_context_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.analyze_complexity", URI: "ukma.code.analyze_complexity.v1", MCP: "ukma_code_analyze_complexity_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_circular_deps", URI: "ukma.code.find_circular_deps.v1", MCP: "ukma_code_find_circular_deps_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_hot_paths", URI: "ukma.code.find_hot_paths.v1", MCP: "ukma_code_find_hot_paths_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_dead_imports", URI: "ukma.code.find_dead_imports.v1", MCP: "ukma_code_find_dead_imports_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.get_module_summary", URI: "ukma.code.get_module_summary.v1", MCP: "ukma_code_get_module_summary_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.search_by_pattern", URI: "ukma.code.search_by_pattern.v1", MCP: "ukma_code_search_by_pattern_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.search_by_error", URI: "ukma.code.search_by_error.v1", MCP: "ukma_code_search_by_error_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_by_signature", URI: "ukma.code.find_by_signature.v1", MCP: "ukma_code_find_by_signature_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_entry_points", URI: "ukma.code.find_entry_points.v1", MCP: "ukma_code_find_entry_points_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_related_tests", URI: "ukma.code.find_related_tests.v1", MCP: "ukma_code_find_related_tests_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.index_files", URI: "ukma.code.index_files.v1", MCP: "ukma_code_index_files_v1", Scopes: []string{"code:index"}, Idempotency: "required"},
	{ID: "code.parse_file", URI: "ukma.code.parse_file.v1", MCP: "ukma_code_parse_file_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.pr_context", URI: "ukma.code.pr_context.v1", MCP: "ukma_code_pr_context_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "document.list_doc_sources", URI: "ukma.document.list_doc_sources.v1", MCP: "ukma_document_list_doc_sources_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.generate_architecture_doc", URI: "ukma.document.generate_architecture_doc.v1", MCP: "ukma_document_generate_architecture_doc_v1", Scopes: []string{"document:analyze"}, Idempotency: "not_required"},
	{ID: "document.design_gaps", URI: "ukma.document.design_gaps.v1", MCP: "ukma_document_design_gaps_v1", Scopes: []string{"document:analyze"}, Idempotency: "not_required"},
	{ID: "document.verify_design", URI: "ukma.document.verify_design.v1", MCP: "ukma_document_verify_design_v1", Scopes: []string{"document:analyze"}, Idempotency: "not_required"},
	{ID: "pro.analyze_coupling", URI: "ukma.pro.analyze_coupling.v1", MCP: "ukma_pro_analyze_coupling_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.find_unused_code", URI: "ukma.pro.find_unused_code.v1", MCP: "ukma_pro_find_unused_code_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.find_duplicates", URI: "ukma.pro.find_duplicates.v1", MCP: "ukma_pro_find_duplicates_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.find_similar", URI: "ukma.pro.find_similar.v1", MCP: "ukma_pro_find_similar_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.cluster_symbols", URI: "ukma.pro.cluster_symbols.v1", MCP: "ukma_pro_cluster_symbols_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.compare_symbols", URI: "ukma.pro.compare_symbols.v1", MCP: "ukma_pro_compare_symbols_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.cross_project_search", URI: "ukma.pro.cross_project_search.v1", MCP: "ukma_pro_cross_project_search_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.mine_git_history", URI: "ukma.pro.mine_git_history.v1", MCP: "ukma_pro_mine_git_history_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.mine_git_history_for_file", URI: "ukma.pro.mine_git_history_for_file.v1", MCP: "ukma_pro_mine_git_history_for_file_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.search_git_history", URI: "ukma.pro.search_git_history.v1", MCP: "ukma_pro_search_git_history_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.scan_security", URI: "ukma.pro.scan_security.v1", MCP: "ukma_pro_scan_security_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_control_flow", URI: "ukma.pro.security_control_flow.v1", MCP: "ukma_pro_security_control_flow_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_trace_data_flow", URI: "ukma.pro.security_trace_data_flow.v1", MCP: "ukma_pro_security_trace_data_flow_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_generate_sbom", URI: "ukma.pro.security_generate_sbom.v1", MCP: "ukma_pro_security_generate_sbom_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_audit_deps", URI: "ukma.pro.security_audit_deps.v1", MCP: "ukma_pro_security_audit_deps_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_unchecked_returns", URI: "ukma.pro.security_check_unchecked_returns.v1", MCP: "ukma_pro_security_check_unchecked_returns_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_resource_leaks", URI: "ukma.pro.security_check_resource_leaks.v1", MCP: "ukma_pro_security_check_resource_leaks_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_misconfig", URI: "ukma.pro.security_check_misconfig.v1", MCP: "ukma_pro_security_check_misconfig_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_input_validation", URI: "ukma.pro.security_check_input_validation.v1", MCP: "ukma_pro_security_check_input_validation_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_error_exposure", URI: "ukma.pro.security_check_error_exposure.v1", MCP: "ukma_pro_security_check_error_exposure_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_scan_iac", URI: "ukma.pro.security_scan_iac.v1", MCP: "ukma_pro_security_scan_iac_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_licenses", URI: "ukma.pro.security_check_licenses.v1", MCP: "ukma_pro_security_check_licenses_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_secrets_entropy", URI: "ukma.pro.security_check_secrets_entropy.v1", MCP: "ukma_pro_security_check_secrets_entropy_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_detect_injection", URI: "ukma.pro.security_detect_injection.v1", MCP: "ukma_pro_security_detect_injection_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_search_path", URI: "ukma.pro.security_check_search_path.v1", MCP: "ukma_pro_security_check_search_path_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_crypto", URI: "ukma.pro.security_check_crypto.v1", MCP: "ukma_pro_security_check_crypto_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_default_crypto", URI: "ukma.pro.security_check_default_crypto.v1", MCP: "ukma_pro_security_check_default_crypto_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_encoding_mismatch", URI: "ukma.pro.security_check_encoding_mismatch.v1", MCP: "ukma_pro_security_check_encoding_mismatch_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_jwt_completeness", URI: "ukma.pro.security_check_jwt_completeness.v1", MCP: "ukma_pro_security_check_jwt_completeness_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_trust_anchor_source", URI: "ukma.pro.security_check_trust_anchor_source.v1", MCP: "ukma_pro_security_check_trust_anchor_source_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_export_sarif", URI: "ukma.pro.security_export_sarif.v1", MCP: "ukma_pro_security_export_sarif_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_orchestrated_scan", URI: "ukma.pro.security_orchestrated_scan.v1", MCP: "ukma_pro_security_orchestrated_scan_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_codeql_warmup", URI: "ukma.pro.security_codeql_warmup.v1", MCP: "ukma_pro_security_codeql_warmup_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_integer_overflow", URI: "ukma.pro.security_check_integer_overflow.v1", MCP: "ukma_pro_security_check_integer_overflow_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_null_deref", URI: "ukma.pro.security_check_null_deref.v1", MCP: "ukma_pro_security_check_null_deref_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_ssrf", URI: "ukma.pro.security_check_ssrf.v1", MCP: "ukma_pro_security_check_ssrf_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_idor", URI: "ukma.pro.security_check_idor.v1", MCP: "ukma_pro_security_check_idor_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_fail_open_verify", URI: "ukma.pro.security_check_fail_open_verify.v1", MCP: "ukma_pro_security_check_fail_open_verify_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_fd_path_asymmetry", URI: "ukma.pro.security_check_fd_path_asymmetry.v1", MCP: "ukma_pro_security_check_fd_path_asymmetry_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_path_join_absolute_rhs", URI: "ukma.pro.security_check_path_join_absolute_rhs.v1", MCP: "ukma_pro_security_check_path_join_absolute_rhs_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "pro.security_check_rest_handler_missing_auth", URI: "ukma.pro.security_check_rest_handler_missing_auth.v1", MCP: "ukma_pro_security_check_rest_handler_missing_auth_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_implementors", URI: "ukma.code.find_implementors.v1", MCP: "ukma_code_find_implementors_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.traverse", URI: "ukma.code.traverse.v1", MCP: "ukma_code_traverse_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.get_detailed_symbol", URI: "ukma.code.get_detailed_symbol.v1", MCP: "ukma_code_get_detailed_symbol_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.index_directory", URI: "ukma.code.index_directory.v1", MCP: "ukma_code_index_directory_v1", Scopes: []string{"code:index"}, Idempotency: "required"},
	{ID: "code.export_graph", URI: "ukma.code.export_graph.v1", MCP: "ukma_code_export_graph_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.find_importers", URI: "ukma.code.find_importers.v1", MCP: "ukma_code_find_importers_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "document.remove_source", URI: "ukma.document.remove_source.v1", MCP: "ukma_document_remove_source_v1", Scopes: []string{"document:index_admin"}, Idempotency: "required"},
	{ID: "memory.context", URI: "ukma.memory.context.v1", MCP: "ukma_memory_context_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.list", URI: "ukma.memory.list.v1", MCP: "ukma_memory_list_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.stats", URI: "ukma.memory.stats.v1", MCP: "ukma_memory_stats_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "system.metrics", URI: "ukma.system.metrics.v1", MCP: "ukma_system_metrics_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.storage_status", URI: "ukma.system.storage_status.v1", MCP: "ukma_system_storage_status_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "memory.session_append", URI: "ukma.memory.session_append.v1", MCP: "ukma_memory_session_append_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.session_get", URI: "ukma.memory.session_get.v1", MCP: "ukma_memory_session_get_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.session_list", URI: "ukma.memory.session_list.v1", MCP: "ukma_memory_session_list_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.session_commit", URI: "ukma.memory.session_commit.v1", MCP: "ukma_memory_session_commit_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.session_delete", URI: "ukma.memory.session_delete.v1", MCP: "ukma_memory_session_delete_v1", Scopes: []string{"memory:session_manage"}, Idempotency: "required"},
	{ID: "memory.extract", URI: "ukma.memory.extract.v1", MCP: "ukma_memory_extract_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.review_extraction", URI: "ukma.memory.review_extraction.v1", MCP: "ukma_memory_review_extraction_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.diff", URI: "ukma.memory.diff.v1", MCP: "ukma_memory_diff_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "system.list_jobs", URI: "ukma.system.list_jobs.v1", MCP: "ukma_system_list_jobs_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.run_job", URI: "ukma.system.run_job.v1", MCP: "ukma_system_run_job_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.run_tool", URI: "ukma.system.run_tool.v1", MCP: "ukma_system_run_tool_v1", Scopes: []string{"system:manage"}, Idempotency: "not_required"},
	{ID: "memory.refresh_summary", URI: "ukma.memory.refresh_summary.v1", MCP: "ukma_memory_refresh_summary_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.user_signal_record", URI: "ukma.memory.user_signal_record.v1", MCP: "ukma_memory_user_signal_record_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.privacy_upsert", URI: "ukma.memory.privacy_upsert.v1", MCP: "ukma_memory_privacy_upsert_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.privacy_get", URI: "ukma.memory.privacy_get.v1", MCP: "ukma_memory_privacy_get_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.privacy_activate", URI: "ukma.memory.privacy_activate.v1", MCP: "ukma_memory_privacy_activate_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.privacy_scan", URI: "ukma.memory.privacy_scan.v1", MCP: "ukma_memory_privacy_scan_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.compile_context", URI: "ukma.memory.compile_context.v1", MCP: "ukma_memory_compile_context_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.skill_register", URI: "ukma.memory.skill_register.v1", MCP: "ukma_memory_skill_register_v1", Scopes: []string{"memory:procedure_write"}, Idempotency: "required"},
	{ID: "memory.skill_list", URI: "ukma.memory.skill_list.v1", MCP: "ukma_memory_skill_list_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.skill_get", URI: "ukma.memory.skill_get.v1", MCP: "ukma_memory_skill_get_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.skill_find", URI: "ukma.memory.skill_find.v1", MCP: "ukma_memory_skill_find_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.skill_validate", URI: "ukma.memory.skill_validate.v1", MCP: "ukma_memory_skill_validate_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.skill_audit", URI: "ukma.memory.skill_audit.v1", MCP: "ukma_memory_skill_audit_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "memory.rule_compile", URI: "ukma.memory.rule_compile.v1", MCP: "ukma_memory_rule_compile_v1", Scopes: []string{"memory:manage"}, Idempotency: "required"},
	{ID: "memory.rule_search", URI: "ukma.memory.rule_search.v1", MCP: "ukma_memory_rule_search_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "system.namespace_ls", URI: "ukma.system.namespace_ls.v1", MCP: "ukma_system_namespace_ls_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.namespace_tree", URI: "ukma.system.namespace_tree.v1", MCP: "ukma_system_namespace_tree_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.namespace_stat", URI: "ukma.system.namespace_stat.v1", MCP: "ukma_system_namespace_stat_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.namespace_grep", URI: "ukma.system.namespace_grep.v1", MCP: "ukma_system_namespace_grep_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.account_create", URI: "ukma.system.account_create.v1", MCP: "ukma_system_account_create_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.account_list", URI: "ukma.system.account_list.v1", MCP: "ukma_system_account_list_v1", Scopes: []string{"system:key_admin"}, Idempotency: "not_required"},
	{ID: "system.user_create", URI: "ukma.system.user_create.v1", MCP: "ukma_system_user_create_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.user_list", URI: "ukma.system.user_list.v1", MCP: "ukma_system_user_list_v1", Scopes: []string{"system:key_admin"}, Idempotency: "not_required"},
	{ID: "system.acl_grant", URI: "ukma.system.acl_grant.v1", MCP: "ukma_system_acl_grant_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.acl_revoke", URI: "ukma.system.acl_revoke.v1", MCP: "ukma_system_acl_revoke_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.group_create", URI: "ukma.system.group_create.v1", MCP: "ukma_system_group_create_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.group_list", URI: "ukma.system.group_list.v1", MCP: "ukma_system_group_list_v1", Scopes: []string{"system:key_admin"}, Idempotency: "not_required"},
	{ID: "system.group_delete", URI: "ukma.system.group_delete.v1", MCP: "ukma_system_group_delete_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.group_members", URI: "ukma.system.group_members.v1", MCP: "ukma_system_group_members_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.template_list", URI: "ukma.system.template_list.v1", MCP: "ukma_system_template_list_v1", Scopes: []string{"system:key_admin"}, Idempotency: "not_required"},
	{ID: "system.template_get", URI: "ukma.system.template_get.v1", MCP: "ukma_system_template_get_v1", Scopes: []string{"system:key_admin"}, Idempotency: "not_required"},
	{ID: "system.template_publish", URI: "ukma.system.template_publish.v1", MCP: "ukma_system_template_publish_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.template_delete", URI: "ukma.system.template_delete.v1", MCP: "ukma_system_template_delete_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.user_freeze", URI: "ukma.system.user_freeze.v1", MCP: "ukma_system_user_freeze_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.key_issue", URI: "ukma.system.key_issue.v1", MCP: "ukma_system_key_issue_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.key_revoke", URI: "ukma.system.key_revoke.v1", MCP: "ukma_system_key_revoke_v1", Scopes: []string{"system:key_admin"}, Idempotency: "required"},
	{ID: "system.pack_export", URI: "ukma.system.pack_export.v1", MCP: "ukma_system_pack_export_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.pack_import", URI: "ukma.system.pack_import.v1", MCP: "ukma_system_pack_import_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.snapshot_commit", URI: "ukma.system.snapshot_commit.v1", MCP: "ukma_system_snapshot_commit_v1", Scopes: []string{"system:snapshot"}, Idempotency: "required"},
	{ID: "system.snapshot_diff", URI: "ukma.system.snapshot_diff.v1", MCP: "ukma_system_snapshot_diff_v1", Scopes: []string{"system:snapshot"}, Idempotency: "not_required"},
	{ID: "system.snapshot_restore", URI: "ukma.system.snapshot_restore.v1", MCP: "ukma_system_snapshot_restore_v1", Scopes: []string{"system:snapshot"}, Idempotency: "required"},
	{ID: "system.snapshot_ignore_rules", URI: "ukma.system.snapshot_ignore_rules.v1", MCP: "ukma_system_snapshot_ignore_rules_v1", Scopes: []string{"system:snapshot"}, Idempotency: "required"},
	{ID: "system.snapshot_log", URI: "ukma.system.snapshot_log.v1", MCP: "ukma_system_snapshot_log_v1", Scopes: []string{"system:snapshot"}, Idempotency: "not_required"},
	{ID: "system.snapshot_versions", URI: "ukma.system.snapshot_versions.v1", MCP: "ukma_system_snapshot_versions_v1", Scopes: []string{"system:snapshot"}, Idempotency: "not_required"},
	{ID: "system.snapshot_show", URI: "ukma.system.snapshot_show.v1", MCP: "ukma_system_snapshot_show_v1", Scopes: []string{"system:snapshot"}, Idempotency: "not_required"},
	{ID: "system.snapshot_diff_paths", URI: "ukma.system.snapshot_diff_paths.v1", MCP: "ukma_system_snapshot_diff_paths_v1", Scopes: []string{"system:snapshot"}, Idempotency: "not_required"},
	{ID: "code.list_routes", URI: "ukma.code.list_routes.v1", MCP: "ukma_code_list_routes_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.graph_status", URI: "ukma.code.graph_status.v1", MCP: "ukma_code_graph_status_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "document.watch", URI: "ukma.document.watch.v1", MCP: "ukma_document_watch_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.unwatch", URI: "ukma.document.unwatch.v1", MCP: "ukma_document_unwatch_v1", Scopes: []string{"document:index"}, Idempotency: "required"},
	{ID: "document.download", URI: "ukma.document.download.v1", MCP: "ukma_document_download_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.watch_list", URI: "ukma.document.watch_list.v1", MCP: "ukma_document_watch_list_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "document.layers", URI: "ukma.document.layers.v1", MCP: "ukma_document_layers_v1", Scopes: []string{"document:read"}, Idempotency: "not_required"},
	{ID: "memory.import_history", URI: "ukma.memory.import_history.v1", MCP: "ukma_memory_import_history_v1", Scopes: []string{"memory:write"}, Idempotency: "required"},
	{ID: "memory.layers", URI: "ukma.memory.layers.v1", MCP: "ukma_memory_layers_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "namespace.write", URI: "ukma.namespace.write.v1", MCP: "ukma_namespace_write_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.edit", URI: "ukma.namespace.edit.v1", MCP: "ukma_namespace_edit_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.acl_get", URI: "ukma.namespace.acl_get.v1", MCP: "ukma_namespace_acl_get_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.acl_set", URI: "ukma.namespace.acl_set.v1", MCP: "ukma_namespace_acl_set_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.render_path_vars", URI: "ukma.namespace.render_path_vars.v1", MCP: "ukma_namespace_render_path_vars_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.glob", URI: "ukma.namespace.glob.v1", MCP: "ukma_namespace_glob_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.abstract_generate", URI: "ukma.namespace.abstract_generate.v1", MCP: "ukma_namespace_abstract_generate_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.abstract_status", URI: "ukma.namespace.abstract_status.v1", MCP: "ukma_namespace_abstract_status_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.bootstrap_inject", URI: "ukma.namespace.bootstrap_inject.v1", MCP: "ukma_namespace_bootstrap_inject_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.move", URI: "ukma.namespace.move.v1", MCP: "ukma_namespace_move_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.remove", URI: "ukma.namespace.remove.v1", MCP: "ukma_namespace_remove_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.copy", URI: "ukma.namespace.copy.v1", MCP: "ukma_namespace_copy_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.mkdir", URI: "ukma.namespace.mkdir.v1", MCP: "ukma_namespace_mkdir_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.set_attrs", URI: "ukma.namespace.set_attrs.v1", MCP: "ukma_namespace_set_attrs_v1", Scopes: []string{"namespace:write"}, Idempotency: "required"},
	{ID: "namespace.get_attrs", URI: "ukma.namespace.get_attrs.v1", MCP: "ukma_namespace_get_attrs_v1", Scopes: []string{"memory:read"}, Idempotency: "not_required"},
	{ID: "namespace.resolve", URI: "ukma.namespace.resolve.v1", MCP: "ukma_namespace_resolve_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.classify", URI: "ukma.namespace.classify.v1", MCP: "ukma_namespace_classify_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "namespace.relative", URI: "ukma.namespace.relative.v1", MCP: "ukma_namespace_relative_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "kanban.board_create", URI: "ukma.kanban.board_create.v1", MCP: "ukma_kanban_board_create_v1", Scopes: []string{"kanban:write"}, Idempotency: "required"},
	{ID: "kanban.board_list", URI: "ukma.kanban.board_list.v1", MCP: "ukma_kanban_board_list_v1", Scopes: []string{"kanban:read"}, Idempotency: "not_required"},
	{ID: "kanban.card_create", URI: "ukma.kanban.card_create.v1", MCP: "ukma_kanban_card_create_v1", Scopes: []string{"kanban:write"}, Idempotency: "required"},
	{ID: "kanban.card_get", URI: "ukma.kanban.card_get.v1", MCP: "ukma_kanban_card_get_v1", Scopes: []string{"kanban:read"}, Idempotency: "not_required"},
	{ID: "kanban.card_transition", URI: "ukma.kanban.card_transition.v1", MCP: "ukma_kanban_card_transition_v1", Scopes: []string{"kanban:write"}, Idempotency: "required"},
	{ID: "live.register", URI: "ukma.live.register.v1", MCP: "ukma_live_register_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.unregister", URI: "ukma.live.unregister.v1", MCP: "ukma_live_unregister_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.list", URI: "ukma.live.list.v1", MCP: "ukma_live_list_v1", Scopes: []string{"live:read"}, Idempotency: "not_required"},
	{ID: "live.status", URI: "ukma.live.status.v1", MCP: "ukma_live_status_v1", Scopes: []string{"live:read"}, Idempotency: "not_required"},
	{ID: "live.sync", URI: "ukma.live.sync.v1", MCP: "ukma_live_sync_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.find", URI: "ukma.live.find.v1", MCP: "ukma_live_find_v1", Scopes: []string{"live:read"}, Idempotency: "not_required"},
	{ID: "live.invoke", URI: "ukma.live.invoke.v1", MCP: "ukma_live_invoke_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.mount", URI: "ukma.live.mount.v1", MCP: "ukma_live_mount_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.unmount", URI: "ukma.live.unmount.v1", MCP: "ukma_live_unmount_v1", Scopes: []string{"live:invoke"}, Idempotency: "required"},
	{ID: "live.mounts", URI: "ukma.live.mounts.v1", MCP: "ukma_live_mounts_v1", Scopes: []string{"live:read"}, Idempotency: "not_required"},
	{ID: "peers.share", URI: "ukma.peers.share.v1", MCP: "ukma_peers_share_v1", Scopes: []string{"peers:share"}, Idempotency: "required"},
	{ID: "peers.list", URI: "ukma.peers.list.v1", MCP: "ukma_peers_list_v1", Scopes: []string{"peers:list"}, Idempotency: "not_required"},
	{ID: "peers.revoke", URI: "ukma.peers.revoke.v1", MCP: "ukma_peers_revoke_v1", Scopes: []string{"peers:revoke"}, Idempotency: "required"},
	{ID: "peers.status", URI: "ukma.peers.status.v1", MCP: "ukma_peers_status_v1", Scopes: []string{"peers:status"}, Idempotency: "not_required"},
	{ID: "gateway.upstream_create", URI: "ukma.gateway.upstream_create.v1", MCP: "ukma_gateway_upstream_create_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.upstream_list", URI: "ukma.gateway.upstream_list.v1", MCP: "ukma_gateway_upstream_list_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.upstream_get", URI: "ukma.gateway.upstream_get.v1", MCP: "ukma_gateway_upstream_get_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.upstream_update", URI: "ukma.gateway.upstream_update.v1", MCP: "ukma_gateway_upstream_update_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.upstream_delete", URI: "ukma.gateway.upstream_delete.v1", MCP: "ukma_gateway_upstream_delete_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.upstream_test", URI: "ukma.gateway.upstream_test.v1", MCP: "ukma_gateway_upstream_test_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.upstream_import_vlm", URI: "ukma.gateway.upstream_import_vlm.v1", MCP: "ukma_gateway_upstream_import_vlm_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.profile_upsert", URI: "ukma.gateway.profile_upsert.v1", MCP: "ukma_gateway_profile_upsert_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.profile_list", URI: "ukma.gateway.profile_list.v1", MCP: "ukma_gateway_profile_list_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.profile_get", URI: "ukma.gateway.profile_get.v1", MCP: "ukma_gateway_profile_get_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.profile_delete", URI: "ukma.gateway.profile_delete.v1", MCP: "ukma_gateway_profile_delete_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.overview", URI: "ukma.gateway.overview.v1", MCP: "ukma_gateway_overview_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.key_issue", URI: "ukma.gateway.key_issue.v1", MCP: "ukma_gateway_key_issue_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.key_list", URI: "ukma.gateway.key_list.v1", MCP: "ukma_gateway_key_list_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.key_revoke", URI: "ukma.gateway.key_revoke.v1", MCP: "ukma_gateway_key_revoke_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.key_capture_reset", URI: "ukma.gateway.key_capture_reset.v1", MCP: "ukma_gateway_key_capture_reset_v1", Scopes: []string{"gateway:admin"}, Idempotency: "required"},
	{ID: "gateway.logs", URI: "ukma.gateway.logs.v1", MCP: "ukma_gateway_logs_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.data_purge", URI: "ukma.gateway.data_purge.v1", MCP: "ukma_gateway_data_purge_v1", Scopes: []string{"gateway:admin"}, Idempotency: "required"},
	{ID: "oauth.client_register", URI: "ukma.oauth.client_register.v1", MCP: "ukma_oauth_client_register_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "oauth.client_list", URI: "ukma.oauth.client_list.v1", MCP: "ukma_oauth_client_list_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "oauth.authorize", URI: "ukma.oauth.authorize.v1", MCP: "ukma_oauth_authorize_v1", Scopes: []string{"memory:read"}, Idempotency: "required"},
	{ID: "oauth.token", URI: "ukma.oauth.token.v1", MCP: "ukma_oauth_token_v1", Scopes: []string{"system:read"}, Idempotency: "required"},
	{ID: "oauth.verify", URI: "ukma.oauth.verify.v1", MCP: "ukma_oauth_verify_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "skill.create", URI: "ukma.skill.create.v1", MCP: "ukma_skill_create_v1", Scopes: []string{"skill:write"}, Idempotency: "required"},
	{ID: "skill.update", URI: "ukma.skill.update.v1", MCP: "ukma_skill_update_v1", Scopes: []string{"skill:write"}, Idempotency: "required"},
	{ID: "skill.remove", URI: "ukma.skill.remove.v1", MCP: "ukma_skill_remove_v1", Scopes: []string{"skill:write"}, Idempotency: "required"},
	{ID: "skill.list", URI: "ukma.skill.list.v1", MCP: "ukma_skill_list_v1", Scopes: []string{"skill:read"}, Idempotency: "not_required"},
	{ID: "skill.read", URI: "ukma.skill.read.v1", MCP: "ukma_skill_read_v1", Scopes: []string{"skill:read"}, Idempotency: "not_required"},
	{ID: "mcp_tool.register", URI: "ukma.mcp_tool.register.v1", MCP: "ukma_mcp_tool_register_v1", Scopes: []string{"mcp_tool:write"}, Idempotency: "required"},
	{ID: "mcp_tool.find", URI: "ukma.mcp_tool.find.v1", MCP: "ukma_mcp_tool_find_v1", Scopes: []string{"mcp_tool:read"}, Idempotency: "not_required"},
	{ID: "mcp_tool.invoke", URI: "ukma.mcp_tool.invoke.v1", MCP: "ukma_mcp_tool_invoke_v1", Scopes: []string{"mcp_tool:invoke"}, Idempotency: "not_required"},
	{ID: "mcp_tool.unregister", URI: "ukma.mcp_tool.unregister.v1", MCP: "ukma_mcp_tool_unregister_v1", Scopes: []string{"mcp_tool:write"}, Idempotency: "required"},
	{ID: "gateway.recall_policy_set", URI: "ukma.gateway.recall_policy_set.v1", MCP: "ukma_gateway_recall_policy_set_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.replay", URI: "ukma.gateway.replay.v1", MCP: "ukma_gateway_replay_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "gateway.save", URI: "ukma.gateway.save.v1", MCP: "ukma_gateway_save_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.compact", URI: "ukma.gateway.compact.v1", MCP: "ukma_gateway_compact_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "hooks.ingest_source", URI: "ukma.hooks.ingest_source.v1", MCP: "ukma_hooks_ingest_source_v1", Scopes: []string{"hook:write"}, Idempotency: "required"},
	{ID: "code.list_file_tree", URI: "ukma.code.list_file_tree.v1", MCP: "ukma_code_list_file_tree_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "code.control_flow", URI: "ukma.code.control_flow.v1", MCP: "ukma_code_control_flow_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "namespace.read", URI: "ukma.namespace.read.v1", MCP: "ukma_namespace_read_v1", Scopes: []string{"namespace:read"}, Idempotency: "not_required"},
	{ID: "gateway.new_context", URI: "ukma.gateway.new_context.v1", MCP: "ukma_gateway_new_context_v1", Scopes: []string{"gateway:write"}, Idempotency: "required"},
	{ID: "gateway.context_remaining", URI: "ukma.gateway.context_remaining.v1", MCP: "ukma_gateway_context_remaining_v1", Scopes: []string{"gateway:read"}, Idempotency: "not_required"},
	{ID: "system.health", URI: "ukma.system.health.v1", MCP: "ukma_system_health_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.daemon", URI: "ukma.system.daemon.v1", MCP: "ukma_system_daemon_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.unlock_index", URI: "ukma.system.unlock_index.v1", MCP: "ukma_system_unlock_index_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.telemetry", URI: "ukma.system.telemetry.v1", MCP: "ukma_system_telemetry_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.upgrade", URI: "ukma.system.upgrade.v1", MCP: "ukma_system_upgrade_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.uninit", URI: "ukma.system.uninit.v1", MCP: "ukma_system_uninit_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.update_configuration", URI: "ukma.system.update_configuration.v1", MCP: "ukma_system_update_configuration_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.parser_metrics", URI: "ukma.system.parser_metrics.v1", MCP: "ukma_system_parser_metrics_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.llm_config_get", URI: "ukma.system.llm_config_get.v1", MCP: "ukma_system_llm_config_get_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.llm_config_set", URI: "ukma.system.llm_config_set.v1", MCP: "ukma_system_llm_config_set_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.db_config_get", URI: "ukma.system.db_config_get.v1", MCP: "ukma_system_db_config_get_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.db_config_set", URI: "ukma.system.db_config_set.v1", MCP: "ukma_system_db_config_set_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "system.config_get", URI: "ukma.system.config_get.v1", MCP: "ukma_system_config_get_v1", Scopes: []string{"system:read"}, Idempotency: "not_required"},
	{ID: "system.config_set", URI: "ukma.system.config_set.v1", MCP: "ukma_system_config_set_v1", Scopes: []string{"system:manage"}, Idempotency: "required"},
	{ID: "hooks.prompt_inject", URI: "ukma.hooks.prompt_inject.v1", MCP: "ukma_hooks_prompt_inject_v1", Scopes: []string{"code:read"}, Idempotency: "not_required"},
	{ID: "database.connect", URI: "ukma.database.connect.v1", MCP: "ukma_database_connect_v1", Scopes: []string{"database:connect"}, Idempotency: "required"},
	{ID: "database.disconnect", URI: "ukma.database.disconnect.v1", MCP: "ukma_database_disconnect_v1", Scopes: []string{"database:connect"}, Idempotency: "required"},
	{ID: "database.connections", URI: "ukma.database.connections.v1", MCP: "ukma_database_connections_v1", Scopes: []string{"database:read"}, Idempotency: "not_required"},
	{ID: "database.profile", URI: "ukma.database.profile.v1", MCP: "ukma_database_profile_v1", Scopes: []string{"database:read"}, Idempotency: "not_required"},
	{ID: "database.query", URI: "ukma.database.query.v1", MCP: "ukma_database_query_v1", Scopes: []string{"database:query"}, Idempotency: "not_required"},
	{ID: "database.generate", URI: "ukma.database.generate.v1", MCP: "ukma_database_generate_v1", Scopes: []string{"database:query"}, Idempotency: "not_required"},
}

// SpecFor looks up the spec of an operation id (nil when the id is not registered).
func SpecFor(op OperationId) *OperationSpec {
	for i := range OPERATIONS {
		if OPERATIONS[i].ID == op {
			return &OPERATIONS[i]
		}
	}
	return nil
}

// OperationCount is the number of registered operations (the registry's own count).
func OperationCount() int { return len(OPERATIONS) }

// Per-operation request / response payload carriers (ADR-085): thin,
// registry-derived named types. The payload is validated against the
// operation's JSON schema by the server, not by the client.
type CodeAnalyzeRepositoryRequest struct{ Payload json.RawMessage }
type CodeAnalyzeRepositoryResponse struct{ Payload json.RawMessage }
type CodeGetAnalysisJobRequest struct{ Payload json.RawMessage }
type CodeGetAnalysisJobResponse struct{ Payload json.RawMessage }
type CodeCancelAnalysisJobRequest struct{ Payload json.RawMessage }
type CodeCancelAnalysisJobResponse struct{ Payload json.RawMessage }
type CodeGetSymbolRequest struct{ Payload json.RawMessage }
type CodeGetSymbolResponse struct{ Payload json.RawMessage }
type CodeFindSymbolsRequest struct{ Payload json.RawMessage }
type CodeFindSymbolsResponse struct{ Payload json.RawMessage }
type CodeFindReferencesRequest struct{ Payload json.RawMessage }
type CodeFindReferencesResponse struct{ Payload json.RawMessage }
type CodeQueryCallersRequest struct{ Payload json.RawMessage }
type CodeQueryCallersResponse struct{ Payload json.RawMessage }
type CodeQueryCalleesRequest struct{ Payload json.RawMessage }
type CodeQueryCalleesResponse struct{ Payload json.RawMessage }
type CodeQueryDependenciesRequest struct{ Payload json.RawMessage }
type CodeQueryDependenciesResponse struct{ Payload json.RawMessage }
type CodeAnalyzeImpactRequest struct{ Payload json.RawMessage }
type CodeAnalyzeImpactResponse struct{ Payload json.RawMessage }
type CodeGetReadContextRequest struct{ Payload json.RawMessage }
type CodeGetReadContextResponse struct{ Payload json.RawMessage }
type CodeAffectedCrossTierRequest struct{ Payload json.RawMessage }
type CodeAffectedCrossTierResponse struct{ Payload json.RawMessage }
type CodeFindByImportsRequest struct{ Payload json.RawMessage }
type CodeFindByImportsResponse struct{ Payload json.RawMessage }
type CodeDeadCodeRequest struct{ Payload json.RawMessage }
type CodeDeadCodeResponse struct{ Payload json.RawMessage }
type CodeParameterFlowRequest struct{ Payload json.RawMessage }
type CodeParameterFlowResponse struct{ Payload json.RawMessage }
type CodeChangeClassifyRequest struct{ Payload json.RawMessage }
type CodeChangeClassifyResponse struct{ Payload json.RawMessage }
type CodeMiningHistoryRequest struct{ Payload json.RawMessage }
type CodeMiningHistoryResponse struct{ Payload json.RawMessage }
type CodeMiningHistoryFileRequest struct{ Payload json.RawMessage }
type CodeMiningHistoryFileResponse struct{ Payload json.RawMessage }
type CodeSearchGitHistoryRequest struct{ Payload json.RawMessage }
type CodeSearchGitHistoryResponse struct{ Payload json.RawMessage }
type CodeBranchRescanRequest struct{ Payload json.RawMessage }
type CodeBranchRescanResponse struct{ Payload json.RawMessage }
type CodeGetEditContextRequest struct{ Payload json.RawMessage }
type CodeGetEditContextResponse struct{ Payload json.RawMessage }
type CodeCompareRevisionsRequest struct{ Payload json.RawMessage }
type CodeCompareRevisionsResponse struct{ Payload json.RawMessage }
type CodeInvalidateRevisionRequest struct{ Payload json.RawMessage }
type CodeInvalidateRevisionResponse struct{ Payload json.RawMessage }
type CompileCompileRequest struct{ Payload json.RawMessage }
type CompileCompileResponse struct{ Payload json.RawMessage }
type CompileMemoryConsolidateRequest struct{ Payload json.RawMessage }
type CompileMemoryConsolidateResponse struct{ Payload json.RawMessage }
type DocumentIngestRequest struct{ Payload json.RawMessage }
type DocumentIngestResponse struct{ Payload json.RawMessage }
type DocumentReindexRequest struct{ Payload json.RawMessage }
type DocumentReindexResponse struct{ Payload json.RawMessage }
type DocumentSetTagsRequest struct{ Payload json.RawMessage }
type DocumentSetTagsResponse struct{ Payload json.RawMessage }
type DocumentBatchSetTagsRequest struct{ Payload json.RawMessage }
type DocumentBatchSetTagsResponse struct{ Payload json.RawMessage }
type DocumentSetAttrsRequest struct{ Payload json.RawMessage }
type DocumentSetAttrsResponse struct{ Payload json.RawMessage }
type DocumentGetIngestJobRequest struct{ Payload json.RawMessage }
type DocumentGetIngestJobResponse struct{ Payload json.RawMessage }
type DocumentCancelIngestJobRequest struct{ Payload json.RawMessage }
type DocumentCancelIngestJobResponse struct{ Payload json.RawMessage }
type DocumentGetDocumentRequest struct{ Payload json.RawMessage }
type DocumentGetDocumentResponse struct{ Payload json.RawMessage }
type DocumentParsePreviewRequest struct{ Payload json.RawMessage }
type DocumentParsePreviewResponse struct{ Payload json.RawMessage }
type DocumentSearchRequest struct{ Payload json.RawMessage }
type DocumentSearchResponse struct{ Payload json.RawMessage }
type DocumentExtractRequirementsRequest struct{ Payload json.RawMessage }
type DocumentExtractRequirementsResponse struct{ Payload json.RawMessage }
type DocumentExtractRelationsRequest struct{ Payload json.RawMessage }
type DocumentExtractRelationsResponse struct{ Payload json.RawMessage }
type DocumentReviewRequirementRequest struct{ Payload json.RawMessage }
type DocumentReviewRequirementResponse struct{ Payload json.RawMessage }
type DocumentListRequirementsRequest struct{ Payload json.RawMessage }
type DocumentListRequirementsResponse struct{ Payload json.RawMessage }
type DocumentVerifyConsistencyRequest struct{ Payload json.RawMessage }
type DocumentVerifyConsistencyResponse struct{ Payload json.RawMessage }
type DocumentCompareRevisionsRequest struct{ Payload json.RawMessage }
type DocumentCompareRevisionsResponse struct{ Payload json.RawMessage }
type DocumentInvalidateRevisionRequest struct{ Payload json.RawMessage }
type DocumentInvalidateRevisionResponse struct{ Payload json.RawMessage }
type DocumentGetSourceSpanRequest struct{ Payload json.RawMessage }
type DocumentGetSourceSpanResponse struct{ Payload json.RawMessage }
type DocumentDescribeMediaRequest struct{ Payload json.RawMessage }
type DocumentDescribeMediaResponse struct{ Payload json.RawMessage }
type MemoryOpenAgentScopeRequest struct{ Payload json.RawMessage }
type MemoryOpenAgentScopeResponse struct{ Payload json.RawMessage }
type MemoryCloseAgentScopeRequest struct{ Payload json.RawMessage }
type MemoryCloseAgentScopeResponse struct{ Payload json.RawMessage }
type MemoryPutWorkingBlockRequest struct{ Payload json.RawMessage }
type MemoryPutWorkingBlockResponse struct{ Payload json.RawMessage }
type MemoryListWorkingBlocksRequest struct{ Payload json.RawMessage }
type MemoryListWorkingBlocksResponse struct{ Payload json.RawMessage }
type MemoryRemoveWorkingBlockRequest struct{ Payload json.RawMessage }
type MemoryRemoveWorkingBlockResponse struct{ Payload json.RawMessage }
type MemoryStoreEpisodeRequest struct{ Payload json.RawMessage }
type MemoryStoreEpisodeResponse struct{ Payload json.RawMessage }
type MemorySearchRequest struct{ Payload json.RawMessage }
type MemorySearchResponse struct{ Payload json.RawMessage }
type MemoryRetrieveRequest struct{ Payload json.RawMessage }
type MemoryRetrieveResponse struct{ Payload json.RawMessage }
type MemoryUpdateRevisionRequest struct{ Payload json.RawMessage }
type MemoryUpdateRevisionResponse struct{ Payload json.RawMessage }
type MemoryProposeFactRequest struct{ Payload json.RawMessage }
type MemoryProposeFactResponse struct{ Payload json.RawMessage }
type MemoryCodeLinkRequest struct{ Payload json.RawMessage }
type MemoryCodeLinkResponse struct{ Payload json.RawMessage }
type MemoryCodeUnlinkRequest struct{ Payload json.RawMessage }
type MemoryCodeUnlinkResponse struct{ Payload json.RawMessage }
type MemoryValiditySetRequest struct{ Payload json.RawMessage }
type MemoryValiditySetResponse struct{ Payload json.RawMessage }
type MemoryRecallPolicySetRequest struct{ Payload json.RawMessage }
type MemoryRecallPolicySetResponse struct{ Payload json.RawMessage }
type MemoryMergeGateRequest struct{ Payload json.RawMessage }
type MemoryMergeGateResponse struct{ Payload json.RawMessage }
type MemoryRememberRequest struct{ Payload json.RawMessage }
type MemoryRememberResponse struct{ Payload json.RawMessage }
type MemorySessionAutoCommitPolicySetRequest struct{ Payload json.RawMessage }
type MemorySessionAutoCommitPolicySetResponse struct{ Payload json.RawMessage }
type MemoryVerifyFactRequest struct{ Payload json.RawMessage }
type MemoryVerifyFactResponse struct{ Payload json.RawMessage }
type MemoryFindConflictsRequest struct{ Payload json.RawMessage }
type MemoryFindConflictsResponse struct{ Payload json.RawMessage }
type MemoryFoldRequest struct{ Payload json.RawMessage }
type MemoryFoldResponse struct{ Payload json.RawMessage }
type MemoryPageOutRequest struct{ Payload json.RawMessage }
type MemoryPageOutResponse struct{ Payload json.RawMessage }
type MemoryPageInRequest struct{ Payload json.RawMessage }
type MemoryPageInResponse struct{ Payload json.RawMessage }
type MemoryBeginReconsolidationRequest struct{ Payload json.RawMessage }
type MemoryBeginReconsolidationResponse struct{ Payload json.RawMessage }
type MemoryCommitReconsolidationRequest struct{ Payload json.RawMessage }
type MemoryCommitReconsolidationResponse struct{ Payload json.RawMessage }
type MemoryConsolidateRequest struct{ Payload json.RawMessage }
type MemoryConsolidateResponse struct{ Payload json.RawMessage }
type MemoryGetConsolidationJobRequest struct{ Payload json.RawMessage }
type MemoryGetConsolidationJobResponse struct{ Payload json.RawMessage }
type MemoryRegisterProcedureCandidateRequest struct{ Payload json.RawMessage }
type MemoryRegisterProcedureCandidateResponse struct{ Payload json.RawMessage }
type MemoryReviewProcedureRequest struct{ Payload json.RawMessage }
type MemoryReviewProcedureResponse struct{ Payload json.RawMessage }
type MemoryRecordProcedureOutcomeRequest struct{ Payload json.RawMessage }
type MemoryRecordProcedureOutcomeResponse struct{ Payload json.RawMessage }
type MemoryForgetRequest struct{ Payload json.RawMessage }
type MemoryForgetResponse struct{ Payload json.RawMessage }
type MemoryEvaluateEvictionRequest struct{ Payload json.RawMessage }
type MemoryEvaluateEvictionResponse struct{ Payload json.RawMessage }
type MemoryGetBudgetRequest struct{ Payload json.RawMessage }
type MemoryGetBudgetResponse struct{ Payload json.RawMessage }
type MemoryChatRequest struct{ Payload json.RawMessage }
type MemoryChatResponse struct{ Payload json.RawMessage }
type TraceabilityProposeLinkRequest struct{ Payload json.RawMessage }
type TraceabilityProposeLinkResponse struct{ Payload json.RawMessage }
type TraceabilityValidateLinkRequest struct{ Payload json.RawMessage }
type TraceabilityValidateLinkResponse struct{ Payload json.RawMessage }
type TraceabilityAcceptLinkRequest struct{ Payload json.RawMessage }
type TraceabilityAcceptLinkResponse struct{ Payload json.RawMessage }
type TraceabilityRevokeLinkRequest struct{ Payload json.RawMessage }
type TraceabilityRevokeLinkResponse struct{ Payload json.RawMessage }
type TraceabilityGetLinkRequest struct{ Payload json.RawMessage }
type TraceabilityGetLinkResponse struct{ Payload json.RawMessage }
type TraceabilityListLinksRequest struct{ Payload json.RawMessage }
type TraceabilityListLinksResponse struct{ Payload json.RawMessage }
type TraceabilityQueryCoverageRequest struct{ Payload json.RawMessage }
type TraceabilityQueryCoverageResponse struct{ Payload json.RawMessage }
type TraceabilityAnalyzeChangeImpactRequest struct{ Payload json.RawMessage }
type TraceabilityAnalyzeChangeImpactResponse struct{ Payload json.RawMessage }
type TraceabilityFindDesignGapsRequest struct{ Payload json.RawMessage }
type TraceabilityFindDesignGapsResponse struct{ Payload json.RawMessage }
type TraceabilityCompareRevisionsRequest struct{ Payload json.RawMessage }
type TraceabilityCompareRevisionsResponse struct{ Payload json.RawMessage }
type TraceabilityExplainWithEvidenceRequest struct{ Payload json.RawMessage }
type TraceabilityExplainWithEvidenceResponse struct{ Payload json.RawMessage }
type TraceabilityRevalidateStaleRequest struct{ Payload json.RawMessage }
type TraceabilityRevalidateStaleResponse struct{ Payload json.RawMessage }
type TraceabilityGetRevalidationJobRequest struct{ Payload json.RawMessage }
type TraceabilityGetRevalidationJobResponse struct{ Payload json.RawMessage }
type TraceabilityRevalidationPolicySetRequest struct{ Payload json.RawMessage }
type TraceabilityRevalidationPolicySetResponse struct{ Payload json.RawMessage }
type TraceabilityDerivationRecordRequest struct{ Payload json.RawMessage }
type TraceabilityDerivationRecordResponse struct{ Payload json.RawMessage }
type TraceabilityDerivationGetRequest struct{ Payload json.RawMessage }
type TraceabilityDerivationGetResponse struct{ Payload json.RawMessage }
type TraceabilityDesignVerifyRequest struct{ Payload json.RawMessage }
type TraceabilityDesignVerifyResponse struct{ Payload json.RawMessage }
type SystemCapabilitiesRequest struct{ Payload json.RawMessage }
type SystemCapabilitiesResponse struct{ Payload json.RawMessage }
type SystemGetOperationRequest struct{ Payload json.RawMessage }
type SystemGetOperationResponse struct{ Payload json.RawMessage }
type SystemGetJobRequest struct{ Payload json.RawMessage }
type SystemGetJobResponse struct{ Payload json.RawMessage }
type SystemCancelJobRequest struct{ Payload json.RawMessage }
type SystemCancelJobResponse struct{ Payload json.RawMessage }
type SystemReindexRequest struct{ Payload json.RawMessage }
type SystemReindexResponse struct{ Payload json.RawMessage }
type CodeGetAiContextRequest struct{ Payload json.RawMessage }
type CodeGetAiContextResponse struct{ Payload json.RawMessage }
type CodeGetCuratedContextRequest struct{ Payload json.RawMessage }
type CodeGetCuratedContextResponse struct{ Payload json.RawMessage }
type CodeAnalyzeComplexityRequest struct{ Payload json.RawMessage }
type CodeAnalyzeComplexityResponse struct{ Payload json.RawMessage }
type CodeFindCircularDepsRequest struct{ Payload json.RawMessage }
type CodeFindCircularDepsResponse struct{ Payload json.RawMessage }
type CodeFindHotPathsRequest struct{ Payload json.RawMessage }
type CodeFindHotPathsResponse struct{ Payload json.RawMessage }
type CodeFindDeadImportsRequest struct{ Payload json.RawMessage }
type CodeFindDeadImportsResponse struct{ Payload json.RawMessage }
type CodeGetModuleSummaryRequest struct{ Payload json.RawMessage }
type CodeGetModuleSummaryResponse struct{ Payload json.RawMessage }
type CodeSearchByPatternRequest struct{ Payload json.RawMessage }
type CodeSearchByPatternResponse struct{ Payload json.RawMessage }
type CodeSearchByErrorRequest struct{ Payload json.RawMessage }
type CodeSearchByErrorResponse struct{ Payload json.RawMessage }
type CodeFindBySignatureRequest struct{ Payload json.RawMessage }
type CodeFindBySignatureResponse struct{ Payload json.RawMessage }
type CodeFindEntryPointsRequest struct{ Payload json.RawMessage }
type CodeFindEntryPointsResponse struct{ Payload json.RawMessage }
type CodeFindRelatedTestsRequest struct{ Payload json.RawMessage }
type CodeFindRelatedTestsResponse struct{ Payload json.RawMessage }
type CodeIndexFilesRequest struct{ Payload json.RawMessage }
type CodeIndexFilesResponse struct{ Payload json.RawMessage }
type CodeParseFileRequest struct{ Payload json.RawMessage }
type CodeParseFileResponse struct{ Payload json.RawMessage }
type CodePrContextRequest struct{ Payload json.RawMessage }
type CodePrContextResponse struct{ Payload json.RawMessage }
type DocumentListDocSourcesRequest struct{ Payload json.RawMessage }
type DocumentListDocSourcesResponse struct{ Payload json.RawMessage }
type DocumentGenerateArchitectureDocRequest struct{ Payload json.RawMessage }
type DocumentGenerateArchitectureDocResponse struct{ Payload json.RawMessage }
type DocumentDesignGapsRequest struct{ Payload json.RawMessage }
type DocumentDesignGapsResponse struct{ Payload json.RawMessage }
type DocumentVerifyDesignRequest struct{ Payload json.RawMessage }
type DocumentVerifyDesignResponse struct{ Payload json.RawMessage }
type ProAnalyzeCouplingRequest struct{ Payload json.RawMessage }
type ProAnalyzeCouplingResponse struct{ Payload json.RawMessage }
type ProFindUnusedCodeRequest struct{ Payload json.RawMessage }
type ProFindUnusedCodeResponse struct{ Payload json.RawMessage }
type ProFindDuplicatesRequest struct{ Payload json.RawMessage }
type ProFindDuplicatesResponse struct{ Payload json.RawMessage }
type ProFindSimilarRequest struct{ Payload json.RawMessage }
type ProFindSimilarResponse struct{ Payload json.RawMessage }
type ProClusterSymbolsRequest struct{ Payload json.RawMessage }
type ProClusterSymbolsResponse struct{ Payload json.RawMessage }
type ProCompareSymbolsRequest struct{ Payload json.RawMessage }
type ProCompareSymbolsResponse struct{ Payload json.RawMessage }
type ProCrossProjectSearchRequest struct{ Payload json.RawMessage }
type ProCrossProjectSearchResponse struct{ Payload json.RawMessage }
type ProMineGitHistoryRequest struct{ Payload json.RawMessage }
type ProMineGitHistoryResponse struct{ Payload json.RawMessage }
type ProMineGitHistoryForFileRequest struct{ Payload json.RawMessage }
type ProMineGitHistoryForFileResponse struct{ Payload json.RawMessage }
type ProSearchGitHistoryRequest struct{ Payload json.RawMessage }
type ProSearchGitHistoryResponse struct{ Payload json.RawMessage }
type ProScanSecurityRequest struct{ Payload json.RawMessage }
type ProScanSecurityResponse struct{ Payload json.RawMessage }
type ProSecurityControlFlowRequest struct{ Payload json.RawMessage }
type ProSecurityControlFlowResponse struct{ Payload json.RawMessage }
type ProSecurityTraceDataFlowRequest struct{ Payload json.RawMessage }
type ProSecurityTraceDataFlowResponse struct{ Payload json.RawMessage }
type ProSecurityGenerateSbomRequest struct{ Payload json.RawMessage }
type ProSecurityGenerateSbomResponse struct{ Payload json.RawMessage }
type ProSecurityAuditDepsRequest struct{ Payload json.RawMessage }
type ProSecurityAuditDepsResponse struct{ Payload json.RawMessage }
type ProSecurityCheckUncheckedReturnsRequest struct{ Payload json.RawMessage }
type ProSecurityCheckUncheckedReturnsResponse struct{ Payload json.RawMessage }
type ProSecurityCheckResourceLeaksRequest struct{ Payload json.RawMessage }
type ProSecurityCheckResourceLeaksResponse struct{ Payload json.RawMessage }
type ProSecurityCheckMisconfigRequest struct{ Payload json.RawMessage }
type ProSecurityCheckMisconfigResponse struct{ Payload json.RawMessage }
type ProSecurityCheckInputValidationRequest struct{ Payload json.RawMessage }
type ProSecurityCheckInputValidationResponse struct{ Payload json.RawMessage }
type ProSecurityCheckErrorExposureRequest struct{ Payload json.RawMessage }
type ProSecurityCheckErrorExposureResponse struct{ Payload json.RawMessage }
type ProSecurityScanIacRequest struct{ Payload json.RawMessage }
type ProSecurityScanIacResponse struct{ Payload json.RawMessage }
type ProSecurityCheckLicensesRequest struct{ Payload json.RawMessage }
type ProSecurityCheckLicensesResponse struct{ Payload json.RawMessage }
type ProSecurityCheckSecretsEntropyRequest struct{ Payload json.RawMessage }
type ProSecurityCheckSecretsEntropyResponse struct{ Payload json.RawMessage }
type ProSecurityDetectInjectionRequest struct{ Payload json.RawMessage }
type ProSecurityDetectInjectionResponse struct{ Payload json.RawMessage }
type ProSecurityCheckSearchPathRequest struct{ Payload json.RawMessage }
type ProSecurityCheckSearchPathResponse struct{ Payload json.RawMessage }
type ProSecurityCheckCryptoRequest struct{ Payload json.RawMessage }
type ProSecurityCheckCryptoResponse struct{ Payload json.RawMessage }
type ProSecurityCheckDefaultCryptoRequest struct{ Payload json.RawMessage }
type ProSecurityCheckDefaultCryptoResponse struct{ Payload json.RawMessage }
type ProSecurityCheckEncodingMismatchRequest struct{ Payload json.RawMessage }
type ProSecurityCheckEncodingMismatchResponse struct{ Payload json.RawMessage }
type ProSecurityCheckJwtCompletenessRequest struct{ Payload json.RawMessage }
type ProSecurityCheckJwtCompletenessResponse struct{ Payload json.RawMessage }
type ProSecurityCheckTrustAnchorSourceRequest struct{ Payload json.RawMessage }
type ProSecurityCheckTrustAnchorSourceResponse struct{ Payload json.RawMessage }
type ProSecurityExportSarifRequest struct{ Payload json.RawMessage }
type ProSecurityExportSarifResponse struct{ Payload json.RawMessage }
type ProSecurityOrchestratedScanRequest struct{ Payload json.RawMessage }
type ProSecurityOrchestratedScanResponse struct{ Payload json.RawMessage }
type ProSecurityCodeqlWarmupRequest struct{ Payload json.RawMessage }
type ProSecurityCodeqlWarmupResponse struct{ Payload json.RawMessage }
type ProSecurityCheckIntegerOverflowRequest struct{ Payload json.RawMessage }
type ProSecurityCheckIntegerOverflowResponse struct{ Payload json.RawMessage }
type ProSecurityCheckNullDerefRequest struct{ Payload json.RawMessage }
type ProSecurityCheckNullDerefResponse struct{ Payload json.RawMessage }
type ProSecurityCheckSsrfRequest struct{ Payload json.RawMessage }
type ProSecurityCheckSsrfResponse struct{ Payload json.RawMessage }
type ProSecurityCheckIdorRequest struct{ Payload json.RawMessage }
type ProSecurityCheckIdorResponse struct{ Payload json.RawMessage }
type ProSecurityCheckFailOpenVerifyRequest struct{ Payload json.RawMessage }
type ProSecurityCheckFailOpenVerifyResponse struct{ Payload json.RawMessage }
type ProSecurityCheckFdPathAsymmetryRequest struct{ Payload json.RawMessage }
type ProSecurityCheckFdPathAsymmetryResponse struct{ Payload json.RawMessage }
type ProSecurityCheckPathJoinAbsoluteRhsRequest struct{ Payload json.RawMessage }
type ProSecurityCheckPathJoinAbsoluteRhsResponse struct{ Payload json.RawMessage }
type ProSecurityCheckRestHandlerMissingAuthRequest struct{ Payload json.RawMessage }
type ProSecurityCheckRestHandlerMissingAuthResponse struct{ Payload json.RawMessage }
type CodeFindImplementorsRequest struct{ Payload json.RawMessage }
type CodeFindImplementorsResponse struct{ Payload json.RawMessage }
type CodeTraverseRequest struct{ Payload json.RawMessage }
type CodeTraverseResponse struct{ Payload json.RawMessage }
type CodeGetDetailedSymbolRequest struct{ Payload json.RawMessage }
type CodeGetDetailedSymbolResponse struct{ Payload json.RawMessage }
type CodeIndexDirectoryRequest struct{ Payload json.RawMessage }
type CodeIndexDirectoryResponse struct{ Payload json.RawMessage }
type CodeExportGraphRequest struct{ Payload json.RawMessage }
type CodeExportGraphResponse struct{ Payload json.RawMessage }
type CodeFindImportersRequest struct{ Payload json.RawMessage }
type CodeFindImportersResponse struct{ Payload json.RawMessage }
type DocumentRemoveSourceRequest struct{ Payload json.RawMessage }
type DocumentRemoveSourceResponse struct{ Payload json.RawMessage }
type MemoryContextRequest struct{ Payload json.RawMessage }
type MemoryContextResponse struct{ Payload json.RawMessage }
type MemoryListRequest struct{ Payload json.RawMessage }
type MemoryListResponse struct{ Payload json.RawMessage }
type MemoryStatsRequest struct{ Payload json.RawMessage }
type MemoryStatsResponse struct{ Payload json.RawMessage }
type SystemMetricsRequest struct{ Payload json.RawMessage }
type SystemMetricsResponse struct{ Payload json.RawMessage }
type SystemStorageStatusRequest struct{ Payload json.RawMessage }
type SystemStorageStatusResponse struct{ Payload json.RawMessage }
type MemorySessionAppendRequest struct{ Payload json.RawMessage }
type MemorySessionAppendResponse struct{ Payload json.RawMessage }
type MemorySessionGetRequest struct{ Payload json.RawMessage }
type MemorySessionGetResponse struct{ Payload json.RawMessage }
type MemorySessionListRequest struct{ Payload json.RawMessage }
type MemorySessionListResponse struct{ Payload json.RawMessage }
type MemorySessionCommitRequest struct{ Payload json.RawMessage }
type MemorySessionCommitResponse struct{ Payload json.RawMessage }
type MemorySessionDeleteRequest struct{ Payload json.RawMessage }
type MemorySessionDeleteResponse struct{ Payload json.RawMessage }
type MemoryExtractRequest struct{ Payload json.RawMessage }
type MemoryExtractResponse struct{ Payload json.RawMessage }
type MemoryReviewExtractionRequest struct{ Payload json.RawMessage }
type MemoryReviewExtractionResponse struct{ Payload json.RawMessage }
type MemoryDiffRequest struct{ Payload json.RawMessage }
type MemoryDiffResponse struct{ Payload json.RawMessage }
type SystemListJobsRequest struct{ Payload json.RawMessage }
type SystemListJobsResponse struct{ Payload json.RawMessage }
type SystemRunJobRequest struct{ Payload json.RawMessage }
type SystemRunJobResponse struct{ Payload json.RawMessage }
type SystemRunToolRequest struct{ Payload json.RawMessage }
type SystemRunToolResponse struct{ Payload json.RawMessage }
type MemoryRefreshSummaryRequest struct{ Payload json.RawMessage }
type MemoryRefreshSummaryResponse struct{ Payload json.RawMessage }
type MemoryUserSignalRecordRequest struct{ Payload json.RawMessage }
type MemoryUserSignalRecordResponse struct{ Payload json.RawMessage }
type MemoryPrivacyUpsertRequest struct{ Payload json.RawMessage }
type MemoryPrivacyUpsertResponse struct{ Payload json.RawMessage }
type MemoryPrivacyGetRequest struct{ Payload json.RawMessage }
type MemoryPrivacyGetResponse struct{ Payload json.RawMessage }
type MemoryPrivacyActivateRequest struct{ Payload json.RawMessage }
type MemoryPrivacyActivateResponse struct{ Payload json.RawMessage }
type MemoryPrivacyScanRequest struct{ Payload json.RawMessage }
type MemoryPrivacyScanResponse struct{ Payload json.RawMessage }
type MemoryCompileContextRequest struct{ Payload json.RawMessage }
type MemoryCompileContextResponse struct{ Payload json.RawMessage }
type MemorySkillRegisterRequest struct{ Payload json.RawMessage }
type MemorySkillRegisterResponse struct{ Payload json.RawMessage }
type MemorySkillListRequest struct{ Payload json.RawMessage }
type MemorySkillListResponse struct{ Payload json.RawMessage }
type MemorySkillGetRequest struct{ Payload json.RawMessage }
type MemorySkillGetResponse struct{ Payload json.RawMessage }
type MemorySkillFindRequest struct{ Payload json.RawMessage }
type MemorySkillFindResponse struct{ Payload json.RawMessage }
type MemorySkillValidateRequest struct{ Payload json.RawMessage }
type MemorySkillValidateResponse struct{ Payload json.RawMessage }
type MemorySkillAuditRequest struct{ Payload json.RawMessage }
type MemorySkillAuditResponse struct{ Payload json.RawMessage }
type MemoryRuleCompileRequest struct{ Payload json.RawMessage }
type MemoryRuleCompileResponse struct{ Payload json.RawMessage }
type MemoryRuleSearchRequest struct{ Payload json.RawMessage }
type MemoryRuleSearchResponse struct{ Payload json.RawMessage }
type SystemNamespaceLsRequest struct{ Payload json.RawMessage }
type SystemNamespaceLsResponse struct{ Payload json.RawMessage }
type SystemNamespaceTreeRequest struct{ Payload json.RawMessage }
type SystemNamespaceTreeResponse struct{ Payload json.RawMessage }
type SystemNamespaceStatRequest struct{ Payload json.RawMessage }
type SystemNamespaceStatResponse struct{ Payload json.RawMessage }
type SystemNamespaceGrepRequest struct{ Payload json.RawMessage }
type SystemNamespaceGrepResponse struct{ Payload json.RawMessage }
type SystemAccountCreateRequest struct{ Payload json.RawMessage }
type SystemAccountCreateResponse struct{ Payload json.RawMessage }
type SystemAccountListRequest struct{ Payload json.RawMessage }
type SystemAccountListResponse struct{ Payload json.RawMessage }
type SystemUserCreateRequest struct{ Payload json.RawMessage }
type SystemUserCreateResponse struct{ Payload json.RawMessage }
type SystemUserListRequest struct{ Payload json.RawMessage }
type SystemUserListResponse struct{ Payload json.RawMessage }
type SystemAclGrantRequest struct{ Payload json.RawMessage }
type SystemAclGrantResponse struct{ Payload json.RawMessage }
type SystemAclRevokeRequest struct{ Payload json.RawMessage }
type SystemAclRevokeResponse struct{ Payload json.RawMessage }
type SystemGroupCreateRequest struct{ Payload json.RawMessage }
type SystemGroupCreateResponse struct{ Payload json.RawMessage }
type SystemGroupListRequest struct{ Payload json.RawMessage }
type SystemGroupListResponse struct{ Payload json.RawMessage }
type SystemGroupDeleteRequest struct{ Payload json.RawMessage }
type SystemGroupDeleteResponse struct{ Payload json.RawMessage }
type SystemGroupMembersRequest struct{ Payload json.RawMessage }
type SystemGroupMembersResponse struct{ Payload json.RawMessage }
type SystemTemplateListRequest struct{ Payload json.RawMessage }
type SystemTemplateListResponse struct{ Payload json.RawMessage }
type SystemTemplateGetRequest struct{ Payload json.RawMessage }
type SystemTemplateGetResponse struct{ Payload json.RawMessage }
type SystemTemplatePublishRequest struct{ Payload json.RawMessage }
type SystemTemplatePublishResponse struct{ Payload json.RawMessage }
type SystemTemplateDeleteRequest struct{ Payload json.RawMessage }
type SystemTemplateDeleteResponse struct{ Payload json.RawMessage }
type SystemUserFreezeRequest struct{ Payload json.RawMessage }
type SystemUserFreezeResponse struct{ Payload json.RawMessage }
type SystemKeyIssueRequest struct{ Payload json.RawMessage }
type SystemKeyIssueResponse struct{ Payload json.RawMessage }
type SystemKeyRevokeRequest struct{ Payload json.RawMessage }
type SystemKeyRevokeResponse struct{ Payload json.RawMessage }
type SystemPackExportRequest struct{ Payload json.RawMessage }
type SystemPackExportResponse struct{ Payload json.RawMessage }
type SystemPackImportRequest struct{ Payload json.RawMessage }
type SystemPackImportResponse struct{ Payload json.RawMessage }
type SystemSnapshotCommitRequest struct{ Payload json.RawMessage }
type SystemSnapshotCommitResponse struct{ Payload json.RawMessage }
type SystemSnapshotDiffRequest struct{ Payload json.RawMessage }
type SystemSnapshotDiffResponse struct{ Payload json.RawMessage }
type SystemSnapshotRestoreRequest struct{ Payload json.RawMessage }
type SystemSnapshotRestoreResponse struct{ Payload json.RawMessage }
type SystemSnapshotIgnoreRulesRequest struct{ Payload json.RawMessage }
type SystemSnapshotIgnoreRulesResponse struct{ Payload json.RawMessage }
type SystemSnapshotLogRequest struct{ Payload json.RawMessage }
type SystemSnapshotLogResponse struct{ Payload json.RawMessage }
type SystemSnapshotVersionsRequest struct{ Payload json.RawMessage }
type SystemSnapshotVersionsResponse struct{ Payload json.RawMessage }
type SystemSnapshotShowRequest struct{ Payload json.RawMessage }
type SystemSnapshotShowResponse struct{ Payload json.RawMessage }
type SystemSnapshotDiffPathsRequest struct{ Payload json.RawMessage }
type SystemSnapshotDiffPathsResponse struct{ Payload json.RawMessage }
type CodeListRoutesRequest struct{ Payload json.RawMessage }
type CodeListRoutesResponse struct{ Payload json.RawMessage }
type CodeGraphStatusRequest struct{ Payload json.RawMessage }
type CodeGraphStatusResponse struct{ Payload json.RawMessage }
type DocumentWatchRequest struct{ Payload json.RawMessage }
type DocumentWatchResponse struct{ Payload json.RawMessage }
type DocumentUnwatchRequest struct{ Payload json.RawMessage }
type DocumentUnwatchResponse struct{ Payload json.RawMessage }
type DocumentDownloadRequest struct{ Payload json.RawMessage }
type DocumentDownloadResponse struct{ Payload json.RawMessage }
type DocumentWatchListRequest struct{ Payload json.RawMessage }
type DocumentWatchListResponse struct{ Payload json.RawMessage }
type DocumentLayersRequest struct{ Payload json.RawMessage }
type DocumentLayersResponse struct{ Payload json.RawMessage }
type MemoryImportHistoryRequest struct{ Payload json.RawMessage }
type MemoryImportHistoryResponse struct{ Payload json.RawMessage }
type MemoryLayersRequest struct{ Payload json.RawMessage }
type MemoryLayersResponse struct{ Payload json.RawMessage }
type NamespaceWriteRequest struct{ Payload json.RawMessage }
type NamespaceWriteResponse struct{ Payload json.RawMessage }
type NamespaceEditRequest struct{ Payload json.RawMessage }
type NamespaceEditResponse struct{ Payload json.RawMessage }
type NamespaceAclGetRequest struct{ Payload json.RawMessage }
type NamespaceAclGetResponse struct{ Payload json.RawMessage }
type NamespaceAclSetRequest struct{ Payload json.RawMessage }
type NamespaceAclSetResponse struct{ Payload json.RawMessage }
type NamespaceRenderPathVarsRequest struct{ Payload json.RawMessage }
type NamespaceRenderPathVarsResponse struct{ Payload json.RawMessage }
type NamespaceGlobRequest struct{ Payload json.RawMessage }
type NamespaceGlobResponse struct{ Payload json.RawMessage }
type NamespaceAbstractGenerateRequest struct{ Payload json.RawMessage }
type NamespaceAbstractGenerateResponse struct{ Payload json.RawMessage }
type NamespaceAbstractStatusRequest struct{ Payload json.RawMessage }
type NamespaceAbstractStatusResponse struct{ Payload json.RawMessage }
type NamespaceBootstrapInjectRequest struct{ Payload json.RawMessage }
type NamespaceBootstrapInjectResponse struct{ Payload json.RawMessage }
type NamespaceMoveRequest struct{ Payload json.RawMessage }
type NamespaceMoveResponse struct{ Payload json.RawMessage }
type NamespaceRemoveRequest struct{ Payload json.RawMessage }
type NamespaceRemoveResponse struct{ Payload json.RawMessage }
type NamespaceCopyRequest struct{ Payload json.RawMessage }
type NamespaceCopyResponse struct{ Payload json.RawMessage }
type NamespaceMkdirRequest struct{ Payload json.RawMessage }
type NamespaceMkdirResponse struct{ Payload json.RawMessage }
type NamespaceSetAttrsRequest struct{ Payload json.RawMessage }
type NamespaceSetAttrsResponse struct{ Payload json.RawMessage }
type NamespaceGetAttrsRequest struct{ Payload json.RawMessage }
type NamespaceGetAttrsResponse struct{ Payload json.RawMessage }
type NamespaceResolveRequest struct{ Payload json.RawMessage }
type NamespaceResolveResponse struct{ Payload json.RawMessage }
type NamespaceClassifyRequest struct{ Payload json.RawMessage }
type NamespaceClassifyResponse struct{ Payload json.RawMessage }
type NamespaceRelativeRequest struct{ Payload json.RawMessage }
type NamespaceRelativeResponse struct{ Payload json.RawMessage }
type KanbanBoardCreateRequest struct{ Payload json.RawMessage }
type KanbanBoardCreateResponse struct{ Payload json.RawMessage }
type KanbanBoardListRequest struct{ Payload json.RawMessage }
type KanbanBoardListResponse struct{ Payload json.RawMessage }
type KanbanCardCreateRequest struct{ Payload json.RawMessage }
type KanbanCardCreateResponse struct{ Payload json.RawMessage }
type KanbanCardGetRequest struct{ Payload json.RawMessage }
type KanbanCardGetResponse struct{ Payload json.RawMessage }
type KanbanCardTransitionRequest struct{ Payload json.RawMessage }
type KanbanCardTransitionResponse struct{ Payload json.RawMessage }
type LiveRegisterRequest struct{ Payload json.RawMessage }
type LiveRegisterResponse struct{ Payload json.RawMessage }
type LiveUnregisterRequest struct{ Payload json.RawMessage }
type LiveUnregisterResponse struct{ Payload json.RawMessage }
type LiveListRequest struct{ Payload json.RawMessage }
type LiveListResponse struct{ Payload json.RawMessage }
type LiveStatusRequest struct{ Payload json.RawMessage }
type LiveStatusResponse struct{ Payload json.RawMessage }
type LiveSyncRequest struct{ Payload json.RawMessage }
type LiveSyncResponse struct{ Payload json.RawMessage }
type LiveFindRequest struct{ Payload json.RawMessage }
type LiveFindResponse struct{ Payload json.RawMessage }
type LiveInvokeRequest struct{ Payload json.RawMessage }
type LiveInvokeResponse struct{ Payload json.RawMessage }
type LiveMountRequest struct{ Payload json.RawMessage }
type LiveMountResponse struct{ Payload json.RawMessage }
type LiveUnmountRequest struct{ Payload json.RawMessage }
type LiveUnmountResponse struct{ Payload json.RawMessage }
type LiveMountsRequest struct{ Payload json.RawMessage }
type LiveMountsResponse struct{ Payload json.RawMessage }
type PeersShareRequest struct{ Payload json.RawMessage }
type PeersShareResponse struct{ Payload json.RawMessage }
type PeersListRequest struct{ Payload json.RawMessage }
type PeersListResponse struct{ Payload json.RawMessage }
type PeersRevokeRequest struct{ Payload json.RawMessage }
type PeersRevokeResponse struct{ Payload json.RawMessage }
type PeersStatusRequest struct{ Payload json.RawMessage }
type PeersStatusResponse struct{ Payload json.RawMessage }
type GatewayUpstreamCreateRequest struct{ Payload json.RawMessage }
type GatewayUpstreamCreateResponse struct{ Payload json.RawMessage }
type GatewayUpstreamListRequest struct{ Payload json.RawMessage }
type GatewayUpstreamListResponse struct{ Payload json.RawMessage }
type GatewayUpstreamGetRequest struct{ Payload json.RawMessage }
type GatewayUpstreamGetResponse struct{ Payload json.RawMessage }
type GatewayUpstreamUpdateRequest struct{ Payload json.RawMessage }
type GatewayUpstreamUpdateResponse struct{ Payload json.RawMessage }
type GatewayUpstreamDeleteRequest struct{ Payload json.RawMessage }
type GatewayUpstreamDeleteResponse struct{ Payload json.RawMessage }
type GatewayUpstreamTestRequest struct{ Payload json.RawMessage }
type GatewayUpstreamTestResponse struct{ Payload json.RawMessage }
type GatewayUpstreamImportVlmRequest struct{ Payload json.RawMessage }
type GatewayUpstreamImportVlmResponse struct{ Payload json.RawMessage }
type GatewayProfileUpsertRequest struct{ Payload json.RawMessage }
type GatewayProfileUpsertResponse struct{ Payload json.RawMessage }
type GatewayProfileListRequest struct{ Payload json.RawMessage }
type GatewayProfileListResponse struct{ Payload json.RawMessage }
type GatewayProfileGetRequest struct{ Payload json.RawMessage }
type GatewayProfileGetResponse struct{ Payload json.RawMessage }
type GatewayProfileDeleteRequest struct{ Payload json.RawMessage }
type GatewayProfileDeleteResponse struct{ Payload json.RawMessage }
type GatewayOverviewRequest struct{ Payload json.RawMessage }
type GatewayOverviewResponse struct{ Payload json.RawMessage }
type GatewayKeyIssueRequest struct{ Payload json.RawMessage }
type GatewayKeyIssueResponse struct{ Payload json.RawMessage }
type GatewayKeyListRequest struct{ Payload json.RawMessage }
type GatewayKeyListResponse struct{ Payload json.RawMessage }
type GatewayKeyRevokeRequest struct{ Payload json.RawMessage }
type GatewayKeyRevokeResponse struct{ Payload json.RawMessage }
type GatewayKeyCaptureResetRequest struct{ Payload json.RawMessage }
type GatewayKeyCaptureResetResponse struct{ Payload json.RawMessage }
type GatewayLogsRequest struct{ Payload json.RawMessage }
type GatewayLogsResponse struct{ Payload json.RawMessage }
type GatewayDataPurgeRequest struct{ Payload json.RawMessage }
type GatewayDataPurgeResponse struct{ Payload json.RawMessage }
type OauthClientRegisterRequest struct{ Payload json.RawMessage }
type OauthClientRegisterResponse struct{ Payload json.RawMessage }
type OauthClientListRequest struct{ Payload json.RawMessage }
type OauthClientListResponse struct{ Payload json.RawMessage }
type OauthAuthorizeRequest struct{ Payload json.RawMessage }
type OauthAuthorizeResponse struct{ Payload json.RawMessage }
type OauthTokenRequest struct{ Payload json.RawMessage }
type OauthTokenResponse struct{ Payload json.RawMessage }
type OauthVerifyRequest struct{ Payload json.RawMessage }
type OauthVerifyResponse struct{ Payload json.RawMessage }
type SkillCreateRequest struct{ Payload json.RawMessage }
type SkillCreateResponse struct{ Payload json.RawMessage }
type SkillUpdateRequest struct{ Payload json.RawMessage }
type SkillUpdateResponse struct{ Payload json.RawMessage }
type SkillRemoveRequest struct{ Payload json.RawMessage }
type SkillRemoveResponse struct{ Payload json.RawMessage }
type SkillListRequest struct{ Payload json.RawMessage }
type SkillListResponse struct{ Payload json.RawMessage }
type SkillReadRequest struct{ Payload json.RawMessage }
type SkillReadResponse struct{ Payload json.RawMessage }
type McpToolRegisterRequest struct{ Payload json.RawMessage }
type McpToolRegisterResponse struct{ Payload json.RawMessage }
type McpToolFindRequest struct{ Payload json.RawMessage }
type McpToolFindResponse struct{ Payload json.RawMessage }
type McpToolInvokeRequest struct{ Payload json.RawMessage }
type McpToolInvokeResponse struct{ Payload json.RawMessage }
type McpToolUnregisterRequest struct{ Payload json.RawMessage }
type McpToolUnregisterResponse struct{ Payload json.RawMessage }
type GatewayRecallPolicySetRequest struct{ Payload json.RawMessage }
type GatewayRecallPolicySetResponse struct{ Payload json.RawMessage }
type GatewayReplayRequest struct{ Payload json.RawMessage }
type GatewayReplayResponse struct{ Payload json.RawMessage }
type GatewaySaveRequest struct{ Payload json.RawMessage }
type GatewaySaveResponse struct{ Payload json.RawMessage }
type GatewayCompactRequest struct{ Payload json.RawMessage }
type GatewayCompactResponse struct{ Payload json.RawMessage }
type HooksIngestSourceRequest struct{ Payload json.RawMessage }
type HooksIngestSourceResponse struct{ Payload json.RawMessage }
type CodeListFileTreeRequest struct{ Payload json.RawMessage }
type CodeListFileTreeResponse struct{ Payload json.RawMessage }
type CodeControlFlowRequest struct{ Payload json.RawMessage }
type CodeControlFlowResponse struct{ Payload json.RawMessage }
type NamespaceReadRequest struct{ Payload json.RawMessage }
type NamespaceReadResponse struct{ Payload json.RawMessage }
type GatewayNewContextRequest struct{ Payload json.RawMessage }
type GatewayNewContextResponse struct{ Payload json.RawMessage }
type GatewayContextRemainingRequest struct{ Payload json.RawMessage }
type GatewayContextRemainingResponse struct{ Payload json.RawMessage }
type SystemHealthRequest struct{ Payload json.RawMessage }
type SystemHealthResponse struct{ Payload json.RawMessage }
type SystemDaemonRequest struct{ Payload json.RawMessage }
type SystemDaemonResponse struct{ Payload json.RawMessage }
type SystemUnlockIndexRequest struct{ Payload json.RawMessage }
type SystemUnlockIndexResponse struct{ Payload json.RawMessage }
type SystemTelemetryRequest struct{ Payload json.RawMessage }
type SystemTelemetryResponse struct{ Payload json.RawMessage }
type SystemUpgradeRequest struct{ Payload json.RawMessage }
type SystemUpgradeResponse struct{ Payload json.RawMessage }
type SystemUninitRequest struct{ Payload json.RawMessage }
type SystemUninitResponse struct{ Payload json.RawMessage }
type SystemUpdateConfigurationRequest struct{ Payload json.RawMessage }
type SystemUpdateConfigurationResponse struct{ Payload json.RawMessage }
type SystemParserMetricsRequest struct{ Payload json.RawMessage }
type SystemParserMetricsResponse struct{ Payload json.RawMessage }
type SystemLlmConfigGetRequest struct{ Payload json.RawMessage }
type SystemLlmConfigGetResponse struct{ Payload json.RawMessage }
type SystemLlmConfigSetRequest struct{ Payload json.RawMessage }
type SystemLlmConfigSetResponse struct{ Payload json.RawMessage }
type SystemDbConfigGetRequest struct{ Payload json.RawMessage }
type SystemDbConfigGetResponse struct{ Payload json.RawMessage }
type SystemDbConfigSetRequest struct{ Payload json.RawMessage }
type SystemDbConfigSetResponse struct{ Payload json.RawMessage }
type SystemConfigGetRequest struct{ Payload json.RawMessage }
type SystemConfigGetResponse struct{ Payload json.RawMessage }
type SystemConfigSetRequest struct{ Payload json.RawMessage }
type SystemConfigSetResponse struct{ Payload json.RawMessage }
type HooksPromptInjectRequest struct{ Payload json.RawMessage }
type HooksPromptInjectResponse struct{ Payload json.RawMessage }
type DatabaseConnectRequest struct{ Payload json.RawMessage }
type DatabaseConnectResponse struct{ Payload json.RawMessage }
type DatabaseDisconnectRequest struct{ Payload json.RawMessage }
type DatabaseDisconnectResponse struct{ Payload json.RawMessage }
type DatabaseConnectionsRequest struct{ Payload json.RawMessage }
type DatabaseConnectionsResponse struct{ Payload json.RawMessage }
type DatabaseProfileRequest struct{ Payload json.RawMessage }
type DatabaseProfileResponse struct{ Payload json.RawMessage }
type DatabaseQueryRequest struct{ Payload json.RawMessage }
type DatabaseQueryResponse struct{ Payload json.RawMessage }
type DatabaseGenerateRequest struct{ Payload json.RawMessage }
type DatabaseGenerateResponse struct{ Payload json.RawMessage }
