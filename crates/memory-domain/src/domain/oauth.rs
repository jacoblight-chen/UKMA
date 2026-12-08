//! Wire types for the `oauth.*` operations (ADR-094): authorization code +
//! PKCE (S256).
//!
//! Key hygiene (INV-18): the client secret, the authorization code, and the
//! access token are each rendered exactly once, at issue; at rest the broker
//! keeps only a SHA-256 digest, never the raw value.

use serde::{Deserialize, Serialize};

/// `oauth.client_register` request (ADR-094).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientRegister {
    /// The human-facing client name (non-empty, at most 256 characters).
    pub name: String,
    /// The single registered redirect URI the code is bound to (non-empty).
    pub redirect_uri: String,
}

/// `oauth.client_register` response (ADR-094). The `client_secret` is
/// rendered exactly once, at issue; a replay never renders it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientRegisterReceipt {
    /// The server-assigned client identifier.
    pub client_id: String,
    /// The secret; rendered exactly once at issue (None on a replay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// The registered redirect URI.
    pub redirect_uri: String,
    /// When the client was registered (RFC 3339).
    pub created_at: String,
}

/// `oauth.client_list` request (ADR-094).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientList {}

/// The wire view of a registered client (ADR-094): the secret never renders.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientView {
    /// The server-assigned client identifier.
    pub client_id: String,
    /// The human-facing client name.
    pub name: String,
    /// The registered redirect URI.
    pub redirect_uri: String,
    /// When the client was registered (RFC 3339).
    pub created_at: String,
}

/// `oauth.client_list` response (ADR-094).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientListResult {
    /// The registered clients, sorted by identifier (the secret never renders).
    pub clients: Vec<ClientView>,
}

/// `oauth.authorize` request (ADR-094). The caller is the authenticated
/// principal consenting to the client.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Authorize {
    /// The client the principal consents to.
    pub client_id: String,
    /// The PKCE challenge (S256: BASE64URL(SHA256(verifier))).
    pub code_challenge: String,
    /// The challenge method; only `S256` is accepted.
    pub code_challenge_method: String,
    /// The registered redirect URI the code is bound to.
    pub redirect_uri: String,
}

/// `oauth.authorize` response (ADR-094). The `code` is rendered exactly once
/// and is single-use.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthorizeReceipt {
    /// The single-use authorization code.
    pub code: String,
    /// The redirect URI the code is bound to.
    pub redirect_uri: String,
    /// The code's time-to-live in seconds (default 60).
    pub expires_in_secs: u64,
}

/// `oauth.token` request (ADR-094). The code + PKCE verifier are the real
/// boundary; the envelope principal is a gateway formality.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenExchange {
    /// The client the code was issued to.
    pub client_id: String,
    /// The single-use authorization code.
    pub code: String,
    /// The PKCE verifier; `BASE64URL(SHA256(verifier))` must equal the
    /// registered challenge.
    pub code_verifier: String,
    /// The redirect URI the code was bound to (must match).
    pub redirect_uri: String,
}

/// `oauth.token` response (ADR-094). The `access_token` is rendered exactly
/// once, at issue.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenReceipt {
    /// The access token; rendered exactly once at issue.
    pub access_token: String,
    /// The token's time-to-live in seconds (default 3600).
    pub expires_in_secs: u64,
    /// The principal the token stands for.
    pub principal_id: String,
    /// The scopes the token carries.
    pub scopes: Vec<String>,
}

/// `oauth.verify` request (ADR-094).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenVerify {
    /// The access token to introspect.
    pub token: String,
}

/// `oauth.verify` response (ADR-094): the token's principal, scopes, and the
/// absolute expiry (an expired or unknown token is a `NOT_FOUND` error, not a
/// false here).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenVerifyResult {
    /// The principal the token stands for.
    pub principal_id: String,
    /// The scopes the token carries.
    pub scopes: Vec<String>,
    /// When the token expires (RFC 3339).
    pub expires_at: String,
}
