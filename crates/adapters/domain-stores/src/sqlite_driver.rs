//! SQLite driver: database files and `:memory:` targets (bundled rusqlite).

use super::{column_schema, finish_rows, require_select, unavailable};
use database_intelligence::domain::{
    ConnectionSpec, DatabaseEngine, DbClientResult, Result, SchemaTable,
};
use database_intelligence::service::DatabaseDriverPort;
use rusqlite::{types::ValueRef, Connection};

/// SQLite client driver.
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteClient;

impl SqliteClient {
    /// Open the target database (the endpoint is a file path or `:memory:`).
    fn open(&self, spec: &ConnectionSpec) -> Result<Connection> {
        Connection::open(&spec.endpoint).map_err(|error| unavailable(&spec.connection_id, error))
    }
}

impl DatabaseDriverPort for SqliteClient {
    fn engine(&self) -> DatabaseEngine {
        DatabaseEngine::Sqlite
    }

    fn probe(&self, spec: &ConnectionSpec) -> Result<()> {
        self.open(spec)?;
        Ok(())
    }

    fn introspect(&self, spec: &ConnectionSpec) -> Result<Vec<SchemaTable>> {
        let connection = self.open(spec)?;
        let mut tables = Vec::new();
        // User tables only, in name order (deterministic profiles).
        let mut statement = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        let names: Vec<String> = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| unavailable(&spec.connection_id, error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        for name in names {
            // pragma_table_info gives name/type/notnull/pk in declared order.
            let mut columns = connection
                .prepare(&format!(
                    "SELECT name, type, \"notnull\", pk FROM pragma_table_info('{}')",
                    name.replace('\'', "''")
                ))
                .map_err(|error| unavailable(&spec.connection_id, error))?;
            let schema = columns
                .query_map([], |row| {
                    let column_name: String = row.get(0)?;
                    let data_type: String = row.get(1)?;
                    let notnull: i64 = row.get(2)?;
                    let pk: i64 = row.get(3)?;
                    Ok(column_schema(
                        &name,
                        &column_name,
                        &data_type,
                        notnull == 0,
                        pk > 0,
                    ))
                })
                .map_err(|error| unavailable(&spec.connection_id, error))?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| unavailable(&spec.connection_id, error))?;
            let primary_key: Vec<String> = schema
                .iter()
                .filter(|column| column.primary_key)
                .map(|column| column.name.clone())
                .collect();
            tables.push(SchemaTable {
                name,
                columns: schema,
                primary_key,
            });
        }
        Ok(tables)
    }

    fn execute(&self, spec: &ConnectionSpec, sql: &str, max_rows: usize) -> Result<DbClientResult> {
        require_select(sql)?;
        let connection = self.open(spec)?;
        let mut statement = connection
            .prepare(sql)
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        let column_count = statement.column_count();
        let mut columns = Vec::with_capacity(column_count);
        for index in 0..column_count {
            let name = match statement.column_name(index) {
                Ok(name) => name.to_string(),
                Err(_) => format!("column_{index}"),
            };
            columns.push(name);
        }
        let mapped = statement
            .query_map([], |row: &rusqlite::Row| {
                let mut values = Vec::with_capacity(column_count);
                for index in 0..column_count {
                    values.push(match row.get_ref(index)? {
                        ValueRef::Null => serde_json::Value::Null,
                        ValueRef::Integer(number) => serde_json::json!(number),
                        ValueRef::Real(number) => serde_json::json!(number),
                        ValueRef::Text(text) => {
                            serde_json::Value::String(String::from_utf8_lossy(text).to_string())
                        }
                        ValueRef::Blob(blob) => {
                            serde_json::Value::String(format!("0x{}", hex(blob)))
                        }
                    });
                }
                Ok(values)
            })
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        let mut rows = Vec::new();
        for values in mapped {
            rows.push(values.map_err(|error| unavailable(&spec.connection_id, error))?);
            if rows.len() > max_rows {
                break;
            }
        }
        Ok(finish_rows(columns, rows, max_rows))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(endpoint: String) -> ConnectionSpec {
        ConnectionSpec {
            connection_id: "test".into(),
            engine: DatabaseEngine::Sqlite,
            endpoint,
            database: String::new(),
            credential: None,
        }
    }

    #[test]
    fn the_sqlite_driver_introspects_and_executes() {
        // A file-backed database: `:memory:` gives every open its own database.
        let path = std::env::temp_dir().join(format!(
            "ukma-dbclient-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        {
            let connection = rusqlite::Connection::open(&path).expect("created");
            connection
                .execute_batch(
                    "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL); \
                     INSERT INTO users (email) VALUES ('ada@example.com');",
                )
                .expect("seeded");
        }
        let spec = spec(path.to_string_lossy().to_string());
        let driver = SqliteClient;
        driver.probe(&spec).expect("probed");
        let tables = driver.introspect(&spec).expect("introspected");
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].name, "users");
        assert_eq!(tables[0].primary_key, vec!["id".to_string()]);
        let result = driver
            .execute(&spec, "SELECT id, email FROM users LIMIT 10", 10)
            .expect("executed");
        assert_eq!(result.columns, vec!["id", "email"]);
        assert_eq!(result.rows.len(), 1);
        assert!(!result.truncated);
        // A non-SELECT is refused, never executed.
        assert_eq!(
            driver
                .execute(&spec, "DELETE FROM users", 10)
                .expect_err("refused")
                .code(),
            "INVALID_ARGUMENT"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unreachable_endpoint_is_source_unavailable() {
        let spec = spec("Z:\\definitely\\not\\a\\database.sqlite".to_string());
        assert_eq!(
            SqliteClient.probe(&spec).expect_err("refused").code(),
            "SOURCE_UNAVAILABLE"
        );
    }
}
