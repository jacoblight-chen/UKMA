//! Boot-replay tests for the embedded adapter's derived projections: the
//! full-text / vector caches persisted beside the canonical snapshot are
//! replayed back into the live indexes at `open` (§6.4: rebuildable caches,
//! never the source of truth).

use std::collections::BTreeMap;
use std::path::PathBuf;

use storage_ports::{
    EmbeddingProfile, FullTextDoc, FullTextPort, MetadataPort, Metric, VectorItem, VectorPort,
};
use ukma_adapter_embedded::{default_scope, EmbeddedStore};
use ukma_contracts::ScopeRef;

fn temp_path(tag: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "ukma-embedded-proj-{}-{tag}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    path
}

fn scope() -> ScopeRef {
    default_scope("tenant-a", "project-1")
}

fn profile() -> EmbeddingProfile {
    EmbeddingProfile {
        profile_id: "p1".to_string(),
        model_id: "test-model".to_string(),
        model_revision: "r1".to_string(),
        dimension: 2,
        metric: Metric::Cosine,
        normalization: "l2".to_string(),
    }
}

/// Positive: full-text documents survive a restart — the boot replay puts
/// them back into the live index.
#[test]
fn positive_fulltext_projections_survive_a_restart() {
    let path = temp_path("fulltext");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .index(
                &s,
                "icu-v1",
                &FullTextDoc {
                    id: "doc-1".to_string(),
                    revision: "1".to_string(),
                    fields: BTreeMap::from([("body".to_string(), "survive me".to_string())]),
                },
            )
            .unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let hits = FullTextPort::search(&store, &s, "icu-v1", None, "survive", 10).unwrap();
    assert_eq!(hits.len(), 1, "the indexed document was replayed at open");
    assert_eq!(hits[0].id, "doc-1");
    let _ = std::fs::remove_file(&path);
}

/// Positive: vector profiles and items survive a restart.
#[test]
fn positive_vector_projections_survive_a_restart() {
    let path = temp_path("vector");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store.declare_profile(&s, &profile()).unwrap();
        store
            .upsert(
                &s,
                "p1",
                &[VectorItem {
                    id: "v1".to_string(),
                    revision: "1".to_string(),
                    vector: vec![1.0, 0.0],
                    metadata: BTreeMap::new(),
                }],
            )
            .unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let declared = VectorPort::profile(&store, &s, "p1").unwrap();
    assert!(
        declared.is_some(),
        "the embedding profile was replayed at open"
    );
    let hits = VectorPort::search(&store, &s, "p1", &[1.0, 0.0], 5, None).unwrap();
    assert_eq!(hits.len(), 1, "the vector item was replayed at open");
    assert_eq!(hits[0].id, "v1");
    let _ = std::fs::remove_file(&path);
}

/// Negative: a projection deleted before the flush stays deleted across the
/// restart — the replay must not resurrect it.
#[test]
fn negative_deleted_projections_stay_deleted() {
    let path = temp_path("deleted");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .index(
                &s,
                "icu-v1",
                &FullTextDoc {
                    id: "doc-1".to_string(),
                    revision: "1".to_string(),
                    fields: BTreeMap::from([("body".to_string(), "gone".to_string())]),
                },
            )
            .unwrap();
        FullTextPort::delete(&store, &s, "icu-v1", "doc-1").unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let hits = FullTextPort::search(&store, &s, "icu-v1", None, "gone", 10).unwrap();
    assert!(hits.is_empty(), "the deleted document was not resurrected");
    let _ = std::fs::remove_file(&path);
}

/// Failure path: a snapshot written before the projection cache existed
/// (no cache fields at all) still opens — the caches default to empty and
/// the domains re-index from canonical data.
#[test]
fn failure_a_pre_cache_snapshot_opens_with_empty_projections() {
    let path = temp_path("legacy");
    let s = scope();
    let legacy = format!(
        r#"{{"format":1,"schema_version":{},"entries":{{}},"manifests":{{}},"writers":{{}},"events":{{}},"acked":[],"dead":{{}}}}"#,
        storage_ports::CANONICAL_SCHEMA_VERSION
    );
    std::fs::write(&path, legacy).unwrap();
    let store = EmbeddedStore::open(&path).unwrap();
    let hits = FullTextPort::search(&store, &s, "icu-v1", None, "anything", 10).unwrap();
    assert!(
        hits.is_empty(),
        "the legacy snapshot replays no projections"
    );
    // and the store is fully usable: canonical writes still land.
    store.put_cas(&s, "k", serde_json::json!(1), None).unwrap();
    assert!(store.get(&s, "k").unwrap().is_some());
    let _ = std::fs::remove_file(&path);
}
