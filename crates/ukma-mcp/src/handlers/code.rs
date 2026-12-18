//! Code-intelligence operation bindings (register_code).

use super::{job_record, JobIndex};
use crate::context::OpContext;
use crate::error::from_domain;
use crate::gateway::{encode, typed, Gateway, GatewayOutcome};
use code_intelligence::service::CodeIntelligenceService;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_code(
    gateway: &mut Gateway,
    service: &Arc<CodeIntelligenceService>,
    jobs: &JobIndex,
) -> Result<(), String> {
    use code_intelligence::domain::{
        AiContextQuery, AnalyzeRepository, CancelJob, ChangeClassifyQuery, CircularDepsQuery,
        CodeRevisionDiff, ComplexityQuery, ControlFlowQuery, CrossTierQuery, CuratedContextQuery,
        DeadCodeQuery, DeadImportsQuery, EditContextQuery, EntryPointsQuery, ErrorSearchQuery,
        ExportGraphQuery, FileTreeQuery, FindByImportsQuery, FindImplementorsQuery,
        FindImportersQuery, GetDetailedSymbolQuery, GetJob, GetReadContextQuery, GetSymbol,
        GitHistorySearchQuery, GraphStatusQuery, HookPromptInjectQuery, HotPathsQuery, ImpactQuery,
        IndexDirectory, IndexFiles, InvalidateCodeRevision, ListRoutesQuery,
        MiningHistoryFileQuery, MiningHistoryQuery, ModuleSummaryQuery, ParameterFlowQuery,
        ParseFile, PatternSearchQuery, PrContextQuery, ReferenceQuery, RelatedTestsQuery,
        SignatureQuery, SymbolQuery, TraversalQuery, TraverseQuery,
    };

    {
        let service = Arc::clone(service);
        let jobs = jobs.clone();
        gateway.register(
            "code.analyze_repository",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let request: AnalyzeRepository = crate::gateway::decode(input)?;
                let handle = service
                    .analyze_repository(&request_context, &request)
                    .map_err(from_domain)?;
                let data = encode(&handle)?;
                jobs.record(job_record(&request_context, &data, "code.analysis", true));
                Ok(GatewayOutcome::data(data))
            }),
        )?;
    }
    bind!(
        gateway,
        "code.get_analysis_job",
        service,
        get_analysis_job,
        GetJob
    );
    bind!(
        gateway,
        "code.cancel_analysis_job",
        service,
        cancel_analysis_job,
        CancelJob
    );
    bind!(gateway, "code.get_symbol", service, get_symbol, GetSymbol);
    bind!(
        gateway,
        "code.find_symbols",
        service,
        find_symbols,
        SymbolQuery
    );
    bind!(
        gateway,
        "code.find_references",
        service,
        find_references,
        ReferenceQuery
    );
    bind!(
        gateway,
        "code.query_callers",
        service,
        query_callers,
        TraversalQuery
    );
    bind!(
        gateway,
        "code.query_callees",
        service,
        query_callees,
        TraversalQuery
    );
    bind!(
        gateway,
        "code.query_dependencies",
        service,
        query_dependencies,
        TraversalQuery
    );
    bind!(
        gateway,
        "code.analyze_impact",
        service,
        analyze_impact,
        ImpactQuery
    );
    bind!(
        gateway,
        "code.affected_cross_tier",
        service,
        affected_cross_tier,
        CrossTierQuery
    );
    bind!(
        gateway,
        "code.get_edit_context",
        service,
        get_edit_context,
        EditContextQuery
    );
    bind!(
        gateway,
        "code.compare_revisions",
        service,
        compare_revisions,
        CodeRevisionDiff
    );
    bind!(
        gateway,
        "code.invalidate_revision",
        service,
        invalidate_revision,
        InvalidateCodeRevision
    );
    // Parity operations (CodeGraph gap closure).
    bind!(
        gateway,
        "code.get_ai_context",
        service,
        get_ai_context,
        AiContextQuery
    );
    bind!(
        gateway,
        "code.get_curated_context",
        service,
        get_curated_context,
        CuratedContextQuery
    );
    bind!(
        gateway,
        "code.analyze_complexity",
        service,
        analyze_complexity,
        ComplexityQuery
    );
    bind!(
        gateway,
        "code.find_circular_deps",
        service,
        find_circular_deps,
        CircularDepsQuery
    );
    bind!(
        gateway,
        "code.find_hot_paths",
        service,
        find_hot_paths,
        HotPathsQuery
    );
    bind!(
        gateway,
        "code.find_dead_imports",
        service,
        find_dead_imports,
        DeadImportsQuery
    );
    bind!(
        gateway,
        "code.get_module_summary",
        service,
        get_module_summary,
        ModuleSummaryQuery
    );
    bind!(
        gateway,
        "code.search_by_pattern",
        service,
        search_by_pattern,
        PatternSearchQuery
    );
    bind!(
        gateway,
        "code.search_by_error",
        service,
        search_by_error,
        ErrorSearchQuery
    );
    bind!(
        gateway,
        "code.find_by_signature",
        service,
        find_by_signature,
        SignatureQuery
    );
    bind!(
        gateway,
        "code.find_entry_points",
        service,
        find_entry_points,
        EntryPointsQuery
    );
    bind!(
        gateway,
        "code.find_related_tests",
        service,
        find_related_tests,
        RelatedTestsQuery
    );
    bind!(
        gateway,
        "code.index_files",
        service,
        index_files,
        IndexFiles
    );
    bind!(gateway, "code.parse_file", service, parse_file, ParseFile);
    bind!(
        gateway,
        "code.pr_context",
        service,
        pr_context,
        PrContextQuery
    );
    // W-3.8 change classification (CAPI-45).
    bind!(
        gateway,
        "code.change_classify",
        service,
        change_classify,
        ChangeClassifyQuery
    );
    bind!(
        gateway,
        "code.find_implementors",
        service,
        find_implementors,
        FindImplementorsQuery
    );
    bind!(gateway, "code.dead_code", service, dead_code, DeadCodeQuery);
    bind!(
        gateway,
        "code.parameter_flow",
        service,
        parameter_flow,
        ParameterFlowQuery
    );
    bind!(
        gateway,
        "code.traverse",
        service,
        traverse_graph,
        TraverseQuery
    );
    bind!(
        gateway,
        "code.get_detailed_symbol",
        service,
        get_detailed_symbol,
        GetDetailedSymbolQuery
    );
    bind!(
        gateway,
        "code.index_directory",
        service,
        index_directory,
        IndexDirectory
    );
    bind!(
        gateway,
        "code.export_graph",
        service,
        export_graph,
        ExportGraphQuery
    );
    bind!(
        gateway,
        "code.find_importers",
        service,
        find_importers,
        FindImportersQuery
    );
    bind!(
        gateway,
        "code.find_by_imports",
        service,
        find_by_imports,
        FindByImportsQuery
    );
    // W-3.7 git-history mining (CAPI-46/47/48).
    bind!(
        gateway,
        "code.mining_history",
        service,
        mining_history,
        MiningHistoryQuery
    );
    bind!(
        gateway,
        "code.mining_history_file",
        service,
        mining_history_file,
        MiningHistoryFileQuery
    );
    bind!(
        gateway,
        "code.search_git_history",
        service,
        search_git_history,
        GitHistorySearchQuery
    );
    // S11 / S03 (ADR-078 / ADR-092).
    bind!(
        gateway,
        "code.list_routes",
        service,
        list_routes,
        ListRoutesQuery
    );
    bind!(
        gateway,
        "code.graph_status",
        service,
        graph_status,
        GraphStatusQuery
    );
    // -- Gap-filling batch (cross-project agent coverage, 2026-12-17) --------
    bind!(
        gateway,
        "code.list_file_tree",
        service,
        list_file_tree,
        FileTreeQuery
    );
    bind!(
        gateway,
        "code.control_flow",
        service,
        control_flow,
        ControlFlowQuery
    );
    bind!(
        gateway,
        "hooks.prompt_inject",
        service,
        prompt_inject,
        HookPromptInjectQuery
    );
    // CAPI-40 (knowledge-unification 4.2): the explore parity — verbatim
    // source + line numbers + output budget + session dedup.
    bind!(
        gateway,
        "code.get_read_context",
        service,
        get_read_context,
        GetReadContextQuery
    );
    Ok(())
}
