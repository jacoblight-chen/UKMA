//! Database Intelligence domain: 6 operations (DBAPI-01..06).
//!
//! Constraints that apply to this crate from day one:
//! - MUST NOT depend on any database SDK or vendor driver crate (ADR-021):
//!   connectivity, introspection and execution go through the
//!   [`crate::service::DatabaseDriverPort`] trait; vendor drivers live in the
//!   adapter stores (`crates/adapters/domain-stores`, L3 since OP-B3).
//! - MUST NOT define a second public API registry or error enum outside the
//!   closed union (ADR-034, ADR-035): every [`crate::domain::DatabaseError`]
//!   variant maps to a code registered in
//!   `contracts/api/error-registry.yaml`.
//! - Capability gaps MUST be reported, never silently degraded (ADR-022,
//!   ADR-073): a connection whose engine has no attached driver answers
//!   `CAPABILITY_UNAVAILABLE` — never an empty profile or empty rows.
//! - Connection state is scoped by `(tenant_id, project_id, connection_id)`
//!   exactly: a connection registered under one scope is never visible to
//!   another (a miss is `NOT_FOUND`, §40.7).
//! - Credentials are never logged, echoed in a view, or rendered in an error
//!   message.

pub mod config;
pub mod domain;
pub mod service;

pub use domain::{
    ConnectionAck, ConnectionListView, ConnectionSpec, ConnectionView, DatabaseAck,
    DatabaseConnect, DatabaseConnections, DatabaseDisconnect, DatabaseEngine, DatabaseError,
    DatabaseGenerate, DatabaseProfile, DatabaseProfileQuery, DatabaseQuery, DbClientResult,
    GeneratedContent, QueryExecution, QueryPlan, QueryStrategy, Result, SchemaColumn, SchemaTable,
};
