//! Document Intelligence domain: 14 operations (DAPI-01..14).
//!
//! Normative source: `docs/UKMA_v0.2.0_Full_Spec.md` §9, §33.
//!
//! Constraints that apply to this crate from day one:
//! - MUST NOT depend on any database SDK or vendor backend crate (ADR-021).
//! - MUST NOT define a second public API registry or error enum (ADR-034, ADR-035).
//! - Capability gaps MUST be reported, never silently degraded (ADR-022, ADR-038,
//!   ADR-073): an image region inside a PDF is an `unparsed` block plus a
//!   diagnostic, and a request for a media capability no provider offers is
//!   `CAPABILITY_UNAVAILABLE` ? never an empty document.

pub mod domain;
pub mod file_source;
pub mod media;
pub mod media_provider;
pub mod parsers;
pub mod service;

pub use domain::{
    ArchitectureDoc, DocSourceSummary, DocumentError, DocumentSource, GenerateArchitectureDoc,
    ListDocSources, MediaFormat, ParsedDocument, RequirementCandidate, Result,
};
pub use file_source::FileDocumentSourcePort;
pub use media::{
    derived_artifact_ref, DerivedArtifactPort, InMemoryDerivedArtifacts, MediaCapability,
    MediaDerivation, MediaProvider, MediaSpec, DEFAULT_MAX_COST_UNITS, MAX_MEDIA_BYTES,
};
pub use media_provider::{media_provider_from_env, CompositeMediaProvider};
pub use service::untrusted_gate::{
    chunk_id, fnv1a_64, gate, path_refused, scan_injection, GateDecision, UntrustedInput,
    UntrustedSource, CHUNK_COUNTER_WIDTH, INJECTION_NEEDLES, MAX_CHUNK_COUNTER,
};
pub use service::{ArchitectureFacts, ArchitectureFactsPort};
