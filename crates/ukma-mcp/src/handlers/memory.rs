//! Memory-domain operation bindings (register_memory).

use super::{job_record, JobIndex};
use crate::context::OpContext;
use crate::error::{from_domain, GatewayError};
use crate::gateway::{encode, typed, Gateway, GatewayOutcome};
use memory_domain::service::MemoryService;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_memory(
    gateway: &mut Gateway,
    service: &Arc<MemoryService>,
    jobs: &JobIndex,
) -> Result<(), String> {
    use memory_domain::domain::{
        AbstractGenerate, AbstractStatus, AclGet, AclSet, AppendTurn, BeginReconsolidation,
        BootstrapInject, CloseAgentScope, CommitReconsolidation, CommitSession, CompileContext,
        CompileRule, Consolidate, DataPurge, DeleteSession, EvaluateEviction,
        ExtractionDiffRequest, FindConflicts, FoldMemory, ForgetMemory,
        GatewayContextRemainingRequest, GatewayNewContext, GetMemoryBudget, GetMemoryJob,
        GetMemoryStats, GetSession, HistoryImport, KeyCaptureReset, KeyIssue, KeyList, KeyRevoke,
        ListMemoryQuery, ListSessions, ListSkills, ListWorkingBlocks, LiveFind, LiveInvoke,
        LiveList, LiveMount, LiveMounts, LiveRegister, LiveStatus, LiveSync, LiveUnmount,
        LiveUnregister, LogsRequest, MemoryContextQuery, MemoryLayers, MergeGate,
        NamespaceClassify, NamespaceCopy, NamespaceEdit, NamespaceGetAttrs, NamespaceGlob,
        NamespaceMkdir, NamespaceMove, NamespaceReadQuery, NamespaceRelative, NamespaceRemove,
        NamespaceResolve, NamespaceSetAttrs, NamespaceWrite, OpenAgentScope, OverviewRequest,
        PageIn, PageOut, PeerList, PeerRevoke, PeerShare, PeerStatus, PrivacyActivate, PrivacyGet,
        PrivacyScan, PrivacyUpsert, ProfileDelete, ProfileGet, ProfileList, ProfileUpsert,
        ProposeFact, PutWorkingBlock, RecallPolicySet, RecordProcedureOutcome, RefreshSummary,
        RegisterProcedure, RegisterSkill, Remember, RemoveWorkingBlock, RenderPathVars,
        RetrieveMemory, ReviewExtraction, ReviewProcedure, RuleSearch, SearchMemory,
        SessionAutoCommitPolicySet, SkillAudit, SkillFind, SkillGet, SkillValidate, StoreEpisode,
        StoreExtraction, UpdateMemory, UpstreamCreate, UpstreamDelete, UpstreamGet,
        UpstreamImportVlm, UpstreamList, UpstreamTest, UpstreamUpdate, UserSignalRecord,
        ValiditySet, VerifyFact,
    };

    bind!(
        gateway,
        "memory.open_agent_scope",
        service,
        open_agent_scope,
        OpenAgentScope
    );
    bind!(
        gateway,
        "memory.close_agent_scope",
        service,
        close_agent_scope,
        CloseAgentScope
    );
    bind!(
        gateway,
        "memory.put_working_block",
        service,
        put_working_block,
        PutWorkingBlock
    );
    bind!(
        gateway,
        "memory.list_working_blocks",
        service,
        list_working_blocks,
        ListWorkingBlocks
    );
    bind!(
        gateway,
        "memory.remove_working_block",
        service,
        remove_working_block,
        RemoveWorkingBlock
    );
    bind!(
        gateway,
        "memory.store_episode",
        service,
        store_episode,
        StoreEpisode
    );
    // `memory.search` is bound by hand because `plan: true` adds the plan that
    // was run to the page (ADR-071). Without `plan` the payload is exactly the
    // v1.2.3 page.
    {
        let searcher = Arc::clone(service);
        gateway.register(
            "memory.search",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SearchMemory| {
                    let planned = request.query.plan;
                    let (page, report) = searcher
                        .search_detailed(request_context, &request)
                        .map_err(from_domain)?;
                    if !planned {
                        return serde_json::to_value(&page).map_err(|error| {
                            GatewayError::new(
                                "INTERNAL",
                                format!("cannot serialize page: {error}"),
                                false,
                            )
                        });
                    }
                    let mut data = serde_json::to_value(&page).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("cannot serialize page: {error}"),
                            false,
                        )
                    })?;
                    if let Some(object) = data.as_object_mut() {
                        if let Some(plan) = &report.plan {
                            object.insert(
                                "query_plan".to_string(),
                                serde_json::to_value(plan).unwrap_or(Value::Null),
                            );
                        }
                        object.insert(
                            "query_results".to_string(),
                            serde_json::to_value(&report.query_results).unwrap_or(Value::Null),
                        );
                    }
                    Ok(data)
                })
            }),
        )?;
    }
    bind!(
        gateway,
        "memory.retrieve",
        service,
        retrieve,
        RetrieveMemory
    );
    bind!(
        gateway,
        "memory.update_revision",
        service,
        update_revision,
        UpdateMemory
    );
    bind!(
        gateway,
        "memory.propose_fact",
        service,
        propose_fact,
        ProposeFact
    );
    bind!(
        gateway,
        "memory.verify_fact",
        service,
        verify_fact,
        VerifyFact
    );
    bind!(
        gateway,
        "memory.find_conflicts",
        service,
        find_conflicts,
        FindConflicts
    );
    bind!(gateway, "memory.fold", service, fold, FoldMemory);
    bind!(gateway, "memory.page_out", service, page_out, PageOut);
    bind!(gateway, "memory.page_in", service, page_in, PageIn);
    bind!(
        gateway,
        "memory.begin_reconsolidation",
        service,
        begin_reconsolidation,
        BeginReconsolidation
    );
    bind!(
        gateway,
        "memory.commit_reconsolidation",
        service,
        commit_reconsolidation,
        CommitReconsolidation
    );
    {
        let service = Arc::clone(service);
        let jobs = jobs.clone();
        gateway.register(
            "memory.consolidate",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let request: Consolidate = crate::gateway::decode(input)?;
                let handle = service
                    .consolidate(&request_context, &request)
                    .map_err(from_domain)?;
                let data = encode(&handle)?;
                jobs.record(job_record(
                    &request_context,
                    &data,
                    "memory.consolidation",
                    false,
                ));
                Ok(GatewayOutcome::data(data))
            }),
        )?;
    }
    bind!(
        gateway,
        "memory.get_consolidation_job",
        service,
        get_consolidation_job,
        GetMemoryJob
    );
    bind!(
        gateway,
        "memory.register_procedure_candidate",
        service,
        register_procedure_candidate,
        RegisterProcedure
    );
    bind!(
        gateway,
        "memory.review_procedure",
        service,
        review_procedure,
        ReviewProcedure
    );
    bind!(
        gateway,
        "memory.record_procedure_outcome",
        service,
        record_procedure_outcome,
        RecordProcedureOutcome
    );
    bind!(gateway, "memory.forget", service, forget, ForgetMemory);
    bind!(
        gateway,
        "memory.validity_set",
        service,
        validity_set,
        ValiditySet
    );
    bind!(
        gateway,
        "memory.evaluate_eviction",
        service,
        evaluate_eviction,
        EvaluateEviction
    );
    bind!(
        gateway,
        "memory.get_budget",
        service,
        get_budget,
        GetMemoryBudget
    );
    // Parity operations (CodeGraph gap closure).
    bind!(
        gateway,
        "memory.context",
        service,
        memory_context,
        MemoryContextQuery
    );
    bind!(
        gateway,
        "memory.list",
        service,
        list_memory,
        ListMemoryQuery
    );
    // tripstream C2: `memory.layers` (MAPI-52) — L0/L1/L2 layered read.
    bind!(
        gateway,
        "memory.layers",
        service,
        memory_layers,
        MemoryLayers
    );
    bind!(
        gateway,
        "memory.session_append",
        service,
        session_append,
        AppendTurn
    );
    bind!(
        gateway,
        "memory.session_get",
        service,
        session_get,
        GetSession
    );
    bind!(
        gateway,
        "memory.session_list",
        service,
        session_list,
        ListSessions
    );
    bind!(
        gateway,
        "memory.session_commit",
        service,
        session_commit,
        CommitSession
    );
    bind!(
        gateway,
        "memory.session_delete",
        service,
        session_delete,
        DeleteSession
    );
    bind!(
        gateway,
        "memory.refresh_summary",
        service,
        refresh_summary,
        RefreshSummary
    );
    bind!(
        gateway,
        "memory.user_signal_record",
        service,
        user_signal_record,
        UserSignalRecord
    );
    bind!(
        gateway,
        "memory.privacy_upsert",
        service,
        privacy_upsert,
        PrivacyUpsert
    );
    bind!(
        gateway,
        "memory.privacy_get",
        service,
        privacy_get,
        PrivacyGet
    );
    bind!(
        gateway,
        "memory.privacy_activate",
        service,
        privacy_activate,
        PrivacyActivate
    );
    bind!(
        gateway,
        "memory.privacy_scan",
        service,
        privacy_scan,
        PrivacyScan
    );
    bind!(
        gateway,
        "memory.skill_register",
        service,
        skill_register,
        RegisterSkill
    );
    bind!(
        gateway,
        "memory.skill_list",
        service,
        skill_list,
        ListSkills
    );
    bind!(gateway, "memory.skill_get", service, skill_get, SkillGet);
    bind!(gateway, "memory.skill_find", service, skill_find, SkillFind);
    bind!(
        gateway,
        "memory.skill_validate",
        service,
        skill_validate,
        SkillValidate
    );
    bind!(
        gateway,
        "memory.skill_audit",
        service,
        skill_audit,
        SkillAudit
    );
    bind!(
        gateway,
        "memory.rule_compile",
        service,
        rule_compile,
        CompileRule
    );
    bind!(
        gateway,
        "memory.rule_search",
        service,
        rule_search,
        RuleSearch
    );
    bind!(
        gateway,
        "memory.compile_context",
        service,
        compile_context,
        CompileContext
    );
    bind!(
        gateway,
        "memory.extract",
        service,
        store_extraction,
        StoreExtraction
    );
    bind!(
        gateway,
        "memory.review_extraction",
        service,
        review_extraction,
        ReviewExtraction
    );
    bind!(
        gateway,
        "memory.diff",
        service,
        extraction_diff,
        ExtractionDiffRequest
    );
    // U9 merge safety (W-2.7, ADR-INT-014 / §4.14): a read-only policy gate.
    bind!(gateway, "memory.merge_gate", service, merge_gate, MergeGate);
    // U10 recall policy (W-2.8, ADR-INT-014): `exact_identity` (no fallback)
    // or `relevance`, with an optional fallback flag.
    bind!(
        gateway,
        "memory.recall_policy_set",
        service,
        recall_policy_set,
        RecallPolicySet
    );
    // W-2.9 (ADR-INT-014): store a memory — dedup by (scope, kind, content),
    // versioned, idempotent.
    bind!(gateway, "memory.remember", service, remember, Remember);
    // W-2.10 (ADR-INT-014): set the session auto-commit policy.
    bind!(
        gateway,
        "memory.session_auto_commit_policy_set",
        service,
        session_auto_commit_policy_set,
        SessionAutoCommitPolicySet
    );
    bind!(
        gateway,
        "memory.stats",
        service,
        memory_stats,
        GetMemoryStats
    );
    // ADR-083 / ADR-085 / ADR-086 (S12): namespaces, live context, peers.
    bind!(
        gateway,
        "namespace.write",
        service,
        namespace_write,
        NamespaceWrite
    );
    // OpenViking parity: the targeted search-and-replace edit (the patched
    // content lands as a new revision through `namespace.write`).
    bind!(
        gateway,
        "namespace.edit",
        service,
        namespace_edit,
        NamespaceEdit
    );
    // W-2.11 (ADR-INT-002): fine-grained per-namespace ACL (deny-by-default,
    // direct/inherited/effective; `viking://` → INVALID_ARGUMENT).
    bind!(gateway, "namespace.acl_get", service, acl_get, AclGet);
    bind!(gateway, "namespace.acl_set", service, acl_set, AclSet);
    // W-2.12 (ADR-INT-002): render a path template with variables (pure
    // read; `{name}` from vars, `{calendar:today}` server-side).
    bind!(
        gateway,
        "namespace.render_path_vars",
        service,
        render_path_vars,
        RenderPathVars
    );
    // W-2.13 (ADR-INT-002): glob-match over the namespace path tree (pure
    // read; `pattern` glob, optional `root` prefix filter).
    bind!(
        gateway,
        "namespace.glob",
        service,
        namespace_glob,
        NamespaceGlob
    );
    // W-2.15 (ADR-INT-009): assemble the static injection set (AGENTS/SOUL/
    // TOOLS/IDENTITY + profile + skill + memory catalog; 4000-token budget,
    // SOUL out-of-budget; soul.md 5s timeout → local fallback).
    bind!(
        gateway,
        "namespace.bootstrap_inject",
        service,
        bootstrap_inject,
        BootstrapInject
    );
    bind!(
        gateway,
        "namespace.move",
        service,
        namespace_move,
        NamespaceMove
    );
    bind!(
        gateway,
        "namespace.remove",
        service,
        namespace_remove,
        NamespaceRemove
    );
    // ADR-109 (Phase 12, S12-S10): FS completion (copy, mkdir, attrs).
    bind!(
        gateway,
        "namespace.copy",
        service,
        namespace_copy,
        NamespaceCopy
    );
    bind!(
        gateway,
        "namespace.mkdir",
        service,
        namespace_mkdir,
        NamespaceMkdir
    );
    bind!(
        gateway,
        "namespace.set_attrs",
        service,
        namespace_set_attrs,
        NamespaceSetAttrs
    );
    bind!(
        gateway,
        "namespace.get_attrs",
        service,
        namespace_get_attrs,
        NamespaceGetAttrs
    );
    // tripstream C2 (ADR-089): namespace resolution / classification / relative
    // path (read-only, `namespace:read`-gated, pure projections).
    bind!(
        gateway,
        "namespace.resolve",
        service,
        namespace_resolve,
        NamespaceResolve
    );
    bind!(
        gateway,
        "namespace.classify",
        service,
        namespace_classify,
        NamespaceClassify
    );
    bind!(
        gateway,
        "namespace.read",
        service,
        namespace_read,
        NamespaceReadQuery
    );
    bind!(
        gateway,
        "namespace.relative",
        service,
        namespace_relative,
        NamespaceRelative
    );
    // MAPI-38 (W-2.5): namespace semantic abstract-generation (deterministic
    // core; the job completes synchronously).
    bind!(
        gateway,
        "namespace.abstract_generate",
        service,
        abstract_generate,
        AbstractGenerate
    );
    bind!(
        gateway,
        "namespace.abstract_status",
        service,
        abstract_status,
        AbstractStatus
    );
    bind!(
        gateway,
        "live.register",
        service,
        live_register,
        LiveRegister
    );
    bind!(
        gateway,
        "live.unregister",
        service,
        live_unregister,
        LiveUnregister
    );
    bind!(gateway, "live.list", service, live_list, LiveList);
    bind!(gateway, "live.status", service, live_status, LiveStatus);
    bind!(gateway, "live.sync", service, live_sync, LiveSync);
    bind!(gateway, "live.find", service, live_find, LiveFind);
    bind!(gateway, "live.invoke", service, live_invoke, LiveInvoke);
    bind!(gateway, "live.mount", service, live_mount, LiveMount);
    bind!(gateway, "live.unmount", service, live_unmount, LiveUnmount);
    bind!(gateway, "live.mounts", service, live_mounts, LiveMounts);
    bind!(gateway, "peers.share", service, peer_share, PeerShare);
    bind!(gateway, "peers.list", service, peer_list, PeerList);
    bind!(gateway, "peers.revoke", service, peer_revoke, PeerRevoke);
    bind!(gateway, "peers.status", service, peer_status, PeerStatus);
    bind!(
        gateway,
        "memory.import_history",
        service,
        import_history,
        HistoryImport
    );
    bind!(
        gateway,
        "gateway.upstream_create",
        service,
        upstream_create,
        UpstreamCreate
    );
    bind!(
        gateway,
        "gateway.upstream_list",
        service,
        upstream_list,
        UpstreamList
    );
    bind!(
        gateway,
        "gateway.upstream_get",
        service,
        upstream_get,
        UpstreamGet
    );
    bind!(
        gateway,
        "gateway.upstream_update",
        service,
        upstream_update,
        UpstreamUpdate
    );
    bind!(
        gateway,
        "gateway.upstream_delete",
        service,
        upstream_delete,
        UpstreamDelete
    );
    bind!(
        gateway,
        "gateway.upstream_test",
        service,
        upstream_test,
        UpstreamTest
    );
    bind!(
        gateway,
        "gateway.upstream_import_vlm",
        service,
        upstream_import_vlm,
        UpstreamImportVlm
    );
    bind!(
        gateway,
        "gateway.profile_upsert",
        service,
        profile_upsert,
        ProfileUpsert
    );
    bind!(
        gateway,
        "gateway.profile_list",
        service,
        profile_list,
        ProfileList
    );
    bind!(
        gateway,
        "gateway.profile_get",
        service,
        profile_get,
        ProfileGet
    );
    bind!(
        gateway,
        "gateway.profile_delete",
        service,
        profile_delete,
        ProfileDelete
    );
    bind!(
        gateway,
        "gateway.overview",
        service,
        overview,
        OverviewRequest
    );
    // -- Gap-filling batch (cross-project agent coverage, 2026-12-17) --------
    bind!(
        gateway,
        "gateway.new_context",
        service,
        new_context,
        GatewayNewContext
    );
    bind!(
        gateway,
        "gateway.context_remaining",
        service,
        context_remaining,
        GatewayContextRemainingRequest
    );
    bind!(gateway, "gateway.key_issue", service, key_issue, KeyIssue);
    bind!(gateway, "gateway.key_list", service, key_list, KeyList);
    bind!(
        gateway,
        "gateway.key_revoke",
        service,
        key_revoke,
        KeyRevoke
    );
    bind!(
        gateway,
        "gateway.key_capture_reset",
        service,
        key_capture_reset,
        KeyCaptureReset
    );
    bind!(gateway, "gateway.logs", service, logs, LogsRequest);
    bind!(
        gateway,
        "gateway.data_purge",
        service,
        data_purge,
        DataPurge
    );
    Ok(())
}

/// Bind the chat surface (ADR-093). The turn is composed exclusively of the
/// existing [`ChatAgent`] (recall + bounded model loop + turn capture) over
/// the process-wide LLM/VLM runtimes (ADR-090): no new model wiring. When
/// no provider is configured the operation answers `MODEL_UNAVAILABLE`
/// rather than pretending a model exists.
#[cfg(feature = "chat")]
pub(crate) fn register_chat(
    gateway: &mut Gateway,
    service: &Arc<MemoryService>,
) -> Result<(), String> {
    use intelligence_core::vlm_provider::VlmImage;
    use memory_domain::domain::{ChatTurn, ChatTurnView};
    use memory_extraction::ChatAgent;

    let service = Arc::clone(service);
    gateway.register(
        "memory.chat",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            typed(ctx, input, |request_context, request: ChatTurn| {
                // Honest availability: an unconfigured process says so plainly.
                let Some(llm) = ukma_composition::llm::llm_runtime().provider() else {
                    return Err(GatewayError::new(
                        "MODEL_UNAVAILABLE",
                        "no LLM provider is configured (UKMA_LLM_BASE_URL / UKMA_LLM_API_KEY / UKMA_LLM_MODEL)",
                        false,
                    ));
                };
                let vlm = ukma_composition::llm::vlm_runtime().provider();
                let mut search_context = request_context.clone();
                if let Some(session) = &request.session_id {
                    search_context.scope.session_id = Some(session.clone());
                }
                let images: Vec<VlmImage> = request
                    .images
                    .clone()
                    .unwrap_or_default()
                    .iter()
                    .map(VlmImage::url)
                    .collect();
                let mut agent = ChatAgent::new(
                    Arc::clone(&service),
                    search_context,
                    llm,
                    vlm,
                );
                let result = agent.turn(&request.message, &images)?;
                // ADR-066/ADR-093: a completed turn is a domain event. The
                // payload carries counters only — never the prompt or the reply.
                let revision = service.index_documents();
                service.publish_event(
                    "memory.chat.turn",
                    request.session_id.as_deref().unwrap_or("chat"),
                    revision,
                    serde_json::json!({
                        "session_id": request.session_id,
                        "tool_calls": result.tool_calls,
                        "injected_memories": result.injected_memories,
                        "warnings": result.warnings,
                    }),
                );
                Ok(ChatTurnView {
                    response: result.response,
                    tool_calls: result.tool_calls,
                    injected_memories: result.injected_memories,
                    warnings: result.warnings,
                })
            })
        }),
    )?;
    Ok(())
}

/// Map a chat-agent failure to the gateway's declared error set.
#[cfg(feature = "chat")]
impl From<memory_extraction::ChatAgentError> for crate::error::GatewayError {
    fn from(error: memory_extraction::ChatAgentError) -> Self {
        use memory_extraction::ChatAgentError as E;
        match error {
            E::ModelUnavailable => Self::new(
                "MODEL_UNAVAILABLE",
                "the model is not available (unwired runtime)",
                false,
            ),
            E::Llm(_) => Self::new(
                "MODEL_UNAVAILABLE",
                "the model could not be reached or produced nothing",
                true,
            ),
            E::UnknownTool(tool) => Self::new(
                "INTERNAL",
                format!("the model referenced an unknown tool `{tool}`"),
                false,
            ),
            E::Session(error) => from_domain(error),
        }
    }
}
