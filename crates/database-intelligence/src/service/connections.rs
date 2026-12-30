//! `database.connect` / `database.disconnect` / `database.connections`
//! (DBAPI-01..03): the dynamic connection registry.

use crate::domain::{
    ConnectionAck, ConnectionListView, ConnectionSpec, ConnectionView, DatabaseAck,
    DatabaseConnect, DatabaseConnections, DatabaseDisconnect, DatabaseEngine, DatabaseError,
    Result,
};
use crate::service::DatabaseService;
use ukma_contracts::RequestContext;

impl DatabaseService {
    /// `database.connect`: register (or replace) one connection in the
    /// caller's scope. When a driver for the engine is attached the target is
    /// probed once; a probe failure is reported on the view, not silently
    /// swallowed — the registration itself stands (the caller may fix the
    /// network and re-probe via `database.profile`).
    pub fn connect(
        &self,
        ctx: &RequestContext,
        request: &DatabaseConnect,
    ) -> Result<ConnectionAck> {
        self.require_scope(ctx, crate::service::SCOPE_CONNECT)?;
        let engine = DatabaseEngine::parse(&request.engine).ok_or_else(|| {
            DatabaseError::InvalidArgument {
                field: "engine",
                reason: format!("unknown engine `{}`", request.engine),
            }
        })?;
        let endpoint = request.endpoint.trim();
        if endpoint.is_empty() {
            return Err(DatabaseError::InvalidArgument {
                field: "endpoint",
                reason: "the endpoint must not be empty".into(),
            });
        }
        let connection_id = match request.connection_id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => derive_connection_id(engine, endpoint, &request.database),
        };
        let spec = ConnectionSpec {
            connection_id: connection_id.clone(),
            engine,
            endpoint: endpoint.to_string(),
            database: request.database.trim().to_string(),
            credential: request.credential.clone(),
        };
        let key = (
            ctx.scope.tenant_id.clone(),
            ctx.scope.project_id.clone(),
            connection_id.clone(),
        );
        let created = {
            let state = self.state();
            !state.connections.contains_key(&key)
        };
        let driver = {
            let state = self.state();
            state.drivers.get(&engine).cloned()
        };
        // The probe is network I/O: run it **without** the service-wide lock
        // (the `profile` path deliberately drops the lock first — holding it
        // across a probe would stall every other database operation).
        let last_probe = match driver {
            Some(driver) => match driver.probe(&spec) {
                Ok(()) => Some("ok".to_string()),
                Err(_) => Some("unreachable".to_string()),
            },
            None => None,
        };
        let mut state = self.state();
        // A replaced spec invalidates the cached profile: the profile was
        // built against the old endpoint/database, and `database.query` must
        // never plan against a stale schema while executing against the new
        // target (the 2026-12 audit finding). The credential is deliberately
        // not part of the comparison — it does not change the schema.
        if let Some(existing) = state.connections.get(&key) {
            let spec_changed = existing.spec.engine != spec.engine
                || existing.spec.endpoint != spec.endpoint
                || existing.spec.database != spec.database;
            if spec_changed {
                state.profiles.remove(&key);
            }
        }
        state.connections.insert(
            key.clone(),
            crate::service::ConnectionRecord {
                spec,
                last_probe: last_probe.clone(),
            },
        );
        drop(state);
        Ok(ConnectionAck {
            connection: ConnectionView {
                connection_id,
                engine: engine.as_str().to_string(),
                endpoint: endpoint.to_string(),
                database: request.database.trim().to_string(),
                profile_built: false,
                last_probe,
            },
            created,
        })
    }

    /// `database.disconnect`: remove a connection (and its cached profile).
    pub fn disconnect(
        &self,
        ctx: &RequestContext,
        request: &DatabaseDisconnect,
    ) -> Result<DatabaseAck> {
        self.require_scope(ctx, crate::service::SCOPE_CONNECT)?;
        let key = (
            ctx.scope.tenant_id.clone(),
            ctx.scope.project_id.clone(),
            request.connection_id.clone(),
        );
        let mut state = self.state();
        if state.connections.remove(&key).is_none() {
            return Err(DatabaseError::NotFound {
                resource: format!("connection `{}`", request.connection_id),
            });
        }
        let profile_dropped = state.profiles.remove(&key).is_some();
        drop(state);
        Ok(DatabaseAck {
            connection_id: request.connection_id.clone(),
            profile_dropped,
        })
    }

    /// `database.connections`: list the connections visible in the caller's
    /// scope (exact `(tenant, project)` match — no cross-scope visibility).
    pub fn connections(
        &self,
        ctx: &RequestContext,
        request: &DatabaseConnections,
    ) -> Result<ConnectionListView> {
        self.require_scope(ctx, crate::service::SCOPE_READ)?;
        let scope = (ctx.scope.tenant_id.clone(), ctx.scope.project_id.clone());
        let state = self.state();
        let connections: Vec<ConnectionView> = state
            .connections
            .iter()
            .filter(|((tenant, project, _), _)| *tenant == scope.0 && *project == scope.1)
            .map(|((_, _, connection_id), record)| ConnectionView {
                connection_id: connection_id.clone(),
                engine: record.spec.engine.as_str().to_string(),
                endpoint: record.spec.endpoint.clone(),
                database: record.spec.database.clone(),
                profile_built: request.include_profiles
                    && state.profiles.contains_key(&(
                        scope.0.clone(),
                        scope.1.clone(),
                        connection_id.clone(),
                    )),
                last_probe: record.last_probe.clone(),
            })
            .collect();
        drop(state);
        Ok(ConnectionListView { connections })
    }
}

/// A deterministic connection id when the caller names none: engine + a
/// stable hash of the endpoint/database (no credential participates).
///
/// Public so the `ukma db-setup` wizard derives the same id a boot-time
/// auto-connect would derive for an entry that names no `connection_id`.
pub fn derive_connection_id(engine: DatabaseEngine, endpoint: &str, database: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(engine.as_str().as_bytes());
    hasher.update(b"\n");
    hasher.update(endpoint.as_bytes());
    hasher.update(b"\n");
    hasher.update(database.as_bytes());
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{engine}-{}", &digest[..12])
}
