//! The environment driver wiring (DBAPI composition attach point).
//!
//! `Services::with_db_drivers_from_env` attaches a driver per engine when
//! the deployment sets `UKMA_DB_SQLITE_ENDPOINT` (and the matching feature
//! is on). The tests here pin the *env semantics*: nothing set means
//! nothing attached (fail-closed, `CAPABILITY_UNAVAILABLE`), and a set
//! variable attaches its engine. The env is process-wide, so the two
//! scenarios run under a mutex and each restores what it changed.

use std::sync::Mutex;

use ukma_mcp::Services;

/// Serialises the env-mutating tests: `std::env::set_var` is process-wide.
static ENV_LOCK: Mutex<()> = Mutex::new(());

const SQLITE_VAR: &str = "UKMA_DB_SQLITE_ENDPOINT";

/// The database service behind a wired builder answers the driver question.
fn driver_attached(services: &Services) -> bool {
    // `database.profile` on a connected sqlite engine succeeds only when the
    // driver is attached; the direct probe is the capability the service
    // reports through its own state.
    let service = &services.database;
    service.has_driver(database_intelligence::domain::DatabaseEngine::Sqlite)
}

#[test]
#[cfg(feature = "dbclients")]
fn the_sqlite_driver_attaches_when_the_endpoint_variable_is_set() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let previous = std::env::var(SQLITE_VAR).ok();
    std::env::set_var(SQLITE_VAR, ":memory:");
    let attached = driver_attached(&Services::in_memory().with_db_drivers_from_env());
    match previous {
        Some(value) => std::env::set_var(SQLITE_VAR, value),
        None => std::env::remove_var(SQLITE_VAR),
    }
    assert!(
        attached,
        "UKMA_DB_SQLITE_ENDPOINT set with the dbclients feature must attach the sqlite driver"
    );
}

#[test]
fn no_endpoint_variable_attaches_no_driver() {
    // Without the `dbclients` feature nothing can attach, with it or not —
    // the fail-closed property holds in both configurations.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let previous = std::env::var(SQLITE_VAR).ok();
    std::env::remove_var(SQLITE_VAR);
    let attached = driver_attached(&Services::in_memory().with_db_drivers_from_env());
    match previous {
        Some(value) => std::env::set_var(SQLITE_VAR, value),
        None => std::env::remove_var(SQLITE_VAR),
    }
    assert!(
        !attached,
        "no endpoint configured must attach nothing: the engine stays CAPABILITY_UNAVAILABLE"
    );
}
