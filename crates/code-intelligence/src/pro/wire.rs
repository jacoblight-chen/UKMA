//! Wire payload types for the 27 CodeGraph Pro operations (§36.5).
//!
//! The Pro analyzers are keyed by a single identifier (a `revision`, a `file`,
//! or a `query`) and return a free-form JSON report. These typed wrappers give
//! the contract a resolvable, typed payload while staying honest about the
//! free-form nature of the analyzer output (the report body is transparent).

/// Key for the revision-scoped Pro operations.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProRevisionRequest {
    /// The indexed revision to analyze.
    pub revision: String,
}

/// Key for `pro.mine_git_history_for_file`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProFileRequest {
    /// The repository-relative file path.
    pub file: String,
}

/// Key for `pro.cross_project_search` / `pro.search_git_history`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProQueryRequest {
    /// The search term.
    pub query: String,
}

/// Key for `pro.security_orchestrated_scan`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProOrchestratedScanRequest {
    /// The indexed revision to analyze.
    pub revision: String,
    /// The engines to run; `native` (the heuristic suite, reported as
    /// `codegraph`) is the built-in engine.
    pub engines: Vec<String>,
    /// Minimum severity gate (optional; `info` / `warning` / `error` /
    /// `critical`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// Substring filter on the file path (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_filter: Option<String>,
}

/// Key for `pro.compare_symbols`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProCompareSymbolsRequest {
    /// The indexed revision the symbols resolve against.
    pub revision: String,
    /// The first symbol name.
    pub a: String,
    /// The second symbol name.
    pub b: String,
}

/// A Pro analyzer report. The body is a free-form JSON object (the detector's
/// output), wrapped so the payload stays typed while remaining honest about
/// its free-form nature.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProReport {
    /// The analyzer's report payload (free-form JSON object).
    pub report: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_types_round_trip() {
        let request: ProRevisionRequest =
            serde_json::from_value(serde_json::json!({ "revision": "a".repeat(40) }))
                .expect("revision request decodes");
        assert_eq!(request.revision.len(), 40);
        let compare: ProCompareSymbolsRequest = serde_json::from_value(
            serde_json::json!({ "revision": "a".repeat(40), "a": "alpha", "b": "beta" }),
        )
        .expect("compare request decodes");
        assert_eq!(compare.a, "alpha");
        assert_eq!(compare.b, "beta");
        let report = ProReport {
            report: serde_json::json!({ "findings": [] }),
        };
        let value = serde_json::to_value(&report).expect("report serialises");
        assert_eq!(value["report"]["findings"].as_array().unwrap().len(), 0);
    }

    /// RM-E5: the five Pro request keys refuse a field their published schema
    /// does not declare (an unknown field used to be dropped silently), while
    /// the declared shape still decodes.
    #[test]
    fn an_undeclared_field_is_refused_on_every_pro_key() {
        let valid = [
            serde_json::json!({ "revision": "abc" }),
            serde_json::json!({ "file": "src/lib.rs" }),
            serde_json::json!({ "query": "fn main" }),
            serde_json::json!({ "revision": "abc", "engines": ["native"] }),
            serde_json::json!({ "revision": "abc", "a": "alpha", "b": "beta" }),
        ];
        // Positive: the declared shape decodes for each key.
        assert_eq!(
            serde_json::from_value::<ProRevisionRequest>(valid[0].clone())
                .expect("revision")
                .revision,
            "abc"
        );
        assert_eq!(
            serde_json::from_value::<ProFileRequest>(valid[1].clone())
                .expect("file")
                .file,
            "src/lib.rs"
        );
        assert_eq!(
            serde_json::from_value::<ProQueryRequest>(valid[2].clone())
                .expect("query")
                .query,
            "fn main"
        );
        assert_eq!(
            serde_json::from_value::<ProOrchestratedScanRequest>(valid[3].clone())
                .expect("scan")
                .engines,
            vec!["native".to_string()]
        );
        assert_eq!(
            serde_json::from_value::<ProCompareSymbolsRequest>(valid[4].clone())
                .expect("compare")
                .b,
            "beta"
        );

        // Negative: an undeclared field is refused by name.
        let mut refused = 0;
        for (index, payload) in valid.iter().enumerate() {
            let mut payload = payload.clone();
            payload
                .as_object_mut()
                .expect("a request object")
                .insert("nope".to_string(), serde_json::json!(1));
            let error = match index {
                0 => serde_json::from_value::<ProRevisionRequest>(payload).unwrap_err(),
                1 => serde_json::from_value::<ProFileRequest>(payload).unwrap_err(),
                2 => serde_json::from_value::<ProQueryRequest>(payload).unwrap_err(),
                3 => serde_json::from_value::<ProOrchestratedScanRequest>(payload).unwrap_err(),
                _ => serde_json::from_value::<ProCompareSymbolsRequest>(payload).unwrap_err(),
            };
            let message = error.to_string();
            assert!(
                message.contains("unknown field `nope`"),
                "key {index}: the refusal must name the field, got `{message}`"
            );
            refused += 1;
        }
        assert_eq!(refused, 5, "all five Pro request keys were exercised");
    }
}
