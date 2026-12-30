//! The `postgres` profile's storage build (ADR-061/062, `pgqdrant` feature).
//!
//! Negative paths run everywhere (no services needed); the positive path is
//! gated on a live PostgreSQL + Qdrant (`UKMA_PG_URL` / `UKMA_QDRANT_URL`,
//! see tools/profile-c) — a gated test skips honestly when the services are
//! absent rather than faking a pass.

use memory_domain::persistence::{AdapterProfileConfig, AdapterProfileKind};
#[cfg(feature = "pgqdrant")]
use std::sync::Arc;
#[cfg(feature = "pgqdrant")]
use storage_ports::{ArtifactPort, FullTextPort, GraphPort, MetadataPort, OutboxPort, VectorPort};

fn config(postgres_url: &str, qdrant_url: &str) -> AdapterProfileConfig {
    AdapterProfileConfig {
        kind: AdapterProfileKind::Postgres {
            url: postgres_url.into(),
            qdrant_url: qdrant_url.into(),
        },
        tenant_id: "t1".into(),
        project_id: "p1".into(),
    }
}

#[test]
fn the_postgres_build_refuses_an_unreachable_service_before_connecting() {
    // No services at all: the probe must name the first unreachable service
    // and the build must refuse — never silently degrade.
    let error =
        match ukma_composition::build(&config("postgres://127.0.0.1:1/x", "http://127.0.0.1:1")) {
            Ok(_) => panic!("the postgres profile must not build without its services"),
            Err(error) => error,
        };
    assert!(
        error.contains("CAPABILITY_UNAVAILABLE"),
        "the registered code must be in the refusal: {error}"
    );
    assert!(
        error.contains("PostgreSQL"),
        "the first unreachable service is named: {error}"
    );
}

#[test]
fn the_postgres_build_refuses_when_only_qdrant_is_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener binds");
    let port = listener.local_addr().expect("addr").port();
    let error = match ukma_composition::build(&config(
        &format!("postgres://127.0.0.1:{port}/x"),
        "http://127.0.0.1:1",
    )) {
        Ok(_) => panic!("the postgres profile must not build without Qdrant"),
        Err(error) => error,
    };
    assert!(
        error.contains("Qdrant"),
        "with postgres answering, the refusal names Qdrant: {error}"
    );
}

/// The Neo4j graph add-on's positive path, gated on live PostgreSQL + Qdrant +
/// Neo4j (`UKMA_PG_URL` / `UKMA_QDRANT_URL` / `UKMA_NEO4J_URL`, see
/// tools/profile-c) and the `pgqdrant` + `neo4jprofile` features. With the
/// add-on stated the composed profile must name neo4j as a serving adapter,
/// warn honestly about the graph split, and a node round-trip through the
/// router's graph port must answer.
#[test]
fn the_postgres_build_wires_the_neo4j_add_on_when_configured() {
    let stated = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    let (postgres_url, qdrant_url, neo4j_url) = (
        stated("UKMA_PG_URL"),
        stated("UKMA_QDRANT_URL"),
        stated("UKMA_NEO4J_URL"),
    );
    if postgres_url.is_none() || qdrant_url.is_none() || neo4j_url.is_none() {
        eprintln!(
            "skipped: needs UKMA_PG_URL, UKMA_QDRANT_URL and UKMA_NEO4J_URL (tools/profile-c)"
        );
        return;
    }
    #[cfg(all(feature = "pgqdrant", feature = "neo4jprofile"))]
    {
        use graph_engine::ids::{CanonicalId, IdKind, Ulid};
        use graph_engine::store::ScopeKey;
        use graph_engine::types::{GraphNode, NodeType, PropertyMap};
        let cfg = config(
            postgres_url.as_deref().unwrap(),
            qdrant_url.as_deref().unwrap(),
        );
        let composed = ukma_composition::build(&cfg).expect("a reachable trio must build");
        assert_eq!(composed.profile, "postgres");
        assert!(
            composed.adapters.iter().any(|id| id == "neo4j"),
            "the adapters list names the graph add-on: {:?}",
            composed.adapters
        );
        assert!(
            composed
                .warnings
                .iter()
                .any(|warning| warning.contains("Neo4j")),
            "the warning states the graph split: {:?}",
            composed.warnings
        );
        // A node round-trip through the router's graph port (the add-on).
        let scope = ScopeKey::new("t1", "p1");
        let mut bytes = [0u8; 16];
        bytes[15] = 0x42;
        let node = GraphNode {
            id: CanonicalId::from_parts(IdKind::Node, Ulid(bytes)),
            node_type: NodeType::Function,
            properties: PropertyMap::new(),
            revision: 1,
            etag: "neo4j-probe".into(),
        };
        let graph = composed.router.graph();
        graph
            .put_node(&scope, &node)
            .expect("the add-on accepts the node");
        assert!(
            graph
                .node_ids(&scope)
                .expect("the read answers")
                .contains(&node.id),
            "the add-on reads the node back"
        );
        // Clean up through the cascading delete — never leave probe data.
        graph.delete_node(&scope, &node.id).expect("cleanup delete");
    }
    #[cfg(not(all(feature = "pgqdrant", feature = "neo4jprofile")))]
    {
        let _ = (postgres_url, qdrant_url, neo4j_url);
        eprintln!("skipped: the add-on needs the `pgqdrant` + `neo4jprofile` features");
    }
}

/// The positive path, gated on live services. With the `pgqdrant` feature the
/// build must wire the real adapters: the composed profile reports `postgres`,
/// the adapters list names every serving adapter, the canonical ports answer,
/// and a value written through the metadata port is durable across a rebuild.
#[test]
fn the_postgres_build_wires_the_live_adapters_when_configured() {
    let postgres_url = std::env::var("UKMA_PG_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let qdrant_url = std::env::var("UKMA_QDRANT_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if postgres_url.is_none() || qdrant_url.is_none() {
        eprintln!("skipped: needs UKMA_PG_URL and UKMA_QDRANT_URL (tools/profile-c)");
        return;
    }
    #[cfg(feature = "pgqdrant")]
    {
        let cfg = config(
            postgres_url.as_deref().unwrap(),
            qdrant_url.as_deref().unwrap(),
        );
        let composed = ukma_composition::build(&cfg).expect("a reachable pair must build");
        assert_eq!(composed.profile, "postgres");
        for adapter in ["postgres", "qdrant", "filesystem-artifacts"] {
            assert!(
                composed.adapters.iter().any(|id| id == adapter),
                "the adapters list names {adapter}: {:?}",
                composed.adapters
            );
        }
        // The canonical minimum ports answer.
        let _: &Arc<dyn MetadataPort> = composed.router.metadata();
        let _: &Arc<dyn OutboxPort> = composed.router.outbox();
        let _: &Arc<dyn FullTextPort> = composed.router.fulltext();
        let _: &Arc<dyn VectorPort> = composed.router.vector();
        let _: &Arc<dyn GraphPort> = composed.router.graph();
        let _: &Arc<dyn ArtifactPort> = composed.router.artifact();
        // A value written through the metadata port is durable: a second
        // build (a fresh connection) sees it.
        let scope = ukma_composition::Composed::scope(&cfg);
        let key = format!("pgqdrant-wiring/probe-{}", std::process::id());
        composed
            .router
            .metadata()
            .put_cas(&scope, &key, serde_json::json!({"wired": true}), None)
            .expect("the metadata port must accept the probe write");
        let second = ukma_composition::build(&cfg).expect("second build");
        let loaded = second
            .router
            .metadata()
            .get(&scope, &key)
            .expect("the read must answer")
            .expect("a fresh connection must see the probe write");
        assert_eq!(loaded.value, serde_json::json!({"wired": true}));
        // Clean up through the scope-keyed purge the adapter exposes for
        // tests and the cutover runbook — never through a raw delete.
        ukma_adapter_postgres::PostgresStore::connect(postgres_url.as_deref().unwrap())
            .expect("cleanup connection")
            .purge_scope(&scope)
            .expect("purge");
    }
    #[cfg(not(feature = "pgqdrant"))]
    {
        let _ = (postgres_url, qdrant_url);
        eprintln!(
            "skipped: the live path needs the `pgqdrant` feature \
             (cargo test -p ukma-composition --features pgqdrant)"
        );
    }
}
