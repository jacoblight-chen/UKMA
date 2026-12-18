//! Document-intelligence operation bindings (register_document).

use super::{job_record, JobIndex};
use crate::context::OpContext;
use crate::error::from_domain;
use crate::gateway::{encode, typed, Gateway, GatewayOutcome};
use document_intelligence::service::DocumentService;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_document(
    gateway: &mut Gateway,
    service: &Arc<DocumentService>,
    jobs: &JobIndex,
) -> Result<(), String> {
    use document_intelligence::domain::{
        BatchSetDocTags, CancelJob, DescribeMedia, DocumentDownload, DocumentIngest,
        DocumentLayers, DocumentRevisionDiff, DocumentUnwatch, DocumentUnwatchReceipt,
        DocumentWatch, DocumentWatchList, DocumentWatchListResult, DocumentWatchView,
        ExtractRelations, ExtractRequirements, GenerateArchitectureDoc, GetDocument, GetJob,
        GetSourceSpan, InvalidateDocumentRevision, ListDocSources, ListRequirements, ParsePreview,
        ReindexDocument, RemoveDocSource, ReviewRequirement, SearchDocument, SetDocAttrs,
        SetDocTags, VerifyConsistency,
    };

    {
        let service = Arc::clone(service);
        let jobs = jobs.clone();
        gateway.register(
            "document.ingest",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let request: DocumentIngest = crate::gateway::decode(input)?;
                let handle = service
                    .ingest(&request_context, &request)
                    .map_err(from_domain)?;
                let data = encode(&handle)?;
                jobs.record(job_record(&request_context, &data, "document.ingest", true));
                Ok(GatewayOutcome::data(data))
            }),
        )?;
    }
    bind!(
        gateway,
        "document.get_ingest_job",
        service,
        get_ingest_job,
        GetJob
    );
    bind!(
        gateway,
        "document.cancel_ingest_job",
        service,
        cancel_ingest_job,
        CancelJob
    );
    bind!(
        gateway,
        "document.get_document",
        service,
        get_document,
        GetDocument
    );
    bind!(
        gateway,
        "document.parse_preview",
        service,
        parse_preview,
        ParsePreview
    );
    bind!(gateway, "document.search", service, search, SearchDocument);
    // OpenViking parity: the download descriptor of one document's original
    // artifact bytes (content-addressed fetch handle + size + media type).
    bind!(
        gateway,
        "document.download",
        service,
        download,
        DocumentDownload
    );
    // tripstream C1: `document.layers` (MAPI-53) — L0/L1/L2 progressive layers.
    bind!(
        gateway,
        "document.layers",
        service,
        document_layers,
        DocumentLayers
    );
    bind!(
        gateway,
        "document.extract_requirements",
        service,
        extract_requirements,
        ExtractRequirements
    );
    bind!(
        gateway,
        "document.extract_relations",
        service,
        extract_relations,
        ExtractRelations
    );
    bind!(
        gateway,
        "document.review_requirement",
        service,
        review_requirement,
        ReviewRequirement
    );
    bind!(
        gateway,
        "document.list_requirements",
        service,
        list_requirements,
        ListRequirements
    );
    bind!(
        gateway,
        "document.verify_consistency",
        service,
        verify_consistency,
        VerifyConsistency
    );
    bind!(
        gateway,
        "document.compare_revisions",
        service,
        compare_revisions,
        DocumentRevisionDiff
    );
    bind!(
        gateway,
        "document.invalidate_revision",
        service,
        invalidate_revision,
        InvalidateDocumentRevision
    );
    bind!(
        gateway,
        "document.get_source_span",
        service,
        get_source_span,
        GetSourceSpan
    );
    // Parity operations (CodeGraph gap closure).
    bind!(
        gateway,
        "document.list_doc_sources",
        service,
        list_doc_sources,
        ListDocSources
    );
    bind!(
        gateway,
        "document.generate_architecture_doc",
        service,
        generate_architecture_doc,
        GenerateArchitectureDoc
    );
    bind!(
        gateway,
        "document.remove_source",
        service,
        remove_source,
        RemoveDocSource
    );
    bind!(
        gateway,
        "document.describe_media",
        service,
        describe_media,
        DescribeMedia
    );
    // ADR-084 (S11): the watch surface. The service methods take scalars,
    // so these are bound by hand (the `bind!` macro fits `&Request` only).
    {
        let service = Arc::clone(service);
        gateway.register(
            "document.watch",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: DocumentWatch| {
                    service
                        .register_watch(
                            request_context,
                            &request.url,
                            &request.source_ref,
                            request.schedule_seconds,
                        )
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let service = Arc::clone(service);
        gateway.register(
            "document.unwatch",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: DocumentUnwatch| {
                    let deleted = service
                        .unwatch(request_context, &request.watch_id)
                        .map_err(from_domain)?;
                    Ok(DocumentUnwatchReceipt { deleted })
                })
            }),
        )?;
    }
    {
        let service = Arc::clone(service);
        gateway.register(
            "document.watch_list",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(
                    ctx,
                    input,
                    |request_context, _request: DocumentWatchList| {
                        let watches = service.list_watches(request_context).map_err(from_domain)?;
                        let items = watches
                            .into_iter()
                            .map(|w| DocumentWatchView {
                                watch_id: w.watch_id,
                                url: w.url,
                                source_ref: w.source_ref,
                                schedule_seconds: w.schedule_seconds,
                                stale: w.stale,
                            })
                            .collect();
                        Ok(DocumentWatchListResult { items })
                    },
                )
            }),
        )?;
    }
    // S12-S08 (G-208): re-index a document (synchronous) or the whole scope
    // (job, cancellable).
    bind!(
        gateway,
        "document.reindex",
        service,
        document_reindex,
        ReindexDocument
    );
    // S12-S09 (G-209): content metadata (ADR-108) — tags (single + batch)
    // and attributes. All writes are `document:index`-gated.
    bind!(
        gateway,
        "document.set_tags",
        service,
        set_document_tags,
        SetDocTags
    );
    bind!(
        gateway,
        "document.batch_set_tags",
        service,
        batch_set_document_tags,
        BatchSetDocTags
    );
    bind!(
        gateway,
        "document.set_attrs",
        service,
        set_document_attrs,
        SetDocAttrs
    );
    Ok(())
}
