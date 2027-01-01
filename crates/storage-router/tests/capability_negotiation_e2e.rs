//! End-to-end functional tests: storage ports + storage router + capability
//! negotiation (§6.2, §6.3, §28.2, §40.5, ADR-021/022/038).
//!
//! Where `storage-ports/tests/port_contract.rs` runs the reference
//! in-memory implementations, this suite is driven by the **real SQLite
//! adapter**: its capabilities come from a live probe (ADR-022: values from
//! real probes, never from configuration claims), and the router is the
//! single decision point for readiness.
//!
//! Paths covered (per acceptance rule):
//! - positive: a probed adapter satisfies the minimum profile; a deployment
//!   of the ports the probe actually serves passes the gate; every port
//!   round-trips through the router;
//! - negative / fail-closed: unserved port, unavailable adapter (reason
//!   surfaced), weak canonical adapter, non-persistent graph deployment;
//! - authorization: tenant isolation on every port — existence is never
//!   leaked (§40.7);
//! - failure: stale CAS, missing profile, dimension mismatch, blank scope,
//!   and non-persistent `flush` all surface the closed v1.2.3 error codes.

use std::collections::BTreeMap;
use std::sync::Arc;

use storage_ports::capabilities::{
    unavailable_adapter, AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::testing::{
    DeclaredProbe, InMemoryArtifact, InMemoryFullText, InMemoryMetadata, InMemoryOutbox,
    InMemoryVector,
};
use storage_ports::{
    EmbeddingProfile, FullTextDoc, Metric, OutboxEvent, Retention, StorageError, VectorItem,
};
use storage_router::{probe_all, Port, StorageRouter};
use ukma_contracts::ScopeRef;

fn scope(tenant: &str, project: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: tenant.into(),
        project_id: project.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn full_profile(adapter_id: &str) -> AdapterCapabilities {
    AdapterCapabilities {
        adapter_id: adapter_id.to_string(),
        adapter_version: "0.1.0".into(),
        backend_kind: BackendKind::Embedded,
        logical_contract_version: "1.2.3".into(),
        adapter_schema_version: "1".into(),
        supported_ports: vec![
            "GraphPort".into(),
            "MetadataPort".into(),
            "FullTextPort".into(),
            "VectorPort".into(),
            "ArtifactPort".into(),
            "OutboxPort".into(),
        ],
        transaction_scope: TransactionScope::MultiAggregate,
        atomic_batch: true,
        write_idempotency: true,
        compare_and_swap: true,
        typed_key_equality: true,
        snapshot_reads: true,
        acl_filtering: true,
        stable_cursor: true,
        native_graph_traversal: true,
        vector_filters: true,
        fulltext_analyzers: vec!["unicode-lower-v1".into()],
        durable_outbox: true,
        durable_canonical_transaction: true,
        delete_tombstone: true,
        backup_restore: true,
        max_batch_size: 1000,
        available: true,
        unavailable_reason: String::new(),
    }
}

/// A router whose declarations are probed (the path `assert_ready` requires
/// for a canonical port: the adapter answers for itself, ADR-022).
fn reference_router(capabilities: Vec<AdapterCapabilities>) -> StorageRouter {
    let probes: Vec<DeclaredProbe> = capabilities.into_iter().map(DeclaredProbe).collect();
    let refs: Vec<&dyn CapabilityProbe> =
        probes.iter().map(|p| p as &dyn CapabilityProbe).collect();
    StorageRouter::new(
        Arc::new(graph_engine::InMemoryGraphStore::new()),
        Arc::new(InMemoryMetadata::new()),
        Arc::new(InMemoryFullText::new()),
        Arc::new(InMemoryVector::new()),
        Arc::new(InMemoryArtifact::new()),
        Arc::new(InMemoryOutbox::new()),
    )
    .with_probes(&refs)
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ukma-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.db"));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    path
}

fn event(id: &str) -> OutboxEvent {
    OutboxEvent {
        event_id: id.into(),
        event_type: "e2e.event".into(),
        event_version: 1,
        aggregate_ref: format!("agg:{id}"),
        aggregate_revision: 1,
        payload: serde_json::json!({"operation_id": "e2e"}),
        idempotency_key: None,
    }
}

// ---------- Capability negotiation: real probe ----------

#[test]
fn a_real_probe_of_the_sqlite_adapter_yields_its_capability_declaration() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("probe")).unwrap();
    let probes: Vec<&dyn CapabilityProbe> = vec![&store];
    let declarations = probe_all(&probes);
    assert_eq!(declarations.len(), 1);
    let declaration = &declarations[0];
    assert_eq!(declaration.adapter_id, "sqlite");
    assert!(declaration.available);
    assert_eq!(declaration.backend_kind, BackendKind::Sql);
    assert_eq!(
        declaration.supported_ports,
        vec![
            "MetadataPort",
            "OutboxPort",
            "FullTextPort",
            "VectorPort",
            "GraphPort"
        ],
        "the probe, not a config claim, decides which ports exist"
    );
    assert!(
        declaration.durable_outbox && declaration.compare_and_swap,
        "probed capabilities of the real backend"
    );
    // RM-E9: no port exposes backup/restore, so the real backend declares it
    // false — this is what the adapter's own probe now answers.
    assert!(
        !declaration.backup_restore,
        "backup_restore has no port to rest on; the declaration must be false"
    );
}

#[test]
fn a_real_sqlite_adapter_satisfies_the_minimum_production_profile() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("gate")).unwrap();
    let capabilities = store.capabilities();
    assert!(capabilities.assert_minimum_profile().is_ok());
    assert!(
        capabilities.missing_required().is_empty(),
        "no required capability may be missing"
    );
    let provided = capabilities.provided();
    for required in AdapterCapabilities::MINIMUM_REQUIRED {
        assert!(
            provided.contains(&required),
            "`{required}` must be provided by the real backend"
        );
    }
}

// ---------- Capability negotiation: fail-closed ----------

#[test]
fn an_unavailable_adapter_fails_closed_and_names_the_reason() {
    // The factory for a backend that exists in the topology but cannot serve.
    let unavailable = unavailable_adapter("pg", BackendKind::Sql, "connection refused (5432)");
    assert!(!unavailable.available);
    match unavailable.assert_minimum_profile() {
        Err(StorageError::CapabilityUnavailable { capability }) => {
            assert_eq!(capability, "adapter_available");
        }
        other => panic!("expected CAPABILITY_UNAVAILABLE, got {other:?}"),
    }

    // The same adapter, attached to the router: startup must fail closed and
    // the operator-facing reason must surface.
    let mut declared = full_profile("pg");
    declared.available = false;
    declared.unavailable_reason = "connection refused (5432)".into();
    let router = reference_router(vec![declared]);
    match router.assert_ready(&[Port::Metadata]) {
        Err(error) => {
            assert!(
                error.to_string().contains("connection refused (5432)"),
                "the reason must reach the operator: {}",
                error
            );
        }
        other => panic!("expected a readiness failure, got {other:?}"),
    }
}

#[test]
fn a_weak_canonical_adapter_fails_canonical_ports_but_passes_derived_ports() {
    let mut weak = full_profile("weak");
    weak.durable_outbox = false;
    let router = reference_router(vec![weak]);
    // Metadata holds canonical data: the gate must refuse.
    match router.assert_ready(&[Port::Metadata]) {
        Err(error) => assert!(
            error.to_string().contains("minimum production profile"),
            "{error}"
        ),
        other => panic!("expected a minimum-profile failure, got {other:?}"),
    }
    // Full-text is a rebuildable projection: no minimum profile applies.
    assert!(router.assert_ready(&[Port::FullText]).is_ok());
}

#[test]
fn a_deployment_requiring_a_persistent_graph_fails_closed() {
    // Honest declaration of a non-persistent, single-writer embedded graph
    // store: it provides none of the 8 required capabilities.
    let honest = AdapterCapabilities {
        adapter_id: "graph-memory".into(),
        adapter_version: "0.1.0".into(),
        backend_kind: BackendKind::Embedded,
        logical_contract_version: "1.2.3".into(),
        adapter_schema_version: "0".into(),
        supported_ports: vec!["GraphPort".into(), "ArtifactPort".into()],
        transaction_scope: TransactionScope::None,
        atomic_batch: false,
        write_idempotency: false,
        compare_and_swap: false,
        typed_key_equality: false,
        durable_canonical_transaction: false,
        delete_tombstone: false,
        snapshot_reads: false,
        acl_filtering: false,
        stable_cursor: false,
        native_graph_traversal: false,
        vector_filters: false,
        fulltext_analyzers: Vec::new(),
        durable_outbox: false,
        backup_restore: false,
        max_batch_size: 0,
        available: true,
        unavailable_reason: String::new(),
    };
    let router = reference_router(vec![honest.clone()]);
    match router.assert_ready(&[Port::Graph, Port::Artifact]) {
        Err(error) => assert!(
            error.to_string().contains("minimum production profile"),
            "{error}"
        ),
        other => panic!("expected a minimum-profile failure, got {other:?}"),
    }
    let missing = honest.missing_required();
    assert_eq!(missing.len(), AdapterCapabilities::MINIMUM_REQUIRED.len());
}

// ---------- Router readiness with the real backend ----------

#[test]
fn the_real_sqlite_adapter_serves_its_declared_ports_through_the_router() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("router")).unwrap();
    let sql = Arc::new(store);
    let probes: Vec<&dyn CapabilityProbe> = vec![sql.as_ref()];
    let router = StorageRouter::new(
        Arc::new(graph_engine::InMemoryGraphStore::new()),
        sql.clone(),
        sql.clone(),
        sql.clone(),
        Arc::new(InMemoryArtifact::new()),
        sql.clone(),
    )
    .with_probes(&probes);

    // Gate: the four ports the probe declares are all served and canonical
    // ones satisfy the minimum profile.
    router
        .assert_ready(&[Port::Metadata, Port::Outbox, Port::FullText, Port::Vector])
        .expect("the real probed backend must pass the gate");
    assert_eq!(router.adapters_for(Port::Metadata), vec!["sqlite"]);

    let s = scope("tenant-e2e", "project-e2e");

    // Metadata: CAS round-trip on the real backend.
    let created = router
        .metadata()
        .put_cas(&s, "mem/e2e", serde_json::json!({"v": 1}), None)
        .unwrap();
    assert_eq!(created.revision, 1);
    assert_eq!(
        router.metadata().get(&s, "mem/e2e").unwrap().unwrap().value,
        serde_json::json!({"v": 1})
    );

    // Outbox: durable at-least-once on the real backend.
    router.outbox().enqueue(&s, event("e2e-1")).unwrap();
    router.outbox().enqueue(&s, event("e2e-1")).unwrap(); // replay is a no-op
    let pending = router.outbox().pending(&s, "consumer-a", 10).unwrap();
    assert_eq!(pending.len(), 1, "duplicate event_id must be deduplicated");
    router.outbox().ack(&s, "consumer-a", "e2e-1").unwrap();
    assert!(router
        .outbox()
        .pending(&s, "consumer-a", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        router.outbox().pending(&s, "consumer-b", 10).unwrap().len(),
        1,
        "at-least-once: another consumer still sees the event"
    );

    // Full-text projection.
    let mut fields = BTreeMap::new();
    fields.insert("body".to_string(), "cutover drill evidence".to_string());
    router
        .fulltext()
        .index(
            &s,
            "icu-v1",
            &FullTextDoc {
                id: "doc-1".into(),
                revision: "r1".into(),
                fields,
            },
        )
        .unwrap();
    let hits = router
        .fulltext()
        .search(&s, "icu-v1", Some("body"), "cutover", 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "doc-1");

    // Vector projection.
    let profile = EmbeddingProfile {
        profile_id: "p-e2e".into(),
        model_id: "bge-m3".into(),
        model_revision: "1".into(),
        dimension: 2,
        metric: Metric::Cosine,
        normalization: "l2".into(),
    };
    router.vector().declare_profile(&s, &profile).unwrap();
    router
        .vector()
        .upsert(
            &s,
            "p-e2e",
            &[VectorItem {
                id: "v1".into(),
                revision: "r1".into(),
                vector: vec![1.0, 0.0],
                metadata: BTreeMap::new(),
            }],
        )
        .unwrap();
    let hits = router
        .vector()
        .search(&s, "p-e2e", &[1.0, 0.0], 10, None)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!((hits[0].score - 1.0).abs() < 1e-6);
}

#[test]
fn a_required_port_with_no_adapter_fails_the_gate() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("nograph")).unwrap();
    let probes: Vec<&dyn CapabilityProbe> = vec![&store];
    // The sqlite adapter now serves the graph port durably; to exercise
    // the "required port with no adapter" gate, simulate a deployment
    // whose probe does not declare it (e.g. a pre-dedicated-store build).
    let mut capabilities = probe_all(&probes);
    for declaration in capabilities.iter_mut() {
        declaration
            .supported_ports
            .retain(|port| port != "GraphPort");
    }
    let sql = Arc::new(store);
    let probe = DeclaredProbe(capabilities.remove(0));
    let refs: Vec<&dyn CapabilityProbe> = vec![&probe];
    let router = StorageRouter::new(
        Arc::new(graph_engine::InMemoryGraphStore::new()),
        sql.clone(),
        sql.clone(),
        sql.clone(),
        Arc::new(InMemoryArtifact::new()),
        sql.clone(),
    )
    .with_probes(&refs);
    // The declaration does not include GraphPort or ArtifactPort.
    match router.assert_ready(&[Port::Graph]) {
        Err(StorageError::CapabilityUnavailable { capability }) => {
            assert_eq!(capability, "GraphPort");
        }
        other => panic!("expected CAPABILITY_UNAVAILABLE, got {other:?}"),
    }
}

// ---------- Full six-port round-trip on the reference backends ----------

#[test]
fn all_six_ports_roundtrip_through_the_router() {
    let router = reference_router(vec![full_profile("reference")]);
    router
        .assert_ready(&[
            Port::Graph,
            Port::Metadata,
            Port::FullText,
            Port::Vector,
            Port::Artifact,
            Port::Outbox,
        ])
        .expect("the reference profile satisfies the gate");

    use graph_engine::{
        DeterministicIdGenerator, EdgeType, GraphEdge, GraphNode, IdGenerator, IdKind, NodeType,
        PropertyMap, ScopeKey,
    };

    let s = scope("tenant-rt", "project-rt");
    let g = ScopeKey::new("tenant-rt", "project-rt");
    let mut ids = DeterministicIdGenerator::default();

    // Artifact: content-addressed, idempotent, verified.
    let first = router
        .artifact()
        .put_immutable(
            &s,
            b"payload",
            "application/octet-stream",
            Retention::KeepForever,
        )
        .unwrap();
    let second = router
        .artifact()
        .put_immutable(
            &s,
            b"payload",
            "application/octet-stream",
            Retention::KeepForever,
        )
        .unwrap();
    assert_eq!(
        first.hash, second.hash,
        "same bytes => same content address"
    );
    assert!(first.hash.starts_with("sha256:"));
    assert_eq!(router.artifact().get(&s, &first.hash).unwrap(), b"payload");
    assert!(router.artifact().verify(&s, &first.hash).unwrap());
    assert!(router.artifact().exists(&s, &first.hash).unwrap());
    match router.artifact().get(&s, "sha256:0000") {
        Err(StorageError::NotFound { .. }) => {}
        other => panic!("expected NOT_FOUND for a missing artifact, got {other:?}"),
    }

    // Metadata: CAS + stale-CAS failure + manifest + writer fencing.
    router
        .metadata()
        .put_cas(&s, "doc/1", serde_json::json!({"v": 1}), None)
        .unwrap();
    router
        .metadata()
        .put_cas(&s, "doc/1", serde_json::json!({"v": 2}), Some(1))
        .unwrap();
    match router
        .metadata()
        .put_cas(&s, "doc/1", serde_json::json!({"v": 3}), Some(1))
    {
        Err(StorageError::Conflict {
            expected_revision,
            actual_revision,
            ..
        }) => {
            assert_eq!(expected_revision, 1);
            assert_eq!(actual_revision, 2);
        }
        other => panic!("expected a CAS conflict, got {other:?}"),
    }
    router
        .metadata()
        .put_manifest(&s, "projection", "gen-1")
        .unwrap();
    assert_eq!(
        router
            .metadata()
            .get_manifest(&s, "projection")
            .unwrap()
            .as_deref(),
        Some("gen-1")
    );
    router
        .metadata()
        .acquire_writer(&s, "agg:1", "token-a")
        .unwrap();
    match router.metadata().acquire_writer(&s, "agg:1", "token-b") {
        Err(StorageError::Conflict { .. }) => {}
        other => panic!("expected a writer-fencing conflict, got {other:?}"),
    }

    // Full-text: index + search + delete.
    let mut fields = BTreeMap::new();
    fields.insert("body".to_string(), "storage router capability".to_string());
    router
        .fulltext()
        .index(
            &s,
            "icu-v1",
            &FullTextDoc {
                id: "rt-doc".into(),
                revision: "r1".into(),
                fields,
            },
        )
        .unwrap();
    assert_eq!(
        router
            .fulltext()
            .search(&s, "icu-v1", None, "capability", 10)
            .unwrap()
            .len(),
        1
    );
    router.fulltext().delete(&s, "icu-v1", "rt-doc").unwrap();
    assert!(router
        .fulltext()
        .search(&s, "icu-v1", None, "capability", 10)
        .unwrap()
        .is_empty());

    // Vector: profile isolation + dimension mismatch failure.
    let profile = EmbeddingProfile {
        profile_id: "rt".into(),
        model_id: "m".into(),
        model_revision: "1".into(),
        dimension: 2,
        metric: Metric::Cosine,
        normalization: "l2".into(),
    };
    router.vector().declare_profile(&s, &profile).unwrap();
    router
        .vector()
        .upsert(
            &s,
            "rt",
            &[VectorItem {
                id: "v".into(),
                revision: "r1".into(),
                vector: vec![1.0, 0.0],
                metadata: BTreeMap::new(),
            }],
        )
        .unwrap();
    match router.vector().upsert(
        &s,
        "rt",
        &[VectorItem {
            id: "bad".into(),
            revision: "r1".into(),
            vector: vec![1.0],
            metadata: BTreeMap::new(),
        }],
    ) {
        Err(StorageError::ModelProfileMismatch { .. }) => {}
        other => panic!("expected MODEL_PROFILE_MISMATCH, got {other:?}"),
    }

    // Outbox: dedup + per-consumer ack + dead letter.
    router.outbox().enqueue(&s, event("rt-1")).unwrap();
    router.outbox().enqueue(&s, event("rt-1")).unwrap();
    assert_eq!(router.outbox().pending(&s, "c1", 10).unwrap().len(), 1);
    router.outbox().ack(&s, "c1", "rt-1").unwrap();
    assert!(router.outbox().pending(&s, "c1", 10).unwrap().is_empty());
    assert_eq!(router.outbox().pending(&s, "c2", 10).unwrap().len(), 1);
    router
        .outbox()
        .dead_letter(&s, "c2", "rt-1", "poison")
        .unwrap();
    assert_eq!(
        router.outbox().dead_letters(&s, "c2").unwrap(),
        vec!["rt-1"]
    );

    // Graph: node + edge + cascading delete + non-persistent flush refusal.
    let node_id = ids.next(IdKind::Node);
    let peer_id = ids.next(IdKind::Node);
    let edge_id = ids.next(IdKind::Edge);
    router
        .graph()
        .put_node(
            &g,
            &GraphNode::new(node_id.clone(), NodeType::Function, PropertyMap::new()),
        )
        .unwrap();
    router
        .graph()
        .put_node(
            &g,
            &GraphNode::new(peer_id.clone(), NodeType::Function, PropertyMap::new()),
        )
        .unwrap();
    router
        .graph()
        .put_edge(
            &g,
            &GraphEdge::new(
                edge_id.clone(),
                node_id.clone(),
                peer_id.clone(),
                EdgeType::Calls,
                PropertyMap::new(),
            ),
        )
        .unwrap();
    assert!(router.graph().get_node(&g, &node_id).unwrap().is_some());
    router.graph().delete_node(&g, &node_id).unwrap();
    assert!(
        router.graph().get_node(&g, &node_id).unwrap().is_none(),
        "the node is gone"
    );
    assert!(
        router.graph().get_edge(&g, &edge_id).unwrap().is_none(),
        "delete_node cascades to incident edges"
    );
    match router.graph().flush() {
        Err(graph_engine::GraphError::CapabilityUnavailable { .. }) => {}
        other => panic!("a non-persistent store must refuse flush, got {other:?}"),
    }
}

// ---------- Authorization: tenant isolation across all ports ----------

#[test]
fn tenant_isolation_holds_across_all_ports() {
    use graph_engine::{
        DeterministicIdGenerator, GraphNode, IdGenerator, IdKind, NodeType, PropertyMap, ScopeKey,
    };

    let router = reference_router(vec![full_profile("iso")]);
    let a = scope("tenant-a", "project-iso");
    let b = scope("tenant-b", "project-iso");

    // Write everything into scope A.
    let record = router
        .artifact()
        .put_immutable(&a, b"secret", "text/plain", Retention::KeepForever)
        .unwrap();
    router
        .metadata()
        .put_cas(&a, "k", serde_json::json!(1), None)
        .unwrap();
    let mut fields = BTreeMap::new();
    fields.insert("body".to_string(), "secret text".to_string());
    router
        .fulltext()
        .index(
            &a,
            "icu-v1",
            &FullTextDoc {
                id: "d".into(),
                revision: "r1".into(),
                fields,
            },
        )
        .unwrap();
    let profile = EmbeddingProfile {
        profile_id: "p".into(),
        model_id: "m".into(),
        model_revision: "1".into(),
        dimension: 1,
        metric: Metric::Dot,
        normalization: "l2".into(),
    };
    router.vector().declare_profile(&a, &profile).unwrap();
    router
        .vector()
        .upsert(
            &a,
            "p",
            &[VectorItem {
                id: "v".into(),
                revision: "r1".into(),
                vector: vec![1.0],
                metadata: BTreeMap::new(),
            }],
        )
        .unwrap();
    router.outbox().enqueue(&a, event("iso-1")).unwrap();

    let ga = ScopeKey::new("tenant-a", "project-iso");
    let gb = ScopeKey::new("tenant-b", "project-iso");
    let mut ids = DeterministicIdGenerator::default();
    let node_id = ids.next(IdKind::Node);
    router
        .graph()
        .put_node(
            &ga,
            &GraphNode::new(node_id.clone(), NodeType::Variable, PropertyMap::new()),
        )
        .unwrap();

    // Scope B sees nothing — and existence is never leaked (§40.7).
    assert!(
        router.metadata().get(&b, "k").unwrap().is_none(),
        "metadata: a foreign-scope read is None"
    );
    match router.artifact().get(&b, &record.hash) {
        Err(StorageError::NotFound { .. }) => {}
        other => panic!("expected NOT_FOUND cross-scope (no existence leak), got {other:?}"),
    }
    assert!(
        router
            .fulltext()
            .search(&b, "icu-v1", None, "secret", 10)
            .unwrap()
            .is_empty(),
        "full text: a foreign scope has no hits"
    );
    assert!(
        router.vector().profile(&b, "p").unwrap().is_none(),
        "vector: profiles are scope-isolated"
    );
    assert!(
        router.outbox().pending(&b, "c1", 10).unwrap().is_empty(),
        "outbox: a foreign scope has no events"
    );
    assert!(
        router.graph().get_node(&gb, &node_id).unwrap().is_none(),
        "graph: a foreign-scope read is None"
    );
}

// ---------- Wiring semantics ----------

#[test]
fn with_capabilities_is_last_write_wins_per_adapter_id() {
    let mut v2 = full_profile("adapter-a");
    v2.adapter_version = "0.2.0".into();
    let router = reference_router(vec![full_profile("adapter-a")]).with_capabilities(vec![v2]);
    let attached = router.capabilities();
    assert_eq!(attached.len(), 1, "same adapter_id replaces, not appends");
    assert_eq!(attached[0].adapter_version, "0.2.0");
}

#[test]
fn adapters_for_lists_every_advertiser_including_unavailable_ones() {
    let mut down = full_profile("adapter-down");
    down.available = false;
    down.unavailable_reason = "maintenance".into();
    let router = reference_router(vec![full_profile("adapter-up"), down]);
    let ids = router.adapters_for(Port::Vector);
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"adapter-up"));
    assert!(ids.contains(&"adapter-down"));
}

// ---------- Failure: error mapping onto the closed v1.2.3 set ----------

#[test]
fn port_failures_surface_the_closed_error_codes() {
    let router = reference_router(vec![full_profile("errors")]);
    let s = scope("tenant-e", "project-e");

    let closed: [&str; 8] = [
        "NOT_FOUND",
        "ETAG_MISMATCH",
        "CAPABILITY_UNAVAILABLE",
        "INVALID_ARGUMENT",
        "RESOURCE_LIMIT",
        "MODEL_PROFILE_MISMATCH",
        "INVALID_SCHEMA",
        "INTERNAL",
    ];

    let cases: Vec<Box<dyn FnOnce() -> StorageError>> = vec![
        // Missing record.
        Box::new(|| router.artifact().get(&s, "sha256:0000").unwrap_err()),
        // Stale CAS.
        Box::new(|| {
            router
                .metadata()
                .put_cas(&s, "e", serde_json::json!(1), None)
                .unwrap();
            router
                .metadata()
                .put_cas(&s, "e", serde_json::json!(2), Some(9))
                .unwrap_err()
        }),
        // Blank scope.
        Box::new(|| {
            let blank = scope("  ", "project-e");
            router.metadata().get(&blank, "e").unwrap_err()
        }),
        // Zero search limit.
        Box::new(|| {
            router
                .fulltext()
                .search(&s, "icu-v1", None, "q", 0)
                .unwrap_err()
        }),
        // Vector: query on an undeclared profile.
        Box::new(|| {
            router
                .vector()
                .search(&s, "undeclared", &[1.0], 1, None)
                .unwrap_err()
        }),
        // Vector: zero k.
        Box::new(|| {
            let profile = EmbeddingProfile {
                profile_id: "e".into(),
                model_id: "m".into(),
                model_revision: "1".into(),
                dimension: 1,
                metric: Metric::Dot,
                normalization: "l2".into(),
            };
            router.vector().declare_profile(&s, &profile).unwrap();
            router
                .vector()
                .search(&s, "e", &[1.0], 0, None)
                .unwrap_err()
        }),
    ];
    for (index, case) in cases.into_iter().enumerate() {
        let error = case();
        assert!(
            closed.contains(&error.code()),
            "case {index}: code {} is outside the closed v1.2.3 set",
            error.code()
        );
    }
    // Non-retryable by default; only INTERNAL is retryable.
    let conflict = router
        .metadata()
        .put_cas(&s, "r", serde_json::json!(1), Some(9))
        .unwrap_err();
    assert!(!conflict.retryable());
}
