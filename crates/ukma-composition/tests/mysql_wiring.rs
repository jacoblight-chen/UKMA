//! The `mysql` profile's storage build (ADR-061/062, `mysqlprofile` feature).
//!
//! Negative paths run everywhere (no services needed); the positive path is
//! gated on a live MySQL (`UKMA_MYSQL_URL`) — a gated test skips honestly
//! when the service is absent rather than faking a pass.

use memory_domain::persistence::{AdapterProfileConfig, AdapterProfileKind};
#[cfg(feature = "mysqlprofile")]
use std::sync::Arc;
#[cfg(feature = "mysqlprofile")]
use storage_ports::{ArtifactPort, FullTextPort, GraphPort, MetadataPort, OutboxPort, VectorPort};

fn config(url: &str) -> AdapterProfileConfig {
    AdapterProfileConfig {
        kind: AdapterProfileKind::Mysql { url: url.into() },
        tenant_id: "t1".into(),
        project_id: "p1".into(),
    }
}

#[test]
fn the_mysql_build_refuses_an_unreachable_server() {
    let error = match ukma_composition::build(&config("mysql://root@127.0.0.1:1/ukma_test")) {
        Ok(_) => panic!("the mysql profile must not build without its service"),
        Err(error) => error,
    };
    assert!(
        error.contains("CAPABILITY_UNAVAILABLE"),
        "the registered code must be in the refusal: {error}"
    );
    assert!(
        error.contains("MySQL"),
        "the unreachable service is named: {error}"
    );
}

/// The positive path, gated on a live MySQL. With the `mysqlprofile` feature
/// the build must wire the real adapter: the composed profile reports
/// `mysql`, the adapters list names every serving adapter, the canonical
/// ports answer, and a value written through the metadata port is durable
/// across a rebuild.
#[test]
fn the_mysql_build_wires_the_live_adapter_when_configured() {
    let url = std::env::var("UKMA_MYSQL_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if url.is_none() {
        eprintln!("skipped: needs UKMA_MYSQL_URL");
        return;
    }
    #[cfg(feature = "mysqlprofile")]
    {
        let cfg = config(url.as_deref().unwrap());
        let composed = ukma_composition::build(&cfg).expect("a reachable MySQL must build");
        assert_eq!(composed.profile, "mysql");
        for adapter in ["mysql", "filesystem-artifacts"] {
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
        let key = format!("mysql-wiring/probe-{}", std::process::id());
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
        ukma_adapter_mysql::MysqlStore::connect(url.as_deref().unwrap())
            .expect("cleanup connection")
            .purge_scope(&scope)
            .expect("purge");
    }
    #[cfg(not(feature = "mysqlprofile"))]
    {
        let _ = url;
        eprintln!(
            "skipped: the live path needs the `mysqlprofile` feature \
             (cargo test -p ukma-composition --features mysqlprofile)"
        );
    }
}
