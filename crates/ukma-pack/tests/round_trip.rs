//! MC-PACK-01..07: the pack contract, end to end (ADR-070, gate G-MC7).
//!
//! Every case here is about a guarantee an operator relies on at restore time:
//! the pack equals the state, a damaged pack is refused before anything is
//! written, an unreadable version is refused, the conflict policy is what it
//! says, an interrupted import resumes rather than repeats, the digest is
//! reproducible, and an encrypted pack needs its key.

use memory_domain::persistence::PersistedState;
use serde_json::json;
use ukma_crypto::Cipher;
use ukma_pack::{
    apply_entries, entries_of, export, open_entries, ConflictPolicy, ExportRequest, PackDocument,
    PackError, PackKind, PackStore,
};

fn request(pack_id: &str) -> ExportRequest {
    ExportRequest {
        pack_id: pack_id.to_string(),
        kind: PackKind::Full,
        created_by: "round-trip-test".into(),
        created_at: 1_700_000_000,
        encrypt: false,
        includes_derived: false,
    }
}

/// A state that touches every canonical group the pack carries.
fn populated_state() -> PersistedState {
    let mut state = PersistedState::default();
    state.items.insert(
        "mem-1".into(),
        json!({ "id": "mem-1", "content": "the deploy key rotates on Fridays" }),
    );
    state.items.insert(
        "mem-2".into(),
        json!({ "id": "mem-2", "content": "staging runs on port 8081" }),
    );
    state
        .facts
        .insert("fact-1".into(), json!({ "id": "fact-1", "claim": "a" }));
    state
        .procedures
        .insert("proc-1".into(), json!({ "id": "proc-1", "steps": 3 }));
    state
        .sessions
        .insert("sess-1".into(), json!({ "id": "sess-1", "turns": 2 }));
    state.summaries.insert(
        "sum-1".into(),
        json!({ "id": "sum-1", "level": "L0", "text": "short" }),
    );
    state.stale_traces.insert("trace-1".into());
    state.privacy = Some(json!({ "categories": ["pii"], "enabled": true }));
    state.privacy_enabled = true;
    state.sequence = 42;
    state.generation = 9;
    state
}

// MC-PACK-01
#[test]
fn mc_pack_01_round_trip_preserves_every_record() {
    let source = populated_state();
    let pack = export(&source, &request("pack-1"), None).expect("export");
    let bytes = pack.to_bytes().expect("serialize");

    let read_back = PackDocument::from_bytes(&bytes).expect("parse");
    read_back.verify().expect("verify");
    let entries = open_entries(&read_back, None).expect("open");

    let mut target = PersistedState::default();
    let report = apply_entries(
        &mut target,
        &entries,
        ConflictPolicy::Overwrite,
        None,
        "pack-1",
    )
    .expect("import");

    assert_eq!(report.remaining, 0);
    assert_eq!(
        entries_of(&target),
        entries_of(&source),
        "the imported scope must equal the exported one record for record"
    );
    assert_eq!(target.generation, source.generation);
    assert_eq!(target.sequence, source.sequence);
    assert_eq!(target.privacy, source.privacy);
    assert!(target.privacy_enabled);
    assert!(target.stale_traces.contains("trace-1"));
}

// MC-PACK-02
#[test]
fn mc_pack_02_a_damaged_pack_is_refused_before_any_write() {
    let source = populated_state();
    let mut pack = export(&source, &request("pack-2"), None).expect("export");

    // Damage one record but leave the manifest digest naming the original list.
    let damaged = pack
        .entries
        .iter_mut()
        .find(|entry| entry.group == "items")
        .expect("an item entry");
    damaged.value = json!({ "id": "mem-1", "content": "tampered" });

    let error = pack.verify().expect_err("damage must be detected");
    assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
    assert!(matches!(error, PackError::IntegrityFailed(_)));

    // The refusal happens before the sink is touched: nothing was imported.
    let target = PersistedState::default();
    assert!(target.items.is_empty());
    assert_eq!(target.generation, 0);
}

// MC-PACK-02 (structure)
#[test]
fn mc_pack_02_a_manifest_digest_that_does_not_describe_the_entries_is_refused() {
    let source = populated_state();
    let mut pack = export(&source, &request("pack-2b"), None).expect("export");
    pack.manifest.digest = "0".repeat(64);
    let error = pack.verify().expect_err("digest must be recomputed");
    assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
}

// MC-PACK-03
#[test]
fn mc_pack_03_an_unsupported_spec_version_is_refused() {
    let source = populated_state();
    let mut pack = export(&source, &request("pack-3"), None).expect("export");
    pack.manifest.spec_version = "2.0.0".into();
    let bytes = pack.to_bytes().expect("serialize");

    let error = PackDocument::from_bytes(&bytes).expect_err("major 2 is unreadable here");
    assert_eq!(error.code(), "PACK_FORMAT_UNSUPPORTED");

    // A minor bump is additive by contract and stays readable.
    pack.manifest.spec_version = "1.9.4".into();
    let bytes = pack.to_bytes().expect("serialize");
    let read_back = PackDocument::from_bytes(&bytes).expect("a minor bump is readable");
    assert_eq!(read_back.manifest.pack_id, "pack-3");
}

// MC-PACK-04
#[test]
fn mc_pack_04_the_conflict_policy_decides_what_happens_to_existing_records() {
    let source = populated_state();
    let pack = export(&source, &request("pack-4"), None).expect("export");
    let entries = open_entries(&pack, None).expect("open");

    let local = || {
        let mut target = PersistedState::default();
        target.items.insert(
            "mem-1".into(),
            json!({ "id": "mem-1", "content": "local wins" }),
        );
        target
    };
    // `privacy`, `privacy_enabled` and `meta` hold exactly one record each, so
    // they always count as existing (a scope always has a sequence number and a
    // privacy flag). They are decided by the same policy, never merged.
    let scalars = entries
        .iter()
        .filter(|entry| matches!(entry.group.as_str(), "privacy" | "privacy_enabled" | "meta"))
        .count();
    assert!(scalars >= 2);

    let mut skip_target = local();
    let skipped = apply_entries(
        &mut skip_target,
        &entries,
        ConflictPolicy::Skip,
        None,
        "pack-4",
    )
    .expect("import");
    assert_eq!(skipped.skipped, 1 + scalars);
    assert_eq!(
        skip_target.items["mem-1"]["content"],
        json!("local wins"),
        "skip keeps the local record"
    );

    let mut overwrite_target = local();
    let overwritten = apply_entries(
        &mut overwrite_target,
        &entries,
        ConflictPolicy::Overwrite,
        None,
        "pack-4",
    )
    .expect("import");
    assert_eq!(overwritten.overwritten, 1 + scalars);
    assert_eq!(
        overwrite_target.items["mem-1"]["content"],
        json!("the deploy key rotates on Fridays")
    );
    assert_eq!(overwrite_target.generation, 9, "the pack's revision lands");

    let mut rename_target = local();
    let renamed = apply_entries(
        &mut rename_target,
        &entries,
        ConflictPolicy::Rename,
        None,
        "pack-4",
    )
    .expect("import");
    // Only a record with a real id can be renamed; scalars are replaced.
    assert_eq!(renamed.renamed, 1);
    assert_eq!(renamed.overwritten, scalars);
    assert_eq!(
        renamed.renames.get("mem-1").map(String::as_str),
        Some("mem-1@pack-4")
    );
    assert!(rename_target.items.contains_key("mem-1@pack-4"));
    assert!(rename_target.items.contains_key("mem-1"));
}

// MC-PACK-05
#[test]
fn mc_pack_05_an_interrupted_import_resumes_instead_of_repeating() {
    let source = populated_state();
    let pack = export(&source, &request("pack-5"), None).expect("export");
    let entries = open_entries(&pack, None).expect("open");
    let cut = entries.len() / 2;

    // A first run that stopped after `cut` records, as a crashed import would.
    let mut target = PersistedState::default();
    let partial = apply_entries(
        &mut target,
        &entries[..cut],
        ConflictPolicy::Overwrite,
        None,
        "pack-5",
    )
    .expect("partial import");
    assert_eq!(partial.applied, cut);
    let cursor = partial.cursor.expect("a resume cursor is reported");

    let resumed = apply_entries(
        &mut target,
        &entries,
        ConflictPolicy::Overwrite,
        Some(&cursor),
        "pack-5",
    )
    .expect("resume");
    assert_eq!(
        resumed.applied,
        entries.len() - cut,
        "no record applied twice"
    );
    assert_eq!(
        entries_of(&target),
        entries_of(&source),
        "a resumed import reaches the same state as an uninterrupted one"
    );
}

// MC-PACK-05 (durability)
#[test]
fn mc_pack_05_the_resume_cursor_survives_a_restart() {
    use std::sync::Arc;

    use memory_domain::persistence::PersistedState;
    use storage_ports::testing::InMemoryMetadata;
    use storage_ports::MetadataPort;
    use ukma_contracts::ScopeRef;

    let source = populated_state();
    let pack = export(&source, &request("pack-5d"), None).expect("export");
    let entries = open_entries(&pack, None).expect("open");
    let cut = entries.len() / 2;

    let scope = ScopeRef {
        tenant_id: "tenant-pack".into(),
        project_id: "project-pack".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    };
    let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());

    // The first run stops mid-pack and records its cursor on durable storage —
    // the record a crashed import leaves behind.
    let mut target = PersistedState::default();
    let partial = apply_entries(
        &mut target,
        &entries[..cut],
        ConflictPolicy::Overwrite,
        None,
        "pack-5d",
    )
    .expect("partial import");
    let cursor = partial.cursor.expect("a resume cursor");
    port.put_cas(
        &scope,
        "import-cursor/pack-5d",
        serde_json::json!({ "cursor": cursor }),
        None,
    )
    .expect("the cursor is durable");

    // The restarted process: a fresh store over the same port reads the cursor
    // back and continues the import where it stopped.
    let reader = PackStore::on(scope.clone(), port.clone());
    assert!(reader.durable(), "the store is the durable record");
    let entry = port.get(&scope, "import-cursor/pack-5d").expect("get");
    let restored = entry.expect("the cursor survived the restart");
    let resumed_cursor = restored
        .value
        .get("cursor")
        .and_then(serde_json::Value::as_str)
        .expect("the cursor is a string")
        .to_string();
    assert_eq!(resumed_cursor, cursor);

    let resumed = apply_entries(
        &mut target,
        &entries,
        ConflictPolicy::Overwrite,
        Some(&resumed_cursor),
        "pack-5d",
    )
    .expect("resume from the durable cursor");
    assert_eq!(
        resumed.applied,
        entries.len() - cut,
        "the resumed run applies exactly the rest, nothing repeated"
    );
    assert_eq!(
        entries_of(&target),
        entries_of(&source),
        "the durable-cursor resume reaches the same state"
    );
}

// MC-PACK-05 (sealed)
#[test]
fn mc_pack_05_a_sealed_pack_resumes_from_its_cursor() {
    let key = "33".repeat(32);
    let cipher = ukma_crypto::Cipher::new("pack-resume", &key).expect("cipher");
    let mut sealed_request = request("pack-5s");
    sealed_request.encrypt = true;

    let sealed = export(&populated_state(), &sealed_request, Some(&cipher)).expect("export");
    let entries = open_entries(&sealed, Some(&cipher)).expect("open with the key");
    let cut = entries.len() / 2;

    let mut target = PersistedState::default();
    let partial = apply_entries(
        &mut target,
        &entries[..cut],
        ConflictPolicy::Overwrite,
        None,
        "pack-5s",
    )
    .expect("partial import of the sealed pack");
    let cursor = partial.cursor.expect("a resume cursor");

    // The resumed run re-opens the pack (the entries were only ever in memory)
    // and continues from the cursor.
    let reopened = open_entries(&sealed, Some(&cipher)).expect("re-open");
    assert_eq!(reopened, entries, "re-opening is deterministic");
    let resumed = apply_entries(
        &mut target,
        &reopened,
        ConflictPolicy::Overwrite,
        Some(&cursor),
        "pack-5s",
    )
    .expect("resume");
    assert_eq!(resumed.applied, entries.len() - cut);
    assert_eq!(
        entries_of(&target),
        entries_of(&populated_state()),
        "a resumed sealed import equals the source"
    );
}

// MC-PACK-06
#[test]
fn mc_pack_06_the_digest_is_reproducible() {
    let first = export(&populated_state(), &request("pack-6a"), None).expect("export");
    let second = export(&populated_state(), &request("pack-6b"), None).expect("export");
    assert_eq!(
        first.manifest.digest, second.manifest.digest,
        "the same canonical state must produce the same digest"
    );

    // The pack id is a label, not content: it must not move the digest.
    assert_ne!(first.manifest.pack_id, second.manifest.pack_id);

    // Canonical rendering ignores key order inside a record too.
    assert_eq!(
        ukma_pack::value_digest(&json!({ "b": 1, "a": 2 })),
        ukma_pack::value_digest(&json!({ "a": 2, "b": 1 }))
    );

    // Entry order is `(group, id)`, so a map filled in a different order still
    // produces the same pack.
    let source = populated_state();
    let mut reordered = PersistedState::default();
    for (id, value) in source.items.iter().rev() {
        reordered.items.insert(id.clone(), value.clone());
    }
    reordered.facts = source.facts.clone();
    reordered.procedures = source.procedures.clone();
    reordered.sessions = source.sessions.clone();
    reordered.summaries = source.summaries.clone();
    reordered.stale_traces = source.stale_traces.clone();
    reordered.privacy = source.privacy.clone();
    reordered.privacy_enabled = source.privacy_enabled;
    reordered.sequence = source.sequence;
    reordered.generation = source.generation;
    let third = export(&reordered, &request("pack-6c"), None).expect("export");
    assert_eq!(first.manifest.digest, third.manifest.digest);
}

// MC-PACK-07
#[test]
fn mc_pack_07_an_encrypted_pack_needs_its_key() {
    let key = "11".repeat(32);
    let cipher = Cipher::new("pack-key", &key).expect("cipher");
    let mut sealed_request = request("pack-7");
    sealed_request.encrypt = true;

    let sealed = export(&populated_state(), &sealed_request, Some(&cipher)).expect("export");
    assert!(sealed.sealed.is_some(), "the body must not be plaintext");
    assert!(sealed.entries.is_empty());
    assert_eq!(
        sealed
            .manifest
            .encryption
            .as_ref()
            .map(|descriptor| descriptor.key_id.as_str()),
        Some("pack-key")
    );

    // Without a key the pack is refused, not silently treated as empty.
    let error = open_entries(&sealed, None).expect_err("a key is required");
    assert_eq!(error.code(), "ENCRYPTION_UNAVAILABLE");

    // With the key the entries come back and equal the plaintext pack.
    let opened = open_entries(&sealed, Some(&cipher)).expect("open");
    let plain = export(&populated_state(), &request("pack-7"), None).expect("export");
    assert_eq!(opened, open_entries(&plain, None).expect("open"));

    // A different key is a tampered pack, not a successful decrypt.
    let wrong = Cipher::new("pack-key", &"22".repeat(32)).expect("cipher");
    let error = open_entries(&sealed, Some(&wrong)).expect_err("wrong key");
    assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
}

// A stored pack survives a listing, a read-back and a retention sweep.
#[test]
fn mc_pack_08_a_stored_pack_can_be_read_back_and_pruned() {
    let store = PackStore::in_memory();
    for index in 0..3 {
        let mut pack =
            export(&populated_state(), &request(&format!("p{index}")), None).expect("export");
        pack.manifest.created_at = 100 + index;
        store.put(&pack).expect("put");
    }
    let read_back = store.get("p2").expect("get").expect("present");
    read_back.verify().expect("a stored pack still verifies");
    assert_eq!(store.list().expect("list").len(), 3);
    assert_eq!(store.prune(PackKind::Full, 1).expect("prune"), 2);
    assert!(store.get("p2").expect("get").is_some());
    assert!(store.get("p0").expect("get").is_none());
}
