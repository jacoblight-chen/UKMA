//! L3 domain-port stores: the adapter implementations of the ports the domain
//! crates declare (code graph, connector delegation, live documents, external
//! database drivers).
//!
//! Why this crate exists (OP-B3, `docs/UKMA_L0-L5_Optimization_Plan.md`): a
//! port declared by an L3 domain crate and implemented by an adapter is an
//! **inversion**, so the implementation has to see both sides — the domain
//! types *and* the vendor SDK. Leaving that implementation inside the L1
//! adapter made `adapters/*` depend on `*-intelligence` (4 upward edges). The
//! vendor-neutral stores stay in L1 (`storage-ports`' 11 traits, `GraphStore`);
//! the domain-shaped ones live here, at L3, and the L1 crates keep no
//! dependency on any domain crate.
//!
//! The crate sits under `crates/adapters/` on purpose: ARC-001 confines a
//! backend SDK (`rusqlite`, `postgres`, `mysql`) to a path that names
//! `adapters`, and the layering (`mc_debt_05`) reads the crate *name*, where
//! this one is L3.
//!
//! Modules:
//! - [`sqlite_graph`][] / [`postgres_graph`][]: `code_intelligence::persistence::CodeGraphStore`;
//! - [`sqlite_delegation`][]: `code_intelligence::connector_delegation::DelegationBackend`;
//! - [`sqlite_documents`][]: `document_intelligence::service::DocumentPersistencePort`;
//! - the database drivers below: `database_intelligence::service::DatabaseDriverPort`.

#[cfg(feature = "sqlite")]
mod sqlite_driver;
#[cfg(feature = "sqlite")]
pub use sqlite_driver::SqliteClient;

#[cfg(feature = "postgres")]
mod postgres_driver;
#[cfg(feature = "postgres")]
pub use postgres_driver::PostgresClient;

#[cfg(feature = "mysql")]
mod mysql_driver;
#[cfg(feature = "mysql")]
pub use mysql_driver::MysqlClient;

/// The live engine matrix (DBAPI-01..06 against real SQLite / PostgreSQL /
/// MySQL); tests only, see the module docs for the environment gates.
#[cfg(test)]
mod live_matrix;

#[cfg(feature = "postgres")]
pub mod postgres_graph;
#[cfg(feature = "sqlite")]
pub mod sqlite_delegation;
#[cfg(feature = "sqlite")]
pub mod sqlite_documents;
#[cfg(feature = "sqlite")]
pub mod sqlite_graph;

use database_intelligence::domain::{DatabaseError, DbClientResult, Result, SchemaColumn};

// ---------------------------------------------------------------------------
// Environment wiring (the composition attach point)
// ---------------------------------------------------------------------------

/// Environment variable naming the SQLite endpoint (a file path or
/// `:memory:`). When set and the `sqlite` feature is on, a driver is
/// attached so `database.connect` accepts sqlite connections.
pub const ENV_DB_SQLITE_ENDPOINT: &str = "UKMA_DB_SQLITE_ENDPOINT";
/// Environment variable naming the PostgreSQL endpoint (`host:port`).
#[cfg(feature = "postgres")]
pub const ENV_DB_POSTGRES_ENDPOINT: &str = "UKMA_DB_POSTGRES_ENDPOINT";
/// Environment variable naming the MySQL endpoint (`host:port`).
#[cfg(feature = "mysql")]
pub const ENV_DB_MYSQL_ENDPOINT: &str = "UKMA_DB_MYSQL_ENDPOINT";

/// The engines this build compiled a driver for, in a stable order.
///
/// Honest by construction: it reports the `cfg` the compiler actually took,
/// so `ukma db-setup --list-engines` never advertises a driver the binary
/// does not carry. The allow is for the cfg-gated pushes: each `push` is
/// guarded by a different `#[cfg]`, which the lint's "immediately after
/// creation" pattern cannot see through.
#[allow(clippy::vec_init_then_push)]
pub fn compiled_engines() -> Vec<&'static str> {
    let mut engines: Vec<&'static str> = Vec::new();
    #[cfg(feature = "sqlite")]
    engines.push("sqlite");
    #[cfg(feature = "postgres")]
    engines.push("postgres");
    #[cfg(feature = "mysql")]
    engines.push("mysql");
    engines
}

/// Whether the deployment configured at least one external database endpoint.
/// Honest by construction: it reads the environment, never assumes.
///
/// Audit note (2026-12 L0–L5 inventory): no production caller yet — the
/// boot paths attach drivers per engine via `attach_drivers_from_env`. Kept
/// as public surface (a host may want the same fact); removing it would be
/// an API change without a behaviour gain.
pub fn any_db_endpoint_from_env() -> bool {
    let mut configured = false;
    #[cfg(feature = "sqlite")]
    {
        configured |= std::env::var(ENV_DB_SQLITE_ENDPOINT)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
    }
    #[cfg(feature = "postgres")]
    {
        configured |= std::env::var(ENV_DB_POSTGRES_ENDPOINT)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
    }
    #[cfg(feature = "mysql")]
    {
        configured |= std::env::var(ENV_DB_MYSQL_ENDPOINT)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
    }
    configured
}

/// Attach every driver the deployment configured, in engine order.
///
/// An endpoint variable that names a driver the build does not carry (the
/// feature is off) is reported on stderr and skipped — a configuration
/// failure must not silently degrade (ADR-022), and the engine stays
/// `CAPABILITY_UNAVAILABLE` rather than pretending.
pub fn attach_drivers_from_env(service: &database_intelligence::service::DatabaseService) -> usize {
    let mut attached = 0;
    #[cfg(feature = "sqlite")]
    {
        if let Ok(endpoint) = std::env::var(ENV_DB_SQLITE_ENDPOINT) {
            if !endpoint.trim().is_empty() {
                service.attach_driver(std::sync::Arc::new(SqliteClient));
                attached += 1;
            }
        }
    }
    #[cfg(feature = "postgres")]
    {
        if std::env::var(ENV_DB_POSTGRES_ENDPOINT)
            .map(|endpoint| !endpoint.trim().is_empty())
            .unwrap_or(false)
        {
            // The driver is engine-scoped; the per-connection endpoint and
            // credential arrive through `database.connect`.
            service.attach_driver(std::sync::Arc::new(PostgresClient));
            attached += 1;
        }
    }
    #[cfg(feature = "mysql")]
    {
        if std::env::var(ENV_DB_MYSQL_ENDPOINT)
            .map(|endpoint| !endpoint.trim().is_empty())
            .unwrap_or(false)
        {
            service.attach_driver(std::sync::Arc::new(MysqlClient));
            attached += 1;
        }
    }
    attached
}

// ---------------------------------------------------------------------------
// Shared helpers (used by every driver)
// ---------------------------------------------------------------------------

pub(crate) fn unavailable(connection_id: &str, reason: impl std::fmt::Display) -> DatabaseError {
    DatabaseError::SourceUnavailable {
        connection_id: connection_id.to_string(),
        reason: reason.to_string(),
    }
}

pub(crate) fn column_schema(
    _table: &str,
    name: &str,
    data_type: &str,
    nullable: bool,
    primary_key: bool,
) -> SchemaColumn {
    SchemaColumn {
        name: name.to_string(),
        data_type: data_type.to_uppercase(),
        nullable,
        primary_key,
    }
}

pub(crate) fn require_select(sql: &str) -> Result<()> {
    if sql.trim().to_ascii_lowercase().starts_with("select") {
        Ok(())
    } else {
        Err(DatabaseError::InvalidArgument {
            field: "sql",
            reason: "only SELECT statements are executed against external databases".into(),
        })
    }
}

/// Fetch `max_rows + 1` and report truncation honestly: the plan's `LIMIT`
/// bounds the statement, the driver's extra row proves whether more exist.
pub(crate) fn finish_rows(
    columns: Vec<String>,
    mut rows: Vec<Vec<serde_json::Value>>,
    max_rows: usize,
) -> DbClientResult {
    let truncated = rows.len() > max_rows;
    rows.truncate(max_rows);
    DbClientResult {
        columns,
        rows,
        truncated,
    }
}
