//! Contract tests for every storage port (§6.2), run against the reference
//! in-memory implementations. Adapters MUST reproduce these semantics.

use std::collections::BTreeMap;

use storage_ports::capabilities::CapabilityProbe;
use storage_ports::testing::{
    InMemoryArtifact, InMemoryFullText, InMemoryMetadata, InMemoryOutbox, InMemoryVector,
};
use storage_ports::{
    validate_scope, ArtifactPort, EmbeddingProfile, FullTextDoc, FullTextPort, MetadataPort,
    Metric, OutboxEvent, OutboxPort, Retention, StorageError, VectorItem, VectorPort,
};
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

fn event(id: &str) -> OutboxEvent {
    OutboxEvent {
        event_id: id.into(),
        event_type: "test.event".into(),
        event_version: 1,
        aggregate_ref: "agg:1".into(),
        aggregate_revision: 1,
        payload: serde_json::json!({"operation_id": "test"}),
        idempotency_key: None,
    }
}

fn profile(profile_id: &str, dimension: usize, metric: Metric) -> EmbeddingProfile {
    EmbeddingProfile {
        profile_id: profile_id.into(),
        model_id: "bge-m3".into(),
        model_revision: "1".into(),
        dimension,
        metric,
        normalization: "l2".into(),
    }
}

// ---------- Artifact ----------

#[test]
fn artifact_is_content_addressed_and_idempotent() {
    let store = InMemoryArtifact::new();
    let s = scope("t", "p");
    let first = store
        .put_immutable(&s, b"hello", "text/plain", Retention::KeepForever)
        .unwrap();
    let second = store
        .put_immutable(&s, b"hello", "text/plain", Retention::KeepForever)
        .unwrap();
    assert_eq!(
        first.hash, second.hash,
        "same bytes => same content address"
    );
    assert!(first.hash.starts_with("sha256:"));
    assert_eq!(store.get(&s, &first.hash).unwrap(), b"hello");
    assert!(store.exists(&s, &first.hash).unwrap());
    assert!(store.verify(&s, &first.hash).unwrap());
}

#[test]
fn artifact_isolated_per_scope() {
    let store = InMemoryArtifact::new();
    let a = scope("tenant-a", "p");
    let b = scope("tenant-b", "p");
    let record = store
        .put_immutable(&a, b"secret", "text/plain", Retention::KeepForever)
        .unwrap();
    assert!(!store.exists(&b, &record.hash).unwrap());
    match store.get(&b, &record.hash) {
        Err(StorageError::NotFound { .. }) => {}
        other => panic!("expected NotFound cross-scope, got {other:?}"),
    }
}

// ---------- Metadata ----------

#[test]
fn metadata_cas_rejects_stale_revision() {
    let store = InMemoryMetadata::new();
    let s = scope("t", "p");
    let created = store
        .put_cas(&s, "k", serde_json::json!({"v": 1}), None)
        .unwrap();
    assert_eq!(created.revision, 1);

    let updated = store
        .put_cas(&s, "k", serde_json::json!({"v": 2}), Some(1))
        .unwrap();
    assert_eq!(updated.revision, 2);
    assert_ne!(created.etag, updated.etag);

    match store.put_cas(&s, "k", serde_json::json!({"v": 3}), Some(1)) {
        Err(StorageError::Conflict {
            expected_revision,
            actual_revision,
            ..
        }) => {
            assert_eq!(expected_revision, 1);
            assert_eq!(actual_revision, 2);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert_eq!(
        store.get(&s, "k").unwrap().unwrap().value,
        serde_json::json!({"v": 2}),
        "failed CAS must not mutate"
    );
}

#[test]
fn metadata_create_only_semantics() {
    let store = InMemoryMetadata::new();
    let s = scope("t", "p");
    match store.put_cas(&s, "missing", serde_json::json!(1), Some(1)) {
        Err(StorageError::Conflict {
            actual_revision, ..
        }) => assert_eq!(actual_revision, 0),
        other => panic!("expected Conflict, got {other:?}"),
    }
}

#[test]
fn metadata_list_pages_with_stable_order() {
    let store = InMemoryMetadata::new();
    let s = scope("t", "p");
    for key in ["a2", "a1", "a3", "b1"] {
        store
            .put_cas(&s, key, serde_json::json!(key), None)
            .unwrap();
    }
    let (first, cursor) = store.list(&s, "a", 2, None).unwrap();
    assert_eq!(
        first.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
        vec!["a1", "a2"]
    );
    let cursor = cursor.expect("cursor for a full page");
    let (second, cursor) = store.list(&s, "a", 2, Some(&cursor)).unwrap();
    assert_eq!(
        second.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
        vec!["a3"]
    );
    assert!(cursor.is_none(), "last page has no cursor");

    // A page that exactly fills `limit` is still the last page: no cursor.
    let (exact, cursor) = store.list(&s, "a", 3, None).unwrap();
    assert_eq!(exact.len(), 3);
    assert!(
        cursor.is_none(),
        "a full final page must not point at an empty page"
    );

    let (all, _) = store.list(&s, "", 10, None).unwrap();
    assert_eq!(all.len(), 4, "empty prefix lists everything in scope");
}

#[test]
fn metadata_manifest_pointer_is_atomic_replacement() {
    let store = InMemoryMetadata::new();
    let s = scope("t", "p");
    assert!(store.get_manifest(&s, "graph").unwrap().is_none());
    store.put_manifest(&s, "graph", "gen-1").unwrap();
    assert_eq!(
        store.get_manifest(&s, "graph").unwrap().as_deref(),
        Some("gen-1")
    );
    store.put_manifest(&s, "graph", "gen-2").unwrap();
    assert_eq!(
        store.get_manifest(&s, "graph").unwrap().as_deref(),
        Some("gen-2")
    );
}

#[test]
fn metadata_single_writer_fencing() {
    let store = InMemoryMetadata::new();
    let s = scope("t", "p");
    store.acquire_writer(&s, "agg:1", "token-a").unwrap();
    store.acquire_writer(&s, "agg:1", "token-a").unwrap();
    match store.acquire_writer(&s, "agg:1", "token-b") {
        Err(StorageError::Conflict { collection, .. }) => assert_eq!(collection, "writer_fence"),
        other => panic!("expected fencing conflict, got {other:?}"),
    }
    assert!(store.acquire_writer(&s, "agg:2", "token-b").is_ok());
}

// ---------- Full text ----------

#[test]
fn fulltext_ranks_by_bm25() {
    let store = InMemoryFullText::new();
    let s = scope("t", "p");
    for (id, text) in [
        ("d1", "graph traversal algorithm"),
        ("d2", "graph"),
        ("d3", "unrelated content"),
    ] {
        store
            .index(
                &s,
                "icu-v1",
                &FullTextDoc {
                    id: id.into(),
                    revision: "r1".into(),
                    fields: BTreeMap::from([("body".to_string(), text.to_string())]),
                },
            )
            .unwrap();
    }
    let hits = store
        .search(&s, "icu-v1", Some("body"), "graph", 10)
        .unwrap();
    assert_eq!(hits.len(), 2, "only matching documents");
    assert_eq!(
        hits[0].id, "d2",
        "shorter document scores higher (BM25 length normalisation)"
    );
    assert!(hits[0].score > hits[1].score);
}

#[test]
fn fulltext_analyzers_and_scopes_are_isolated() {
    let store = InMemoryFullText::new();
    let a = scope("tenant-a", "p");
    let b = scope("tenant-b", "p");
    let doc = FullTextDoc {
        id: "d1".into(),
        revision: "r1".into(),
        fields: BTreeMap::from([("body".to_string(), "alpha beta".to_string())]),
    };
    store.index(&a, "icu-v1", &doc).unwrap();
    assert!(store
        .search(&b, "icu-v1", None, "alpha", 10)
        .unwrap()
        .is_empty());
    assert!(
        store
            .search(&a, "cjk-jieba-v1", None, "alpha", 10)
            .unwrap()
            .is_empty(),
        "analyzer version isolates the index"
    );
    store.delete(&a, "icu-v1", "d1").unwrap();
    assert!(store
        .search(&a, "icu-v1", None, "alpha", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn fulltext_matches_a_cjk_substring_inside_a_run() {
    let store = InMemoryFullText::new();
    let s = scope("t", "p");
    let mut fields = BTreeMap::new();
    fields.insert(
        "content".to_string(),
        "分形記憶系統支援語意檢索".to_string(),
    );
    store
        .index(
            &s,
            "cjk-jieba-v1",
            &FullTextDoc {
                id: "d1".into(),
                revision: "r1".into(),
                fields,
            },
        )
        .unwrap();
    // A query that is only part of the ideograph run still matches.
    let hits = store
        .search(&s, "cjk-jieba-v1", None, "記憶系統", 5)
        .unwrap();
    assert_eq!(hits.len(), 1, "CJK substring must match inside the run");
    // A different analyzer keeps its own namespace.
    assert!(store
        .search(&s, "icu-v1", None, "記憶系統", 5)
        .unwrap()
        .is_empty());
}

// ---------- Scope key ----------

#[test]
fn all_six_scope_fields_isolate_data() {
    use storage_ports::{scope_from_key, scope_key};

    let base = scope("t", "p");
    let session_a = ScopeRef {
        session_id: Some("s1".into()),
        ..base.clone()
    };
    let session_b = ScopeRef {
        session_id: Some("s2".into()),
        ..base.clone()
    };
    let agent_a = ScopeRef {
        agent_id: Some("a1".into()),
        ..base.clone()
    };
    let workspace_a = ScopeRef {
        workspace_id: Some("w1".into()),
        ..base.clone()
    };

    // Every dimension of the scope changes the key: no two scopes collide.
    assert_ne!(scope_key(&base), scope_key(&session_a));
    assert_ne!(scope_key(&session_a), scope_key(&session_b));
    assert_ne!(scope_key(&base), scope_key(&agent_a));
    assert_ne!(scope_key(&base), scope_key(&workspace_a));

    // The key round-trips: every field survives.
    assert_eq!(
        scope_from_key(&scope_key(&session_a)),
        Some(session_a.clone())
    );
    assert_eq!(scope_from_key(&scope_key(&base)), Some(base.clone()));
    // A key from an older (shorter) format is unattributable, never guessed.
    assert_eq!(scope_from_key("t\u{1f}p\u{1f}"), None);

    // Behaviour: the two sessions are different buckets, not one shared one.
    let store = InMemoryOutbox::new();
    store.enqueue(&session_a, event("e1")).unwrap();
    assert!(store
        .pending(&session_b, "consumer", 10)
        .unwrap()
        .is_empty());
    assert_eq!(store.pending(&session_a, "consumer", 10).unwrap().len(), 1);
}

/// RM-B5: the graph port's tenant/project-only scope has ONE canonical key
/// (the six-component `scope_key` with the four optional dimensions empty),
/// and a legacy two-part row rekeys to exactly that key.
#[test]
fn the_graph_scope_key_is_the_canonical_tenant_project_key() {
    use storage_ports::{rekey_legacy_tenant_project_key, scope_key, tenant_project_scope_key};

    let base = scope("t", "p");
    assert_eq!(tenant_project_scope_key("t", "p"), scope_key(&base));

    // A legacy two-part graph key rewrites to the canonical form …
    let legacy = "t\u{1f}p";
    assert_eq!(
        rekey_legacy_tenant_project_key(legacy).as_deref(),
        Some(tenant_project_scope_key("t", "p").as_str())
    );
    // … and an already-canonical key is never rewritten again (idempotent).
    assert_eq!(
        rekey_legacy_tenant_project_key(&tenant_project_scope_key("t", "p")),
        None
    );
    // A narrower scope is a different key: the graph rows of a tenant/project
    // are never confused with a session-scoped row.
    let session_scoped = ScopeRef {
        session_id: Some("s1".into()),
        ..base.clone()
    };
    assert_ne!(
        tenant_project_scope_key("t", "p"),
        scope_key(&session_scoped)
    );
    // Failure: a scope without a tenant or project is refused, never keyed.
    assert!(storage_ports::validate_scope(&scope("", "p")).is_err());
    assert!(storage_ports::validate_scope(&scope("t", " ")).is_err());
}

// ---------- Outbox ----------

#[test]
fn outbox_is_dedup_acked_and_replayable() {
    let store = InMemoryOutbox::new();
    let s = scope("t", "p");
    store.enqueue(&s, event("e1")).unwrap();
    store.enqueue(&s, event("e1")).unwrap();
    assert_eq!(store.len(&s), 1, "duplicate event_id is a no-op");

    let pending = store.pending(&s, "proj-1", 10).unwrap();
    assert_eq!(pending.len(), 1);
    store.ack(&s, "proj-1", "e1").unwrap();
    assert!(store.pending(&s, "proj-1", 10).unwrap().is_empty());

    // a second consumer still sees it: at-least-once per (event_id, consumer)
    assert_eq!(store.pending(&s, "proj-2", 10).unwrap().len(), 1);
}

#[test]
fn outbox_dead_letter_is_recorded() {
    let store = InMemoryOutbox::new();
    let s = scope("t", "p");
    store.enqueue(&s, event("e1")).unwrap();
    store
        .dead_letter(&s, "proj-1", "e1", "schema mismatch")
        .unwrap();
    assert_eq!(store.dead_letters(&s, "proj-1").unwrap(), vec!["e1"]);
    assert!(store.dead_letters(&s, "proj-2").unwrap().is_empty());
}

#[test]
fn outbox_dead_lettered_event_is_never_redelivered() {
    let store = InMemoryOutbox::new();
    let s = scope("t", "p");
    store.enqueue(&s, event("e1")).unwrap();
    store
        .dead_letter(&s, "proj-1", "e1", "poison payload")
        .unwrap();
    assert!(
        store.pending(&s, "proj-1", 10).unwrap().is_empty(),
        "a dead-lettered event must not be offered again (no poison loop)"
    );
    // Dead-lettering twice records one entry, not two.
    store
        .dead_letter(&s, "proj-1", "e1", "poison payload")
        .unwrap();
    assert_eq!(store.dead_letters(&s, "proj-1").unwrap(), vec!["e1"]);
    // Another consumer is unaffected.
    assert_eq!(store.pending(&s, "proj-2", 10).unwrap().len(), 1);
}

// ---------- Vector ----------

#[test]
fn vector_requires_declared_profile() {
    let store = InMemoryVector::new();
    let s = scope("t", "p");
    let item = VectorItem {
        id: "v1".into(),
        revision: "r1".into(),
        vector: vec![1.0, 0.0],
        metadata: BTreeMap::new(),
    };
    match store.upsert(&s, "missing", &[item]) {
        Err(StorageError::ModelProfileMismatch { .. }) => {}
        other => panic!("expected MODEL_PROFILE_MISMATCH, got {other:?}"),
    }
}

#[test]
fn vector_rejects_dimension_and_metric_drift() {
    let store = InMemoryVector::new();
    let s = scope("t", "p");
    store
        .declare_profile(&s, &profile("p1024", 3, Metric::Cosine))
        .unwrap();
    let wrong_dim = VectorItem {
        id: "v1".into(),
        revision: "r1".into(),
        vector: vec![1.0, 0.0],
        metadata: BTreeMap::new(),
    };
    match store.upsert(&s, "p1024", &[wrong_dim]) {
        Err(StorageError::ModelProfileMismatch { detail }) => {
            assert!(detail.contains("requires 3"), "{detail}")
        }
        other => panic!("expected dimension mismatch, got {other:?}"),
    }
    match store.declare_profile(&s, &profile("p1024", 3, Metric::L2)) {
        Err(StorageError::ModelProfileMismatch { .. }) => {}
        other => panic!("expected metric mismatch, got {other:?}"),
    }
}

#[test]
fn vector_search_orders_by_metric_and_filters() {
    let store = InMemoryVector::new();
    let s = scope("t", "p");
    store
        .declare_profile(&s, &profile("cos", 2, Metric::Cosine))
        .unwrap();
    let items = vec![
        VectorItem {
            id: "near".into(),
            revision: "r1".into(),
            vector: vec![1.0, 0.0],
            metadata: BTreeMap::from([("lang".to_string(), "en".to_string())]),
        },
        VectorItem {
            id: "far".into(),
            revision: "r1".into(),
            vector: vec![0.0, 1.0],
            metadata: BTreeMap::from([("lang".to_string(), "zh".to_string())]),
        },
    ];
    store.upsert(&s, "cos", &items).unwrap();
    let hits = store.search(&s, "cos", &[1.0, 0.0], 10, None).unwrap();
    assert_eq!(hits[0].id, "near");
    assert!((hits[0].score - 1.0).abs() < 1e-6);

    let filtered = store
        .search(
            &s,
            "cos",
            &[1.0, 0.0],
            10,
            Some(&BTreeMap::from([("lang".to_string(), "zh".to_string())])),
        )
        .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "far");
}

#[test]
fn vector_l2_is_a_distance() {
    let store = InMemoryVector::new();
    let s = scope("t", "p");
    store
        .declare_profile(&s, &profile("l2", 2, Metric::L2))
        .unwrap();
    store
        .upsert(
            &s,
            "l2",
            &[
                VectorItem {
                    id: "close".into(),
                    revision: "r1".into(),
                    vector: vec![0.1, 0.0],
                    metadata: BTreeMap::new(),
                },
                VectorItem {
                    id: "distant".into(),
                    revision: "r1".into(),
                    vector: vec![9.0, 0.0],
                    metadata: BTreeMap::new(),
                },
            ],
        )
        .unwrap();
    let hits = store.search(&s, "l2", &[0.0, 0.0], 10, None).unwrap();
    assert_eq!(hits[0].id, "close", "lower distance ranks first");
    assert!(hits[0].score < hits[1].score);
}

// ---------- Capability gate ----------

#[test]
fn in_memory_adapter_does_not_satisfy_the_minimum_profile() {
    let capabilities = InMemoryMetadata::new().capabilities();
    let missing = capabilities.missing_required();
    assert!(
        missing.contains(&"durable_outbox"),
        "in-memory must honestly report the missing capability, got {missing:?}"
    );
    assert!(capabilities.assert_minimum_profile().is_err());
}

// ---------- Scope validation ----------

#[test]
fn a_blank_scope_field_is_rejected_with_invalid_argument() {
    match validate_scope(&scope("   ", "p")) {
        Err(StorageError::InvalidArgument { field, .. }) => assert_eq!(field, "tenant_id"),
        other => panic!("expected InvalidArgument for a blank tenant_id, got {other:?}"),
    }
    match validate_scope(&scope("t", "")) {
        Err(StorageError::InvalidArgument { field, .. }) => assert_eq!(field, "project_id"),
        other => panic!("expected InvalidArgument for an empty project_id, got {other:?}"),
    }
    assert!(validate_scope(&scope("t", "p")).is_ok());
}

#[test]
fn port_methods_refuse_a_blank_scope_before_any_io() {
    let store = InMemoryMetadata::new();
    match store.get(&scope("", "p"), "k") {
        Err(StorageError::InvalidArgument { field, .. }) => assert_eq!(field, "tenant_id"),
        other => panic!("expected InvalidArgument from the port, got {other:?}"),
    }
}

// ---------- Error semantics ----------

#[test]
fn only_an_internal_error_is_retryable() {
    assert!(StorageError::Internal("io failed".into()).retryable());
    assert!(!StorageError::NotFound {
        collection: "c",
        key: "k".into()
    }
    .retryable());
    assert!(!StorageError::Conflict {
        collection: "c",
        key: "k".into(),
        expected_revision: 1,
        actual_revision: 2
    }
    .retryable());
    assert!(!StorageError::CapabilityUnavailable { capability: "cas" }.retryable());
    assert!(!StorageError::InvalidArgument {
        field: "f",
        reason: "r".into()
    }
    .retryable());
    assert!(!StorageError::ResourceLimit { limit: 8 }.retryable());
    assert!(!StorageError::ModelProfileMismatch { detail: "d".into() }.retryable());
    assert!(!StorageError::SchemaVersionUnsupported {
        found: 3,
        supported: 2
    }
    .retryable());
    assert!(!StorageError::MigrationChainBroken { from: 1, next: 3 }.retryable());
}

/// A legacy three-component scope key is rekeyed to the canonical
/// six-component form; a canonical key (and anything else) is left alone.
#[test]
fn a_legacy_scope_key_is_rekeyed_and_a_canonical_one_is_not() {
    let legacy = "tenant-a\u{1f}project-1\u{1f}repo-9";
    let rekeyed = storage_ports::rekey_legacy_scope_key(legacy).expect("a legacy key");
    assert_eq!(
        rekeyed,
        storage_ports::scope_key(&ukma_contracts::ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-1".into(),
            repo_id: Some("repo-9".into()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        })
    );
    // Idempotent: the canonical key is not a legacy key.
    assert_eq!(storage_ports::rekey_legacy_scope_key(&rekeyed), None);
    // A non-scope key (no separator) is left alone.
    assert_eq!(
        storage_ports::rekey_legacy_scope_key("graph/manifest"),
        None
    );
}
