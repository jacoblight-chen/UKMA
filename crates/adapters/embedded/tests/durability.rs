//! Durability + capability tests for the embedded adapter (profile A).

use std::collections::BTreeMap;
use std::path::PathBuf;

use storage_ports::capabilities::CapabilityProbe;
use storage_ports::{FullTextDoc, FullTextPort, MetadataPort, OutboxPort, StorageError};
use ukma_adapter_embedded::{default_scope, event, EmbeddedStore};
use ukma_contracts::ScopeRef;

fn temp_path(tag: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("ukma-embedded-{}-{}.json", std::process::id(), tag));
    let _ = std::fs::remove_file(&path);
    path
}

fn scope() -> ScopeRef {
    default_scope("tenant-a", "project-1")
}

#[test]
fn satisfies_the_minimum_production_profile() {
    let path = temp_path("caps");
    let store = EmbeddedStore::open(&path).unwrap();
    let capabilities = store.capabilities();
    assert!(capabilities.available);
    assert_eq!(
        capabilities.missing_required(),
        Vec::<&str>::new(),
        "embedded adapter must provide every minimum-profile capability (§40.5)"
    );
    capabilities.assert_minimum_profile().unwrap();
    // RM-E9: no port exposes backup/restore, so no adapter may claim it.
    assert!(
        !capabilities.backup_restore,
        "backup_restore has no port to rest on; the declaration must be false"
    );
    let _ = std::fs::remove_file(&path);
}

/// A snapshot written before the six-field scope key is rekeyed on open, so an
/// upgraded store keeps serving its rows.
#[test]
fn a_legacy_three_field_bucket_is_rekeyed_on_open() {
    let path = temp_path("rekey");
    // A v1 snapshot keyed by `tenant\x1fproject\x1frepo` (the pre-six-field key).
    let legacy = serde_json::json!({
        "format": 1,
        "schema_version": 1,
        "manifests": {},
        "writers": {},
        "events": {},
        "acked": [],
        "dead": {},
        "entries": {
            "tenant-a\u{1f}project-1\u{1f}": {
                "graph/manifest": {
                    "key": "graph/manifest",
                    "value": {"gen": 7},
                    "revision": 1,
                    "etag": "etag-1"
                }
            }
        }
    });
    std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();

    let store = EmbeddedStore::open(&path).unwrap();
    let entry = store
        .get(&scope(), "graph/manifest")
        .unwrap()
        .expect("the legacy row is reachable under the canonical scope");
    assert_eq!(entry.value, serde_json::json!({"gen": 7}));

    // The flush writes the canonical key back, so the migration is one-time.
    store.flush().unwrap();
    let raw = std::fs::read(&path).unwrap();
    let text = String::from_utf8(raw).unwrap();
    assert!(!text.contains("tenant-a\u{1f}project-1\u{1f}\""), "{text}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn metadata_survives_flush_and_reload() {
    let path = temp_path("metadata");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .put_cas(&s, "graph/manifest", serde_json::json!({"gen": 7}), None)
            .unwrap();
        store.put_manifest(&s, "graph", "gen-7").unwrap();
        store.acquire_writer(&s, "agg:1", "writer-a").unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let entry = store
        .get(&s, "graph/manifest")
        .unwrap()
        .expect("entry survives");
    assert_eq!(entry.value, serde_json::json!({"gen": 7}));
    assert_eq!(entry.revision, 1);
    assert_eq!(
        store.get_manifest(&s, "graph").unwrap().as_deref(),
        Some("gen-7")
    );
    // the fence survived too, so a second writer is still rejected
    match store.acquire_writer(&s, "agg:1", "writer-b") {
        Err(StorageError::Conflict { .. }) => {}
        other => panic!("expected fencing conflict after reload, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unflushed_state_does_not_persist() {
    let path = temp_path("noflush");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store.put_cas(&s, "k", serde_json::json!(1), None).unwrap();
        // deliberately no flush
    }
    let store = EmbeddedStore::open(&path).unwrap();
    assert!(
        store.get(&s, "k").unwrap().is_none(),
        "durability is obtained at flush(), not per mutation"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn outbox_replays_after_reload_and_keeps_ack_state() {
    let path = temp_path("outbox");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .enqueue(&s, event("e1", "memory.episode.committed", 1))
            .unwrap();
        store.enqueue(&s, event("e2", "memory.folded", 1)).unwrap();
        store.ack(&s, "projection", "e1").unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let pending = store.pending(&s, "projection", 10).unwrap();
    assert_eq!(pending.len(), 1, "acked event stays acked; e2 is replayed");
    assert_eq!(pending[0].event_id, "e2");
    // a consumer that never acked sees both
    assert_eq!(store.pending(&s, "audit", 10).unwrap().len(), 2);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn derived_projections_survive_a_restart_via_boot_replay() {
    // Profile A keeps full-text/vector as derived, rebuildable caches (§6.4):
    // they are persisted beside the canonical snapshot and replayed back into
    // the live indexes at `open`, so the serving surface survives a restart.
    // The caches remain rebuildable — the domains may re-index from canonical
    // data at any time.
    let path = temp_path("derived");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .index(
                &s,
                "icu-v1",
                &FullTextDoc {
                    id: "d1".into(),
                    revision: "r1".into(),
                    fields: BTreeMap::from([("body".to_string(), "graph".to_string())]),
                },
            )
            .unwrap();
        assert_eq!(
            store.search(&s, "icu-v1", None, "graph", 10).unwrap().len(),
            1
        );
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    assert_eq!(
        store.search(&s, "icu-v1", None, "graph", 10).unwrap().len(),
        1,
        "the derived projection is replayed at open (§6.4 rebuildable cache)"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn corrupt_file_is_a_typed_error() {
    let path = temp_path("corrupt");
    std::fs::write(&path, b"not a snapshot {").unwrap();
    match EmbeddedStore::open(&path) {
        Err(StorageError::Internal(message)) => assert!(message.contains("corrupt"), "{message}"),
        Ok(_) => panic!("expected a typed error for a corrupt store file"),
        Err(other) => panic!("unexpected error: {other}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn scope_isolation_holds_across_reload() {
    let path = temp_path("isolation");
    let a = default_scope("tenant-a", "project-1");
    let b = default_scope("tenant-b", "project-1");
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .put_cas(&a, "k", serde_json::json!("a"), None)
            .unwrap();
        store
            .put_cas(&b, "k", serde_json::json!("b"), None)
            .unwrap();
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    assert_eq!(
        store.get(&a, "k").unwrap().unwrap().value,
        serde_json::json!("a")
    );
    assert_eq!(
        store.get(&b, "k").unwrap().unwrap().value,
        serde_json::json!("b")
    );
    let _ = std::fs::remove_file(&path);
}

/// RM-E9: the `delete_tombstone` claim, probed rather than asserted.
///
/// The metadata port has no destructive delete: a record is removed by writing
/// a tombstone (the domain's `tombstoned` flag) through `put_cas`, so the store
/// can still observe that the record existed. This is the behaviour the
/// capability declaration rests on — and it survives a reload, which is what
/// makes the tombstone durable rather than a memory artefact.
#[test]
fn a_delete_leaves_an_observable_tombstone() {
    let path = temp_path("tombstone");
    let s = scope();
    {
        let store = EmbeddedStore::open(&path).unwrap();
        store
            .put_cas(
                &s,
                "memory/1",
                serde_json::json!({"tombstoned": false}),
                None,
            )
            .unwrap();
        let tombstone = serde_json::json!({"tombstoned": true});
        let entry = store
            .put_cas(&s, "memory/1", tombstone.clone(), Some(1))
            .expect("a delete is a value update, not a row removal");
        assert_eq!(entry.value, tombstone);
        store.flush().unwrap();
    }
    let store = EmbeddedStore::open(&path).unwrap();
    let observed = store
        .get(&s, "memory/1")
        .unwrap()
        .expect("the tombstone is still observable after a reload");
    assert_eq!(observed.value, serde_json::json!({"tombstoned": true}));
    let listed = store.list(&s, "memory/", 10, None).unwrap().0;
    assert!(
        listed.iter().any(|entry| entry.key == "memory/1"),
        "the tombstoned record stays on the list surface"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unavailable_profile_helper_reports_honestly() {
    let capabilities =
        ukma_adapter_embedded::unavailable_adapter_capabilities("postgres", "no server configured");
    assert!(!capabilities.available);
    assert_eq!(capabilities.unavailable_reason, "no server configured");
    assert!(capabilities.assert_minimum_profile().is_err());
}

#[test]
fn outbox_dead_lettered_event_is_never_redelivered() {
    let path = temp_path("outbox-dead");
    let store = EmbeddedStore::open(&path).unwrap();
    let s = scope();
    store
        .enqueue(&s, event("evt-1", "memory.revision.committed", 1))
        .unwrap();
    store
        .dead_letter(&s, "proj-1", "evt-1", "poison payload")
        .unwrap();
    assert!(
        store.pending(&s, "proj-1", 10).unwrap().is_empty(),
        "a dead-lettered event must not be redelivered (poison loop)"
    );
    // Dead-lettering twice keeps a single record and a deterministic order.
    store
        .dead_letter(&s, "proj-1", "evt-1", "poison payload")
        .unwrap();
    assert_eq!(store.dead_letters(&s, "proj-1").unwrap(), vec!["evt-1"]);
    // A different consumer is unaffected.
    assert_eq!(store.pending(&s, "proj-2", 10).unwrap().len(), 1);
    let _ = std::fs::remove_file(&path);
}
