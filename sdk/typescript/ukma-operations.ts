// GENERATED FILE — do not edit by hand.
// Source: contracts/api/operation-registry.yaml (spec §41.1).
// Regenerate: python scripts/gen_contracts.py

export type OperationId =
  | 'code.analyze_repository' |
  | 'code.get_analysis_job' |
  | 'code.cancel_analysis_job' |
  | 'code.get_symbol' |
  | 'code.find_symbols' |
  | 'code.find_references' |
  | 'code.query_callers' |
  | 'code.query_callees' |
  | 'code.query_dependencies' |
  | 'code.analyze_impact' |
  | 'code.get_read_context' |
  | 'code.affected_cross_tier' |
  | 'code.find_by_imports' |
  | 'code.dead_code' |
  | 'code.parameter_flow' |
  | 'code.change_classify' |
  | 'code.mining_history' |
  | 'code.mining_history_file' |
  | 'code.search_git_history' |
  | 'code.branch_rescan' |
  | 'code.get_edit_context' |
  | 'code.compare_revisions' |
  | 'code.invalidate_revision' |
  | 'compile.compile' |
  | 'compile.memory_consolidate' |
  | 'document.ingest' |
  | 'document.reindex' |
  | 'document.set_tags' |
  | 'document.batch_set_tags' |
  | 'document.set_attrs' |
  | 'document.get_ingest_job' |
  | 'document.cancel_ingest_job' |
  | 'document.get_document' |
  | 'document.parse_preview' |
  | 'document.search' |
  | 'document.extract_requirements' |
  | 'document.extract_relations' |
  | 'document.review_requirement' |
  | 'document.list_requirements' |
  | 'document.verify_consistency' |
  | 'document.compare_revisions' |
  | 'document.invalidate_revision' |
  | 'document.get_source_span' |
  | 'document.describe_media' |
  | 'memory.open_agent_scope' |
  | 'memory.close_agent_scope' |
  | 'memory.put_working_block' |
  | 'memory.list_working_blocks' |
  | 'memory.remove_working_block' |
  | 'memory.store_episode' |
  | 'memory.search' |
  | 'memory.retrieve' |
  | 'memory.update_revision' |
  | 'memory.propose_fact' |
  | 'memory.code_link' |
  | 'memory.code_unlink' |
  | 'memory.validity_set' |
  | 'memory.recall_policy_set' |
  | 'memory.merge_gate' |
  | 'memory.remember' |
  | 'memory.session_auto_commit_policy_set' |
  | 'memory.verify_fact' |
  | 'memory.find_conflicts' |
  | 'memory.fold' |
  | 'memory.page_out' |
  | 'memory.page_in' |
  | 'memory.begin_reconsolidation' |
  | 'memory.commit_reconsolidation' |
  | 'memory.consolidate' |
  | 'memory.get_consolidation_job' |
  | 'memory.register_procedure_candidate' |
  | 'memory.review_procedure' |
  | 'memory.record_procedure_outcome' |
  | 'memory.forget' |
  | 'memory.evaluate_eviction' |
  | 'memory.get_budget' |
  | 'memory.chat' |
  | 'traceability.propose_link' |
  | 'traceability.validate_link' |
  | 'traceability.accept_link' |
  | 'traceability.revoke_link' |
  | 'traceability.get_link' |
  | 'traceability.list_links' |
  | 'traceability.query_coverage' |
  | 'traceability.analyze_change_impact' |
  | 'traceability.find_design_gaps' |
  | 'traceability.compare_revisions' |
  | 'traceability.explain_with_evidence' |
  | 'traceability.revalidate_stale' |
  | 'traceability.get_revalidation_job' |
  | 'traceability.revalidation_policy_set' |
  | 'traceability.derivation_record' |
  | 'traceability.derivation_get' |
  | 'traceability.design_verify' |
  | 'system.capabilities' |
  | 'system.get_operation' |
  | 'system.get_job' |
  | 'system.cancel_job' |
  | 'system.reindex' |
  | 'code.get_ai_context' |
  | 'code.get_curated_context' |
  | 'code.analyze_complexity' |
  | 'code.find_circular_deps' |
  | 'code.find_hot_paths' |
  | 'code.find_dead_imports' |
  | 'code.get_module_summary' |
  | 'code.search_by_pattern' |
  | 'code.search_by_error' |
  | 'code.find_by_signature' |
  | 'code.find_entry_points' |
  | 'code.find_related_tests' |
  | 'code.index_files' |
  | 'code.parse_file' |
  | 'code.pr_context' |
  | 'document.list_doc_sources' |
  | 'document.generate_architecture_doc' |
  | 'document.design_gaps' |
  | 'document.verify_design' |
  | 'pro.analyze_coupling' |
  | 'pro.find_unused_code' |
  | 'pro.find_duplicates' |
  | 'pro.find_similar' |
  | 'pro.cluster_symbols' |
  | 'pro.compare_symbols' |
  | 'pro.cross_project_search' |
  | 'pro.mine_git_history' |
  | 'pro.mine_git_history_for_file' |
  | 'pro.search_git_history' |
  | 'pro.scan_security' |
  | 'pro.security_control_flow' |
  | 'pro.security_trace_data_flow' |
  | 'pro.security_generate_sbom' |
  | 'pro.security_audit_deps' |
  | 'pro.security_check_unchecked_returns' |
  | 'pro.security_check_resource_leaks' |
  | 'pro.security_check_misconfig' |
  | 'pro.security_check_input_validation' |
  | 'pro.security_check_error_exposure' |
  | 'pro.security_scan_iac' |
  | 'pro.security_check_licenses' |
  | 'pro.security_check_secrets_entropy' |
  | 'pro.security_detect_injection' |
  | 'pro.security_check_search_path' |
  | 'pro.security_check_crypto' |
  | 'pro.security_check_default_crypto' |
  | 'pro.security_check_encoding_mismatch' |
  | 'pro.security_check_jwt_completeness' |
  | 'pro.security_check_trust_anchor_source' |
  | 'pro.security_export_sarif' |
  | 'pro.security_orchestrated_scan' |
  | 'pro.security_codeql_warmup' |
  | 'pro.security_check_integer_overflow' |
  | 'pro.security_check_null_deref' |
  | 'pro.security_check_ssrf' |
  | 'pro.security_check_idor' |
  | 'pro.security_check_fail_open_verify' |
  | 'pro.security_check_fd_path_asymmetry' |
  | 'pro.security_check_path_join_absolute_rhs' |
  | 'pro.security_check_rest_handler_missing_auth' |
  | 'code.find_implementors' |
  | 'code.traverse' |
  | 'code.get_detailed_symbol' |
  | 'code.index_directory' |
  | 'code.export_graph' |
  | 'code.find_importers' |
  | 'document.remove_source' |
  | 'memory.context' |
  | 'memory.list' |
  | 'memory.stats' |
  | 'system.metrics' |
  | 'system.storage_status' |
  | 'memory.session_append' |
  | 'memory.session_get' |
  | 'memory.session_list' |
  | 'memory.session_commit' |
  | 'memory.session_delete' |
  | 'memory.extract' |
  | 'memory.review_extraction' |
  | 'memory.diff' |
  | 'system.list_jobs' |
  | 'system.run_job' |
  | 'system.run_tool' |
  | 'memory.refresh_summary' |
  | 'memory.user_signal_record' |
  | 'memory.privacy_upsert' |
  | 'memory.privacy_get' |
  | 'memory.privacy_activate' |
  | 'memory.privacy_scan' |
  | 'memory.compile_context' |
  | 'memory.skill_register' |
  | 'memory.skill_list' |
  | 'memory.skill_get' |
  | 'memory.skill_find' |
  | 'memory.skill_validate' |
  | 'memory.skill_audit' |
  | 'memory.rule_compile' |
  | 'memory.rule_search' |
  | 'system.namespace_ls' |
  | 'system.namespace_tree' |
  | 'system.namespace_stat' |
  | 'system.namespace_grep' |
  | 'system.account_create' |
  | 'system.account_list' |
  | 'system.user_create' |
  | 'system.user_list' |
  | 'system.acl_grant' |
  | 'system.acl_revoke' |
  | 'system.group_create' |
  | 'system.group_list' |
  | 'system.group_delete' |
  | 'system.group_members' |
  | 'system.template_list' |
  | 'system.template_get' |
  | 'system.template_publish' |
  | 'system.template_delete' |
  | 'system.user_freeze' |
  | 'system.key_issue' |
  | 'system.key_revoke' |
  | 'system.pack_export' |
  | 'system.pack_import' |
  | 'system.snapshot_commit' |
  | 'system.snapshot_diff' |
  | 'system.snapshot_restore' |
  | 'system.snapshot_ignore_rules' |
  | 'system.snapshot_log' |
  | 'system.snapshot_versions' |
  | 'system.snapshot_show' |
  | 'system.snapshot_diff_paths' |
  | 'code.list_routes' |
  | 'code.graph_status' |
  | 'document.watch' |
  | 'document.unwatch' |
  | 'document.download' |
  | 'document.watch_list' |
  | 'document.layers' |
  | 'memory.import_history' |
  | 'memory.layers' |
  | 'namespace.write' |
  | 'namespace.edit' |
  | 'namespace.acl_get' |
  | 'namespace.acl_set' |
  | 'namespace.render_path_vars' |
  | 'namespace.glob' |
  | 'namespace.abstract_generate' |
  | 'namespace.abstract_status' |
  | 'namespace.bootstrap_inject' |
  | 'namespace.move' |
  | 'namespace.remove' |
  | 'namespace.copy' |
  | 'namespace.mkdir' |
  | 'namespace.set_attrs' |
  | 'namespace.get_attrs' |
  | 'namespace.resolve' |
  | 'namespace.classify' |
  | 'namespace.relative' |
  | 'kanban.board_create' |
  | 'kanban.board_list' |
  | 'kanban.card_create' |
  | 'kanban.card_get' |
  | 'kanban.card_transition' |
  | 'live.register' |
  | 'live.unregister' |
  | 'live.list' |
  | 'live.status' |
  | 'live.sync' |
  | 'live.find' |
  | 'live.invoke' |
  | 'live.mount' |
  | 'live.unmount' |
  | 'live.mounts' |
  | 'peers.share' |
  | 'peers.list' |
  | 'peers.revoke' |
  | 'peers.status' |
  | 'gateway.upstream_create' |
  | 'gateway.upstream_list' |
  | 'gateway.upstream_get' |
  | 'gateway.upstream_update' |
  | 'gateway.upstream_delete' |
  | 'gateway.upstream_test' |
  | 'gateway.upstream_import_vlm' |
  | 'gateway.profile_upsert' |
  | 'gateway.profile_list' |
  | 'gateway.profile_get' |
  | 'gateway.profile_delete' |
  | 'gateway.overview' |
  | 'gateway.key_issue' |
  | 'gateway.key_list' |
  | 'gateway.key_revoke' |
  | 'gateway.key_capture_reset' |
  | 'gateway.logs' |
  | 'gateway.data_purge' |
  | 'oauth.client_register' |
  | 'oauth.client_list' |
  | 'oauth.authorize' |
  | 'oauth.token' |
  | 'oauth.verify' |
  | 'skill.create' |
  | 'skill.update' |
  | 'skill.remove' |
  | 'skill.list' |
  | 'skill.read' |
  | 'mcp_tool.register' |
  | 'mcp_tool.find' |
  | 'mcp_tool.invoke' |
  | 'mcp_tool.unregister' |
  | 'gateway.recall_policy_set' |
  | 'gateway.replay' |
  | 'gateway.save' |
  | 'gateway.compact' |
  | 'hooks.ingest_source' |
  | 'code.list_file_tree' |
  | 'code.control_flow' |
  | 'namespace.read' |
  | 'gateway.new_context' |
  | 'gateway.context_remaining' |
  | 'system.health' |
  | 'system.daemon' |
  | 'system.unlock_index' |
  | 'system.telemetry' |
  | 'system.upgrade' |
  | 'system.uninit' |
  | 'system.update_configuration' |
  | 'system.parser_metrics' |
  | 'system.llm_config_get' |
  | 'system.llm_config_set' |
  | 'system.db_config_get' |
  | 'system.db_config_set' |
  | 'system.config_get' |
  | 'system.config_set' |
  | 'hooks.prompt_inject' |
  | 'database.connect' |
  | 'database.disconnect' |
  | 'database.connections' |
  | 'database.profile' |
  | 'database.query' |
  | 'database.generate';

export interface OperationSpec {
  readonly id: OperationId;
  readonly uri: string;
  readonly mcp: string;
  readonly scopes: readonly string[];
  readonly idempotency: 'required' | 'not_required';
}

export const OPERATIONS: readonly OperationSpec[] = [
  { id: 'code.analyze_repository', uri: 'ukma.code.analyze_repository.v1', mcp: 'ukma_code_analyze_repository_v1', scopes: ['code:index'], idempotency: 'required' },
  { id: 'code.get_analysis_job', uri: 'ukma.code.get_analysis_job.v1', mcp: 'ukma_code_get_analysis_job_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.cancel_analysis_job', uri: 'ukma.code.cancel_analysis_job.v1', mcp: 'ukma_code_cancel_analysis_job_v1', scopes: ['code:index'], idempotency: 'required' },
  { id: 'code.get_symbol', uri: 'ukma.code.get_symbol.v1', mcp: 'ukma_code_get_symbol_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_symbols', uri: 'ukma.code.find_symbols.v1', mcp: 'ukma_code_find_symbols_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_references', uri: 'ukma.code.find_references.v1', mcp: 'ukma_code_find_references_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.query_callers', uri: 'ukma.code.query_callers.v1', mcp: 'ukma_code_query_callers_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.query_callees', uri: 'ukma.code.query_callees.v1', mcp: 'ukma_code_query_callees_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.query_dependencies', uri: 'ukma.code.query_dependencies.v1', mcp: 'ukma_code_query_dependencies_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.analyze_impact', uri: 'ukma.code.analyze_impact.v1', mcp: 'ukma_code_analyze_impact_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.get_read_context', uri: 'ukma.code.get_read_context.v1', mcp: 'ukma_code_get_read_context_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.affected_cross_tier', uri: 'ukma.code.affected_cross_tier.v1', mcp: 'ukma_code_affected_cross_tier_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_by_imports', uri: 'ukma.code.find_by_imports.v1', mcp: 'ukma_code_find_by_imports_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.dead_code', uri: 'ukma.code.dead_code.v1', mcp: 'ukma_code_dead_code_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.parameter_flow', uri: 'ukma.code.parameter_flow.v1', mcp: 'ukma_code_parameter_flow_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.change_classify', uri: 'ukma.code.change_classify.v1', mcp: 'ukma_code_change_classify_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.mining_history', uri: 'ukma.code.mining_history.v1', mcp: 'ukma_code_mining_history_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.mining_history_file', uri: 'ukma.code.mining_history_file.v1', mcp: 'ukma_code_mining_history_file_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.search_git_history', uri: 'ukma.code.search_git_history.v1', mcp: 'ukma_code_search_git_history_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.branch_rescan', uri: 'ukma.code.branch_rescan.v1', mcp: 'ukma_code_branch_rescan_v1', scopes: ['code:index'], idempotency: 'required' },
  { id: 'code.get_edit_context', uri: 'ukma.code.get_edit_context.v1', mcp: 'ukma_code_get_edit_context_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.compare_revisions', uri: 'ukma.code.compare_revisions.v1', mcp: 'ukma_code_compare_revisions_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.invalidate_revision', uri: 'ukma.code.invalidate_revision.v1', mcp: 'ukma_code_invalidate_revision_v1', scopes: ['code:index_admin'], idempotency: 'required' },
  { id: 'compile.compile', uri: 'ukma.compile.compile.v1', mcp: 'ukma_compile_compile_v1', scopes: ['compile:write'], idempotency: 'required' },
  { id: 'compile.memory_consolidate', uri: 'ukma.compile.memory_consolidate.v1', mcp: 'ukma_compile_memory_consolidate_v1', scopes: ['compile:write'], idempotency: 'required' },
  { id: 'document.ingest', uri: 'ukma.document.ingest.v1', mcp: 'ukma_document_ingest_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.reindex', uri: 'ukma.document.reindex.v1', mcp: 'ukma_document_reindex_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.set_tags', uri: 'ukma.document.set_tags.v1', mcp: 'ukma_document_set_tags_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.batch_set_tags', uri: 'ukma.document.batch_set_tags.v1', mcp: 'ukma_document_batch_set_tags_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.set_attrs', uri: 'ukma.document.set_attrs.v1', mcp: 'ukma_document_set_attrs_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.get_ingest_job', uri: 'ukma.document.get_ingest_job.v1', mcp: 'ukma_document_get_ingest_job_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.cancel_ingest_job', uri: 'ukma.document.cancel_ingest_job.v1', mcp: 'ukma_document_cancel_ingest_job_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.get_document', uri: 'ukma.document.get_document.v1', mcp: 'ukma_document_get_document_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.parse_preview', uri: 'ukma.document.parse_preview.v1', mcp: 'ukma_document_parse_preview_v1', scopes: ['document:analyze'], idempotency: 'not_required' },
  { id: 'document.search', uri: 'ukma.document.search.v1', mcp: 'ukma_document_search_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.extract_requirements', uri: 'ukma.document.extract_requirements.v1', mcp: 'ukma_document_extract_requirements_v1', scopes: ['document:analyze'], idempotency: 'required' },
  { id: 'document.extract_relations', uri: 'ukma.document.extract_relations.v1', mcp: 'ukma_document_extract_relations_v1', scopes: ['document:analyze'], idempotency: 'required' },
  { id: 'document.review_requirement', uri: 'ukma.document.review_requirement.v1', mcp: 'ukma_document_review_requirement_v1', scopes: ['document:review'], idempotency: 'required' },
  { id: 'document.list_requirements', uri: 'ukma.document.list_requirements.v1', mcp: 'ukma_document_list_requirements_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.verify_consistency', uri: 'ukma.document.verify_consistency.v1', mcp: 'ukma_document_verify_consistency_v1', scopes: ['document:analyze'], idempotency: 'not_required' },
  { id: 'document.compare_revisions', uri: 'ukma.document.compare_revisions.v1', mcp: 'ukma_document_compare_revisions_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.invalidate_revision', uri: 'ukma.document.invalidate_revision.v1', mcp: 'ukma_document_invalidate_revision_v1', scopes: ['document:index_admin'], idempotency: 'required' },
  { id: 'document.get_source_span', uri: 'ukma.document.get_source_span.v1', mcp: 'ukma_document_get_source_span_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.describe_media', uri: 'ukma.document.describe_media.v1', mcp: 'ukma_document_describe_media_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'memory.open_agent_scope', uri: 'ukma.memory.open_agent_scope.v1', mcp: 'ukma_memory_open_agent_scope_v1', scopes: ['memory:delegate'], idempotency: 'required' },
  { id: 'memory.close_agent_scope', uri: 'ukma.memory.close_agent_scope.v1', mcp: 'ukma_memory_close_agent_scope_v1', scopes: ['memory:delegate'], idempotency: 'required' },
  { id: 'memory.put_working_block', uri: 'ukma.memory.put_working_block.v1', mcp: 'ukma_memory_put_working_block_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.list_working_blocks', uri: 'ukma.memory.list_working_blocks.v1', mcp: 'ukma_memory_list_working_blocks_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.remove_working_block', uri: 'ukma.memory.remove_working_block.v1', mcp: 'ukma_memory_remove_working_block_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.store_episode', uri: 'ukma.memory.store_episode.v1', mcp: 'ukma_memory_store_episode_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.search', uri: 'ukma.memory.search.v1', mcp: 'ukma_memory_search_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.retrieve', uri: 'ukma.memory.retrieve.v1', mcp: 'ukma_memory_retrieve_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.update_revision', uri: 'ukma.memory.update_revision.v1', mcp: 'ukma_memory_update_revision_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.propose_fact', uri: 'ukma.memory.propose_fact.v1', mcp: 'ukma_memory_propose_fact_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.code_link', uri: 'ukma.memory.code_link.v1', mcp: 'ukma_memory_code_link_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.code_unlink', uri: 'ukma.memory.code_unlink.v1', mcp: 'ukma_memory_code_unlink_v1', scopes: ['memory:forget'], idempotency: 'required' },
  { id: 'memory.validity_set', uri: 'ukma.memory.validity_set.v1', mcp: 'ukma_memory_validity_set_v1', scopes: ['memory:review'], idempotency: 'required' },
  { id: 'memory.recall_policy_set', uri: 'ukma.memory.recall_policy_set.v1', mcp: 'ukma_memory_recall_policy_set_v1', scopes: ['memory:manage'], idempotency: 'required' },
  { id: 'memory.merge_gate', uri: 'ukma.memory.merge_gate.v1', mcp: 'ukma_memory_merge_gate_v1', scopes: ['memory:consolidate'], idempotency: 'not_required' },
  { id: 'memory.remember', uri: 'ukma.memory.remember.v1', mcp: 'ukma_memory_remember_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.session_auto_commit_policy_set', uri: 'ukma.memory.session_auto_commit_policy_set.v1', mcp: 'ukma_memory_session_auto_commit_policy_set_v1', scopes: ['memory:session_manage'], idempotency: 'required' },
  { id: 'memory.verify_fact', uri: 'ukma.memory.verify_fact.v1', mcp: 'ukma_memory_verify_fact_v1', scopes: ['memory:review'], idempotency: 'required' },
  { id: 'memory.find_conflicts', uri: 'ukma.memory.find_conflicts.v1', mcp: 'ukma_memory_find_conflicts_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.fold', uri: 'ukma.memory.fold.v1', mcp: 'ukma_memory_fold_v1', scopes: ['memory:fold'], idempotency: 'required' },
  { id: 'memory.page_out', uri: 'ukma.memory.page_out.v1', mcp: 'ukma_memory_page_out_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.page_in', uri: 'ukma.memory.page_in.v1', mcp: 'ukma_memory_page_in_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.begin_reconsolidation', uri: 'ukma.memory.begin_reconsolidation.v1', mcp: 'ukma_memory_begin_reconsolidation_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.commit_reconsolidation', uri: 'ukma.memory.commit_reconsolidation.v1', mcp: 'ukma_memory_commit_reconsolidation_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.consolidate', uri: 'ukma.memory.consolidate.v1', mcp: 'ukma_memory_consolidate_v1', scopes: ['memory:consolidate'], idempotency: 'required' },
  { id: 'memory.get_consolidation_job', uri: 'ukma.memory.get_consolidation_job.v1', mcp: 'ukma_memory_get_consolidation_job_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.register_procedure_candidate', uri: 'ukma.memory.register_procedure_candidate.v1', mcp: 'ukma_memory_register_procedure_candidate_v1', scopes: ['memory:procedure_write'], idempotency: 'required' },
  { id: 'memory.review_procedure', uri: 'ukma.memory.review_procedure.v1', mcp: 'ukma_memory_review_procedure_v1', scopes: ['memory:procedure_review'], idempotency: 'required' },
  { id: 'memory.record_procedure_outcome', uri: 'ukma.memory.record_procedure_outcome.v1', mcp: 'ukma_memory_record_procedure_outcome_v1', scopes: ['memory:procedure_write'], idempotency: 'required' },
  { id: 'memory.forget', uri: 'ukma.memory.forget.v1', mcp: 'ukma_memory_forget_v1', scopes: ['memory:forget'], idempotency: 'required' },
  { id: 'memory.evaluate_eviction', uri: 'ukma.memory.evaluate_eviction.v1', mcp: 'ukma_memory_evaluate_eviction_v1', scopes: ['memory:manage'], idempotency: 'not_required' },
  { id: 'memory.get_budget', uri: 'ukma.memory.get_budget.v1', mcp: 'ukma_memory_get_budget_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.chat', uri: 'ukma.memory.chat.v1', mcp: 'ukma_memory_chat_v1', scopes: ['memory:read'], idempotency: 'required' },
  { id: 'traceability.propose_link', uri: 'ukma.traceability.propose_link.v1', mcp: 'ukma_traceability_propose_link_v1', scopes: ['trace:write'], idempotency: 'required' },
  { id: 'traceability.validate_link', uri: 'ukma.traceability.validate_link.v1', mcp: 'ukma_traceability_validate_link_v1', scopes: ['trace:verify'], idempotency: 'required' },
  { id: 'traceability.accept_link', uri: 'ukma.traceability.accept_link.v1', mcp: 'ukma_traceability_accept_link_v1', scopes: ['trace:approve'], idempotency: 'required' },
  { id: 'traceability.revoke_link', uri: 'ukma.traceability.revoke_link.v1', mcp: 'ukma_traceability_revoke_link_v1', scopes: ['trace:approve'], idempotency: 'required' },
  { id: 'traceability.get_link', uri: 'ukma.traceability.get_link.v1', mcp: 'ukma_traceability_get_link_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.list_links', uri: 'ukma.traceability.list_links.v1', mcp: 'ukma_traceability_list_links_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.query_coverage', uri: 'ukma.traceability.query_coverage.v1', mcp: 'ukma_traceability_query_coverage_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.analyze_change_impact', uri: 'ukma.traceability.analyze_change_impact.v1', mcp: 'ukma_traceability_analyze_change_impact_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.find_design_gaps', uri: 'ukma.traceability.find_design_gaps.v1', mcp: 'ukma_traceability_find_design_gaps_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.compare_revisions', uri: 'ukma.traceability.compare_revisions.v1', mcp: 'ukma_traceability_compare_revisions_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.explain_with_evidence', uri: 'ukma.traceability.explain_with_evidence.v1', mcp: 'ukma_traceability_explain_with_evidence_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.revalidate_stale', uri: 'ukma.traceability.revalidate_stale.v1', mcp: 'ukma_traceability_revalidate_stale_v1', scopes: ['trace:verify'], idempotency: 'required' },
  { id: 'traceability.get_revalidation_job', uri: 'ukma.traceability.get_revalidation_job.v1', mcp: 'ukma_traceability_get_revalidation_job_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.revalidation_policy_set', uri: 'ukma.traceability.revalidation_policy_set.v1', mcp: 'ukma_traceability_revalidation_policy_set_v1', scopes: ['trace:approve'], idempotency: 'required' },
  { id: 'traceability.derivation_record', uri: 'ukma.traceability.derivation_record.v1', mcp: 'ukma_traceability_derivation_record_v1', scopes: ['trace:approve'], idempotency: 'required' },
  { id: 'traceability.derivation_get', uri: 'ukma.traceability.derivation_get.v1', mcp: 'ukma_traceability_derivation_get_v1', scopes: ['trace:read'], idempotency: 'not_required' },
  { id: 'traceability.design_verify', uri: 'ukma.traceability.design_verify.v1', mcp: 'ukma_traceability_design_verify_v1', scopes: ['trace:read', 'trace:write'], idempotency: 'not_required' },
  { id: 'system.capabilities', uri: 'ukma.system.capabilities.v1', mcp: 'ukma_system_capabilities_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.get_operation', uri: 'ukma.system.get_operation.v1', mcp: 'ukma_system_get_operation_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.get_job', uri: 'ukma.system.get_job.v1', mcp: 'ukma_system_get_job_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.cancel_job', uri: 'ukma.system.cancel_job.v1', mcp: 'ukma_system_cancel_job_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.reindex', uri: 'ukma.system.reindex.v1', mcp: 'ukma_system_reindex_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'code.get_ai_context', uri: 'ukma.code.get_ai_context.v1', mcp: 'ukma_code_get_ai_context_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.get_curated_context', uri: 'ukma.code.get_curated_context.v1', mcp: 'ukma_code_get_curated_context_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.analyze_complexity', uri: 'ukma.code.analyze_complexity.v1', mcp: 'ukma_code_analyze_complexity_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_circular_deps', uri: 'ukma.code.find_circular_deps.v1', mcp: 'ukma_code_find_circular_deps_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_hot_paths', uri: 'ukma.code.find_hot_paths.v1', mcp: 'ukma_code_find_hot_paths_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_dead_imports', uri: 'ukma.code.find_dead_imports.v1', mcp: 'ukma_code_find_dead_imports_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.get_module_summary', uri: 'ukma.code.get_module_summary.v1', mcp: 'ukma_code_get_module_summary_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.search_by_pattern', uri: 'ukma.code.search_by_pattern.v1', mcp: 'ukma_code_search_by_pattern_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.search_by_error', uri: 'ukma.code.search_by_error.v1', mcp: 'ukma_code_search_by_error_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_by_signature', uri: 'ukma.code.find_by_signature.v1', mcp: 'ukma_code_find_by_signature_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_entry_points', uri: 'ukma.code.find_entry_points.v1', mcp: 'ukma_code_find_entry_points_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_related_tests', uri: 'ukma.code.find_related_tests.v1', mcp: 'ukma_code_find_related_tests_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.index_files', uri: 'ukma.code.index_files.v1', mcp: 'ukma_code_index_files_v1', scopes: ['code:index'], idempotency: 'required' },
  { id: 'code.parse_file', uri: 'ukma.code.parse_file.v1', mcp: 'ukma_code_parse_file_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.pr_context', uri: 'ukma.code.pr_context.v1', mcp: 'ukma_code_pr_context_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'document.list_doc_sources', uri: 'ukma.document.list_doc_sources.v1', mcp: 'ukma_document_list_doc_sources_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.generate_architecture_doc', uri: 'ukma.document.generate_architecture_doc.v1', mcp: 'ukma_document_generate_architecture_doc_v1', scopes: ['document:analyze'], idempotency: 'not_required' },
  { id: 'document.design_gaps', uri: 'ukma.document.design_gaps.v1', mcp: 'ukma_document_design_gaps_v1', scopes: ['document:analyze'], idempotency: 'not_required' },
  { id: 'document.verify_design', uri: 'ukma.document.verify_design.v1', mcp: 'ukma_document_verify_design_v1', scopes: ['document:analyze'], idempotency: 'not_required' },
  { id: 'pro.analyze_coupling', uri: 'ukma.pro.analyze_coupling.v1', mcp: 'ukma_pro_analyze_coupling_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.find_unused_code', uri: 'ukma.pro.find_unused_code.v1', mcp: 'ukma_pro_find_unused_code_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.find_duplicates', uri: 'ukma.pro.find_duplicates.v1', mcp: 'ukma_pro_find_duplicates_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.find_similar', uri: 'ukma.pro.find_similar.v1', mcp: 'ukma_pro_find_similar_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.cluster_symbols', uri: 'ukma.pro.cluster_symbols.v1', mcp: 'ukma_pro_cluster_symbols_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.compare_symbols', uri: 'ukma.pro.compare_symbols.v1', mcp: 'ukma_pro_compare_symbols_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.cross_project_search', uri: 'ukma.pro.cross_project_search.v1', mcp: 'ukma_pro_cross_project_search_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.mine_git_history', uri: 'ukma.pro.mine_git_history.v1', mcp: 'ukma_pro_mine_git_history_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.mine_git_history_for_file', uri: 'ukma.pro.mine_git_history_for_file.v1', mcp: 'ukma_pro_mine_git_history_for_file_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.search_git_history', uri: 'ukma.pro.search_git_history.v1', mcp: 'ukma_pro_search_git_history_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.scan_security', uri: 'ukma.pro.scan_security.v1', mcp: 'ukma_pro_scan_security_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_control_flow', uri: 'ukma.pro.security_control_flow.v1', mcp: 'ukma_pro_security_control_flow_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_trace_data_flow', uri: 'ukma.pro.security_trace_data_flow.v1', mcp: 'ukma_pro_security_trace_data_flow_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_generate_sbom', uri: 'ukma.pro.security_generate_sbom.v1', mcp: 'ukma_pro_security_generate_sbom_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_audit_deps', uri: 'ukma.pro.security_audit_deps.v1', mcp: 'ukma_pro_security_audit_deps_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_unchecked_returns', uri: 'ukma.pro.security_check_unchecked_returns.v1', mcp: 'ukma_pro_security_check_unchecked_returns_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_resource_leaks', uri: 'ukma.pro.security_check_resource_leaks.v1', mcp: 'ukma_pro_security_check_resource_leaks_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_misconfig', uri: 'ukma.pro.security_check_misconfig.v1', mcp: 'ukma_pro_security_check_misconfig_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_input_validation', uri: 'ukma.pro.security_check_input_validation.v1', mcp: 'ukma_pro_security_check_input_validation_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_error_exposure', uri: 'ukma.pro.security_check_error_exposure.v1', mcp: 'ukma_pro_security_check_error_exposure_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_scan_iac', uri: 'ukma.pro.security_scan_iac.v1', mcp: 'ukma_pro_security_scan_iac_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_licenses', uri: 'ukma.pro.security_check_licenses.v1', mcp: 'ukma_pro_security_check_licenses_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_secrets_entropy', uri: 'ukma.pro.security_check_secrets_entropy.v1', mcp: 'ukma_pro_security_check_secrets_entropy_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_detect_injection', uri: 'ukma.pro.security_detect_injection.v1', mcp: 'ukma_pro_security_detect_injection_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_search_path', uri: 'ukma.pro.security_check_search_path.v1', mcp: 'ukma_pro_security_check_search_path_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_crypto', uri: 'ukma.pro.security_check_crypto.v1', mcp: 'ukma_pro_security_check_crypto_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_default_crypto', uri: 'ukma.pro.security_check_default_crypto.v1', mcp: 'ukma_pro_security_check_default_crypto_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_encoding_mismatch', uri: 'ukma.pro.security_check_encoding_mismatch.v1', mcp: 'ukma_pro_security_check_encoding_mismatch_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_jwt_completeness', uri: 'ukma.pro.security_check_jwt_completeness.v1', mcp: 'ukma_pro_security_check_jwt_completeness_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_trust_anchor_source', uri: 'ukma.pro.security_check_trust_anchor_source.v1', mcp: 'ukma_pro_security_check_trust_anchor_source_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_export_sarif', uri: 'ukma.pro.security_export_sarif.v1', mcp: 'ukma_pro_security_export_sarif_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_orchestrated_scan', uri: 'ukma.pro.security_orchestrated_scan.v1', mcp: 'ukma_pro_security_orchestrated_scan_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_codeql_warmup', uri: 'ukma.pro.security_codeql_warmup.v1', mcp: 'ukma_pro_security_codeql_warmup_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_integer_overflow', uri: 'ukma.pro.security_check_integer_overflow.v1', mcp: 'ukma_pro_security_check_integer_overflow_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_null_deref', uri: 'ukma.pro.security_check_null_deref.v1', mcp: 'ukma_pro_security_check_null_deref_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_ssrf', uri: 'ukma.pro.security_check_ssrf.v1', mcp: 'ukma_pro_security_check_ssrf_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_idor', uri: 'ukma.pro.security_check_idor.v1', mcp: 'ukma_pro_security_check_idor_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_fail_open_verify', uri: 'ukma.pro.security_check_fail_open_verify.v1', mcp: 'ukma_pro_security_check_fail_open_verify_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_fd_path_asymmetry', uri: 'ukma.pro.security_check_fd_path_asymmetry.v1', mcp: 'ukma_pro_security_check_fd_path_asymmetry_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_path_join_absolute_rhs', uri: 'ukma.pro.security_check_path_join_absolute_rhs.v1', mcp: 'ukma_pro_security_check_path_join_absolute_rhs_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'pro.security_check_rest_handler_missing_auth', uri: 'ukma.pro.security_check_rest_handler_missing_auth.v1', mcp: 'ukma_pro_security_check_rest_handler_missing_auth_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_implementors', uri: 'ukma.code.find_implementors.v1', mcp: 'ukma_code_find_implementors_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.traverse', uri: 'ukma.code.traverse.v1', mcp: 'ukma_code_traverse_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.get_detailed_symbol', uri: 'ukma.code.get_detailed_symbol.v1', mcp: 'ukma_code_get_detailed_symbol_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.index_directory', uri: 'ukma.code.index_directory.v1', mcp: 'ukma_code_index_directory_v1', scopes: ['code:index'], idempotency: 'required' },
  { id: 'code.export_graph', uri: 'ukma.code.export_graph.v1', mcp: 'ukma_code_export_graph_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.find_importers', uri: 'ukma.code.find_importers.v1', mcp: 'ukma_code_find_importers_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'document.remove_source', uri: 'ukma.document.remove_source.v1', mcp: 'ukma_document_remove_source_v1', scopes: ['document:index_admin'], idempotency: 'required' },
  { id: 'memory.context', uri: 'ukma.memory.context.v1', mcp: 'ukma_memory_context_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.list', uri: 'ukma.memory.list.v1', mcp: 'ukma_memory_list_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.stats', uri: 'ukma.memory.stats.v1', mcp: 'ukma_memory_stats_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'system.metrics', uri: 'ukma.system.metrics.v1', mcp: 'ukma_system_metrics_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.storage_status', uri: 'ukma.system.storage_status.v1', mcp: 'ukma_system_storage_status_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'memory.session_append', uri: 'ukma.memory.session_append.v1', mcp: 'ukma_memory_session_append_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.session_get', uri: 'ukma.memory.session_get.v1', mcp: 'ukma_memory_session_get_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.session_list', uri: 'ukma.memory.session_list.v1', mcp: 'ukma_memory_session_list_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.session_commit', uri: 'ukma.memory.session_commit.v1', mcp: 'ukma_memory_session_commit_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.session_delete', uri: 'ukma.memory.session_delete.v1', mcp: 'ukma_memory_session_delete_v1', scopes: ['memory:session_manage'], idempotency: 'required' },
  { id: 'memory.extract', uri: 'ukma.memory.extract.v1', mcp: 'ukma_memory_extract_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.review_extraction', uri: 'ukma.memory.review_extraction.v1', mcp: 'ukma_memory_review_extraction_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.diff', uri: 'ukma.memory.diff.v1', mcp: 'ukma_memory_diff_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'system.list_jobs', uri: 'ukma.system.list_jobs.v1', mcp: 'ukma_system_list_jobs_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.run_job', uri: 'ukma.system.run_job.v1', mcp: 'ukma_system_run_job_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.run_tool', uri: 'ukma.system.run_tool.v1', mcp: 'ukma_system_run_tool_v1', scopes: ['system:manage'], idempotency: 'not_required' },
  { id: 'memory.refresh_summary', uri: 'ukma.memory.refresh_summary.v1', mcp: 'ukma_memory_refresh_summary_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.user_signal_record', uri: 'ukma.memory.user_signal_record.v1', mcp: 'ukma_memory_user_signal_record_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.privacy_upsert', uri: 'ukma.memory.privacy_upsert.v1', mcp: 'ukma_memory_privacy_upsert_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.privacy_get', uri: 'ukma.memory.privacy_get.v1', mcp: 'ukma_memory_privacy_get_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.privacy_activate', uri: 'ukma.memory.privacy_activate.v1', mcp: 'ukma_memory_privacy_activate_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.privacy_scan', uri: 'ukma.memory.privacy_scan.v1', mcp: 'ukma_memory_privacy_scan_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.compile_context', uri: 'ukma.memory.compile_context.v1', mcp: 'ukma_memory_compile_context_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.skill_register', uri: 'ukma.memory.skill_register.v1', mcp: 'ukma_memory_skill_register_v1', scopes: ['memory:procedure_write'], idempotency: 'required' },
  { id: 'memory.skill_list', uri: 'ukma.memory.skill_list.v1', mcp: 'ukma_memory_skill_list_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.skill_get', uri: 'ukma.memory.skill_get.v1', mcp: 'ukma_memory_skill_get_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.skill_find', uri: 'ukma.memory.skill_find.v1', mcp: 'ukma_memory_skill_find_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.skill_validate', uri: 'ukma.memory.skill_validate.v1', mcp: 'ukma_memory_skill_validate_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.skill_audit', uri: 'ukma.memory.skill_audit.v1', mcp: 'ukma_memory_skill_audit_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'memory.rule_compile', uri: 'ukma.memory.rule_compile.v1', mcp: 'ukma_memory_rule_compile_v1', scopes: ['memory:manage'], idempotency: 'required' },
  { id: 'memory.rule_search', uri: 'ukma.memory.rule_search.v1', mcp: 'ukma_memory_rule_search_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'system.namespace_ls', uri: 'ukma.system.namespace_ls.v1', mcp: 'ukma_system_namespace_ls_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.namespace_tree', uri: 'ukma.system.namespace_tree.v1', mcp: 'ukma_system_namespace_tree_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.namespace_stat', uri: 'ukma.system.namespace_stat.v1', mcp: 'ukma_system_namespace_stat_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.namespace_grep', uri: 'ukma.system.namespace_grep.v1', mcp: 'ukma_system_namespace_grep_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.account_create', uri: 'ukma.system.account_create.v1', mcp: 'ukma_system_account_create_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.account_list', uri: 'ukma.system.account_list.v1', mcp: 'ukma_system_account_list_v1', scopes: ['system:key_admin'], idempotency: 'not_required' },
  { id: 'system.user_create', uri: 'ukma.system.user_create.v1', mcp: 'ukma_system_user_create_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.user_list', uri: 'ukma.system.user_list.v1', mcp: 'ukma_system_user_list_v1', scopes: ['system:key_admin'], idempotency: 'not_required' },
  { id: 'system.acl_grant', uri: 'ukma.system.acl_grant.v1', mcp: 'ukma_system_acl_grant_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.acl_revoke', uri: 'ukma.system.acl_revoke.v1', mcp: 'ukma_system_acl_revoke_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.group_create', uri: 'ukma.system.group_create.v1', mcp: 'ukma_system_group_create_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.group_list', uri: 'ukma.system.group_list.v1', mcp: 'ukma_system_group_list_v1', scopes: ['system:key_admin'], idempotency: 'not_required' },
  { id: 'system.group_delete', uri: 'ukma.system.group_delete.v1', mcp: 'ukma_system_group_delete_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.group_members', uri: 'ukma.system.group_members.v1', mcp: 'ukma_system_group_members_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.template_list', uri: 'ukma.system.template_list.v1', mcp: 'ukma_system_template_list_v1', scopes: ['system:key_admin'], idempotency: 'not_required' },
  { id: 'system.template_get', uri: 'ukma.system.template_get.v1', mcp: 'ukma_system_template_get_v1', scopes: ['system:key_admin'], idempotency: 'not_required' },
  { id: 'system.template_publish', uri: 'ukma.system.template_publish.v1', mcp: 'ukma_system_template_publish_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.template_delete', uri: 'ukma.system.template_delete.v1', mcp: 'ukma_system_template_delete_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.user_freeze', uri: 'ukma.system.user_freeze.v1', mcp: 'ukma_system_user_freeze_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.key_issue', uri: 'ukma.system.key_issue.v1', mcp: 'ukma_system_key_issue_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.key_revoke', uri: 'ukma.system.key_revoke.v1', mcp: 'ukma_system_key_revoke_v1', scopes: ['system:key_admin'], idempotency: 'required' },
  { id: 'system.pack_export', uri: 'ukma.system.pack_export.v1', mcp: 'ukma_system_pack_export_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.pack_import', uri: 'ukma.system.pack_import.v1', mcp: 'ukma_system_pack_import_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.snapshot_commit', uri: 'ukma.system.snapshot_commit.v1', mcp: 'ukma_system_snapshot_commit_v1', scopes: ['system:snapshot'], idempotency: 'required' },
  { id: 'system.snapshot_diff', uri: 'ukma.system.snapshot_diff.v1', mcp: 'ukma_system_snapshot_diff_v1', scopes: ['system:snapshot'], idempotency: 'not_required' },
  { id: 'system.snapshot_restore', uri: 'ukma.system.snapshot_restore.v1', mcp: 'ukma_system_snapshot_restore_v1', scopes: ['system:snapshot'], idempotency: 'required' },
  { id: 'system.snapshot_ignore_rules', uri: 'ukma.system.snapshot_ignore_rules.v1', mcp: 'ukma_system_snapshot_ignore_rules_v1', scopes: ['system:snapshot'], idempotency: 'required' },
  { id: 'system.snapshot_log', uri: 'ukma.system.snapshot_log.v1', mcp: 'ukma_system_snapshot_log_v1', scopes: ['system:snapshot'], idempotency: 'not_required' },
  { id: 'system.snapshot_versions', uri: 'ukma.system.snapshot_versions.v1', mcp: 'ukma_system_snapshot_versions_v1', scopes: ['system:snapshot'], idempotency: 'not_required' },
  { id: 'system.snapshot_show', uri: 'ukma.system.snapshot_show.v1', mcp: 'ukma_system_snapshot_show_v1', scopes: ['system:snapshot'], idempotency: 'not_required' },
  { id: 'system.snapshot_diff_paths', uri: 'ukma.system.snapshot_diff_paths.v1', mcp: 'ukma_system_snapshot_diff_paths_v1', scopes: ['system:snapshot'], idempotency: 'not_required' },
  { id: 'code.list_routes', uri: 'ukma.code.list_routes.v1', mcp: 'ukma_code_list_routes_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.graph_status', uri: 'ukma.code.graph_status.v1', mcp: 'ukma_code_graph_status_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'document.watch', uri: 'ukma.document.watch.v1', mcp: 'ukma_document_watch_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.unwatch', uri: 'ukma.document.unwatch.v1', mcp: 'ukma_document_unwatch_v1', scopes: ['document:index'], idempotency: 'required' },
  { id: 'document.download', uri: 'ukma.document.download.v1', mcp: 'ukma_document_download_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.watch_list', uri: 'ukma.document.watch_list.v1', mcp: 'ukma_document_watch_list_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'document.layers', uri: 'ukma.document.layers.v1', mcp: 'ukma_document_layers_v1', scopes: ['document:read'], idempotency: 'not_required' },
  { id: 'memory.import_history', uri: 'ukma.memory.import_history.v1', mcp: 'ukma_memory_import_history_v1', scopes: ['memory:write'], idempotency: 'required' },
  { id: 'memory.layers', uri: 'ukma.memory.layers.v1', mcp: 'ukma_memory_layers_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'namespace.write', uri: 'ukma.namespace.write.v1', mcp: 'ukma_namespace_write_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.edit', uri: 'ukma.namespace.edit.v1', mcp: 'ukma_namespace_edit_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.acl_get', uri: 'ukma.namespace.acl_get.v1', mcp: 'ukma_namespace_acl_get_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.acl_set', uri: 'ukma.namespace.acl_set.v1', mcp: 'ukma_namespace_acl_set_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.render_path_vars', uri: 'ukma.namespace.render_path_vars.v1', mcp: 'ukma_namespace_render_path_vars_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.glob', uri: 'ukma.namespace.glob.v1', mcp: 'ukma_namespace_glob_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.abstract_generate', uri: 'ukma.namespace.abstract_generate.v1', mcp: 'ukma_namespace_abstract_generate_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.abstract_status', uri: 'ukma.namespace.abstract_status.v1', mcp: 'ukma_namespace_abstract_status_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.bootstrap_inject', uri: 'ukma.namespace.bootstrap_inject.v1', mcp: 'ukma_namespace_bootstrap_inject_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.move', uri: 'ukma.namespace.move.v1', mcp: 'ukma_namespace_move_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.remove', uri: 'ukma.namespace.remove.v1', mcp: 'ukma_namespace_remove_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.copy', uri: 'ukma.namespace.copy.v1', mcp: 'ukma_namespace_copy_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.mkdir', uri: 'ukma.namespace.mkdir.v1', mcp: 'ukma_namespace_mkdir_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.set_attrs', uri: 'ukma.namespace.set_attrs.v1', mcp: 'ukma_namespace_set_attrs_v1', scopes: ['namespace:write'], idempotency: 'required' },
  { id: 'namespace.get_attrs', uri: 'ukma.namespace.get_attrs.v1', mcp: 'ukma_namespace_get_attrs_v1', scopes: ['memory:read'], idempotency: 'not_required' },
  { id: 'namespace.resolve', uri: 'ukma.namespace.resolve.v1', mcp: 'ukma_namespace_resolve_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.classify', uri: 'ukma.namespace.classify.v1', mcp: 'ukma_namespace_classify_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'namespace.relative', uri: 'ukma.namespace.relative.v1', mcp: 'ukma_namespace_relative_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'kanban.board_create', uri: 'ukma.kanban.board_create.v1', mcp: 'ukma_kanban_board_create_v1', scopes: ['kanban:write'], idempotency: 'required' },
  { id: 'kanban.board_list', uri: 'ukma.kanban.board_list.v1', mcp: 'ukma_kanban_board_list_v1', scopes: ['kanban:read'], idempotency: 'not_required' },
  { id: 'kanban.card_create', uri: 'ukma.kanban.card_create.v1', mcp: 'ukma_kanban_card_create_v1', scopes: ['kanban:write'], idempotency: 'required' },
  { id: 'kanban.card_get', uri: 'ukma.kanban.card_get.v1', mcp: 'ukma_kanban_card_get_v1', scopes: ['kanban:read'], idempotency: 'not_required' },
  { id: 'kanban.card_transition', uri: 'ukma.kanban.card_transition.v1', mcp: 'ukma_kanban_card_transition_v1', scopes: ['kanban:write'], idempotency: 'required' },
  { id: 'live.register', uri: 'ukma.live.register.v1', mcp: 'ukma_live_register_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.unregister', uri: 'ukma.live.unregister.v1', mcp: 'ukma_live_unregister_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.list', uri: 'ukma.live.list.v1', mcp: 'ukma_live_list_v1', scopes: ['live:read'], idempotency: 'not_required' },
  { id: 'live.status', uri: 'ukma.live.status.v1', mcp: 'ukma_live_status_v1', scopes: ['live:read'], idempotency: 'not_required' },
  { id: 'live.sync', uri: 'ukma.live.sync.v1', mcp: 'ukma_live_sync_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.find', uri: 'ukma.live.find.v1', mcp: 'ukma_live_find_v1', scopes: ['live:read'], idempotency: 'not_required' },
  { id: 'live.invoke', uri: 'ukma.live.invoke.v1', mcp: 'ukma_live_invoke_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.mount', uri: 'ukma.live.mount.v1', mcp: 'ukma_live_mount_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.unmount', uri: 'ukma.live.unmount.v1', mcp: 'ukma_live_unmount_v1', scopes: ['live:invoke'], idempotency: 'required' },
  { id: 'live.mounts', uri: 'ukma.live.mounts.v1', mcp: 'ukma_live_mounts_v1', scopes: ['live:read'], idempotency: 'not_required' },
  { id: 'peers.share', uri: 'ukma.peers.share.v1', mcp: 'ukma_peers_share_v1', scopes: ['peers:share'], idempotency: 'required' },
  { id: 'peers.list', uri: 'ukma.peers.list.v1', mcp: 'ukma_peers_list_v1', scopes: ['peers:list'], idempotency: 'not_required' },
  { id: 'peers.revoke', uri: 'ukma.peers.revoke.v1', mcp: 'ukma_peers_revoke_v1', scopes: ['peers:revoke'], idempotency: 'required' },
  { id: 'peers.status', uri: 'ukma.peers.status.v1', mcp: 'ukma_peers_status_v1', scopes: ['peers:status'], idempotency: 'not_required' },
  { id: 'gateway.upstream_create', uri: 'ukma.gateway.upstream_create.v1', mcp: 'ukma_gateway_upstream_create_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.upstream_list', uri: 'ukma.gateway.upstream_list.v1', mcp: 'ukma_gateway_upstream_list_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.upstream_get', uri: 'ukma.gateway.upstream_get.v1', mcp: 'ukma_gateway_upstream_get_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.upstream_update', uri: 'ukma.gateway.upstream_update.v1', mcp: 'ukma_gateway_upstream_update_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.upstream_delete', uri: 'ukma.gateway.upstream_delete.v1', mcp: 'ukma_gateway_upstream_delete_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.upstream_test', uri: 'ukma.gateway.upstream_test.v1', mcp: 'ukma_gateway_upstream_test_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.upstream_import_vlm', uri: 'ukma.gateway.upstream_import_vlm.v1', mcp: 'ukma_gateway_upstream_import_vlm_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.profile_upsert', uri: 'ukma.gateway.profile_upsert.v1', mcp: 'ukma_gateway_profile_upsert_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.profile_list', uri: 'ukma.gateway.profile_list.v1', mcp: 'ukma_gateway_profile_list_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.profile_get', uri: 'ukma.gateway.profile_get.v1', mcp: 'ukma_gateway_profile_get_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.profile_delete', uri: 'ukma.gateway.profile_delete.v1', mcp: 'ukma_gateway_profile_delete_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.overview', uri: 'ukma.gateway.overview.v1', mcp: 'ukma_gateway_overview_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.key_issue', uri: 'ukma.gateway.key_issue.v1', mcp: 'ukma_gateway_key_issue_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.key_list', uri: 'ukma.gateway.key_list.v1', mcp: 'ukma_gateway_key_list_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.key_revoke', uri: 'ukma.gateway.key_revoke.v1', mcp: 'ukma_gateway_key_revoke_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.key_capture_reset', uri: 'ukma.gateway.key_capture_reset.v1', mcp: 'ukma_gateway_key_capture_reset_v1', scopes: ['gateway:admin'], idempotency: 'required' },
  { id: 'gateway.logs', uri: 'ukma.gateway.logs.v1', mcp: 'ukma_gateway_logs_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.data_purge', uri: 'ukma.gateway.data_purge.v1', mcp: 'ukma_gateway_data_purge_v1', scopes: ['gateway:admin'], idempotency: 'required' },
  { id: 'oauth.client_register', uri: 'ukma.oauth.client_register.v1', mcp: 'ukma_oauth_client_register_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'oauth.client_list', uri: 'ukma.oauth.client_list.v1', mcp: 'ukma_oauth_client_list_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'oauth.authorize', uri: 'ukma.oauth.authorize.v1', mcp: 'ukma_oauth_authorize_v1', scopes: ['memory:read'], idempotency: 'required' },
  { id: 'oauth.token', uri: 'ukma.oauth.token.v1', mcp: 'ukma_oauth_token_v1', scopes: ['system:read'], idempotency: 'required' },
  { id: 'oauth.verify', uri: 'ukma.oauth.verify.v1', mcp: 'ukma_oauth_verify_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'skill.create', uri: 'ukma.skill.create.v1', mcp: 'ukma_skill_create_v1', scopes: ['skill:write'], idempotency: 'required' },
  { id: 'skill.update', uri: 'ukma.skill.update.v1', mcp: 'ukma_skill_update_v1', scopes: ['skill:write'], idempotency: 'required' },
  { id: 'skill.remove', uri: 'ukma.skill.remove.v1', mcp: 'ukma_skill_remove_v1', scopes: ['skill:write'], idempotency: 'required' },
  { id: 'skill.list', uri: 'ukma.skill.list.v1', mcp: 'ukma_skill_list_v1', scopes: ['skill:read'], idempotency: 'not_required' },
  { id: 'skill.read', uri: 'ukma.skill.read.v1', mcp: 'ukma_skill_read_v1', scopes: ['skill:read'], idempotency: 'not_required' },
  { id: 'mcp_tool.register', uri: 'ukma.mcp_tool.register.v1', mcp: 'ukma_mcp_tool_register_v1', scopes: ['mcp_tool:write'], idempotency: 'required' },
  { id: 'mcp_tool.find', uri: 'ukma.mcp_tool.find.v1', mcp: 'ukma_mcp_tool_find_v1', scopes: ['mcp_tool:read'], idempotency: 'not_required' },
  { id: 'mcp_tool.invoke', uri: 'ukma.mcp_tool.invoke.v1', mcp: 'ukma_mcp_tool_invoke_v1', scopes: ['mcp_tool:invoke'], idempotency: 'not_required' },
  { id: 'mcp_tool.unregister', uri: 'ukma.mcp_tool.unregister.v1', mcp: 'ukma_mcp_tool_unregister_v1', scopes: ['mcp_tool:write'], idempotency: 'required' },
  { id: 'gateway.recall_policy_set', uri: 'ukma.gateway.recall_policy_set.v1', mcp: 'ukma_gateway_recall_policy_set_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.replay', uri: 'ukma.gateway.replay.v1', mcp: 'ukma_gateway_replay_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'gateway.save', uri: 'ukma.gateway.save.v1', mcp: 'ukma_gateway_save_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.compact', uri: 'ukma.gateway.compact.v1', mcp: 'ukma_gateway_compact_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'hooks.ingest_source', uri: 'ukma.hooks.ingest_source.v1', mcp: 'ukma_hooks_ingest_source_v1', scopes: ['hook:write'], idempotency: 'required' },
  { id: 'code.list_file_tree', uri: 'ukma.code.list_file_tree.v1', mcp: 'ukma_code_list_file_tree_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'code.control_flow', uri: 'ukma.code.control_flow.v1', mcp: 'ukma_code_control_flow_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'namespace.read', uri: 'ukma.namespace.read.v1', mcp: 'ukma_namespace_read_v1', scopes: ['namespace:read'], idempotency: 'not_required' },
  { id: 'gateway.new_context', uri: 'ukma.gateway.new_context.v1', mcp: 'ukma_gateway_new_context_v1', scopes: ['gateway:write'], idempotency: 'required' },
  { id: 'gateway.context_remaining', uri: 'ukma.gateway.context_remaining.v1', mcp: 'ukma_gateway_context_remaining_v1', scopes: ['gateway:read'], idempotency: 'not_required' },
  { id: 'system.health', uri: 'ukma.system.health.v1', mcp: 'ukma_system_health_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.daemon', uri: 'ukma.system.daemon.v1', mcp: 'ukma_system_daemon_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.unlock_index', uri: 'ukma.system.unlock_index.v1', mcp: 'ukma_system_unlock_index_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.telemetry', uri: 'ukma.system.telemetry.v1', mcp: 'ukma_system_telemetry_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.upgrade', uri: 'ukma.system.upgrade.v1', mcp: 'ukma_system_upgrade_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.uninit', uri: 'ukma.system.uninit.v1', mcp: 'ukma_system_uninit_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.update_configuration', uri: 'ukma.system.update_configuration.v1', mcp: 'ukma_system_update_configuration_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.parser_metrics', uri: 'ukma.system.parser_metrics.v1', mcp: 'ukma_system_parser_metrics_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.llm_config_get', uri: 'ukma.system.llm_config_get.v1', mcp: 'ukma_system_llm_config_get_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.llm_config_set', uri: 'ukma.system.llm_config_set.v1', mcp: 'ukma_system_llm_config_set_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.db_config_get', uri: 'ukma.system.db_config_get.v1', mcp: 'ukma_system_db_config_get_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.db_config_set', uri: 'ukma.system.db_config_set.v1', mcp: 'ukma_system_db_config_set_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'system.config_get', uri: 'ukma.system.config_get.v1', mcp: 'ukma_system_config_get_v1', scopes: ['system:read'], idempotency: 'not_required' },
  { id: 'system.config_set', uri: 'ukma.system.config_set.v1', mcp: 'ukma_system_config_set_v1', scopes: ['system:manage'], idempotency: 'required' },
  { id: 'hooks.prompt_inject', uri: 'ukma.hooks.prompt_inject.v1', mcp: 'ukma_hooks_prompt_inject_v1', scopes: ['code:read'], idempotency: 'not_required' },
  { id: 'database.connect', uri: 'ukma.database.connect.v1', mcp: 'ukma_database_connect_v1', scopes: ['database:connect'], idempotency: 'required' },
  { id: 'database.disconnect', uri: 'ukma.database.disconnect.v1', mcp: 'ukma_database_disconnect_v1', scopes: ['database:connect'], idempotency: 'required' },
  { id: 'database.connections', uri: 'ukma.database.connections.v1', mcp: 'ukma_database_connections_v1', scopes: ['database:read'], idempotency: 'not_required' },
  { id: 'database.profile', uri: 'ukma.database.profile.v1', mcp: 'ukma_database_profile_v1', scopes: ['database:read'], idempotency: 'not_required' },
  { id: 'database.query', uri: 'ukma.database.query.v1', mcp: 'ukma_database_query_v1', scopes: ['database:query'], idempotency: 'not_required' },
  { id: 'database.generate', uri: 'ukma.database.generate.v1', mcp: 'ukma_database_generate_v1', scopes: ['database:query'], idempotency: 'not_required' },
];
