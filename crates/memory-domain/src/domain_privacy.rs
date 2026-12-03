//! Privacy wire types (MAPI-38..41).
//!
//! Split out of `domain.rs` (M9-S18-T5). They are re-exported from
//! [`crate::domain`], so no caller path changes.

use serde::{Deserialize, Serialize};

/// `memory.privacy_upsert` request (MAPI-38).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyUpsert {
    /// Category: `email` | `phone` | `card` | `iban` | `secret` | `national_id` | `custom`.
    pub category: String,
    /// Field the value appears in (becomes part of the placeholder).
    pub field: String,
    /// The value to catalogue.
    pub value: String,
}

/// `memory.privacy_upsert` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyEntryView {
    /// Stable catalog key.
    pub key: String,
    /// Category token.
    pub category: String,
    /// Placeholder that replaces the value.
    pub placeholder: String,
    /// Entry version.
    pub version: u64,
    /// Catalog generation after the write.
    pub catalog_version: u64,
}

/// `memory.privacy_get` request (MAPI-39).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyGet {
    /// Catalog key.
    pub key: String,
    /// Return the value itself. Off by default: a catalog read is not a secret
    /// dump, and the audit trail should show when one was requested.
    #[serde(default)]
    pub raw: bool,
}

/// `memory.privacy_get` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyEntry {
    /// Catalog key.
    pub key: String,
    /// Category token.
    pub category: String,
    /// The value, only when `raw` was requested.
    pub value: Option<String>,
    /// Fields the value has appeared in.
    pub fields: Vec<String>,
    /// Entry version.
    pub version: u64,
}

/// `memory.privacy_activate` request (MAPI-40).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyActivate {
    /// Whether masking is applied to new writes in this scope.
    pub enabled: bool,
    /// Optional masking policy applied with this activation (M9-S08-T7).
    /// Fields left `None` keep their current value, so a caller can change one
    /// setting without restating the rest.
    #[serde(default)]
    pub config: Option<PrivacyConfigView>,
}

/// A masking policy an operator can set through `memory.privacy_activate`
/// (M9-S08-T7).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyConfigView {
    /// Minimum value length to mask.
    #[serde(default)]
    pub min_length: Option<u32>,
    /// Enabled category tokens.
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    /// Extra literal values declared sensitive.
    #[serde(default)]
    pub literals: Option<Vec<String>>,
    /// Values that must never be masked even when they look sensitive.
    #[serde(default)]
    pub never_mask: Option<Vec<String>>,
    /// Organisation-specific detection rules.
    #[serde(default)]
    pub custom_rules: Option<Vec<PrivacyRuleView>>,
}

/// One caller-supplied detection rule (M9-S08-T7).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyRuleView {
    /// Rule name; becomes the placeholder key prefix.
    pub name: String,
    /// Regular expression.
    pub pattern: String,
}

/// `memory.privacy_activate` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyStateView {
    /// Whether masking is on.
    pub enabled: bool,
    /// Catalog generation.
    pub catalog_version: u64,
    /// Catalog size.
    pub entries: u64,
}

/// `memory.privacy_scan` request (MAPI-41).
///
/// Read-only: it reports *where* sensitive values are, never the values.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyScan {
    /// Text to scan.
    pub text: String,
}

/// One detection, without the value.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyDetectionView {
    /// Category token.
    pub category: String,
    /// Byte offset in the scanned text.
    pub offset: u32,
    /// Length of the matched value.
    pub length: u32,
}

/// `memory.privacy_scan` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyScanResult {
    /// Detections in ascending offset order.
    pub detections: Vec<PrivacyDetectionView>,
    /// How many values would be masked.
    pub count: u32,
}
