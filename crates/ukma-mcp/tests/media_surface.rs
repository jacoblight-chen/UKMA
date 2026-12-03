//! M9-S15: media capability reporting at the gateway (ADR-073).
//!
//! The property under test is the one an operator cares about: the default
//! deployment has no OCR/VLM/transcriber, and asking for one must say so rather
//! than return an empty document. The wired case proves the operation is
//! reachable and produces a derivation with provenance.

use std::sync::Arc;

use document_intelligence::media::{
    InMemoryDerivedArtifacts, MediaCapability, MediaDerivation, MediaProvider, MediaSpec,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-media";
const PROJECT: &str = "project-media";

struct StubOcr;

impl MediaProvider for StubOcr {
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![MediaCapability::Ocr]
    }

    fn describe(
        &self,
        _spec: &MediaSpec<'_>,
        _bytes: &[u8],
    ) -> document_intelligence::Result<MediaDerivation> {
        Ok(MediaDerivation {
            text: "# Receipt\n\nTotal 42.00\n".into(),
            provider: "stub".into(),
            model: "stub-1".into(),
            cost_units: 2,
            truncated: false,
        })
    }
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-media".into(),
        trace_id: "trace-media".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-media".into()),
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-media".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway(services: Services, scopes: &[&str]) -> Gateway {
    let gateway = build(&services).expect("gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant("tester", scopes)))
}

fn call(gateway: &Gateway, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: "document.describe_media".into(),
        context: context(),
        input,
    });
    serde_json::to_value(response).expect("json")
}

#[test]
fn the_default_deployment_reports_capability_unavailable() {
    let gateway = gateway(Services::in_memory(), &["document:index"]);
    let response = call(
        &gateway,
        json!({
            "source": {
                "source_uri": "ukma://tenant-media/project-media/media/a.png",
                "media_type": "image/png",
                "content_hash": format!("sha256:{}", "0".repeat(64)),
                "revision": "r1",
                "language_hint": "en",
                "artifact_ref": "a"
            },
            "capability": "ocr"
        }),
    );
    assert_eq!(response["status"], json!("error"), "{response}");
    assert_eq!(
        response["error"]["code"],
        json!("CAPABILITY_UNAVAILABLE"),
        "{response}"
    );
}

#[test]
fn a_wired_provider_produces_a_marked_derivation() {
    let mut documents = InMemoryDocuments::new();
    let bytes = b"\x89PNG\r\n\x1a\n-not-really-a-png";
    let hash = documents.put("a", bytes);
    let document = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
        .with_media(Arc::new(StubOcr), Arc::new(InMemoryDerivedArtifacts::new()));
    let gateway = gateway(
        Services::in_memory().with_document(Arc::new(document)),
        &["document:index", "document:read"],
    );
    let response = call(
        &gateway,
        json!({
            "source": {
                "source_uri": "ukma://tenant-media/project-media/media/a",
                "media_type": "image/png",
                "content_hash": hash,
                "revision": "r1",
                "language_hint": "en",
                "artifact_ref": "a"
            },
            "capability": "ocr",
            "max_cost_units": 5
        }),
    );
    assert_eq!(response["status"], json!("ok"), "{response}");
    let data = &response["data"];
    assert_eq!(data["capability"], json!("ocr"), "{data}");
    assert_eq!(data["provider"], json!("stub"));
    assert_eq!(data["derived_media_type"], json!("text/markdown"));
    assert_eq!(data["truncated"], json!(false));
    assert!(
        data["document_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty()),
        "{data}"
    );
}
