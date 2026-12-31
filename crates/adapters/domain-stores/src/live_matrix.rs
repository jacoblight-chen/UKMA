//! Live engine matrix: the full DBAPI-01..06 surface against real databases.
//!
//! Unlike [`crate`]'s per-driver unit tests (one round-trip each), this module
//! drives `DatabaseService` end-to-end — connect, connections, profile, query
//! and generate — through the actual L1 drivers against:
//!
//! - **SQLite**: always runs (a temp file database, bundled rusqlite);
//! - **PostgreSQL**: runs when `UKMA_DB_INTEL_PG_ENDPOINT` is set
//!   (`host:port`); optional `UKMA_DB_INTEL_PG_DATABASE` (default `postgres`)
//!   and `UKMA_DB_INTEL_PG_CREDENTIAL` (`user[:password]`);
//! - **MySQL / MariaDB**: runs when `UKMA_DB_INTEL_MYSQL_ENDPOINT` is set
//!   (`host:port`); optional `UKMA_DB_INTEL_MYSQL_DATABASE` (default
//!   `ukma_test`) and `UKMA_DB_INTEL_MYSQL_CREDENTIAL`.
//!
//! Without the variable a server test reports a skip and passes — a machine
//! without a server must not fail the build, but it must not claim coverage
//! either (the same honesty rule the storage adapter contract tests follow).

use std::sync::Arc;

use database_intelligence::domain::{
    ConnectionSpec, DatabaseConnect, DatabaseConnections, DatabaseDisconnect, DatabaseEngine,
    DatabaseGenerate, DatabaseProfileQuery, DatabaseQuery, QueryStrategy,
};
use database_intelligence::service::{
    DatabaseDriverPort, DatabaseService, MAX_QUERY_ROWS, SCOPE_CONNECT, SCOPE_QUERY, SCOPE_READ,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

#[cfg(feature = "mysql")]
use crate::MysqlClient;
#[cfg(feature = "postgres")]
use crate::PostgresClient;
#[cfg(feature = "sqlite")]
use crate::SqliteClient;
#[cfg(feature = "mysql")]
use mysql::prelude::Queryable;

/// The seeded rows every engine gets: five users, ids 1..=5.
fn seed_rows() -> Vec<(i64, &'static str)> {
    vec![
        (1, "ada@example.com"),
        (2, "lin@example.com"),
        (3, "mira@example.com"),
        (4, "omar@example.com"),
        (5, "peri@example.com"),
    ]
}

/// One live target: where to reach the engine and the table to seed.
struct EngineTarget {
    /// Engine token as the wire protocol names it.
    engine: &'static str,
    /// `host:port` for servers, a filesystem path for SQLite.
    endpoint: String,
    /// Database name (empty for SQLite files).
    database: String,
    /// `user[:password]` credential (the seeding uses the same one).
    credential: Option<String>,
    /// Table name seeded for this run.
    table: String,
}

fn context(scopes: &[&str], tenant: &str, project: &str) -> RequestContext {
    RequestContext {
        request_id: "req-live".into(),
        trace_id: "trace-live".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: project.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "principal-live".into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::Eventual,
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

/// The `user[:password]` credential split the drivers use (never logged).
#[cfg(any(feature = "postgres", feature = "mysql"))]
fn split_credential(credential: &str) -> (String, Option<String>) {
    match credential.split_once(':') {
        Some((user, password)) => (user.to_string(), Some(password.to_string())),
        None => (credential.to_string(), None),
    }
}

/// The full DBAPI-01..06 matrix for one live target.
fn run_matrix(target: &EngineTarget, driver: Arc<dyn DatabaseDriverPort>) {
    let connection_id = "live-main";
    let ctx = context(
        &all_scopes().iter().map(String::as_str).collect::<Vec<_>>(),
        "tenant-live",
        "project-live",
    );
    let service = DatabaseService::new().with_driver(driver.clone());
    let table = &target.table;

    // -- DBAPI-01: connect -------------------------------------------------
    let request = DatabaseConnect {
        connection_id: Some(connection_id.into()),
        engine: target.engine.into(),
        endpoint: target.endpoint.clone(),
        database: target.database.clone(),
        credential: target.credential.clone(),
    };
    let ack = service
        .connect(&ctx, &request)
        .expect("connect against the live target");
    assert!(ack.created, "first connect creates the connection");
    assert_eq!(ack.connection.engine, target.engine);
    assert_eq!(
        ack.connection.last_probe.as_deref(),
        Some("ok"),
        "the live target must answer the probe"
    );
    assert!(!ack.connection.profile_built);
    // The view is credential-free: a password never appears in it.
    let rendered = serde_json::to_string(&ack.connection).expect("view renders");
    if let Some(credential) = &target.credential {
        if let Some((_user, password)) = credential.split_once(':') {
            assert!(
                !rendered.contains(password),
                "the view leaked the credential"
            );
        }
    }
    // Reconnecting replaces, it does not duplicate.
    let again = service.connect(&ctx, &request).expect("reconnect");
    assert!(!again.created);

    // -- DBAPI-03: connections ----------------------------------------------
    let listing = service
        .connections(
            &ctx,
            &DatabaseConnections {
                include_profiles: true,
            },
        )
        .expect("listed");
    assert_eq!(listing.connections.len(), 1);
    assert_eq!(listing.connections[0].connection_id, connection_id);
    assert!(!listing.connections[0].profile_built);

    // -- DBAPI-04: profile ---------------------------------------------------
    let profile = service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: connection_id.into(),
                refresh: false,
            },
        )
        .expect("profile built");
    assert_eq!(profile.engine, target.engine);
    assert!(!profile.built_at.is_empty());
    let seeded = profile
        .tables
        .iter()
        .find(|candidate| candidate.name == *table)
        .unwrap_or_else(|| panic!("the profile is missing `{table}`"));
    assert_eq!(seeded.primary_key, vec!["id".to_string()]);
    let column_names: Vec<&str> = seeded.columns.iter().map(|c| c.name.as_str()).collect();
    assert!(column_names.contains(&"id"), "profile misses `id`");
    assert!(column_names.contains(&"email"), "profile misses `email`");
    // The cached fast path returns the same profile; refresh rebuilds it.
    let cached = service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: connection_id.into(),
                refresh: false,
            },
        )
        .expect("cached profile");
    assert_eq!(cached.built_at, profile.built_at);
    let fresh = service
        .profile(
            &ctx,
            &DatabaseProfileQuery {
                connection_id: connection_id.into(),
                refresh: true,
            },
        )
        .expect("refreshed profile");
    assert!(!fresh.tables.is_empty());

    // -- DBAPI-05: query -----------------------------------------------------
    let passthrough = format!("SELECT id, email FROM {table} ORDER BY id");
    let execution = service
        .query(
            &ctx,
            &DatabaseQuery {
                connection_id: connection_id.into(),
                query: passthrough,
                max_rows: None,
            },
        )
        .expect("passthrough query");
    assert_eq!(execution.plan.strategy, QueryStrategy::Passthrough);
    assert_eq!(execution.result.columns, vec!["id", "email"]);
    assert_eq!(execution.result.rows.len(), seed_rows().len());
    assert!(!execution.result.truncated);
    for (index, (id, email)) in seed_rows().into_iter().enumerate() {
        assert_eq!(execution.result.rows[index][0], serde_json::json!(id));
        assert_eq!(execution.result.rows[index][1], serde_json::json!(email));
    }
    // The row ceiling is enforced by the plan and reported honestly.
    let bounded = service
        .query(
            &ctx,
            &DatabaseQuery {
                connection_id: connection_id.into(),
                query: format!("SELECT id, email FROM {table} ORDER BY id"),
                max_rows: Some(2),
            },
        )
        .expect("bounded query");
    assert_eq!(bounded.result.rows.len(), 2);
    assert!(bounded.result.truncated, "truncation must be reported");
    // Refusals: ghost connection, unknown table, write statement, ceiling.
    assert_eq!(
        service
            .query(
                &ctx,
                &DatabaseQuery {
                    connection_id: "ghost".into(),
                    query: "SELECT 1".into(),
                    max_rows: None,
                },
            )
            .expect_err("ghost refused")
            .code(),
        "NOT_FOUND"
    );
    assert_eq!(
        service
            .query(
                &ctx,
                &DatabaseQuery {
                    connection_id: connection_id.into(),
                    query: format!("SELECT id FROM no_such_table_{table}"),
                    max_rows: None,
                },
            )
            .expect_err("unknown table refused")
            .code(),
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        service
            .query(
                &ctx,
                &DatabaseQuery {
                    connection_id: connection_id.into(),
                    query: format!("DELETE FROM {table}"),
                    max_rows: None,
                },
            )
            .expect_err("write refused")
            .code(),
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        service
            .query(
                &ctx,
                &DatabaseQuery {
                    connection_id: connection_id.into(),
                    query: format!("SELECT id FROM {table}"),
                    max_rows: Some(MAX_QUERY_ROWS + 1),
                },
            )
            .expect_err("ceiling refused")
            .code(),
        "RESOURCE_LIMIT"
    );

    // -- DBAPI-06: generate ---------------------------------------------------
    let generated = service
        .generate(
            &ctx,
            &DatabaseGenerate {
                connection_id: connection_id.into(),
                query: format!("SELECT id, email FROM {table} ORDER BY id"),
                max_rows: None,
                instruction: None,
            },
        )
        .expect("grounded content");
    assert_eq!(generated.generator, "rule-based/1");
    assert!(generated.content.contains("ada@example.com"));
    assert!(generated
        .content
        .contains(&format!("Rows returned: {}", seed_rows().len())));
    // A plain-language question plans through profile-match and stays grounded.
    let natural = service
        .generate(
            &ctx,
            &DatabaseGenerate {
                connection_id: connection_id.into(),
                query: "list the users emails".into(),
                max_rows: None,
                instruction: None,
            },
        )
        .expect("profile-match content");
    assert_eq!(natural.plan.strategy, QueryStrategy::ProfileMatch);
    // Grounded by construction: the profile-match plan must return the real
    // seeded rows, not literals the engine substituted for identifiers.
    let emails: Vec<&serde_json::Value> = natural
        .result
        .rows
        .iter()
        .flat_map(|row| row.iter())
        .filter(|value| value.is_string())
        .collect();
    assert!(
        emails.contains(&&serde_json::json!("ada@example.com")),
        "profile-match did not return the seeded emails: {:?}",
        natural.result.rows
    );

    // -- authorization: a missing scope is FORBIDDEN ---------------------------
    let read_only = context(&[SCOPE_CONNECT, SCOPE_READ], "tenant-live", "project-live");
    assert_eq!(
        service
            .query(
                &read_only,
                &DatabaseQuery {
                    connection_id: connection_id.into(),
                    query: format!("SELECT id FROM {table}"),
                    max_rows: None,
                },
            )
            .expect_err("scope refused")
            .code(),
        "FORBIDDEN"
    );

    // -- scope isolation: another project sees nothing -------------------------
    let other_project = context(
        &all_scopes().iter().map(String::as_str).collect::<Vec<_>>(),
        "tenant-live",
        "project-other",
    );
    let foreign = service
        .connections(
            &other_project,
            &DatabaseConnections {
                include_profiles: false,
            },
        )
        .expect("listed");
    assert!(foreign.connections.is_empty(), "no cross-scope visibility");
    assert_eq!(
        service
            .profile(
                &other_project,
                &DatabaseProfileQuery {
                    connection_id: connection_id.into(),
                    refresh: false,
                },
            )
            .expect_err("foreign profile refused")
            .code(),
        "NOT_FOUND"
    );

    // -- capability: no driver means CAPABILITY_UNAVAILABLE ---------------------
    let driverless = DatabaseService::new();
    let bare = DatabaseConnect {
        connection_id: Some("bare".into()),
        engine: target.engine.into(),
        endpoint: target.endpoint.clone(),
        database: String::new(),
        credential: None,
    };
    driverless.connect(&ctx, &bare).expect("registered");
    assert_eq!(
        driverless
            .profile(
                &ctx,
                &DatabaseProfileQuery {
                    connection_id: "bare".into(),
                    refresh: false,
                },
            )
            .expect_err("capability refused")
            .code(),
        "CAPABILITY_UNAVAILABLE"
    );

    // -- DBAPI-02: disconnect ----------------------------------------------------
    let dropped = service
        .disconnect(
            &ctx,
            &DatabaseDisconnect {
                connection_id: connection_id.into(),
            },
        )
        .expect("disconnected");
    assert!(dropped.profile_dropped, "the cached profile went with it");
    assert_eq!(
        service
            .disconnect(
                &ctx,
                &DatabaseDisconnect {
                    connection_id: connection_id.into(),
                },
            )
            .expect_err("twice refused")
            .code(),
        "NOT_FOUND"
    );
}

/// Seed one table (dropping any leftover first) so runs are repeatable.
fn seed_sqlite(path: &str, table: &str) {
    let connection = rusqlite::Connection::open(path).expect("sqlite seeded");
    connection
        .execute_batch(&format!("DROP TABLE IF EXISTS {table};"))
        .expect("dropped leftover");
    connection
        .execute_batch(&format!(
            "CREATE TABLE {table} (id INTEGER PRIMARY KEY, email TEXT NOT NULL);"
        ))
        .expect("created");
    for (id, email) in seed_rows() {
        connection
            .execute(
                &format!("INSERT INTO {table} (id, email) VALUES ({id}, '{email}');"),
                [],
            )
            .expect("inserted");
    }
}

fn drop_sqlite(path: &str, table: &str) {
    if let Ok(connection) = rusqlite::Connection::open(path) {
        let _ = connection.execute_batch(&format!("DROP TABLE IF EXISTS {table};"));
    }
    let _ = std::fs::remove_file(path);
}

/// Split a `host:port` endpoint (the drivers' contract) into its parts.
#[cfg(any(feature = "postgres", feature = "mysql"))]
fn host_port(endpoint: &str, default_port: u16) -> (String, u16) {
    match endpoint.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().expect("numeric port")),
        None => (endpoint.to_string(), default_port),
    }
}

#[cfg(feature = "postgres")]
fn seed_postgres(target: &EngineTarget) -> postgres::Client {
    // The endpoint is `host:port`; the client takes them separately.
    let (host, port) = host_port(&target.endpoint, 5432);
    let mut config = postgres::Config::new();
    config.host(&host);
    config.port(port);
    config.dbname(&target.database);
    if let Some(credential) = &target.credential {
        let (user, password) = split_credential(credential);
        config.user(&user);
        if let Some(password) = password {
            config.password(&password);
        }
    }
    let mut connection = config
        .connect(postgres::NoTls)
        .expect("connected for seeding");
    connection
        .batch_execute(&format!("DROP TABLE IF EXISTS {};", target.table))
        .expect("dropped leftover");
    connection
        .batch_execute(&format!(
            "CREATE TABLE {} (id INTEGER PRIMARY KEY, email TEXT NOT NULL);",
            target.table
        ))
        .expect("created");
    for (id, email) in seed_rows() {
        connection
            .execute(
                &format!(
                    "INSERT INTO {} (id, email) VALUES ({id}, '{email}');",
                    target.table
                ),
                &[],
            )
            .expect("inserted");
    }
    connection
}

#[cfg(feature = "mysql")]
fn seed_mysql(target: &EngineTarget) -> mysql::Conn {
    let (host, port) = host_port(&target.endpoint, 3306);
    let mut builder = mysql::OptsBuilder::new()
        .ip_or_hostname(Some(host))
        .tcp_port(port)
        .prefer_socket(false)
        .db_name(Some(target.database.clone()));
    if let Some(credential) = &target.credential {
        let (user, password) = split_credential(credential);
        builder = builder.user(Some(user));
        if let Some(password) = password {
            builder = builder.pass(Some(password));
        }
    }
    let mut connection = mysql::Conn::new(builder).expect("connected for seeding");
    connection
        .query_drop(format!("DROP TABLE IF EXISTS {}", target.table))
        .expect("dropped leftover");
    connection
        .query_drop(format!(
            "CREATE TABLE {} (id INT PRIMARY KEY, email VARCHAR(120) NOT NULL)",
            target.table
        ))
        .expect("created");
    for (id, email) in seed_rows() {
        connection
            .query_drop(format!(
                "INSERT INTO {} (id, email) VALUES ({id}, '{email}')",
                target.table
            ))
            .expect("inserted");
    }
    connection
}

// ---------------------------------------------------------------------------
// The three engine tests
// ---------------------------------------------------------------------------

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_engine_matrix() {
    let path = std::env::temp_dir().join(format!(
        "ukma-live-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|delta| delta.as_nanos())
            .unwrap_or(0)
    ));
    let table = "ukma_live_users";
    seed_sqlite(&path.to_string_lossy(), table);
    let target = EngineTarget {
        engine: "sqlite",
        endpoint: path.to_string_lossy().to_string(),
        database: String::new(),
        credential: None,
        table: table.to_string(),
    };
    run_matrix(&target, Arc::new(SqliteClient));
    drop_sqlite(&path.to_string_lossy(), table);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_engine_matrix() {
    let endpoint = match std::env::var("UKMA_DB_INTEL_PG_ENDPOINT") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            eprintln!("skipped: UKMA_DB_INTEL_PG_ENDPOINT is not set");
            return;
        }
    };
    let database =
        std::env::var("UKMA_DB_INTEL_PG_DATABASE").unwrap_or_else(|_| "postgres".to_string());
    let table = "ukma_live_users";
    let target = EngineTarget {
        engine: "postgres",
        endpoint: endpoint.trim().to_string(),
        database: database.trim().to_string(),
        credential: std::env::var("UKMA_DB_INTEL_PG_CREDENTIAL").ok(),
        table: table.to_string(),
    };
    let connection = seed_postgres(&target);
    drop(connection);
    run_matrix(&target, Arc::new(PostgresClient));
}

#[cfg(feature = "mysql")]
#[test]
fn mysql_engine_matrix() {
    let endpoint = match std::env::var("UKMA_DB_INTEL_MYSQL_ENDPOINT") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            eprintln!("skipped: UKMA_DB_INTEL_MYSQL_ENDPOINT is not set");
            return;
        }
    };
    let database =
        std::env::var("UKMA_DB_INTEL_MYSQL_DATABASE").unwrap_or_else(|_| "ukma_test".to_string());
    let table = "ukma_live_users";
    let target = EngineTarget {
        engine: "mysql",
        endpoint: endpoint.trim().to_string(),
        database: database.trim().to_string(),
        credential: std::env::var("UKMA_DB_INTEL_MYSQL_CREDENTIAL").ok(),
        table: table.to_string(),
    };
    let connection = seed_mysql(&target);
    drop(connection);
    run_matrix(&target, Arc::new(MysqlClient));
}

/// The spec type the drivers receive must mirror the target exactly — a
/// compile-time reminder that `ConnectionSpec` carries no credential loss.
#[allow(dead_code)]
fn spec_mirrors_target(target: &EngineTarget) -> ConnectionSpec {
    ConnectionSpec {
        connection_id: "mirror".into(),
        engine: DatabaseEngine::parse(target.engine).expect("known engine"),
        endpoint: target.endpoint.clone(),
        database: target.database.clone(),
        credential: target.credential.clone(),
    }
}
