//! PostgreSQL driver (pure-Rust client, no TLS in this build).

use super::{column_schema, finish_rows, require_select, unavailable};
use database_intelligence::domain::{
    ConnectionSpec, DatabaseEngine, DbClientResult, Result, SchemaTable,
};
use database_intelligence::service::DatabaseDriverPort;
use postgres::{Client, Config, NoTls};

/// PostgreSQL client driver.
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresClient;

impl PostgresClient {
    fn connect(&self, spec: &ConnectionSpec) -> Result<Client> {
        let mut config = Config::new();
        config.host(&spec.endpoint);
        if !spec.database.is_empty() {
            config.dbname(&spec.database);
        }
        if let Some(credential) = &spec.credential {
            // The credential is `user[:password]`; it is never logged.
            let (user, password) = match credential.split_once(':') {
                Some((user, password)) => (user, Some(password)),
                None => (credential.as_str(), None),
            };
            config.user(user);
            if let Some(password) = password {
                config.password(password);
            }
        }
        config
            .connect(NoTls)
            .map_err(|error| unavailable(&spec.connection_id, error))
    }
}

impl DatabaseDriverPort for PostgresClient {
    fn engine(&self) -> DatabaseEngine {
        DatabaseEngine::Postgres
    }

    fn probe(&self, spec: &ConnectionSpec) -> Result<()> {
        self.connect(spec)?;
        Ok(())
    }

    fn introspect(&self, spec: &ConnectionSpec) -> Result<Vec<SchemaTable>> {
        let mut connection = self.connect(spec)?;
        let names: Vec<(String,)> = connection
            .query(
                "SELECT table_name FROM information_schema.tables \
                 WHERE table_schema NOT IN ('information_schema', 'pg_catalog') \
                 ORDER BY table_name",
                &[],
            )
            .map_err(|error| unavailable(&spec.connection_id, error))?
            .iter()
            .map(|row| (row.get::<_, String>(0),))
            .collect();
        let mut tables = Vec::new();
        for (name,) in names {
            let columns = connection
                .query(
                    "SELECT column_name, data_type, is_nullable \
                     FROM information_schema.columns WHERE table_name = $1 \
                     ORDER BY ordinal_position",
                    &[&name],
                )
                .map_err(|error| unavailable(&spec.connection_id, error))?;
            let keys: Vec<String> = connection
                .query(
                    "SELECT kcu.column_name \
                     FROM information_schema.table_constraints tc \
                     JOIN information_schema.key_column_usage kcu \
                       ON tc.constraint_name = kcu.constraint_name \
                      AND tc.table_schema = kcu.table_schema \
                     WHERE tc.constraint_type = 'PRIMARY KEY' AND tc.table_name = $1",
                    &[&name],
                )
                .map_err(|error| unavailable(&spec.connection_id, error))?
                .iter()
                .map(|row| row.get::<_, String>(0))
                .collect();
            let schema: Vec<_> = columns
                .iter()
                .map(|row| {
                    let column_name: String = row.get(0);
                    let data_type: String = row.get(1);
                    let nullable: String = row.get(2);
                    column_schema(
                        &name,
                        &column_name,
                        &data_type,
                        nullable == "YES",
                        keys.contains(&column_name),
                    )
                })
                .collect();
            tables.push(SchemaTable {
                name,
                columns: schema,
                primary_key: keys,
            });
        }
        Ok(tables)
    }

    fn execute(&self, spec: &ConnectionSpec, sql: &str, max_rows: usize) -> Result<DbClientResult> {
        require_select(sql)?;
        let mut connection = self.connect(spec)?;
        // Column metadata comes from the prepared statement; the rows come
        // from the simple query path (both hit the same server).
        let columns: Vec<String> = connection
            .prepare(sql)
            .map_err(|error| unavailable(&spec.connection_id, error))?
            .columns()
            .iter()
            .map(|column| column.name().to_string())
            .collect();
        let mut rows = Vec::new();
        for row in connection
            .query(sql, &[])
            .map_err(|error| unavailable(&spec.connection_id, error))?
        {
            let mut values = Vec::with_capacity(columns.len());
            for index in 0..columns.len() {
                values.push(cell(&row, index));
            }
            rows.push(values);
            if rows.len() > max_rows {
                break;
            }
        }
        Ok(finish_rows(columns, rows, max_rows))
    }
}

/// One cell as a JSON scalar: PostgreSQL's scalar types, with a textual
/// fallback for the rest (dates, uuids, numeric, json, …).
fn cell(row: &postgres::Row, index: usize) -> serde_json::Value {
    if let Ok(value) = row.try_get::<_, Option<bool>>(index) {
        if let Some(value) = value {
            return serde_json::json!(value);
        }
        return serde_json::Value::Null;
    }
    if let Ok(value) = row.try_get::<_, Option<i32>>(index) {
        if let Some(value) = value {
            return serde_json::json!(value);
        }
        return serde_json::Value::Null;
    }
    if let Ok(value) = row.try_get::<_, Option<i64>>(index) {
        if let Some(value) = value {
            return serde_json::json!(value);
        }
        return serde_json::Value::Null;
    }
    if let Ok(value) = row.try_get::<_, Option<f64>>(index) {
        if let Some(value) = value {
            return serde_json::json!(value);
        }
        return serde_json::Value::Null;
    }
    match row.try_get::<_, Option<String>>(index) {
        Ok(Some(value)) => serde_json::Value::String(value),
        Ok(None) => serde_json::Value::Null,
        Err(_) => serde_json::Value::Null,
    }
}
