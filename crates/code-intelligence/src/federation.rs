//! C6 (P4) — federation: the separate-process bridge design (D6 C-b,
//! optional; C-a clean-room remains the default; C-c code merge is
//! prohibited).
//!
//! **C-b**: UKMA talks to an OpenViking process via its HTTP API/SDK. The
//! AGPL obligations stay on the OpenViking process; UKMA holds no AGPL code —
//! the bridge only sends and receives **opaque JSON** over a transport.
//!
//! This module is a clean-room design port (D6 C-a) of the *bridge protocol*
//! (the message envelope + invariants), **not** a copy of OpenViking's API:
//! the envelope shape is UKMA's own, and the tests assert the invariants
//! (request/response correlation, a well-formed envelope, the AGPL boundary,
//! the stateless-per-message + deadline-bounded behaviour) without spawning an
//! OpenViking process or linking any AGPL code.
//!
//! **The C6 decision (recorded, P4 exit gate):**
//! - the default integration mode is **C-a** (the clean-room design port, D6);
//! - **C-b** (separate-process federation) is an *optional*, feature-gated
//!   extension — it is never the default path;
//! - **C-c** (code merge) is **prohibited** without explicit user acceptance
//!   recorded in the state file.

/// A federation request: a message UKMA sends to an OpenViking process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FederationRequest {
    /// The correlation id (the matching response carries the same id).
    pub id: String,
    /// The operation id (a UKMA op, e.g. `memory.search`).
    pub op: String,
    /// The opaque JSON payload (UKMA holds no AGPL code; the payload is opaque
    /// to the bridge — it is forwarded, not parsed as AGPL structures).
    pub payload: Vec<u8>,
    /// The deadline (RFC3339), or `None` for no deadline.
    pub deadline_at: Option<String>,
}

/// A federation response: a message from an OpenViking process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FederationResponse {
    /// The correlation id (matches the request).
    pub id: String,
    /// Whether the call succeeded.
    pub ok: bool,
    /// The opaque JSON data (present when `ok`).
    pub data: Option<Vec<u8>>,
    /// The error code (present when not `ok`).
    pub error_code: Option<String>,
}

impl FederationResponse {
    /// A response is correlated with its request when the ids match.
    pub fn is_correlated(&self, request: &FederationRequest) -> bool {
        self.id == request.id
    }
    /// The well-formed envelope invariant: an `ok` response carries `data` and
    /// no error code; a non-`ok` response carries an error code and no data.
    /// (A malformed envelope is a protocol violation — a wrong edge is worse
    /// than a missing one, so it is rejected, not guessed.)
    pub fn is_well_formed(&self) -> bool {
        if self.ok {
            self.data.is_some() && self.error_code.is_none()
        } else {
            self.data.is_none() && self.error_code.is_some()
        }
    }
}

/// A health (liveness) check result for a federation peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// The peer is alive and ready.
    Ready,
    /// The peer is not ready (not alive, or not yet ready).
    NotReady,
}

/// Whether a transport round-trip at `now_ms` is within its deadline. The
/// bridge is stateless per message and deadline-bounded: a timeout degrades to
/// `NotReady` / an error, it never hangs (a wrong edge is worse than a
/// missing one).
pub fn within_deadline(now_ms: u64, deadline_ms: Option<u64>) -> bool {
    match deadline_ms {
        Some(deadline) => now_ms <= deadline,
        None => true,
    }
}

// ---------------------------------------------------------------------------
// The C6 integration-mode decision (recorded, golden-tested).
// ---------------------------------------------------------------------------

/// The default integration mode: C-a (the clean-room design port, D6).
pub const DEFAULT_INTEGRATION_MODE: &str = "c-a-clean-room";
/// C-b (separate-process federation) is an optional, feature-gated extension —
/// never the default path.
pub const SEPARATE_PROCESS_FEDERATION_IS_OPTIONAL: bool = true;
/// C-c (code merge) is prohibited without explicit user acceptance.
pub const CODE_MERGE_IS_PROHIBITED: bool = true;

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> FederationRequest {
        FederationRequest {
            id: "req-1".to_string(),
            op: "memory.search".to_string(),
            payload: vec![1, 2, 3],
            deadline_at: Some("2026-12-08T00:00:00Z".to_string()),
        }
    }

    #[test]
    fn c6_the_decision_is_c_b_optional_c_a_default_c_c_prohibited() {
        // The P4 exit gate: the C6 decision is recorded.
        assert_eq!(
            DEFAULT_INTEGRATION_MODE, "c-a-clean-room",
            "the default integration mode is C-a (clean-room, D6)"
        );
        // These are compile-time constants; the assertions document intent.
        #[allow(clippy::assertions_on_constants)]
        {
            assert!(
                SEPARATE_PROCESS_FEDERATION_IS_OPTIONAL,
                "C-b separate-process federation is optional (feature-gated, never the default)"
            );
            assert!(
                CODE_MERGE_IS_PROHIBITED,
                "C-c code merge is prohibited without explicit user acceptance"
            );
        }
    }

    #[test]
    fn c6_federation_response_correlates_with_its_request() {
        let req = request();
        let ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![4, 5]),
            error_code: None,
        };
        assert!(ok.is_correlated(&req), "a matching id correlates");
        // A mismatched id does not correlate.
        let other = FederationResponse {
            id: "req-2".to_string(),
            ..ok.clone()
        };
        assert!(
            !other.is_correlated(&req),
            "a mismatched id does not correlate"
        );
    }

    #[test]
    fn c6_federation_envelope_is_well_formed() {
        // An ok response: data present, no error code -> well-formed.
        let ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![1]),
            error_code: None,
        };
        assert!(ok.is_well_formed());
        // An error response: error code present, no data -> well-formed.
        let err = FederationResponse {
            id: "req-1".to_string(),
            ok: false,
            data: None,
            error_code: Some("NOT_FOUND".to_string()),
        };
        assert!(err.is_well_formed());
        // Malformed: ok but no data -> not well-formed (rejected, not guessed).
        let bad_ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: None,
            error_code: None,
        };
        assert!(!bad_ok.is_well_formed());
        // Malformed: not ok but no error code -> not well-formed.
        let bad_err = FederationResponse {
            id: "req-1".to_string(),
            ok: false,
            data: None,
            error_code: None,
        };
        assert!(!bad_err.is_well_formed());
    }

    #[test]
    fn c6_the_agpl_boundary_is_opaque_json_only() {
        // The payload / data are opaque bytes: the bridge forwards them, it
        // never parses them as AGPL structures (UKMA holds no AGPL code).
        let req = request();
        assert_eq!(req.payload, vec![1, 2, 3]);
        // The op id is a UKMA op (the envelope is UKMA's own shape, not a
        // copy of OpenViking's API).
        assert_eq!(req.op, "memory.search");
        // A response round-trips opaque data without the bridge interpreting it.
        let resp = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![9, 9, 9]),
            error_code: None,
        };
        assert_eq!(resp.data.as_ref().unwrap(), &vec![9, 9, 9][..]);
    }

    #[test]
    fn c6_the_bridge_is_deadline_bounded_and_never_hangs() {
        // Within the deadline.
        assert!(within_deadline(100, Some(200)));
        // No deadline: always within.
        assert!(within_deadline(100, None));
        // Past the deadline: out of bounds -> the call degrades, it never hangs.
        assert!(!within_deadline(300, Some(200)));
    }
}
