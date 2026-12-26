//! `database.profile` (DBAPI-04): read or (re)build one connection's
//! database profile by introspecting the live schema through the driver.

use crate::domain::{DatabaseError, DatabaseProfile, DatabaseProfileQuery, Result};
use crate::service::DatabaseService;
use ukma_contracts::RequestContext;

impl DatabaseService {
    /// Read the cached profile, or introspect the live schema and cache it.
    pub fn profile(
        &self,
        ctx: &RequestContext,
        request: &DatabaseProfileQuery,
    ) -> Result<DatabaseProfile> {
        self.require_scope(ctx, crate::service::SCOPE_READ)?;
        let scope = (ctx.scope.tenant_id.clone(), ctx.scope.project_id.clone());
        let key = (
            scope.0.clone(),
            scope.1.clone(),
            request.connection_id.clone(),
        );
        // Fast path: the cached profile without a refresh.
        {
            let state = self.state();
            if !request.refresh {
                if let Some(record) = state.profiles.get(&key) {
                    return Ok(record.profile.clone());
                }
            }
            let record = state
                .connections
                .get(&key)
                .ok_or_else(|| DatabaseError::NotFound {
                    resource: format!("connection `{}`", request.connection_id),
                })?;
            let engine = record.spec.engine;
            let driver = state.drivers.get(&engine).cloned().ok_or_else(|| {
                DatabaseError::CapabilityUnavailable {
                    engine: engine.as_str().to_string(),
                }
            })?;
            let spec = record.spec.clone();
            drop(state);
            // Introspection happens outside the state lock: a slow round-trip
            // to the target database must not block unrelated operations.
            let tables = driver.introspect(&spec).map_err(|error| match error {
                DatabaseError::SourceUnavailable { .. } => error,
                _ => DatabaseError::SourceUnavailable {
                    connection_id: request.connection_id.clone(),
                    reason: error.to_string(),
                },
            })?;
            let profile = DatabaseProfile {
                connection_id: request.connection_id.clone(),
                engine: engine.as_str().to_string(),
                database: spec.database.clone(),
                built_at: rfc3339_utc_now(),
                tables,
            };
            self.state().profiles.insert(
                key,
                crate::service::ProfileRecord {
                    profile: profile.clone(),
                },
            );
            Ok(profile)
        }
    }

    pub(crate) fn cached_profile(
        &self,
        ctx: &RequestContext,
        connection_id: &str,
    ) -> Result<DatabaseProfile> {
        let key = (
            ctx.scope.tenant_id.clone(),
            ctx.scope.project_id.clone(),
            connection_id.to_string(),
        );
        let state = self.state();
        state
            .profiles
            .get(&key)
            .map(|record| record.profile.clone())
            .ok_or_else(|| DatabaseError::InvalidArgument {
                field: "connection_id",
                reason: format!(
                    "no profile is built for connection `{connection_id}`; run database.profile first"
                ),
            })
    }

    pub(crate) fn driver_for(
        &self,
        ctx: &RequestContext,
        connection_id: &str,
    ) -> Result<(
        std::sync::Arc<dyn crate::service::DatabaseDriverPort>,
        crate::domain::ConnectionSpec,
    )> {
        let key = (
            ctx.scope.tenant_id.clone(),
            ctx.scope.project_id.clone(),
            connection_id.to_string(),
        );
        let state = self.state();
        let record = state
            .connections
            .get(&key)
            .ok_or_else(|| DatabaseError::NotFound {
                resource: format!("connection `{connection_id}`"),
            })?;
        let engine = record.spec.engine;
        let driver = state.drivers.get(&engine).cloned().ok_or_else(|| {
            DatabaseError::CapabilityUnavailable {
                engine: engine.as_str().to_string(),
            }
        })?;
        Ok((driver, record.spec.clone()))
    }
}

/// Current instant as an RFC 3339 UTC second-precision string.
fn rfc3339_utc_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|delta| delta.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    let seconds_of_day = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60
    )
}

/// Days-since-epoch → (year, month, day), the standard civil algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let prev_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * prev_month + 2) / 5 + 1) as u32;
    let month = (if prev_month < 10 {
        prev_month + 3
    } else {
        prev_month - 9
    }) as u32;
    (year + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::civil_from_days;

    #[test]
    fn the_civil_algorithm_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-01-01: 56 years * 365 + 14 leap days (1972..2024).
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}
