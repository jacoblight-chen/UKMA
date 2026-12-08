//! OAuth operation bindings (ADR-094). Thin adapters over the in-process
//! broker: decode the input, call the broker with the trusted context,
//! encode the response. The code + PKCE verifier are the real boundary; the
//! envelope principal is a gateway formality.

use std::sync::Arc;

use serde_json::Value;

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{typed, Gateway};
use crate::oauth::{OauthFailure, OAuthBroker};
use memory_domain::domain::{
    Authorize, AuthorizeReceipt, ClientList, ClientListResult, ClientRegister,
    TokenExchange, TokenReceipt, TokenVerify, TokenVerifyResult,
};

/// Map a broker failure to the registered error set (fail-closed and
/// honest: expired and unknown are indistinguishable).
fn from_oauth(error: OauthFailure) -> GatewayError {
    match error {
        OauthFailure::NotFound => GatewayError::new("NOT_FOUND", "not found", false),
        OauthFailure::InvalidArgument(message) => GatewayError::new(
            "INVALID_ARGUMENT",
            message,
            false,
        ),
    }
}

/// Bind the five `oauth.*` operations to the broker.
pub(crate) fn register_oauth(
    gateway: &mut Gateway,
    broker: &Arc<std::sync::Mutex<OAuthBroker>>,
) -> Result<(), String> {
    {
        let broker = Arc::clone(broker);
        gateway.register(
            "oauth.client_register",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, request: ClientRegister| {
                    let receipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .register_client(&request, OAuthBroker::now());
                    serde_json::to_value(receipt)
                        .map_err(|error| {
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
                    serde_json::to_value(result)
                        .map_err(|error| {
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
            "oauth.authorize",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: Authorize| {
                    let principal_id = request_context.principal_id.clone();
                    let scopes = request_context.scopes.clone();
                    let receipt: AuthorizeReceipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .authorize(&request, &principal_id, scopes, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    serde_json::to_value(receipt)
                        .map_err(|error| {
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
            "oauth.token",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |_request_context, request: TokenExchange| {
                    let receipt: TokenReceipt = broker
                        .lock()
                        .expect("the oauth broker lock is poisoned")
                        .exchange_token(&request, OAuthBroker::now())
                        .map_err(from_oauth)?;
                    serde_json::to_value(receipt)
                        .map_err(|error| {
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
                    serde_json::to_value(result)
                        .map_err(|error| {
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
