//! Wire-visible domain types of the Database Intelligence domain.
//!
//! The request/response types are the canonical wire shapes: the gateway
//! decodes inputs into them and the wire-schema generator
//! (`cargo run -p ukma-wire-schema`) emits their JSON Schema, so the
//! published contract cannot drift from the implementation (ADR-058).
//!
//! [`ConnectionSpec`] is deliberately **not** wire-visible: it carries the
//! credential and is the internal handle the driver ports receive.

use serde::{Deserialize, Serialize};

/// Wire result alias for this domain.
pub type Result<T> = std::result::Result<T, DatabaseError>;

/// The database engine a connection names.
///
/// The domain never links a driver for an engine: drivers attach to the
/// service per engine (L1 adapter), and an engine without one is
/// `CAPABILITY_UNAVAILABLE`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseEngine {
    /// SQLite database file (or `:memory:`).
    Sqlite,
    /// PostgreSQL server.
    Postgres,
    /// MySQL / MariaDB server.
    Mysql,
}

impl std::fmt::Display for DatabaseEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl DatabaseEngine {
    /// The registry token for this engine.
    pub fn as_str(&self) -> &'static str {
        match self {
            DatabaseEngine::Sqlite => "sqlite",
            DatabaseEngine::Postgres => "postgres",
            DatabaseEngine::Mysql => "mysql",
        }
    }

    /// Parse an engine token (case-insensitive).
    pub fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            "sqlite" => Some(DatabaseEngine::Sqlite),
            "postgres" | "postgresql" => Some(DatabaseEngine::Postgres),
            "mysql" | "mariadb" => Some(DatabaseEngine::Mysql),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Internal connection handle (never serialized to the wire)
// ---------------------------------------------------------------------------

/// Everything a driver needs to reach one registered connection.
///
/// `credential` is a secret: it must never be logged, echoed, or rendered.
#[derive(Debug, Clone)]
pub struct ConnectionSpec {
    /// Connection identity within its `(tenant, project)` scope.
    pub connection_id: String,
    /// Engine of the target database.
    pub engine: DatabaseEngine,
    /// Network location: `host:port` for servers, a filesystem path (or
    /// `:memory:`) for SQLite.
    pub endpoint: String,
    /// Database / schema name on the server (empty for a SQLite file).
    pub database: String,
    /// Secret credential, when the target needs one.
    pub credential: Option<String>,
}

// ---------------------------------------------------------------------------
// Requests of the 6 operations
// ---------------------------------------------------------------------------

/// `database.connect` (DBAPI-01): register a network connection.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseConnect {
    /// Caller-chosen connection id; a non-empty id is generated when absent.
    #[serde(default)]
    pub connection_id: Option<String>,
    /// Engine token (`sqlite`, `postgres`, `mysql`).
    pub engine: String,
    /// Network location: `host:port` or a SQLite file path.
    pub endpoint: String,
    /// Database / schema name (empty for SQLite).
    #[serde(default)]
    pub database: String,
    /// Secret credential. Never logged or echoed back.
    #[serde(default)]
    pub credential: Option<String>,
}

/// `database.disconnect` (DBAPI-02): remove a registered connection.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseDisconnect {
    /// Connection to remove.
    pub connection_id: String,
}

/// `database.connections` (DBAPI-03): list the connections in scope.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DatabaseConnections {
    /// Whether each view carries its cached profile summary.
    #[serde(default)]
    pub include_profiles: bool,
}

/// `database.profile` (DBAPI-04): read or (re)build one connection's profile.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseProfileQuery {
    /// Connection to introspect.
    pub connection_id: String,
    /// `false` returns the cached profile when one exists; `true` forces a
    /// fresh introspection round-trip.
    #[serde(default)]
    pub refresh: bool,
}

/// `database.query` (DBAPI-05): plan and execute one database query.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseQuery {
    /// Connection to query.
    pub connection_id: String,
    /// Natural-language question, or a `SELECT` statement to pass through.
    pub query: String,
    /// Row ceiling; `None` uses the service default (capped, never silent).
    #[serde(default)]
    pub max_rows: Option<usize>,
}

/// `database.generate` (DBAPI-06): query, then generate grounded content.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseGenerate {
    /// Connection to query.
    pub connection_id: String,
    /// Natural-language question, or a `SELECT` statement to pass through.
    pub query: String,
    /// Row ceiling; `None` uses the service default (capped, never silent).
    #[serde(default)]
    pub max_rows: Option<usize>,
    /// Optional authoring instruction handed to the content generator.
    #[serde(default)]
    pub instruction: Option<String>,
}

// ---------------------------------------------------------------------------
// Responses / models of the 6 operations
// ---------------------------------------------------------------------------

/// One registered connection as the caller sees it (credential-free).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionView {
    /// Connection identity.
    pub connection_id: String,
    /// Engine token.
    pub engine: String,
    /// Network location (never contains the credential).
    pub endpoint: String,
    /// Database / schema name.
    pub database: String,
    /// Whether a schema profile has been built for this connection.
    pub profile_built: bool,
    /// Outcome of the most recent probe (`ok` / `unreachable`), when probed.
    pub last_probe: Option<String>,
}

/// `database.connect` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionAck {
    /// The registered connection (credential-free).
    pub connection: ConnectionView,
    /// Whether this call created the connection (vs. replaced an existing id).
    pub created: bool,
}

/// `database.disconnect` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseAck {
    /// The removed connection id.
    pub connection_id: String,
    /// Whether a profile was dropped with the connection.
    pub profile_dropped: bool,
}

/// `database.connections` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionListView {
    /// Connections visible in the caller's scope.
    pub connections: Vec<ConnectionView>,
}

/// One column of a schema table.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaColumn {
    /// Column name.
    pub name: String,
    /// Declared data type (engine dialect text).
    pub data_type: String,
    /// Whether the column accepts NULL.
    pub nullable: bool,
    /// Whether the column is part of the primary key.
    pub primary_key: bool,
}

/// One table of a schema profile.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaTable {
    /// Table name.
    pub name: String,
    /// Columns in declared order.
    pub columns: Vec<SchemaColumn>,
    /// Primary-key column names (empty when the table declares none).
    pub primary_key: Vec<String>,
}

/// The profile of one connection: the live schema as introspected.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseProfile {
    /// Connection the profile describes.
    pub connection_id: String,
    /// Engine token.
    pub engine: String,
    /// Database / schema name.
    pub database: String,
    /// RFC 3339 UTC instant the introspection completed.
    pub built_at: String,
    /// Tables in the profile.
    pub tables: Vec<SchemaTable>,
}

/// How a query plan was produced.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryStrategy {
    /// The caller's `SELECT` passed through, validated against the profile.
    Passthrough,
    /// The planner matched the question against the profile's tables/columns.
    ProfileMatch,
}

/// The SQL plan a query resolved to.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryPlan {
    /// The SQL that will (or did) execute.
    pub sql: String,
    /// Tables the plan reads.
    pub tables: Vec<String>,
    /// How the plan was produced.
    pub strategy: QueryStrategy,
    /// Row ceiling the plan enforces.
    pub row_limit: usize,
}

/// Raw rows a driver returns.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DbClientResult {
    /// Column names in returned order.
    pub columns: Vec<String>,
    /// Rows as JSON scalars; `null` for SQL NULL.
    pub rows: Vec<Vec<serde_json::Value>>,
    /// Whether the driver stopped at the ceiling (more rows exist).
    pub truncated: bool,
}

/// `database.query` response: the plan plus its executed result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryExecution {
    /// The plan that produced these rows.
    pub plan: QueryPlan,
    /// Rows as executed (truncation is reported, never silent).
    pub result: DbClientResult,
}

/// `database.generate` response: grounded content plus its evidence.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedContent {
    /// The generated content (markdown).
    pub content: String,
    /// Which generator produced it (`rule-based/1` in the development build).
    pub generator: String,
    /// The plan the content is grounded in.
    pub plan: QueryPlan,
    /// Rows the content was grounded in.
    pub result: DbClientResult,
}

// ---------------------------------------------------------------------------
// Errors (closed union: every variant maps to a registered code)
// ---------------------------------------------------------------------------

/// Why a database operation could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseError {
    /// The request fields are malformed.
    InvalidSchema {
        /// Safe message.
        message: String,
    },
    /// An argument fails a bounds/format rule.
    InvalidArgument {
        /// Field.
        field: &'static str,
        /// Reason.
        reason: String,
    },
    /// The caller lacks a required scope.
    Forbidden {
        /// Missing scope.
        required_scope: String,
    },
    /// The connection (or its profile) is absent in the caller's scope.
    NotFound {
        /// What was not found.
        resource: String,
    },
    /// No driver is attached for the connection's engine.
    CapabilityUnavailable {
        /// Engine token.
        engine: String,
    },
    /// The target database could not be reached or read.
    SourceUnavailable {
        /// Connection id (never the endpoint credential).
        connection_id: String,
        /// Safe reason.
        reason: String,
    },
    /// A bound (rows, plan size) was exceeded; never silently truncated.
    ResourceLimit {
        /// Detail.
        detail: String,
    },
    /// Unexpected internal failure.
    Internal {
        /// Safe message.
        message: String,
    },
}

impl DatabaseError {
    /// Registered error code (closed union, `contracts/api/error-registry.yaml`).
    pub fn code(&self) -> &'static str {
        match self {
            DatabaseError::InvalidSchema { .. } => "INVALID_SCHEMA",
            DatabaseError::InvalidArgument { .. } => "INVALID_ARGUMENT",
            DatabaseError::Forbidden { .. } => "FORBIDDEN",
            DatabaseError::NotFound { .. } => "NOT_FOUND",
            DatabaseError::CapabilityUnavailable { .. } => "CAPABILITY_UNAVAILABLE",
            DatabaseError::SourceUnavailable { .. } => "SOURCE_UNAVAILABLE",
            DatabaseError::ResourceLimit { .. } => "RESOURCE_LIMIT",
            DatabaseError::Internal { .. } => "INTERNAL",
        }
    }
}

impl std::fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DatabaseError::InvalidSchema { message } => write!(f, "invalid schema: {message}"),
            DatabaseError::InvalidArgument { field, reason } => {
                write!(f, "{field}: {reason}")
            }
            DatabaseError::Forbidden { required_scope } => {
                write!(f, "missing scope `{required_scope}`")
            }
            DatabaseError::NotFound { resource } => write!(f, "{resource} not found"),
            DatabaseError::CapabilityUnavailable { engine } => {
                write!(f, "no database driver is attached for engine `{engine}`")
            }
            DatabaseError::SourceUnavailable {
                connection_id,
                reason,
            } => {
                write!(f, "connection {connection_id} is unavailable: {reason}")
            }
            DatabaseError::ResourceLimit { detail } => write!(f, "resource limit: {detail}"),
            DatabaseError::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for DatabaseError {}
