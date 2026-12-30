//! A development-profile document source (ADR-094).
//!
//! Reads artifact bytes from the local filesystem (a plain path or a
//! `file://` reference) and, when the `http-media` feature is enabled, from
//! an `http(s)://` URL via `ureq`. It replaces the dev-only
//! `InMemoryDocuments` for the development profile so `document.ingest` can
//! run end to end against a real file on disk.
//!
//! Guarantees this adapter honours:
//! - a size cap (defaults to `MAX_PREVIEW_BYTES`): an over-large source is
//!   refused with `SourceTooLarge` *before* its bytes are read, so a hostile
//!   or accidental multi-GB file is never pulled into memory;
//! - no credential or URL is ever logged (the URL may carry a bearer token in
//!   its query string);
//! - a declared `content_hash` is verified when present (mirroring
//!   `InMemoryDocuments`): a mismatch fails the read as `SourceUnavailable`,
//!   never as a silent success.

use std::path::Path;
#[cfg(feature = "http-media")]
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::domain::{DocumentError, DocumentSource, Result};
use crate::service::{DocumentSourcePort, MAX_PREVIEW_BYTES};

/// Default cap this source exposes; an over-large source is `SourceTooLarge`.
pub const FILE_SOURCE_DEFAULT_CAP: u64 = MAX_PREVIEW_BYTES;

/// A development-profile document source reading from the local filesystem,
/// or (when `http-media` is enabled) from `http(s)://` URLs.
#[derive(Clone)]
pub struct FileDocumentSourcePort {
    max_bytes: u64,
    /// Optional read-root confinement (U6 path refusal): when set, a local
    /// read is refused unless its path stays inside the root. `None` keeps the
    /// unconfined development posture (any readable local path).
    read_root: Option<String>,
    #[cfg(feature = "http-media")]
    agent: ureq::Agent,
}

impl std::fmt::Debug for FileDocumentSourcePort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // No URL or credential is rendered: the log stays credential-free. The
        // read root is a configuration directory, not a secret, so it is shown
        // to make a confinement refusal diagnosable.
        f.debug_struct("FileDocumentSourcePort")
            .field("max_bytes", &self.max_bytes)
            .field("read_root", &self.read_root)
            .finish()
    }
}

impl Default for FileDocumentSourcePort {
    fn default() -> Self {
        Self::new()
    }
}

impl FileDocumentSourcePort {
    /// Construct with the default cap and (for `http-media`) a bounded agent.
    pub fn new() -> Self {
        Self {
            max_bytes: FILE_SOURCE_DEFAULT_CAP,
            read_root: None,
            #[cfg(feature = "http-media")]
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(60))
                .build(),
        }
    }

    /// Override the size cap (a cap of 0 disables the cap check).
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Confine local reads to a root (U6 path refusal). A read whose path
    /// escapes the root is refused; see [`crate::service::untrusted_gate`].
    pub fn with_read_root(mut self, read_root: impl Into<String>) -> Self {
        self.read_root = Some(read_root.into());
        self
    }

    /// Construct from the environment: the optional `UKMA_DOC_READ_ROOT`
    /// variable turns on read-root confinement. Unset (or blank) keeps the
    /// unconfined development posture.
    pub fn from_env() -> Self {
        let this = Self::new();
        match std::env::var(crate::service::ENV_DOC_READ_ROOT) {
            Ok(root) if !root.trim().is_empty() => this.with_read_root(root),
            _ => this,
        }
    }

    fn read_local(&self, path: &str, artifact_ref: &str) -> Result<Vec<u8>> {
        // U6 path refusal: when a read root is configured, a path that escapes
        // it is refused before any byte is read (an untrusted `file://` or plain
        // reference must not walk out of the configured root).
        if let Some(root) = &self.read_root {
            if crate::service::untrusted_gate::path_refused(path, root) {
                return Err(DocumentError::InvalidArgument {
                    field: "artifact_ref",
                    reason: format!(
                        "the path is outside the configured read root ({root}); local reads are confined to it"
                    ),
                });
            }
        }
        let path = Path::new(path);
        let meta = std::fs::metadata(path).map_err(|_| DocumentError::SourceUnavailable {
            artifact_ref: artifact_ref.to_string(),
        })?;
        if !meta.is_file() {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: artifact_ref.to_string(),
            });
        }
        let len = meta.len();
        if self.max_bytes > 0 && len > self.max_bytes {
            return Err(DocumentError::SourceTooLarge {
                bytes: len,
                limit: self.max_bytes,
            });
        }
        std::fs::read(path).map_err(|_| DocumentError::SourceUnavailable {
            artifact_ref: artifact_ref.to_string(),
        })
    }

    #[cfg(feature = "http-media")]
    fn read_http(&self, url: &str, artifact_ref: &str) -> Result<Vec<u8>> {
        // The URL is not logged (it may carry a bearer token in its query).
        let response =
            self.agent
                .get(url)
                .call()
                .map_err(|_| DocumentError::SourceUnavailable {
                    artifact_ref: artifact_ref.to_string(),
                })?;
        // Honour Content-Length when the server announces it, so an over-large
        // body is refused before a byte is read.
        if let Some(announced) = response
            .header("Content-Length")
            .and_then(|value| value.parse::<u64>().ok())
        {
            if self.max_bytes > 0 && announced > self.max_bytes {
                return Err(DocumentError::SourceTooLarge {
                    bytes: announced,
                    limit: self.max_bytes,
                });
            }
        }
        let mut reader = response.into_reader();
        let mut bytes: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let read = std::io::Read::read(&mut reader, &mut chunk).map_err(|_| {
                DocumentError::SourceUnavailable {
                    artifact_ref: artifact_ref.to_string(),
                }
            })?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..read]);
            if self.max_bytes > 0 && bytes.len() as u64 > self.max_bytes {
                return Err(DocumentError::SourceTooLarge {
                    bytes: bytes.len() as u64,
                    limit: self.max_bytes,
                });
            }
        }
        Ok(bytes)
    }
}

impl DocumentSourcePort for FileDocumentSourcePort {
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>> {
        let location = source.artifact_ref.trim();
        if location.is_empty() {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            });
        }
        let bytes = if let Some(rest) = location.strip_prefix("file://") {
            // A `file://` reference: the remainder is the filesystem path.
            self.read_local(rest, &source.artifact_ref)?
        } else if location.starts_with("http://") || location.starts_with("https://") {
            #[cfg(feature = "http-media")]
            {
                self.read_http(location, &source.artifact_ref)?
            }
            #[cfg(not(feature = "http-media"))]
            {
                // Without the HTTP feature an http(s) reference is simply
                // unreadable here; fail closed rather than guess.
                return Err(DocumentError::SourceUnavailable {
                    artifact_ref: source.artifact_ref.clone(),
                });
            }
        } else {
            // A plain local filesystem path.
            self.read_local(location, &source.artifact_ref)?
        };
        // Verify the declared content hash when present (mirrors
        // InMemoryDocuments): a mismatch is a failure, never a silent success.
        if !source.content_hash.is_empty() && source.content_hash != "sha256:placeholder" {
            let actual = sha256_hex(&bytes);
            if actual != source.content_hash {
                return Err(DocumentError::SourceUnavailable {
                    artifact_ref: source.artifact_ref.clone(),
                });
            }
        }
        Ok(bytes)
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!(
        "sha256:{}",
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}
