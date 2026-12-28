//! Default wiring for the gateway (M9-S18-T5).
//!
//! Split out of `handlers.rs`: the identity directory and the storage facts are
//! small, independent defaults that do not belong in the registration table.

use std::sync::Arc;

use ukma_contracts::StorageStatus;

/// The bootstrap identity directory: root is created from the configured
/// root API key (ADR-105: `UKMA_ROOT_API_KEY` or the variable the
/// `[security]` section names — ADR-068: and nothing else).
pub fn default_directory() -> Arc<std::sync::Mutex<ukma_security::Directory>> {
    let config = ukma_config::load();
    let mut directory = ukma_security::Directory::new();
    let tenant = config.profile.tenant_id.value.clone();
    let root_key = config.resolve_root_api_key();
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
