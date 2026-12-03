//! TLS termination via rustls (M9-S17).
//!
//! Off by default and supplied by the operator: there is no self-signed default,
//! because a self-signed certificate silently offered as "TLS" teaches a client to
//! ignore a certificate error.
//!
//! Configuration is two PEM files — a chain and a key — either from the command
//! line or from `UKMA_TLS_CERT` / `UKMA_TLS_KEY`. A file that cannot be read, a
//! chain with no certificate in it, or a key rustls rejects is a startup error:
//! the server refuses to start rather than serve plaintext because TLS was
//! misconfigured.

use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;

/// Environment variable naming the certificate chain.
pub const ENV_CERT: &str = "UKMA_TLS_CERT";
/// Environment variable naming the private key.
pub const ENV_KEY: &str = "UKMA_TLS_KEY";

/// Why TLS could not be configured.
#[derive(Debug)]
pub enum TlsError {
    /// A configured path could not be read.
    Unreadable {
        /// Path.
        path: String,
        /// Underlying message.
        message: String,
    },
    /// The chain file held no certificate.
    NoCertificate {
        /// Path.
        path: String,
    },
    /// The key file held no usable private key.
    NoPrivateKey {
        /// Path.
        path: String,
    },
    /// rustls rejected the configuration.
    Rejected {
        /// Underlying message.
        message: String,
    },
}

impl std::fmt::Display for TlsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TlsError::Unreadable { path, message } => {
                write!(f, "cannot read `{path}`: {message}")
            }
            TlsError::NoCertificate { path } => {
                write!(f, "`{path}` contains no certificate")
            }
            TlsError::NoPrivateKey { path } => {
                write!(
                    f,
                    "`{path}` contains no private key (PKCS#8, PKCS#1 or SEC1)"
                )
            }
            TlsError::Rejected { message } => {
                write!(f, "rustls rejected the configuration: {message}")
            }
        }
    }
}

impl std::error::Error for TlsError {}

/// Resolve the certificate and key paths from arguments first, then the
/// environment. `None` means "serve plaintext", which is a deliberate choice a
/// deployment makes by not configuring TLS.
pub fn paths_from_env(
    explicit_cert: Option<&str>,
    explicit_key: Option<&str>,
) -> Option<(String, String)> {
    let cert = explicit_cert
        .map(str::to_string)
        .or_else(|| std::env::var(ENV_CERT).ok());
    let key = explicit_key
        .map(str::to_string)
        .or_else(|| std::env::var(ENV_KEY).ok());
    match (cert, key) {
        (Some(cert), Some(key)) => Some((cert, key)),
        // One without the other is a misconfiguration, so it is reported as an
        // empty pair: the caller then fails to read `""` and says so, instead of
        // quietly serving plaintext.
        (Some(_), None) | (None, Some(_)) => Some((String::new(), String::new())),
        (None, None) => None,
    }
}

/// Build a server configuration from a certificate chain and a private key.
pub fn config_from_pem(cert_path: &Path, key_path: &Path) -> Result<Arc<ServerConfig>, TlsError> {
    let cert_text = std::fs::read(cert_path).map_err(|error| TlsError::Unreadable {
        path: cert_path.display().to_string(),
        message: error.to_string(),
    })?;
    let certs: Vec<CertificateDer<'static>> =
        rustls_pemfile::certs(&mut BufReader::new(cert_text.as_slice()))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| TlsError::Unreadable {
                path: cert_path.display().to_string(),
                message: error.to_string(),
            })?;
    if certs.is_empty() {
        return Err(TlsError::NoCertificate {
            path: cert_path.display().to_string(),
        });
    }

    let key_text = std::fs::read(key_path).map_err(|error| TlsError::Unreadable {
        path: key_path.display().to_string(),
        message: error.to_string(),
    })?;
    let key: Option<PrivateKeyDer<'static>> =
        rustls_pemfile::private_key(&mut BufReader::new(key_text.as_slice())).map_err(|error| {
            TlsError::Unreadable {
                path: key_path.display().to_string(),
                message: error.to_string(),
            }
        })?;
    let Some(key) = key else {
        return Err(TlsError::NoPrivateKey {
            path: key_path.display().to_string(),
        });
    };

    ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map(Arc::new)
        .map_err(|error| TlsError::Rejected {
            message: error.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_certificate_file_is_a_startup_error() {
        let error = config_from_pem(
            Path::new("does-not-exist.pem"),
            Path::new("does-not-exist.key"),
        )
        .expect_err("missing file");
        assert!(matches!(error, TlsError::Unreadable { .. }));
    }

    #[test]
    fn a_chain_with_no_certificate_in_it_is_refused() {
        let dir = std::env::temp_dir().join("ukma-tls-test-empty");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        std::fs::write(&cert, b"not a certificate\n").expect("write");
        std::fs::write(&key, b"not a key\n").expect("write");
        let error = config_from_pem(&cert, &key).expect_err("no certificate");
        assert!(matches!(error, TlsError::NoCertificate { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_path_without_the_other_is_a_misconfiguration_not_plaintext() {
        // Both explicit: the pair is returned as given.
        assert_eq!(
            paths_from_env(Some("a.pem"), Some("b.pem")),
            Some(("a.pem".to_string(), "b.pem".to_string()))
        );
        // Only one explicit, with no environment fallback: an empty pair, so the
        // caller fails to read it rather than serving plaintext.
        if std::env::var(ENV_KEY).is_err() {
            assert_eq!(
                paths_from_env(Some("a.pem"), None),
                Some((String::new(), String::new()))
            );
        }
    }
}
