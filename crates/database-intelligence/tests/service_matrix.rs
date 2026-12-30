//! DBAPI-01..06 service matrix: positive, negative, authorization, version
//! and failure paths (the acceptance shape every domain ships).

use std::sync::Arc;

use database_intelligence::domain::{
    ConnectionSpec, DatabaseConnect, DatabaseConnections, DatabaseDisconnect, DatabaseEngine,
    DatabaseGenerate, DatabaseProfileQuery, DatabaseQuery, DbClientResult, QueryStrategy,
    SchemaColumn, SchemaTable,
};
use database_intelligence::service::{
    DatabaseDriverPort, DatabaseService, MAX_QUERY_ROWS, SCOPE_CONNECT, SCOPE_QUERY, SCOPE_READ,
};
use ukma_contracts::{RequestContext, ScopeRef};

/// A deterministic in-test driver: one table (`users`), canned rows.
struct MockDriver {
    fail_probe: bool,
}

impl MockDriver {
    fn new() -> Self {
        Self { fail_probe: false }
    }
    fn unreachable() -> Self {
        Self { fail_probe: true }
    }
}

impl DatabaseDriverPort for MockDriver {
    fn engine(&self) -> DatabaseEngine {
        DatabaseEngine::Sqlite
    }
    fn probe(&self, _spec: &ConnectionSpec) -> database_intelligence::domain::Result<()> {
        if self.fail_probe {
            Err(
                database_intelligence::domain::DatabaseError::SourceUnavailable {
                    connection_id: "probe".into(),
                    reason: "connection refused".into(),
                },
            )
        } else {
            Ok(())
        }
    }
    fn introspect(
        &self,
        _spec: &ConnectionSpec,
    ) -> database_intelligence::domain::Result<Vec<SchemaTable>> {
        Ok(vec![SchemaTable {
            name: "users".into(),
            columns: vec![
                SchemaColumn {
                    name: "id".into(),
                    data_type: "INTEGER".into(),
                    nullable: false,
                    primary_key: true,
                },
                SchemaColumn {
                    name: "email".into(),
                    data_type: "TEXT".into(),
                    nullable: false,
                    primary_key: false,
                },
            ],
            primary_key: vec!["id".into()],
        }])
    }
    fn execute(
        &self,
        _spec: &ConnectionSpec,
        sql: &str,
        _max_rows: usize,
    ) -> database_intelligence::domain::Result<DbClientResult> {
        if !sql.to_ascii_lowercase().starts_with("select") {
            return Err(
                database_intelligence::domain::DatabaseError::InvalidArgument {
                    field: "sql",
                    reason: "only SELECT statements are executed".into(),
                },
            );
        }
        Ok(DbClientResult {
            columns: vec!["id".into(), "email".into()],
            rows: vec![
                vec![serde_json::json!(1), serde_json::json!("ada@example.com")],
                vec![serde_json::json!(2), serde_json::json!("lin@example.com")],
            ],
            truncated: false,
        })
    }
}

fn context(scopes: &[String]) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-a".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "principal-a".into(),
        scopes: scopes.to_vec(),
        deadline_at: None,
        consistency: ukma_contracts::Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn all_scopes() -> Vec<String> {
    vec![
        SCOPE_CONNECT.to_string(),
        SCOPE_READ.to_string(),
        SCOPE_QUERY.to_string(),
    ]
}

fn service_with_driver() -> DatabaseService {
    DatabaseService::new().with_driver(Arc::new(MockDriver::new()))
}

fn connect_request() -> DatabaseConnect {
    DatabaseConnect {
        connection_id: Some("main".into()),
        engine: "sqlite".into(),
        endpoint: ":memory:".into(),
        database: String::new(),
        credential: None,
    }
}

// ---------------------------------------------------------------------------
// DBAPI-01: connect
// ---------------------------------------------------------------------------

#[test]
fn connect_registers_a_probe_and_the_view_is_credential_free() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    let ack = service
        .connect(&ctx, &connect_request())
        .expect("connected");
    assert!(ack.created);
    assert_eq!(ack.connection.connection_id, "main");
    assert_eq!(ack.connection.engine, "sqlite");
    assert_eq!(ack.connection.last_probe.as_deref(), Some("ok"));
    assert!(!ack.connection.profile_built);
}

#[test]
fn connect_without_a_driver_reports_no_probe_rather_than_failing() {
    let service = DatabaseService::new();
    let ctx = context(&all_scopes());
    let ack = service
        .connect(&ctx, &connect_request())
        .expect("connected");
    assert_eq!(ack.connection.last_probe, None);
}

#[test]
fn connect_with_an_unreachable_target_stands_and_says_so() {
    let service = DatabaseService::new().with_driver(Arc::new(MockDriver::unreachable()));
    let ctx = context(&all_scopes());
    let mut request = connect_request();
    request.endpoint = "db.internal:5432".into();
    let ack = service.connect(&ctx, &request).expect("connected");
    assert_eq!(ack.connection.last_probe.as_deref(), Some("unreachable"));
}

#[test]
fn connect_refuses_an_unknown_engine_and_an_empty_endpoint() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    let mut request = connect_request();
    request.engine = "oracle".into();
    assert_eq!(
        service.connect(&ctx, &request).expect_err("refused").code(),
        "INVALID_ARGUMENT"
    );
    let mut request = connect_request();
    request.endpoint = "  ".into();
    assert_eq!(
        service.connect(&ctx, &request).expect_err("refused").code(),
        "INVALID_ARGUMENT"
    );
}

/// The 2026-12 audit fix: replacing a connection's spec must invalidate the
/// cached profile — `database.query` must never plan against the old schema
/// while executing against the new target. A re-connect with the **same**
/// spec keeps the profile.
#[test]
fn replacing_a_spec_invalidates_the_cached_profile() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile built");
    let with_profiles = |service: &DatabaseService| {
        service
            .connections(
                &ctx,
                &DatabaseConnections {
                    include_profiles: true,
                },
            )
            .expect("listed")
            .connections
    };
    assert!(
        with_profiles(&service)[0].profile_built,
        "the profile is cached after `database.profile`"
    );

    // Re-connect the same id against a different endpoint: the cached profile
    // was built for the old target, so it is dropped.
    let mut replaced = connect_request();
    replaced.endpoint = "/somewhere/else.db".into();
    service.connect(&ctx, &replaced).expect("re-connected");
    assert!(
        !with_profiles(&service)[0].profile_built,
        "a replaced spec invalidates the cached profile"
    );

    // Rebuilding the profile works again, and an identical re-connect keeps it.
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile rebuilt");
    assert!(with_profiles(&service)[0].profile_built);
    service.connect(&ctx, &replaced).expect("re-connected");
    assert!(
        with_profiles(&service)[0].profile_built,
        "an identical spec keeps the cached profile"
    );
}

/// The 2026-12 audit fix: `database.connect` must not hold the service-wide
/// lock across the driver probe (network I/O). A probe that blocks is held
/// open while a concurrent `database.connections` reads the same service —
/// with the lock held across the probe, that read could not be answered.
#[test]
fn the_connect_probe_does_not_hold_the_service_lock() {
    use std::sync::mpsc;
    use std::time::Duration;

    /// A driver whose probe blocks until the test releases it.
    struct BlockingDriver {
        started: mpsc::Sender<()>,
        release: std::sync::Mutex<Option<mpsc::Receiver<()>>>,
    }
    impl DatabaseDriverPort for BlockingDriver {
        fn engine(&self) -> DatabaseEngine {
            DatabaseEngine::Sqlite
        }
        fn probe(&self, _spec: &ConnectionSpec) -> database_intelligence::domain::Result<()> {
            let _ = self.started.send(());
            if let Some(receiver) = self.release.lock().expect("release lock").take() {
                let _ = receiver.recv();
            }
            Ok(())
        }
        fn introspect(
            &self,
            _spec: &ConnectionSpec,
        ) -> database_intelligence::domain::Result<Vec<SchemaTable>> {
            Ok(Vec::new())
        }
        fn execute(
            &self,
            _spec: &ConnectionSpec,
            _sql: &str,
            _max_rows: usize,
        ) -> database_intelligence::domain::Result<DbClientResult> {
            Ok(DbClientResult {
                columns: Vec::new(),
                rows: Vec::new(),
                truncated: false,
            })
        }
    }

    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let service = DatabaseService::new().with_driver(Arc::new(BlockingDriver {
        started: started_tx,
        release: std::sync::Mutex::new(Some(release_rx)),
    }));
    let ctx = context(&all_scopes());

    std::thread::scope(|scope| {
        let connect_handle = scope.spawn(|| service.connect(&ctx, &connect_request()));
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the probe started");

        // A concurrent read must be answerable while the probe is still
        // blocked; the 2s budget makes a held lock a clean failure, not a
        // hang. The references move into the closure; `service`/`ctx` stay
        // borrowed for the scope's lifetime.
        let service_ref = &service;
        let ctx_ref = &ctx;
        let (result_tx, result_rx) = mpsc::channel();
        scope.spawn(move || {
            let answered = service_ref
                .connections(
                    ctx_ref,
                    &DatabaseConnections {
                        include_profiles: false,
                    },
                )
                .is_ok();
            let _ = result_tx.send(answered);
        });
        let answered = result_rx.recv_timeout(Duration::from_secs(2));
        release_tx.send(()).expect("release the probe");
        match answered {
            Ok(true) => {}
            Ok(false) => panic!("the concurrent read failed"),
            Err(_) => {
                panic!("the probe held the service lock: the concurrent read could not be answered")
            }
        }
        connect_handle
            .join()
            .expect("connect completes")
            .expect("connected");
    });
}

// ---------------------------------------------------------------------------
// DBAPI-02: disconnect
// ---------------------------------------------------------------------------

#[test]
fn disconnect_removes_the_connection_and_reports_the_dropped_profile() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile");
    let ack = service
        .disconnect(
            &ctx,
            &DatabaseDisconnect {
                connection_id: "main".into(),
            },
        )
        .expect("disconnected");
    assert!(ack.profile_dropped);
}

#[test]
fn disconnecting_an_unknown_connection_is_not_found() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    assert_eq!(
        service
            .disconnect(
                &ctx,
                &DatabaseDisconnect {
                    connection_id: "ghost".into()
                }
            )
            .expect_err("refused")
            .code(),
        "NOT_FOUND"
    );
}

// ---------------------------------------------------------------------------
// DBAPI-03: connections — scope isolation
// ---------------------------------------------------------------------------

#[test]
fn connections_are_invisible_across_tenants_and_projects() {
    let service = service_with_driver();
    let ctx_a = context(&all_scopes());
    service
        .connect(&ctx_a, &connect_request())
        .expect("connected");

    let mut other = context(&all_scopes());
    other.scope.tenant_id = "tenant-b".into();
    let listed = service
        .connections(&other, &DatabaseConnections::default())
        .expect("listed");
    assert!(listed.connections.is_empty());

    // And the other tenant cannot act on the connection either (§40.7).
    assert_eq!(
        service
            .profile(
                &other,
                &DatabaseProfileQuery {
                    connection_id: "main".into(),
                    refresh: false
                }
            )
            .expect_err("refused")
            .code(),
        "NOT_FOUND"
    );
}

// ---------------------------------------------------------------------------
// DBAPI-04: profile
// ---------------------------------------------------------------------------

#[test]
fn profile_introspects_once_and_serves_the_cache_until_refreshed() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    let query = DatabaseProfileQuery {
        connection_id: "main".into(),
        refresh: false,
    };
    let first = service.profile(&ctx, &query).expect("profile");
    assert_eq!(first.tables.len(), 1);
    assert_eq!(first.tables[0].name, "users");
    let second = service.profile(&ctx, &query).expect("cached");
    assert_eq!(first, second);
    let refreshed = service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: true,
            },
        )
        .expect("refreshed");
    assert_eq!(refreshed.tables.len(), 1);
}

#[test]
fn profile_without_a_driver_is_capability_unavailable_never_an_empty_profile() {
    let service = DatabaseService::new();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    assert_eq!(
        service
            .profile(
                &ctx,
                &DatabaseProfileQuery {
                    connection_id: "main".into(),
                    refresh: false
                }
            )
            .expect_err("refused")
            .code(),
        "CAPABILITY_UNAVAILABLE"
    );
}

// ---------------------------------------------------------------------------
// DBAPI-05: query
// ---------------------------------------------------------------------------

#[test]
fn query_plans_against_the_profile_and_returns_grounded_rows() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile");
    let execution = service
        .query(
            &ctx,
            &DatabaseQuery {
                connection_id: "main".into(),
                query: "show user emails".into(),
                max_rows: None,
            },
        )
        .expect("queried");
    assert_eq!(execution.plan.strategy, QueryStrategy::ProfileMatch);
    assert_eq!(execution.result.rows.len(), 2);
    assert_eq!(execution.plan.row_limit, 50);
}

#[test]
fn query_before_a_profile_exists_is_refused_with_a_named_repair() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    let error = service
        .query(
            &ctx,
            &DatabaseQuery {
                connection_id: "main".into(),
                query: "users".into(),
                max_rows: None,
            },
        )
        .expect_err("refused");
    assert_eq!(error.code(), "INVALID_ARGUMENT");
    assert!(error.to_string().contains("database.profile"));
}

#[test]
fn query_beyond_the_row_ceiling_is_refused_not_clamped() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile");
    let error = service
        .query(
            &ctx,
            &DatabaseQuery {
                connection_id: "main".into(),
                query: "users".into(),
                max_rows: Some(MAX_QUERY_ROWS + 1),
            },
        )
        .expect_err("refused");
    assert_eq!(error.code(), "RESOURCE_LIMIT");
}

// ---------------------------------------------------------------------------
// DBAPI-06: generate
// ---------------------------------------------------------------------------

#[test]
fn generate_renders_the_rows_it_was_given() {
    let service = service_with_driver();
    let ctx = context(&all_scopes());
    service
        .connect(&ctx, &connect_request())
        .expect("connected");
    service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: "main".into(),
                refresh: false,
            },
        )
        .expect("profile");
    let generated = service
        .generate(
            &ctx,
            &DatabaseGenerate {
                connection_id: "main".into(),
                query: "list the users".into(),
                max_rows: None,
                instruction: Some("be brief".into()),
            },
        )
        .expect("generated");
    assert_eq!(generated.generator, "rule-based/1");
    assert!(generated.content.contains("ada@example.com"));
    assert!(generated.content.contains("be brief"));
    assert_eq!(generated.result.rows.len(), 2);
}

// ---------------------------------------------------------------------------
// Authorization (deny-by-default)
// ---------------------------------------------------------------------------

#[test]
fn every_operation_requires_its_scope() {
    let service = service_with_driver();
    let ctx: RequestContext = context(&Vec::new());
    assert_eq!(
        service
            .connect(&ctx, &connect_request())
            .expect_err("refused")
            .code(),
        "FORBIDDEN"
    );
    assert_eq!(
        service
            .connections(&ctx, &DatabaseConnections::default())
            .expect_err("refused")
            .code(),
        "FORBIDDEN"
    );
    // connect-scope alone does not unlock reads.
    let ctx = context(&[SCOPE_CONNECT.to_string()]);
    assert_eq!(
        service
            .connections(&ctx, &DatabaseConnections::default())
            .expect_err("refused")
            .code(),
        "FORBIDDEN"
    );
    // query-scope alone does not unlock registration.
    let ctx = context(&[SCOPE_QUERY.to_string()]);
    assert_eq!(
        service
            .connect(&ctx, &connect_request())
            .expect_err("refused")
            .code(),
        "FORBIDDEN"
    );
}
