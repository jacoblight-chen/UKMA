//! The C-b federation bridge surface (D6, P4 exit gate) — the server acting
//! as a federation **peer**.
//!
//! `POST /federation/bridge` accepts a wire envelope ([`WireRequest`]), runs
//! the named operation through the **same gateway authorization chain** as
//! every other route (admission identity, scope checks, rate limiting — all
//! upstream of this handler), and answers with a correlated [`WireResponse`].
//! The payload stays opaque end to end: it hex-travels, is decoded to the
//! operation's envelope JSON here, and its bytes are never interpreted as
//! anything but that envelope.
//!
//! Feature gate: this module compiles only with `--features federation-bridge`
//! (`code-intelligence/federation-bridge`). Off by default and never the
//! default path. With the feature but no deployment configuration
//! (`Server::with_federation_bridge` not called), the route is a 404 — the
//! same posture as the WebDAV surface: an unconfigured surface does not exist,
//! it does not answer 501.
//!
//! Protocol rules pinned here (the server-side counterparts of the client's):
//! - a well-formed answer always correlates with the request id;
//! - a `ok:false` answer carries an error code and no data (and vice versa);
//! - an expired deadline is refused **before** the gateway is touched;
//! - the liveness probe convention: a request with op `system.capabilities`
//!   and an **empty** payload is a probe — the surface answers `ok:true`
//!   without touching the gateway (the client's `HttpBridgeTransport::health`
//!   sends exactly this shape);
//! - a corrupt envelope is a named refusal (`MALFORMED_ENVELOPE` /
//!   `MALFORMED_PAYLOAD` / `OPERATION_MISMATCH`), never a guessed operation.

use code_intelligence::federation_bridge::{
    now_ms, wire_deadline_ms, wire_hex_decode, wire_hex_encode, WireRequest, WireResponse,
};
use serde_json::Value;
use ukma_contracts::RequestEnvelope;
use ukma_mcp::Gateway;

use crate::{HttpRequest, HttpResponse};

/// Deployment configuration for the bridge surface.
///
/// `peer_url` / `timeout_ms` describe the **outbound** direction (where this
/// deployment sends its own federation calls — e.g. a connector submitter
/// building an `HttpBridgeTransport`). They are carried here so one deployment
/// config describes both directions; the inbound route needs no configuration
/// beyond the surface being configured at all.
#[derive(Debug, Clone)]
pub struct FederationBridgeConfig {
    /// The outbound peer's base URL, if this deployment also calls out.
    pub peer_url: Option<String>,
    /// The outbound per-call timeout ceiling (ms).
    pub timeout_ms: u64,
}

impl Default for FederationBridgeConfig {
    fn default() -> Self {
        Self {
            peer_url: None,
            timeout_ms: code_intelligence::federation_bridge::DEFAULT_TIMEOUT_MS,
        }
    }
}

/// Build a correlated `ok:false` wire answer (HTTP 200: the bridge protocol
/// carries business outcomes in the envelope, not the status line).
fn wire_error(id: &str, code: &str) -> HttpResponse {
    HttpResponse::json(
        200,
        serde_json::to_string(&WireResponse {
            id: id.to_string(),
            ok: false,
            data: None,
            error_code: Some(code.to_string()),
        })
        .expect("wire response serializes"),
    )
}

/// Serve one bridge request. `identity` is the admission-resolved principal
/// (already authenticated upstream); it is applied to the operation envelope
/// exactly as the REST dispatcher applies it.
pub fn handle_bridge(
    gateway: &Gateway,
    request: &HttpRequest,
    identity: Option<&ukma_security::Principal>,
) -> HttpResponse {
    if !request.method.eq_ignore_ascii_case("POST") {
        return HttpResponse::error(405, "INVALID_SCHEMA", "the bridge is POSTed");
    }
    // An unparseable envelope cannot be correlated: a plain 400, not a wire
    // answer (there is no id to answer *to*).
    let wire: WireRequest = match serde_json::from_str(&request.body) {
        Ok(wire) => wire,
        Err(_) => {
            return HttpResponse::error(
                400,
                "INVALID_SCHEMA",
                "request body is not a federation wire envelope",
            )
        }
    };
    // The deadline is enforced before the gateway is touched: an expired call
    // is a refusal, never a late dispatch.
    if let Some(deadline) = wire.deadline_at.as_deref().and_then(wire_deadline_ms) {
        if !code_intelligence::federation::within_deadline(now_ms(), Some(deadline)) {
            return wire_error(&wire.id, "FEDERATION_DEADLINE_EXPIRED");
        }
    }
    // The liveness probe convention (documented above): the surface answers
    // without touching the gateway.
    if wire.op == "system.capabilities" && wire.payload.is_empty() {
        return HttpResponse::json(
            200,
            serde_json::to_string(&WireResponse {
                id: wire.id,
                ok: true,
                data: Some(wire_hex_encode(b"{}")),
                error_code: None,
            })
            .expect("wire response serializes"),
        );
    }
    // The payload decodes to the operation's envelope JSON — its only
    // interpretation anywhere in this surface.
    let payload_bytes = match decode_payload(&wire.payload) {
        Some(bytes) => bytes,
        None => return wire_error(&wire.id, "MALFORMED_PAYLOAD"),
    };
    let Ok(mut envelope) = serde_json::from_str::<RequestEnvelope<Value>>(&payload_bytes) else {
        return wire_error(&wire.id, "MALFORMED_ENVELOPE");
    };
    // The wire op and the envelope op must name the same operation; a
    // mismatch is a caller fault, never a silent redirect (the REST
    // dispatcher's rule, carried over).
    if envelope.operation != wire.op {
        return wire_error(&wire.id, "OPERATION_MISMATCH");
    }
    if let Some(principal) = identity {
        crate::apply_principal(&mut envelope.context, principal);
    }
    let response = gateway.dispatch(envelope);
    // The gateway outcome travels in the envelope: success bytes hex-encoded
    // (opaque to the bridge), failure as the gateway's own error code.
    match response.status {
        ukma_contracts::ResponseStatus::Ok | ukma_contracts::ResponseStatus::Partial => {
            let body = serde_json::to_string(&response).unwrap_or_default();
            HttpResponse::json(
                200,
                serde_json::to_string(&WireResponse {
                    id: wire.id,
                    ok: true,
                    data: Some(wire_hex_encode(body.as_bytes())),
                    error_code: None,
                })
                .expect("wire response serializes"),
            )
        }
        ukma_contracts::ResponseStatus::Error => wire_error(
            &wire.id,
            response
                .error
                .as_ref()
                .map(|error| error.code.as_str())
                .unwrap_or("INTERNAL"),
        ),
    }
}

/// Decode a wire payload: hex string -> UTF-8 envelope JSON. `None` when the
/// hex is malformed or the bytes are not UTF-8 (a named refusal upstream).
fn decode_payload(hex: &str) -> Option<String> {
    let bytes = wire_hex_decode(hex)?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_config_is_bounded_and_outbound_free() {
        let config = FederationBridgeConfig::default();
        assert_eq!(config.peer_url, None);
        assert!(config.timeout_ms > 0 && config.timeout_ms <= 60_000);
    }

    #[test]
    fn payload_decoding_refuses_bad_hex_and_bad_utf8() {
        // Odd-length hex is malformed.
        assert!(decode_payload("abc").is_none());
        // Valid hex, invalid UTF-8 is malformed.
        assert!(decode_payload("ffefdd").is_none());
        // Valid hex of ASCII round-trips.
        assert_eq!(
            decode_payload(&wire_hex_encode(b"{}")),
            Some("{}".to_string())
        );
    }
}
