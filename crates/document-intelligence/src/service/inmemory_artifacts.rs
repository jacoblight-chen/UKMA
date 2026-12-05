//! In-memory artifact store and the development-only scope
//! authorizer. No durability or cross-process guarantee (dev/test only).

use super::*;

/// In-memory artifact store (development/test only: no durability claim).
#[derive(Debug, Default)]
pub struct InMemoryDocuments {
    artifacts: BTreeMap<String, Vec<u8>>,
}
impl InMemoryDocuments {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an artifact and return its `sha256:` hash.
    pub fn put(&mut self, artifact_ref: &str, bytes: &[u8]) -> String {
        let hash = format!(
            "sha256:{}",
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        self.artifacts
            .insert(artifact_ref.to_string(), bytes.to_vec());
        hash
    }

    /// Register text as an artifact.
    pub fn put_text(&mut self, artifact_ref: &str, text: &str) -> String {
        self.put(artifact_ref, text.as_bytes())
    }
}
impl DocumentSourcePort for InMemoryDocuments {
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>> {
        let bytes = self
            .artifacts
            .get(&source.artifact_ref)
            .cloned()
            .ok_or_else(|| DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            })?;
        let actual = format!(
            "sha256:{}",
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        if !source.content_hash.is_empty()
            && source.content_hash != "sha256:placeholder"
            && actual != source.content_hash
        {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            });
        }
        Ok(bytes)
    }
}
/// Authorization and redaction decisions.
pub trait DocumentAuthorizer: Send + Sync {
    /// Require `scope` on the context.
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()>;

    /// Whether a span must be withheld. Defaults to allow.
    fn redact(&self, _ctx: &RequestContext, _document_id: &str, _span: &Span) -> bool {
        false
    }
}
/// Default authorizer: the delegated scope must be present.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeAuthorizer;
impl DocumentAuthorizer for ScopeAuthorizer {
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(DocumentError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}
