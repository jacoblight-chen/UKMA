//! The live-document persistence wiring: which profiles get a durable
//! document store, and where it sits.
//!
//! Split out of the composition root so the root stays a thin aggregator. The
//! document domain's live index is process-scoped by default; this module is
//! the seam that gives the sqlite profile a durable store beside its database
//! file, and states (rather than fakes) the absence of one for the other
//! profiles.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{profile_from_env, AdapterProfileKind};

/// The live-document persistence port for the configured profile, built from
/// `UKMA_PROFILE` (the durability seam of `document-intelligence`).
///
/// Returning `None` means "no document persistence configured": the memory
/// profile never gets one, and the postgres/mysql profiles stay `None` until
/// their own document adapter lands — the live index is process-scoped for
/// them, stated rather than faked. The sqlite profile gets a durable store
/// beside its database file (the `<stem>.artifacts` convention: same directory,
/// same backup boundary). An error (a store that cannot be opened) is reported
/// rather than silently falling back.
///
/// Each call opens the store fresh; the port holds one WAL connection, and
/// sqlite's busy timeout covers concurrent writers, so a deployment that
/// needs a single instance holds on to the one it gets.
pub fn shared_document_persistence_from_env(
) -> Result<Option<Arc<dyn document_intelligence::service::DocumentPersistencePort>>, String> {
    let Some(config) = profile_from_env()? else {
        return Ok(None);
    };
    match config.kind {
        AdapterProfileKind::Sqlite { path } => {
            let store_path = documents_store_path(&path)?;
            let store =
                ukma_domain_stores::sqlite_documents::SqliteDocumentPersistence::open(&store_path)
                    .map_err(|error| error.to_string())?;
            Ok(Some(Arc::new(store)))
        }
        // The postgres/mysql arms need their own document adapter; until then
        // the live index is process-scoped for those profiles. `Embedded` is a
        // JSON canonical store with no document adapter either. `Memory` is the
        // honest opt-out (profile_from_env never returns it, but the match
        // stays exhaustive).
        AdapterProfileKind::Memory
        | AdapterProfileKind::Embedded { .. }
        | AdapterProfileKind::Postgres { .. }
        | AdapterProfileKind::Mysql { .. } => Ok(None),
    }
}

/// The live-document store beside the profile database: same directory, same
/// stem, `-documents.sqlite` suffix (the `<stem>.artifacts` convention). The
/// parent is the profile's own parent — a shared team database gets a shared
/// store beside it, a project-local one stays local.
fn documents_store_path(db_path: &str) -> Result<PathBuf, String> {
    let path = Path::new(db_path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ukma");
    Ok(parent.join(format!("{stem}-documents.sqlite")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Locks the crate-wide env lock (serializes every `UKMA_*`-mutating test).
    fn lock_env_tests() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn the_documents_store_path_sits_beside_the_profile_database() {
        let path = documents_store_path("F:/shared/ukma-team.sqlite").expect("derives");
        assert_eq!(
            path,
            std::path::PathBuf::from("F:/shared/ukma-team-documents.sqlite"),
            "same directory, same stem, `-documents.sqlite` suffix"
        );
    }

    #[test]
    fn the_sqlite_profile_gets_a_durable_document_store() {
        let _guard = lock_env_tests();
        let dir = std::env::temp_dir().join(format!("ukma-docpersist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let db = dir.join("ukma.sqlite");
        std::env::set_var("UKMA_PROFILE", "sqlite");
        std::env::set_var("UKMA_DB_PATH", db.to_string_lossy().as_ref());
        let port = shared_document_persistence_from_env()
            .expect("the sqlite profile resolves")
            .expect("the sqlite profile gets a document store");
        assert!(
            dir.join("ukma-documents.sqlite").exists(),
            "the store sits beside the database"
        );
        // The port is a working store: a record round-trips through it.
        // (Trait-object methods need no trait import.)
        use document_intelligence::service::PersistedDocument;
        let record = PersistedDocument {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            document_id: "doc-1".into(),
            source: document_intelligence::domain::DocumentSource {
                source_uri: "docs/spec.md".into(),
                media_type: "text/markdown".into(),
                content_hash: "sha256:abc".into(),
                revision: "rev-1".into(),
                language_hint: None,
                artifact_ref: "docs/spec.md".into(),
            },
            blocks: Vec::new(),
            requirements: Vec::new(),
            completeness: "complete".into(),
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            tags: Vec::new(),
            attrs: std::collections::BTreeMap::new(),
            artifact: b"the system must persist".to_vec(),
        };
        port.put_document(&record).expect("writes");
        let loaded = port.load_scope("t1", "p1").expect("loads");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].document_id, "doc-1");
        std::env::remove_var("UKMA_PROFILE");
        std::env::remove_var("UKMA_DB_PATH");
    }

    #[test]
    fn the_memory_profile_and_unset_resolve_to_no_document_store() {
        let _guard = lock_env_tests();
        // `memory` is the honest opt-out: no store, process-scoped index.
        std::env::set_var("UKMA_PROFILE", "memory");
        assert!(shared_document_persistence_from_env()
            .expect("resolves")
            .is_none());
        // Unset stays hermetic for library callers (the factory default is
        // applied by binary entry points, never here).
        std::env::set_var("UKMA_PROFILE", "");
        std::env::remove_var("UKMA_DB_PATH");
        assert!(shared_document_persistence_from_env()
            .expect("resolves")
            .is_none());
    }
}
