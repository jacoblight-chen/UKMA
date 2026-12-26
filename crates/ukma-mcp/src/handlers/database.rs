//! Database-intelligence operation bindings (register_database).
//!
//! The six Database Intelligence operations (DBAPI-01..06) are thin typed
//! adapters: decode into the canonical request type, call the domain service
//! with the trusted context, encode the response. No business rule lives here.

use super::JobIndex;
use crate::context::OpContext;
use crate::error::from_domain;
use crate::gateway::typed;
use database_intelligence::service::DatabaseService;
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_database(
    gateway: &mut crate::gateway::Gateway,
    service: &Arc<DatabaseService>,
    _jobs: &JobIndex,
) -> Result<(), String> {
    use database_intelligence::domain::{
        DatabaseConnections, DatabaseDisconnect, DatabaseGenerate, DatabaseProfileQuery,
        DatabaseQuery,
    };
    bind!(
        gateway,
        "database.connect",
        service,
        connect,
        database_intelligence::domain::DatabaseConnect
    );
    bind!(
        gateway,
        "database.disconnect",
        service,
        disconnect,
        DatabaseDisconnect
    );
    bind!(
        gateway,
        "database.connections",
        service,
        connections,
        DatabaseConnections
    );
    bind!(
        gateway,
        "database.profile",
        service,
        profile,
        DatabaseProfileQuery
    );
    bind!(gateway, "database.query", service, query, DatabaseQuery);
    bind!(
        gateway,
        "database.generate",
        service,
        generate,
        DatabaseGenerate
    );
    Ok(())
}
