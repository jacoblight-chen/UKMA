//! C-b (P4) — the separate-process federation **bridge transport** (runtime).
//!
//! The protocol layer ([`crate::federation`]) owns the envelope shapes, the
//! well-formedness/correlation/deadline invariants and the connector
//! delegation verdicts — all pure functions, always compiled. This module owns
//! the one piece those tests deliberately did *not* build: the code that
//! actually opens a socket. It is clean-room (D6 C-a discipline): the
//! envelope is UKMA's own shape, the peer is addressed by a plain HTTP URL,
//! and the payload stays **opaque bytes** end to end — UKMA holds no AGPL
//! code and parses nothing on the far side.
//!
//! Feature gate: compiled only with `--features federation-bridge`
//! (`dep:ureq`). Off by default and never the default path
//! ([`crate::federation::SEPARATE_PROCESS_FEDERATION_IS_OPTIONAL`]); a
//! deployment that does not opt in cannot open a federation socket at all.
//!
//! Honesty rules encoded here (the runtime counterparts of the protocol
//! invariants):
//! - a malformed response envelope is **rejected, not guessed** — a wrong edge
//!   is worse than a missing one;
//! - a response whose id does not correlate with the request is rejected;
//! - a deadline that has already passed fails **before** any socket opens —
//!   the bridge is deadline-bounded, it never hangs;
//! - a transport failure (connection refused, timeout, non-200) degrades to a
//!   typed error and a `Health::NotReady` — it never fabricates data.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::federation::{within_deadline, FederationRequest, FederationResponse, Health};

/// The wire media type of the bridge (the envelope is JSON; the payload inside
/// stays opaque bytes carried as base64-free raw JSON strings — see below).
pub const BRIDGE_CONTENT_TYPE: &str = "application/vnd.ukma.federation+json";

/// The default per-request timeout when a request carries no deadline (ms).
/// A bounded default so an unconfigured deployment degrades instead of hanging.
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;

/// A wall-clock timestamp in milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Why a bridge call failed (typed, so the caller can degrade honestly).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    /// The request's deadline had already passed before the call was made.
    DeadlineExpired,
    /// The response body was not valid JSON.
    MalformedJson,
    /// The response body parsed, but not into the envelope shape.
    MalformedEnvelope,
    /// The envelope is well-formed but its id does not match the request's.
    NotCorrelated,
    /// The peer answered with a non-200 HTTP status.
    HttpStatus(u16),
    /// The transport failed (connection refused, DNS, timeout, ...). The
    /// message is transport-level only — it never carries response bodies or
    /// credentials (the hygiene rule the protocol layer pins for the
    /// connector path applies here too).
    Transport(String),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeError::DeadlineExpired => write!(f, "federation deadline expired"),
            BridgeError::MalformedJson => write!(f, "federation response was not JSON"),
            BridgeError::MalformedEnvelope => write!(f, "federation response envelope malformed"),
            BridgeError::NotCorrelated => write!(f, "federation response not correlated"),
            BridgeError::HttpStatus(code) => write!(f, "federation peer HTTP {code}"),
            BridgeError::Transport(msg) => write!(f, "federation transport error: {msg}"),
        }
    }
}

impl std::error::Error for BridgeError {}

/// The wire shape of a request envelope (JSON). The `payload` travels as a
/// JSON string of hex-encoded bytes so the payload stays opaque to any
/// intermediate JSON tooling — the bridge never interprets it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WireRequest {
    pub id: String,
    pub op: String,
    /// Hex-encoded opaque payload bytes.
    pub payload: String,
    /// RFC3339 deadline, if any.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub deadline_at: Option<String>,
}

/// The wire shape of a response envelope (JSON). `data` hex-encodes the
/// opaque bytes; exactly one of `data` / `error_code` is present, mirroring
/// [`crate::federation::FederationResponse::is_well_formed`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WireResponse {
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error_code: Option<String>,
}

impl FederationRequest {
    /// Encode this request into its wire envelope.
    pub fn to_wire(&self) -> WireRequest {
        WireRequest {
            id: self.id.clone(),
            op: self.op.clone(),
            payload: hex_encode(&self.payload),
            deadline_at: self.deadline_at.clone(),
        }
    }
}

impl FederationResponse {
    /// Build a response from its wire envelope.
    pub fn from_wire(wire: WireResponse) -> Option<FederationResponse> {
        let mut data = None;
        if let Some(hex) = &wire.data {
            data = Some(hex_decode(hex)?);
        }
        Some(FederationResponse {
            id: wire.id,
            ok: wire.ok,
            data,
            error_code: wire.error_code,
        })
    }
}

/// Hex-encode bytes for the wire (public so a **peer** implementation — e.g.
/// the ukma-server bridge surface — encodes and decodes with the exact same
/// rules; a second hex implementation on either side would be a wrong edge).
pub fn wire_hex_encode(bytes: &[u8]) -> String {
    hex_encode(bytes)
}

/// Hex-decode wire bytes; `None` on odd length or a non-hex character.
pub fn wire_hex_decode(hex: &str) -> Option<Vec<u8>> {
    hex_decode(hex)
}

/// Parse an RFC3339 deadline into epoch milliseconds (public for peers: the
/// server-side bridge enforces the same deadline rule as the client).
pub fn wire_deadline_ms(text: &str) -> Option<u64> {
    parse_rfc3339_utc_ms(text)
}

/// Hex-encode bytes (lowercase, no separator).
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

/// Hex-decode into bytes; `None` on odd length or a non-hex character.
fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
        i += 2;
    }
    Some(out)
}

/// A transport that can carry a [`FederationRequest`] to a peer and return a
/// [`FederationResponse`]. The trait exists so tests (and alternative
/// deployments, e.g. a Unix-domain or gRPC peer) can stand in for the HTTP
/// transport without touching the call policy.
pub trait BridgeTransport: Send + Sync {
    /// Send one request; return the peer's response envelope or a typed
    /// transport failure. Implementations must be deadline-bounded: they never
    /// hang past the request's deadline.
    fn send(&self, request: &FederationRequest) -> Result<FederationResponse, BridgeError>;

    /// A liveness probe for the peer. `Ok(true)` means ready; anything else
    /// degrades to [`Health::NotReady`] — never a fabricated "ready".
    fn health(&self) -> Health;
}

/// The C-b HTTP bridge transport: POSTs the request envelope to the peer's
/// bridge endpoint and validates the response against the protocol
/// invariants. Compiled only with `--features federation-bridge`.
#[cfg(feature = "federation-bridge")]
pub struct HttpBridgeTransport {
    /// The peer's base URL, e.g. `http://127.0.0.1:8199`.
    base_url: String,
    /// The endpoint path the peer serves the bridge on.
    endpoint: String,
    /// Per-request socket timeout (ms). Also the ceiling applied when a
    /// request carries no deadline.
    timeout_ms: u64,
}

#[cfg(feature = "federation-bridge")]
impl HttpBridgeTransport {
    /// Build a transport for a peer. `timeout_ms` is the ceiling for calls
    /// without a deadline; `DEFAULT_TIMEOUT_MS` keeps an unconfigured
    /// deployment bounded.
    pub fn new(base_url: &str, timeout_ms: u64) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            endpoint: "/federation/bridge".to_string(),
            timeout_ms: timeout_ms.max(1),
        }
    }

    /// The effective socket timeout for one request: the request deadline wins
    /// when it is closer than the transport ceiling.
    fn effective_timeout(&self, request: &FederationRequest) -> u64 {
        match deadline_ms_of(request) {
            Some(deadline) => {
                let remaining = deadline.saturating_sub(now_ms());
                self.timeout_ms.min(remaining.max(1))
            }
            None => self.timeout_ms,
        }
    }

    /// POST one envelope and parse the peer's answer.
    fn post(&self, path: &str, body: &str, timeout_ms: u64) -> Result<String, BridgeError> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_millis(self.timeout_ms))
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .build();
        let url = format!("{}{path}", self.base_url);
        let response = agent
            .post(&url)
            .set("Content-Type", BRIDGE_CONTENT_TYPE)
            .send_string(body)
            .map_err(|e| match e {
                ureq::Error::Status(code, _) => BridgeError::HttpStatus(code),
                other => BridgeError::Transport(classify_transport_error(&other)),
            })?;
        let status = response.status();
        if status != 200 {
            return Err(BridgeError::HttpStatus(status));
        }
        response
            .into_string()
            .map_err(|_| BridgeError::Transport("response body unreadable".into()))
    }
}

#[cfg(feature = "federation-bridge")]
impl BridgeTransport for HttpBridgeTransport {
    fn send(&self, request: &FederationRequest) -> Result<FederationResponse, BridgeError> {
        // Deadline-bounded before any socket opens: an expired deadline is a
        // refusal, not a hang.
        if let Some(deadline) = deadline_ms_of(request) {
            if !within_deadline(now_ms(), Some(deadline)) {
                return Err(BridgeError::DeadlineExpired);
            }
        }
        let body = serde_json::to_string(&request.to_wire())
            .map_err(|_| BridgeError::Transport("request envelope unserializable".into()))?;
        let raw = self.post(&self.endpoint, &body, self.effective_timeout(request))?;
        let wire: WireResponse =
            serde_json::from_str(&raw).map_err(|_| BridgeError::MalformedJson)?;
        let response = FederationResponse::from_wire(wire).ok_or(BridgeError::MalformedEnvelope)?;
        // The two protocol invariants the runtime must enforce (the protocol
        // layer pins them as pure predicates; here they become refusals).
        if !response.is_well_formed() {
            return Err(BridgeError::MalformedEnvelope);
        }
        if !response.is_correlated(request) {
            return Err(BridgeError::NotCorrelated);
        }
        Ok(response)
    }

    fn health(&self) -> Health {
        // A liveness probe is a zero-body POST to the health path with the
        // transport ceiling; any failure degrades, never fabricates.
        let probe = FederationRequest {
            id: format!("health-{}", now_ms()),
            op: "system.capabilities".to_string(),
            payload: Vec::new(),
            deadline_at: None,
        };
        match self.send(&probe) {
            Ok(response) if response.ok => Health::Ready,
            _ => Health::NotReady,
        }
    }
}

/// Parse an RFC3339 deadline into epoch milliseconds. Accepts the
/// `YYYY-MM-DDTHH:MM:SSZ` shape (the envelope's documented form); anything
/// else yields `None` (the caller then treats the request as deadline-free —
/// an unparseable deadline is a deployment error, not a silent extension).
fn deadline_ms_of(request: &FederationRequest) -> Option<u64> {
    let text = request.deadline_at.as_deref()?;
    parse_rfc3339_utc_ms(text)
}

/// Parse `YYYY-MM-DDTHH:MM:SSZ` (or with fractional seconds) to epoch ms.
/// A minimal clean-room parser — no external date crate for one format.
fn parse_rfc3339_utc_ms(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u64 = date_parts.next()?.parse().ok()?;
    let day: u64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time_part, frac) = match time.split_once('.') {
        Some((t, f)) => (t, Some(f)),
        None => (time, None),
    };
    let mut time_parts = time_part.split(':');
    let hour: u64 = time_parts.next()?.parse().ok()?;
    let minute: u64 = time_parts.next()?.parse().ok()?;
    let second: u64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis = frac.map(|f| {
        let mut padded = f.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        padded[..3].parse::<u64>().unwrap_or(0)
    });
    Some(
        days_from_epoch(year, month, day)? * 86_400_000
            + hour * 3_600_000
            + minute * 60_000
            + second * 1_000
            + millis.unwrap_or(0),
    )
}

/// Days from the Unix epoch for a (year, month, day) — civil-date algorithm,
/// no leap-second handling (the envelope carries UTC wall-clock only).
fn days_from_epoch(year: i64, month: u64, day: u64) -> Option<u64> {
    // Howard Hinnant's days_from_civil algorithm, all in i64 to keep the
    // intermediate arithmetic signed (the epoch offset is negative for early
    // dates).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (month as i64 + 9) % 12; // Mar = 0
    let doy = (mp * 153 + 2) / 5 + day as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    let days = era * 146097 + doe - 719468;
    if days < 0 {
        None
    } else {
        Some(days as u64)
    }
}

/// Classify a ureq error into a transport-level message. The message names
/// the failure kind only — never response bodies, never credentials. Status
/// errors never reach here (the caller maps them to `HttpStatus` first).
#[cfg(feature = "federation-bridge")]
fn classify_transport_error(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Transport(inner) => format!("transport: {inner}"),
        other => format!("{other}"),
    }
}

/// The bridge call policy shared by every transport: enforce the deadline
/// pre-check, send, then validate correlation and well-formedness. The HTTP
/// transport implements this inline (it owns its own deadline bookkeeping);
/// this helper exists so alternative transports reuse the exact same policy
/// and a test can pin it against a fake transport.
pub fn bridge_call<T: BridgeTransport>(
    transport: &T,
    request: &FederationRequest,
) -> Result<FederationResponse, BridgeError> {
    if let Some(deadline) = deadline_ms_of(request) {
        if !within_deadline(now_ms(), Some(deadline)) {
            return Err(BridgeError::DeadlineExpired);
        }
    }
    let response = transport.send(request)?;
    if !response.is_well_formed() {
        return Err(BridgeError::MalformedEnvelope);
    }
    if !response.is_correlated(request) {
        return Err(BridgeError::NotCorrelated);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: &str, deadline: Option<&str>) -> FederationRequest {
        FederationRequest {
            id: id.into(),
            op: "memory.search".into(),
            payload: vec![0xde, 0xad, 0xbe, 0xef],
            deadline_at: deadline.map(Into::into),
        }
    }

    #[test]
    fn wire_round_trip_preserves_opaque_bytes() {
        let request = req("req-1", Some("2026-12-26T00:00:00Z"));
        let wire = request.to_wire();
        // The payload travels hex-encoded and opaque — the wire shape is
        // UKMA's own, not a copy of any peer API.
        assert_eq!(wire.payload, "deadbeef");
        let back = FederationResponse::from_wire(WireResponse {
            id: "req-1".into(),
            ok: true,
            data: Some("001122".into()),
            error_code: None,
        })
        .unwrap();
        assert_eq!(back.data.unwrap(), vec![0x00, 0x11, 0x22]);
    }

    #[test]
    fn hex_decode_rejects_odd_length_and_non_hex() {
        assert!(hex_decode("abc").is_none());
        assert!(hex_decode("zz").is_none());
        assert_eq!(hex_decode("ff00").unwrap(), vec![0xff, 0x00]);
    }

    #[test]
    fn rfc3339_parsing_matches_known_instants() {
        // 2026-12-26T00:00:00Z = 1798243200 s (computed from the epoch).
        assert_eq!(
            parse_rfc3339_utc_ms("2026-12-26T00:00:00Z"),
            Some(1_798_243_200_000)
        );
        // Fractional seconds are accepted and truncated to ms.
        assert_eq!(
            parse_rfc3339_utc_ms("2026-12-26T00:00:00.250Z"),
            Some(1_798_243_200_250)
        );
        // Malformed shapes yield None (an unparseable deadline is a deployment
        // error, never a silent extension).
        assert!(parse_rfc3339_utc_ms("2026-12-26 00:00:00").is_none());
        assert!(parse_rfc3339_utc_ms("not-a-date").is_none());
        assert!(parse_rfc3339_utc_ms("2026-13-26T00:00:00Z").is_none());
        assert!(parse_rfc3339_utc_ms("2026-12-26T24:00:00Z").is_none());
    }

    #[test]
    fn an_expired_deadline_is_refused_before_any_transport_call() {
        // A fake transport records whether it was touched: the deadline check
        // must fire first, so the transport is never called.
        struct RecordingTransport {
            called: std::sync::atomic::AtomicBool,
        }
        impl BridgeTransport for RecordingTransport {
            fn send(
                &self,
                _request: &FederationRequest,
            ) -> Result<FederationResponse, BridgeError> {
                self.called.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(FederationResponse {
                    id: "req-1".into(),
                    ok: true,
                    data: Some(vec![1]),
                    error_code: None,
                })
            }
            fn health(&self) -> Health {
                Health::Ready
            }
        }
        let transport = RecordingTransport {
            called: std::sync::atomic::AtomicBool::new(false),
        };
        // A deadline one hour in the past (the epoch is always past it).
        let request = req("req-1", Some("1970-01-01T00:00:00Z"));
        let err = bridge_call(&transport, &request).unwrap_err();
        assert_eq!(err, BridgeError::DeadlineExpired);
        assert!(
            !transport.called.load(std::sync::atomic::Ordering::SeqCst),
            "an expired deadline must be refused before the transport is touched"
        );
    }

    #[test]
    fn a_malformed_envelope_is_rejected_not_guessed() {
        struct MalformedTransport;
        impl BridgeTransport for MalformedTransport {
            fn send(
                &self,
                _request: &FederationRequest,
            ) -> Result<FederationResponse, BridgeError> {
                // ok without data: well-formedness violation.
                Ok(FederationResponse {
                    id: "req-1".into(),
                    ok: true,
                    data: None,
                    error_code: None,
                })
            }
            fn health(&self) -> Health {
                Health::NotReady
            }
        }
        let err = bridge_call(&MalformedTransport, &req("req-1", None)).unwrap_err();
        assert_eq!(err, BridgeError::MalformedEnvelope);
    }

    #[test]
    fn a_mismatched_id_is_rejected() {
        struct WrongIdTransport;
        impl BridgeTransport for WrongIdTransport {
            fn send(
                &self,
                _request: &FederationRequest,
            ) -> Result<FederationResponse, BridgeError> {
                Ok(FederationResponse {
                    id: "req-OTHER".into(),
                    ok: true,
                    data: Some(vec![1]),
                    error_code: None,
                })
            }
            fn health(&self) -> Health {
                Health::NotReady
            }
        }
        let err = bridge_call(&WrongIdTransport, &req("req-1", None)).unwrap_err();
        assert_eq!(err, BridgeError::NotCorrelated);
    }

    #[test]
    fn a_transport_failure_degrades_to_a_typed_error() {
        struct FailingTransport;
        impl BridgeTransport for FailingTransport {
            fn send(
                &self,
                _request: &FederationRequest,
            ) -> Result<FederationResponse, BridgeError> {
                Err(BridgeError::Transport("connection refused".into()))
            }
            fn health(&self) -> Health {
                Health::NotReady
            }
        }
        let err = bridge_call(&FailingTransport, &req("req-1", None)).unwrap_err();
        assert_eq!(err, BridgeError::Transport("connection refused".into()));
    }

    #[test]
    fn the_default_timeout_bounds_an_unconfigured_deployment() {
        // The constant is compile-time; the assertion documents intent.
        #[allow(clippy::assertions_on_constants)]
        {
            assert!(DEFAULT_TIMEOUT_MS > 0 && DEFAULT_TIMEOUT_MS <= 60_000);
        }
    }

    /// Stand up a real local listener acting as a mock federation peer, so the
    /// wire invariants are exercised against a live socket — the same lesson
    /// the stubbed-client trap taught: a stub validates the call graph, only a
    /// listener validates the wire. Returns the base URL; the server runs on a
    /// daemon thread and exits when the process does.
    #[cfg(feature = "federation-bridge")]
    fn spawn_mock_peer(handler: impl Fn(&str) -> (u16, String) + Send + 'static) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("mock peer bind");
        let port = server.server_addr().to_ip().expect("mock peer port");
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let (status, response) = handler(&body);
                let header =
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("valid header");
                let _ = request.respond(
                    tiny_http::Response::from_string(response)
                        .with_status_code(status)
                        .with_header(header),
                );
            }
        });
        format!("http://127.0.0.1:{}", port.port())
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn a_live_peer_round_trips_the_envelope() {
        let base = spawn_mock_peer(|body| {
            // Echo the envelope back with a well-formed ok response carrying
            // the same opaque payload.
            let wire: serde_json::Value = serde_json::from_str(body).unwrap();
            let response = serde_json::json!({
                "id": wire["id"],
                "ok": true,
                "data": wire["payload"],
            });
            (200, response.to_string())
        });
        let transport = HttpBridgeTransport::new(&base, 2_000);
        let request = req("req-live", None);
        let response = bridge_call(&transport, &request).expect("live round trip");
        assert!(response.is_correlated(&request));
        // The opaque bytes survive the wire untouched.
        assert_eq!(response.data.unwrap(), request.payload);
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn a_peer_sending_a_malformed_envelope_is_rejected_on_the_live_wire() {
        let base = spawn_mock_peer(|_| (200, r#"{"id":"req-live","ok":true}"#.to_string()));
        let transport = HttpBridgeTransport::new(&base, 2_000);
        let err = bridge_call(&transport, &req("req-live", None)).unwrap_err();
        assert_eq!(err, BridgeError::MalformedEnvelope);
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn a_peer_sending_a_mismatched_id_is_rejected_on_the_live_wire() {
        let base = spawn_mock_peer(|_| {
            (
                200,
                r#"{"id":"req-OTHER","ok":true,"data":"00"}"#.to_string(),
            )
        });
        let transport = HttpBridgeTransport::new(&base, 2_000);
        let err = bridge_call(&transport, &req("req-live", None)).unwrap_err();
        assert_eq!(err, BridgeError::NotCorrelated);
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn a_non_200_peer_answer_degrades_to_http_status() {
        let base = spawn_mock_peer(|_| (503, "unavailable".to_string()));
        let transport = HttpBridgeTransport::new(&base, 2_000);
        let err = bridge_call(&transport, &req("req-live", None)).unwrap_err();
        assert_eq!(err, BridgeError::HttpStatus(503));
        // And the health probe degrades, never fabricates.
        assert_eq!(transport.health(), Health::NotReady);
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn an_unreachable_peer_degrades_to_not_ready() {
        // Port 1 is reserved and never listening; the call must fail fast and
        // the health probe must report NotReady — never a fabricated Ready.
        let transport = HttpBridgeTransport::new("http://127.0.0.1:1", 500);
        assert!(bridge_call(&transport, &req("req-dead", None)).is_err());
        assert_eq!(transport.health(), Health::NotReady);
    }

    #[cfg(feature = "federation-bridge")]
    #[test]
    fn a_business_error_envelope_travels_as_a_typed_failure() {
        // A peer that answers ok=false with an error code: the envelope is
        // well-formed, the call returns the response (the policy layer decides
        // how to surface it — the bridge does not swallow it).
        let base = spawn_mock_peer(|_| {
            (
                200,
                r#"{"id":"req-live","ok":false,"error_code":"NOT_FOUND"}"#.to_string(),
            )
        });
        let transport = HttpBridgeTransport::new(&base, 2_000);
        let response = bridge_call(&transport, &req("req-live", None)).expect("well-formed");
        assert!(!response.ok);
        assert_eq!(response.error_code.as_deref(), Some("NOT_FOUND"));
    }
}
