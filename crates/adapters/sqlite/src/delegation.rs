//! Durable delegation-task backend (profile B): the connector task store's
//! records persisted in a real SQL table.
//!
//! This is the [`DelegationBackend`] implementation for the seam defined in
//! `code-intelligence::connector_delegation` — the store owns the policy
//! (verdicts, credential stripping, bounded monitoring); this backend only
//! persists and restores whole task records. Two invariants ride on top of
//! the seam's contract and are pinned here:
//!
//! - **a persisted record is secret-free**: the store strips `auth_config`
//!   *before* a task can reach the backend, so this module never sees a
//!   credential — and the schema has no column that could carry one;
//! - **restart recovery is whole-record**: `load` returns every persisted
//!   task; a corrupt row is skipped (a wrong edge is worse than a missing
//!   one), never guessed into a task.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use code_intelligence::connector_delegation::{DelegationBackend, DelegationTask};
use rusqlite::Connection;

/// The table name (its own file per deployment; the graph DB stays separate).
const TABLE: &str = "delegation_tasks";

/// A SQLite-backed delegation-task store.
pub struct SqliteDelegationBackend {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl SqliteDelegationBackend {
    /// Open (creating if needed) the database at `path` and ensure the table.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let conn = Connection::open(&path)
            .map_err(|e| format!("delegation backend open {}: {e}", path.display()))?;
        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS {TABLE} (
                id TEXT PRIMARY KEY,
                add_type TEXT NOT NULL,
                payload TEXT NOT NULL,
                state TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                credentials_pending INTEGER NOT NULL,
                attempts INTEGER NOT NULL
            );"
        ))
        .map_err(|e| format!("delegation backend schema: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    /// The database file this backend writes to.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl DelegationBackend for SqliteDelegationBackend {
    fn load(&self) -> Vec<DelegationTask> {
        let conn = self.conn.lock().expect("delegation lock");
        let mut stmt = match conn.prepare(&format!(
            "SELECT id, add_type, payload, state, created_at_ms, updated_at_ms, \
             credentials_pending, attempts FROM {TABLE} ORDER BY id"
        )) {
            Ok(stmt) => stmt,
            // A database that will not even prepare is empty as far as this
            // process is concerned; the deployment surfaces the open error,
            // the store boots with an empty queue (never fabricated tasks).
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| {
            let payload: String = row.get(2)?;
            let state: String = row.get(3)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                payload,
                state,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, bool>(6)?,
                row.get::<_, i32>(7)?,
            ))
        }) {
            Ok(rows) => rows,
            // A query that will not run is an empty queue for this process,
            // never fabricated tasks.
            Err(_) => return Vec::new(),
        };
        rows.filter_map(|row| {
            // A corrupt row is skipped, never guessed into a task.
            let row = row.ok()?;
            let payload: serde_json::Value = serde_json::from_str(&row.2).ok()?;
            let state: serde_json::Value = serde_json::from_str(&row.3).ok()?;
            let state: code_intelligence::connector_delegation::TaskState =
                serde_json::from_value(state).ok()?;
            Some(DelegationTask {
                id: row.0,
                add_type: row.1,
                payload,
                state,
                created_at_ms: row.4 as u64,
                updated_at_ms: row.5 as u64,
                credentials_pending: row.6,
                attempts: row.7 as u32,
            })
        })
        .collect()
    }

    fn save(&self, task: &DelegationTask) {
        let conn = self.conn.lock().expect("delegation lock");
        let state = serde_json::to_string(&task.state).unwrap_or_else(|_| "\"Queued\"".to_string());
        let payload = serde_json::to_string(&task.payload).unwrap_or_else(|_| "{}".to_string());
        // The upsert writes whole records; the schema carries no credential
        // column, so a stripped task is the only thing that can land here.
        let _ = conn.execute(
            &format!(
                "INSERT INTO {TABLE} \
                 (id, add_type, payload, state, created_at_ms, updated_at_ms, \
                  credentials_pending, attempts) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT(id) DO UPDATE SET \
                 add_type=excluded.add_type, payload=excluded.payload, \
                 state=excluded.state, updated_at_ms=excluded.updated_at_ms, \
                 credentials_pending=excluded.credentials_pending, \
                 attempts=excluded.attempts"
            ),
            (
                &task.id,
                &task.add_type,
                &payload,
                &state,
                task.created_at_ms as i64,
                task.updated_at_ms as i64,
                task.credentials_pending,
                task.attempts as i32,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use code_intelligence::connector_delegation::{
        ConnectorTaskStore, TaskState, DEFAULT_TASK_WINDOW_MS,
    };

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ukma-delegation-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("delegation.sqlite")
    }

    #[test]
    fn a_published_task_survives_a_restart() {
        let path = temp_path("restart");
        let id = {
            let backend = SqliteDelegationBackend::open(&path).expect("open");
            let store = ConnectorTaskStore::with_backend(Box::new(backend));
            let id = store.publish("git", serde_json::json!({"add_type": "git"}), 1_000);
            store.mark_submitted(&id, 2_000);
            id
        }; // first process "exits"
        {
            let backend = SqliteDelegationBackend::open(&path).expect("reopen");
            let store = ConnectorTaskStore::with_backend(Box::new(backend));
            let tasks = store.all_tasks();
            assert_eq!(tasks.len(), 1, "the task survived the restart");
            assert_eq!(tasks[0].id, id);
            // The state persisted at its last change (Submitted), not reset.
            assert_eq!(tasks[0].state, TaskState::Submitted);
            assert_eq!(tasks[0].attempts, 1);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_terminal_state_persists_and_never_revives() {
        let path = temp_path("terminal");
        let id = {
            let backend = SqliteDelegationBackend::open(&path).expect("open");
            let store = ConnectorTaskStore::with_backend(Box::new(backend));
            let id = store.publish("git", serde_json::json!({}), 1_000);
            store.mark_succeeded(&id, 2_000);
            id
        };
        let backend = SqliteDelegationBackend::open(&path).expect("reopen");
        let store = ConnectorTaskStore::with_backend(Box::new(backend));
        let task = store.get(&id).expect("task restored");
        assert_eq!(task.state, TaskState::Succeeded);
        // A restored terminal task stays terminal (the transition guard reads
        // the restored state, not a fresh one).
        assert!(store.mark_submitted(&id, 3_000).is_none());
        assert!(store.active_tasks().is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn expiry_persists_and_a_corrupt_row_is_skipped_not_guessed() {
        let path = temp_path("corrupt");
        let id = {
            let backend = SqliteDelegationBackend::open(&path).expect("open");
            let store = ConnectorTaskStore::with_backend(Box::new(backend));
            let id = store.publish("git", serde_json::json!({}), 1_000);
            let expired =
                store.expire_stale(1_000 + DEFAULT_TASK_WINDOW_MS + 1, DEFAULT_TASK_WINDOW_MS);
            assert_eq!(expired, vec![id.clone()]);
            id
        };
        // Corrupt one row's payload JSON: the load must skip it, not guess.
        {
            let conn = Connection::open(&path).expect("raw open");
            conn.execute(
                &format!("UPDATE {TABLE} SET payload = '{{not json' WHERE id = ?1"),
                rusqlite::params![id],
            )
            .expect("corrupt");
        }
        let backend = SqliteDelegationBackend::open(&path).expect("reopen");
        let store = ConnectorTaskStore::with_backend(Box::new(backend));
        assert!(
            store.all_tasks().is_empty(),
            "a corrupt row is skipped, never guessed into a task"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn the_persisted_records_carry_no_credentials() {
        // The end-to-end credential rule across the seam: a credentialed
        // delegation publishes → the store strips → the backend persists →
        // the raw database file contains no secret.
        let path = temp_path("secret");
        {
            let backend = SqliteDelegationBackend::open(&path).expect("open");
            let store = ConnectorTaskStore::with_backend(Box::new(backend));
            let id = store.publish(
                "git",
                serde_json::json!({
                    "add_type": "git",
                    "param_config": {"branch": "main"},
                    "auth_config": {"token": "ghp_durable_secret"},
                }),
                1_000,
            );
            store.mark_submitted(&id, 2_000);
        }
        // Read the raw file bytes: the secret must appear nowhere.
        let bytes = std::fs::read(&path).expect("read db file");
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("ghp_durable_secret"),
            "the persisted database carries no credential"
        );
        // And the restored task records the strip, not the secret.
        let backend = SqliteDelegationBackend::open(&path).expect("reopen");
        let store = ConnectorTaskStore::with_backend(Box::new(backend));
        let task = store.all_tasks().remove(0);
        assert!(task.credentials_pending);
        assert!(task.payload.get("auth_config").is_none());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }
}
