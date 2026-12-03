//! Default wiring for the gateway (M9-S18-T5).
//!
//! Split out of `handlers.rs`: the identity directory and the storage facts are
//! small, independent defaults that do not belong in the registration table.

use std::sync::Arc;

use ukma_contracts::StorageStatus;

/// The bootstrap identity directory: root is created from `UKMA_ROOT_API_KEY`
/// and nothing else (ADR-068).
pub fn default_directory() -> Arc<std::sync::Mutex<ukma_security::Directory>> {
    let mut directory = ukma_security::Directory::new();
    let tenant = std::env::var("UKMA_TENANT_ID").unwrap_or_else(|_| "default".to_string());
    let root_key = std::env::var(ukma_security::ENV_ROOT_API_KEY).ok();
    directory.bootstrap_root(root_key.as_deref(), &tenant, now_seconds());
    Arc::new(std::sync::Mutex::new(directory))
}

/// Storage facts for the default wiring.
pub fn default_storage_status() -> StorageStatus {
    #[cfg(feature = "profiles")]
    {
        if let Ok(Some(status)) = ukma_composition::shared_storage_status_from_env() {
            return status;
        }
    }
    StorageStatus {
        profile: "memory".to_string(),
        durable: false,
        encryption: "off".to_string(),
        adapters: vec!["in-memory".to_string()],
        warnings: vec!["memory profile is not durable (tests/benchmarks only)".to_string()],
    }
}

/// Seconds since the Unix epoch, or 0 before it.
pub(crate) fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}
