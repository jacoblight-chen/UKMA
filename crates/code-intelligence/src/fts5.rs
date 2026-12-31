//! B4 (P2) — optional FTS5 retrieval backend (clean-room design port, D6 C-a).
//!
//! **Status: design-only, declared.** Nothing in the live search path calls
//! this module. The in-memory BM25 + static-embedding channel in `search.rs` is
//! the shipped retrieval backend; this module is the parity reference for the
//! Profile C (SQLite) FTS5 channel (D2), kept executable so the DDL, the MATCH
//! construction and the fallback chain stay pinned by goldens. Wiring it means
//! giving the SQLite adapter an FTS5 index and routing `code.search` through
//! it; until then it is a specification, not a code path — and it is declared
//! as such here so a reader (or an audit) cannot mistake it for a wired channel.
//!
//! Ports the behaviour of upstream Track B's `src/search/query-parser.ts`
//! (field-scoped query parsing), `src/db/schema.sql` (FTS5 DDL), and
//! `src/db/queries.ts` (FTS5 MATCH construction + BM25 ranking + the
//! FTS -> LIKE -> fuzzy -> exact-name fallback chain) as a pure, golden-safe
//! design. No live SQLite/FTS5 module is required to exercise the design; the
//! DDL, the MATCH construction, and the ranking are asserted verbatim so the
//! Profile C (SQLite) backend stays in parity with upstream.
//!
//! `Profile C` in UKMA is the SQLite storage profile (D2); this module is the
//! FTS5 channel that Profile C enables. It is an *optional* backend (D2: the
//! in-memory BM25 + static-embedding channel in `search.rs` remains the default).

/// Field-scoped query parsing (upstream `query-parser.ts`).
///
/// Accepts the field-scoped filter syntax
/// `kind:function name:auth path:src/api authenticate`. There are NO
/// OR/AND/NOT operators: multiple values of the same field are OR'd, and
/// different fields AND together (intersected with `SearchOptions`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    /// The free-text remainder (space-joined, trimmed) handed to FTS.
    pub text: String,
    /// `kind:` filters (OR within the list).
    pub kinds: Vec<String>,
    /// `lang:` / `language:` filters (OR within the list).
    pub languages: Vec<String>,
    /// `path:` filters (case-insensitive substring on `file_path`).
    pub path_filters: Vec<String>,
    /// `name:` filters (case-insensitive substring on the symbol name).
    pub name_filters: Vec<String>,
}

/// Tokenise a query with the upstream quote rules: split on whitespace, a
/// double quote keeps the quoted run (including spaces) in the current token;
/// an unterminated quote swallows the remainder of the input as one token
/// (tolerant; never panics).
fn tokenize_query(query: &str) -> Vec<String> {
    let chars: Vec<char> = query.chars().collect();
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut any = false;
    for ch in &chars {
        match *ch {
            '"' => {
                in_quote = !in_quote;
                current.push(*ch);
                any = true;
            }
            ' ' | '\t' | '\n' | '\r' if !in_quote => {
                if any {
                    tokens.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            _ => {
                current.push(*ch);
                any = true;
            }
        }
    }
    if any || !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Strip exactly one pair of surrounding double quotes (no nested escapes).
fn unquote(value: &str) -> &str {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

/// Parse a field-scoped query into a [`ParsedQuery`]. `valid_kinds` /
/// `valid_languages` are the canonical `NODE_KINDS` / `LANGUAGES` sets; a
/// `kind:` / `lang:` value outside the set falls back to plain text (so a
/// search for `TODO:` still yields results instead of a parse error).
pub fn parse_query(
    query: &str,
    valid_kinds: &std::collections::HashSet<String>,
    valid_languages: &std::collections::HashSet<String>,
) -> ParsedQuery {
    let mut out = ParsedQuery::default();
    for token in tokenize_query(query) {
        // The `:` must be at position 1..len-2; otherwise the token is plain
        // text (`colon <= 0 || colon == len - 1`).
        let colon = match token.find(':') {
            Some(c) if c >= 1 && c < token.len() - 1 => c,
            _ => {
                push_text(&mut out, &token);
                continue;
            }
        };
        let key = token[..colon].to_lowercase();
        let value = unquote(&token[colon + 1..]);
        match key.as_str() {
            "kind" => {
                if valid_kinds.contains(value) {
                    out.kinds.push(value.to_string());
                } else {
                    push_text(&mut out, &token);
                }
            }
            "lang" | "language" => {
                if valid_languages.contains(value) {
                    out.languages.push(value.to_string());
                } else {
                    push_text(&mut out, &token);
                }
            }
            "path" => out.path_filters.push(value.to_string()),
            "name" => out.name_filters.push(value.to_string()),
            // Unknown prefix: keep the whole token as plain text.
            _ => push_text(&mut out, &token),
        }
    }
    out.text = out.text.trim().to_string();
    out
}

fn push_text(out: &mut ParsedQuery, token: &str) {
    if out.text.is_empty() {
        out.text = token.to_string();
    } else {
        out.text.push(' ');
        out.text.push_str(token);
    }
}

/// Free text -> an FTS5 MATCH expression (upstream `searchNodesFTS`).
///
/// Verbatim behaviour: `::` (Rust/C++/Ruby qualifier separator) and the FTS5
/// syntax characters `['"*():^]` become word boundaries; the terms are split on
/// whitespace; the boolean operators AND/OR/NOT/NEAR are stripped (a user can
/// never express boolean / phrase / near semantics — "to prevent query
/// manipulation"); every term becomes a quoted **prefix** match `"term"*`; the
/// terms are joined with `OR`. Terms come from a whitespace split (no spaces),
/// and `"` is already removed, so the double-quote wrapping cannot inject FTS
/// syntax.
pub fn build_match_expression(text: &str) -> String {
    let cleaned = text
        .replace("::", " ")
        .replace(['\'', '*', '"', '(', ')', ':', '^'], " ");
    let terms: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|term| !term.is_empty())
        .filter(|term| {
            !matches!(
                term.to_ascii_uppercase().as_str(),
                "AND" | "OR" | "NOT" | "NEAR"
            )
        })
        .collect();
    terms
        .iter()
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// The FTS5 BM25 column weight vector for `nodes_fts`, over the columns
/// `(id, name, qualified_name, docstring, signature)`. `name = 20` is
/// deliberately dominant: a name match must outrank an incidental mention in a
/// long docstring or a nested qualified name. SQLite's `bm25()` returns a
/// negative value; the consumer uses `abs(score)`.
pub const BM25_WEIGHTS: [i64; 5] = [0, 20, 5, 1, 2];

/// The column order the weight vector applies to.
pub const BM25_COLUMNS: [&str; 5] = ["id", "name", "qualified_name", "docstring", "signature"];

/// 5x over-fetch for the FTS channel: `ftsLimit = max(limit * 5, 100)`, leaving
/// headroom for the post re-score before truncation to `limit`.
pub fn fts_limit(limit: usize) -> usize {
    (limit.saturating_mul(5)).max(100)
}

/// Post re-score name bonus (upstream comment: exact name = 30, prefix = 20).
/// A de-prioritized path decays the bonus proportionally (never to zero) — the
/// decay factor is applied by the caller; this returns the base bonus.
pub fn name_match_bonus(name: &str, query: &str) -> f64 {
    let name = name.to_lowercase();
    let query = query.to_lowercase();
    if query.is_empty() {
        return 0.0;
    }
    if name == query {
        30.0
    } else if name.starts_with(&query) {
        20.0
    } else {
        0.0
    }
}

/// LIKE fallback channel score (upstream `searchNodes` step 3), for a
/// camelCase substring match. `ORDER BY score DESC, length(name) ASC`.
pub fn like_score(name: &str, qualified_name: &str, query: &str) -> f64 {
    let name = name.to_lowercase();
    let qualified = qualified_name.to_lowercase();
    let query = query.to_lowercase();
    if query.is_empty() {
        return 0.5;
    }
    if name == query {
        1.0
    } else if name.starts_with(&query) {
        0.9
    } else if name.contains(&query) {
        0.8
    } else if qualified.contains(&query) {
        0.7
    } else {
        0.5
    }
}

/// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
/// Kept as public surface — the fuzzy-channel score curve; the search path inlines its own scoring; removing it is an API-change
/// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
/// Fuzzy fallback channel score: `1 / (1 + dist)`.
pub fn fuzzy_score(dist: usize) -> f64 {
    1.0 / (1.0 + dist as f64)
}

/// Bounded Levenshtein distance (upstream `boundedEditDistance`): classic DP with
/// two rolling rows (`O(min(len))` memory) and an early exit once the row
/// minimum exceeds `max_dist`. Returns `Some(dist)` when `dist <= max_dist`,
/// else `None`. The length-difference pre-check is applied by the caller
/// (fuzzy fallback: `maxDist = 1` when the length is `<= 4`, else `2`; a
/// length difference `> maxDist` skips the pair outright).
pub fn bounded_edit_distance(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max_dist {
        return None;
    }
    let n = a.len();
    let m = b.len();
    let mut prev: Vec<i64> = (0..=m).map(|j| j as i64).collect();
    let mut cur = vec![0i64; m + 1];
    for i in 1..=n {
        cur[0] = i as i64;
        let mut row_min = i64::MAX;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            row_min = row_min.min(cur[j]);
        }
        if row_min > max_dist as i64 {
            return None;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let dist = prev[m];
    if dist <= max_dist as i64 {
        Some(dist as usize)
    } else {
        None
    }
}

/// The FTS5 `nodes_fts` DDL — external-content form, **default `unicode61`
/// tokenizer** (no porter stemming, no camelCase split). The tokenizer keeps
/// camelCase names as single tokens, which is exactly why the search channel
/// uses `"term"*` prefix matching rather than exact-word matching.
pub const NODES_FTS_DDL: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS nodes_fts USING fts5(\
    id, name, qualified_name, docstring, signature, \
    content='nodes', content_rowid='rowid'\
);";

/// The FTS5 `object_members_fts` DDL — set-style (membership only):
/// `detail=none, columnsize=0` (never positions/sizes); rows are only
/// inserted/deleted (deletes cascade via FK).
pub const OBJECT_MEMBERS_FTS_DDL: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS object_members_fts \
    USING fts5(names, content='object_members', content_rowid='id', detail=none, columnsize=0);";

/// The FTS5 sync triggers — the entire incremental index-synchronisation
/// mechanism. The application layer never writes `nodes_fts` directly (except
/// the bulk `rebuild`); insert (REPLACE's delete+insert), update (the
/// delete+insert pair over OLD/NEW rowid, because `INSERT OR REPLACE` changes
/// the rowid), and delete are all synchronised by these triggers.
pub const NODES_FTS_TRIGGERS: &str = "\
CREATE TRIGGER IF NOT EXISTS nodes_ai AFTER INSERT ON nodes BEGIN \
    INSERT INTO nodes_fts(rowid, id, name, qualified_name, docstring, signature) \
    VALUES (NEW.rowid, NEW.id, NEW.name, NEW.qualified_name, NEW.docstring, NEW.signature); \
END; \
CREATE TRIGGER IF NOT EXISTS nodes_ad AFTER DELETE ON nodes BEGIN \
    INSERT INTO nodes_fts(nodes_fts, rowid, id, name, qualified_name, docstring, signature) \
    VALUES ('delete', OLD.rowid, OLD.id, OLD.name, OLD.qualified_name, OLD.docstring, OLD.signature); \
END; \
CREATE TRIGGER IF NOT EXISTS nodes_au AFTER UPDATE ON nodes BEGIN \
    INSERT INTO nodes_fts(nodes_fts, rowid, id, name, qualified_name, docstring, signature) \
    VALUES ('delete', OLD.rowid, OLD.id, OLD.name, OLD.qualified_name, OLD.docstring, OLD.signature); \
    INSERT INTO nodes_fts(rowid, id, name, qualified_name, docstring, signature) \
    VALUES (NEW.rowid, NEW.id, NEW.name, NEW.qualified_name, NEW.docstring, NEW.signature); \
END; \
CREATE TRIGGER IF NOT EXISTS object_members_ai AFTER INSERT ON object_members BEGIN \
    INSERT INTO object_members_fts(rowid, names) VALUES (NEW.id, NEW.names); \
END; \
CREATE TRIGGER IF NOT EXISTS object_members_ad AFTER DELETE ON object_members BEGIN \
    INSERT INTO object_members_fts(object_members_fts, rowid, names) \
    VALUES ('delete', OLD.id, OLD.names); \
END;";

/// The bulk-load rebuild statement: after dropping the three FTS triggers and
/// loading rows, one `rebuild` reconstructs the index from the `nodes` content
/// table (far cheaper than per-row triggers), then the triggers are recreated
/// (all `IF NOT EXISTS`, idempotent).
pub const BULK_REBUILD_STATEMENT: &str = "INSERT INTO nodes_fts(nodes_fts) VALUES('rebuild');";

/// The FTS5 availability probe: executed once at `QueryBuilder` construction and
/// once at `DatabaseConnection.open`; a failure sets `fts5Available = false`
/// and every `nodes_fts` query is skipped for the life of the connection
/// (no retry, no prepare of any statement referencing `nodes_fts`).
pub const FTS5_PROBE_STATEMENT: &str = "SELECT * FROM nodes_fts LIMIT 0;";

/// The search SQL (upstream `searchNodesFTS`, verbatim shape). The `CROSS JOIN
/// ... ON rowid` (rather than a join on the TEXT id) saves a per-row TEXT-id
/// index lookup; `CROSS` keeps FTS as the outer loop. The field filters are a
/// *pre-filter* only: printable-ASCII values use `instr(lower(...)) > 0`, and
/// non-ASCII values are left to the JS `toLowerCase().includes()` judgement
/// (SQLite's `lower`/`LIKE` fold ASCII only, and `LIKE` would treat `%`/`_`
/// in the value as wildcards). With filters, `LIMIT`/`OFFSET` are dropped in
/// favour of a streaming `readFilteredPage()`.
pub const SEARCH_SQL: &str = "SELECT nodes.*, bm25(nodes_fts, 0, 20, 5, 1, 2) as score \
    FROM nodes_fts \
    CROSS JOIN nodes ON nodes.rowid = nodes_fts.rowid \
    WHERE nodes_fts MATCH ?";

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn kinds() -> HashSet<String> {
        ["function", "method", "class", "module"]
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }
    fn langs() -> HashSet<String> {
        ["typescript", "rust", "go"]
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }

    #[test]
    fn parse_query_splits_field_scoped_filters() {
        let q = parse_query(
            "kind:function name:auth path:src/api authenticate",
            &kinds(),
            &langs(),
        );
        assert_eq!(q.text, "authenticate");
        assert_eq!(q.kinds, vec!["function".to_string()]);
        assert_eq!(q.name_filters, vec!["auth".to_string()]);
        assert_eq!(q.path_filters, vec!["src/api".to_string()]);
        assert!(q.languages.is_empty());
    }

    #[test]
    fn parse_query_invalid_kind_falls_back_to_text() {
        let q = parse_query("kind:widget", &kinds(), &langs());
        assert_eq!(q.text, "kind:widget");
        assert!(q.kinds.is_empty());
    }

    #[test]
    fn parse_query_unknown_prefix_is_plain_text() {
        let q = parse_query("TODO: fix", &kinds(), &langs());
        assert_eq!(q.text, "TODO: fix");
    }

    #[test]
    fn parse_query_multiple_same_field_or() {
        let q = parse_query("kind:function kind:method", &kinds(), &langs());
        assert_eq!(q.kinds, vec!["function".to_string(), "method".to_string()]);
    }

    #[test]
    fn parse_query_quoted_path_keeps_space() {
        let q = parse_query(r#"path:"src/api" foo"#, &kinds(), &langs());
        assert_eq!(q.path_filters, vec!["src/api".to_string()]);
        assert_eq!(q.text, "foo");
    }

    #[test]
    fn build_match_expression_prefix_terms_or_joined() {
        let expr = build_match_expression("auth service");
        assert_eq!(expr, r#""auth"* OR "service"*"#);
    }

    #[test]
    fn build_match_expression_strips_boolean_operators_and_syntax() {
        // Only the boolean operators are stripped; the other terms remain.
        let expr = build_match_expression("a OR b AND c NOT d NEAR e");
        assert_eq!(expr, r#""a"* OR "b"* OR "c"* OR "d"* OR "e"*"#);
        // A query of only operators yields no terms (empty expression).
        assert_eq!(build_match_expression("OR AND NOT NEAR"), "");
        // `::` is a word boundary (Rust/C++/Ruby qualifier separator).
        assert_eq!(
            build_match_expression("save::file"),
            r#""save"* OR "file"*"#
        );
    }

    #[test]
    fn bm25_weights_are_the_registered_vector() {
        assert_eq!(BM25_WEIGHTS, [0, 20, 5, 1, 2]);
        assert_eq!(
            BM25_COLUMNS,
            ["id", "name", "qualified_name", "docstring", "signature"]
        );
    }

    #[test]
    fn fts_limit_is_5x_overfetch() {
        assert_eq!(fts_limit(10), 100);
        assert_eq!(fts_limit(100), 500);
        assert_eq!(fts_limit(1), 100);
    }

    #[test]
    fn name_match_bonus_exact_and_prefix() {
        assert_eq!(name_match_bonus("authenticate", "authenticate"), 30.0);
        assert_eq!(name_match_bonus("authenticate", "auth"), 20.0);
        assert_eq!(name_match_bonus("other", "auth"), 0.0);
    }

    #[test]
    fn like_score_tiers() {
        assert_eq!(like_score("getUser", "getUser", "getuser"), 1.0);
        assert_eq!(like_score("getUser", "x", "get"), 0.9);
        assert_eq!(like_score("xUserx", "x", "user"), 0.8);
        assert_eq!(like_score("other", "mod.zzz", "zzz"), 0.7);
        assert_eq!(like_score("aaa", "bbb", "zzz"), 0.5);
    }

    #[test]
    fn bounded_edit_distance_matches_and_bounded() {
        assert_eq!(bounded_edit_distance("getUssr", "getUser", 2), Some(1));
        assert_eq!(bounded_edit_distance("abc", "xyz", 1), None);
        assert_eq!(bounded_edit_distance("same", "same", 2), Some(0));
    }

    #[test]
    fn fts5_ddl_is_extern_content_default_tokenizer() {
        // The DDL must stay verbatim (Profile C parity): external content,
        // content_rowid, and NO tokenize directive (default unicode61).
        assert!(NODES_FTS_DDL.contains("content='nodes'"));
        assert!(NODES_FTS_DDL.contains("content_rowid='rowid'"));
        assert!(!NODES_FTS_DDL.to_lowercase().contains("tokenize"));
        assert!(OBJECT_MEMBERS_FTS_DDL.contains("detail=none"));
        assert!(OBJECT_MEMBERS_FTS_DDL.contains("columnsize=0"));
        assert!(BULK_REBUILD_STATEMENT.contains("'rebuild'"));
        assert!(FTS5_PROBE_STATEMENT == "SELECT * FROM nodes_fts LIMIT 0;");
        assert!(SEARCH_SQL.contains("bm25(nodes_fts, 0, 20, 5, 1, 2)"));
        assert!(SEARCH_SQL.contains("CROSS JOIN nodes ON nodes.rowid = nodes_fts.rowid"));
    }
}
