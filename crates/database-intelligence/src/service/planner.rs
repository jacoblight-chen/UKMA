//! The deterministic query planner (DBAPI-05).
//!
//! Two strategies, both grounded in the connection's profile:
//! - **passthrough**: the question is a `SELECT` statement; its table
//!   references are validated against the profile and a `LIMIT` is enforced;
//! - **profile-match**: the question's tokens are scored against the
//!   profile's table and column names; the best-scoring table (deterministic
//!   tie-break by name) supplies the SQL.
//!
//! The planner never invents a table or column that the profile does not
//! name: a question with no match is `INVALID_ARGUMENT`, not a guess.

use crate::domain::{
    DatabaseError, DatabaseProfile, QueryPlan, QueryStrategy, Result, SchemaTable,
};

/// Tokens shorter than this (after trimming) carry no signal.
const MIN_TOKEN_LEN: usize = 2;

/// Plan one query against one profile.
///
/// `max_rows` is the enforced ceiling: the plan's `LIMIT` is `max_rows + 1`,
/// one probe row past the ceiling, so the driver can prove whether more rows
/// exist and report truncation honestly (`finish_rows` trims back to
/// `max_rows`). A plan capped at exactly `max_rows` could never show that
/// more rows exist — the extra row is the evidence.
pub(crate) fn plan_query(
    profile: &DatabaseProfile,
    query: &str,
    max_rows: usize,
) -> Result<QueryPlan> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(DatabaseError::InvalidArgument {
            field: "query",
            reason: "the query must not be empty".into(),
        });
    }
    if max_rows == 0 {
        return Err(DatabaseError::InvalidArgument {
            field: "max_rows",
            reason: "max_rows must be at least 1".into(),
        });
    }
    if is_passthrough(trimmed) {
        return passthrough_plan(profile, trimmed, max_rows);
    }
    // The planner serves reads only. A statement that *begins* with a DDL/DML
    // verb is never a natural-language question, so refusing it here names the
    // real reason instead of letting it fall into profile-match (where an
    // empty profile would answer "no tables to match" — true, but misleading).
    if is_write_statement(trimmed) {
        return Err(DatabaseError::InvalidArgument {
            field: "query",
            reason: format!(
                "the query surface is read-only; `{}` is a write statement — only SELECT statements (or plain-language questions) are planned",
                trimmed.split_whitespace().next().unwrap_or(trimmed).to_ascii_uppercase()
            ),
        });
    }
    profile_match_plan(profile, trimmed, max_rows)
}

/// Whether the text *begins* with a SQL data-definition or data-manipulation
/// verb. Only the leading word is considered, so a plain-language question
/// that merely contains "delete" or "create" mid-sentence still profiles.
fn is_write_statement(text: &str) -> bool {
    const WRITE_VERBS: [&str; 10] = [
        "insert", "update", "delete", "create", "drop", "alter", "truncate", "replace", "merge",
        "upsert",
    ];
    let first = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    WRITE_VERBS.contains(&first.as_str())
}

/// Whether the text reads as a SQL statement (a leading `SELECT`).
fn is_passthrough(text: &str) -> bool {
    text.to_ascii_lowercase().starts_with("select")
}

/// Extract the lowercase word tokens of a question or statement.
fn tokens(text: &str) -> Vec<String> {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .to_ascii_lowercase()
        .split_whitespace()
        .filter(|token| token.len() >= MIN_TOKEN_LEN)
        .map(str::to_string)
        .collect()
}

/// Split an identifier on `_` and `-` into its word parts.
fn identifier_parts(name: &str) -> Vec<String> {
    name.to_ascii_lowercase()
        .split(['_', '-', ' '])
        .filter(|part| part.len() >= MIN_TOKEN_LEN)
        .map(str::to_string)
        .collect()
}

/// Passthrough: validate every `FROM`/`JOIN` table against the profile and
/// append the ceiling `LIMIT` when the statement has none.
fn passthrough_plan(profile: &DatabaseProfile, sql: &str, max_rows: usize) -> Result<QueryPlan> {
    let referenced = referenced_tables(sql);
    if referenced.is_empty() {
        return Err(DatabaseError::InvalidArgument {
            field: "query",
            reason: "the SELECT statement names no table (no FROM clause)".into(),
        });
    }
    for table in &referenced {
        let known = profile
            .tables
            .iter()
            .any(|candidate| candidate.name.eq_ignore_ascii_case(table));
        if !known {
            return Err(DatabaseError::InvalidArgument {
                field: "query",
                reason: format!(
                    "table `{table}` is not in the profile (run database.profile first)"
                ),
            });
        }
    }
    let bounded = if sql.to_ascii_lowercase().contains("limit") {
        sql.to_string()
    } else {
        // One row past the ceiling: the probe row that proves truncation.
        format!("{sql} LIMIT {}", max_rows + 1)
    };
    Ok(QueryPlan {
        sql: bounded,
        tables: referenced,
        strategy: QueryStrategy::Passthrough,
        row_limit: max_rows,
    })
}

/// The table names a `SELECT` reads: the identifier after each `FROM`/`JOIN`.
fn referenced_tables(sql: &str) -> Vec<String> {
    let words: Vec<String> = sql
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .to_ascii_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut tables = Vec::new();
    let mut index = 0;
    while index < words.len() {
        if (words[index] == "from" || words[index] == "join") && index + 1 < words.len() {
            let candidate = words[index + 1].clone();
            if !tables.contains(&candidate) {
                tables.push(candidate);
            }
            index += 2;
            continue;
        }
        index += 1;
    }
    tables
}

/// Profile-match: score every table by token overlap with the question and
/// build a bounded `SELECT` over the matching (or all) columns.
fn profile_match_plan(
    profile: &DatabaseProfile,
    query: &str,
    max_rows: usize,
) -> Result<QueryPlan> {
    if profile.tables.is_empty() {
        return Err(DatabaseError::InvalidArgument {
            field: "query",
            reason: "the profile has no tables to match".into(),
        });
    }
    let question = tokens(query);
    let mut best: Option<(usize, &SchemaTable, Vec<String>)> = None;
    for table in &profile.tables {
        let (score, matched) = score_table(table, &question);
        let better = match best {
            None => true,
            Some((best_score, best_table, _)) => {
                score > best_score || (score == best_score && table.name < best_table.name)
            }
        };
        if better {
            best = Some((score, table, matched));
        }
    }
    let (score, table, matched) = best.expect("the profile has at least one table");
    if score == 0 {
        return Err(DatabaseError::InvalidArgument {
            field: "query",
            reason: format!(
                "no table in the profile matches the question (tables: {})",
                profile
                    .tables
                    .iter()
                    .map(|candidate| candidate.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    let columns: Vec<String> = if matched.is_empty() {
        table
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect()
    } else {
        matched
    };
    let quoted_columns: Vec<String> = columns
        .iter()
        .map(|column| format!("\"{}\"", column.replace('"', "")))
        .collect();
    let sql = format!(
        "SELECT {} FROM \"{}\" LIMIT {}",
        quoted_columns.join(", "),
        table.name.replace('"', ""),
        // One row past the ceiling: the probe row that proves truncation.
        max_rows + 1
    );
    Ok(QueryPlan {
        sql,
        tables: vec![table.name.clone()],
        strategy: QueryStrategy::ProfileMatch,
        row_limit: max_rows,
    })
}

/// Whether a question token and an identifier part refer to the same word:
/// exact, or a prefix of at least 3 characters (so "user" matches "users",
/// "emails" matches "email", but "a" does not match "accounts").
fn token_matches(part: &str, token: &str) -> bool {
    if part == token {
        return true;
    }
    let shared = part.len().min(token.len());
    shared >= 3 && (part.starts_with(token) || token.starts_with(part))
}

/// Score one table against the question tokens: +3 per token that matches a
/// part of the table name, +1 per token that matches a part of a column name.
/// Returns the score and the matched column names (profile order).
fn score_table(table: &SchemaTable, question: &[String]) -> (usize, Vec<String>) {
    let table_parts: Vec<String> = identifier_parts(&table.name);
    let name_score = question
        .iter()
        .filter(|token| table_parts.iter().any(|part| token_matches(part, token)))
        .count();
    let mut matched = Vec::new();
    for column in &table.columns {
        let column_parts: Vec<String> = identifier_parts(&column.name);
        if question
            .iter()
            .any(|token| column_parts.iter().any(|part| token_matches(part, token)))
        {
            matched.push(column.name.clone());
        }
    }
    (name_score * 3 + matched.len(), matched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{SchemaColumn, SchemaTable};

    fn profile() -> DatabaseProfile {
        DatabaseProfile {
            connection_id: "c1".into(),
            engine: "sqlite".into(),
            database: String::new(),
            built_at: "2026-12-26T00:00:00Z".into(),
            tables: vec![
                SchemaTable {
                    name: "users".into(),
                    columns: vec![
                        SchemaColumn {
                            name: "id".into(),
                            data_type: "INTEGER".into(),
                            nullable: false,
                            primary_key: true,
                        },
                        SchemaColumn {
                            name: "email".into(),
                            data_type: "TEXT".into(),
                            nullable: false,
                            primary_key: false,
                        },
                        SchemaColumn {
                            name: "created_at".into(),
                            data_type: "TEXT".into(),
                            nullable: true,
                            primary_key: false,
                        },
                    ],
                    primary_key: vec!["id".into()],
                },
                SchemaTable {
                    name: "order_items".into(),
                    columns: vec![
                        SchemaColumn {
                            name: "id".into(),
                            data_type: "INTEGER".into(),
                            nullable: false,
                            primary_key: true,
                        },
                        SchemaColumn {
                            name: "order_id".into(),
                            data_type: "INTEGER".into(),
                            nullable: false,
                            primary_key: false,
                        },
                        SchemaColumn {
                            name: "price".into(),
                            data_type: "REAL".into(),
                            nullable: false,
                            primary_key: false,
                        },
                    ],
                    primary_key: vec!["id".into()],
                },
            ],
        }
    }

    #[test]
    fn a_profile_match_picks_the_best_table_and_its_matched_columns() {
        let plan = plan_query(&profile(), "show me the user emails", 50).expect("planned");
        assert_eq!(plan.strategy, QueryStrategy::ProfileMatch);
        assert_eq!(plan.tables, vec!["users".to_string()]);
        assert_eq!(plan.sql, "SELECT \"email\" FROM \"users\" LIMIT 51");
    }

    #[test]
    fn passthrough_validates_tables_and_appends_the_ceiling() {
        let plan =
            plan_query(&profile(), "SELECT id FROM users WHERE id > 1", 100).expect("planned");
        assert_eq!(plan.strategy, QueryStrategy::Passthrough);
        assert_eq!(plan.sql, "SELECT id FROM users WHERE id > 1 LIMIT 101");
        assert_eq!(plan.tables, vec!["users".to_string()]);
    }

    #[test]
    fn passthrough_refuses_a_table_outside_the_profile() {
        let error = plan_query(&profile(), "SELECT * FROM secrets", 50).expect_err("refused");
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn an_unmatched_question_is_refused_not_guessed() {
        let error = plan_query(&profile(), "quantum flux capacitor", 50).expect_err("refused");
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn a_write_statement_is_refused_as_read_only_not_as_a_missing_profile() {
        // The surface is read-only: a leading DDL/DML verb is named as such,
        // never dressed up as "the profile has no tables to match" (the K5
        // finding: `CREATE TABLE` on an empty `:memory:` connection).
        for statement in [
            "CREATE TABLE studio_notes (id INTEGER PRIMARY KEY, note TEXT)",
            "INSERT INTO users (name) VALUES ('x')",
            "UPDATE users SET name = 'y'",
            "DELETE FROM users",
            "drop table users",
        ] {
            let error = plan_query(&profile(), statement, 50).expect_err("refused");
            assert_eq!(error.code(), "INVALID_ARGUMENT");
            let message = error.to_string();
            assert!(
                message.contains("read-only"),
                "the refusal must name the read-only surface: {message}"
            );
        }
    }

    #[test]
    fn a_write_verb_mid_sentence_still_profiles_as_a_question() {
        // Only the *leading* word is a statement verb: a natural-language
        // question that merely contains "delete" still reaches profile-match.
        let plan = plan_query(&profile(), "show me the deleted user emails", 50)
            .expect("still planned as a question");
        assert_eq!(plan.strategy, QueryStrategy::ProfileMatch);
    }

    #[test]
    fn a_write_statement_on_an_empty_profile_is_also_read_only() {
        let empty = DatabaseProfile {
            connection_id: "empty".into(),
            engine: "sqlite".into(),
            database: String::new(),
            tables: Vec::new(),
            built_at: "2026-01-01T00:00:00Z".into(),
        };
        let error = plan_query(&empty, "CREATE TABLE t (id INTEGER)", 50).expect_err("refused");
        assert!(error.to_string().contains("read-only"));
    }

    #[test]
    fn an_empty_query_and_zero_rows_are_invalid_arguments() {
        assert_eq!(
            plan_query(&profile(), "   ", 50)
                .expect_err("refused")
                .code(),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            plan_query(&profile(), "users", 0)
                .expect_err("refused")
                .code(),
            "INVALID_ARGUMENT"
        );
    }
}
