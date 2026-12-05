//! Concrete media adapters (M9-S15-T5, M9-S15-T6).
//!
//! ADR-073 made OCR, transcription and VLM description optional *capabilities*
//! behind [`MediaProvider`]. This module ships two concrete providers, each
//! behind a feature flag, because a deployment — not a build script — decides
//! what it can run:
//!
//! - **`ocr-tesseract`**: a local Tesseract binary, discovered from
//!   `UKMA_TESSERACT_BIN` (default `tesseract`). A missing binary means the
//!   provider is not constructed at all, so the service answers
//!   `CAPABILITY_UNAVAILABLE` instead of an empty document.
//! - **`http-media`**: an OpenAI-compatible JSON endpoint at
//!   `UKMA_MEDIA_BASE_URL`, authenticated with `UKMA_MEDIA_API_KEY`, using
//!   `UKMA_MEDIA_MODEL`. It serves transcription and description.
//!
//! Both are *deployment* adapters: they never become the default, and neither
//! silently degrades. [`media_provider_from_env`] builds whichever are
//! configured and returns `None` when nothing is, which is the honest answer.

use std::sync::Arc;

use crate::domain::{DocumentError, Result};
use crate::media::{MediaCapability, MediaDerivation, MediaProvider, MediaSpec, MAX_MEDIA_BYTES};

/// Environment variable pointing at a Tesseract executable.
pub const ENV_TESSERACT_BIN: &str = "UKMA_TESSERACT_BIN";
/// Environment variable holding the media service base URL.
pub const ENV_MEDIA_BASE_URL: &str = "UKMA_MEDIA_BASE_URL";
/// Environment variable holding the media service API key.
pub const ENV_MEDIA_API_KEY: &str = "UKMA_MEDIA_API_KEY";
/// Environment variable naming the media model.
pub const ENV_MEDIA_MODEL: &str = "UKMA_MEDIA_MODEL";

/// A provider that combines several providers and routes by capability.
///
/// Order is significant: the first provider that supports a capability serves
/// it, so a local OCR binary can take precedence over a remote service.
pub struct CompositeMediaProvider {
    providers: Vec<Arc<dyn MediaProvider>>,
}

impl CompositeMediaProvider {
    /// Combine providers. An empty list is still a provider that offers nothing,
    /// which the service reports as `CAPABILITY_UNAVAILABLE`.
    pub fn new(providers: Vec<Arc<dyn MediaProvider>>) -> Self {
        Self { providers }
    }

    /// The number of composed providers.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Whether no provider is composed.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

impl MediaProvider for CompositeMediaProvider {
    fn capabilities(&self) -> Vec<MediaCapability> {
        let mut capabilities: Vec<MediaCapability> = Vec::new();
        for provider in &self.providers {
            for capability in provider.capabilities() {
                if !capabilities.contains(&capability) {
                    capabilities.push(capability);
                }
            }
        }
        capabilities.sort();
        capabilities
    }

    fn capability_report(&self) -> Vec<String> {
        // Aggregate the sub-providers' reports in provider order, so a
        // versioned engine is not flattened to its bare capability.
        let mut report: Vec<String> = Vec::new();
        for provider in &self.providers {
            for entry in provider.capability_report() {
                if !report.contains(&entry) {
                    report.push(entry);
                }
            }
        }
        report
    }

    fn describe(&self, spec: &MediaSpec<'_>, bytes: &[u8]) -> Result<MediaDerivation> {
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_MEDIA_BYTES,
            });
        }
        for provider in &self.providers {
            if provider.supports(spec.capability) {
                return provider.describe(spec, bytes);
            }
        }
        Err(DocumentError::CapabilityUnavailable {
            capability: spec.capability.as_str().to_string(),
        })
    }
}

/// Build the media provider a deployment has configured.
///
/// Returns `None` when nothing is configured: a caller that treats `None` as
/// "no media" cannot accidentally claim a capability the build does not have.
pub fn media_provider_from_env() -> Option<Arc<dyn MediaProvider>> {
    #[allow(unused_mut)]
    let mut providers: Vec<Arc<dyn MediaProvider>> = Vec::new();
    #[cfg(feature = "ocr-tesseract")]
    if let Some(ocr) = TesseractOcr::from_env() {
        providers.push(Arc::new(ocr));
    }
    #[cfg(feature = "http-media")]
    if let Some(http) = HttpMediaProvider::from_env() {
        providers.push(Arc::new(http));
    }
    if providers.is_empty() {
        None
    } else {
        Some(Arc::new(CompositeMediaProvider::new(providers)))
    }
}

// ---------------------------------------------------------------------------
// Tesseract OCR (M9-S15-T5)
// ---------------------------------------------------------------------------

#[cfg(feature = "ocr-tesseract")]
/// A local Tesseract OCR binary.
pub struct TesseractOcr {
    bin: String,
}

#[cfg(feature = "ocr-tesseract")]
impl TesseractOcr {
    /// Construct from the environment, probing the binary once.
    pub fn from_env() -> Option<Self> {
        let bin = std::env::var(ENV_TESSERACT_BIN)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "tesseract".to_string());
        let probe = std::process::Command::new(&bin)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match probe {
            Ok(status) if status.success() => Some(Self { bin }),
            _ => None,
        }
    }

    /// Construct with an explicit binary path (tests, embedding).
    pub fn with_binary(bin: impl Into<String>) -> Self {
        Self { bin: bin.into() }
    }
}

#[cfg(feature = "ocr-tesseract")]
impl MediaProvider for TesseractOcr {
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![MediaCapability::Ocr]
    }

    /// The version is captured by probing the binary: `tesseract --version`
    /// prints `tesseract v5.x.x` on its first line. A probe that fails
    /// reports the bare capability — the engine is still present (it was
    /// probed at construction), only its version is unknown.
    fn capability_report(&self) -> Vec<String> {
        let version = std::process::Command::new(&self.bin)
            .arg("--version")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| {
                let text = String::from_utf8_lossy(&output.stdout);
                text.lines()
                    .next()?
                    .trim()
                    .split_whitespace()
                    .last()
                    .map(|token| token.trim_start_matches('v').to_string())
            })
            .filter(|version| !version.is_empty());
        match version {
            Some(version) => vec![format!("ocr:tesseract-{version}")],
            None => vec!["ocr:tesseract".to_string()],
        }
    }

    fn describe(&self, spec: &MediaSpec<'_>, bytes: &[u8]) -> Result<MediaDerivation> {
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_MEDIA_BYTES,
            });
        }
        if !spec.capability.accepts(spec.media_type) {
            return Err(DocumentError::UnsupportedMediaType {
                media_type: spec.media_type.to_string(),
            });
        }
        // A unique temp path is enough here: the bytes are written once, read
        // once, and removed even on the error path.
        let mut path = std::env::temp_dir();
        let token = format!(
            "ukma-ocr-{}-{}.img",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        );
        path.push(token);
        let write =
            std::fs::write(&path, bytes).map_err(|error| DocumentError::SourceUnavailable {
                artifact_ref: format!("temp OCR input: {error}"),
            });
        write?;
        let mut command = std::process::Command::new(&self.bin);
        command.arg(&path).arg("stdout");
        if let Some(language) = spec.language_hint {
            command.arg("-l").arg(language);
        }
        let output = command.output();
        let _ = std::fs::remove_file(&path);
        let output = output.map_err(|error| DocumentError::CapabilityUnavailable {
            capability: format!("ocr (cannot run `{}`: {error})", self.bin),
        })?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(DocumentError::SourceParseFailed {
                message: if message.is_empty() {
                    "tesseract exited unsuccessfully".to_string()
                } else {
                    message
                },
            });
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if text.is_empty() {
            return Err(DocumentError::SourceParseFailed {
                message: "OCR produced no text".to_string(),
            });
        }
        Ok(MediaDerivation {
            text,
            provider: "tesseract".to_string(),
            model: self.bin.clone(),
            cost_units: 0,
            truncated: false,
        })
    }
}

// ---------------------------------------------------------------------------
// HTTP media provider (M9-S15-T6)
// ---------------------------------------------------------------------------

#[cfg(feature = "http-media")]
/// An OpenAI-compatible media service reached over HTTP.
pub struct HttpMediaProvider {
    base_url: String,
    api_key: String,
    model: String,
    agent: ureq::Agent,
}

#[cfg(feature = "http-media")]
impl HttpMediaProvider {
    /// Construct from `UKMA_MEDIA_BASE_URL` / `UKMA_MEDIA_API_KEY` /
    /// `UKMA_MEDIA_MODEL`. A partial configuration is `None`, not a guess.
    pub fn from_env() -> Option<Self> {
        let base_url = std::env::var(ENV_MEDIA_BASE_URL)
            .ok()
            .filter(|value| !value.trim().is_empty())?;
        let api_key = std::env::var(ENV_MEDIA_API_KEY)
            .ok()
            .filter(|value| !value.trim().is_empty())?;
        let model = std::env::var(ENV_MEDIA_MODEL)
            .ok()
            .filter(|value| !value.trim().is_empty())?;
        Some(Self::new(base_url, api_key, model))
    }

    /// Construct explicitly (tests, embedding).
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(120))
            .build();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            model: model.into(),
            agent,
        }
    }
}

#[cfg(feature = "http-media")]
impl MediaProvider for HttpMediaProvider {
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![MediaCapability::Transcription, MediaCapability::Description]
    }

    fn describe(&self, spec: &MediaSpec<'_>, bytes: &[u8]) -> Result<MediaDerivation> {
        use base64::Engine as _;
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_MEDIA_BYTES,
            });
        }
        if !spec.capability.accepts(spec.media_type) {
            return Err(DocumentError::UnsupportedMediaType {
                media_type: spec.media_type.to_string(),
            });
        }
        let payload = serde_json::json!({
            "capability": spec.capability.as_str(),
            "media_type": spec.media_type,
            "language_hint": spec.language_hint,
            "max_cost_units": spec.max_cost_units,
            "model": self.model,
            "data_base64": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        let url = format!("{}/v1/media/describe", self.base_url);
        let response = self
            .agent
            .post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .send_json(payload);
        let response = match response {
            Ok(response) => response,
            Err(ureq::Error::Status(code, _)) => {
                return Err(DocumentError::CapabilityUnavailable {
                    capability: format!(
                        "{} (media service answered HTTP {code})",
                        spec.capability.as_str()
                    ),
                });
            }
            Err(error) => {
                return Err(DocumentError::CapabilityUnavailable {
                    capability: format!("{} (transport: {error})", spec.capability.as_str()),
                });
            }
        };
        let body: serde_json::Value =
            response
                .into_json()
                .map_err(|error| DocumentError::SourceParseFailed {
                    message: format!("media service returned malformed JSON: {error}"),
                })?;
        let text = body
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if text.is_empty() {
            return Err(DocumentError::SourceParseFailed {
                message: "media service returned no text".to_string(),
            });
        }
        let cost_units = body
            .get("cost_units")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32;
        if cost_units > spec.max_cost_units {
            return Err(DocumentError::CostCeilingExceeded {
                ceiling: spec.max_cost_units,
                actual: cost_units,
            });
        }
        Ok(MediaDerivation {
            text,
            provider: body
                .get("provider")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("http-media")
                .to_string(),
            model: body
                .get("model")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&self.model)
                .to_string(),
            cost_units,
            truncated: body
                .get("truncated")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_composite_reports_every_capability_unavailable() {
        let provider = CompositeMediaProvider::new(Vec::new());
        assert!(provider.is_empty());
        assert!(provider.capabilities().is_empty());
        let spec = MediaSpec {
            capability: MediaCapability::Ocr,
            media_type: "image/png",
            language_hint: None,
            max_cost_units: 10,
        };
        let error = provider.describe(&spec, b"bytes").expect_err("unavailable");
        assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
    }

    #[test]
    fn an_oversized_media_artifact_is_refused_before_any_provider_runs() {
        let provider = CompositeMediaProvider::new(Vec::new());
        let spec = MediaSpec {
            capability: MediaCapability::Ocr,
            media_type: "image/png",
            language_hint: None,
            max_cost_units: 10,
        };
        let oversized = vec![0u8; (MAX_MEDIA_BYTES + 1) as usize];
        let error = provider.describe(&spec, &oversized).expect_err("refused");
        assert_eq!(error.code(), "SOURCE_TOO_LARGE");
    }

    #[test]
    fn a_composite_routes_a_capability_to_the_provider_that_offers_it() {
        struct Echo;
        impl MediaProvider for Echo {
            fn capabilities(&self) -> Vec<MediaCapability> {
                vec![MediaCapability::Description]
            }
            fn describe(&self, _spec: &MediaSpec<'_>, _bytes: &[u8]) -> Result<MediaDerivation> {
                Ok(MediaDerivation {
                    text: "a photo of a cat".to_string(),
                    provider: "echo".to_string(),
                    model: "echo-1".to_string(),
                    cost_units: 1,
                    truncated: false,
                })
            }
        }
        let provider = CompositeMediaProvider::new(vec![Arc::new(Echo)]);
        assert_eq!(provider.capabilities(), vec![MediaCapability::Description]);
        let spec = MediaSpec {
            capability: MediaCapability::Description,
            media_type: "image/png",
            language_hint: None,
            max_cost_units: 10,
        };
        let derivation = provider.describe(&spec, b"bytes").expect("described");
        assert_eq!(derivation.text, "a photo of a cat");
    }
}
