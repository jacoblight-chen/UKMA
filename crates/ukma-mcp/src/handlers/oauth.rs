//! OAuth operation bindings (ADR-094). Thin adapters over the in-process
//! broker: decode the input, call the broker with the trusted context,
//! encode the response. The code + PKCE verifier are the real boundary; the
//! envelope principal is a gateway formality.

use std::sync::Arc;

use serde_json::Value;

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{typed, Gateway};
use crate::oauth::{OAuthBroker, OauthFailure};
use memory_domain::domain::{
    Authorize, AuthorizeReceipt, ClientList, ClientListResult, ClientRegister, TokenExchange,
    TokenReceipt, TokenVerify, TokenVerifyResult,
};
use memory_domain::service::MemoryService;

/// Map a broker failure to the registered error set (fail-closed and
/// honest: expired and unknown are indistinguishable).
fn from_oauth(error: OauthFailure) -> GatewayError {
    match error {
        OauthFailure::NotFound => GatewayError::new("NOT_FOUND", "not found", false),
        OauthFailure::InvalidArgument(message) => {
            GatewayError::new("INVALID_ARGUMENT", message, false)
        }
        // RM-A2: the OS refused to produce entropy. The detail stays out of
        // the wire message; the code is the registered `INTERNAL`.
        OauthFailure::EntropyUnavailable(_) => {
            GatewayError::new("INTERNAL", "the OS random source is unavailable", true)
        }
    }
}

/// Bind the five `oauth.*` operations to the broker.
pub(crate) fn register_oauth(
    gateway: &mut Gateway,
    broker: &Arc<std::sync::Mutex<OAuthBroker>>,
    memory: &Arc<MemoryService>,
) -> Result<(), String> {
    {
        let broker = Arc::clone(broker);
        let memory = Arc::clone(memory);
        gateway.register(
            "oauth.client_register",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, request: ClientRegister| {
                    let receipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .register_client(&request, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    // ADR-066/ADR-094: a registered client is a domain event.
                    // The client secret never enters the payload.
                    memory.publish_event(
                        "oauth.client.registered",
                        &receipt.client_id,
                        1,
                        serde_json::json!({
                            "client_id": receipt.client_id,
                            "name": request.name,
                            "redirect_uri": receipt.redirect_uri,
                        }),
                    );
                    serde_json::to_value(receipt).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("response encoding failed: {error}"),
                            false,
                        )
                    })
                })
            }),
        )?;
    }
    {
        let broker = Arc::clone(broker);
        gateway.register(
            "oauth.client_list",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, _request: ClientList| {
                    let result: ClientListResult = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .list_clients();
                    serde_json::to_value(result).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("response encoding failed: {error}"),
                            false,
                        )
                    })
                })
            }),
        )?;
    }
    {
        let broker = Arc::clone(broker);
        let memory = Arc::clone(memory);
        gateway.register(
            "oauth.authorize",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: Authorize| {
                    let principal_id = request_context.principal_id.clone();
                    let scopes = request_context.scopes.clone();
                    let scope_count = scopes.len();
                    let receipt: AuthorizeReceipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .authorize(&request, &principal_id, scopes, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    // ADR-066/ADR-094: an issued code is a domain event. The code
                    // itself never enters the payload (it is a credential).
                    memory.publish_event(
                        "oauth.code.issued",
                        &request.client_id,
                        1,
                        serde_json::json!({
                            "client_id": request.client_id,
                            "principal_id": principal_id,
                            "scope_count": scope_count,
                            "expires_in_secs": receipt.expires_in_secs,
                        }),
                    );
                    serde_json::to_value(receipt).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("response encoding failed: {error}"),
                            false,
                        )
                    })
                })
            }),
        )?;
    }
    {
        let broker = Arc::clone(broker);
        let memory = Arc::clone(memory);
        gateway.register(
            "oauth.token",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, request: TokenExchange| {
                    let receipt: TokenReceipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .exchange_token(&request, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    // ADR-066/ADR-094: an issued token is a domain event. The
                    // bearer token never enters the payload.
                    memory.publish_event(
                        "oauth.token.issued",
                        &request.client_id,
                        1,
                        serde_json::json!({
                            "client_id": request.client_id,
                            "principal_id": receipt.principal_id,
                            "scope_count": receipt.scopes.len(),
                            "expires_in_secs": receipt.expires_in_secs,
                        }),
                    );
                    serde_json::to_value(receipt).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("response encoding failed: {error}"),
                            false,
                        )
                    })
                })
            }),
        )?;
    }
    {
        let broker = Arc::clone(broker);
        gateway.register(
            "oauth.verify",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, request: TokenVerify| {
                    let result: TokenVerifyResult = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .verify_token(&request.token, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    serde_json::to_value(result).map_err(|error| {
                        GatewayError::new(
                            "INTERNAL",
                            format!("response encoding failed: {error}"),
                            false,
                        )
                    })
                })
            }),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::StaticScopes;
    use storage_ports::OutboxPort as _;
    use ukma_contracts::{RequestContext, ScopeRef};

    fn scope() -> ScopeRef {
        ScopeRef {
            tenant_id: "tenant-oauth".into(),
            project_id: "project-oauth".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn context(scopes: Vec<String>, idempotency_key: &str) -> RequestContext {
        RequestContext {
            request_id: format!("req-{idempotency_key}"),
            trace_id: "trace-oauth".into(),
            scope: scope(),
            principal_id: "principal-oauth".into(),
            scopes,
            deadline_at: None,
            consistency: ukma_contracts::Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(idempotency_key.into()),
            expected_etag: None,
            delegation_token: None,
        }
    }

    /// Each OAuth mutation publishes its registered domain event, and no
    /// credential (secret, code, token) enters the payload.
    #[test]
    fn the_oauth_surface_publishes_its_domain_events() {
        let outbox = Arc::new(storage_ports::testing::InMemoryOutbox::new());
        let memory = Arc::new(MemoryService::new().with_outbox(outbox.clone(), scope()));
        let broker = Arc::new(std::sync::Mutex::new(OAuthBroker::new()));
        let mut gateway = Gateway::new();
        register_oauth(&mut gateway, &broker, &memory).expect("the oauth surface registers");
        let grants = StaticScopes::new().grant(
            "principal-oauth",
            &["system:manage", "memory:read", "system:read"],
        );
        let gateway = gateway.with_scope_resolver(Arc::new(grants));

        // 1. register the client
        let register_input = serde_json::json!({
            "name": "test-client",
            "redirect_uri": "https://client.test/callback",
        });
        let ctx = OpContext::from_request(
            &context(vec!["system:manage".into()], "idem-oauth-1"),
            vec!["system:manage".into()],
        );
        let receipt = gateway
            .call("oauth.client_register", &ctx, &register_input)
            .expect("the client registers");
        let client_id = receipt.data["client_id"]
            .as_str()
            .expect("a client id")
            .to_string();
        let secret = receipt.data["client_secret"]
            .as_str()
            .expect("a client secret")
            .to_string();

        // 2. authorize (PKCE S256; the RFC 7636 test vector)
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXw";
        let challenge = "LjpMKJRsJ-95DtvIeU9GCxhTWmmqrdNTCHRavuE4Z7U";
        let authorize_input = serde_json::json!({
            "client_id": client_id,
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "redirect_uri": "https://client.test/callback",
        });
        let ctx = OpContext::from_request(
            &context(vec!["memory:read".into()], "idem-oauth-2"),
            vec!["memory:read".into()],
        );
        let receipt = gateway
            .call("oauth.authorize", &ctx, &authorize_input)
            .expect("the code is issued");
        let code = receipt.data["code"].as_str().expect("a code").to_string();

        // 3. exchange the code for a token
        let token_input = serde_json::json!({
            "client_id": client_id,
            "code": code,
            "code_verifier": verifier,
            "redirect_uri": "https://client.test/callback",
        });
        let ctx = OpContext::from_request(
            &context(vec!["system:read".into()], "idem-oauth-3"),
            vec!["system:read".into()],
        );
        let receipt = gateway
            .call("oauth.token", &ctx, &token_input)
            .expect("the token is issued");
        let access_token = receipt.data["access_token"]
            .as_str()
            .expect("a token")
            .to_string();

        let pending = outbox
            .pending(&scope(), "consumer-oauth", 32)
            .expect("the pending events");
        let types: Vec<&str> = pending
            .iter()
            .map(|event| event.event_type.as_str())
            .collect();
        assert!(types.contains(&"oauth.client.registered"), "{types:?}");
        assert!(types.contains(&"oauth.code.issued"), "{types:?}");
        assert!(types.contains(&"oauth.token.issued"), "{types:?}");

        // No credential ever travels on an event.
        for event in &pending {
            let payload = event.payload.to_string();
            assert!(!payload.contains(&secret), "the client secret leaked");
            assert!(!payload.contains(&access_token), "the access token leaked");
        }
    }
}
