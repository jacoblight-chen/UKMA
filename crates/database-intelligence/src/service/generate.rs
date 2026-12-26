//! `database.generate` (DBAPI-06): execute the grounded query, then generate
//! content from the rows through the [`crate::service::ContentGenerationPort`].

use crate::domain::{DatabaseError, DatabaseGenerate, GeneratedContent, Result};
use crate::service::{
    planner, ContentRequest, DatabaseService, DEFAULT_QUERY_ROWS, MAX_QUERY_ROWS,
};
use ukma_contracts::RequestContext;

impl DatabaseService {
    /// Query first, content second: the generator only ever sees rows that
    /// the plan actually returned, so the content is grounded by
    /// construction. The generator identity it reports is the port's own
    /// (`rule-based/1` in the development build, the deployment's generator
    /// when one is wired).
    pub fn generate(
        &self,
        ctx: &RequestContext,
        request: &DatabaseGenerate,
    ) -> Result<GeneratedContent> {
        self.require_scope(ctx, crate::service::SCOPE_QUERY)?;
        let max_rows = request.max_rows.unwrap_or(DEFAULT_QUERY_ROWS);
        if max_rows > MAX_QUERY_ROWS {
            return Err(DatabaseError::ResourceLimit {
                detail: format!("max_rows {max_rows} exceeds the ceiling of {MAX_QUERY_ROWS}"),
            });
        }
        // Connection existence first (see `query.rs`): ghost is `NOT_FOUND`.
        let (driver, spec) = self.driver_for(ctx, &request.connection_id)?;
        let profile = self.cached_profile(ctx, &request.connection_id)?;
        let plan = planner::plan_query(&profile, &request.query, max_rows)?;
        let result = driver.execute(&spec, &plan.sql, max_rows)?;
        let (content, generator) = {
            let state = self.state();
            let content = state.content.generate(&ContentRequest {
                query: request.query.clone(),
                plan: plan.clone(),
                result: result.clone(),
                profile: profile.clone(),
                instruction: request.instruction.clone(),
            })?;
            (content, state.content.name().to_string())
        };
        Ok(GeneratedContent {
            content,
            generator,
            plan,
            result,
        })
    }
}
