//! ML-C2 (docs/UKMA_L0-L5_Multilingual_Plan.md): the `ukma.language` producer —
//! namespace vector writes carry the resource's **decided** language so
//! `ShardedVectorStore` actually partitions (D-05: before this, every vector
//! routed to shard 0 because no producer ever wrote the key).
//!
//! The honesty rule (ML-A1) governs the producer: only a **decided** detection
//! (vocabulary evidence or a script-unique answer) produces a tag. An `und-*`
//! candidate (pure Han characters name a script family, not a language) or an
//! undetermined answer (stopword-free Latin) is the honest absence — no key,
//! the vector routes to shard 0, never to a guessed shard.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use memory_domain::domain::{NamespaceMove, NamespaceRef, NamespaceWrite};
use memory_domain::service::{MemoryService, SCOPE_NAMESPACE_WRITE};
use storage_ports::ports::{ArtifactPort, EmbeddingProfile, VectorHit, VectorItem, VectorPort};
use storage_ports::testing::{InMemoryArtifact, InMemoryVector};
use storage_ports::{PortResult, Retention};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-lang";
const PROJECT: &str = "project-lang";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-lang".into(),
        trace_id: "trace-lang".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-lang".into()),
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: vec![SCOPE_NAMESPACE_WRITE.into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn ref_for(path: &str, domain: &str, entity: &str) -> NamespaceRef {
    NamespaceRef {
        path: path.into(),
        domain: domain.into(),
        entity_id: entity.into(),
    }
}

/// A vector port that records the metadata of every upserted item (delegating
/// to a real in-memory store, so the write path's `ensure_profile` and the
/// search stay honest). The recording is what lets the test observe the
/// `ukma.language` key the producer writes — `VectorHit` carries no metadata,
/// so a plain store cannot answer the question.
struct RecordingVector {
    inner: InMemoryVector,
    written: Mutex<Vec<BTreeMap<String, String>>>,
}

impl RecordingVector {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: InMemoryVector::new(),
            written: Mutex::new(Vec::new()),
        })
    }

    fn written(&self) -> Vec<BTreeMap<String, String>> {
        self.written.lock().expect("lock").clone()
    }
}

impl VectorPort for RecordingVector {
    fn shard_count(&self) -> usize {
        self.inner.shard_count()
    }
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        self.inner.declare_profile(scope, profile)
    }
    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        self.inner.profile(scope, profile_id)
    }
    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        self.written
            .lock()
            .expect("lock")
            .extend(items.iter().map(|item| item.metadata.clone()));
        self.inner.upsert(scope, profile_id, items)
    }
    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        self.inner.delete(scope, profile_id, id)
    }
    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        self.inner.search(scope, profile_id, query, k, filter)
    }
}

/// Store `text` as an artifact and return its content ref.
fn store_content(artifacts: &InMemoryArtifact, scope: &ScopeRef, text: &str) -> String {
    artifacts
        .put_immutable(
            scope,
            text.as_bytes(),
            "text/plain; charset=utf-8",
            Retention::KeepForever,
        )
        .expect("store content")
        .hash
}

fn language_of(metadata: &BTreeMap<String, String>) -> Option<&str> {
    metadata
        .get(storage_ports::sharding::LANGUAGE_METADATA_KEY)
        .map(String::as_str)
}

#[test]
fn a_script_decided_resource_carries_its_language_into_the_vector_metadata() {
    // Pure hiragana: a script-unique answer (`ja`), decided — the honest
    // positive case.
    let artifacts = Arc::new(InMemoryArtifact::new());
    let vector = RecordingVector::new();
    let service = MemoryService::new()
        .with_vector(vector.clone())
        .with_artifacts(artifacts.clone());
    let scope = context().scope;
    let content_ref = store_content(&artifacts, &scope, "こんにちは世界");
    service
        .namespace_write(
            &context(),
            &NamespaceWrite {
                resource: ref_for(
                    "ukma://tenant-lang/project-lang/memory/ja-1",
                    "memory",
                    "ja-1",
                ),
                content_ref,
                expected_etag: None,
            },
        )
        .expect("write");
    let written = vector.written();
    assert_eq!(written.len(), 1, "exactly one vector was written");
    assert_eq!(
        language_of(&written[0]),
        Some("ja"),
        "a script-unique detection must reach the vector metadata"
    );
}

#[test]
fn an_und_or_undetermined_resource_carries_no_language_and_routes_to_shard_zero() {
    // Negative half of the honesty rule: pure Han characters name a script
    // family (`und-Hans`), not a language, and stopword-free Latin is
    // undetermined — both are the honest absence (no key → shard 0), never a
    // guessed tag.
    let artifacts = Arc::new(InMemoryArtifact::new());
    let vector = RecordingVector::new();
    let service = MemoryService::new()
        .with_vector(vector.clone())
        .with_artifacts(artifacts.clone());
    let scope = context().scope;
    let han_ref = store_content(&artifacts, &scope, "订单系统已建立");
    service
        .namespace_write(
            &context(),
            &NamespaceWrite {
                resource: ref_for(
                    "ukma://tenant-lang/project-lang/memory/han-1",
                    "memory",
                    "han-1",
                ),
                content_ref: han_ref,
                expected_etag: None,
            },
        )
        .expect("write han");
    let latin_ref = store_content(&artifacts, &scope, "xyz");
    service
        .namespace_write(
            &context(),
            &NamespaceWrite {
                resource: ref_for(
                    "ukma://tenant-lang/project-lang/memory/lat-1",
                    "memory",
                    "lat-1",
                ),
                content_ref: latin_ref,
                expected_etag: None,
            },
        )
        .expect("write latin");
    let written = vector.written();
    assert_eq!(written.len(), 2);
    for metadata in &written {
        assert_eq!(
            language_of(metadata),
            None,
            "an und-* candidate or an undetermined answer must not produce a language key"
        );
    }
}

#[test]
fn a_vocabulary_decided_english_resource_carries_its_language() {
    // The vocabulary layer decides English (stopword evidence); the tag must
    // reach the metadata like the script-unique answer does.
    let artifacts = Arc::new(InMemoryArtifact::new());
    let vector = RecordingVector::new();
    let service = MemoryService::new()
        .with_vector(vector.clone())
        .with_artifacts(artifacts.clone());
    let scope = context().scope;
    let content_ref = store_content(
        &artifacts,
        &scope,
        "the report is stored in the database and was reviewed by the team",
    );
    service
        .namespace_write(
            &context(),
            &NamespaceWrite {
                resource: ref_for(
                    "ukma://tenant-lang/project-lang/memory/en-1",
                    "memory",
                    "en-1",
                ),
                content_ref,
                expected_etag: None,
            },
        )
        .expect("write");
    let written = vector.written();
    assert_eq!(written.len(), 1);
    assert_eq!(language_of(&written[0]), Some("en"));
}

#[test]
fn a_move_carries_the_language_forward_without_re_detection() {
    // Same content, same language: the move writes the target vector with the
    // source's recorded language (no re-read of the content), and the
    // rollback path keeps the tag too.
    let artifacts = Arc::new(InMemoryArtifact::new());
    let vector = RecordingVector::new();
    let service = MemoryService::new()
        .with_vector(vector.clone())
        .with_artifacts(artifacts.clone());
    let scope = context().scope;
    let content_ref = store_content(&artifacts, &scope, "こんにちは世界");
    service
        .namespace_write(
            &context(),
            &NamespaceWrite {
                resource: ref_for(
                    "ukma://tenant-lang/project-lang/memory/ja-move",
                    "memory",
                    "ja-move",
                ),
                content_ref,
                expected_etag: None,
            },
        )
        .expect("write");
    service
        .namespace_move(
            &context(),
            &NamespaceMove {
                source: ref_for(
                    "ukma://tenant-lang/project-lang/memory/ja-move",
                    "memory",
                    "ja-move",
                ),
                target: ref_for(
                    "ukma://tenant-lang/project-lang/memory/ja-moved",
                    "memory",
                    "ja-moved",
                ),
                expected_etag: None,
            },
        )
        .expect("move");
    let written = vector.written();
    assert_eq!(
        written.len(),
        2,
        "the write and the move each wrote a vector"
    );
    assert_eq!(
        language_of(&written[1]),
        Some("ja"),
        "the moved vector must carry the source's language forward"
    );
}
