//! MySQL / MariaDB driver (pure-Rust client).

use super::{column_schema, finish_rows, require_select, unavailable};
use database_intelligence::domain::{
    ConnectionSpec, DatabaseEngine, DatabaseError, DbClientResult, Result, SchemaTable,
};
use database_intelligence::service::DatabaseDriverPort;
use mysql::prelude::*;
use mysql::{Conn, OptsBuilder, Value as MySqlValue};

/// MySQL client driver.
#[derive(Debug, Default, Clone, Copy)]
pub struct MysqlClient;

impl MysqlClient {
    /// Split the `host:port` endpoint (default port 3306).
    fn host_port(&self, spec: &ConnectionSpec) -> Result<(String, u16)> {
        match spec.endpoint.rsplit_once(':') {
            Some((host, port)) => match port.parse::<u16>() {
                Ok(port) => Ok((host.to_string(), port)),
                Err(_) => Err(DatabaseError::InvalidArgument {
                    field: "endpoint",
                    reason: format!("port `{port}` is not a number"),
                }),
            },
            None => Ok((spec.endpoint.clone(), 3306)),
        }
    }

    fn connect(&self, spec: &ConnectionSpec) -> Result<Conn> {
        let (host, port) = self.host_port(spec)?;
        let mut builder = OptsBuilder::new()
            .ip_or_hostname(Some(host))
            .tcp_port(port)
            .prefer_socket(false);
        if !spec.database.is_empty() {
            builder = builder.db_name(Some(spec.database.clone()));
        }
        if let Some(credential) = &spec.credential {
            // The credential is `user[:password]`; it is never logged.
            let (user, password) = match credential.split_once(':') {
                Some((user, password)) => (user.to_string(), Some(password.to_string())),
                None => (credential.clone(), None),
            };
            builder = builder.user(Some(user));
            if let Some(password) = password {
                builder = builder.pass(Some(password));
            }
        }
        Conn::new(builder).map_err(|error| unavailable(&spec.connection_id, error))
    }
}

impl DatabaseDriverPort for MysqlClient {
    fn engine(&self) -> DatabaseEngine {
        DatabaseEngine::Mysql
    }

    fn probe(&self, spec: &ConnectionSpec) -> Result<()> {
        self.connect(spec)?;
        Ok(())
    }

    fn introspect(&self, spec: &ConnectionSpec) -> Result<Vec<SchemaTable>> {
        let mut connection = self.connect(spec)?;
        let schema = if spec.database.is_empty() {
            String::from("DATABASE()")
        } else {
            format!("'{}'", spec.database.replace('\'', "''"))
        };
        let names: Vec<(String,)> = connection
            .query(format!(
                "SELECT table_name FROM information_schema.tables \
                 WHERE table_schema = {schema} ORDER BY table_name"
            ))
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        let mut tables = Vec::new();
        for (name,) in names {
            let safe = name.replace('\'', "''");
            let columns: Vec<(String, String, String)> = connection
                .query(format!(
                    "SELECT column_name, data_type, is_nullable \
                     FROM information_schema.columns \
                     WHERE table_schema = {schema} AND table_name = '{safe}' \
                     ORDER BY ordinal_position"
                ))
                .map_err(|error| unavailable(&spec.connection_id, error))?;
            let keys: Vec<String> = connection
                .query(format!(
                    "SELECT column_name FROM information_schema.key_column_usage \
                     WHERE table_schema = {schema} AND table_name = '{safe}' \
                       AND constraint_name = 'PRIMARY' \
                     ORDER BY ordinal_position"
                ))
                .map_err(|error| unavailable(&spec.connection_id, error))?;
            let schema_columns: Vec<_> = columns
                .into_iter()
                .map(|(column_name, data_type, nullable)| {
                    column_schema(
                        &name,
                        &column_name,
                        &data_type,
                        nullable.eq_ignore_ascii_case("YES"),
                        keys.contains(&column_name),
                    )
                })
                .collect();
            tables.push(SchemaTable {
                name,
                columns: schema_columns,
                primary_key: keys,
            });
        }
        Ok(tables)
    }

    fn execute(&self, spec: &ConnectionSpec, sql: &str, max_rows: usize) -> Result<DbClientResult> {
        require_select(sql)?;
        let mut connection = self.connect(spec)?;
        let mut result = connection
            .query_iter(sql)
            .map_err(|error| unavailable(&spec.connection_id, error))?;
        // Column names first (owned), then the rows: the row iterator needs
        // the result mutably, so the metadata borrow must end before it.
        let columns: Vec<String> = result
            .columns()
            .as_ref()
            .iter()
            .map(|column| String::from_utf8_lossy(column.name_ref()).to_string())
            .collect();
        let width = columns.len();
        let mut rows = Vec::new();
        if let Some(rows_iter) = result.iter() {
            for row in rows_iter {
                let mut row = row.map_err(|error| unavailable(&spec.connection_id, error))?;
                let mut values = Vec::with_capacity(width);
                for index in 0..width {
                    values.push(match row.take::<MySqlValue, _>(index) {
                        Some(value) => mysql_value_to_json(&value),
                        None => serde_json::Value::Null,
                    });
                }
                rows.push(values);
                if rows.len() > max_rows {
                    break;
                }
            }
        }
        Ok(finish_rows(columns, rows, max_rows))
    }
}

fn mysql_value_to_json(value: &MySqlValue) -> serde_json::Value {
    match value {
        MySqlValue::NULL => serde_json::Value::Null,
        MySqlValue::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => serde_json::Value::String(text.to_string()),
            Err(_) => serde_json::Value::String(format!("0x{}", hex(bytes))),
        },
        MySqlValue::Int(value) => serde_json::json!(value),
        MySqlValue::UInt(value) => serde_json::json!(value),
        MySqlValue::Float(value) => serde_json::json!(value),
        MySqlValue::Double(value) => serde_json::json!(value),
        MySqlValue::Date(year, month, day, hour, minute, second, micros) => {
            serde_json::Value::String(format!(
                "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{micros:06}"
            ))
        }
        MySqlValue::Time(negative, days, hours, minutes, seconds, micros) => {
            serde_json::Value::String(format!(
                "{}{} days {:02}:{:02}:{:02}.{micros:06}",
                if *negative { "-" } else { "" },
                days,
                hours,
                minutes,
                seconds
            ))
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
