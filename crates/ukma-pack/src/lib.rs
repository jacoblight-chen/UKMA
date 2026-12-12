//! Portable pack container (ADR-070): manifest, digests, resumable import.
//!
//! A pack carries the canonical state of one scope so it can be moved between
//! deployments or restored after loss. Three rules shape the design:
//!
//! - **Verify before write.** A damaged or unsupported pack is refused before
//!   any state is mutated, so an import never leaves a half-applied scope.
//! - **Resumable.** An import that stops mid-pack reports the last entry it
//!   applied; re-running with that cursor continues instead of repeating.
//! - **Deterministic.** The same state produces the same bytes and the same
//!   digest, so a digest comparison is a real equality check.

pub mod digest;
pub mod format;
pub mod state;
pub mod store;

use std::collections::BTreeMap;

pub use digest::{canonical_json, hex_decode, hex_encode, sha256_hex, value_digest};
pub use format::{
    EncryptionDescriptor, PackDocument, PackEntry, PackKind, PackManifest, PackSummary,
};
pub use state::{apply_entries, entries_of, group, group_mut, group_names, CANONICAL_GROUPS};
pub use store::{export, open_entries, ExportRequest, PackStore};

/// Contract version this build writes.
pub const SPEC_VERSION: &str = "1.0.0";

/// Major version this build can read. A different major is refused.
pub const SUPPORTED_MAJOR: u32 = 1;

/// Result alias for pack work.
pub type Result<T> = std::result::Result<T, PackError>;

/// Why a pack operation failed. Every variant maps to a registered error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackError {
    /// The pack's contract version is not readable by this build.
    FormatUnsupported(String),
    /// A digest, count or sealed payload does not match.
    IntegrityFailed(String),
    /// An encrypted pack was presented without a usable key.
    KeyRequired(String),
    /// The request itself is wrong (unknown group, unknown conflict policy).
    InvalidArgument(String),
}

impl PackError {
    /// The registered error code for this failure.
    pub fn code(&self) -> &'static str {
        match self {
            Self::FormatUnsupported(_) => "PACK_FORMAT_UNSUPPORTED",
            Self::IntegrityFailed(_) => "PACK_INTEGRITY_FAILED",
            Self::KeyRequired(_) => "ENCRYPTION_UNAVAILABLE",
            Self::InvalidArgument(_) => "INVALID_ARGUMENT",
        }
    }

    /// Safe message for the wire.
    pub fn message(&self) -> String {
        match self {
            Self::FormatUnsupported(reason)
            | Self::IntegrityFailed(reason)
            | Self::KeyRequired(reason)
            | Self::InvalidArgument(reason) => reason.clone(),
        }
    }
}

impl std::fmt::Display for PackError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for PackError {}

/// What to do when an incoming record already exists in the target scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Keep the existing record.
    Skip,
    /// Replace the existing record with the pack's.
    Overwrite,
    /// Import the pack's record under a new id.
    Rename,
}

impl ConflictPolicy {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Overwrite => "overwrite",
            Self::Rename => "rename",
        }
    }

    /// Parse a wire token.
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "skip" => Ok(Self::Skip),
            "overwrite" => Ok(Self::Overwrite),
            "rename" => Ok(Self::Rename),
            other => Err(PackError::InvalidArgument(format!(
                "unknown conflict policy `{other}`"
            ))),
        }
    }
}

/// Outcome of applying a pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Records written (new or overwritten).
    pub applied: usize,
    /// Records kept because the target already had them.
    pub skipped: usize,
    /// Records replaced in place.
    pub overwritten: usize,
    /// Records imported under a new id.
    pub renamed: usize,
    /// The last entry that was applied, for a resume.
    pub cursor: Option<String>,
    /// Entries left unapplied because the run stopped early.
    pub remaining: usize,
    /// Old id to new id for every renamed record.
    pub renames: BTreeMap<String, String>,
}

/// Where an import writes. The caller supplies the target's existing ids, so
/// the pack crate never assumes a storage shape of its own.
pub trait PackSink {
    /// Whether the target already holds `group`/`id`.
    fn contains(&self, group: &str, id: &str) -> bool;

    /// Write one record, replacing any existing record with the same id.
    fn put(&mut self, group: &str, id: &str, value: serde_json::Value);
}

/// Groups that hold exactly one record, so "already exists" is always true and
/// a `rename` has no meaning.
fn is_single_instance(group: &str) -> bool {
    matches!(group, "privacy" | "privacy_enabled" | "meta")
}

/// Apply a verified entry list to a sink.
///
/// `resume_after` is the cursor a previous run reported. Entries are visited in
/// pack order, so a resume never re-applies an entry that already landed.
pub fn import_into(
    entries: &[PackEntry],
    sink: &mut dyn PackSink,
    policy: ConflictPolicy,
    resume_after: Option<&str>,
    pack_id: &str,
) -> ImportReport {
    let mut report = ImportReport::default();
    // A resume cursor names the last entry that already landed, so the run
    // restarts at the entry after it.
    let start = match resume_after {
        None => 0usize,
        Some(cursor) => entries
            .iter()
            .position(|entry| entry.cursor() == cursor)
            .map(|index| index + 1)
            .unwrap_or(0),
    };
    for entry in &entries[start..] {
        let single = is_single_instance(&entry.group);
        // A single-instance record is always present in the target: an untouched
        // scope still has a sequence number and a privacy flag.
        let exists = single || sink.contains(&entry.group, &entry.id);
        if !exists {
            sink.put(&entry.group, &entry.id, entry.value.clone());
            report.applied += 1;
        } else {
            match policy {
                ConflictPolicy::Skip => report.skipped += 1,
                ConflictPolicy::Overwrite => {
                    sink.put(&entry.group, &entry.id, entry.value.clone());
                    report.applied += 1;
                    report.overwritten += 1;
                }
                // A single-instance record has no second id to move to, so a
                // rename would be a lie; replace it and say so.
                ConflictPolicy::Rename if single => {
                    sink.put(&entry.group, &entry.id, entry.value.clone());
                    report.applied += 1;
                    report.overwritten += 1;
                }
                ConflictPolicy::Rename => {
                    let renamed = rename_of(pack_id, &entry.id);
                    sink.put(&entry.group, &renamed, entry.value.clone());
                    report.applied += 1;
                    report.renamed += 1;
                    report.renames.insert(entry.id.clone(), renamed);
                }
            }
        }
        report.cursor = Some(entry.cursor());
    }
    report.remaining = entries
        .len()
        .saturating_sub(start + report.applied + report.skipped);
    report
}

/// Deterministic id used by the `rename` policy.
fn rename_of(pack_id: &str, id: &str) -> String {
    format!("{id}@{pack_id}")
}

impl PackEntry {
    /// Stable position token for a resume cursor.
    pub fn cursor(&self) -> String {
        format!("{}/{}", self.group, self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_maps_to_a_registered_code() {
        let cases = [
            (
                PackError::FormatUnsupported("v2".into()),
                ("PACK_FORMAT_UNSUPPORTED", "v2"),
            ),
            (
                PackError::IntegrityFailed("digest".into()),
                ("PACK_INTEGRITY_FAILED", "digest"),
            ),
            (
                PackError::KeyRequired("key".into()),
                ("ENCRYPTION_UNAVAILABLE", "key"),
            ),
            (
                PackError::InvalidArgument("arg".into()),
                ("INVALID_ARGUMENT", "arg"),
            ),
        ];
        for (error, (code, reason)) in cases {
            assert_eq!(error.code(), code);
            assert_eq!(error.message(), reason);
            assert_eq!(error.to_string(), format!("{code}: {reason}"));
        }
    }

    #[test]
    fn conflict_policy_round_trips() {
        for policy in [
            ConflictPolicy::Skip,
            ConflictPolicy::Overwrite,
            ConflictPolicy::Rename,
        ] {
            assert_eq!(ConflictPolicy::parse(policy.as_str()), Ok(policy));
        }
        assert!(ConflictPolicy::parse("merge").is_err());
    }

    /// A sink that records every write, so a report can be audited.
    #[derive(Default)]
    struct RecordingSink {
        records: std::collections::BTreeMap<(String, String), serde_json::Value>,
    }

    impl PackSink for RecordingSink {
        fn contains(&self, group: &str, id: &str) -> bool {
            self.records
                .contains_key(&(group.to_string(), id.to_string()))
        }

        fn put(&mut self, group: &str, id: &str, value: serde_json::Value) {
            self.records
                .insert((group.to_string(), id.to_string()), value);
        }
    }

    fn two_entries() -> Vec<PackEntry> {
        vec![
            PackEntry::new("items", "a", serde_json::json!(1)),
            PackEntry::new("items", "b", serde_json::json!(2)),
        ]
    }

    /// A cursor that names no entry cannot be trusted, so the import restarts
    /// at the beginning rather than silently skipping records.
    #[test]
    fn an_unknown_resume_cursor_restarts_from_the_beginning() {
        let entries = two_entries();
        let mut sink = RecordingSink::default();
        let report = import_into(
            &entries,
            &mut sink,
            ConflictPolicy::Overwrite,
            Some("items/ghost"),
            "p",
        );
        assert_eq!(report.applied, 2, "both records land again");
        assert_eq!(report.remaining, 0);
        assert_eq!(report.cursor.as_deref(), Some("items/b"));
    }

    /// A cursor naming the last entry leaves nothing to apply.
    #[test]
    fn a_cursor_naming_the_last_entry_applies_nothing() {
        let entries = two_entries();
        let mut sink = RecordingSink::default();
        let report = import_into(
            &entries,
            &mut sink,
            ConflictPolicy::Overwrite,
            Some("items/b"),
            "p",
        );
        assert_eq!(report.applied, 0);
        assert_eq!(report.remaining, 0);
        assert_eq!(report.cursor, None);
        assert!(sink.records.is_empty());
    }

    /// An empty pack is a clean zero, not an error.
    #[test]
    fn an_empty_pack_reports_a_clean_zero() {
        let mut sink = RecordingSink::default();
        let report = import_into(&[], &mut sink, ConflictPolicy::Skip, None, "p");
        assert_eq!(report.applied, 0);
        assert_eq!(report.skipped, 0);
        assert_eq!(report.remaining, 0);
        assert_eq!(report.cursor, None);
    }
}
