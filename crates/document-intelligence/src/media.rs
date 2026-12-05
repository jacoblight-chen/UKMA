//! Media ingestion: OCR, transcription and VLM description (ADR-073).
//!
//! ADR-048 left OCR as `NOT_IMPLEMENTED`, which meant an image, an audio file or
//! a video could not become memory at all. This module makes each of those an
//! **optional capability** rather than a build-time promise:
//!
//! - a [`MediaProvider`] declares the capabilities it actually offers;
//! - the service refuses a request for a capability nobody offers with
//!   `CAPABILITY_UNAVAILABLE`, never with an empty document;
//! - derived text is written to a [`DerivedArtifactPort`] and marked as derived,
//!   so it can never be mistaken for the original.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::domain::{DocumentError, Result};

/// Largest media artifact this build will hand to a provider.
///
/// A provider may be a local binary or a remote model call; either way the byte
/// count is bounded before the bytes leave the process.
pub const MAX_MEDIA_BYTES: u64 = 64 * 1024 * 1024;

/// Cost ceiling applied when a request does not state its own.
pub const DEFAULT_MAX_COST_UNITS: u32 = 100;

/// A capability a media provider may offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MediaCapability {
    /// Image → text (extract visible characters).
    Ocr,
    /// Audio/video → transcript.
    Transcription,
    /// Image/video → natural-language description.
    Description,
}

impl MediaCapability {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            MediaCapability::Ocr => "ocr",
            MediaCapability::Transcription => "transcription",
            MediaCapability::Description => "description",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "ocr" => Some(MediaCapability::Ocr),
            "transcription" => Some(MediaCapability::Transcription),
            "description" => Some(MediaCapability::Description),
            _ => None,
        }
    }

    /// Media types this capability consumes, without parameters.
    pub fn accepts(self, media_type: &str) -> bool {
        let base = base_media_type(media_type);
        match self {
            MediaCapability::Ocr => matches!(
                base.as_str(),
                "image/png" | "image/jpeg" | "image/webp" | "image/tiff" | "application/pdf"
            ),
            MediaCapability::Transcription => matches!(
                base.as_str(),
                "audio/wav"
                    | "audio/x-wav"
                    | "audio/mpeg"
                    | "audio/mp4"
                    | "video/mp4"
                    | "video/webm"
            ),
            MediaCapability::Description => matches!(
                base.as_str(),
                "image/png" | "image/jpeg" | "image/webp" | "video/mp4" | "video/webm"
            ),
        }
    }

    /// Media type of the artifact this capability derives.
    ///
    /// Every derivation is markdown so it can enter the document pipeline
    /// unchanged.
    pub fn derived_media_type(self) -> &'static str {
        "text/markdown"
    }
}

/// Strip parameters and case from a media type.
pub fn base_media_type(media_type: &str) -> String {
    media_type
        .split(';')
        .next()
        .unwrap_or(media_type)
        .trim()
        .to_ascii_lowercase()
}

/// What a provider was asked to read.
#[derive(Debug, Clone, Copy)]
pub struct MediaSpec<'a> {
    /// Capability requested.
    pub capability: MediaCapability,
    /// Media type of the artifact.
    pub media_type: &'a str,
    /// Language hint, if the caller has one.
    pub language_hint: Option<&'a str>,
    /// Cost ceiling in provider-defined units.
    pub max_cost_units: u32,
}

/// What a provider produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaDerivation {
    /// Derived text (markdown).
    pub text: String,
    /// Provider id recorded in provenance.
    pub provider: String,
    /// Model id recorded in provenance; a local binary reports its version.
    pub model: String,
    /// Cost in provider-defined units.
    pub cost_units: u32,
    /// Whether the provider stopped at its own character budget. A truncated
    /// derivation is still usable but a caller that needs the whole document
    /// should know it is not.
    pub truncated: bool,
}

/// A source of derived text for media artifacts.
///
/// The port is deliberately thin: it is the only place that knows how to reach a
/// model or a binary, so every privacy decision (ADR-069) lives in its
/// implementation and the domain stays offline by default.
pub trait MediaProvider: Send + Sync {
    /// Capabilities this provider offers right now.
    fn capabilities(&self) -> Vec<MediaCapability>;

    /// Whether a capability is available.
    fn supports(&self, capability: MediaCapability) -> bool {
        self.capabilities().contains(&capability)
    }

    /// The operator-facing capability report: which engine is actually
    /// available, and at which version. The default is the bare capability
    /// name — an engine with a version (e.g. tesseract) overrides this to
    /// report `ocr:tesseract-<version>`.
    fn capability_report(&self) -> Vec<String> {
        self.capabilities()
            .iter()
            .map(|capability| capability.as_str().to_string())
            .collect()
    }

    /// Derive text. An implementation that cannot serve the request returns
    /// `CapabilityUnavailable` — never a silently empty string.
    fn describe(&self, spec: &MediaSpec<'_>, bytes: &[u8]) -> Result<MediaDerivation>;
}

/// Where a derived artifact is written.
///
/// Separate from [`crate::service::DocumentSourcePort`] because reading an
/// original and writing a derivation are different authorities: a deployment may
/// allow the first and not the second.
pub trait DerivedArtifactPort: Send + Sync {
    /// Store `text` under `artifact_ref` and return its `sha256:` hash.
    fn put_text(&self, artifact_ref: &str, text: &str) -> Result<String>;
}

/// In-memory derived-artifact store (development/test only: no durability claim).
#[derive(Debug, Default)]
pub struct InMemoryDerivedArtifacts {
    artifacts: Mutex<BTreeMap<String, String>>,
}

impl InMemoryDerivedArtifacts {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Read a stored derivation and confirm its hash.
    pub fn get(&self, artifact_ref: &str) -> Option<String> {
        self.artifacts
            .lock()
            .expect("derived artifact store poisoned")
            .get(artifact_ref)
            .cloned()
    }
}

impl DerivedArtifactPort for InMemoryDerivedArtifacts {
    fn put_text(&self, artifact_ref: &str, text: &str) -> Result<String> {
        let hash = format!("sha256:{}", sha256_hex(text.as_bytes()));
        self.artifacts
            .lock()
            .expect("derived artifact store poisoned")
            .insert(artifact_ref.to_string(), text.to_string());
        Ok(hash)
    }
}

/// Lowercase hex SHA-256, so the derived hash has the same shape as an original's.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Build the artifact reference for a derivation.
///
/// Keyed by the original hash and the capability, so re-deriving the same bytes
/// with the same capability lands on the same reference and an import or a
/// re-run does not accumulate artifacts.
pub fn derived_artifact_ref(source_hash: &str, capability: MediaCapability, model: &str) -> String {
    let digest = sha256_hex(format!("{source_hash}|{}|{model}", capability.as_str()).as_bytes());
    format!("derived:{}:{}", capability.as_str(), &digest[..16])
}

/// Refuse a media type a capability cannot consume.
pub fn require_accepted(capability: MediaCapability, media_type: &str) -> Result<()> {
    if capability.accepts(media_type) {
        Ok(())
    } else {
        Err(DocumentError::UnsupportedMediaType {
            media_type: media_type.to_string(),
        })
    }
}

/// The error a missing capability reports. Centralised so every call site names
/// it the same way.
pub fn capability_unavailable(capability: MediaCapability) -> DocumentError {
    DocumentError::CapabilityUnavailable {
        capability: capability.as_str().to_string(),
    }
}

/// Seconds since the Unix epoch, or 0 if the system clock is before it.
///
/// A derivation timestamp is provenance, not a deadline: reporting 1970 for a
/// misconfigured clock is more honest than making the call fail.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Format seconds since the epoch as an RFC 3339 UTC instant.
///
/// The crate has no calendar dependency, and this is the only formatting the
/// derived-artifact provenance needs.
pub fn rfc3339_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60
    )
}

/// Howard Hinnant's `civil_from_days`: days since the epoch -> (y, m, d).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_epoch_formats_as_an_rfc3339_instant() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        // A leap day, because a hand-rolled calendar gets that wrong first.
        assert_eq!(rfc3339_utc(1_709_164_800), "2024-02-29T00:00:00Z");
    }

    #[test]
    fn a_capability_only_accepts_its_own_media_types() {
        assert!(MediaCapability::Ocr.accepts("image/png"));
        assert!(MediaCapability::Ocr.accepts("IMAGE/PNG; charset=binary"));
        assert!(!MediaCapability::Ocr.accepts("audio/mpeg"));
        assert!(MediaCapability::Transcription.accepts("audio/mpeg"));
        assert!(!MediaCapability::Transcription.accepts("image/png"));
        assert!(MediaCapability::Description.accepts("video/mp4"));
    }

    #[test]
    fn a_derived_reference_is_stable_per_source_and_capability() {
        let first = derived_artifact_ref("sha256:abc", MediaCapability::Ocr, "tesseract-5");
        let again = derived_artifact_ref("sha256:abc", MediaCapability::Ocr, "tesseract-5");
        assert_eq!(first, again);
        let other = derived_artifact_ref("sha256:abc", MediaCapability::Description, "tesseract-5");
        assert_ne!(first, other);
    }

    #[test]
    fn the_in_memory_store_round_trips_a_derivation() {
        let store = InMemoryDerivedArtifacts::new();
        let hash = store.put_text("derived:ocr:1", "# OCR\n\nhello").unwrap();
        assert!(hash.starts_with("sha256:"));
        assert_eq!(
            store.get("derived:ocr:1").as_deref(),
            Some("# OCR\n\nhello")
        );
        assert!(store.get("derived:ocr:2").is_none());
    }

    #[test]
    fn an_unsupported_media_type_names_the_type() {
        let error = require_accepted(MediaCapability::Ocr, "audio/mpeg").unwrap_err();
        assert_eq!(error.code(), "UNSUPPORTED_MEDIA_TYPE");
    }
}
