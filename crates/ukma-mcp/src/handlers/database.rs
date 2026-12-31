//! Database-intelligence operation bindings (register_database).
//!
//! The six Database Intelligence operations (DBAPI-01..06) are thin typed
//! adapters: decode into the canonical request type, call the domain service
//! with the trusted context, encode the response. No business rule lives here.

use super::JobIndex;
use crate::context::OpContext;
use crate::error::from_domain;
use crate::gateway::typed;
use database_intelligence::service::DatabaseService;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_database(
    gateway: &mut crate::gateway::Gateway,
    service: &Arc<DatabaseService>,
    _jobs: &JobIndex,
) -> Result<(), String> {
    use database_intelligence::domain::{
        DatabaseConnections, DatabaseDisconnect, DatabaseGenerate, DatabaseProfileQuery,
        DatabaseQuery,
    };
    bind!(
        gateway,
        "database.connect",
        service,
        connect,
        database_intelligence::domain::DatabaseConnect
    );
    bind!(
        gateway,
        "database.disconnect",
        service,
        disconnect,
        DatabaseDisconnect
    );
    bind!(
        gateway,
        "database.connections",
        service,
        connections,
        DatabaseConnections
    );
    bind!(
        gateway,
        "database.profile",
        service,
        profile,
        DatabaseProfileQuery
    );
    bind!(gateway, "database.query", service, query, DatabaseQuery);
    bind!(
        gateway,
        "database.generate",
        service,
        generate,
        DatabaseGenerate
    );
    Ok(())
}

/// An LLM-backed content generator for `database.generate`.
///
/// The domain ships a deterministic generator ([`RuleBasedGenerator`]); this is
/// the composition wiring the port was designed for: when an LLM provider is
/// configured the composition layer attaches this generator, otherwise the
/// rule-based one stays in place (never a fabricated answer).
///
/// Grounding is structural: the prompt carries the plan, the columns and the
/// returned rows — and nothing else — so the model can only rephrase the
/// evidence it was handed.
#[cfg(feature = "db-content")]
pub(crate) struct LlmContentGenerator {
    provider: Arc<dyn intelligence_core::llm_provider::LlmProvider>,
}

#[cfg(feature = "db-content")]
impl LlmContentGenerator {
    /// Wrap one configured provider.
    pub(crate) fn new(provider: Arc<dyn intelligence_core::llm_provider::LlmProvider>) -> Self {
        Self { provider }
    }
}

#[cfg(feature = "db-content")]
impl database_intelligence::service::ContentGenerationPort for LlmContentGenerator {
    fn name(&self) -> &'static str {
        "llm/1"
    }

    fn generate(
        &self,
        request: &database_intelligence::service::ContentRequest,
    ) -> database_intelligence::Result<String> {
        let mut prompt = String::new();
        prompt.push_str(
            "Answer the question using ONLY the rows below. State the row count; \
             never invent a value that is not in the rows.\n\n",
        );
        prompt.push_str(&format!("Question: {}\n", request.query));
        if let Some(instruction) = &request.instruction {
            prompt.push_str(&format!("Instruction: {instruction}\n"));
        }
        prompt.push_str(&format!("SQL: {}\n", request.plan.sql));
        prompt.push_str(&format!("Tables: {}\n", request.plan.tables.join(", ")));
        prompt.push_str(&format!("Columns: {}\n", request.result.columns.join(", ")));
        prompt.push_str(&format!("Truncated: {}\n", request.result.truncated));
        for row in &request.result.rows {
            prompt.push_str(&format!("row: {row:?}\n"));
        }
        let messages = vec![intelligence_core::llm_provider::ChatMessage::user(prompt)];
        let tools: Vec<intelligence_core::llm_provider::ToolDefinition> = Vec::new();
        let response = self
            .provider
            .chat(&messages, &tools, None, None)
            .map_err(
                |error| database_intelligence::DatabaseError::CapabilityUnavailable {
                    engine: format!("content_generator: {error}"),
                },
            )?;
        if response.content.trim().is_empty() {
            return Err(
                database_intelligence::DatabaseError::CapabilityUnavailable {
                    engine: "content_generator: the model produced no content".into(),
                },
            );
        }
        Ok(response.content)
    }
}

#[cfg(all(test, feature = "db-content"))]
mod tests {
    use super::*;
    use database_intelligence::service::{ContentGenerationPort, ContentRequest};
    use intelligence_core::llm_provider::{LlmError, LlmProvider, NullLlm};

    fn request() -> ContentRequest {
        ContentRequest {
            query: "how many users".into(),
            plan: database_intelligence::domain::QueryPlan {
                sql: "SELECT name FROM users LIMIT 50".into(),
                tables: vec!["users".into()],
                strategy: database_intelligence::domain::QueryStrategy::Passthrough,
                row_limit: 50,
            },
            result: database_intelligence::domain::DbClientResult {
                columns: vec!["name".into()],
                rows: vec![vec![serde_json::json!("ada")]],
                truncated: false,
            },
            profile: database_intelligence::domain::DatabaseProfile {
                connection_id: "conn-1".into(),
                engine: "postgres".into(),
                database: "acme".into(),
                built_at: "2026-01-01T00:00:00Z".into(),
                tables: Vec::new(),
            },
            instruction: Some("be brief".into()),
        }
    }

    /// Positive path: a configured provider answers, and the generator reports
    /// itself as the LLM generator (not the rule-based development one).
    #[test]
    fn the_llm_generator_answers_from_its_provider() {
        let generator = LlmContentGenerator::new(Arc::new(NullLlm::new("one row: ada")));
        assert_eq!(generator.name(), "llm/1");
        let content = generator.generate(&request()).expect("the model answers");
        assert_eq!(content, "one row: ada");
    }

    /// Failure path: an empty completion is `CAPABILITY_UNAVAILABLE`, never a
    /// silent empty answer.
    #[test]
    fn an_empty_completion_is_a_capability_failure() {
        let generator = LlmContentGenerator::new(Arc::new(NullLlm::new("   ")));
        let error = generator
            .generate(&request())
            .expect_err("an empty completion is refused");
        assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
    }

    /// Failure path: a provider error is reported, not swallowed.
    #[test]
    fn a_provider_error_is_reported() {
        struct Failing;
        impl LlmProvider for Failing {
            fn chat(
                &self,
                _messages: &[intelligence_core::llm_provider::ChatMessage],
                _tools: &[intelligence_core::llm_provider::ToolDefinition],
                _max_tokens: Option<u32>,
                _temperature: Option<f32>,
            ) -> Result<intelligence_core::llm_provider::ChatResponse, LlmError> {
                Err(LlmError::Transport {
                    reason: "connection refused".into(),
                })
            }

            fn available(&self) -> bool {
                false
            }

            fn id(&self) -> &str {
                "failing"
            }
        }

        let generator = LlmContentGenerator::new(Arc::new(Failing));
        let error = generator
            .generate(&request())
            .expect_err("the provider error is reported");
        assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
        assert!(format!("{error}").contains("connection refused"));
    }
}
