# GENERATED FILE — do not edit by hand.
# Source: contracts/api/operation-registry.yaml (spec §41.1).
# Regenerate: python scripts/gen_contracts.py
from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional

OPERATIONS: List[Dict[str, Any]] = [
    {"id": "code.analyze_repository", "uri": "ukma.code.analyze_repository.v1", "mcp": "ukma_code_analyze_repository_v1", "scopes": ["code:index"], "idempotency": "required"},
    {"id": "code.get_analysis_job", "uri": "ukma.code.get_analysis_job.v1", "mcp": "ukma_code_get_analysis_job_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.cancel_analysis_job", "uri": "ukma.code.cancel_analysis_job.v1", "mcp": "ukma_code_cancel_analysis_job_v1", "scopes": ["code:index"], "idempotency": "required"},
    {"id": "code.get_symbol", "uri": "ukma.code.get_symbol.v1", "mcp": "ukma_code_get_symbol_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_symbols", "uri": "ukma.code.find_symbols.v1", "mcp": "ukma_code_find_symbols_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_references", "uri": "ukma.code.find_references.v1", "mcp": "ukma_code_find_references_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.query_callers", "uri": "ukma.code.query_callers.v1", "mcp": "ukma_code_query_callers_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.query_callees", "uri": "ukma.code.query_callees.v1", "mcp": "ukma_code_query_callees_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.query_dependencies", "uri": "ukma.code.query_dependencies.v1", "mcp": "ukma_code_query_dependencies_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.analyze_impact", "uri": "ukma.code.analyze_impact.v1", "mcp": "ukma_code_analyze_impact_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.get_read_context", "uri": "ukma.code.get_read_context.v1", "mcp": "ukma_code_get_read_context_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.affected_cross_tier", "uri": "ukma.code.affected_cross_tier.v1", "mcp": "ukma_code_affected_cross_tier_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_by_imports", "uri": "ukma.code.find_by_imports.v1", "mcp": "ukma_code_find_by_imports_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.dead_code", "uri": "ukma.code.dead_code.v1", "mcp": "ukma_code_dead_code_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.parameter_flow", "uri": "ukma.code.parameter_flow.v1", "mcp": "ukma_code_parameter_flow_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.change_classify", "uri": "ukma.code.change_classify.v1", "mcp": "ukma_code_change_classify_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.mining_history", "uri": "ukma.code.mining_history.v1", "mcp": "ukma_code_mining_history_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.mining_history_file", "uri": "ukma.code.mining_history_file.v1", "mcp": "ukma_code_mining_history_file_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.search_git_history", "uri": "ukma.code.search_git_history.v1", "mcp": "ukma_code_search_git_history_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.branch_rescan", "uri": "ukma.code.branch_rescan.v1", "mcp": "ukma_code_branch_rescan_v1", "scopes": ["code:index"], "idempotency": "required"},
    {"id": "code.get_edit_context", "uri": "ukma.code.get_edit_context.v1", "mcp": "ukma_code_get_edit_context_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.compare_revisions", "uri": "ukma.code.compare_revisions.v1", "mcp": "ukma_code_compare_revisions_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.invalidate_revision", "uri": "ukma.code.invalidate_revision.v1", "mcp": "ukma_code_invalidate_revision_v1", "scopes": ["code:index_admin"], "idempotency": "required"},
    {"id": "compile.compile", "uri": "ukma.compile.compile.v1", "mcp": "ukma_compile_compile_v1", "scopes": ["compile:write"], "idempotency": "required"},
    {"id": "compile.memory_consolidate", "uri": "ukma.compile.memory_consolidate.v1", "mcp": "ukma_compile_memory_consolidate_v1", "scopes": ["compile:write"], "idempotency": "required"},
    {"id": "document.ingest", "uri": "ukma.document.ingest.v1", "mcp": "ukma_document_ingest_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.reindex", "uri": "ukma.document.reindex.v1", "mcp": "ukma_document_reindex_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.set_tags", "uri": "ukma.document.set_tags.v1", "mcp": "ukma_document_set_tags_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.batch_set_tags", "uri": "ukma.document.batch_set_tags.v1", "mcp": "ukma_document_batch_set_tags_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.set_attrs", "uri": "ukma.document.set_attrs.v1", "mcp": "ukma_document_set_attrs_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.get_ingest_job", "uri": "ukma.document.get_ingest_job.v1", "mcp": "ukma_document_get_ingest_job_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.cancel_ingest_job", "uri": "ukma.document.cancel_ingest_job.v1", "mcp": "ukma_document_cancel_ingest_job_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.get_document", "uri": "ukma.document.get_document.v1", "mcp": "ukma_document_get_document_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.parse_preview", "uri": "ukma.document.parse_preview.v1", "mcp": "ukma_document_parse_preview_v1", "scopes": ["document:analyze"], "idempotency": "not_required"},
    {"id": "document.search", "uri": "ukma.document.search.v1", "mcp": "ukma_document_search_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.extract_requirements", "uri": "ukma.document.extract_requirements.v1", "mcp": "ukma_document_extract_requirements_v1", "scopes": ["document:analyze"], "idempotency": "required"},
    {"id": "document.extract_relations", "uri": "ukma.document.extract_relations.v1", "mcp": "ukma_document_extract_relations_v1", "scopes": ["document:analyze"], "idempotency": "required"},
    {"id": "document.review_requirement", "uri": "ukma.document.review_requirement.v1", "mcp": "ukma_document_review_requirement_v1", "scopes": ["document:review"], "idempotency": "required"},
    {"id": "document.list_requirements", "uri": "ukma.document.list_requirements.v1", "mcp": "ukma_document_list_requirements_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.verify_consistency", "uri": "ukma.document.verify_consistency.v1", "mcp": "ukma_document_verify_consistency_v1", "scopes": ["document:analyze"], "idempotency": "not_required"},
    {"id": "document.compare_revisions", "uri": "ukma.document.compare_revisions.v1", "mcp": "ukma_document_compare_revisions_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.invalidate_revision", "uri": "ukma.document.invalidate_revision.v1", "mcp": "ukma_document_invalidate_revision_v1", "scopes": ["document:index_admin"], "idempotency": "required"},
    {"id": "document.get_source_span", "uri": "ukma.document.get_source_span.v1", "mcp": "ukma_document_get_source_span_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.describe_media", "uri": "ukma.document.describe_media.v1", "mcp": "ukma_document_describe_media_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "memory.open_agent_scope", "uri": "ukma.memory.open_agent_scope.v1", "mcp": "ukma_memory_open_agent_scope_v1", "scopes": ["memory:delegate"], "idempotency": "required"},
    {"id": "memory.close_agent_scope", "uri": "ukma.memory.close_agent_scope.v1", "mcp": "ukma_memory_close_agent_scope_v1", "scopes": ["memory:delegate"], "idempotency": "required"},
    {"id": "memory.put_working_block", "uri": "ukma.memory.put_working_block.v1", "mcp": "ukma_memory_put_working_block_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.list_working_blocks", "uri": "ukma.memory.list_working_blocks.v1", "mcp": "ukma_memory_list_working_blocks_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.remove_working_block", "uri": "ukma.memory.remove_working_block.v1", "mcp": "ukma_memory_remove_working_block_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.store_episode", "uri": "ukma.memory.store_episode.v1", "mcp": "ukma_memory_store_episode_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.search", "uri": "ukma.memory.search.v1", "mcp": "ukma_memory_search_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.retrieve", "uri": "ukma.memory.retrieve.v1", "mcp": "ukma_memory_retrieve_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.update_revision", "uri": "ukma.memory.update_revision.v1", "mcp": "ukma_memory_update_revision_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.propose_fact", "uri": "ukma.memory.propose_fact.v1", "mcp": "ukma_memory_propose_fact_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.code_link", "uri": "ukma.memory.code_link.v1", "mcp": "ukma_memory_code_link_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.code_unlink", "uri": "ukma.memory.code_unlink.v1", "mcp": "ukma_memory_code_unlink_v1", "scopes": ["memory:forget"], "idempotency": "required"},
    {"id": "memory.validity_set", "uri": "ukma.memory.validity_set.v1", "mcp": "ukma_memory_validity_set_v1", "scopes": ["memory:review"], "idempotency": "required"},
    {"id": "memory.recall_policy_set", "uri": "ukma.memory.recall_policy_set.v1", "mcp": "ukma_memory_recall_policy_set_v1", "scopes": ["memory:manage"], "idempotency": "required"},
    {"id": "memory.merge_gate", "uri": "ukma.memory.merge_gate.v1", "mcp": "ukma_memory_merge_gate_v1", "scopes": ["memory:consolidate"], "idempotency": "not_required"},
    {"id": "memory.remember", "uri": "ukma.memory.remember.v1", "mcp": "ukma_memory_remember_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.session_auto_commit_policy_set", "uri": "ukma.memory.session_auto_commit_policy_set.v1", "mcp": "ukma_memory_session_auto_commit_policy_set_v1", "scopes": ["memory:session_manage"], "idempotency": "required"},
    {"id": "memory.verify_fact", "uri": "ukma.memory.verify_fact.v1", "mcp": "ukma_memory_verify_fact_v1", "scopes": ["memory:review"], "idempotency": "required"},
    {"id": "memory.find_conflicts", "uri": "ukma.memory.find_conflicts.v1", "mcp": "ukma_memory_find_conflicts_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.fold", "uri": "ukma.memory.fold.v1", "mcp": "ukma_memory_fold_v1", "scopes": ["memory:fold"], "idempotency": "required"},
    {"id": "memory.page_out", "uri": "ukma.memory.page_out.v1", "mcp": "ukma_memory_page_out_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.page_in", "uri": "ukma.memory.page_in.v1", "mcp": "ukma_memory_page_in_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.begin_reconsolidation", "uri": "ukma.memory.begin_reconsolidation.v1", "mcp": "ukma_memory_begin_reconsolidation_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.commit_reconsolidation", "uri": "ukma.memory.commit_reconsolidation.v1", "mcp": "ukma_memory_commit_reconsolidation_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.consolidate", "uri": "ukma.memory.consolidate.v1", "mcp": "ukma_memory_consolidate_v1", "scopes": ["memory:consolidate"], "idempotency": "required"},
    {"id": "memory.get_consolidation_job", "uri": "ukma.memory.get_consolidation_job.v1", "mcp": "ukma_memory_get_consolidation_job_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.register_procedure_candidate", "uri": "ukma.memory.register_procedure_candidate.v1", "mcp": "ukma_memory_register_procedure_candidate_v1", "scopes": ["memory:procedure_write"], "idempotency": "required"},
    {"id": "memory.review_procedure", "uri": "ukma.memory.review_procedure.v1", "mcp": "ukma_memory_review_procedure_v1", "scopes": ["memory:procedure_review"], "idempotency": "required"},
    {"id": "memory.record_procedure_outcome", "uri": "ukma.memory.record_procedure_outcome.v1", "mcp": "ukma_memory_record_procedure_outcome_v1", "scopes": ["memory:procedure_write"], "idempotency": "required"},
    {"id": "memory.forget", "uri": "ukma.memory.forget.v1", "mcp": "ukma_memory_forget_v1", "scopes": ["memory:forget"], "idempotency": "required"},
    {"id": "memory.evaluate_eviction", "uri": "ukma.memory.evaluate_eviction.v1", "mcp": "ukma_memory_evaluate_eviction_v1", "scopes": ["memory:manage"], "idempotency": "not_required"},
    {"id": "memory.get_budget", "uri": "ukma.memory.get_budget.v1", "mcp": "ukma_memory_get_budget_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.chat", "uri": "ukma.memory.chat.v1", "mcp": "ukma_memory_chat_v1", "scopes": ["memory:read"], "idempotency": "required"},
    {"id": "traceability.propose_link", "uri": "ukma.traceability.propose_link.v1", "mcp": "ukma_traceability_propose_link_v1", "scopes": ["trace:write"], "idempotency": "required"},
    {"id": "traceability.validate_link", "uri": "ukma.traceability.validate_link.v1", "mcp": "ukma_traceability_validate_link_v1", "scopes": ["trace:verify"], "idempotency": "required"},
    {"id": "traceability.accept_link", "uri": "ukma.traceability.accept_link.v1", "mcp": "ukma_traceability_accept_link_v1", "scopes": ["trace:approve"], "idempotency": "required"},
    {"id": "traceability.revoke_link", "uri": "ukma.traceability.revoke_link.v1", "mcp": "ukma_traceability_revoke_link_v1", "scopes": ["trace:approve"], "idempotency": "required"},
    {"id": "traceability.get_link", "uri": "ukma.traceability.get_link.v1", "mcp": "ukma_traceability_get_link_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.list_links", "uri": "ukma.traceability.list_links.v1", "mcp": "ukma_traceability_list_links_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.query_coverage", "uri": "ukma.traceability.query_coverage.v1", "mcp": "ukma_traceability_query_coverage_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.analyze_change_impact", "uri": "ukma.traceability.analyze_change_impact.v1", "mcp": "ukma_traceability_analyze_change_impact_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.find_design_gaps", "uri": "ukma.traceability.find_design_gaps.v1", "mcp": "ukma_traceability_find_design_gaps_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.compare_revisions", "uri": "ukma.traceability.compare_revisions.v1", "mcp": "ukma_traceability_compare_revisions_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.explain_with_evidence", "uri": "ukma.traceability.explain_with_evidence.v1", "mcp": "ukma_traceability_explain_with_evidence_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.revalidate_stale", "uri": "ukma.traceability.revalidate_stale.v1", "mcp": "ukma_traceability_revalidate_stale_v1", "scopes": ["trace:verify"], "idempotency": "required"},
    {"id": "traceability.get_revalidation_job", "uri": "ukma.traceability.get_revalidation_job.v1", "mcp": "ukma_traceability_get_revalidation_job_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.revalidation_policy_set", "uri": "ukma.traceability.revalidation_policy_set.v1", "mcp": "ukma_traceability_revalidation_policy_set_v1", "scopes": ["trace:approve"], "idempotency": "required"},
    {"id": "traceability.derivation_record", "uri": "ukma.traceability.derivation_record.v1", "mcp": "ukma_traceability_derivation_record_v1", "scopes": ["trace:approve"], "idempotency": "required"},
    {"id": "traceability.derivation_get", "uri": "ukma.traceability.derivation_get.v1", "mcp": "ukma_traceability_derivation_get_v1", "scopes": ["trace:read"], "idempotency": "not_required"},
    {"id": "traceability.design_verify", "uri": "ukma.traceability.design_verify.v1", "mcp": "ukma_traceability_design_verify_v1", "scopes": ["trace:read", "trace:write"], "idempotency": "not_required"},
    {"id": "system.capabilities", "uri": "ukma.system.capabilities.v1", "mcp": "ukma_system_capabilities_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.get_operation", "uri": "ukma.system.get_operation.v1", "mcp": "ukma_system_get_operation_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.get_job", "uri": "ukma.system.get_job.v1", "mcp": "ukma_system_get_job_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.cancel_job", "uri": "ukma.system.cancel_job.v1", "mcp": "ukma_system_cancel_job_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.reindex", "uri": "ukma.system.reindex.v1", "mcp": "ukma_system_reindex_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "code.get_ai_context", "uri": "ukma.code.get_ai_context.v1", "mcp": "ukma_code_get_ai_context_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.get_curated_context", "uri": "ukma.code.get_curated_context.v1", "mcp": "ukma_code_get_curated_context_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.analyze_complexity", "uri": "ukma.code.analyze_complexity.v1", "mcp": "ukma_code_analyze_complexity_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_circular_deps", "uri": "ukma.code.find_circular_deps.v1", "mcp": "ukma_code_find_circular_deps_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_hot_paths", "uri": "ukma.code.find_hot_paths.v1", "mcp": "ukma_code_find_hot_paths_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_dead_imports", "uri": "ukma.code.find_dead_imports.v1", "mcp": "ukma_code_find_dead_imports_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.get_module_summary", "uri": "ukma.code.get_module_summary.v1", "mcp": "ukma_code_get_module_summary_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.search_by_pattern", "uri": "ukma.code.search_by_pattern.v1", "mcp": "ukma_code_search_by_pattern_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.search_by_error", "uri": "ukma.code.search_by_error.v1", "mcp": "ukma_code_search_by_error_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_by_signature", "uri": "ukma.code.find_by_signature.v1", "mcp": "ukma_code_find_by_signature_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_entry_points", "uri": "ukma.code.find_entry_points.v1", "mcp": "ukma_code_find_entry_points_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_related_tests", "uri": "ukma.code.find_related_tests.v1", "mcp": "ukma_code_find_related_tests_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.index_files", "uri": "ukma.code.index_files.v1", "mcp": "ukma_code_index_files_v1", "scopes": ["code:index"], "idempotency": "required"},
    {"id": "code.parse_file", "uri": "ukma.code.parse_file.v1", "mcp": "ukma_code_parse_file_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.pr_context", "uri": "ukma.code.pr_context.v1", "mcp": "ukma_code_pr_context_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "document.list_doc_sources", "uri": "ukma.document.list_doc_sources.v1", "mcp": "ukma_document_list_doc_sources_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.generate_architecture_doc", "uri": "ukma.document.generate_architecture_doc.v1", "mcp": "ukma_document_generate_architecture_doc_v1", "scopes": ["document:analyze"], "idempotency": "not_required"},
    {"id": "document.design_gaps", "uri": "ukma.document.design_gaps.v1", "mcp": "ukma_document_design_gaps_v1", "scopes": ["document:analyze"], "idempotency": "not_required"},
    {"id": "document.verify_design", "uri": "ukma.document.verify_design.v1", "mcp": "ukma_document_verify_design_v1", "scopes": ["document:analyze"], "idempotency": "not_required"},
    {"id": "pro.analyze_coupling", "uri": "ukma.pro.analyze_coupling.v1", "mcp": "ukma_pro_analyze_coupling_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.find_unused_code", "uri": "ukma.pro.find_unused_code.v1", "mcp": "ukma_pro_find_unused_code_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.find_duplicates", "uri": "ukma.pro.find_duplicates.v1", "mcp": "ukma_pro_find_duplicates_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.find_similar", "uri": "ukma.pro.find_similar.v1", "mcp": "ukma_pro_find_similar_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.cluster_symbols", "uri": "ukma.pro.cluster_symbols.v1", "mcp": "ukma_pro_cluster_symbols_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.compare_symbols", "uri": "ukma.pro.compare_symbols.v1", "mcp": "ukma_pro_compare_symbols_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.cross_project_search", "uri": "ukma.pro.cross_project_search.v1", "mcp": "ukma_pro_cross_project_search_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.mine_git_history", "uri": "ukma.pro.mine_git_history.v1", "mcp": "ukma_pro_mine_git_history_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.mine_git_history_for_file", "uri": "ukma.pro.mine_git_history_for_file.v1", "mcp": "ukma_pro_mine_git_history_for_file_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.search_git_history", "uri": "ukma.pro.search_git_history.v1", "mcp": "ukma_pro_search_git_history_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.scan_security", "uri": "ukma.pro.scan_security.v1", "mcp": "ukma_pro_scan_security_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_control_flow", "uri": "ukma.pro.security_control_flow.v1", "mcp": "ukma_pro_security_control_flow_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_trace_data_flow", "uri": "ukma.pro.security_trace_data_flow.v1", "mcp": "ukma_pro_security_trace_data_flow_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_generate_sbom", "uri": "ukma.pro.security_generate_sbom.v1", "mcp": "ukma_pro_security_generate_sbom_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_audit_deps", "uri": "ukma.pro.security_audit_deps.v1", "mcp": "ukma_pro_security_audit_deps_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_unchecked_returns", "uri": "ukma.pro.security_check_unchecked_returns.v1", "mcp": "ukma_pro_security_check_unchecked_returns_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_resource_leaks", "uri": "ukma.pro.security_check_resource_leaks.v1", "mcp": "ukma_pro_security_check_resource_leaks_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_misconfig", "uri": "ukma.pro.security_check_misconfig.v1", "mcp": "ukma_pro_security_check_misconfig_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_input_validation", "uri": "ukma.pro.security_check_input_validation.v1", "mcp": "ukma_pro_security_check_input_validation_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_error_exposure", "uri": "ukma.pro.security_check_error_exposure.v1", "mcp": "ukma_pro_security_check_error_exposure_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_scan_iac", "uri": "ukma.pro.security_scan_iac.v1", "mcp": "ukma_pro_security_scan_iac_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_licenses", "uri": "ukma.pro.security_check_licenses.v1", "mcp": "ukma_pro_security_check_licenses_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_secrets_entropy", "uri": "ukma.pro.security_check_secrets_entropy.v1", "mcp": "ukma_pro_security_check_secrets_entropy_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_detect_injection", "uri": "ukma.pro.security_detect_injection.v1", "mcp": "ukma_pro_security_detect_injection_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_search_path", "uri": "ukma.pro.security_check_search_path.v1", "mcp": "ukma_pro_security_check_search_path_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_crypto", "uri": "ukma.pro.security_check_crypto.v1", "mcp": "ukma_pro_security_check_crypto_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_default_crypto", "uri": "ukma.pro.security_check_default_crypto.v1", "mcp": "ukma_pro_security_check_default_crypto_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_encoding_mismatch", "uri": "ukma.pro.security_check_encoding_mismatch.v1", "mcp": "ukma_pro_security_check_encoding_mismatch_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_jwt_completeness", "uri": "ukma.pro.security_check_jwt_completeness.v1", "mcp": "ukma_pro_security_check_jwt_completeness_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_trust_anchor_source", "uri": "ukma.pro.security_check_trust_anchor_source.v1", "mcp": "ukma_pro_security_check_trust_anchor_source_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_export_sarif", "uri": "ukma.pro.security_export_sarif.v1", "mcp": "ukma_pro_security_export_sarif_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_orchestrated_scan", "uri": "ukma.pro.security_orchestrated_scan.v1", "mcp": "ukma_pro_security_orchestrated_scan_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_codeql_warmup", "uri": "ukma.pro.security_codeql_warmup.v1", "mcp": "ukma_pro_security_codeql_warmup_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_integer_overflow", "uri": "ukma.pro.security_check_integer_overflow.v1", "mcp": "ukma_pro_security_check_integer_overflow_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_null_deref", "uri": "ukma.pro.security_check_null_deref.v1", "mcp": "ukma_pro_security_check_null_deref_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_ssrf", "uri": "ukma.pro.security_check_ssrf.v1", "mcp": "ukma_pro_security_check_ssrf_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_idor", "uri": "ukma.pro.security_check_idor.v1", "mcp": "ukma_pro_security_check_idor_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_fail_open_verify", "uri": "ukma.pro.security_check_fail_open_verify.v1", "mcp": "ukma_pro_security_check_fail_open_verify_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_fd_path_asymmetry", "uri": "ukma.pro.security_check_fd_path_asymmetry.v1", "mcp": "ukma_pro_security_check_fd_path_asymmetry_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_path_join_absolute_rhs", "uri": "ukma.pro.security_check_path_join_absolute_rhs.v1", "mcp": "ukma_pro_security_check_path_join_absolute_rhs_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "pro.security_check_rest_handler_missing_auth", "uri": "ukma.pro.security_check_rest_handler_missing_auth.v1", "mcp": "ukma_pro_security_check_rest_handler_missing_auth_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_implementors", "uri": "ukma.code.find_implementors.v1", "mcp": "ukma_code_find_implementors_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.traverse", "uri": "ukma.code.traverse.v1", "mcp": "ukma_code_traverse_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.get_detailed_symbol", "uri": "ukma.code.get_detailed_symbol.v1", "mcp": "ukma_code_get_detailed_symbol_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.index_directory", "uri": "ukma.code.index_directory.v1", "mcp": "ukma_code_index_directory_v1", "scopes": ["code:index"], "idempotency": "required"},
    {"id": "code.export_graph", "uri": "ukma.code.export_graph.v1", "mcp": "ukma_code_export_graph_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.find_importers", "uri": "ukma.code.find_importers.v1", "mcp": "ukma_code_find_importers_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "document.remove_source", "uri": "ukma.document.remove_source.v1", "mcp": "ukma_document_remove_source_v1", "scopes": ["document:index_admin"], "idempotency": "required"},
    {"id": "memory.context", "uri": "ukma.memory.context.v1", "mcp": "ukma_memory_context_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.list", "uri": "ukma.memory.list.v1", "mcp": "ukma_memory_list_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.stats", "uri": "ukma.memory.stats.v1", "mcp": "ukma_memory_stats_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "system.metrics", "uri": "ukma.system.metrics.v1", "mcp": "ukma_system_metrics_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.storage_status", "uri": "ukma.system.storage_status.v1", "mcp": "ukma_system_storage_status_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "memory.session_append", "uri": "ukma.memory.session_append.v1", "mcp": "ukma_memory_session_append_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.session_get", "uri": "ukma.memory.session_get.v1", "mcp": "ukma_memory_session_get_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.session_list", "uri": "ukma.memory.session_list.v1", "mcp": "ukma_memory_session_list_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.session_commit", "uri": "ukma.memory.session_commit.v1", "mcp": "ukma_memory_session_commit_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.session_delete", "uri": "ukma.memory.session_delete.v1", "mcp": "ukma_memory_session_delete_v1", "scopes": ["memory:session_manage"], "idempotency": "required"},
    {"id": "memory.extract", "uri": "ukma.memory.extract.v1", "mcp": "ukma_memory_extract_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.review_extraction", "uri": "ukma.memory.review_extraction.v1", "mcp": "ukma_memory_review_extraction_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.diff", "uri": "ukma.memory.diff.v1", "mcp": "ukma_memory_diff_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "system.list_jobs", "uri": "ukma.system.list_jobs.v1", "mcp": "ukma_system_list_jobs_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.run_job", "uri": "ukma.system.run_job.v1", "mcp": "ukma_system_run_job_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.run_tool", "uri": "ukma.system.run_tool.v1", "mcp": "ukma_system_run_tool_v1", "scopes": ["system:manage"], "idempotency": "not_required"},
    {"id": "memory.refresh_summary", "uri": "ukma.memory.refresh_summary.v1", "mcp": "ukma_memory_refresh_summary_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.user_signal_record", "uri": "ukma.memory.user_signal_record.v1", "mcp": "ukma_memory_user_signal_record_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.privacy_upsert", "uri": "ukma.memory.privacy_upsert.v1", "mcp": "ukma_memory_privacy_upsert_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.privacy_get", "uri": "ukma.memory.privacy_get.v1", "mcp": "ukma_memory_privacy_get_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.privacy_activate", "uri": "ukma.memory.privacy_activate.v1", "mcp": "ukma_memory_privacy_activate_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.privacy_scan", "uri": "ukma.memory.privacy_scan.v1", "mcp": "ukma_memory_privacy_scan_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.compile_context", "uri": "ukma.memory.compile_context.v1", "mcp": "ukma_memory_compile_context_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.skill_register", "uri": "ukma.memory.skill_register.v1", "mcp": "ukma_memory_skill_register_v1", "scopes": ["memory:procedure_write"], "idempotency": "required"},
    {"id": "memory.skill_list", "uri": "ukma.memory.skill_list.v1", "mcp": "ukma_memory_skill_list_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.skill_get", "uri": "ukma.memory.skill_get.v1", "mcp": "ukma_memory_skill_get_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.skill_find", "uri": "ukma.memory.skill_find.v1", "mcp": "ukma_memory_skill_find_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.skill_validate", "uri": "ukma.memory.skill_validate.v1", "mcp": "ukma_memory_skill_validate_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.skill_audit", "uri": "ukma.memory.skill_audit.v1", "mcp": "ukma_memory_skill_audit_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "memory.rule_compile", "uri": "ukma.memory.rule_compile.v1", "mcp": "ukma_memory_rule_compile_v1", "scopes": ["memory:manage"], "idempotency": "required"},
    {"id": "memory.rule_search", "uri": "ukma.memory.rule_search.v1", "mcp": "ukma_memory_rule_search_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "system.namespace_ls", "uri": "ukma.system.namespace_ls.v1", "mcp": "ukma_system_namespace_ls_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.namespace_tree", "uri": "ukma.system.namespace_tree.v1", "mcp": "ukma_system_namespace_tree_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.namespace_stat", "uri": "ukma.system.namespace_stat.v1", "mcp": "ukma_system_namespace_stat_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.namespace_grep", "uri": "ukma.system.namespace_grep.v1", "mcp": "ukma_system_namespace_grep_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.account_create", "uri": "ukma.system.account_create.v1", "mcp": "ukma_system_account_create_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.account_list", "uri": "ukma.system.account_list.v1", "mcp": "ukma_system_account_list_v1", "scopes": ["system:key_admin"], "idempotency": "not_required"},
    {"id": "system.user_create", "uri": "ukma.system.user_create.v1", "mcp": "ukma_system_user_create_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.user_list", "uri": "ukma.system.user_list.v1", "mcp": "ukma_system_user_list_v1", "scopes": ["system:key_admin"], "idempotency": "not_required"},
    {"id": "system.acl_grant", "uri": "ukma.system.acl_grant.v1", "mcp": "ukma_system_acl_grant_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.acl_revoke", "uri": "ukma.system.acl_revoke.v1", "mcp": "ukma_system_acl_revoke_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.group_create", "uri": "ukma.system.group_create.v1", "mcp": "ukma_system_group_create_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.group_list", "uri": "ukma.system.group_list.v1", "mcp": "ukma_system_group_list_v1", "scopes": ["system:key_admin"], "idempotency": "not_required"},
    {"id": "system.group_delete", "uri": "ukma.system.group_delete.v1", "mcp": "ukma_system_group_delete_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.group_members", "uri": "ukma.system.group_members.v1", "mcp": "ukma_system_group_members_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.template_list", "uri": "ukma.system.template_list.v1", "mcp": "ukma_system_template_list_v1", "scopes": ["system:key_admin"], "idempotency": "not_required"},
    {"id": "system.template_get", "uri": "ukma.system.template_get.v1", "mcp": "ukma_system_template_get_v1", "scopes": ["system:key_admin"], "idempotency": "not_required"},
    {"id": "system.template_publish", "uri": "ukma.system.template_publish.v1", "mcp": "ukma_system_template_publish_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.template_delete", "uri": "ukma.system.template_delete.v1", "mcp": "ukma_system_template_delete_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.user_freeze", "uri": "ukma.system.user_freeze.v1", "mcp": "ukma_system_user_freeze_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.key_issue", "uri": "ukma.system.key_issue.v1", "mcp": "ukma_system_key_issue_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.key_revoke", "uri": "ukma.system.key_revoke.v1", "mcp": "ukma_system_key_revoke_v1", "scopes": ["system:key_admin"], "idempotency": "required"},
    {"id": "system.pack_export", "uri": "ukma.system.pack_export.v1", "mcp": "ukma_system_pack_export_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.pack_import", "uri": "ukma.system.pack_import.v1", "mcp": "ukma_system_pack_import_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.snapshot_commit", "uri": "ukma.system.snapshot_commit.v1", "mcp": "ukma_system_snapshot_commit_v1", "scopes": ["system:snapshot"], "idempotency": "required"},
    {"id": "system.snapshot_diff", "uri": "ukma.system.snapshot_diff.v1", "mcp": "ukma_system_snapshot_diff_v1", "scopes": ["system:snapshot"], "idempotency": "not_required"},
    {"id": "system.snapshot_restore", "uri": "ukma.system.snapshot_restore.v1", "mcp": "ukma_system_snapshot_restore_v1", "scopes": ["system:snapshot"], "idempotency": "required"},
    {"id": "system.snapshot_ignore_rules", "uri": "ukma.system.snapshot_ignore_rules.v1", "mcp": "ukma_system_snapshot_ignore_rules_v1", "scopes": ["system:snapshot"], "idempotency": "required"},
    {"id": "system.snapshot_log", "uri": "ukma.system.snapshot_log.v1", "mcp": "ukma_system_snapshot_log_v1", "scopes": ["system:snapshot"], "idempotency": "not_required"},
    {"id": "system.snapshot_versions", "uri": "ukma.system.snapshot_versions.v1", "mcp": "ukma_system_snapshot_versions_v1", "scopes": ["system:snapshot"], "idempotency": "not_required"},
    {"id": "system.snapshot_show", "uri": "ukma.system.snapshot_show.v1", "mcp": "ukma_system_snapshot_show_v1", "scopes": ["system:snapshot"], "idempotency": "not_required"},
    {"id": "system.snapshot_diff_paths", "uri": "ukma.system.snapshot_diff_paths.v1", "mcp": "ukma_system_snapshot_diff_paths_v1", "scopes": ["system:snapshot"], "idempotency": "not_required"},
    {"id": "code.list_routes", "uri": "ukma.code.list_routes.v1", "mcp": "ukma_code_list_routes_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.graph_status", "uri": "ukma.code.graph_status.v1", "mcp": "ukma_code_graph_status_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "document.watch", "uri": "ukma.document.watch.v1", "mcp": "ukma_document_watch_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.unwatch", "uri": "ukma.document.unwatch.v1", "mcp": "ukma_document_unwatch_v1", "scopes": ["document:index"], "idempotency": "required"},
    {"id": "document.download", "uri": "ukma.document.download.v1", "mcp": "ukma_document_download_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.watch_list", "uri": "ukma.document.watch_list.v1", "mcp": "ukma_document_watch_list_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "document.layers", "uri": "ukma.document.layers.v1", "mcp": "ukma_document_layers_v1", "scopes": ["document:read"], "idempotency": "not_required"},
    {"id": "memory.import_history", "uri": "ukma.memory.import_history.v1", "mcp": "ukma_memory_import_history_v1", "scopes": ["memory:write"], "idempotency": "required"},
    {"id": "memory.layers", "uri": "ukma.memory.layers.v1", "mcp": "ukma_memory_layers_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "namespace.write", "uri": "ukma.namespace.write.v1", "mcp": "ukma_namespace_write_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.edit", "uri": "ukma.namespace.edit.v1", "mcp": "ukma_namespace_edit_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.acl_get", "uri": "ukma.namespace.acl_get.v1", "mcp": "ukma_namespace_acl_get_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.acl_set", "uri": "ukma.namespace.acl_set.v1", "mcp": "ukma_namespace_acl_set_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.render_path_vars", "uri": "ukma.namespace.render_path_vars.v1", "mcp": "ukma_namespace_render_path_vars_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.glob", "uri": "ukma.namespace.glob.v1", "mcp": "ukma_namespace_glob_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.abstract_generate", "uri": "ukma.namespace.abstract_generate.v1", "mcp": "ukma_namespace_abstract_generate_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.abstract_status", "uri": "ukma.namespace.abstract_status.v1", "mcp": "ukma_namespace_abstract_status_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.bootstrap_inject", "uri": "ukma.namespace.bootstrap_inject.v1", "mcp": "ukma_namespace_bootstrap_inject_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.move", "uri": "ukma.namespace.move.v1", "mcp": "ukma_namespace_move_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.remove", "uri": "ukma.namespace.remove.v1", "mcp": "ukma_namespace_remove_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.copy", "uri": "ukma.namespace.copy.v1", "mcp": "ukma_namespace_copy_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.mkdir", "uri": "ukma.namespace.mkdir.v1", "mcp": "ukma_namespace_mkdir_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.set_attrs", "uri": "ukma.namespace.set_attrs.v1", "mcp": "ukma_namespace_set_attrs_v1", "scopes": ["namespace:write"], "idempotency": "required"},
    {"id": "namespace.get_attrs", "uri": "ukma.namespace.get_attrs.v1", "mcp": "ukma_namespace_get_attrs_v1", "scopes": ["memory:read"], "idempotency": "not_required"},
    {"id": "namespace.resolve", "uri": "ukma.namespace.resolve.v1", "mcp": "ukma_namespace_resolve_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.classify", "uri": "ukma.namespace.classify.v1", "mcp": "ukma_namespace_classify_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "namespace.relative", "uri": "ukma.namespace.relative.v1", "mcp": "ukma_namespace_relative_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "kanban.board_create", "uri": "ukma.kanban.board_create.v1", "mcp": "ukma_kanban_board_create_v1", "scopes": ["kanban:write"], "idempotency": "required"},
    {"id": "kanban.board_list", "uri": "ukma.kanban.board_list.v1", "mcp": "ukma_kanban_board_list_v1", "scopes": ["kanban:read"], "idempotency": "not_required"},
    {"id": "kanban.card_create", "uri": "ukma.kanban.card_create.v1", "mcp": "ukma_kanban_card_create_v1", "scopes": ["kanban:write"], "idempotency": "required"},
    {"id": "kanban.card_get", "uri": "ukma.kanban.card_get.v1", "mcp": "ukma_kanban_card_get_v1", "scopes": ["kanban:read"], "idempotency": "not_required"},
    {"id": "kanban.card_transition", "uri": "ukma.kanban.card_transition.v1", "mcp": "ukma_kanban_card_transition_v1", "scopes": ["kanban:write"], "idempotency": "required"},
    {"id": "live.register", "uri": "ukma.live.register.v1", "mcp": "ukma_live_register_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.unregister", "uri": "ukma.live.unregister.v1", "mcp": "ukma_live_unregister_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.list", "uri": "ukma.live.list.v1", "mcp": "ukma_live_list_v1", "scopes": ["live:read"], "idempotency": "not_required"},
    {"id": "live.status", "uri": "ukma.live.status.v1", "mcp": "ukma_live_status_v1", "scopes": ["live:read"], "idempotency": "not_required"},
    {"id": "live.sync", "uri": "ukma.live.sync.v1", "mcp": "ukma_live_sync_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.find", "uri": "ukma.live.find.v1", "mcp": "ukma_live_find_v1", "scopes": ["live:read"], "idempotency": "not_required"},
    {"id": "live.invoke", "uri": "ukma.live.invoke.v1", "mcp": "ukma_live_invoke_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.mount", "uri": "ukma.live.mount.v1", "mcp": "ukma_live_mount_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.unmount", "uri": "ukma.live.unmount.v1", "mcp": "ukma_live_unmount_v1", "scopes": ["live:invoke"], "idempotency": "required"},
    {"id": "live.mounts", "uri": "ukma.live.mounts.v1", "mcp": "ukma_live_mounts_v1", "scopes": ["live:read"], "idempotency": "not_required"},
    {"id": "peers.share", "uri": "ukma.peers.share.v1", "mcp": "ukma_peers_share_v1", "scopes": ["peers:share"], "idempotency": "required"},
    {"id": "peers.list", "uri": "ukma.peers.list.v1", "mcp": "ukma_peers_list_v1", "scopes": ["peers:list"], "idempotency": "not_required"},
    {"id": "peers.revoke", "uri": "ukma.peers.revoke.v1", "mcp": "ukma_peers_revoke_v1", "scopes": ["peers:revoke"], "idempotency": "required"},
    {"id": "peers.status", "uri": "ukma.peers.status.v1", "mcp": "ukma_peers_status_v1", "scopes": ["peers:status"], "idempotency": "not_required"},
    {"id": "gateway.upstream_create", "uri": "ukma.gateway.upstream_create.v1", "mcp": "ukma_gateway_upstream_create_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.upstream_list", "uri": "ukma.gateway.upstream_list.v1", "mcp": "ukma_gateway_upstream_list_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.upstream_get", "uri": "ukma.gateway.upstream_get.v1", "mcp": "ukma_gateway_upstream_get_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.upstream_update", "uri": "ukma.gateway.upstream_update.v1", "mcp": "ukma_gateway_upstream_update_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.upstream_delete", "uri": "ukma.gateway.upstream_delete.v1", "mcp": "ukma_gateway_upstream_delete_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.upstream_test", "uri": "ukma.gateway.upstream_test.v1", "mcp": "ukma_gateway_upstream_test_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.upstream_import_vlm", "uri": "ukma.gateway.upstream_import_vlm.v1", "mcp": "ukma_gateway_upstream_import_vlm_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.profile_upsert", "uri": "ukma.gateway.profile_upsert.v1", "mcp": "ukma_gateway_profile_upsert_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.profile_list", "uri": "ukma.gateway.profile_list.v1", "mcp": "ukma_gateway_profile_list_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.profile_get", "uri": "ukma.gateway.profile_get.v1", "mcp": "ukma_gateway_profile_get_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.profile_delete", "uri": "ukma.gateway.profile_delete.v1", "mcp": "ukma_gateway_profile_delete_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.overview", "uri": "ukma.gateway.overview.v1", "mcp": "ukma_gateway_overview_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.key_issue", "uri": "ukma.gateway.key_issue.v1", "mcp": "ukma_gateway_key_issue_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.key_list", "uri": "ukma.gateway.key_list.v1", "mcp": "ukma_gateway_key_list_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.key_revoke", "uri": "ukma.gateway.key_revoke.v1", "mcp": "ukma_gateway_key_revoke_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.key_capture_reset", "uri": "ukma.gateway.key_capture_reset.v1", "mcp": "ukma_gateway_key_capture_reset_v1", "scopes": ["gateway:admin"], "idempotency": "required"},
    {"id": "gateway.logs", "uri": "ukma.gateway.logs.v1", "mcp": "ukma_gateway_logs_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.data_purge", "uri": "ukma.gateway.data_purge.v1", "mcp": "ukma_gateway_data_purge_v1", "scopes": ["gateway:admin"], "idempotency": "required"},
    {"id": "oauth.client_register", "uri": "ukma.oauth.client_register.v1", "mcp": "ukma_oauth_client_register_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "oauth.client_list", "uri": "ukma.oauth.client_list.v1", "mcp": "ukma_oauth_client_list_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "oauth.authorize", "uri": "ukma.oauth.authorize.v1", "mcp": "ukma_oauth_authorize_v1", "scopes": ["memory:read"], "idempotency": "required"},
    {"id": "oauth.token", "uri": "ukma.oauth.token.v1", "mcp": "ukma_oauth_token_v1", "scopes": ["system:read"], "idempotency": "required"},
    {"id": "oauth.verify", "uri": "ukma.oauth.verify.v1", "mcp": "ukma_oauth_verify_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "skill.create", "uri": "ukma.skill.create.v1", "mcp": "ukma_skill_create_v1", "scopes": ["skill:write"], "idempotency": "required"},
    {"id": "skill.update", "uri": "ukma.skill.update.v1", "mcp": "ukma_skill_update_v1", "scopes": ["skill:write"], "idempotency": "required"},
    {"id": "skill.remove", "uri": "ukma.skill.remove.v1", "mcp": "ukma_skill_remove_v1", "scopes": ["skill:write"], "idempotency": "required"},
    {"id": "skill.list", "uri": "ukma.skill.list.v1", "mcp": "ukma_skill_list_v1", "scopes": ["skill:read"], "idempotency": "not_required"},
    {"id": "skill.read", "uri": "ukma.skill.read.v1", "mcp": "ukma_skill_read_v1", "scopes": ["skill:read"], "idempotency": "not_required"},
    {"id": "mcp_tool.register", "uri": "ukma.mcp_tool.register.v1", "mcp": "ukma_mcp_tool_register_v1", "scopes": ["mcp_tool:write"], "idempotency": "required"},
    {"id": "mcp_tool.find", "uri": "ukma.mcp_tool.find.v1", "mcp": "ukma_mcp_tool_find_v1", "scopes": ["mcp_tool:read"], "idempotency": "not_required"},
    {"id": "mcp_tool.invoke", "uri": "ukma.mcp_tool.invoke.v1", "mcp": "ukma_mcp_tool_invoke_v1", "scopes": ["mcp_tool:invoke"], "idempotency": "not_required"},
    {"id": "mcp_tool.unregister", "uri": "ukma.mcp_tool.unregister.v1", "mcp": "ukma_mcp_tool_unregister_v1", "scopes": ["mcp_tool:write"], "idempotency": "required"},
    {"id": "gateway.recall_policy_set", "uri": "ukma.gateway.recall_policy_set.v1", "mcp": "ukma_gateway_recall_policy_set_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.replay", "uri": "ukma.gateway.replay.v1", "mcp": "ukma_gateway_replay_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "gateway.save", "uri": "ukma.gateway.save.v1", "mcp": "ukma_gateway_save_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.compact", "uri": "ukma.gateway.compact.v1", "mcp": "ukma_gateway_compact_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "hooks.ingest_source", "uri": "ukma.hooks.ingest_source.v1", "mcp": "ukma_hooks_ingest_source_v1", "scopes": ["hook:write"], "idempotency": "required"},
    {"id": "code.list_file_tree", "uri": "ukma.code.list_file_tree.v1", "mcp": "ukma_code_list_file_tree_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "code.control_flow", "uri": "ukma.code.control_flow.v1", "mcp": "ukma_code_control_flow_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "namespace.read", "uri": "ukma.namespace.read.v1", "mcp": "ukma_namespace_read_v1", "scopes": ["namespace:read"], "idempotency": "not_required"},
    {"id": "gateway.new_context", "uri": "ukma.gateway.new_context.v1", "mcp": "ukma_gateway_new_context_v1", "scopes": ["gateway:write"], "idempotency": "required"},
    {"id": "gateway.context_remaining", "uri": "ukma.gateway.context_remaining.v1", "mcp": "ukma_gateway_context_remaining_v1", "scopes": ["gateway:read"], "idempotency": "not_required"},
    {"id": "system.health", "uri": "ukma.system.health.v1", "mcp": "ukma_system_health_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.daemon", "uri": "ukma.system.daemon.v1", "mcp": "ukma_system_daemon_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.unlock_index", "uri": "ukma.system.unlock_index.v1", "mcp": "ukma_system_unlock_index_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.telemetry", "uri": "ukma.system.telemetry.v1", "mcp": "ukma_system_telemetry_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.upgrade", "uri": "ukma.system.upgrade.v1", "mcp": "ukma_system_upgrade_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.uninit", "uri": "ukma.system.uninit.v1", "mcp": "ukma_system_uninit_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.update_configuration", "uri": "ukma.system.update_configuration.v1", "mcp": "ukma_system_update_configuration_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.parser_metrics", "uri": "ukma.system.parser_metrics.v1", "mcp": "ukma_system_parser_metrics_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.llm_config_get", "uri": "ukma.system.llm_config_get.v1", "mcp": "ukma_system_llm_config_get_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.llm_config_set", "uri": "ukma.system.llm_config_set.v1", "mcp": "ukma_system_llm_config_set_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.db_config_get", "uri": "ukma.system.db_config_get.v1", "mcp": "ukma_system_db_config_get_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.db_config_set", "uri": "ukma.system.db_config_set.v1", "mcp": "ukma_system_db_config_set_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "system.config_get", "uri": "ukma.system.config_get.v1", "mcp": "ukma_system_config_get_v1", "scopes": ["system:read"], "idempotency": "not_required"},
    {"id": "system.config_set", "uri": "ukma.system.config_set.v1", "mcp": "ukma_system_config_set_v1", "scopes": ["system:manage"], "idempotency": "required"},
    {"id": "hooks.prompt_inject", "uri": "ukma.hooks.prompt_inject.v1", "mcp": "ukma_hooks_prompt_inject_v1", "scopes": ["code:read"], "idempotency": "not_required"},
    {"id": "database.connect", "uri": "ukma.database.connect.v1", "mcp": "ukma_database_connect_v1", "scopes": ["database:connect"], "idempotency": "required"},
    {"id": "database.disconnect", "uri": "ukma.database.disconnect.v1", "mcp": "ukma_database_disconnect_v1", "scopes": ["database:connect"], "idempotency": "required"},
    {"id": "database.connections", "uri": "ukma.database.connections.v1", "mcp": "ukma_database_connections_v1", "scopes": ["database:read"], "idempotency": "not_required"},
    {"id": "database.profile", "uri": "ukma.database.profile.v1", "mcp": "ukma_database_profile_v1", "scopes": ["database:read"], "idempotency": "not_required"},
    {"id": "database.query", "uri": "ukma.database.query.v1", "mcp": "ukma_database_query_v1", "scopes": ["database:query"], "idempotency": "not_required"},
    {"id": "database.generate", "uri": "ukma.database.generate.v1", "mcp": "ukma_database_generate_v1", "scopes": ["database:query"], "idempotency": "not_required"},
]


def spec_for(operation_id: str) -> Optional[Dict[str, Any]]:
    for spec in OPERATIONS:
        if spec["id"] == operation_id:
            return spec
    return None


def operation_count() -> int:
    return len(OPERATIONS)


@dataclass
class CodeAnalyzeRepositoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeAnalyzeRepositoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeAnalyzeRepositoryResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetAnalysisJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetAnalysisJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetAnalysisJobResponse":
        return cls(payload=dict(data))


@dataclass
class CodeCancelAnalysisJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeCancelAnalysisJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeCancelAnalysisJobResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetSymbolRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetSymbolResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetSymbolResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindSymbolsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindSymbolsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindSymbolsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindReferencesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindReferencesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindReferencesResponse":
        return cls(payload=dict(data))


@dataclass
class CodeQueryCallersRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeQueryCallersResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeQueryCallersResponse":
        return cls(payload=dict(data))


@dataclass
class CodeQueryCalleesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeQueryCalleesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeQueryCalleesResponse":
        return cls(payload=dict(data))


@dataclass
class CodeQueryDependenciesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeQueryDependenciesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeQueryDependenciesResponse":
        return cls(payload=dict(data))


@dataclass
class CodeAnalyzeImpactRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeAnalyzeImpactResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeAnalyzeImpactResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetReadContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetReadContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetReadContextResponse":
        return cls(payload=dict(data))


@dataclass
class CodeAffectedCrossTierRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeAffectedCrossTierResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeAffectedCrossTierResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindByImportsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindByImportsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindByImportsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeDeadCodeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeDeadCodeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeDeadCodeResponse":
        return cls(payload=dict(data))


@dataclass
class CodeParameterFlowRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeParameterFlowResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeParameterFlowResponse":
        return cls(payload=dict(data))


@dataclass
class CodeChangeClassifyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeChangeClassifyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeChangeClassifyResponse":
        return cls(payload=dict(data))


@dataclass
class CodeMiningHistoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeMiningHistoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeMiningHistoryResponse":
        return cls(payload=dict(data))


@dataclass
class CodeMiningHistoryFileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeMiningHistoryFileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeMiningHistoryFileResponse":
        return cls(payload=dict(data))


@dataclass
class CodeSearchGitHistoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeSearchGitHistoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeSearchGitHistoryResponse":
        return cls(payload=dict(data))


@dataclass
class CodeBranchRescanRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeBranchRescanResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeBranchRescanResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetEditContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetEditContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetEditContextResponse":
        return cls(payload=dict(data))


@dataclass
class CodeCompareRevisionsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeCompareRevisionsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeCompareRevisionsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeInvalidateRevisionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeInvalidateRevisionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeInvalidateRevisionResponse":
        return cls(payload=dict(data))


@dataclass
class CompileCompileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CompileCompileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CompileCompileResponse":
        return cls(payload=dict(data))


@dataclass
class CompileMemoryConsolidateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CompileMemoryConsolidateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CompileMemoryConsolidateResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentIngestRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentIngestResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentIngestResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentReindexRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentReindexResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentReindexResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentSetTagsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentSetTagsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentSetTagsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentBatchSetTagsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentBatchSetTagsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentBatchSetTagsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentSetAttrsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentSetAttrsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentSetAttrsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentGetIngestJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentGetIngestJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentGetIngestJobResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentCancelIngestJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentCancelIngestJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentCancelIngestJobResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentGetDocumentRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentGetDocumentResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentGetDocumentResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentParsePreviewRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentParsePreviewResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentParsePreviewResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentSearchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentSearchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentSearchResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentExtractRequirementsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentExtractRequirementsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentExtractRequirementsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentExtractRelationsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentExtractRelationsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentExtractRelationsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentReviewRequirementRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentReviewRequirementResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentReviewRequirementResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentListRequirementsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentListRequirementsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentListRequirementsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentVerifyConsistencyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentVerifyConsistencyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentVerifyConsistencyResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentCompareRevisionsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentCompareRevisionsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentCompareRevisionsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentInvalidateRevisionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentInvalidateRevisionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentInvalidateRevisionResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentGetSourceSpanRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentGetSourceSpanResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentGetSourceSpanResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentDescribeMediaRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentDescribeMediaResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentDescribeMediaResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryOpenAgentScopeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryOpenAgentScopeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryOpenAgentScopeResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryCloseAgentScopeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryCloseAgentScopeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryCloseAgentScopeResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPutWorkingBlockRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPutWorkingBlockResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPutWorkingBlockResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryListWorkingBlocksRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryListWorkingBlocksResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryListWorkingBlocksResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRemoveWorkingBlockRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRemoveWorkingBlockResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRemoveWorkingBlockResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryStoreEpisodeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryStoreEpisodeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryStoreEpisodeResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySearchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySearchResponse:
    items: Optional[List[Any]] = None
    next_cursor: Optional[str] = None
    query_plan: Optional[Dict[str, Any]] = None
    query_results: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySearchResponse":
        return cls(
            items=data.get("items"),
            next_cursor=data.get("next_cursor"),
            query_plan=data.get("query_plan"),
            query_results=data.get("query_results"),
        )


@dataclass
class MemoryRetrieveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRetrieveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRetrieveResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryUpdateRevisionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryUpdateRevisionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryUpdateRevisionResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryProposeFactRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryProposeFactResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryProposeFactResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryCodeLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryCodeLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryCodeLinkResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryCodeUnlinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryCodeUnlinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryCodeUnlinkResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryValiditySetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryValiditySetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryValiditySetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRecallPolicySetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRecallPolicySetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRecallPolicySetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryMergeGateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryMergeGateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryMergeGateResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRememberRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRememberResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRememberResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySessionAutoCommitPolicySetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionAutoCommitPolicySetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionAutoCommitPolicySetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryVerifyFactRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryVerifyFactResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryVerifyFactResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryFindConflictsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryFindConflictsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryFindConflictsResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryFoldRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryFoldResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryFoldResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPageOutRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPageOutResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPageOutResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPageInRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPageInResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPageInResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryBeginReconsolidationRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryBeginReconsolidationResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryBeginReconsolidationResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryCommitReconsolidationRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryCommitReconsolidationResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryCommitReconsolidationResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryConsolidateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryConsolidateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryConsolidateResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryGetConsolidationJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryGetConsolidationJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryGetConsolidationJobResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRegisterProcedureCandidateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRegisterProcedureCandidateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRegisterProcedureCandidateResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryReviewProcedureRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryReviewProcedureResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryReviewProcedureResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRecordProcedureOutcomeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRecordProcedureOutcomeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRecordProcedureOutcomeResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryForgetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryForgetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryForgetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryEvaluateEvictionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryEvaluateEvictionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryEvaluateEvictionResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryGetBudgetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryGetBudgetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryGetBudgetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryChatRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryChatResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryChatResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityProposeLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityProposeLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityProposeLinkResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityValidateLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityValidateLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityValidateLinkResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityAcceptLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityAcceptLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityAcceptLinkResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityRevokeLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityRevokeLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityRevokeLinkResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityGetLinkRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityGetLinkResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityGetLinkResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityListLinksRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityListLinksResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityListLinksResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityQueryCoverageRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityQueryCoverageResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityQueryCoverageResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityAnalyzeChangeImpactRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityAnalyzeChangeImpactResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityAnalyzeChangeImpactResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityFindDesignGapsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityFindDesignGapsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityFindDesignGapsResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityCompareRevisionsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityCompareRevisionsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityCompareRevisionsResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityExplainWithEvidenceRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityExplainWithEvidenceResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityExplainWithEvidenceResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityRevalidateStaleRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityRevalidateStaleResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityRevalidateStaleResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityGetRevalidationJobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityGetRevalidationJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityGetRevalidationJobResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityRevalidationPolicySetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityRevalidationPolicySetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityRevalidationPolicySetResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityDerivationRecordRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityDerivationRecordResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityDerivationRecordResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityDerivationGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityDerivationGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityDerivationGetResponse":
        return cls(payload=dict(data))


@dataclass
class TraceabilityDesignVerifyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class TraceabilityDesignVerifyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "TraceabilityDesignVerifyResponse":
        return cls(payload=dict(data))


@dataclass
class SystemCapabilitiesRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemCapabilitiesResponse:
    api_major: Optional[Any] = None
    operations_count: Optional[int] = None
    limits: Optional[Any] = None
    adapters: Optional[List[Any]] = None
    language: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemCapabilitiesResponse":
        return cls(
            api_major=data.get("api_major"),
            operations_count=data.get("operations_count"),
            limits=data.get("limits"),
            adapters=data.get("adapters"),
            language=data.get("language"),
        )


@dataclass
class SystemGetOperationRequest:
    operation_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "operation_id": self.operation_id,
        }


@dataclass
class SystemGetOperationResponse:
    operation_id: Optional[str] = None
    api_major: Optional[Any] = None
    domain: Optional[Any] = None
    request_schema: Optional[str] = None
    response_schema: Optional[str] = None
    required_scopes: Optional[List[Any]] = None
    idempotency: Optional[Any] = None
    concurrency: Optional[Any] = None
    consistency_modes: Optional[List[Any]] = None
    error_codes: Optional[List[Any]] = None
    events: Optional[List[Any]] = None
    tests: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGetOperationResponse":
        return cls(
            operation_id=data.get("operation_id"),
            api_major=data.get("api_major"),
            domain=data.get("domain"),
            request_schema=data.get("request_schema"),
            response_schema=data.get("response_schema"),
            required_scopes=data.get("required_scopes"),
            idempotency=data.get("idempotency"),
            concurrency=data.get("concurrency"),
            consistency_modes=data.get("consistency_modes"),
            error_codes=data.get("error_codes"),
            events=data.get("events"),
            tests=data.get("tests"),
        )


@dataclass
class SystemGetJobRequest:
    job_id: Any
    def to_input(self) -> Dict[str, Any]:
        return {
            "job_id": self.job_id,
        }


@dataclass
class SystemGetJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGetJobResponse":
        return cls(payload=dict(data))


@dataclass
class SystemCancelJobRequest:
    job_id: Any
    reason: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "job_id": self.job_id,
            "reason": self.reason,
        }


@dataclass
class SystemCancelJobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemCancelJobResponse":
        return cls(payload=dict(data))


@dataclass
class SystemReindexRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SystemReindexResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemReindexResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetAiContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetAiContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetAiContextResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetCuratedContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetCuratedContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetCuratedContextResponse":
        return cls(payload=dict(data))


@dataclass
class CodeAnalyzeComplexityRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeAnalyzeComplexityResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeAnalyzeComplexityResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindCircularDepsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindCircularDepsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindCircularDepsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindHotPathsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindHotPathsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindHotPathsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindDeadImportsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindDeadImportsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindDeadImportsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetModuleSummaryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetModuleSummaryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetModuleSummaryResponse":
        return cls(payload=dict(data))


@dataclass
class CodeSearchByPatternRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeSearchByPatternResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeSearchByPatternResponse":
        return cls(payload=dict(data))


@dataclass
class CodeSearchByErrorRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeSearchByErrorResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeSearchByErrorResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindBySignatureRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindBySignatureResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindBySignatureResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindEntryPointsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindEntryPointsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindEntryPointsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindRelatedTestsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindRelatedTestsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindRelatedTestsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeIndexFilesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeIndexFilesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeIndexFilesResponse":
        return cls(payload=dict(data))


@dataclass
class CodeParseFileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeParseFileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeParseFileResponse":
        return cls(payload=dict(data))


@dataclass
class CodePrContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodePrContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodePrContextResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentListDocSourcesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentListDocSourcesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentListDocSourcesResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentGenerateArchitectureDocRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentGenerateArchitectureDocResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentGenerateArchitectureDocResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentDesignGapsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentDesignGapsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentDesignGapsResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentVerifyDesignRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentVerifyDesignResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentVerifyDesignResponse":
        return cls(payload=dict(data))


@dataclass
class ProAnalyzeCouplingRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProAnalyzeCouplingResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProAnalyzeCouplingResponse":
        return cls(payload=dict(data))


@dataclass
class ProFindUnusedCodeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProFindUnusedCodeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProFindUnusedCodeResponse":
        return cls(payload=dict(data))


@dataclass
class ProFindDuplicatesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProFindDuplicatesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProFindDuplicatesResponse":
        return cls(payload=dict(data))


@dataclass
class ProFindSimilarRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProFindSimilarResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProFindSimilarResponse":
        return cls(payload=dict(data))


@dataclass
class ProClusterSymbolsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProClusterSymbolsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProClusterSymbolsResponse":
        return cls(payload=dict(data))


@dataclass
class ProCompareSymbolsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProCompareSymbolsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProCompareSymbolsResponse":
        return cls(payload=dict(data))


@dataclass
class ProCrossProjectSearchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProCrossProjectSearchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProCrossProjectSearchResponse":
        return cls(payload=dict(data))


@dataclass
class ProMineGitHistoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProMineGitHistoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProMineGitHistoryResponse":
        return cls(payload=dict(data))


@dataclass
class ProMineGitHistoryForFileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProMineGitHistoryForFileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProMineGitHistoryForFileResponse":
        return cls(payload=dict(data))


@dataclass
class ProSearchGitHistoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSearchGitHistoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSearchGitHistoryResponse":
        return cls(payload=dict(data))


@dataclass
class ProScanSecurityRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProScanSecurityResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProScanSecurityResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityControlFlowRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityControlFlowResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityControlFlowResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityTraceDataFlowRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityTraceDataFlowResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityTraceDataFlowResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityGenerateSbomRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityGenerateSbomResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityGenerateSbomResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityAuditDepsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityAuditDepsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityAuditDepsResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckUncheckedReturnsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckUncheckedReturnsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckUncheckedReturnsResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckResourceLeaksRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckResourceLeaksResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckResourceLeaksResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckMisconfigRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckMisconfigResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckMisconfigResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckInputValidationRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckInputValidationResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckInputValidationResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckErrorExposureRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckErrorExposureResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckErrorExposureResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityScanIacRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityScanIacResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityScanIacResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckLicensesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckLicensesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckLicensesResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckSecretsEntropyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckSecretsEntropyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckSecretsEntropyResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityDetectInjectionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityDetectInjectionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityDetectInjectionResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckSearchPathRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckSearchPathResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckSearchPathResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckCryptoRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckCryptoResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckCryptoResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckDefaultCryptoRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckDefaultCryptoResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckDefaultCryptoResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckEncodingMismatchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckEncodingMismatchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckEncodingMismatchResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckJwtCompletenessRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckJwtCompletenessResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckJwtCompletenessResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckTrustAnchorSourceRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckTrustAnchorSourceResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckTrustAnchorSourceResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityExportSarifRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityExportSarifResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityExportSarifResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityOrchestratedScanRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityOrchestratedScanResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityOrchestratedScanResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCodeqlWarmupRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCodeqlWarmupResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCodeqlWarmupResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckIntegerOverflowRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckIntegerOverflowResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckIntegerOverflowResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckNullDerefRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckNullDerefResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckNullDerefResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckSsrfRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckSsrfResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckSsrfResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckIdorRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckIdorResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckIdorResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckFailOpenVerifyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckFailOpenVerifyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckFailOpenVerifyResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckFdPathAsymmetryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckFdPathAsymmetryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckFdPathAsymmetryResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckPathJoinAbsoluteRhsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckPathJoinAbsoluteRhsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckPathJoinAbsoluteRhsResponse":
        return cls(payload=dict(data))


@dataclass
class ProSecurityCheckRestHandlerMissingAuthRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class ProSecurityCheckRestHandlerMissingAuthResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "ProSecurityCheckRestHandlerMissingAuthResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindImplementorsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindImplementorsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindImplementorsResponse":
        return cls(payload=dict(data))


@dataclass
class CodeTraverseRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeTraverseResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeTraverseResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGetDetailedSymbolRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGetDetailedSymbolResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGetDetailedSymbolResponse":
        return cls(payload=dict(data))


@dataclass
class CodeIndexDirectoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeIndexDirectoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeIndexDirectoryResponse":
        return cls(payload=dict(data))


@dataclass
class CodeExportGraphRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeExportGraphResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeExportGraphResponse":
        return cls(payload=dict(data))


@dataclass
class CodeFindImportersRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeFindImportersResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeFindImportersResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentRemoveSourceRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentRemoveSourceResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentRemoveSourceResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryContextResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryListResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryStatsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryStatsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryStatsResponse":
        return cls(payload=dict(data))


@dataclass
class SystemMetricsRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemMetricsResponse:
    total_success: Optional[int] = None
    total_failure: Optional[int] = None
    per_operation: Optional[List[Any]] = None
    classes: Optional[List[Any]] = None
    durations: Optional[List[Any]] = None
    memory_health: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemMetricsResponse":
        return cls(
            total_success=data.get("total_success"),
            total_failure=data.get("total_failure"),
            per_operation=data.get("per_operation"),
            classes=data.get("classes"),
            durations=data.get("durations"),
            memory_health=data.get("memory_health"),
        )


@dataclass
class SystemStorageStatusRequest:
    target: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "target": self.target,
        }


@dataclass
class SystemStorageStatusResponse:
    profile: Optional[str] = None
    durable: Optional[bool] = None
    encryption: Optional[Any] = None
    adapters: Optional[List[Any]] = None
    warnings: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemStorageStatusResponse":
        return cls(
            profile=data.get("profile"),
            durable=data.get("durable"),
            encryption=data.get("encryption"),
            adapters=data.get("adapters"),
            warnings=data.get("warnings"),
        )


@dataclass
class MemorySessionAppendRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionAppendResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionAppendResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySessionGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionGetResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySessionListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionListResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySessionCommitRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionCommitResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionCommitResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySessionDeleteRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySessionDeleteResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySessionDeleteResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryExtractRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryExtractResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryExtractResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryReviewExtractionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryReviewExtractionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryReviewExtractionResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryDiffRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryDiffResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryDiffResponse":
        return cls(payload=dict(data))


@dataclass
class SystemListJobsRequest:
    kind: Optional[str] = None
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "kind": self.kind,
            "limit": self.limit,
        }


@dataclass
class SystemListJobsResponse:
    jobs: Optional[List[Any]] = None
    total: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemListJobsResponse":
        return cls(
            jobs=data.get("jobs"),
            total=data.get("total"),
        )


@dataclass
class SystemRunJobRequest:
    kind: str
    idempotency_key: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "kind": self.kind,
            "idempotency_key": self.idempotency_key,
        }


@dataclass
class SystemRunJobResponse:
    job_id: Optional[str] = None
    kind: Optional[str] = None
    status: Optional[Any] = None
    summary: Optional[str] = None
    touched: Optional[int] = None
    checkpoint: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemRunJobResponse":
        return cls(
            job_id=data.get("job_id"),
            kind=data.get("kind"),
            status=data.get("status"),
            summary=data.get("summary"),
            touched=data.get("touched"),
            checkpoint=data.get("checkpoint"),
        )


@dataclass
class SystemRunToolRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SystemRunToolResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemRunToolResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRefreshSummaryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRefreshSummaryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRefreshSummaryResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryUserSignalRecordRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryUserSignalRecordResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryUserSignalRecordResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPrivacyUpsertRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPrivacyUpsertResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPrivacyUpsertResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPrivacyGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPrivacyGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPrivacyGetResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPrivacyActivateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPrivacyActivateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPrivacyActivateResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryPrivacyScanRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryPrivacyScanResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryPrivacyScanResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryCompileContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryCompileContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryCompileContextResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillRegisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillRegisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillRegisterResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillListResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillGetResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillFindRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillFindResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillFindResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillValidateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillValidateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillValidateResponse":
        return cls(payload=dict(data))


@dataclass
class MemorySkillAuditRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemorySkillAuditResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemorySkillAuditResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRuleCompileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRuleCompileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRuleCompileResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryRuleSearchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryRuleSearchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryRuleSearchResponse":
        return cls(payload=dict(data))


@dataclass
class SystemNamespaceLsRequest:
    uri: str
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "uri": self.uri,
            "limit": self.limit,
        }


@dataclass
class SystemNamespaceLsResponse:
    uri: Optional[str] = None
    children: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemNamespaceLsResponse":
        return cls(
            uri=data.get("uri"),
            children=data.get("children"),
        )


@dataclass
class SystemNamespaceTreeRequest:
    uri: str
    depth: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "uri": self.uri,
            "depth": self.depth,
        }


@dataclass
class SystemNamespaceTreeResponse:
    uri: Optional[str] = None
    entries: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemNamespaceTreeResponse":
        return cls(
            uri=data.get("uri"),
            entries=data.get("entries"),
        )


@dataclass
class SystemNamespaceStatRequest:
    uri: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "uri": self.uri,
        }


@dataclass
class SystemNamespaceStatResponse:
    uri: Optional[str] = None
    kind: Optional[str] = None
    exists: Optional[bool] = None
    record_kind: Optional[str] = None
    etag: Optional[str] = None
    token_count: Optional[int] = None
    abstract: Optional[str] = None
    freshness: Optional[Dict[str, Any]] = None
    state: Optional[str] = None
    turn_count: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemNamespaceStatResponse":
        return cls(
            uri=data.get("uri"),
            kind=data.get("kind"),
            exists=data.get("exists"),
            record_kind=data.get("record_kind"),
            etag=data.get("etag"),
            token_count=data.get("token_count"),
            abstract=data.get("abstract"),
            freshness=data.get("freshness"),
            state=data.get("state"),
            turn_count=data.get("turn_count"),
        )


@dataclass
class SystemNamespaceGrepRequest:
    uri: str
    pattern: str
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "uri": self.uri,
            "pattern": self.pattern,
            "limit": self.limit,
        }


@dataclass
class SystemNamespaceGrepResponse:
    uri: Optional[str] = None
    matches: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemNamespaceGrepResponse":
        return cls(
            uri=data.get("uri"),
            matches=data.get("matches"),
        )


@dataclass
class SystemAccountCreateRequest:
    account_id: str
    tenant_id: str
    name: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "tenant_id": self.tenant_id,
            "name": self.name,
        }


@dataclass
class SystemAccountCreateResponse:
    account_id: Optional[str] = None
    tenant_id: Optional[str] = None
    created: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemAccountCreateResponse":
        return cls(
            account_id=data.get("account_id"),
            tenant_id=data.get("tenant_id"),
            created=data.get("created"),
        )


@dataclass
class SystemAccountListRequest:
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "limit": self.limit,
        }


@dataclass
class SystemAccountListResponse:
    accounts: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemAccountListResponse":
        return cls(
            accounts=data.get("accounts"),
        )


@dataclass
class SystemUserCreateRequest:
    account_id: str
    user_id: str
    name: str
    role: Any
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "user_id": self.user_id,
            "name": self.name,
            "role": self.role,
        }


@dataclass
class SystemUserCreateResponse:
    user_id: Optional[str] = None
    account_id: Optional[str] = None
    role: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUserCreateResponse":
        return cls(
            user_id=data.get("user_id"),
            account_id=data.get("account_id"),
            role=data.get("role"),
        )


@dataclass
class SystemUserListRequest:
    account_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
        }


@dataclass
class SystemUserListResponse:
    users: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUserListResponse":
        return cls(
            users=data.get("users"),
        )


@dataclass
class SystemAclGrantRequest:
    account_id: str
    grant_id: str
    prefix: str
    actions: List[Any]
    group: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "grant_id": self.grant_id,
            "prefix": self.prefix,
            "actions": self.actions,
            "group": self.group,
        }


@dataclass
class SystemAclGrantResponse:
    grant_id: Optional[str] = None
    prefix: Optional[str] = None
    actions: Optional[List[Any]] = None
    group: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemAclGrantResponse":
        return cls(
            grant_id=data.get("grant_id"),
            prefix=data.get("prefix"),
            actions=data.get("actions"),
            group=data.get("group"),
        )


@dataclass
class SystemAclRevokeRequest:
    grant_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "grant_id": self.grant_id,
        }


@dataclass
class SystemAclRevokeResponse:
    grant_id: Optional[str] = None
    revoked: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemAclRevokeResponse":
        return cls(
            grant_id=data.get("grant_id"),
            revoked=data.get("revoked"),
        )


@dataclass
class SystemGroupCreateRequest:
    account_id: str
    group_id: str
    name: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "group_id": self.group_id,
            "name": self.name,
        }


@dataclass
class SystemGroupCreateResponse:
    group_id: Optional[str] = None
    account_id: Optional[str] = None
    name: Optional[str] = None
    member_count: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGroupCreateResponse":
        return cls(
            group_id=data.get("group_id"),
            account_id=data.get("account_id"),
            name=data.get("name"),
            member_count=data.get("member_count"),
        )


@dataclass
class SystemGroupListRequest:
    account_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
        }


@dataclass
class SystemGroupListResponse:
    groups: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGroupListResponse":
        return cls(
            groups=data.get("groups"),
        )


@dataclass
class SystemGroupDeleteRequest:
    group_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "group_id": self.group_id,
        }


@dataclass
class SystemGroupDeleteResponse:
    group_id: Optional[str] = None
    deleted: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGroupDeleteResponse":
        return cls(
            group_id=data.get("group_id"),
            deleted=data.get("deleted"),
        )


@dataclass
class SystemGroupMembersRequest:
    group_id: str
    action: Any
    user_id: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "group_id": self.group_id,
            "action": self.action,
            "user_id": self.user_id,
        }


@dataclass
class SystemGroupMembersResponse:
    group_id: Optional[str] = None
    members: Optional[List[Any]] = None
    user_id: Optional[str] = None
    member_count: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemGroupMembersResponse":
        return cls(
            group_id=data.get("group_id"),
            members=data.get("members"),
            user_id=data.get("user_id"),
            member_count=data.get("member_count"),
        )


@dataclass
class SystemTemplateListRequest:
    account_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
        }


@dataclass
class SystemTemplateListResponse:
    templates: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemTemplateListResponse":
        return cls(
            templates=data.get("templates"),
        )


@dataclass
class SystemTemplateGetRequest:
    account_id: str
    kind: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "kind": self.kind,
        }


@dataclass
class SystemTemplateGetResponse:
    kind: Optional[str] = None
    default: Optional[Dict[str, Any]] = None
    effective: Optional[Dict[str, Any]] = None
    source: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemTemplateGetResponse":
        return cls(
            kind=data.get("kind"),
            default=data.get("default"),
            effective=data.get("effective"),
            source=data.get("source"),
        )


@dataclass
class SystemTemplatePublishRequest:
    account_id: str
    kind: str
    template: Dict[str, Any]
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "kind": self.kind,
            "template": self.template,
        }


@dataclass
class SystemTemplatePublishResponse:
    account_id: Optional[str] = None
    kind: Optional[str] = None
    source: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemTemplatePublishResponse":
        return cls(
            account_id=data.get("account_id"),
            kind=data.get("kind"),
            source=data.get("source"),
        )


@dataclass
class SystemTemplateDeleteRequest:
    account_id: str
    kind: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "kind": self.kind,
        }


@dataclass
class SystemTemplateDeleteResponse:
    account_id: Optional[str] = None
    kind: Optional[str] = None
    source: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemTemplateDeleteResponse":
        return cls(
            account_id=data.get("account_id"),
            kind=data.get("kind"),
            source=data.get("source"),
        )


@dataclass
class SystemUserFreezeRequest:
    account_id: str
    user_id: str
    action: Any
    def to_input(self) -> Dict[str, Any]:
        return {
            "account_id": self.account_id,
            "user_id": self.user_id,
            "action": self.action,
        }


@dataclass
class SystemUserFreezeResponse:
    account_id: Optional[str] = None
    user_id: Optional[str] = None
    state: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUserFreezeResponse":
        return cls(
            account_id=data.get("account_id"),
            user_id=data.get("user_id"),
            state=data.get("state"),
        )


@dataclass
class SystemKeyIssueRequest:
    user_id: str
    key_id: str
    scopes: List[Any]
    def to_input(self) -> Dict[str, Any]:
        return {
            "user_id": self.user_id,
            "key_id": self.key_id,
            "scopes": self.scopes,
        }


@dataclass
class SystemKeyIssueResponse:
    key_id: Optional[str] = None
    user_id: Optional[str] = None
    api_key: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemKeyIssueResponse":
        return cls(
            key_id=data.get("key_id"),
            user_id=data.get("user_id"),
            api_key=data.get("api_key"),
        )


@dataclass
class SystemKeyRevokeRequest:
    key_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "key_id": self.key_id,
        }


@dataclass
class SystemKeyRevokeResponse:
    key_id: Optional[str] = None
    revoked: Optional[bool] = None
    revoked_at: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemKeyRevokeResponse":
        return cls(
            key_id=data.get("key_id"),
            revoked=data.get("revoked"),
            revoked_at=data.get("revoked_at"),
        )


@dataclass
class SystemPackExportRequest:
    kind: Optional[Any] = None
    pack_id: Optional[Any] = None
    encrypt: Optional[bool] = None
    include_derived: Optional[bool] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "kind": self.kind,
            "pack_id": self.pack_id,
            "encrypt": self.encrypt,
            "include_derived": self.include_derived,
        }


@dataclass
class SystemPackExportResponse:
    pack_id: Optional[Any] = None
    kind: Optional[Any] = None
    spec_version: Optional[str] = None
    entries: Optional[int] = None
    counts: Optional[Dict[str, Any]] = None
    digest: Optional[str] = None
    bytes: Optional[int] = None
    encrypted: Optional[bool] = None
    key_id: Optional[str] = None
    revision: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemPackExportResponse":
        return cls(
            pack_id=data.get("pack_id"),
            kind=data.get("kind"),
            spec_version=data.get("spec_version"),
            entries=data.get("entries"),
            counts=data.get("counts"),
            digest=data.get("digest"),
            bytes=data.get("bytes"),
            encrypted=data.get("encrypted"),
            key_id=data.get("key_id"),
            revision=data.get("revision"),
        )


@dataclass
class SystemPackImportRequest:
    pack_id: Any
    conflict: Optional[Any] = None
    resume_after: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "pack_id": self.pack_id,
            "conflict": self.conflict,
            "resume_after": self.resume_after,
        }


@dataclass
class SystemPackImportResponse:
    pack_id: Optional[Any] = None
    verified: Optional[bool] = None
    applied: Optional[int] = None
    skipped: Optional[int] = None
    overwritten: Optional[int] = None
    renamed: Optional[int] = None
    remaining: Optional[int] = None
    cursor: Optional[str] = None
    revision: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemPackImportResponse":
        return cls(
            pack_id=data.get("pack_id"),
            verified=data.get("verified"),
            applied=data.get("applied"),
            skipped=data.get("skipped"),
            overwritten=data.get("overwritten"),
            renamed=data.get("renamed"),
            remaining=data.get("remaining"),
            cursor=data.get("cursor"),
            revision=data.get("revision"),
        )


@dataclass
class SystemSnapshotCommitRequest:
    changes: List[Any]
    compact: List[Any]
    def to_input(self) -> Dict[str, Any]:
        return {
            "changes": self.changes,
            "compact": self.compact,
        }


@dataclass
class SystemSnapshotCommitResponse:
    manifest: Optional[Dict[str, Any]] = None
    created: Optional[bool] = None
    applied: Optional[int] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotCommitResponse":
        return cls(
            manifest=data.get("manifest"),
            created=data.get("created"),
            applied=data.get("applied"),
        )


@dataclass
class SystemSnapshotDiffRequest:
    base_manifest: str
    target_manifest: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "base_manifest": self.base_manifest,
            "target_manifest": self.target_manifest,
        }


@dataclass
class SystemSnapshotDiffResponse:
    added: Optional[List[Any]] = None
    changed: Optional[List[Any]] = None
    removed: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotDiffResponse":
        return cls(
            added=data.get("added"),
            changed=data.get("changed"),
            removed=data.get("removed"),
        )


@dataclass
class SystemSnapshotRestoreRequest:
    snapshot_id: str
    def to_input(self) -> Dict[str, Any]:
        return {
            "snapshot_id": self.snapshot_id,
        }


@dataclass
class SystemSnapshotRestoreResponse:
    outcome: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotRestoreResponse":
        return cls(
            outcome=data.get("outcome"),
        )


@dataclass
class SystemSnapshotIgnoreRulesRequest:
    action: Any
    patterns: List[Any]
    def to_input(self) -> Dict[str, Any]:
        return {
            "action": self.action,
            "patterns": self.patterns,
        }


@dataclass
class SystemSnapshotIgnoreRulesResponse:
    patterns: Optional[List[Any]] = None
    version: Optional[int] = None
    bumped: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotIgnoreRulesResponse":
        return cls(
            patterns=data.get("patterns"),
            version=data.get("version"),
            bumped=data.get("bumped"),
        )


@dataclass
class SystemSnapshotLogRequest:
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "limit": self.limit,
        }


@dataclass
class SystemSnapshotLogResponse:
    entries: Optional[List[Any]] = None
    total: Optional[int] = None
    has_more: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotLogResponse":
        return cls(
            entries=data.get("entries"),
            total=data.get("total"),
            has_more=data.get("has_more"),
        )


@dataclass
class SystemSnapshotVersionsRequest:
    uri: str
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "uri": self.uri,
            "limit": self.limit,
        }


@dataclass
class SystemSnapshotVersionsResponse:
    uri: Optional[str] = None
    entries: Optional[List[Any]] = None
    total: Optional[int] = None
    has_more: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotVersionsResponse":
        return cls(
            uri=data.get("uri"),
            entries=data.get("entries"),
            total=data.get("total"),
            has_more=data.get("has_more"),
        )


@dataclass
class SystemSnapshotShowRequest:
    snapshot_id: str
    uri: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "snapshot_id": self.snapshot_id,
            "uri": self.uri,
        }


@dataclass
class SystemSnapshotShowResponse:
    manifest: Optional[Dict[str, Any]] = None
    uri_status: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotShowResponse":
        return cls(
            manifest=data.get("manifest"),
            uri_status=data.get("uri_status"),
        )


@dataclass
class SystemSnapshotDiffPathsRequest:
    base_manifest: str
    target_manifest: str
    offset: Optional[int] = None
    limit: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "base_manifest": self.base_manifest,
            "target_manifest": self.target_manifest,
            "offset": self.offset,
            "limit": self.limit,
        }


@dataclass
class SystemSnapshotDiffPathsResponse:
    entries: Optional[List[Any]] = None
    offset: Optional[int] = None
    limit: Optional[int] = None
    total: Optional[int] = None
    has_more: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemSnapshotDiffPathsResponse":
        return cls(
            entries=data.get("entries"),
            offset=data.get("offset"),
            limit=data.get("limit"),
            total=data.get("total"),
            has_more=data.get("has_more"),
        )


@dataclass
class CodeListRoutesRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeListRoutesResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeListRoutesResponse":
        return cls(payload=dict(data))


@dataclass
class CodeGraphStatusRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeGraphStatusResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeGraphStatusResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentWatchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentWatchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentWatchResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentUnwatchRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentUnwatchResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentUnwatchResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentDownloadRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentDownloadResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentDownloadResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentWatchListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentWatchListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentWatchListResponse":
        return cls(payload=dict(data))


@dataclass
class DocumentLayersRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DocumentLayersResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DocumentLayersResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryImportHistoryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryImportHistoryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryImportHistoryResponse":
        return cls(payload=dict(data))


@dataclass
class MemoryLayersRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class MemoryLayersResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "MemoryLayersResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceWriteRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceWriteResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceWriteResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceEditRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceEditResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceEditResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceAclGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceAclGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceAclGetResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceAclSetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceAclSetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceAclSetResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceRenderPathVarsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceRenderPathVarsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceRenderPathVarsResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceGlobRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceGlobResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceGlobResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceAbstractGenerateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceAbstractGenerateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceAbstractGenerateResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceAbstractStatusRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceAbstractStatusResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceAbstractStatusResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceBootstrapInjectRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceBootstrapInjectResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceBootstrapInjectResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceMoveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceMoveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceMoveResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceRemoveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceRemoveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceRemoveResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceCopyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceCopyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceCopyResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceMkdirRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceMkdirResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceMkdirResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceSetAttrsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceSetAttrsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceSetAttrsResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceGetAttrsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceGetAttrsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceGetAttrsResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceResolveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceResolveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceResolveResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceClassifyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceClassifyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceClassifyResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceRelativeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceRelativeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceRelativeResponse":
        return cls(payload=dict(data))


@dataclass
class KanbanBoardCreateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class KanbanBoardCreateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "KanbanBoardCreateResponse":
        return cls(payload=dict(data))


@dataclass
class KanbanBoardListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class KanbanBoardListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "KanbanBoardListResponse":
        return cls(payload=dict(data))


@dataclass
class KanbanCardCreateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class KanbanCardCreateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "KanbanCardCreateResponse":
        return cls(payload=dict(data))


@dataclass
class KanbanCardGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class KanbanCardGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "KanbanCardGetResponse":
        return cls(payload=dict(data))


@dataclass
class KanbanCardTransitionRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class KanbanCardTransitionResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "KanbanCardTransitionResponse":
        return cls(payload=dict(data))


@dataclass
class LiveRegisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveRegisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveRegisterResponse":
        return cls(payload=dict(data))


@dataclass
class LiveUnregisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveUnregisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveUnregisterResponse":
        return cls(payload=dict(data))


@dataclass
class LiveListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveListResponse":
        return cls(payload=dict(data))


@dataclass
class LiveStatusRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveStatusResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveStatusResponse":
        return cls(payload=dict(data))


@dataclass
class LiveSyncRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveSyncResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveSyncResponse":
        return cls(payload=dict(data))


@dataclass
class LiveFindRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveFindResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveFindResponse":
        return cls(payload=dict(data))


@dataclass
class LiveInvokeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveInvokeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveInvokeResponse":
        return cls(payload=dict(data))


@dataclass
class LiveMountRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveMountResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveMountResponse":
        return cls(payload=dict(data))


@dataclass
class LiveUnmountRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveUnmountResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveUnmountResponse":
        return cls(payload=dict(data))


@dataclass
class LiveMountsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class LiveMountsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "LiveMountsResponse":
        return cls(payload=dict(data))


@dataclass
class PeersShareRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class PeersShareResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "PeersShareResponse":
        return cls(payload=dict(data))


@dataclass
class PeersListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class PeersListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "PeersListResponse":
        return cls(payload=dict(data))


@dataclass
class PeersRevokeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class PeersRevokeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "PeersRevokeResponse":
        return cls(payload=dict(data))


@dataclass
class PeersStatusRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class PeersStatusResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "PeersStatusResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamCreateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamCreateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamCreateResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamListResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamGetResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamUpdateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamUpdateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamUpdateResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamDeleteRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamDeleteResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamDeleteResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamTestRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamTestResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamTestResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayUpstreamImportVlmRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayUpstreamImportVlmResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayUpstreamImportVlmResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayProfileUpsertRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayProfileUpsertResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayProfileUpsertResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayProfileListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayProfileListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayProfileListResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayProfileGetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayProfileGetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayProfileGetResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayProfileDeleteRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayProfileDeleteResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayProfileDeleteResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayOverviewRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayOverviewResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayOverviewResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayKeyIssueRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayKeyIssueResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayKeyIssueResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayKeyListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayKeyListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayKeyListResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayKeyRevokeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayKeyRevokeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayKeyRevokeResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayKeyCaptureResetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayKeyCaptureResetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayKeyCaptureResetResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayLogsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayLogsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayLogsResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayDataPurgeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayDataPurgeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayDataPurgeResponse":
        return cls(payload=dict(data))


@dataclass
class OauthClientRegisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class OauthClientRegisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "OauthClientRegisterResponse":
        return cls(payload=dict(data))


@dataclass
class OauthClientListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class OauthClientListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "OauthClientListResponse":
        return cls(payload=dict(data))


@dataclass
class OauthAuthorizeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class OauthAuthorizeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "OauthAuthorizeResponse":
        return cls(payload=dict(data))


@dataclass
class OauthTokenRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class OauthTokenResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "OauthTokenResponse":
        return cls(payload=dict(data))


@dataclass
class OauthVerifyRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class OauthVerifyResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "OauthVerifyResponse":
        return cls(payload=dict(data))


@dataclass
class SkillCreateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SkillCreateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SkillCreateResponse":
        return cls(payload=dict(data))


@dataclass
class SkillUpdateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SkillUpdateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SkillUpdateResponse":
        return cls(payload=dict(data))


@dataclass
class SkillRemoveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SkillRemoveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SkillRemoveResponse":
        return cls(payload=dict(data))


@dataclass
class SkillListRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SkillListResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SkillListResponse":
        return cls(payload=dict(data))


@dataclass
class SkillReadRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class SkillReadResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SkillReadResponse":
        return cls(payload=dict(data))


@dataclass
class McpToolRegisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class McpToolRegisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "McpToolRegisterResponse":
        return cls(payload=dict(data))


@dataclass
class McpToolFindRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class McpToolFindResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "McpToolFindResponse":
        return cls(payload=dict(data))


@dataclass
class McpToolInvokeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class McpToolInvokeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "McpToolInvokeResponse":
        return cls(payload=dict(data))


@dataclass
class McpToolUnregisterRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class McpToolUnregisterResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "McpToolUnregisterResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayRecallPolicySetRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayRecallPolicySetResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayRecallPolicySetResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayReplayRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayReplayResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayReplayResponse":
        return cls(payload=dict(data))


@dataclass
class GatewaySaveRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewaySaveResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewaySaveResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayCompactRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayCompactResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayCompactResponse":
        return cls(payload=dict(data))


@dataclass
class HooksIngestSourceRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class HooksIngestSourceResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "HooksIngestSourceResponse":
        return cls(payload=dict(data))


@dataclass
class CodeListFileTreeRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeListFileTreeResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeListFileTreeResponse":
        return cls(payload=dict(data))


@dataclass
class CodeControlFlowRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class CodeControlFlowResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "CodeControlFlowResponse":
        return cls(payload=dict(data))


@dataclass
class NamespaceReadRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class NamespaceReadResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "NamespaceReadResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayNewContextRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayNewContextResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayNewContextResponse":
        return cls(payload=dict(data))


@dataclass
class GatewayContextRemainingRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class GatewayContextRemainingResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "GatewayContextRemainingResponse":
        return cls(payload=dict(data))


@dataclass
class SystemHealthRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemHealthResponse:
    status: Optional[Any] = None
    components: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemHealthResponse":
        return cls(
            status=data.get("status"),
            components=data.get("components"),
        )


@dataclass
class SystemDaemonRequest:
    action: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "action": self.action,
        }


@dataclass
class SystemDaemonResponse:
    action: Optional[Any] = None
    running: Optional[bool] = None
    etag: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemDaemonResponse":
        return cls(
            action=data.get("action"),
            running=data.get("running"),
            etag=data.get("etag"),
        )


@dataclass
class SystemUnlockIndexRequest:
    index_id: Optional[str] = None
    holder: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "index_id": self.index_id,
            "holder": self.holder,
        }


@dataclass
class SystemUnlockIndexResponse:
    index_id: Optional[str] = None
    unlocked: Optional[bool] = None
    holder: Optional[Any] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUnlockIndexResponse":
        return cls(
            index_id=data.get("index_id"),
            unlocked=data.get("unlocked"),
            holder=data.get("holder"),
        )


@dataclass
class SystemTelemetryRequest:
    enabled: Optional[bool] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "enabled": self.enabled,
        }


@dataclass
class SystemTelemetryResponse:
    enabled: Optional[bool] = None
    etag: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemTelemetryResponse":
        return cls(
            enabled=data.get("enabled"),
            etag=data.get("etag"),
        )


@dataclass
class SystemUpgradeRequest:
    target_version: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "target_version": self.target_version,
        }


@dataclass
class SystemUpgradeResponse:
    version: Optional[str] = None
    etag: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUpgradeResponse":
        return cls(
            version=data.get("version"),
            etag=data.get("etag"),
        )


@dataclass
class SystemUninitRequest:
    target: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "target": self.target,
        }


@dataclass
class SystemUninitResponse:
    target: Optional[str] = None
    tombstoned: Optional[bool] = None
    new_tombstone: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUninitResponse":
        return cls(
            target=data.get("target"),
            tombstoned=data.get("tombstoned"),
            new_tombstone=data.get("new_tombstone"),
        )


@dataclass
class SystemUpdateConfigurationRequest:
    key: Optional[str] = None
    value: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "key": self.key,
            "value": self.value,
        }


@dataclass
class SystemUpdateConfigurationResponse:
    key: Optional[str] = None
    version: Optional[int] = None
    etag: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemUpdateConfigurationResponse":
        return cls(
            key=data.get("key"),
            version=data.get("version"),
            etag=data.get("etag"),
        )


@dataclass
class SystemParserMetricsRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemParserMetricsResponse:
    revision_count: Optional[int] = None
    symbol_count: Optional[int] = None
    source_count: Optional[int] = None
    languages: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemParserMetricsResponse":
        return cls(
            revision_count=data.get("revision_count"),
            symbol_count=data.get("symbol_count"),
            source_count=data.get("source_count"),
            languages=data.get("languages"),
        )


@dataclass
class SystemLlmConfigGetRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemLlmConfigGetResponse:
    configured: Optional[bool] = None
    path: Optional[str] = None
    base_url: Optional[str] = None
    model: Optional[str] = None
    timeout_secs: Optional[int] = None
    api_key_set: Optional[bool] = None
    api_key_masked: Optional[str] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemLlmConfigGetResponse":
        return cls(
            configured=data.get("configured"),
            path=data.get("path"),
            base_url=data.get("base_url"),
            model=data.get("model"),
            timeout_secs=data.get("timeout_secs"),
            api_key_set=data.get("api_key_set"),
            api_key_masked=data.get("api_key_masked"),
        )


@dataclass
class SystemLlmConfigSetRequest:
    base_url: Optional[str] = None
    api_key: Optional[str] = None
    model: Optional[str] = None
    timeout_secs: Optional[int] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "base_url": self.base_url,
            "api_key": self.api_key,
            "model": self.model,
            "timeout_secs": self.timeout_secs,
        }


@dataclass
class SystemLlmConfigSetResponse:
    configured: Optional[bool] = None
    path: Optional[str] = None
    base_url: Optional[str] = None
    model: Optional[str] = None
    timeout_secs: Optional[int] = None
    api_key_set: Optional[bool] = None
    api_key_masked: Optional[str] = None
    written: Optional[bool] = None
    restart_required: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemLlmConfigSetResponse":
        return cls(
            configured=data.get("configured"),
            path=data.get("path"),
            base_url=data.get("base_url"),
            model=data.get("model"),
            timeout_secs=data.get("timeout_secs"),
            api_key_set=data.get("api_key_set"),
            api_key_masked=data.get("api_key_masked"),
            written=data.get("written"),
            restart_required=data.get("restart_required"),
        )


@dataclass
class SystemDbConfigGetRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemDbConfigGetResponse:
    configured: Optional[bool] = None
    path: Optional[str] = None
    tenant_id: Optional[str] = None
    project_id: Optional[str] = None
    connections: Optional[List[Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemDbConfigGetResponse":
        return cls(
            configured=data.get("configured"),
            path=data.get("path"),
            tenant_id=data.get("tenant_id"),
            project_id=data.get("project_id"),
            connections=data.get("connections"),
        )


@dataclass
class SystemDbConfigSetRequest:
    connections: List[Any]
    tenant_id: Optional[str] = None
    project_id: Optional[str] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "connections": self.connections,
            "tenant_id": self.tenant_id,
            "project_id": self.project_id,
        }


@dataclass
class SystemDbConfigSetResponse:
    written: Optional[bool] = None
    path: Optional[str] = None
    connection_count: Optional[int] = None
    restart_required: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemDbConfigSetResponse":
        return cls(
            written=data.get("written"),
            path=data.get("path"),
            connection_count=data.get("connection_count"),
            restart_required=data.get("restart_required"),
        )


@dataclass
class SystemConfigGetRequest:
    scope: Optional[Any] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "scope": self.scope,
        }


@dataclass
class SystemConfigGetResponse:
    path: Optional[str] = None
    user_path: Optional[str] = None
    report: Optional[Dict[str, Any]] = None
    profile: Optional[Dict[str, Any]] = None
    encryption: Optional[Dict[str, Any]] = None
    llm: Optional[Dict[str, Any]] = None
    vlm: Optional[Dict[str, Any]] = None
    embedding: Optional[Dict[str, Any]] = None
    rerank: Optional[Dict[str, Any]] = None
    db: Optional[Dict[str, Any]] = None
    gateway: Optional[Dict[str, Any]] = None
    hooks: Optional[Dict[str, Any]] = None
    daemon: Optional[Dict[str, Any]] = None
    extraction: Optional[Dict[str, Any]] = None
    media: Optional[Dict[str, Any]] = None
    security: Optional[Dict[str, Any]] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemConfigGetResponse":
        return cls(
            path=data.get("path"),
            user_path=data.get("user_path"),
            report=data.get("report"),
            profile=data.get("profile"),
            encryption=data.get("encryption"),
            llm=data.get("llm"),
            vlm=data.get("vlm"),
            embedding=data.get("embedding"),
            rerank=data.get("rerank"),
            db=data.get("db"),
            gateway=data.get("gateway"),
            hooks=data.get("hooks"),
            daemon=data.get("daemon"),
            extraction=data.get("extraction"),
            media=data.get("media"),
            security=data.get("security"),
        )


@dataclass
class SystemConfigSetRequest:
    profile: Optional[Dict[str, Any]] = None
    encryption: Optional[Dict[str, Any]] = None
    llm: Optional[Dict[str, Any]] = None
    vlm: Optional[Dict[str, Any]] = None
    embedding: Optional[Dict[str, Any]] = None
    rerank: Optional[Dict[str, Any]] = None
    db: Optional[Dict[str, Any]] = None
    gateway: Optional[Dict[str, Any]] = None
    hooks: Optional[Dict[str, Any]] = None
    daemon: Optional[Dict[str, Any]] = None
    extraction: Optional[Dict[str, Any]] = None
    media: Optional[Dict[str, Any]] = None
    security: Optional[Dict[str, Any]] = None
    def to_input(self) -> Dict[str, Any]:
        return {
            "profile": self.profile,
            "encryption": self.encryption,
            "llm": self.llm,
            "vlm": self.vlm,
            "embedding": self.embedding,
            "rerank": self.rerank,
            "db": self.db,
            "gateway": self.gateway,
            "hooks": self.hooks,
            "daemon": self.daemon,
            "extraction": self.extraction,
            "media": self.media,
            "security": self.security,
        }


@dataclass
class SystemConfigSetResponse:
    written: Optional[bool] = None
    path: Optional[str] = None
    sections: Optional[List[Any]] = None
    restart_required: Optional[bool] = None
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "SystemConfigSetResponse":
        return cls(
            written=data.get("written"),
            path=data.get("path"),
            sections=data.get("sections"),
            restart_required=data.get("restart_required"),
        )


@dataclass
class HooksPromptInjectRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class HooksPromptInjectResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "HooksPromptInjectResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseConnectRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseConnectResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseConnectResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseDisconnectRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseDisconnectResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseDisconnectResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseConnectionsRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseConnectionsResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseConnectionsResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseProfileRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseProfileResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseProfileResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseQueryRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseQueryResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseQueryResponse":
        return cls(payload=dict(data))


@dataclass
class DatabaseGenerateRequest:
    payload: Dict[str, Any] = field(default_factory=dict)
    def to_input(self) -> Dict[str, Any]:
        return dict(self.payload)


@dataclass
class DatabaseGenerateResponse:
    payload: Dict[str, Any] = field(default_factory=dict)
    @classmethod
    def from_data(cls, data: Dict[str, Any]) -> "DatabaseGenerateResponse":
        return cls(payload=dict(data))


# One client method per operation (delegates to the client's generic
# `call`; the typed dataclasses are registry-derived carriers).
class UkmaOperations:
    def code_analyze_repository(self, request: CodeAnalyzeRepositoryRequest) -> CodeAnalyzeRepositoryResponse:
        data = self._call("code.analyze_repository", request.to_input())
        return CodeAnalyzeRepositoryResponse.from_data(data)


    def code_get_analysis_job(self, request: CodeGetAnalysisJobRequest) -> CodeGetAnalysisJobResponse:
        data = self._call("code.get_analysis_job", request.to_input())
        return CodeGetAnalysisJobResponse.from_data(data)


    def code_cancel_analysis_job(self, request: CodeCancelAnalysisJobRequest) -> CodeCancelAnalysisJobResponse:
        data = self._call("code.cancel_analysis_job", request.to_input())
        return CodeCancelAnalysisJobResponse.from_data(data)


    def code_get_symbol(self, request: CodeGetSymbolRequest) -> CodeGetSymbolResponse:
        data = self._call("code.get_symbol", request.to_input())
        return CodeGetSymbolResponse.from_data(data)


    def code_find_symbols(self, request: CodeFindSymbolsRequest) -> CodeFindSymbolsResponse:
        data = self._call("code.find_symbols", request.to_input())
        return CodeFindSymbolsResponse.from_data(data)


    def code_find_references(self, request: CodeFindReferencesRequest) -> CodeFindReferencesResponse:
        data = self._call("code.find_references", request.to_input())
        return CodeFindReferencesResponse.from_data(data)


    def code_query_callers(self, request: CodeQueryCallersRequest) -> CodeQueryCallersResponse:
        data = self._call("code.query_callers", request.to_input())
        return CodeQueryCallersResponse.from_data(data)


    def code_query_callees(self, request: CodeQueryCalleesRequest) -> CodeQueryCalleesResponse:
        data = self._call("code.query_callees", request.to_input())
        return CodeQueryCalleesResponse.from_data(data)


    def code_query_dependencies(self, request: CodeQueryDependenciesRequest) -> CodeQueryDependenciesResponse:
        data = self._call("code.query_dependencies", request.to_input())
        return CodeQueryDependenciesResponse.from_data(data)


    def code_analyze_impact(self, request: CodeAnalyzeImpactRequest) -> CodeAnalyzeImpactResponse:
        data = self._call("code.analyze_impact", request.to_input())
        return CodeAnalyzeImpactResponse.from_data(data)


    def code_get_read_context(self, request: CodeGetReadContextRequest) -> CodeGetReadContextResponse:
        data = self._call("code.get_read_context", request.to_input())
        return CodeGetReadContextResponse.from_data(data)


    def code_affected_cross_tier(self, request: CodeAffectedCrossTierRequest) -> CodeAffectedCrossTierResponse:
        data = self._call("code.affected_cross_tier", request.to_input())
        return CodeAffectedCrossTierResponse.from_data(data)


    def code_find_by_imports(self, request: CodeFindByImportsRequest) -> CodeFindByImportsResponse:
        data = self._call("code.find_by_imports", request.to_input())
        return CodeFindByImportsResponse.from_data(data)


    def code_dead_code(self, request: CodeDeadCodeRequest) -> CodeDeadCodeResponse:
        data = self._call("code.dead_code", request.to_input())
        return CodeDeadCodeResponse.from_data(data)


    def code_parameter_flow(self, request: CodeParameterFlowRequest) -> CodeParameterFlowResponse:
        data = self._call("code.parameter_flow", request.to_input())
        return CodeParameterFlowResponse.from_data(data)


    def code_change_classify(self, request: CodeChangeClassifyRequest) -> CodeChangeClassifyResponse:
        data = self._call("code.change_classify", request.to_input())
        return CodeChangeClassifyResponse.from_data(data)


    def code_mining_history(self, request: CodeMiningHistoryRequest) -> CodeMiningHistoryResponse:
        data = self._call("code.mining_history", request.to_input())
        return CodeMiningHistoryResponse.from_data(data)


    def code_mining_history_file(self, request: CodeMiningHistoryFileRequest) -> CodeMiningHistoryFileResponse:
        data = self._call("code.mining_history_file", request.to_input())
        return CodeMiningHistoryFileResponse.from_data(data)


    def code_search_git_history(self, request: CodeSearchGitHistoryRequest) -> CodeSearchGitHistoryResponse:
        data = self._call("code.search_git_history", request.to_input())
        return CodeSearchGitHistoryResponse.from_data(data)


    def code_branch_rescan(self, request: CodeBranchRescanRequest) -> CodeBranchRescanResponse:
        data = self._call("code.branch_rescan", request.to_input())
        return CodeBranchRescanResponse.from_data(data)


    def code_get_edit_context(self, request: CodeGetEditContextRequest) -> CodeGetEditContextResponse:
        data = self._call("code.get_edit_context", request.to_input())
        return CodeGetEditContextResponse.from_data(data)


    def code_compare_revisions(self, request: CodeCompareRevisionsRequest) -> CodeCompareRevisionsResponse:
        data = self._call("code.compare_revisions", request.to_input())
        return CodeCompareRevisionsResponse.from_data(data)


    def code_invalidate_revision(self, request: CodeInvalidateRevisionRequest) -> CodeInvalidateRevisionResponse:
        data = self._call("code.invalidate_revision", request.to_input())
        return CodeInvalidateRevisionResponse.from_data(data)


    def compile_compile(self, request: CompileCompileRequest) -> CompileCompileResponse:
        data = self._call("compile.compile", request.to_input())
        return CompileCompileResponse.from_data(data)


    def compile_memory_consolidate(self, request: CompileMemoryConsolidateRequest) -> CompileMemoryConsolidateResponse:
        data = self._call("compile.memory_consolidate", request.to_input())
        return CompileMemoryConsolidateResponse.from_data(data)


    def document_ingest(self, request: DocumentIngestRequest) -> DocumentIngestResponse:
        data = self._call("document.ingest", request.to_input())
        return DocumentIngestResponse.from_data(data)


    def document_reindex(self, request: DocumentReindexRequest) -> DocumentReindexResponse:
        data = self._call("document.reindex", request.to_input())
        return DocumentReindexResponse.from_data(data)


    def document_set_tags(self, request: DocumentSetTagsRequest) -> DocumentSetTagsResponse:
        data = self._call("document.set_tags", request.to_input())
        return DocumentSetTagsResponse.from_data(data)


    def document_batch_set_tags(self, request: DocumentBatchSetTagsRequest) -> DocumentBatchSetTagsResponse:
        data = self._call("document.batch_set_tags", request.to_input())
        return DocumentBatchSetTagsResponse.from_data(data)


    def document_set_attrs(self, request: DocumentSetAttrsRequest) -> DocumentSetAttrsResponse:
        data = self._call("document.set_attrs", request.to_input())
        return DocumentSetAttrsResponse.from_data(data)


    def document_get_ingest_job(self, request: DocumentGetIngestJobRequest) -> DocumentGetIngestJobResponse:
        data = self._call("document.get_ingest_job", request.to_input())
        return DocumentGetIngestJobResponse.from_data(data)


    def document_cancel_ingest_job(self, request: DocumentCancelIngestJobRequest) -> DocumentCancelIngestJobResponse:
        data = self._call("document.cancel_ingest_job", request.to_input())
        return DocumentCancelIngestJobResponse.from_data(data)


    def document_get_document(self, request: DocumentGetDocumentRequest) -> DocumentGetDocumentResponse:
        data = self._call("document.get_document", request.to_input())
        return DocumentGetDocumentResponse.from_data(data)


    def document_parse_preview(self, request: DocumentParsePreviewRequest) -> DocumentParsePreviewResponse:
        data = self._call("document.parse_preview", request.to_input())
        return DocumentParsePreviewResponse.from_data(data)


    def document_search(self, request: DocumentSearchRequest) -> DocumentSearchResponse:
        data = self._call("document.search", request.to_input())
        return DocumentSearchResponse.from_data(data)


    def document_extract_requirements(self, request: DocumentExtractRequirementsRequest) -> DocumentExtractRequirementsResponse:
        data = self._call("document.extract_requirements", request.to_input())
        return DocumentExtractRequirementsResponse.from_data(data)


    def document_extract_relations(self, request: DocumentExtractRelationsRequest) -> DocumentExtractRelationsResponse:
        data = self._call("document.extract_relations", request.to_input())
        return DocumentExtractRelationsResponse.from_data(data)


    def document_review_requirement(self, request: DocumentReviewRequirementRequest) -> DocumentReviewRequirementResponse:
        data = self._call("document.review_requirement", request.to_input())
        return DocumentReviewRequirementResponse.from_data(data)


    def document_list_requirements(self, request: DocumentListRequirementsRequest) -> DocumentListRequirementsResponse:
        data = self._call("document.list_requirements", request.to_input())
        return DocumentListRequirementsResponse.from_data(data)


    def document_verify_consistency(self, request: DocumentVerifyConsistencyRequest) -> DocumentVerifyConsistencyResponse:
        data = self._call("document.verify_consistency", request.to_input())
        return DocumentVerifyConsistencyResponse.from_data(data)


    def document_compare_revisions(self, request: DocumentCompareRevisionsRequest) -> DocumentCompareRevisionsResponse:
        data = self._call("document.compare_revisions", request.to_input())
        return DocumentCompareRevisionsResponse.from_data(data)


    def document_invalidate_revision(self, request: DocumentInvalidateRevisionRequest) -> DocumentInvalidateRevisionResponse:
        data = self._call("document.invalidate_revision", request.to_input())
        return DocumentInvalidateRevisionResponse.from_data(data)


    def document_get_source_span(self, request: DocumentGetSourceSpanRequest) -> DocumentGetSourceSpanResponse:
        data = self._call("document.get_source_span", request.to_input())
        return DocumentGetSourceSpanResponse.from_data(data)


    def document_describe_media(self, request: DocumentDescribeMediaRequest) -> DocumentDescribeMediaResponse:
        data = self._call("document.describe_media", request.to_input())
        return DocumentDescribeMediaResponse.from_data(data)


    def memory_open_agent_scope(self, request: MemoryOpenAgentScopeRequest) -> MemoryOpenAgentScopeResponse:
        data = self._call("memory.open_agent_scope", request.to_input())
        return MemoryOpenAgentScopeResponse.from_data(data)


    def memory_close_agent_scope(self, request: MemoryCloseAgentScopeRequest) -> MemoryCloseAgentScopeResponse:
        data = self._call("memory.close_agent_scope", request.to_input())
        return MemoryCloseAgentScopeResponse.from_data(data)


    def memory_put_working_block(self, request: MemoryPutWorkingBlockRequest) -> MemoryPutWorkingBlockResponse:
        data = self._call("memory.put_working_block", request.to_input())
        return MemoryPutWorkingBlockResponse.from_data(data)


    def memory_list_working_blocks(self, request: MemoryListWorkingBlocksRequest) -> MemoryListWorkingBlocksResponse:
        data = self._call("memory.list_working_blocks", request.to_input())
        return MemoryListWorkingBlocksResponse.from_data(data)


    def memory_remove_working_block(self, request: MemoryRemoveWorkingBlockRequest) -> MemoryRemoveWorkingBlockResponse:
        data = self._call("memory.remove_working_block", request.to_input())
        return MemoryRemoveWorkingBlockResponse.from_data(data)


    def memory_store_episode(self, request: MemoryStoreEpisodeRequest) -> MemoryStoreEpisodeResponse:
        data = self._call("memory.store_episode", request.to_input())
        return MemoryStoreEpisodeResponse.from_data(data)


    def memory_search(self, request: MemorySearchRequest) -> MemorySearchResponse:
        data = self._call("memory.search", request.to_input())
        return MemorySearchResponse.from_data(data)


    def memory_retrieve(self, request: MemoryRetrieveRequest) -> MemoryRetrieveResponse:
        data = self._call("memory.retrieve", request.to_input())
        return MemoryRetrieveResponse.from_data(data)


    def memory_update_revision(self, request: MemoryUpdateRevisionRequest) -> MemoryUpdateRevisionResponse:
        data = self._call("memory.update_revision", request.to_input())
        return MemoryUpdateRevisionResponse.from_data(data)


    def memory_propose_fact(self, request: MemoryProposeFactRequest) -> MemoryProposeFactResponse:
        data = self._call("memory.propose_fact", request.to_input())
        return MemoryProposeFactResponse.from_data(data)


    def memory_code_link(self, request: MemoryCodeLinkRequest) -> MemoryCodeLinkResponse:
        data = self._call("memory.code_link", request.to_input())
        return MemoryCodeLinkResponse.from_data(data)


    def memory_code_unlink(self, request: MemoryCodeUnlinkRequest) -> MemoryCodeUnlinkResponse:
        data = self._call("memory.code_unlink", request.to_input())
        return MemoryCodeUnlinkResponse.from_data(data)


    def memory_validity_set(self, request: MemoryValiditySetRequest) -> MemoryValiditySetResponse:
        data = self._call("memory.validity_set", request.to_input())
        return MemoryValiditySetResponse.from_data(data)


    def memory_recall_policy_set(self, request: MemoryRecallPolicySetRequest) -> MemoryRecallPolicySetResponse:
        data = self._call("memory.recall_policy_set", request.to_input())
        return MemoryRecallPolicySetResponse.from_data(data)


    def memory_merge_gate(self, request: MemoryMergeGateRequest) -> MemoryMergeGateResponse:
        data = self._call("memory.merge_gate", request.to_input())
        return MemoryMergeGateResponse.from_data(data)


    def memory_remember(self, request: MemoryRememberRequest) -> MemoryRememberResponse:
        data = self._call("memory.remember", request.to_input())
        return MemoryRememberResponse.from_data(data)


    def memory_session_auto_commit_policy_set(self, request: MemorySessionAutoCommitPolicySetRequest) -> MemorySessionAutoCommitPolicySetResponse:
        data = self._call("memory.session_auto_commit_policy_set", request.to_input())
        return MemorySessionAutoCommitPolicySetResponse.from_data(data)


    def memory_verify_fact(self, request: MemoryVerifyFactRequest) -> MemoryVerifyFactResponse:
        data = self._call("memory.verify_fact", request.to_input())
        return MemoryVerifyFactResponse.from_data(data)


    def memory_find_conflicts(self, request: MemoryFindConflictsRequest) -> MemoryFindConflictsResponse:
        data = self._call("memory.find_conflicts", request.to_input())
        return MemoryFindConflictsResponse.from_data(data)


    def memory_fold(self, request: MemoryFoldRequest) -> MemoryFoldResponse:
        data = self._call("memory.fold", request.to_input())
        return MemoryFoldResponse.from_data(data)


    def memory_page_out(self, request: MemoryPageOutRequest) -> MemoryPageOutResponse:
        data = self._call("memory.page_out", request.to_input())
        return MemoryPageOutResponse.from_data(data)


    def memory_page_in(self, request: MemoryPageInRequest) -> MemoryPageInResponse:
        data = self._call("memory.page_in", request.to_input())
        return MemoryPageInResponse.from_data(data)


    def memory_begin_reconsolidation(self, request: MemoryBeginReconsolidationRequest) -> MemoryBeginReconsolidationResponse:
        data = self._call("memory.begin_reconsolidation", request.to_input())
        return MemoryBeginReconsolidationResponse.from_data(data)


    def memory_commit_reconsolidation(self, request: MemoryCommitReconsolidationRequest) -> MemoryCommitReconsolidationResponse:
        data = self._call("memory.commit_reconsolidation", request.to_input())
        return MemoryCommitReconsolidationResponse.from_data(data)


    def memory_consolidate(self, request: MemoryConsolidateRequest) -> MemoryConsolidateResponse:
        data = self._call("memory.consolidate", request.to_input())
        return MemoryConsolidateResponse.from_data(data)


    def memory_get_consolidation_job(self, request: MemoryGetConsolidationJobRequest) -> MemoryGetConsolidationJobResponse:
        data = self._call("memory.get_consolidation_job", request.to_input())
        return MemoryGetConsolidationJobResponse.from_data(data)


    def memory_register_procedure_candidate(self, request: MemoryRegisterProcedureCandidateRequest) -> MemoryRegisterProcedureCandidateResponse:
        data = self._call("memory.register_procedure_candidate", request.to_input())
        return MemoryRegisterProcedureCandidateResponse.from_data(data)


    def memory_review_procedure(self, request: MemoryReviewProcedureRequest) -> MemoryReviewProcedureResponse:
        data = self._call("memory.review_procedure", request.to_input())
        return MemoryReviewProcedureResponse.from_data(data)


    def memory_record_procedure_outcome(self, request: MemoryRecordProcedureOutcomeRequest) -> MemoryRecordProcedureOutcomeResponse:
        data = self._call("memory.record_procedure_outcome", request.to_input())
        return MemoryRecordProcedureOutcomeResponse.from_data(data)


    def memory_forget(self, request: MemoryForgetRequest) -> MemoryForgetResponse:
        data = self._call("memory.forget", request.to_input())
        return MemoryForgetResponse.from_data(data)


    def memory_evaluate_eviction(self, request: MemoryEvaluateEvictionRequest) -> MemoryEvaluateEvictionResponse:
        data = self._call("memory.evaluate_eviction", request.to_input())
        return MemoryEvaluateEvictionResponse.from_data(data)


    def memory_get_budget(self, request: MemoryGetBudgetRequest) -> MemoryGetBudgetResponse:
        data = self._call("memory.get_budget", request.to_input())
        return MemoryGetBudgetResponse.from_data(data)


    def memory_chat(self, request: MemoryChatRequest) -> MemoryChatResponse:
        data = self._call("memory.chat", request.to_input())
        return MemoryChatResponse.from_data(data)


    def traceability_propose_link(self, request: TraceabilityProposeLinkRequest) -> TraceabilityProposeLinkResponse:
        data = self._call("traceability.propose_link", request.to_input())
        return TraceabilityProposeLinkResponse.from_data(data)


    def traceability_validate_link(self, request: TraceabilityValidateLinkRequest) -> TraceabilityValidateLinkResponse:
        data = self._call("traceability.validate_link", request.to_input())
        return TraceabilityValidateLinkResponse.from_data(data)


    def traceability_accept_link(self, request: TraceabilityAcceptLinkRequest) -> TraceabilityAcceptLinkResponse:
        data = self._call("traceability.accept_link", request.to_input())
        return TraceabilityAcceptLinkResponse.from_data(data)


    def traceability_revoke_link(self, request: TraceabilityRevokeLinkRequest) -> TraceabilityRevokeLinkResponse:
        data = self._call("traceability.revoke_link", request.to_input())
        return TraceabilityRevokeLinkResponse.from_data(data)


    def traceability_get_link(self, request: TraceabilityGetLinkRequest) -> TraceabilityGetLinkResponse:
        data = self._call("traceability.get_link", request.to_input())
        return TraceabilityGetLinkResponse.from_data(data)


    def traceability_list_links(self, request: TraceabilityListLinksRequest) -> TraceabilityListLinksResponse:
        data = self._call("traceability.list_links", request.to_input())
        return TraceabilityListLinksResponse.from_data(data)


    def traceability_query_coverage(self, request: TraceabilityQueryCoverageRequest) -> TraceabilityQueryCoverageResponse:
        data = self._call("traceability.query_coverage", request.to_input())
        return TraceabilityQueryCoverageResponse.from_data(data)


    def traceability_analyze_change_impact(self, request: TraceabilityAnalyzeChangeImpactRequest) -> TraceabilityAnalyzeChangeImpactResponse:
        data = self._call("traceability.analyze_change_impact", request.to_input())
        return TraceabilityAnalyzeChangeImpactResponse.from_data(data)


    def traceability_find_design_gaps(self, request: TraceabilityFindDesignGapsRequest) -> TraceabilityFindDesignGapsResponse:
        data = self._call("traceability.find_design_gaps", request.to_input())
        return TraceabilityFindDesignGapsResponse.from_data(data)


    def traceability_compare_revisions(self, request: TraceabilityCompareRevisionsRequest) -> TraceabilityCompareRevisionsResponse:
        data = self._call("traceability.compare_revisions", request.to_input())
        return TraceabilityCompareRevisionsResponse.from_data(data)


    def traceability_explain_with_evidence(self, request: TraceabilityExplainWithEvidenceRequest) -> TraceabilityExplainWithEvidenceResponse:
        data = self._call("traceability.explain_with_evidence", request.to_input())
        return TraceabilityExplainWithEvidenceResponse.from_data(data)


    def traceability_revalidate_stale(self, request: TraceabilityRevalidateStaleRequest) -> TraceabilityRevalidateStaleResponse:
        data = self._call("traceability.revalidate_stale", request.to_input())
        return TraceabilityRevalidateStaleResponse.from_data(data)


    def traceability_get_revalidation_job(self, request: TraceabilityGetRevalidationJobRequest) -> TraceabilityGetRevalidationJobResponse:
        data = self._call("traceability.get_revalidation_job", request.to_input())
        return TraceabilityGetRevalidationJobResponse.from_data(data)


    def traceability_revalidation_policy_set(self, request: TraceabilityRevalidationPolicySetRequest) -> TraceabilityRevalidationPolicySetResponse:
        data = self._call("traceability.revalidation_policy_set", request.to_input())
        return TraceabilityRevalidationPolicySetResponse.from_data(data)


    def traceability_derivation_record(self, request: TraceabilityDerivationRecordRequest) -> TraceabilityDerivationRecordResponse:
        data = self._call("traceability.derivation_record", request.to_input())
        return TraceabilityDerivationRecordResponse.from_data(data)


    def traceability_derivation_get(self, request: TraceabilityDerivationGetRequest) -> TraceabilityDerivationGetResponse:
        data = self._call("traceability.derivation_get", request.to_input())
        return TraceabilityDerivationGetResponse.from_data(data)


    def traceability_design_verify(self, request: TraceabilityDesignVerifyRequest) -> TraceabilityDesignVerifyResponse:
        data = self._call("traceability.design_verify", request.to_input())
        return TraceabilityDesignVerifyResponse.from_data(data)


    def system_capabilities(self, request: SystemCapabilitiesRequest) -> SystemCapabilitiesResponse:
        data = self._call("system.capabilities", request.to_input())
        return SystemCapabilitiesResponse.from_data(data)


    def system_get_operation(self, request: SystemGetOperationRequest) -> SystemGetOperationResponse:
        data = self._call("system.get_operation", request.to_input())
        return SystemGetOperationResponse.from_data(data)


    def system_get_job(self, request: SystemGetJobRequest) -> SystemGetJobResponse:
        data = self._call("system.get_job", request.to_input())
        return SystemGetJobResponse.from_data(data)


    def system_cancel_job(self, request: SystemCancelJobRequest) -> SystemCancelJobResponse:
        data = self._call("system.cancel_job", request.to_input())
        return SystemCancelJobResponse.from_data(data)


    def system_reindex(self, request: SystemReindexRequest) -> SystemReindexResponse:
        data = self._call("system.reindex", request.to_input())
        return SystemReindexResponse.from_data(data)


    def code_get_ai_context(self, request: CodeGetAiContextRequest) -> CodeGetAiContextResponse:
        data = self._call("code.get_ai_context", request.to_input())
        return CodeGetAiContextResponse.from_data(data)


    def code_get_curated_context(self, request: CodeGetCuratedContextRequest) -> CodeGetCuratedContextResponse:
        data = self._call("code.get_curated_context", request.to_input())
        return CodeGetCuratedContextResponse.from_data(data)


    def code_analyze_complexity(self, request: CodeAnalyzeComplexityRequest) -> CodeAnalyzeComplexityResponse:
        data = self._call("code.analyze_complexity", request.to_input())
        return CodeAnalyzeComplexityResponse.from_data(data)


    def code_find_circular_deps(self, request: CodeFindCircularDepsRequest) -> CodeFindCircularDepsResponse:
        data = self._call("code.find_circular_deps", request.to_input())
        return CodeFindCircularDepsResponse.from_data(data)


    def code_find_hot_paths(self, request: CodeFindHotPathsRequest) -> CodeFindHotPathsResponse:
        data = self._call("code.find_hot_paths", request.to_input())
        return CodeFindHotPathsResponse.from_data(data)


    def code_find_dead_imports(self, request: CodeFindDeadImportsRequest) -> CodeFindDeadImportsResponse:
        data = self._call("code.find_dead_imports", request.to_input())
        return CodeFindDeadImportsResponse.from_data(data)


    def code_get_module_summary(self, request: CodeGetModuleSummaryRequest) -> CodeGetModuleSummaryResponse:
        data = self._call("code.get_module_summary", request.to_input())
        return CodeGetModuleSummaryResponse.from_data(data)


    def code_search_by_pattern(self, request: CodeSearchByPatternRequest) -> CodeSearchByPatternResponse:
        data = self._call("code.search_by_pattern", request.to_input())
        return CodeSearchByPatternResponse.from_data(data)


    def code_search_by_error(self, request: CodeSearchByErrorRequest) -> CodeSearchByErrorResponse:
        data = self._call("code.search_by_error", request.to_input())
        return CodeSearchByErrorResponse.from_data(data)


    def code_find_by_signature(self, request: CodeFindBySignatureRequest) -> CodeFindBySignatureResponse:
        data = self._call("code.find_by_signature", request.to_input())
        return CodeFindBySignatureResponse.from_data(data)


    def code_find_entry_points(self, request: CodeFindEntryPointsRequest) -> CodeFindEntryPointsResponse:
        data = self._call("code.find_entry_points", request.to_input())
        return CodeFindEntryPointsResponse.from_data(data)


    def code_find_related_tests(self, request: CodeFindRelatedTestsRequest) -> CodeFindRelatedTestsResponse:
        data = self._call("code.find_related_tests", request.to_input())
        return CodeFindRelatedTestsResponse.from_data(data)


    def code_index_files(self, request: CodeIndexFilesRequest) -> CodeIndexFilesResponse:
        data = self._call("code.index_files", request.to_input())
        return CodeIndexFilesResponse.from_data(data)


    def code_parse_file(self, request: CodeParseFileRequest) -> CodeParseFileResponse:
        data = self._call("code.parse_file", request.to_input())
        return CodeParseFileResponse.from_data(data)


    def code_pr_context(self, request: CodePrContextRequest) -> CodePrContextResponse:
        data = self._call("code.pr_context", request.to_input())
        return CodePrContextResponse.from_data(data)


    def document_list_doc_sources(self, request: DocumentListDocSourcesRequest) -> DocumentListDocSourcesResponse:
        data = self._call("document.list_doc_sources", request.to_input())
        return DocumentListDocSourcesResponse.from_data(data)


    def document_generate_architecture_doc(self, request: DocumentGenerateArchitectureDocRequest) -> DocumentGenerateArchitectureDocResponse:
        data = self._call("document.generate_architecture_doc", request.to_input())
        return DocumentGenerateArchitectureDocResponse.from_data(data)


    def document_design_gaps(self, request: DocumentDesignGapsRequest) -> DocumentDesignGapsResponse:
        data = self._call("document.design_gaps", request.to_input())
        return DocumentDesignGapsResponse.from_data(data)


    def document_verify_design(self, request: DocumentVerifyDesignRequest) -> DocumentVerifyDesignResponse:
        data = self._call("document.verify_design", request.to_input())
        return DocumentVerifyDesignResponse.from_data(data)


    def pro_analyze_coupling(self, request: ProAnalyzeCouplingRequest) -> ProAnalyzeCouplingResponse:
        data = self._call("pro.analyze_coupling", request.to_input())
        return ProAnalyzeCouplingResponse.from_data(data)


    def pro_find_unused_code(self, request: ProFindUnusedCodeRequest) -> ProFindUnusedCodeResponse:
        data = self._call("pro.find_unused_code", request.to_input())
        return ProFindUnusedCodeResponse.from_data(data)


    def pro_find_duplicates(self, request: ProFindDuplicatesRequest) -> ProFindDuplicatesResponse:
        data = self._call("pro.find_duplicates", request.to_input())
        return ProFindDuplicatesResponse.from_data(data)


    def pro_find_similar(self, request: ProFindSimilarRequest) -> ProFindSimilarResponse:
        data = self._call("pro.find_similar", request.to_input())
        return ProFindSimilarResponse.from_data(data)


    def pro_cluster_symbols(self, request: ProClusterSymbolsRequest) -> ProClusterSymbolsResponse:
        data = self._call("pro.cluster_symbols", request.to_input())
        return ProClusterSymbolsResponse.from_data(data)


    def pro_compare_symbols(self, request: ProCompareSymbolsRequest) -> ProCompareSymbolsResponse:
        data = self._call("pro.compare_symbols", request.to_input())
        return ProCompareSymbolsResponse.from_data(data)


    def pro_cross_project_search(self, request: ProCrossProjectSearchRequest) -> ProCrossProjectSearchResponse:
        data = self._call("pro.cross_project_search", request.to_input())
        return ProCrossProjectSearchResponse.from_data(data)


    def pro_mine_git_history(self, request: ProMineGitHistoryRequest) -> ProMineGitHistoryResponse:
        data = self._call("pro.mine_git_history", request.to_input())
        return ProMineGitHistoryResponse.from_data(data)


    def pro_mine_git_history_for_file(self, request: ProMineGitHistoryForFileRequest) -> ProMineGitHistoryForFileResponse:
        data = self._call("pro.mine_git_history_for_file", request.to_input())
        return ProMineGitHistoryForFileResponse.from_data(data)


    def pro_search_git_history(self, request: ProSearchGitHistoryRequest) -> ProSearchGitHistoryResponse:
        data = self._call("pro.search_git_history", request.to_input())
        return ProSearchGitHistoryResponse.from_data(data)


    def pro_scan_security(self, request: ProScanSecurityRequest) -> ProScanSecurityResponse:
        data = self._call("pro.scan_security", request.to_input())
        return ProScanSecurityResponse.from_data(data)


    def pro_security_control_flow(self, request: ProSecurityControlFlowRequest) -> ProSecurityControlFlowResponse:
        data = self._call("pro.security_control_flow", request.to_input())
        return ProSecurityControlFlowResponse.from_data(data)


    def pro_security_trace_data_flow(self, request: ProSecurityTraceDataFlowRequest) -> ProSecurityTraceDataFlowResponse:
        data = self._call("pro.security_trace_data_flow", request.to_input())
        return ProSecurityTraceDataFlowResponse.from_data(data)


    def pro_security_generate_sbom(self, request: ProSecurityGenerateSbomRequest) -> ProSecurityGenerateSbomResponse:
        data = self._call("pro.security_generate_sbom", request.to_input())
        return ProSecurityGenerateSbomResponse.from_data(data)


    def pro_security_audit_deps(self, request: ProSecurityAuditDepsRequest) -> ProSecurityAuditDepsResponse:
        data = self._call("pro.security_audit_deps", request.to_input())
        return ProSecurityAuditDepsResponse.from_data(data)


    def pro_security_check_unchecked_returns(self, request: ProSecurityCheckUncheckedReturnsRequest) -> ProSecurityCheckUncheckedReturnsResponse:
        data = self._call("pro.security_check_unchecked_returns", request.to_input())
        return ProSecurityCheckUncheckedReturnsResponse.from_data(data)


    def pro_security_check_resource_leaks(self, request: ProSecurityCheckResourceLeaksRequest) -> ProSecurityCheckResourceLeaksResponse:
        data = self._call("pro.security_check_resource_leaks", request.to_input())
        return ProSecurityCheckResourceLeaksResponse.from_data(data)


    def pro_security_check_misconfig(self, request: ProSecurityCheckMisconfigRequest) -> ProSecurityCheckMisconfigResponse:
        data = self._call("pro.security_check_misconfig", request.to_input())
        return ProSecurityCheckMisconfigResponse.from_data(data)


    def pro_security_check_input_validation(self, request: ProSecurityCheckInputValidationRequest) -> ProSecurityCheckInputValidationResponse:
        data = self._call("pro.security_check_input_validation", request.to_input())
        return ProSecurityCheckInputValidationResponse.from_data(data)


    def pro_security_check_error_exposure(self, request: ProSecurityCheckErrorExposureRequest) -> ProSecurityCheckErrorExposureResponse:
        data = self._call("pro.security_check_error_exposure", request.to_input())
        return ProSecurityCheckErrorExposureResponse.from_data(data)


    def pro_security_scan_iac(self, request: ProSecurityScanIacRequest) -> ProSecurityScanIacResponse:
        data = self._call("pro.security_scan_iac", request.to_input())
        return ProSecurityScanIacResponse.from_data(data)


    def pro_security_check_licenses(self, request: ProSecurityCheckLicensesRequest) -> ProSecurityCheckLicensesResponse:
        data = self._call("pro.security_check_licenses", request.to_input())
        return ProSecurityCheckLicensesResponse.from_data(data)


    def pro_security_check_secrets_entropy(self, request: ProSecurityCheckSecretsEntropyRequest) -> ProSecurityCheckSecretsEntropyResponse:
        data = self._call("pro.security_check_secrets_entropy", request.to_input())
        return ProSecurityCheckSecretsEntropyResponse.from_data(data)


    def pro_security_detect_injection(self, request: ProSecurityDetectInjectionRequest) -> ProSecurityDetectInjectionResponse:
        data = self._call("pro.security_detect_injection", request.to_input())
        return ProSecurityDetectInjectionResponse.from_data(data)


    def pro_security_check_search_path(self, request: ProSecurityCheckSearchPathRequest) -> ProSecurityCheckSearchPathResponse:
        data = self._call("pro.security_check_search_path", request.to_input())
        return ProSecurityCheckSearchPathResponse.from_data(data)


    def pro_security_check_crypto(self, request: ProSecurityCheckCryptoRequest) -> ProSecurityCheckCryptoResponse:
        data = self._call("pro.security_check_crypto", request.to_input())
        return ProSecurityCheckCryptoResponse.from_data(data)


    def pro_security_check_default_crypto(self, request: ProSecurityCheckDefaultCryptoRequest) -> ProSecurityCheckDefaultCryptoResponse:
        data = self._call("pro.security_check_default_crypto", request.to_input())
        return ProSecurityCheckDefaultCryptoResponse.from_data(data)


    def pro_security_check_encoding_mismatch(self, request: ProSecurityCheckEncodingMismatchRequest) -> ProSecurityCheckEncodingMismatchResponse:
        data = self._call("pro.security_check_encoding_mismatch", request.to_input())
        return ProSecurityCheckEncodingMismatchResponse.from_data(data)


    def pro_security_check_jwt_completeness(self, request: ProSecurityCheckJwtCompletenessRequest) -> ProSecurityCheckJwtCompletenessResponse:
        data = self._call("pro.security_check_jwt_completeness", request.to_input())
        return ProSecurityCheckJwtCompletenessResponse.from_data(data)


    def pro_security_check_trust_anchor_source(self, request: ProSecurityCheckTrustAnchorSourceRequest) -> ProSecurityCheckTrustAnchorSourceResponse:
        data = self._call("pro.security_check_trust_anchor_source", request.to_input())
        return ProSecurityCheckTrustAnchorSourceResponse.from_data(data)


    def pro_security_export_sarif(self, request: ProSecurityExportSarifRequest) -> ProSecurityExportSarifResponse:
        data = self._call("pro.security_export_sarif", request.to_input())
        return ProSecurityExportSarifResponse.from_data(data)


    def pro_security_orchestrated_scan(self, request: ProSecurityOrchestratedScanRequest) -> ProSecurityOrchestratedScanResponse:
        data = self._call("pro.security_orchestrated_scan", request.to_input())
        return ProSecurityOrchestratedScanResponse.from_data(data)


    def pro_security_codeql_warmup(self, request: ProSecurityCodeqlWarmupRequest) -> ProSecurityCodeqlWarmupResponse:
        data = self._call("pro.security_codeql_warmup", request.to_input())
        return ProSecurityCodeqlWarmupResponse.from_data(data)


    def pro_security_check_integer_overflow(self, request: ProSecurityCheckIntegerOverflowRequest) -> ProSecurityCheckIntegerOverflowResponse:
        data = self._call("pro.security_check_integer_overflow", request.to_input())
        return ProSecurityCheckIntegerOverflowResponse.from_data(data)


    def pro_security_check_null_deref(self, request: ProSecurityCheckNullDerefRequest) -> ProSecurityCheckNullDerefResponse:
        data = self._call("pro.security_check_null_deref", request.to_input())
        return ProSecurityCheckNullDerefResponse.from_data(data)


    def pro_security_check_ssrf(self, request: ProSecurityCheckSsrfRequest) -> ProSecurityCheckSsrfResponse:
        data = self._call("pro.security_check_ssrf", request.to_input())
        return ProSecurityCheckSsrfResponse.from_data(data)


    def pro_security_check_idor(self, request: ProSecurityCheckIdorRequest) -> ProSecurityCheckIdorResponse:
        data = self._call("pro.security_check_idor", request.to_input())
        return ProSecurityCheckIdorResponse.from_data(data)


    def pro_security_check_fail_open_verify(self, request: ProSecurityCheckFailOpenVerifyRequest) -> ProSecurityCheckFailOpenVerifyResponse:
        data = self._call("pro.security_check_fail_open_verify", request.to_input())
        return ProSecurityCheckFailOpenVerifyResponse.from_data(data)


    def pro_security_check_fd_path_asymmetry(self, request: ProSecurityCheckFdPathAsymmetryRequest) -> ProSecurityCheckFdPathAsymmetryResponse:
        data = self._call("pro.security_check_fd_path_asymmetry", request.to_input())
        return ProSecurityCheckFdPathAsymmetryResponse.from_data(data)


    def pro_security_check_path_join_absolute_rhs(self, request: ProSecurityCheckPathJoinAbsoluteRhsRequest) -> ProSecurityCheckPathJoinAbsoluteRhsResponse:
        data = self._call("pro.security_check_path_join_absolute_rhs", request.to_input())
        return ProSecurityCheckPathJoinAbsoluteRhsResponse.from_data(data)


    def pro_security_check_rest_handler_missing_auth(self, request: ProSecurityCheckRestHandlerMissingAuthRequest) -> ProSecurityCheckRestHandlerMissingAuthResponse:
        data = self._call("pro.security_check_rest_handler_missing_auth", request.to_input())
        return ProSecurityCheckRestHandlerMissingAuthResponse.from_data(data)


    def code_find_implementors(self, request: CodeFindImplementorsRequest) -> CodeFindImplementorsResponse:
        data = self._call("code.find_implementors", request.to_input())
        return CodeFindImplementorsResponse.from_data(data)


    def code_traverse(self, request: CodeTraverseRequest) -> CodeTraverseResponse:
        data = self._call("code.traverse", request.to_input())
        return CodeTraverseResponse.from_data(data)


    def code_get_detailed_symbol(self, request: CodeGetDetailedSymbolRequest) -> CodeGetDetailedSymbolResponse:
        data = self._call("code.get_detailed_symbol", request.to_input())
        return CodeGetDetailedSymbolResponse.from_data(data)


    def code_index_directory(self, request: CodeIndexDirectoryRequest) -> CodeIndexDirectoryResponse:
        data = self._call("code.index_directory", request.to_input())
        return CodeIndexDirectoryResponse.from_data(data)


    def code_export_graph(self, request: CodeExportGraphRequest) -> CodeExportGraphResponse:
        data = self._call("code.export_graph", request.to_input())
        return CodeExportGraphResponse.from_data(data)


    def code_find_importers(self, request: CodeFindImportersRequest) -> CodeFindImportersResponse:
        data = self._call("code.find_importers", request.to_input())
        return CodeFindImportersResponse.from_data(data)


    def document_remove_source(self, request: DocumentRemoveSourceRequest) -> DocumentRemoveSourceResponse:
        data = self._call("document.remove_source", request.to_input())
        return DocumentRemoveSourceResponse.from_data(data)


    def memory_context(self, request: MemoryContextRequest) -> MemoryContextResponse:
        data = self._call("memory.context", request.to_input())
        return MemoryContextResponse.from_data(data)


    def memory_list(self, request: MemoryListRequest) -> MemoryListResponse:
        data = self._call("memory.list", request.to_input())
        return MemoryListResponse.from_data(data)


    def memory_stats(self, request: MemoryStatsRequest) -> MemoryStatsResponse:
        data = self._call("memory.stats", request.to_input())
        return MemoryStatsResponse.from_data(data)


    def system_metrics(self, request: SystemMetricsRequest) -> SystemMetricsResponse:
        data = self._call("system.metrics", request.to_input())
        return SystemMetricsResponse.from_data(data)


    def system_storage_status(self, request: SystemStorageStatusRequest) -> SystemStorageStatusResponse:
        data = self._call("system.storage_status", request.to_input())
        return SystemStorageStatusResponse.from_data(data)


    def memory_session_append(self, request: MemorySessionAppendRequest) -> MemorySessionAppendResponse:
        data = self._call("memory.session_append", request.to_input())
        return MemorySessionAppendResponse.from_data(data)


    def memory_session_get(self, request: MemorySessionGetRequest) -> MemorySessionGetResponse:
        data = self._call("memory.session_get", request.to_input())
        return MemorySessionGetResponse.from_data(data)


    def memory_session_list(self, request: MemorySessionListRequest) -> MemorySessionListResponse:
        data = self._call("memory.session_list", request.to_input())
        return MemorySessionListResponse.from_data(data)


    def memory_session_commit(self, request: MemorySessionCommitRequest) -> MemorySessionCommitResponse:
        data = self._call("memory.session_commit", request.to_input())
        return MemorySessionCommitResponse.from_data(data)


    def memory_session_delete(self, request: MemorySessionDeleteRequest) -> MemorySessionDeleteResponse:
        data = self._call("memory.session_delete", request.to_input())
        return MemorySessionDeleteResponse.from_data(data)


    def memory_extract(self, request: MemoryExtractRequest) -> MemoryExtractResponse:
        data = self._call("memory.extract", request.to_input())
        return MemoryExtractResponse.from_data(data)


    def memory_review_extraction(self, request: MemoryReviewExtractionRequest) -> MemoryReviewExtractionResponse:
        data = self._call("memory.review_extraction", request.to_input())
        return MemoryReviewExtractionResponse.from_data(data)


    def memory_diff(self, request: MemoryDiffRequest) -> MemoryDiffResponse:
        data = self._call("memory.diff", request.to_input())
        return MemoryDiffResponse.from_data(data)


    def system_list_jobs(self, request: SystemListJobsRequest) -> SystemListJobsResponse:
        data = self._call("system.list_jobs", request.to_input())
        return SystemListJobsResponse.from_data(data)


    def system_run_job(self, request: SystemRunJobRequest) -> SystemRunJobResponse:
        data = self._call("system.run_job", request.to_input())
        return SystemRunJobResponse.from_data(data)


    def system_run_tool(self, request: SystemRunToolRequest) -> SystemRunToolResponse:
        data = self._call("system.run_tool", request.to_input())
        return SystemRunToolResponse.from_data(data)


    def memory_refresh_summary(self, request: MemoryRefreshSummaryRequest) -> MemoryRefreshSummaryResponse:
        data = self._call("memory.refresh_summary", request.to_input())
        return MemoryRefreshSummaryResponse.from_data(data)


    def memory_user_signal_record(self, request: MemoryUserSignalRecordRequest) -> MemoryUserSignalRecordResponse:
        data = self._call("memory.user_signal_record", request.to_input())
        return MemoryUserSignalRecordResponse.from_data(data)


    def memory_privacy_upsert(self, request: MemoryPrivacyUpsertRequest) -> MemoryPrivacyUpsertResponse:
        data = self._call("memory.privacy_upsert", request.to_input())
        return MemoryPrivacyUpsertResponse.from_data(data)


    def memory_privacy_get(self, request: MemoryPrivacyGetRequest) -> MemoryPrivacyGetResponse:
        data = self._call("memory.privacy_get", request.to_input())
        return MemoryPrivacyGetResponse.from_data(data)


    def memory_privacy_activate(self, request: MemoryPrivacyActivateRequest) -> MemoryPrivacyActivateResponse:
        data = self._call("memory.privacy_activate", request.to_input())
        return MemoryPrivacyActivateResponse.from_data(data)


    def memory_privacy_scan(self, request: MemoryPrivacyScanRequest) -> MemoryPrivacyScanResponse:
        data = self._call("memory.privacy_scan", request.to_input())
        return MemoryPrivacyScanResponse.from_data(data)


    def memory_compile_context(self, request: MemoryCompileContextRequest) -> MemoryCompileContextResponse:
        data = self._call("memory.compile_context", request.to_input())
        return MemoryCompileContextResponse.from_data(data)


    def memory_skill_register(self, request: MemorySkillRegisterRequest) -> MemorySkillRegisterResponse:
        data = self._call("memory.skill_register", request.to_input())
        return MemorySkillRegisterResponse.from_data(data)


    def memory_skill_list(self, request: MemorySkillListRequest) -> MemorySkillListResponse:
        data = self._call("memory.skill_list", request.to_input())
        return MemorySkillListResponse.from_data(data)


    def memory_skill_get(self, request: MemorySkillGetRequest) -> MemorySkillGetResponse:
        data = self._call("memory.skill_get", request.to_input())
        return MemorySkillGetResponse.from_data(data)


    def memory_skill_find(self, request: MemorySkillFindRequest) -> MemorySkillFindResponse:
        data = self._call("memory.skill_find", request.to_input())
        return MemorySkillFindResponse.from_data(data)


    def memory_skill_validate(self, request: MemorySkillValidateRequest) -> MemorySkillValidateResponse:
        data = self._call("memory.skill_validate", request.to_input())
        return MemorySkillValidateResponse.from_data(data)


    def memory_skill_audit(self, request: MemorySkillAuditRequest) -> MemorySkillAuditResponse:
        data = self._call("memory.skill_audit", request.to_input())
        return MemorySkillAuditResponse.from_data(data)


    def memory_rule_compile(self, request: MemoryRuleCompileRequest) -> MemoryRuleCompileResponse:
        data = self._call("memory.rule_compile", request.to_input())
        return MemoryRuleCompileResponse.from_data(data)


    def memory_rule_search(self, request: MemoryRuleSearchRequest) -> MemoryRuleSearchResponse:
        data = self._call("memory.rule_search", request.to_input())
        return MemoryRuleSearchResponse.from_data(data)


    def system_namespace_ls(self, request: SystemNamespaceLsRequest) -> SystemNamespaceLsResponse:
        data = self._call("system.namespace_ls", request.to_input())
        return SystemNamespaceLsResponse.from_data(data)


    def system_namespace_tree(self, request: SystemNamespaceTreeRequest) -> SystemNamespaceTreeResponse:
        data = self._call("system.namespace_tree", request.to_input())
        return SystemNamespaceTreeResponse.from_data(data)


    def system_namespace_stat(self, request: SystemNamespaceStatRequest) -> SystemNamespaceStatResponse:
        data = self._call("system.namespace_stat", request.to_input())
        return SystemNamespaceStatResponse.from_data(data)


    def system_namespace_grep(self, request: SystemNamespaceGrepRequest) -> SystemNamespaceGrepResponse:
        data = self._call("system.namespace_grep", request.to_input())
        return SystemNamespaceGrepResponse.from_data(data)


    def system_account_create(self, request: SystemAccountCreateRequest) -> SystemAccountCreateResponse:
        data = self._call("system.account_create", request.to_input())
        return SystemAccountCreateResponse.from_data(data)


    def system_account_list(self, request: SystemAccountListRequest) -> SystemAccountListResponse:
        data = self._call("system.account_list", request.to_input())
        return SystemAccountListResponse.from_data(data)


    def system_user_create(self, request: SystemUserCreateRequest) -> SystemUserCreateResponse:
        data = self._call("system.user_create", request.to_input())
        return SystemUserCreateResponse.from_data(data)


    def system_user_list(self, request: SystemUserListRequest) -> SystemUserListResponse:
        data = self._call("system.user_list", request.to_input())
        return SystemUserListResponse.from_data(data)


    def system_acl_grant(self, request: SystemAclGrantRequest) -> SystemAclGrantResponse:
        data = self._call("system.acl_grant", request.to_input())
        return SystemAclGrantResponse.from_data(data)


    def system_acl_revoke(self, request: SystemAclRevokeRequest) -> SystemAclRevokeResponse:
        data = self._call("system.acl_revoke", request.to_input())
        return SystemAclRevokeResponse.from_data(data)


    def system_group_create(self, request: SystemGroupCreateRequest) -> SystemGroupCreateResponse:
        data = self._call("system.group_create", request.to_input())
        return SystemGroupCreateResponse.from_data(data)


    def system_group_list(self, request: SystemGroupListRequest) -> SystemGroupListResponse:
        data = self._call("system.group_list", request.to_input())
        return SystemGroupListResponse.from_data(data)


    def system_group_delete(self, request: SystemGroupDeleteRequest) -> SystemGroupDeleteResponse:
        data = self._call("system.group_delete", request.to_input())
        return SystemGroupDeleteResponse.from_data(data)


    def system_group_members(self, request: SystemGroupMembersRequest) -> SystemGroupMembersResponse:
        data = self._call("system.group_members", request.to_input())
        return SystemGroupMembersResponse.from_data(data)


    def system_template_list(self, request: SystemTemplateListRequest) -> SystemTemplateListResponse:
        data = self._call("system.template_list", request.to_input())
        return SystemTemplateListResponse.from_data(data)


    def system_template_get(self, request: SystemTemplateGetRequest) -> SystemTemplateGetResponse:
        data = self._call("system.template_get", request.to_input())
        return SystemTemplateGetResponse.from_data(data)


    def system_template_publish(self, request: SystemTemplatePublishRequest) -> SystemTemplatePublishResponse:
        data = self._call("system.template_publish", request.to_input())
        return SystemTemplatePublishResponse.from_data(data)


    def system_template_delete(self, request: SystemTemplateDeleteRequest) -> SystemTemplateDeleteResponse:
        data = self._call("system.template_delete", request.to_input())
        return SystemTemplateDeleteResponse.from_data(data)


    def system_user_freeze(self, request: SystemUserFreezeRequest) -> SystemUserFreezeResponse:
        data = self._call("system.user_freeze", request.to_input())
        return SystemUserFreezeResponse.from_data(data)


    def system_key_issue(self, request: SystemKeyIssueRequest) -> SystemKeyIssueResponse:
        data = self._call("system.key_issue", request.to_input())
        return SystemKeyIssueResponse.from_data(data)


    def system_key_revoke(self, request: SystemKeyRevokeRequest) -> SystemKeyRevokeResponse:
        data = self._call("system.key_revoke", request.to_input())
        return SystemKeyRevokeResponse.from_data(data)


    def system_pack_export(self, request: SystemPackExportRequest) -> SystemPackExportResponse:
        data = self._call("system.pack_export", request.to_input())
        return SystemPackExportResponse.from_data(data)


    def system_pack_import(self, request: SystemPackImportRequest) -> SystemPackImportResponse:
        data = self._call("system.pack_import", request.to_input())
        return SystemPackImportResponse.from_data(data)


    def system_snapshot_commit(self, request: SystemSnapshotCommitRequest) -> SystemSnapshotCommitResponse:
        data = self._call("system.snapshot_commit", request.to_input())
        return SystemSnapshotCommitResponse.from_data(data)


    def system_snapshot_diff(self, request: SystemSnapshotDiffRequest) -> SystemSnapshotDiffResponse:
        data = self._call("system.snapshot_diff", request.to_input())
        return SystemSnapshotDiffResponse.from_data(data)


    def system_snapshot_restore(self, request: SystemSnapshotRestoreRequest) -> SystemSnapshotRestoreResponse:
        data = self._call("system.snapshot_restore", request.to_input())
        return SystemSnapshotRestoreResponse.from_data(data)


    def system_snapshot_ignore_rules(self, request: SystemSnapshotIgnoreRulesRequest) -> SystemSnapshotIgnoreRulesResponse:
        data = self._call("system.snapshot_ignore_rules", request.to_input())
        return SystemSnapshotIgnoreRulesResponse.from_data(data)


    def system_snapshot_log(self, request: SystemSnapshotLogRequest) -> SystemSnapshotLogResponse:
        data = self._call("system.snapshot_log", request.to_input())
        return SystemSnapshotLogResponse.from_data(data)


    def system_snapshot_versions(self, request: SystemSnapshotVersionsRequest) -> SystemSnapshotVersionsResponse:
        data = self._call("system.snapshot_versions", request.to_input())
        return SystemSnapshotVersionsResponse.from_data(data)


    def system_snapshot_show(self, request: SystemSnapshotShowRequest) -> SystemSnapshotShowResponse:
        data = self._call("system.snapshot_show", request.to_input())
        return SystemSnapshotShowResponse.from_data(data)


    def system_snapshot_diff_paths(self, request: SystemSnapshotDiffPathsRequest) -> SystemSnapshotDiffPathsResponse:
        data = self._call("system.snapshot_diff_paths", request.to_input())
        return SystemSnapshotDiffPathsResponse.from_data(data)


    def code_list_routes(self, request: CodeListRoutesRequest) -> CodeListRoutesResponse:
        data = self._call("code.list_routes", request.to_input())
        return CodeListRoutesResponse.from_data(data)


    def code_graph_status(self, request: CodeGraphStatusRequest) -> CodeGraphStatusResponse:
        data = self._call("code.graph_status", request.to_input())
        return CodeGraphStatusResponse.from_data(data)


    def document_watch(self, request: DocumentWatchRequest) -> DocumentWatchResponse:
        data = self._call("document.watch", request.to_input())
        return DocumentWatchResponse.from_data(data)


    def document_unwatch(self, request: DocumentUnwatchRequest) -> DocumentUnwatchResponse:
        data = self._call("document.unwatch", request.to_input())
        return DocumentUnwatchResponse.from_data(data)


    def document_download(self, request: DocumentDownloadRequest) -> DocumentDownloadResponse:
        data = self._call("document.download", request.to_input())
        return DocumentDownloadResponse.from_data(data)


    def document_watch_list(self, request: DocumentWatchListRequest) -> DocumentWatchListResponse:
        data = self._call("document.watch_list", request.to_input())
        return DocumentWatchListResponse.from_data(data)


    def document_layers(self, request: DocumentLayersRequest) -> DocumentLayersResponse:
        data = self._call("document.layers", request.to_input())
        return DocumentLayersResponse.from_data(data)


    def memory_import_history(self, request: MemoryImportHistoryRequest) -> MemoryImportHistoryResponse:
        data = self._call("memory.import_history", request.to_input())
        return MemoryImportHistoryResponse.from_data(data)


    def memory_layers(self, request: MemoryLayersRequest) -> MemoryLayersResponse:
        data = self._call("memory.layers", request.to_input())
        return MemoryLayersResponse.from_data(data)


    def namespace_write(self, request: NamespaceWriteRequest) -> NamespaceWriteResponse:
        data = self._call("namespace.write", request.to_input())
        return NamespaceWriteResponse.from_data(data)


    def namespace_edit(self, request: NamespaceEditRequest) -> NamespaceEditResponse:
        data = self._call("namespace.edit", request.to_input())
        return NamespaceEditResponse.from_data(data)


    def namespace_acl_get(self, request: NamespaceAclGetRequest) -> NamespaceAclGetResponse:
        data = self._call("namespace.acl_get", request.to_input())
        return NamespaceAclGetResponse.from_data(data)


    def namespace_acl_set(self, request: NamespaceAclSetRequest) -> NamespaceAclSetResponse:
        data = self._call("namespace.acl_set", request.to_input())
        return NamespaceAclSetResponse.from_data(data)


    def namespace_render_path_vars(self, request: NamespaceRenderPathVarsRequest) -> NamespaceRenderPathVarsResponse:
        data = self._call("namespace.render_path_vars", request.to_input())
        return NamespaceRenderPathVarsResponse.from_data(data)


    def namespace_glob(self, request: NamespaceGlobRequest) -> NamespaceGlobResponse:
        data = self._call("namespace.glob", request.to_input())
        return NamespaceGlobResponse.from_data(data)


    def namespace_abstract_generate(self, request: NamespaceAbstractGenerateRequest) -> NamespaceAbstractGenerateResponse:
        data = self._call("namespace.abstract_generate", request.to_input())
        return NamespaceAbstractGenerateResponse.from_data(data)


    def namespace_abstract_status(self, request: NamespaceAbstractStatusRequest) -> NamespaceAbstractStatusResponse:
        data = self._call("namespace.abstract_status", request.to_input())
        return NamespaceAbstractStatusResponse.from_data(data)


    def namespace_bootstrap_inject(self, request: NamespaceBootstrapInjectRequest) -> NamespaceBootstrapInjectResponse:
        data = self._call("namespace.bootstrap_inject", request.to_input())
        return NamespaceBootstrapInjectResponse.from_data(data)


    def namespace_move(self, request: NamespaceMoveRequest) -> NamespaceMoveResponse:
        data = self._call("namespace.move", request.to_input())
        return NamespaceMoveResponse.from_data(data)


    def namespace_remove(self, request: NamespaceRemoveRequest) -> NamespaceRemoveResponse:
        data = self._call("namespace.remove", request.to_input())
        return NamespaceRemoveResponse.from_data(data)


    def namespace_copy(self, request: NamespaceCopyRequest) -> NamespaceCopyResponse:
        data = self._call("namespace.copy", request.to_input())
        return NamespaceCopyResponse.from_data(data)


    def namespace_mkdir(self, request: NamespaceMkdirRequest) -> NamespaceMkdirResponse:
        data = self._call("namespace.mkdir", request.to_input())
        return NamespaceMkdirResponse.from_data(data)


    def namespace_set_attrs(self, request: NamespaceSetAttrsRequest) -> NamespaceSetAttrsResponse:
        data = self._call("namespace.set_attrs", request.to_input())
        return NamespaceSetAttrsResponse.from_data(data)


    def namespace_get_attrs(self, request: NamespaceGetAttrsRequest) -> NamespaceGetAttrsResponse:
        data = self._call("namespace.get_attrs", request.to_input())
        return NamespaceGetAttrsResponse.from_data(data)


    def namespace_resolve(self, request: NamespaceResolveRequest) -> NamespaceResolveResponse:
        data = self._call("namespace.resolve", request.to_input())
        return NamespaceResolveResponse.from_data(data)


    def namespace_classify(self, request: NamespaceClassifyRequest) -> NamespaceClassifyResponse:
        data = self._call("namespace.classify", request.to_input())
        return NamespaceClassifyResponse.from_data(data)


    def namespace_relative(self, request: NamespaceRelativeRequest) -> NamespaceRelativeResponse:
        data = self._call("namespace.relative", request.to_input())
        return NamespaceRelativeResponse.from_data(data)


    def kanban_board_create(self, request: KanbanBoardCreateRequest) -> KanbanBoardCreateResponse:
        data = self._call("kanban.board_create", request.to_input())
        return KanbanBoardCreateResponse.from_data(data)


    def kanban_board_list(self, request: KanbanBoardListRequest) -> KanbanBoardListResponse:
        data = self._call("kanban.board_list", request.to_input())
        return KanbanBoardListResponse.from_data(data)


    def kanban_card_create(self, request: KanbanCardCreateRequest) -> KanbanCardCreateResponse:
        data = self._call("kanban.card_create", request.to_input())
        return KanbanCardCreateResponse.from_data(data)


    def kanban_card_get(self, request: KanbanCardGetRequest) -> KanbanCardGetResponse:
        data = self._call("kanban.card_get", request.to_input())
        return KanbanCardGetResponse.from_data(data)


    def kanban_card_transition(self, request: KanbanCardTransitionRequest) -> KanbanCardTransitionResponse:
        data = self._call("kanban.card_transition", request.to_input())
        return KanbanCardTransitionResponse.from_data(data)


    def live_register(self, request: LiveRegisterRequest) -> LiveRegisterResponse:
        data = self._call("live.register", request.to_input())
        return LiveRegisterResponse.from_data(data)


    def live_unregister(self, request: LiveUnregisterRequest) -> LiveUnregisterResponse:
        data = self._call("live.unregister", request.to_input())
        return LiveUnregisterResponse.from_data(data)


    def live_list(self, request: LiveListRequest) -> LiveListResponse:
        data = self._call("live.list", request.to_input())
        return LiveListResponse.from_data(data)


    def live_status(self, request: LiveStatusRequest) -> LiveStatusResponse:
        data = self._call("live.status", request.to_input())
        return LiveStatusResponse.from_data(data)


    def live_sync(self, request: LiveSyncRequest) -> LiveSyncResponse:
        data = self._call("live.sync", request.to_input())
        return LiveSyncResponse.from_data(data)


    def live_find(self, request: LiveFindRequest) -> LiveFindResponse:
        data = self._call("live.find", request.to_input())
        return LiveFindResponse.from_data(data)


    def live_invoke(self, request: LiveInvokeRequest) -> LiveInvokeResponse:
        data = self._call("live.invoke", request.to_input())
        return LiveInvokeResponse.from_data(data)


    def live_mount(self, request: LiveMountRequest) -> LiveMountResponse:
        data = self._call("live.mount", request.to_input())
        return LiveMountResponse.from_data(data)


    def live_unmount(self, request: LiveUnmountRequest) -> LiveUnmountResponse:
        data = self._call("live.unmount", request.to_input())
        return LiveUnmountResponse.from_data(data)


    def live_mounts(self, request: LiveMountsRequest) -> LiveMountsResponse:
        data = self._call("live.mounts", request.to_input())
        return LiveMountsResponse.from_data(data)


    def peers_share(self, request: PeersShareRequest) -> PeersShareResponse:
        data = self._call("peers.share", request.to_input())
        return PeersShareResponse.from_data(data)


    def peers_list(self, request: PeersListRequest) -> PeersListResponse:
        data = self._call("peers.list", request.to_input())
        return PeersListResponse.from_data(data)


    def peers_revoke(self, request: PeersRevokeRequest) -> PeersRevokeResponse:
        data = self._call("peers.revoke", request.to_input())
        return PeersRevokeResponse.from_data(data)


    def peers_status(self, request: PeersStatusRequest) -> PeersStatusResponse:
        data = self._call("peers.status", request.to_input())
        return PeersStatusResponse.from_data(data)


    def gateway_upstream_create(self, request: GatewayUpstreamCreateRequest) -> GatewayUpstreamCreateResponse:
        data = self._call("gateway.upstream_create", request.to_input())
        return GatewayUpstreamCreateResponse.from_data(data)


    def gateway_upstream_list(self, request: GatewayUpstreamListRequest) -> GatewayUpstreamListResponse:
        data = self._call("gateway.upstream_list", request.to_input())
        return GatewayUpstreamListResponse.from_data(data)


    def gateway_upstream_get(self, request: GatewayUpstreamGetRequest) -> GatewayUpstreamGetResponse:
        data = self._call("gateway.upstream_get", request.to_input())
        return GatewayUpstreamGetResponse.from_data(data)


    def gateway_upstream_update(self, request: GatewayUpstreamUpdateRequest) -> GatewayUpstreamUpdateResponse:
        data = self._call("gateway.upstream_update", request.to_input())
        return GatewayUpstreamUpdateResponse.from_data(data)


    def gateway_upstream_delete(self, request: GatewayUpstreamDeleteRequest) -> GatewayUpstreamDeleteResponse:
        data = self._call("gateway.upstream_delete", request.to_input())
        return GatewayUpstreamDeleteResponse.from_data(data)


    def gateway_upstream_test(self, request: GatewayUpstreamTestRequest) -> GatewayUpstreamTestResponse:
        data = self._call("gateway.upstream_test", request.to_input())
        return GatewayUpstreamTestResponse.from_data(data)


    def gateway_upstream_import_vlm(self, request: GatewayUpstreamImportVlmRequest) -> GatewayUpstreamImportVlmResponse:
        data = self._call("gateway.upstream_import_vlm", request.to_input())
        return GatewayUpstreamImportVlmResponse.from_data(data)


    def gateway_profile_upsert(self, request: GatewayProfileUpsertRequest) -> GatewayProfileUpsertResponse:
        data = self._call("gateway.profile_upsert", request.to_input())
        return GatewayProfileUpsertResponse.from_data(data)


    def gateway_profile_list(self, request: GatewayProfileListRequest) -> GatewayProfileListResponse:
        data = self._call("gateway.profile_list", request.to_input())
        return GatewayProfileListResponse.from_data(data)


    def gateway_profile_get(self, request: GatewayProfileGetRequest) -> GatewayProfileGetResponse:
        data = self._call("gateway.profile_get", request.to_input())
        return GatewayProfileGetResponse.from_data(data)


    def gateway_profile_delete(self, request: GatewayProfileDeleteRequest) -> GatewayProfileDeleteResponse:
        data = self._call("gateway.profile_delete", request.to_input())
        return GatewayProfileDeleteResponse.from_data(data)


    def gateway_overview(self, request: GatewayOverviewRequest) -> GatewayOverviewResponse:
        data = self._call("gateway.overview", request.to_input())
        return GatewayOverviewResponse.from_data(data)


    def gateway_key_issue(self, request: GatewayKeyIssueRequest) -> GatewayKeyIssueResponse:
        data = self._call("gateway.key_issue", request.to_input())
        return GatewayKeyIssueResponse.from_data(data)


    def gateway_key_list(self, request: GatewayKeyListRequest) -> GatewayKeyListResponse:
        data = self._call("gateway.key_list", request.to_input())
        return GatewayKeyListResponse.from_data(data)


    def gateway_key_revoke(self, request: GatewayKeyRevokeRequest) -> GatewayKeyRevokeResponse:
        data = self._call("gateway.key_revoke", request.to_input())
        return GatewayKeyRevokeResponse.from_data(data)


    def gateway_key_capture_reset(self, request: GatewayKeyCaptureResetRequest) -> GatewayKeyCaptureResetResponse:
        data = self._call("gateway.key_capture_reset", request.to_input())
        return GatewayKeyCaptureResetResponse.from_data(data)


    def gateway_logs(self, request: GatewayLogsRequest) -> GatewayLogsResponse:
        data = self._call("gateway.logs", request.to_input())
        return GatewayLogsResponse.from_data(data)


    def gateway_data_purge(self, request: GatewayDataPurgeRequest) -> GatewayDataPurgeResponse:
        data = self._call("gateway.data_purge", request.to_input())
        return GatewayDataPurgeResponse.from_data(data)


    def oauth_client_register(self, request: OauthClientRegisterRequest) -> OauthClientRegisterResponse:
        data = self._call("oauth.client_register", request.to_input())
        return OauthClientRegisterResponse.from_data(data)


    def oauth_client_list(self, request: OauthClientListRequest) -> OauthClientListResponse:
        data = self._call("oauth.client_list", request.to_input())
        return OauthClientListResponse.from_data(data)


    def oauth_authorize(self, request: OauthAuthorizeRequest) -> OauthAuthorizeResponse:
        data = self._call("oauth.authorize", request.to_input())
        return OauthAuthorizeResponse.from_data(data)


    def oauth_token(self, request: OauthTokenRequest) -> OauthTokenResponse:
        data = self._call("oauth.token", request.to_input())
        return OauthTokenResponse.from_data(data)


    def oauth_verify(self, request: OauthVerifyRequest) -> OauthVerifyResponse:
        data = self._call("oauth.verify", request.to_input())
        return OauthVerifyResponse.from_data(data)


    def skill_create(self, request: SkillCreateRequest) -> SkillCreateResponse:
        data = self._call("skill.create", request.to_input())
        return SkillCreateResponse.from_data(data)


    def skill_update(self, request: SkillUpdateRequest) -> SkillUpdateResponse:
        data = self._call("skill.update", request.to_input())
        return SkillUpdateResponse.from_data(data)


    def skill_remove(self, request: SkillRemoveRequest) -> SkillRemoveResponse:
        data = self._call("skill.remove", request.to_input())
        return SkillRemoveResponse.from_data(data)


    def skill_list(self, request: SkillListRequest) -> SkillListResponse:
        data = self._call("skill.list", request.to_input())
        return SkillListResponse.from_data(data)


    def skill_read(self, request: SkillReadRequest) -> SkillReadResponse:
        data = self._call("skill.read", request.to_input())
        return SkillReadResponse.from_data(data)


    def mcp_tool_register(self, request: McpToolRegisterRequest) -> McpToolRegisterResponse:
        data = self._call("mcp_tool.register", request.to_input())
        return McpToolRegisterResponse.from_data(data)


    def mcp_tool_find(self, request: McpToolFindRequest) -> McpToolFindResponse:
        data = self._call("mcp_tool.find", request.to_input())
        return McpToolFindResponse.from_data(data)


    def mcp_tool_invoke(self, request: McpToolInvokeRequest) -> McpToolInvokeResponse:
        data = self._call("mcp_tool.invoke", request.to_input())
        return McpToolInvokeResponse.from_data(data)


    def mcp_tool_unregister(self, request: McpToolUnregisterRequest) -> McpToolUnregisterResponse:
        data = self._call("mcp_tool.unregister", request.to_input())
        return McpToolUnregisterResponse.from_data(data)


    def gateway_recall_policy_set(self, request: GatewayRecallPolicySetRequest) -> GatewayRecallPolicySetResponse:
        data = self._call("gateway.recall_policy_set", request.to_input())
        return GatewayRecallPolicySetResponse.from_data(data)


    def gateway_replay(self, request: GatewayReplayRequest) -> GatewayReplayResponse:
        data = self._call("gateway.replay", request.to_input())
        return GatewayReplayResponse.from_data(data)


    def gateway_save(self, request: GatewaySaveRequest) -> GatewaySaveResponse:
        data = self._call("gateway.save", request.to_input())
        return GatewaySaveResponse.from_data(data)


    def gateway_compact(self, request: GatewayCompactRequest) -> GatewayCompactResponse:
        data = self._call("gateway.compact", request.to_input())
        return GatewayCompactResponse.from_data(data)


    def hooks_ingest_source(self, request: HooksIngestSourceRequest) -> HooksIngestSourceResponse:
        data = self._call("hooks.ingest_source", request.to_input())
        return HooksIngestSourceResponse.from_data(data)


    def code_list_file_tree(self, request: CodeListFileTreeRequest) -> CodeListFileTreeResponse:
        data = self._call("code.list_file_tree", request.to_input())
        return CodeListFileTreeResponse.from_data(data)


    def code_control_flow(self, request: CodeControlFlowRequest) -> CodeControlFlowResponse:
        data = self._call("code.control_flow", request.to_input())
        return CodeControlFlowResponse.from_data(data)


    def namespace_read(self, request: NamespaceReadRequest) -> NamespaceReadResponse:
        data = self._call("namespace.read", request.to_input())
        return NamespaceReadResponse.from_data(data)


    def gateway_new_context(self, request: GatewayNewContextRequest) -> GatewayNewContextResponse:
        data = self._call("gateway.new_context", request.to_input())
        return GatewayNewContextResponse.from_data(data)


    def gateway_context_remaining(self, request: GatewayContextRemainingRequest) -> GatewayContextRemainingResponse:
        data = self._call("gateway.context_remaining", request.to_input())
        return GatewayContextRemainingResponse.from_data(data)


    def system_health(self, request: SystemHealthRequest) -> SystemHealthResponse:
        data = self._call("system.health", request.to_input())
        return SystemHealthResponse.from_data(data)


    def system_daemon(self, request: SystemDaemonRequest) -> SystemDaemonResponse:
        data = self._call("system.daemon", request.to_input())
        return SystemDaemonResponse.from_data(data)


    def system_unlock_index(self, request: SystemUnlockIndexRequest) -> SystemUnlockIndexResponse:
        data = self._call("system.unlock_index", request.to_input())
        return SystemUnlockIndexResponse.from_data(data)


    def system_telemetry(self, request: SystemTelemetryRequest) -> SystemTelemetryResponse:
        data = self._call("system.telemetry", request.to_input())
        return SystemTelemetryResponse.from_data(data)


    def system_upgrade(self, request: SystemUpgradeRequest) -> SystemUpgradeResponse:
        data = self._call("system.upgrade", request.to_input())
        return SystemUpgradeResponse.from_data(data)


    def system_uninit(self, request: SystemUninitRequest) -> SystemUninitResponse:
        data = self._call("system.uninit", request.to_input())
        return SystemUninitResponse.from_data(data)


    def system_update_configuration(self, request: SystemUpdateConfigurationRequest) -> SystemUpdateConfigurationResponse:
        data = self._call("system.update_configuration", request.to_input())
        return SystemUpdateConfigurationResponse.from_data(data)


    def system_parser_metrics(self, request: SystemParserMetricsRequest) -> SystemParserMetricsResponse:
        data = self._call("system.parser_metrics", request.to_input())
        return SystemParserMetricsResponse.from_data(data)


    def system_llm_config_get(self, request: SystemLlmConfigGetRequest) -> SystemLlmConfigGetResponse:
        data = self._call("system.llm_config_get", request.to_input())
        return SystemLlmConfigGetResponse.from_data(data)


    def system_llm_config_set(self, request: SystemLlmConfigSetRequest) -> SystemLlmConfigSetResponse:
        data = self._call("system.llm_config_set", request.to_input())
        return SystemLlmConfigSetResponse.from_data(data)


    def system_db_config_get(self, request: SystemDbConfigGetRequest) -> SystemDbConfigGetResponse:
        data = self._call("system.db_config_get", request.to_input())
        return SystemDbConfigGetResponse.from_data(data)


    def system_db_config_set(self, request: SystemDbConfigSetRequest) -> SystemDbConfigSetResponse:
        data = self._call("system.db_config_set", request.to_input())
        return SystemDbConfigSetResponse.from_data(data)


    def system_config_get(self, request: SystemConfigGetRequest) -> SystemConfigGetResponse:
        data = self._call("system.config_get", request.to_input())
        return SystemConfigGetResponse.from_data(data)


    def system_config_set(self, request: SystemConfigSetRequest) -> SystemConfigSetResponse:
        data = self._call("system.config_set", request.to_input())
        return SystemConfigSetResponse.from_data(data)


    def hooks_prompt_inject(self, request: HooksPromptInjectRequest) -> HooksPromptInjectResponse:
        data = self._call("hooks.prompt_inject", request.to_input())
        return HooksPromptInjectResponse.from_data(data)


    def database_connect(self, request: DatabaseConnectRequest) -> DatabaseConnectResponse:
        data = self._call("database.connect", request.to_input())
        return DatabaseConnectResponse.from_data(data)


    def database_disconnect(self, request: DatabaseDisconnectRequest) -> DatabaseDisconnectResponse:
        data = self._call("database.disconnect", request.to_input())
        return DatabaseDisconnectResponse.from_data(data)


    def database_connections(self, request: DatabaseConnectionsRequest) -> DatabaseConnectionsResponse:
        data = self._call("database.connections", request.to_input())
        return DatabaseConnectionsResponse.from_data(data)


    def database_profile(self, request: DatabaseProfileRequest) -> DatabaseProfileResponse:
        data = self._call("database.profile", request.to_input())
        return DatabaseProfileResponse.from_data(data)


    def database_query(self, request: DatabaseQueryRequest) -> DatabaseQueryResponse:
        data = self._call("database.query", request.to_input())
        return DatabaseQueryResponse.from_data(data)


    def database_generate(self, request: DatabaseGenerateRequest) -> DatabaseGenerateResponse:
        data = self._call("database.generate", request.to_input())
        return DatabaseGenerateResponse.from_data(data)

