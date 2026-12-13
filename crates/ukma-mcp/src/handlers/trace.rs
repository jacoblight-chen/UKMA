//! Traceability-engine operation bindings (register_trace).

use super::{job_record, JobIndex};
use crate::context::OpContext;
use crate::error::from_domain;
use crate::gateway::{encode, typed, Gateway, GatewayOutcome};
use serde_json::Value;
use std::sync::Arc;
use traceability_engine::service::TraceabilityService;

pub(crate) fn register_trace(
    gateway: &mut Gateway,
    service: &Arc<TraceabilityService>,
    jobs: &JobIndex,
) -> Result<(), String> {
    use traceability_engine::domain::{
        AcceptLink, CoverageQuery, DerivationGet, DerivationRecord, DesignVerify, ExplainEvidence,
        GapQuery, GetLink, GetTraceJob, ListLinks, ProposeLink, RevalidateStale, RevokeLink,
        TraceImpactQuery, TraceRevisionDiff, ValidateLink,
    };

    bind!(
        gateway,
        "traceability.propose_link",
        service,
        propose_link,
        ProposeLink
    );
    bind!(
        gateway,
        "traceability.validate_link",
        service,
        validate_link,
        ValidateLink
    );
    bind!(
        gateway,
        "traceability.accept_link",
        service,
        accept_link,
        AcceptLink
    );
    bind!(
        gateway,
        "traceability.revoke_link",
        service,
        revoke_link,
        RevokeLink
    );
    bind!(gateway, "traceability.get_link", service, get_link, GetLink);
    bind!(
        gateway,
        "traceability.list_links",
        service,
        list_links,
        ListLinks
    );
    bind!(
        gateway,
        "traceability.query_coverage",
        service,
        query_coverage,
        CoverageQuery
    );
    bind!(
        gateway,
        "traceability.analyze_change_impact",
        service,
        analyze_change_impact,
        TraceImpactQuery
    );
    bind!(
        gateway,
        "traceability.find_design_gaps",
        service,
        find_design_gaps,
        GapQuery
    );
    // W-2.16 (ADR-INT-011): single implementation over GapReport (TAPI-09) +
    // coverage (TAPI-07); the code dimension is forward/reverse/both and the
    // determination is proposed as a TraceLink (SPECIFIES, Document→Code).
    bind!(
        gateway,
        "traceability.design_verify",
        service,
        design_verify,
        DesignVerify
    );
    bind!(
        gateway,
        "traceability.compare_revisions",
        service,
        compare_revisions,
        TraceRevisionDiff
    );
    bind!(
        gateway,
        "traceability.explain_with_evidence",
        service,
        explain_with_evidence,
        ExplainEvidence
    );
    bind!(
        gateway,
        "traceability.derivation_record",
        service,
        derivation_record,
        DerivationRecord
    );
    bind!(
        gateway,
        "traceability.derivation_get",
        service,
        derivation_get,
        DerivationGet
    );
    {
        let service = Arc::clone(service);
        let jobs = jobs.clone();
        gateway.register(
            "traceability.revalidate_stale",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let request: RevalidateStale = crate::gateway::decode(input)?;
                let handle = service
                    .revalidate_stale(&request_context, &request)
                    .map_err(from_domain)?;
                let data = encode(&handle)?;
                jobs.record(job_record(
                    &request_context,
                    &data,
                    "traceability.revalidation",
                    false,
                ));
                Ok(GatewayOutcome::data(data))
            }),
        )?;
    }
    bind!(
        gateway,
        "traceability.get_revalidation_job",
        service,
        get_revalidation_job,
        GetTraceJob
    );
    Ok(())
}
