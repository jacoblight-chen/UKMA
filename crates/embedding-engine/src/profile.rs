//! The registered embedding-model profiles (W-1.12 registry extension,
//! ADR-INT-006).
//!
//! A profile names a concrete model plus its stamping parameters (the
//! dimension, the context window, the model stamp and the embed flags).
//! The stamp is the identity of the embed text
//! (`{schema}-model={model}-body={on|off}-split={on|off}`); a change of
//! any stamp parameter is a `Mismatched` vector load, which triggers the
//! background re-embed (W-3.16).

use serde::{Deserialize, Serialize};

/// The flags an embedding model profile carries.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingProfileFlags {
    /// Embed the full body (bounded by `FULL_BODY_MAX_CHARS`, W-3.17).
    pub full_body: bool,
    /// Split identifiers without separators (`getUserById` →
    /// `"get user by id"`).
    pub split_identifiers: bool,
}

impl Default for EmbeddingProfileFlags {
    fn default() -> Self {
        Self {
            full_body: true,
            split_identifiers: true,
        }
    }
}

/// A registered embedding model profile (profile-registry extension; model
/// stamping on embed). The four registered profiles: uge-small (84d
/// standalone), jina-code-v2 (68d), granite-97m (84d / 32K), static
/// model2vec (56d).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingModelProfile {
    /// The profile name.
    pub name: EmbeddingProfileName,
    /// The vector dimension.
    pub dimensions: u32,
    /// The context window (tokens).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// The model stamp (the `model` field of the embed-text id).
    pub model: String,
    /// The embed flags.
    #[serde(default)]
    pub flags: EmbeddingProfileFlags,
}

/// The name of a registered embedding model profile.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddingProfileName {
    /// The uge-small standalone profile (84d).
    UgeSmall,
    /// The jina-code-v2 profile (68d).
    JinaCodeV2,
    /// The granite-97m profile (84d / 32K).
    Granite97m,
    /// The static model2vec profile (56d, ~100× fast).
    Model2vecStatic,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_default_to_on() {
        let flags = EmbeddingProfileFlags::default();
        assert!(flags.full_body);
        assert!(flags.split_identifiers);
    }

    #[test]
    fn the_profile_wire_form_uses_snake_case_names() {
        let name = EmbeddingProfileName::JinaCodeV2;
        assert_eq!(serde_json::to_string(&name).unwrap(), "\"jina_code_v2\"");
    }
}
