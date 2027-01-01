//! `FullTextPort` for the MySQL canonical adapter (profile C's SQL alternative).
//!
//! Ranking is the database's own: the `all_text` column carries a `FULLTEXT`
//! index built `WITH PARSER ngram`, and the search runs `MATCH ... AGAINST`
//! in natural-language mode, so term-frequency ranking happens inside
//! InnoDB. Two stated boundaries (ADR-022: values from real probes, never
//! configuration claims):
//! - **the tokenisation is the server's ngram parser** (2-gram tokens, so CJK
//!   text is searchable without a word segmenter; queries shorter than the
//!   n-gram size cannot match). The `analyzer` column is the isolation label
//!   the caller chooses, exactly as in the PostgreSQL adapter.
//! - **field-scoped search filters, the ranking stays native**: MySQL has no
//!   per-field fulltext index over a dynamic field set, so a field-scoped
//!   search takes the native `all_text` match as its candidate set (and its
//!   scores), then keeps the rows whose requested field contains the query
//!   (case-insensitive substring). The score is the native document score —
//!   not a per-field score — and that divergence is stated, not hidden.
//!
//! Scores are the server's relevance values (unbounded, backend-specific):
//! comparable within one backend's result set, never across backends. The
//! ordering contract `(score desc, id asc)` holds.

use mysql::prelude::*;
use storage_ports::{FullTextDoc, FullTextHit, FullTextPort, PortResult};
use ukma_contracts::ScopeRef;

use super::{MySqlValue, MysqlStore};

fn bytes(value: &str) -> MySqlValue {
    MySqlValue::Bytes(value.as_bytes().to_vec())
}

const MATCH_SQL: &str = "MATCH(all_text) AGAINST(? IN NATURAL LANGUAGE MODE)";

/// The search SQL for a (optionally field-scoped) query, extracted so the
/// query construction is testable without a live server (ML-B6). The
/// placeholder order is: SELECT MATCH(?), scope, analyzer, WHERE MATCH(?),
/// and (unscoped only) LIMIT ? — the query binds to both MATCH clauses.
fn search_sql(field: Option<&str>) -> String {
    if field.is_some() {
        format!(
            "SELECT id, revision, fields, {MATCH_SQL} AS score
             FROM fulltext_doc
             WHERE scope = ? AND analyzer = ? AND {MATCH_SQL}
             ORDER BY score DESC, id ASC"
        )
    } else {
        format!(
            "SELECT id, revision, {MATCH_SQL} AS score
             FROM fulltext_doc
             WHERE scope = ? AND analyzer = ? AND {MATCH_SQL}
             ORDER BY score DESC, id ASC
             LIMIT ?"
        )
    }
}

impl FullTextPort for MysqlStore {
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()> {
        super::validate_scope(scope)?;
        let fields = serde_json::to_value(&doc.fields)
            .map_err(|e| super::internal(format!("fulltext fields: {e}")))?;
        let all_text = doc
            .fields
            .values()
            .cloned()
            .collect::<Vec<String>>()
            .join(" ");
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        client
            .exec_drop(
                "INSERT INTO fulltext_doc (scope, analyzer, id, revision, fields, all_text)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON DUPLICATE KEY UPDATE revision = VALUES(revision),
                   fields = VALUES(fields), all_text = VALUES(all_text)",
                (
                    super::scope_key(scope).as_str(),
                    analyzer,
                    doc.id.as_str(),
                    doc.revision.as_str(),
                    fields.to_string(),
                    all_text.as_str(),
                ),
            )
            .map_err(super::to_internal)?;
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()> {
        super::validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        client
            .exec_drop(
                "DELETE FROM fulltext_doc WHERE scope = ? AND analyzer = ? AND id = ?",
                (super::scope_key(scope).as_str(), analyzer, id),
            )
            .map_err(super::to_internal)?;
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<FullTextHit>> {
        super::validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| super::lock_error())?;
        // The candidate set is the native match set (native scores, native
        // ranking). The LIMIT is applied in-process for the field-scoped
        // path, where filtering happens after scoring.
        let sql = search_sql(field);
        // The placeholder order is: SELECT MATCH(?), scope, analyzer,
        // WHERE MATCH(?), and (unscoped only) LIMIT ? — the query binds to
        // both MATCH clauses.
        let mut params = vec![
            bytes(query),
            bytes(&super::scope_key(scope)),
            bytes(analyzer),
            bytes(query),
        ];
        if field.is_none() {
            params.push(MySqlValue::UInt(limit as u64));
        }
        let rows = super::query_rows(&mut client, &sql, params)?;
        let mut hits: Vec<FullTextHit> = Vec::new();
        for row in rows {
            let id = super::mysql_text(&row[0])?;
            let revision = super::mysql_text(&row[1])?;
            // Column layout: unscoped = (id, revision, score); field-scoped =
            // (id, revision, fields, score). The score column index differs
            // between the two shapes, so it is derived here.
            let score_index = if field.is_some() { 3 } else { 2 };
            let score = match &row[score_index] {
                MySqlValue::Float(value) => *value as f64,
                MySqlValue::Double(value) => *value,
                MySqlValue::Bytes(raw) => String::from_utf8_lossy(raw)
                    .parse::<f64>()
                    .map_err(|e| super::internal(format!("fulltext score is not numeric: {e}")))?,
                other => {
                    return Err(super::internal(format!(
                        "unexpected score column {other:?}"
                    )));
                }
            };
            if let Some(field) = field {
                let fields_raw = super::mysql_text(&row[2])?;
                let fields: serde_json::Value = serde_json::from_str(&fields_raw)
                    .map_err(|e| super::internal(format!("fulltext fields is not JSON: {e}")))?;
                // The field-scoped filter: the requested field must contain
                // the query (case-insensitive substring); the native score is
                // kept as the document's score (stated divergence).
                let field_value = fields
                    .get(field)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if !field_value.to_lowercase().contains(&query.to_lowercase()) {
                    continue;
                }
            }
            hits.push(FullTextHit {
                id,
                revision,
                score,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }

    fn analyzers(&self) -> Vec<String> {
        // The analyzers this store actually holds documents for (the same
        // probe the PostgreSQL adapter runs), never a configuration claim.
        let mut client = match self.client.lock() {
            Ok(client) => client,
            Err(_) => return Vec::new(),
        };
        match super::query_rows(
            &mut client,
            "SELECT DISTINCT analyzer FROM fulltext_doc ORDER BY analyzer",
            vec![],
        ) {
            Ok(rows) => rows
                .iter()
                .filter_map(|row| super::mysql_text(&row[0]).ok())
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ML-B6: the query construction is pure and shape-stable — both MATCH
    /// clauses bind the query (the native candidate set), and only the
    /// unscoped path carries the LIMIT (the field-scoped path filters
    /// in-process after scoring, so it cannot push the LIMIT into SQL).
    #[test]
    fn search_sql_binds_the_query_to_both_match_clauses() {
        let unscoped = search_sql(None);
        assert_eq!(unscoped.matches("MATCH(all_text)").count(), 2, "{unscoped}");
        assert!(unscoped.contains("LIMIT ?"), "{unscoped}");
        assert!(unscoped.contains("SELECT id, revision,"), "{unscoped}");
        let scoped = search_sql(Some("body"));
        assert_eq!(scoped.matches("MATCH(all_text)").count(), 2, "{scoped}");
        assert!(
            !scoped.contains("LIMIT"),
            "the field-scoped path filters in-process: {scoped}"
        );
        assert!(scoped.contains("SELECT id, revision, fields,"), "{scoped}");
    }
}
