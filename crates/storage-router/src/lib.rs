//! Storage router: the single place that decides which adapter serves a port.
//!
//! Rules (§6.3, §28.2, §40.5, ADR-038):
//! - every port the deployment requires MUST have an adapter;
//! - every such adapter MUST be `available`;
//! - adapters holding **canonical** data (metadata, outbox) MUST satisfy the
//!   minimum production profile, otherwise startup fails;
//! - unavailable adapters are never silently substituted.

pub mod backup;
pub mod cutover;

use std::sync::Arc;

use storage_ports::capabilities::{AdapterCapabilities, CapabilityProbe};
use storage_ports::error::{PortResult, StorageError};
use storage_ports::{ArtifactPort, FullTextPort, GraphPort, MetadataPort, OutboxPort, VectorPort};

/// Ports the deployment can require.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Port {
    /// Graph storage (`graph_engine::GraphStore`).
    Graph,
    /// Canonical metadata.
    Metadata,
    /// Full-text projection.
    FullText,
    /// Vector projection.
    Vector,
    /// Immutable artifacts.
    Artifact,
    /// Durable outbox.
    Outbox,
}

impl Port {
    /// Stable name used in capability declarations.
    pub fn as_str(self) -> &'static str {
        match self {
            Port::Graph => "GraphPort",
            Port::Metadata => "MetadataPort",
            Port::FullText => "FullTextPort",
            Port::Vector => "VectorPort",
            Port::Artifact => "ArtifactPort",
            Port::Outbox => "OutboxPort",
        }
    }

    /// Whether the port holds canonical (non-rebuildable) data.
    pub fn is_canonical(self) -> bool {
        matches!(
            self,
            Port::Graph | Port::Metadata | Port::Artifact | Port::Outbox
        )
    }
}

/// All ports wired to concrete adapters.
pub struct StorageRouter {
    graph: Arc<dyn GraphPort>,
    metadata: Arc<dyn MetadataPort>,
    fulltext: Arc<dyn FullTextPort>,
    vector: Arc<dyn VectorPort>,
    artifact: Arc<dyn ArtifactPort>,
    outbox: Arc<dyn OutboxPort>,
    capabilities: Vec<AdapterCapabilities>,
    /// Adapter ids whose declaration came from a live `CapabilityProbe`.
    probed: std::collections::BTreeSet<String>,
    /// Declared vector shard count for query routing (FC-D1). `1` is the
    /// undeclared/single-collection default; a deployment that partitions the
    /// vector space declares its real count with
    /// [`StorageRouter::with_vector_shards`], and [`StorageRouter::assert_ready`]
    /// refuses a count the attached vector adapter does not physically provide.
    vector_shards: usize,
}

impl StorageRouter {
    /// Build a router from concrete adapters.
    pub fn new(
        graph: Arc<dyn GraphPort>,
        metadata: Arc<dyn MetadataPort>,
        fulltext: Arc<dyn FullTextPort>,
        vector: Arc<dyn VectorPort>,
        artifact: Arc<dyn ArtifactPort>,
        outbox: Arc<dyn OutboxPort>,
    ) -> Self {
        Self {
            graph,
            metadata,
            fulltext,
            vector,
            artifact,
            outbox,
            capabilities: Vec::new(),
            probed: std::collections::BTreeSet::new(),
            vector_shards: 1,
        }
    }

    /// Declare the vector shard count the deployment partitions vectors into
    /// (FC-D1). The declaration is validated against the attached vector
    /// adapter's physical `shard_count` by [`StorageRouter::assert_ready`]:
    /// a deployment may never require more shards than the adapter provides.
    pub fn with_vector_shards(mut self, shards: usize) -> Self {
        self.vector_shards = shards;
        self
    }

    /// The declared vector shard count.
    pub fn vector_shards(&self) -> usize {
        self.vector_shards
    }

    /// Route a query language to its vector shard (FC-D1): the deterministic
    /// `storage_ports::language_shard` mapping within the declared shard
    /// count. `None` (no language signal) routes to shard 0. Returns `None`
    /// only for an undeclared (zero) shard set ??there is no shard to route
    /// to, and inventing one would be a fabrication.
    pub fn vector_shard_for(&self, language: Option<&str>) -> Option<usize> {
        storage_ports::language_shard(language, self.vector_shards)
    }

    /// Fail closed when the declared vector shard count exceeds what the
    /// attached vector adapter physically provides (FC-D1). The adapter's
    /// `shard_count` is a probe fact; a declaration above it is a deployment
    /// that would silently lose shards.
    pub fn assert_vector_shards(&self) -> PortResult<()> {
        if self.vector_shards <= self.vector.shard_count() {
            return Ok(());
        }
        Err(StorageError::InvalidArgument {
            field: "vector_shards",
            reason: format!(
                "the deployment declares {} vector shards but the attached adapter \
                 physically provides {} (CAPABILITY_UNAVAILABLE: VectorPort.shard_count)",
                self.vector_shards,
                self.vector.shard_count()
            ),
        })
    }

    /// Attach a **declaration** (last write wins per `adapter_id`).
    ///
    /// A declaration is not a probe: it records what the deployment says, and
    /// `assert_ready` will not accept it for a canonical port. Use
    /// [`StorageRouter::with_probes`] for that. Kept for the non-canonical
    /// declarations (a development-grade graph store, a test double).
    pub fn with_capabilities(mut self, capabilities: Vec<AdapterCapabilities>) -> Self {
        for capability in capabilities {
            self.capabilities
                .retain(|existing| existing.adapter_id != capability.adapter_id);
            self.capabilities.push(capability);
        }
        self
    }

    /// Attach the capabilities the **attached adapters themselves report**
    /// (`CapabilityProbe`), and record them as probed.
    ///
    /// Readiness for a canonical port is decided by these: a hand-written
    /// declaration can describe an adapter that is not there, a probe is the
    /// adapter answering for itself (ADR-022).
    pub fn with_probes(mut self, probes: &[&dyn CapabilityProbe]) -> Self {
        for probe in probes {
            let capability = probe.capabilities();
            self.probed.insert(capability.adapter_id.clone());
            self.capabilities
                .retain(|existing| existing.adapter_id != capability.adapter_id);
            self.capabilities.push(capability);
        }
        self
    }

    /// Probed capabilities of every attached adapter.
    pub fn capabilities(&self) -> &[AdapterCapabilities] {
        &self.capabilities
    }

    /// Declarations that were never probed (no `with_probes` for this adapter).
    ///
    /// Empty in a composition that probes every adapter; a non-empty list is
    /// the audit trail of a declaration nobody verified.
    pub fn unprobed_declarations(&self) -> Vec<&str> {
        self.capabilities
            .iter()
            .filter(|adapter| !self.probed.contains(&adapter.adapter_id))
            .map(|adapter| adapter.adapter_id.as_str())
            .collect()
    }

    /// Fail-closed readiness check for the ports a profile requires.
    pub fn assert_ready(&self, required: &[Port]) -> PortResult<()> {
        for port in required {
            let serving: Vec<&AdapterCapabilities> = self
                .capabilities
                .iter()
                .filter(|adapter| {
                    adapter
                        .supported_ports
                        .iter()
                        .any(|name| name == port.as_str())
                })
                .collect();
            if serving.is_empty() {
                return Err(StorageError::CapabilityUnavailable {
                    capability: port.as_str(),
                });
            }
            if !serving.iter().any(|adapter| adapter.available) {
                let reason = serving
                    .iter()
                    .map(|adapter| {
                        format!(
                            "{}: {}",
                            adapter.adapter_id,
                            adapter.unavailable_reason.as_str()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(StorageError::Internal(format!(
                    "no available adapter for {} ({reason})",
                    port.as_str()
                )));
            }
            if port.is_canonical() {
                let passing = serving
                    .iter()
                    .filter(|adapter| adapter.available)
                    .any(|adapter| adapter.assert_minimum_profile().is_ok());
                if !passing {
                    return Err(StorageError::Internal(format!(
                        "no adapter for {} satisfies the minimum production profile (§40.5)",
                        port.as_str()
                    )));
                }
                // A canonical port is decided by what the adapter reported for
                // itself, never by a declaration somebody typed: an adapter the
                // router knows only from a declaration is no evidence that the
                // port is there (ADR-022).
                let probed = serving
                    .iter()
                    .filter(|adapter| adapter.available)
                    .any(|adapter| {
                        self.probed.contains(&adapter.adapter_id)
                            && adapter.assert_minimum_profile().is_ok()
                    });
                if !probed {
                    return Err(StorageError::Internal(format!(
                        "no probed adapter for {} satisfies the minimum production profile \
                         (the declaration was never probed: CAPABILITY_UNAVAILABLE)",
                        port.as_str()
                    )));
                }
            }
            // FC-D1: a required vector port must also physically provide the
            // declared shard count.
            if *port == Port::Vector {
                self.assert_vector_shards()?;
            }
        }
        Ok(())
    }

    /// Graph port.
    pub fn graph(&self) -> &Arc<dyn GraphPort> {
        &self.graph
    }

    /// Metadata port.
    pub fn metadata(&self) -> &Arc<dyn MetadataPort> {
        &self.metadata
    }

    /// Full-text port.
    pub fn fulltext(&self) -> &Arc<dyn FullTextPort> {
        &self.fulltext
    }

    /// Vector port.
    pub fn vector(&self) -> &Arc<dyn VectorPort> {
        &self.vector
    }

    /// Artifact port.
    pub fn artifact(&self) -> &Arc<dyn ArtifactPort> {
        &self.artifact
    }

    /// Outbox port.
    pub fn outbox(&self) -> &Arc<dyn OutboxPort> {
        &self.outbox
    }

    /// Adapter ids that advertise a port, available or not.
    pub fn adapters_for(&self, port: Port) -> Vec<&str> {
        self.capabilities
            .iter()
            .filter(|adapter| {
                adapter
                    .supported_ports
                    .iter()
                    .any(|name| name == port.as_str())
            })
            .map(|adapter| adapter.adapter_id.as_str())
            .collect()
    }
}

/// Collect capabilities from a heterogeneous set of probes.
pub fn probe_all(probes: &[&dyn CapabilityProbe]) -> Vec<AdapterCapabilities> {
    probes.iter().map(|probe| probe.capabilities()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use storage_ports::capabilities::BackendKind;
    use storage_ports::testing::{
        InMemoryArtifact, InMemoryFullText, InMemoryMetadata, InMemoryOutbox, InMemoryVector,
    };
    use storage_ports::TransactionScope;

    /// A router whose declarations are **probed** (the adapter-answers-for-itself
    /// path `assert_ready` requires for a canonical port).
    fn wired(capabilities: Vec<AdapterCapabilities>) -> StorageRouter {
        let probes: Vec<storage_ports::testing::DeclaredProbe> = capabilities
            .into_iter()
            .map(storage_ports::testing::DeclaredProbe)
            .collect();
        let refs: Vec<&dyn CapabilityProbe> = probes
            .iter()
            .map(|probe| probe as &dyn CapabilityProbe)
            .collect();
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

    #[test]
    fn ready_when_every_required_port_is_served() {
        let router = wired(vec![full_profile("a")]);
        assert!(router
            .assert_ready(&[Port::Graph, Port::Metadata, Port::Outbox])
            .is_ok());
    }

    #[test]
    fn fails_when_a_required_port_has_no_adapter() {
        let mut partial = full_profile("a");
        partial.supported_ports = vec!["GraphPort".into()];
        let router = wired(vec![partial]);
        let error = router.assert_ready(&[Port::Vector]).unwrap_err();
        assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
    }

    #[test]
    fn fails_when_the_only_adapter_is_unavailable() {
        let mut unavailable = full_profile("b");
        unavailable.available = false;
        unavailable.unavailable_reason = "no server configured".into();
        let router = wired(vec![unavailable]);
        let error = router.assert_ready(&[Port::Metadata]).unwrap_err();
        assert!(error.to_string().contains("no available adapter"));
    }

    #[test]
    fn canonical_port_requires_minimum_profile() {
        let mut weak = full_profile("weak");
        weak.durable_outbox = false; // canonical data would have no durable outbox
        let router = wired(vec![weak]);
        let error = router.assert_ready(&[Port::Outbox]).unwrap_err();
        assert!(error.to_string().contains("minimum production profile"));
    }

    #[test]
    fn derived_port_does_not_require_minimum_profile() {
        let mut weak = full_profile("weak");
        weak.durable_outbox = false;
        weak.compare_and_swap = false;
        weak.snapshot_reads = false;
        weak.acl_filtering = false;
        weak.atomic_batch = false;
        let router = wired(vec![weak]);
        assert!(router.assert_ready(&[Port::Vector]).is_ok());
    }

    #[test]
    fn graph_store_satisfies_the_graph_port() {
        // Compile-time proof that there is exactly one graph contract.
        let store: Arc<dyn GraphPort> = Arc::new(graph_engine::InMemoryGraphStore::new());
        assert!(!store.capabilities().persistent);
    }

    struct ProbeDouble {
        id: &'static str,
    }

    impl CapabilityProbe for ProbeDouble {
        fn capabilities(&self) -> AdapterCapabilities {
            let mut capabilities = InMemoryMetadata::new().capabilities();
            capabilities.adapter_id = self.id.to_string();
            capabilities
        }
    }

    #[test]
    fn probe_all_collects_one_declaration_per_probe_in_order() {
        let a = ProbeDouble { id: "probe-a" };
        let b = ProbeDouble { id: "probe-b" };
        let probes: Vec<&dyn CapabilityProbe> = vec![&a, &b];
        let capabilities = probe_all(&probes);
        assert_eq!(capabilities.len(), 2);
        assert_eq!(capabilities[0].adapter_id, "probe-a");
        assert_eq!(capabilities[1].adapter_id, "probe-b");
    }

    #[test]
    fn readiness_is_decided_by_capabilities_not_by_the_declared_versions() {
        // Pinned honest boundary: `logical_contract_version` /
        // `adapter_schema_version` are carried by the declaration for
        // operators, but the gate never compares them ??version drift is
        // surfaced through `capabilities()`, never a startup refusal.
        let mut mismatched = full_profile("a");
        mismatched.logical_contract_version = "9.9.9".into();
        mismatched.adapter_schema_version = "999".into();
        let router = wired(vec![mismatched]);
        assert!(router
            .assert_ready(&[Port::Graph, Port::Metadata, Port::Outbox, Port::Vector])
            .is_ok());
    }

    /// A canonical port is decided by a probe, never by a typed-in declaration
    /// (ADR-022): an adapter the router only knows from a declaration is no
    /// evidence that the port is there.
    #[test]
    fn a_declaration_that_was_never_probed_cannot_satisfy_a_canonical_port() {
        let router = StorageRouter::new(
            Arc::new(graph_engine::InMemoryGraphStore::new()),
            Arc::new(InMemoryMetadata::new()),
            Arc::new(InMemoryFullText::new()),
            Arc::new(InMemoryVector::new()),
            Arc::new(InMemoryArtifact::new()),
            Arc::new(InMemoryOutbox::new()),
        )
        .with_capabilities(vec![full_profile("declared-only")]);
        assert_eq!(
            router.unprobed_declarations(),
            vec!["declared-only"],
            "the declaration is reported as unprobed"
        );
        let error = router
            .assert_ready(&[Port::Metadata])
            .expect_err("an unprobed declaration is not evidence");
        let message = error.to_string();
        assert!(message.contains("never probed"), "{message}");

        // The same declaration, probed, is accepted.
        let probed = wired(vec![full_profile("declared-only")]);
        assert!(probed.unprobed_declarations().is_empty());
        assert!(probed.assert_ready(&[Port::Metadata, Port::Outbox]).is_ok());
    }

    // ---- FC-D1: vector shard declaration and query-language routing ----

    fn wired_with_vector(vector: Arc<dyn VectorPort>) -> StorageRouter {
        StorageRouter::new(
            Arc::new(graph_engine::InMemoryGraphStore::new()),
            Arc::new(InMemoryMetadata::new()),
            Arc::new(InMemoryFullText::new()),
            vector,
            Arc::new(InMemoryArtifact::new()),
            Arc::new(InMemoryOutbox::new()),
        )
    }

    #[test]
    fn query_language_routing_follows_the_declared_shard_count() {
        let router = wired(vec![full_profile("a")]).with_vector_shards(4);
        assert_eq!(router.vector_shards(), 4);
        // Deterministic, in range, and equal to the port-level contract.
        for language in [Some("en"), Some("zh-Hant"), None] {
            let shard = router.vector_shard_for(language).expect("declared shards");
            assert_eq!(
                Some(shard),
                storage_ports::language_shard(language, 4),
                "the router and the port contract must agree"
            );
        }
        // The undeclared default is a single shard.
        let plain = wired(vec![full_profile("a")]);
        assert_eq!(plain.vector_shards(), 1);
        assert_eq!(plain.vector_shard_for(Some("ja")), Some(0));
    }

    #[test]
    fn a_declaration_above_the_physical_shard_count_is_refused() {
        // Positive: the REAL physical partition (`ShardedVectorStore` over
        // four sub-stores) satisfies a 4-shard declaration — the declaration
        // is validated against a genuine `shard_count() == 4`, not a stand-in.
        let physical = storage_ports::sharding::ShardedVectorStore::new(
            (0..4)
                .map(|_| {
                    Arc::new(storage_ports::testing::InMemoryVector::new()) as Arc<dyn VectorPort>
                })
                .collect(),
        )
        .expect("four real shards");
        assert_eq!(physical.shard_count(), 4);
        let ok = wired_with_vector(Arc::new(physical))
            .with_probes(&[&storage_ports::testing::DeclaredProbe(full_profile(
                "sharded",
            ))])
            .with_vector_shards(4);
        assert!(ok.assert_vector_shards().is_ok());
        assert!(ok.assert_ready(&[Port::Vector]).is_ok());
        // Negative: the same declaration against a single-collection adapter
        // is refused ??the shards would be a naming fiction.
        let bad = wired(vec![full_profile("a")]).with_vector_shards(4);
        let error = bad.assert_vector_shards().unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        assert!(error.to_string().contains("physically provides"));
        // And `assert_ready` enforces it for a required vector port too.
        assert!(bad.assert_ready(&[Port::Vector]).is_err());
    }
}
