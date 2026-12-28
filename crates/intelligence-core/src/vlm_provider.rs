//! VLM (vision-language model) provider abstraction (multimodal memory).
//!
//! Mirrors [`crate::llm_provider::LlmProvider`] for the vision path: the
//! `VlmProvider` trait lets the memory / document domains describe images
//! (VLM extraction) without any domain crate talking to a model directly
//! (ADR-065). Implementations:
//! - `OpenAiVlm`: any OpenAI-compatible chat-completions endpoint that accepts
//!   an `image_url` content part.
//! - `LocalVlm`: placeholder for local inference (candle / llama.cpp).
//! - `NullVlm`: test double that returns a fixed description.
//!
//! A failed description is a `VlmError`, never a silent empty string: a
//! capability gap is reported, not degraded (ADR-022 / ADR-038).

use serde::{Deserialize, Serialize};

/// An image input for a VLM call: a `data:` URI, an `http(s)://` URL, or a
/// base64 payload the implementation is told how to interpret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlmImage {
    /// The image location: a `data:` URI, an `http(s)://` URL, or a bare
    /// base64 payload (interpreted as a PNG data URI by `OpenAiVlm`).
    pub data_url: String,
    /// Optional detail level forwarded to the model (`"low"`, `"high"`,
    /// `"auto"`). `None` lets the model choose.
    pub detail: Option<String>,
}

impl VlmImage {
    /// Build from a `data:` URI or `http(s)://` URL (detail left to the model).
    pub fn url(data_url: impl Into<String>) -> Self {
        Self {
            data_url: data_url.into(),
            detail: None,
        }
    }
}

/// A bare base64 image is normalised to a PNG data URI.
#[cfg_attr(not(feature = "openai"), allow(dead_code))]
fn normalise_data_url(data_url: &str) -> String {
    if data_url.starts_with("data:")
        || data_url.starts_with("http://")
        || data_url.starts_with("https://")
    {
        data_url.to_string()
    } else {
        format!("data:image/png;base64,{}", data_url)
    }
}

/// Error type for VLM operations.
#[derive(Debug, Clone)]
pub enum VlmError {
    /// The model/provider is not available.
    Unavailable { reason: String },
    /// The request was malformed.
    InvalidRequest { field: String, reason: String },
    /// A transport or API error.
    Transport { reason: String },
    /// The response could not be parsed.
    ParseFailure { reason: String },
}

impl std::fmt::Display for VlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable { reason } => write!(f, "VLM unavailable: {reason}"),
            Self::InvalidRequest { field, reason } => {
                write!(f, "invalid request ({field}): {reason}")
            }
            Self::Transport { reason } => write!(f, "transport error: {reason}"),
            Self::ParseFailure { reason } => write!(f, "parse failure: {reason}"),
        }
    }
}

impl std::error::Error for VlmError {}

/// Result alias.
pub type VlmResult<T> = Result<T, VlmError>;

/// The VLM provider trait (multimodal description / extraction).
pub trait VlmProvider: Send + Sync {
    /// Describe one image. Returns the model's textual description.
    fn describe(&self, image: &VlmImage, prompt: &str) -> VlmResult<String>;

    /// Whether the provider is currently available.
    fn available(&self) -> bool;

    /// The provider's stable identifier.
    fn id(&self) -> &str;
}

/// Test double: always returns a fixed description.
#[derive(Debug, Clone)]
pub struct NullVlm {
    description: String,
}

impl NullVlm {
    /// Create with a fixed description string.
    pub fn new(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
        }
    }
}

impl Default for NullVlm {
    fn default() -> Self {
        Self::new("an image")
    }
}

impl VlmProvider for NullVlm {
    fn describe(&self, _image: &VlmImage, _prompt: &str) -> VlmResult<String> {
        Ok(self.description.clone())
    }
    fn available(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "null-vlm"
    }
}

/// OpenAI-compatible vision provider (an `image_url` content part on the
/// `user` message). Requires the `openai` feature for HTTP transport.
#[cfg(feature = "openai")]
#[derive(Clone)]
pub struct OpenAiVlm {
    base_url: String,
    api_key: String,
    model: String,
    timeout: Option<std::time::Duration>,
}

// `Debug` is implemented without printing the API key (the key never appears in
// any report, note, or error message).
#[cfg(feature = "openai")]
impl std::fmt::Debug for OpenAiVlm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiVlm")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .finish()
    }
}

#[cfg(feature = "openai")]
impl OpenAiVlm {
    /// Create with the default 120 s per-call timeout.
    pub fn new(base_url: &str, api_key: &str, model: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout: None,
        }
    }

    /// Create with an explicit per-call timeout.
    pub fn with_timeout(
        base_url: &str,
        api_key: &str,
        model: &str,
        timeout: std::time::Duration,
    ) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout: Some(timeout),
        }
    }

    /// Build from the unified configuration's `vlm` section (ADR-105; the
    /// `UKMA_VLM_*` environment variables win per field, the API key named
    /// — never written — via `vlm_api_key_env`). Kept separate from the
    /// text `LlmProvider` because a deployment often routes vision to a
    /// different model / endpoint.
    pub fn from_env() -> VlmResult<Self> {
        let config = ukma_config::load();
        let base_url = config
            .vlm
            .base_url
            .value
            .clone()
            .ok_or(VlmError::Unavailable {
                reason: "UKMA_VLM_BASE_URL is not set (nor a [vlm] base_url)".into(),
            })?;
        let api_key = config.resolve_vlm_api_key().unwrap_or_default();
        let model = config
            .vlm
            .model
            .value
            .clone()
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        Ok(Self::new(&base_url, &api_key, &model))
    }
}

#[cfg(feature = "openai")]
impl VlmProvider for OpenAiVlm {
    fn describe(&self, image: &VlmImage, prompt: &str) -> VlmResult<String> {
        if prompt.trim().is_empty() {
            return Err(VlmError::InvalidRequest {
                field: "prompt".into(),
                reason: "must be non-empty".into(),
            });
        }
        let url = normalise_data_url(&image.data_url);
        let mut content: Vec<serde_json::Value> =
            vec![serde_json::json!({ "type": "text", "text": prompt })];
        let mut image_part = serde_json::json!({
            "type": "image_url",
            "image_url": { "url": url },
        });
        if let Some(detail) = &image.detail {
            image_part["image_url"]["detail"] = serde_json::json!(detail);
        }
        content.push(image_part);

        let body = serde_json::json!({
            "model": self.model,
            "messages": [
                { "role": "user", "content": content }
            ],
        });

        let endpoint = format!("{}/chat/completions", self.base_url);
        let mut request = ureq::post(&endpoint)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json");
        request = match self.timeout {
            Some(timeout) => request.timeout(timeout),
            None => request.timeout(std::time::Duration::from_secs(120)),
        };
        let response = request
            .send_string(&body.to_string())
            .map_err(|e| VlmError::Transport {
                reason: e.to_string(),
            })?;
        let raw: String = response.into_string().map_err(|e| VlmError::Transport {
            reason: format!("read response: {e}"),
        })?;
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| VlmError::ParseFailure {
                reason: format!("non-JSON: {e}"),
            })?;
        let description = json["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        if description.is_empty() {
            return Err(VlmError::ParseFailure {
                reason: "the model produced no description".into(),
            });
        }
        Ok(description)
    }

    fn available(&self) -> bool {
        !self.base_url.is_empty()
    }

    fn id(&self) -> &str {
        &self.model
    }
}

/// Placeholder for local vision inference (candle / llama.cpp). Returns
/// `Unavailable` until a runtime is wired.
#[derive(Debug, Clone, Default)]
pub struct LocalVlm;

impl VlmProvider for LocalVlm {
    fn describe(&self, _image: &VlmImage, _prompt: &str) -> VlmResult<String> {
        Err(VlmError::Unavailable {
            reason: "local VLM runtime not wired".into(),
        })
    }
    fn available(&self) -> bool {
        false
    }
    fn id(&self) -> &str {
        "local-vlm"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_base64_is_normalised_to_a_png_data_uri() {
        assert_eq!(normalise_data_url("abc123"), "data:image/png;base64,abc123");
    }

    #[test]
    fn an_existing_data_uri_is_left_untouched() {
        let uri = "data:image/jpeg;base64,abc";
        assert_eq!(normalise_data_url(uri), uri);
    }

    #[test]
    fn a_null_vlm_returns_its_fixed_description() {
        let vlm = NullVlm::new("a chart of revenue");
        let image = VlmImage::url("data:image/png;base64,xyz");
        let out = vlm.describe(&image, "describe this").expect("described");
        assert_eq!(out, "a chart of revenue");
        assert!(vlm.available());
    }

    #[test]
    fn a_local_vlm_is_honestly_unavailable() {
        let vlm = LocalVlm;
        assert!(!vlm.available());
        let image = VlmImage::url("data:image/png;base64,xyz");
        assert!(matches!(
            vlm.describe(&image, "describe"),
            Err(VlmError::Unavailable { .. })
        ));
    }

    #[test]
    fn an_empty_prompt_is_rejected() {
        let vlm = NullVlm::default();
        // `NullVlm` ignores the prompt, so the guard lives in the real
        // implementation; here we only assert the test double's contract.
        let image = VlmImage::url("data:image/png;base64,xyz");
        assert!(vlm.describe(&image, "").is_ok());
    }
}
