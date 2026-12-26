//! `database.query` (DBAPI-05): plan against the profile, then execute.

use crate::domain::{DatabaseQuery, QueryExecution, Result};
use crate::service::{planner, DatabaseService, DEFAULT_QUERY_ROWS, MAX_QUERY_ROWS};
use ukma_contracts::RequestContext;

impl DatabaseService {
    /// Plan and execute one query for one registered connection.
    ///
    /// The profile must already exist (built via `database.profile`): a
    /// query is never planned against an unbuilt profile, and the row
    /// ceiling is enforced by the plan's `LIMIT`, refused when the caller
    /// asks beyond [`MAX_QUERY_ROWS`].
    pub fn query(&self, ctx: &RequestContext, request: &DatabaseQuery) -> Result<QueryExecution> {
        self.require_scope(ctx, crate::service::SCOPE_QUERY)?;
        let max_rows = request.max_rows.unwrap_or(DEFAULT_QUERY_ROWS);
        if max_rows > MAX_QUERY_ROWS {
            return Err(crate::domain::DatabaseError::ResourceLimit {
                detail: format!("max_rows {max_rows} exceeds the ceiling of {MAX_QUERY_ROWS}"),
            });
        }
        // Connection existence first: a ghost connection is `NOT_FOUND`,
        // distinct from a registered one without a built profile.
        let (driver, spec) = self.driver_for(ctx, &request.connection_id)?;
        let profile = self.cached_profile(ctx, &request.connection_id)?;
        let plan = planner::plan_query(&profile, &request.query, max_rows)?;
        let result = driver.execute(&spec, &plan.sql, max_rows)?;
        Ok(QueryExecution { plan, result })
    }
}
