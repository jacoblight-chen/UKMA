//! Database Intelligence service: the 6 operations (DBAPI-01..06).
//!
//! Invariants the code enforces (not just documents):
//! - a connection is owned by exactly one `(tenant_id, project_id)` scope; a
//!   lookup in another scope is `NOT_FOUND` (§40.7 — a probe cannot tell
//!   "yours but off-limits" from "does not exist");
//! - an engine without an attached driver is `CAPABILITY_UNAVAILABLE`, never
//!   an empty profile or empty rows;
//! - a query only executes against a built profile; the plan's tables are
//!   validated against it, and the row ceiling is enforced by the plan, not
//!   by a silent truncation after the fact;
//! - credentials never leave the service: views are credential-free and
//!   errors never render the endpoint's secret parts.

mod connections;
mod generate;
mod planner;
mod profile;
mod query;

pub use connections::derive_connection_id;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ukma_contracts::RequestContext;

use crate::domain::{
    ConnectionSpec, DatabaseEngine, DatabaseError, DatabaseProfile, Result, SchemaTable,
};

/// Scope to register/remove connections.
pub const SCOPE_CONNECT: &str = "database:connect";
/// Scope to read connections and schema profiles.
pub const SCOPE_READ: &str = "database:read";
/// Scope to execute queries and generate content.
pub const SCOPE_QUERY: &str = "database:query";

/// Default row ceiling a query plan enforces when the caller names none.
pub const DEFAULT_QUERY_ROWS: usize = 50;
/// Hard row ceiling: a caller asking for more is refused (`RESOURCE_LIMIT`),
/// never silently clamped.
pub const MAX_QUERY_ROWS: usize = 1_000;

// ---------------------------------------------------------------------------
// Ports
// ---------------------------------------------------------------------------

/// Port: reach one external database — probe, introspect, execute.
///
/// Implemented by the driver stores (`crates/adapters/domain-stores`, L3); this
/// domain links no vendor SDK (ADR-021). Implementations must be `Send + Sync`
/// and must not log credentials.
pub trait DatabaseDriverPort: Send + Sync {
    /// The engine this driver serves.
    fn engine(&self) -> DatabaseEngine;

    /// Reachability check; `Err` carries a safe reason (no credentials).
    fn probe(&self, spec: &ConnectionSpec) -> Result<()>;

    /// Read the live schema and build the profile's table set.
    fn introspect(&self, spec: &ConnectionSpec) -> Result<Vec<SchemaTable>>;

    /// Execute one statement and return its rows (ceiling honoured by the
    /// plan's `LIMIT`; drivers may still refuse to run non-`SELECT`).
    fn execute(
        &self,
        spec: &ConnectionSpec,
        sql: &str,
        max_rows: usize,
    ) -> Result<crate::domain::DbClientResult>;
}

/// What a content generator is grounded in.
#[derive(Debug, Clone)]
pub struct ContentRequest {
    /// The caller's question (or statement).
    pub query: String,
    /// The plan the rows came from.
    pub plan: crate::domain::QueryPlan,
    /// The rows the content must be grounded in.
    pub result: crate::domain::DbClientResult,
    /// The profile the plan was validated against.
    pub profile: DatabaseProfile,
    /// Optional authoring instruction.
    pub instruction: Option<String>,
}

/// Port: turn executed query results into grounded content.
///
/// The domain ships one deterministic development generator
/// ([`RuleBasedGenerator`]); an LLM-backed generator is wired by the
/// composition layer. Without a port the operation is `CAPABILITY_UNAVAILABLE`
/// — never a fabricated answer.
pub trait ContentGenerationPort: Send + Sync {
    /// The generator's identity, reported on every [`crate::domain::GeneratedContent`].
    fn name(&self) -> &'static str {
        "custom"
    }

    /// Produce the content for one grounded request.
    fn generate(&self, request: &ContentRequest) -> Result<String>;
}

// ---------------------------------------------------------------------------
// Service state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct ConnectionRecord {
    pub(crate) spec: ConnectionSpec,
    pub(crate) last_probe: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ProfileRecord {
    pub(crate) profile: DatabaseProfile,
}

/// The Database Intelligence service.
///
/// Connection and profile state is in-process (the development profile: it
/// does not survive a restart, stated plainly); drivers attach per engine.
#[derive(Clone)]
pub struct DatabaseService {
    inner: Arc<Mutex<ServiceState>>,
}

pub(crate) struct ServiceState {
    /// `(tenant_id, project_id, connection_id)` → record.
    connections: BTreeMap<(String, String, String), ConnectionRecord>,
    /// `(tenant_id, project_id, connection_id)` → cached profile.
    profiles: BTreeMap<(String, String, String), ProfileRecord>,
    /// Attached drivers, keyed by engine.
    drivers: BTreeMap<DatabaseEngine, Arc<dyn DatabaseDriverPort>>,
    /// The content generator behind `database.generate`.
    content: Arc<dyn ContentGenerationPort>,
}

impl Default for ServiceState {
    fn default() -> Self {
        Self {
            connections: BTreeMap::new(),
            profiles: BTreeMap::new(),
            drivers: BTreeMap::new(),
            content: Arc::new(RuleBasedGenerator),
        }
    }
}

impl std::fmt::Debug for DatabaseService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // No connection spec is rendered: the credential must stay out of logs.
        f.debug_struct("DatabaseService").finish_non_exhaustive()
    }
}

impl DatabaseService {
    /// Empty service: no connections, no drivers, rule-based generator.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ServiceState::default())),
        }
    }

    /// Attach one driver for its engine (replaces a previous driver of the
    /// same engine).
    pub fn with_driver(self, driver: Arc<dyn DatabaseDriverPort>) -> Self {
        self.attach_driver(driver);
        self
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the content-generator wiring point (DBAPI-06; the LLM-backed generator lands here); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Replace the content generator (LLM-backed wiring lands here).
    pub fn with_content_generator(self, generator: Arc<dyn ContentGenerationPort>) -> Self {
        self.attach_content_generator(generator);
        self
    }

    /// Attach one driver for its engine in place (replaces a previous driver
    /// of the same engine). The builder-chain form is [`Self::with_driver`].
    pub fn attach_driver(&self, driver: Arc<dyn DatabaseDriverPort>) {
        self.state().drivers.insert(driver.engine(), driver);
    }

    /// Replace the content generator in place.
    pub fn attach_content_generator(&self, generator: Arc<dyn ContentGenerationPort>) {
        self.state().content = generator;
    }

    /// Whether a driver is attached for `engine`.
    pub fn has_driver(&self, engine: DatabaseEngine) -> bool {
        ukma_types::lock::lock_recover(&self.inner)
            .drivers
            .contains_key(&engine)
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, ServiceState> {
        ukma_types::lock::lock_recover(&self.inner)
    }

    pub(crate) fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(DatabaseError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}

impl Default for DatabaseService {
    fn default() -> Self {
        Self::new()
    }
}

/// The deterministic development content generator: a markdown report of the
/// rows it was given. Grounded by construction — it renders the evidence it
/// receives and states the row count and truncation honestly.
#[derive(Debug, Default, Clone, Copy)]
pub struct RuleBasedGenerator;

impl ContentGenerationPort for RuleBasedGenerator {
    fn name(&self) -> &'static str {
        "rule-based/1"
    }

    fn generate(&self, request: &ContentRequest) -> Result<String> {
        let mut out = String::new();
        out.push_str(&format!(
            "## Query: {}\n\n",
            request.query.replace('\n', " ")
        ));
        out.push_str("- Generator: `rule-based/1` (deterministic development build)\n");
        out.push_str(&format!("- Source SQL: `{}`\n", request.plan.sql));
        out.push_str(&format!(
            "- Tables: {}\n",
            if request.plan.tables.is_empty() {
                "(none)".to_string()
            } else {
                request.plan.tables.join(", ")
            }
        ));
        out.push_str(&format!("- Rows returned: {}\n", request.result.rows.len()));
        if request.result.truncated {
            out.push_str("- **Truncated**: the row ceiling was reached; more rows exist.\n");
        }
        if let Some(instruction) = &request.instruction {
            out.push_str(&format!(
                "- Instruction: {}\n",
                instruction.replace('\n', " ")
            ));
        }
        out.push('\n');
        if request.result.rows.is_empty() {
            out.push_str("The query returned no rows.\n");
            return Ok(out);
        }
        // Markdown table of the returned rows (column values JSON-rendered).
        out.push_str(&format!(
            "| {} |\n|{}|\n",
            request.result.columns.join(" | "),
            "---|".repeat(request.result.columns.len())
        ));
        for row in &request.result.rows {
            let cells: Vec<String> = row
                .iter()
                .map(|value| match value {
                    serde_json::Value::Null => "∅".to_string(),
                    other => other.to_string(),
                })
                .collect();
            out.push_str(&format!("| {} |\n", cells.join(" | ")));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_based_generator_is_grounded_in_its_rows() {
        let generator = RuleBasedGenerator;
        let request = ContentRequest {
            query: "how many users".into(),
            plan: crate::domain::QueryPlan {
                sql: "SELECT name FROM users LIMIT 50".into(),
                tables: vec!["users".into()],
                strategy: crate::domain::QueryStrategy::ProfileMatch,
                row_limit: 50,
            },
            result: crate::domain::DbClientResult {
                columns: vec!["name".into()],
                rows: vec![vec![serde_json::json!("ada")]],
                truncated: false,
            },
            profile: DatabaseProfile {
                connection_id: "c1".into(),
                engine: "sqlite".into(),
                database: String::new(),
                built_at: "2026-12-26T00:00:00Z".into(),
                tables: vec![],
            },
            instruction: None,
        };
        let content = generator.generate(&request).expect("generated");
        assert!(content.contains("ada"));
        assert!(content.contains("rule-based/1"));
        assert!(content.contains("Rows returned: 1"));
        assert!(!content.contains("Truncated"));
    }
}
