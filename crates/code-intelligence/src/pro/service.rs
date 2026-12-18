//! `ProService` — the 27 CodeGraph Pro operations (compatible, not ported).
//!
//! Each operation is a focused, real detector over the indexed corpus
//! (files + symbols), sharing the scanner / suppression / SARIF foundation.
//! Security detectors are heuristic (line / token based), which is the honest
//! boundary for a static, offline analysis — they flag candidates, they do not
//! prove vulnerabilities. Every operation requires `code:read`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use ukma_contracts::RequestContext;

use super::finding::{to_sarif, Finding, Severity};
use super::scanner::{ProScanner, ScanConfig};
use super::suppress::filter_suppressed;
use super::vuln::{ecosystem_for, DependencyRef, OfflineVulnerabilitySource, VulnerabilitySource};
use crate::service::{CodeAuthorizer, ScopeAuthorizer, SCOPE_READ};
use crate::{CodeError, CodeResult, Symbol};

/// The per-revision corpus the Pro operations run against.
#[derive(Debug, Clone, Default)]
pub struct RevisionCorpus {
    /// File path -> content.
    pub files: BTreeMap<String, String>,
    /// Indexed symbols.
    pub symbols: Vec<Symbol>,
}

/// Pro state (per-revision corpora).
#[derive(Debug, Default)]
pub struct ProState {
    revisions: HashMap<String, RevisionCorpus>,
}

/// The 27 Pro operations.
pub struct ProService {
    authorizer: Arc<dyn CodeAuthorizer>,
    state: Mutex<ProState>,
    vulnerability_source: Arc<dyn VulnerabilitySource>,
}

impl Default for ProService {
    fn default() -> Self {
        Self::new()
    }
}

impl ProService {
    /// A service with the default scope authorizer and the offline
    /// vulnerability source (no findings; the manifest is reported).
    pub fn new() -> Self {
        Self {
            authorizer: Arc::new(ScopeAuthorizer),
            state: Mutex::new(ProState::default()),
            vulnerability_source: Arc::new(OfflineVulnerabilitySource),
        }
    }

    /// Replace the vulnerability source (for example the OSV online adapter,
    /// enabled by `--online`).
    pub fn with_vulnerability_source(mut self, source: Arc<dyn VulnerabilitySource>) -> Self {
        self.vulnerability_source = source;
        self
    }

    /// Replace the authorizer.
    pub fn with_authorizer(mut self, authorizer: Arc<dyn CodeAuthorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Register a corpus for a revision (the scan target).
    pub fn index(
        &self,
        revision: &str,
        files: BTreeMap<String, String>,
        symbols: Vec<Symbol>,
    ) -> CodeResult<()> {
        let mut state = self.lock();
        state
            .revisions
            .insert(revision.to_string(), RevisionCorpus { files, symbols });
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProState> {
        self.state.lock().expect("pro state poisoned")
    }

    /// Require `code:read` and resolve a revision's corpus.
    fn corpus(&self, ctx: &RequestContext, revision: &str) -> CodeResult<RevisionCorpus> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        state
            .revisions
            .get(revision)
            .cloned()
            .ok_or_else(|| CodeError::NotFound {
                resource: format!("revision {revision}"),
            })
    }

    fn scanner(&self, corpus: &RevisionCorpus, config: ScanConfig) -> ProScanner {
        ProScanner::new(corpus.files.clone(), config)
    }

    fn config(&self, _ctx: &RequestContext) -> ScanConfig {
        // The cross-cutting flags ride on the context's scopes / consistency;
        // the default is the inclusive, gate-on configuration.
        ScanConfig::default()
    }

    fn report(&self, operation: &str, revision: &str, findings: &[Finding]) -> serde_json::Value {
        serde_json::json!({
            "operation": operation,
            "revision": revision,
            "count": findings.len(),
            "findings": findings,
        })
    }

    // -- code operations ---------------------------------------------------

    /// `analyze_coupling`: for each symbol, how many distinct other files
    /// reference its name.
    pub fn analyze_coupling(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let rows: Vec<serde_json::Value> = corpus
            .symbols
            .iter()
            .map(|symbol| {
                let def_file = &symbol.definition.file_id;
                let mut referencing: BTreeMap<&str, ()> = BTreeMap::new();
                for (path, content) in &corpus.files {
                    if path == def_file {
                        continue;
                    }
                    if content.to_lowercase().contains(&symbol.name.to_lowercase()) {
                        referencing.insert(path, ());
                    }
                }
                serde_json::json!({
                    "symbol": symbol.name,
                    "file": def_file,
                    "referenced_in": referencing.len(),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "operation": "analyze_coupling",
            "revision": revision,
            "count": rows.len(),
            "coupling": rows,
        }))
    }

    /// `find_unused_code`: symbols whose name appears only at the definition
    /// (no other occurrence in the corpus).
    pub fn find_unused_code(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let mut findings = Vec::new();
        for symbol in &corpus.symbols {
            let mut occurrences = 0usize;
            for content in corpus.files.values() {
                let lowered = content.to_lowercase();
                let needle = symbol.name.to_lowercase();
                occurrences += lowered.matches(&needle).count();
            }
            if occurrences <= 1 {
                findings.push(Finding::new(
                    "unused-code",
                    Severity::Info,
                    &symbol.definition.file_id,
                    symbol.definition.line_start,
                    &format!("`{}` appears to be unused", symbol.name),
                    None,
                ));
            }
        }
        Ok(self.report("find_unused_code", revision, &findings))
    }

    /// `find_duplicates`: normalised lines that occur more than once in a file.
    pub fn find_duplicates(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            let mut seen: HashMap<String, usize> = HashMap::new();
            for (i, line) in content.lines().enumerate() {
                let normalized = line.trim().to_lowercase();
                if normalized.is_empty() {
                    continue;
                }
                let count = seen.entry(normalized).or_insert(0);
                *count += 1;
                if *count == 2 {
                    findings.push(Finding::new(
                        "duplicate-code",
                        Severity::Info,
                        path,
                        (i + 1) as u32,
                        "duplicated line",
                        Some(line.trim().to_string()),
                    ));
                }
            }
        }
        Ok(self.report("find_duplicates", revision, &findings))
    }

    /// `find_similar`: symbols sharing a name prefix (first 4 chars).
    pub fn find_similar(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for symbol in &corpus.symbols {
            let prefix = symbol.name.get(..4).unwrap_or(&symbol.name).to_lowercase();
            groups.entry(prefix).or_default().push(symbol.name.clone());
        }
        let pairs: Vec<serde_json::Value> = groups
            .into_iter()
            .filter(|(_, names)| names.len() >= 2)
            .flat_map(|(_, names)| {
                let mut out = Vec::new();
                for i in 0..names.len() {
                    for j in (i + 1)..names.len() {
                        out.push(serde_json::json!({ "a": names[i], "b": names[j] }));
                    }
                }
                out
            })
            .collect();
        Ok(serde_json::json!({
            "operation": "find_similar",
            "revision": revision,
            "count": pairs.len(),
            "pairs": pairs,
        }))
    }

    /// `cluster_symbols`: symbols grouped by their definition file.
    pub fn cluster_symbols(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let mut clusters: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for symbol in &corpus.symbols {
            clusters
                .entry(symbol.definition.file_id.clone())
                .or_default()
                .push(symbol.name.clone());
        }
        let rows: Vec<serde_json::Value> = clusters
            .into_iter()
            .map(|(file, symbols)| {
                serde_json::json!({ "file": file, "count": symbols.len(), "symbols": symbols })
            })
            .collect();
        Ok(serde_json::json!({
            "operation": "cluster_symbols",
            "revision": revision,
            "count": rows.len(),
            "clusters": rows,
        }))
    }

    /// `compare_symbols`: compare two symbols by name.
    pub fn compare_symbols(
        &self,
        ctx: &RequestContext,
        revision: &str,
        a: &str,
        b: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let find = |name: &str| -> CodeResult<Option<&Symbol>> {
            Ok(corpus.symbols.iter().find(|s| s.name == name))
        };
        match (find(a)?, find(b)?) {
            (Some(sa), Some(sb)) => Ok(serde_json::json!({
                "operation": "compare_symbols",
                "revision": revision,
                "a": describe_symbol(sa),
                "b": describe_symbol(sb),
                "same_file": sa.definition.file_id == sb.definition.file_id,
                "same_kind": sa.kind == sb.kind,
            })),
            (Some(_), None) => Err(CodeError::NotFound {
                resource: format!("symbol {b}"),
            }),
            (None, Some(_)) => Err(CodeError::NotFound {
                resource: format!("symbol {a}"),
            }),
            (None, None) => Err(CodeError::NotFound {
                resource: format!("symbol {a}"),
            }),
        }
    }

    /// `cross_project_search`: search a query across all indexed revisions.
    pub fn cross_project_search(
        &self,
        ctx: &RequestContext,
        query: &str,
    ) -> CodeResult<serde_json::Value> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if query.trim().is_empty() {
            return Err(CodeError::InvalidArgument {
                field: "query",
                reason: "must be non-empty".into(),
            });
        }
        let state = self.lock();
        let needle = query.to_lowercase();
        let mut matches = Vec::new();
        for (revision, corpus) in &state.revisions {
            for (path, content) in &corpus.files {
                for (i, line) in content.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        matches.push(serde_json::json!({
                            "revision": revision,
                            "file": path,
                            "line": i + 1,
                            "snippet": line.trim(),
                        }));
                    }
                }
            }
        }
        Ok(serde_json::json!({
            "operation": "cross_project_search",
            "query": query,
            "count": matches.len(),
            "matches": matches,
        }))
    }

    /// `mine_git_history`: per-file line counts for a revision.
    pub fn mine_git_history(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let rows: Vec<serde_json::Value> = corpus
            .files
            .iter()
            .map(|(path, content)| {
                serde_json::json!({ "file": path, "lines": content.lines().count() })
            })
            .collect();
        Ok(serde_json::json!({
            "operation": "mine_git_history",
            "revision": revision,
            "count": rows.len(),
            "files": rows,
        }))
    }

    /// `mine_git_history_for_file`: a file's line count across all revisions.
    pub fn mine_git_history_for_file(
        &self,
        ctx: &RequestContext,
        file: &str,
    ) -> CodeResult<serde_json::Value> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let mut rows = Vec::new();
        for (revision, corpus) in &state.revisions {
            if let Some(content) = corpus.files.get(file) {
                rows.push(serde_json::json!({
                    "revision": revision,
                    "lines": content.lines().count(),
                }));
            }
        }
        if rows.is_empty() {
            return Err(CodeError::NotFound {
                resource: format!("file {file} in history"),
            });
        }
        Ok(serde_json::json!({
            "operation": "mine_git_history_for_file",
            "file": file,
            "count": rows.len(),
            "history": rows,
        }))
    }

    /// `search_git_history`: find a query in the line history across revisions.
    pub fn search_git_history(
        &self,
        ctx: &RequestContext,
        query: &str,
    ) -> CodeResult<serde_json::Value> {
        self.cross_project_search(ctx, query)
    }

    // -- security operations -----------------------------------------------

    /// `scan_security`: the aggregate security scan (all detectors).
    pub fn scan_security(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let config = self.config(ctx);
        let scanner = self.scanner(&corpus, config);
        let mut findings = Vec::new();
        findings.extend(Self::detect_control_flow(&scanner));
        findings.extend(Self::detect_data_flow(&scanner));
        findings.extend(Self::detect_injection(&scanner));
        findings.extend(Self::detect_crypto(&scanner));
        findings.extend(Self::detect_misconfig(&scanner));
        findings.extend(Self::detect_secrets_entropy(&scanner));
        findings.extend(Self::detect_unchecked_returns(&scanner));
        findings.extend(Self::detect_resource_leaks(&corpus));
        findings.extend(Self::detect_input_validation(&scanner));
        findings.extend(Self::detect_error_exposure(&scanner));
        findings.extend(Self::detect_search_path(&scanner));
        findings.extend(Self::detect_iac(&corpus));
        findings.extend(Self::detect_licenses(&corpus));
        findings.extend(Self::detect_integer_overflow(&corpus));
        findings.extend(Self::detect_null_deref(&corpus));
        findings.extend(Self::detect_ssrf(&corpus));
        findings.extend(Self::detect_idor(&corpus));
        findings.extend(Self::detect_fail_open_verify(&corpus));
        findings.extend(Self::detect_fd_path_asymmetry(&corpus));
        findings.extend(Self::detect_path_join_absolute_rhs(&corpus));
        findings.extend(Self::detect_rest_handler_missing_auth(&corpus));
        let findings = filter_suppressed(findings, &corpus.files);
        Ok(self.report("scan_security", revision, &findings))
    }

    /// `security_control_flow`: dynamic / dangerous execution sinks.
    pub fn security_control_flow(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_control_flow(&scanner), &corpus.files);
        Ok(self.report("security_control_flow", revision, &findings))
    }

    /// `security_trace_data_flow`: input-to-sink on the same line.
    pub fn security_trace_data_flow(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_data_flow(&scanner), &corpus.files);
        Ok(self.report("security_trace_data_flow", revision, &findings))
    }

    /// `security_generate_sbom`: a CycloneDX SBOM from the lockfiles.
    pub fn security_generate_sbom(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let components = Self::dependencies(&corpus);
        Ok(serde_json::json!({
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "version": 1,
            "components": components,
        }))
    }

    /// `security_audit_deps`: the dependency list, plus an OSV audit. When the
    /// wired vulnerability source is online (feature `osv` + `--online`), each
    /// dependency is queried against OSV; on any transport failure it degrades
    /// to the offline manifest. Offline (the default) reports the manifest.
    pub fn security_audit_deps(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let components = Self::dependencies(&corpus);
        let online = self.vulnerability_source.is_online();
        let mut osv: Vec<serde_json::Value> = Vec::new();
        let mut online_available = online;
        if online {
            for (path, dep) in Self::dependency_refs(&corpus) {
                let dep = DependencyRef {
                    name: dep.name,
                    version: dep.version,
                    ecosystem: ecosystem_for(&path),
                };
                match self.vulnerability_source.audit(&dep) {
                    Ok(findings) => {
                        for v in findings {
                            osv.push(serde_json::json!({
                                "id": v.id,
                                "summary": v.summary,
                            }));
                        }
                    }
                    Err(_) => online_available = false,
                }
            }
        }
        let note = if !online {
            "OSV lookup is a network operation; the offline manifest list is reported".to_string()
        } else if !online_available {
            "OSV lookup unavailable (transport failure); the offline manifest list is reported"
                .to_string()
        } else if osv.is_empty() {
            "OSV lookup returned no known vulnerabilities".to_string()
        } else {
            "OSV lookup matched known vulnerabilities".to_string()
        };
        Ok(serde_json::json!({
            "operation": "security_audit_deps",
            "revision": revision,
            "count": components.as_array().map(|a| a.len()).unwrap_or(0),
            "dependencies": components,
            "vulnerabilities": osv,
            "vulnerability_count": osv.len(),
            "online_available": online_available,
            "note": note,
        }))
    }

    /// `security_check_unchecked_returns`: calls without visible error handling.
    pub fn security_check_unchecked_returns(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_unchecked_returns(&scanner), &corpus.files);
        Ok(self.report("security_check_unchecked_returns", revision, &findings))
    }

    /// `security_check_resource_leaks`: an open without a matching close.
    pub fn security_check_resource_leaks(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_resource_leaks(&corpus), &corpus.files);
        Ok(self.report("security_check_resource_leaks", revision, &findings))
    }

    /// `security_check_misconfig`: insecure configuration values.
    pub fn security_check_misconfig(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_misconfig(&scanner), &corpus.files);
        Ok(self.report("security_check_misconfig", revision, &findings))
    }

    /// `security_check_input_validation`: unvalidated input reaching a sink.
    pub fn security_check_input_validation(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_input_validation(&scanner), &corpus.files);
        Ok(self.report("security_check_input_validation", revision, &findings))
    }

    /// `security_check_error_exposure`: internals leaking through errors.
    pub fn security_check_error_exposure(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_error_exposure(&scanner), &corpus.files);
        Ok(self.report("security_check_error_exposure", revision, &findings))
    }

    /// `security_scan_iac`: insecure IaC (Docker / K8s / Terraform).
    pub fn security_scan_iac(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_iac(&corpus), &corpus.files);
        Ok(self.report("security_scan_iac", revision, &findings))
    }

    /// `security_check_licenses`: copyleft license markers.
    pub fn security_check_licenses(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_licenses(&corpus), &corpus.files);
        Ok(self.report("security_check_licenses", revision, &findings))
    }

    /// `security_check_secrets_entropy`: high-entropy string candidates.
    pub fn security_check_secrets_entropy(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_secrets_entropy(&scanner), &corpus.files);
        Ok(self.report("security_check_secrets_entropy", revision, &findings))
    }

    /// `security_detect_injection`: concatenation into query / command sinks.
    pub fn security_detect_injection(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_injection(&scanner), &corpus.files);
        Ok(self.report("security_detect_injection", revision, &findings))
    }

    /// `security_check_search_path`: relative dynamic-load paths (CWE-426/427).
    pub fn security_check_search_path(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_search_path(&scanner), &corpus.files);
        Ok(self.report("security_check_search_path", revision, &findings))
    }

    /// `security_check_crypto`: weak / deprecated crypto primitives.
    pub fn security_check_crypto(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_crypto(&scanner), &corpus.files);
        Ok(self.report("security_check_crypto", revision, &findings))
    }

    /// `security_export_sarif`: the SARIF 2.1.0 export of the aggregate scan.
    pub fn security_export_sarif(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let mut findings = Vec::new();
        findings.extend(Self::detect_control_flow(&scanner));
        findings.extend(Self::detect_data_flow(&scanner));
        findings.extend(Self::detect_injection(&scanner));
        findings.extend(Self::detect_crypto(&scanner));
        findings.extend(Self::detect_misconfig(&scanner));
        findings.extend(Self::detect_secrets_entropy(&scanner));
        findings.extend(Self::detect_unchecked_returns(&scanner));
        findings.extend(Self::detect_resource_leaks(&corpus));
        findings.extend(Self::detect_input_validation(&scanner));
        findings.extend(Self::detect_error_exposure(&scanner));
        findings.extend(Self::detect_search_path(&scanner));
        findings.extend(Self::detect_iac(&corpus));
        findings.extend(Self::detect_licenses(&corpus));
        findings.extend(Self::detect_integer_overflow(&corpus));
        findings.extend(Self::detect_null_deref(&corpus));
        findings.extend(Self::detect_ssrf(&corpus));
        findings.extend(Self::detect_idor(&corpus));
        findings.extend(Self::detect_fail_open_verify(&corpus));
        findings.extend(Self::detect_fd_path_asymmetry(&corpus));
        findings.extend(Self::detect_path_join_absolute_rhs(&corpus));
        findings.extend(Self::detect_rest_handler_missing_auth(&corpus));
        let findings = filter_suppressed(findings, &corpus.files);
        let sarif = to_sarif(&findings, "ukma-pro");
        Ok(serde_json::json!({
            "operation": "security_export_sarif",
            "revision": revision,
            "count": findings.len(),
            "sarif": sarif,
        }))
    }

    /// `security_orchestrated_scan`: run the detector suite across the
    /// requested engines and roll up the findings (CodeGraph
    /// `security_orchestrated_scan` parity). UKMA has one built-in engine,
    /// `native` (the heuristic detector suite, reported as analyzer
    /// `codegraph`); `codegraph` is accepted as an alias for it.
    pub fn security_orchestrated_scan(
        &self,
        ctx: &RequestContext,
        revision: &str,
        engines: &[String],
        severity: Option<&str>,
        path_filter: Option<&str>,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let allowed = ["native", "codegraph"];
        for engine in engines {
            if !allowed.contains(&engine.as_str()) {
                return Err(CodeError::InvalidArgument {
                    field: "engines",
                    reason: format!("unknown engine `{engine}` (expected `native` or `codegraph`)"),
                });
            }
        }
        let min_severity = match severity {
            Some(raw) => Some(match raw {
                "info" => Severity::Info,
                "warning" => Severity::Warning,
                "error" => Severity::Error,
                "critical" => Severity::Critical,
                other => {
                    return Err(CodeError::InvalidArgument {
                        field: "severity",
                        reason: format!("unknown severity `{other}`"),
                    })
                }
            }),
            None => None,
        };
        // The raw detector output (pre-merge, pre-suppression).
        let mut raw = Vec::new();
        raw.extend(Self::detect_control_flow(&scanner));
        raw.extend(Self::detect_data_flow(&scanner));
        raw.extend(Self::detect_injection(&scanner));
        raw.extend(Self::detect_crypto(&scanner));
        raw.extend(Self::detect_misconfig(&scanner));
        raw.extend(Self::detect_secrets_entropy(&scanner));
        raw.extend(Self::detect_unchecked_returns(&scanner));
        raw.extend(Self::detect_resource_leaks(&corpus));
        raw.extend(Self::detect_input_validation(&scanner));
        raw.extend(Self::detect_error_exposure(&scanner));
        raw.extend(Self::detect_search_path(&scanner));
        raw.extend(Self::detect_iac(&corpus));
        raw.extend(Self::detect_licenses(&corpus));
        raw.extend(Self::detect_integer_overflow(&corpus));
        raw.extend(Self::detect_null_deref(&corpus));
        raw.extend(Self::detect_ssrf(&corpus));
        raw.extend(Self::detect_idor(&corpus));
        raw.extend(Self::detect_fail_open_verify(&corpus));
        raw.extend(Self::detect_fd_path_asymmetry(&corpus));
        raw.extend(Self::detect_path_join_absolute_rhs(&corpus));
        raw.extend(Self::detect_rest_handler_missing_auth(&corpus));
        let findings_pre_merge = raw.len();
        let merged = filter_suppressed(raw, &corpus.files);
        let findings: Vec<Finding> = merged
            .into_iter()
            .filter(|f| {
                if let Some(min) = &min_severity {
                    f.severity >= *min
                } else {
                    true
                }
            })
            .filter(|f| match path_filter {
                Some(needle) if !needle.is_empty() => f.file.contains(needle),
                _ => true,
            })
            .collect();
        let actionable = findings
            .iter()
            .filter(|f| {
                matches!(
                    f.severity,
                    Severity::Warning | Severity::Error | Severity::Critical
                )
            })
            .count();
        let mut agreement: BTreeMap<String, u64> = BTreeMap::new();
        for finding in &findings {
            *agreement.entry(finding.rule.clone()).or_insert(0) += 1;
        }
        let reachability = findings
            .iter()
            .map(|f| f.file.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        Ok(serde_json::json!({
            "operation": "security_orchestrated_scan",
            "revision": revision,
            "analyzer": "orchestrated",
            "engines": [{ "name": "codegraph", "findings_pre_merge": findings_pre_merge }],
            "total": findings.len(),
            "actionable": actionable,
            "findings": findings,
            "agreement_distribution": agreement,
            "reachability": reachability,
            "path_filter": path_filter,
            "severity": severity,
        }))
    }

    /// `security_codeql_warmup`: pre-build the analysis corpus for a revision
    /// (the UKMA-native equivalent of warming a CodeQL database) and report
    /// its shape and readiness.
    pub fn security_codeql_warmup(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let line_count: u64 = corpus
            .files
            .values()
            .map(|content| content.lines().count() as u64)
            .sum();
        let languages: Vec<String> = corpus
            .files
            .keys()
            .filter_map(|path| path.rsplit_once('.').map(|(_, ext)| ext.to_string()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(serde_json::json!({
            "operation": "security_codeql_warmup",
            "revision": revision,
            "ready": true,
            "analyzer": "codeql",
            "engine": "native",
            "file_count": corpus.files.len(),
            "symbol_count": corpus.symbols.len(),
            "line_count": line_count,
            "languages": languages,
        }))
    }

    // -- Tier-3 bounty detectors (the docs 35-tool set) ---------------------

    /// `security_check_integer_overflow`: allocation-multiply and
    /// length-copy arithmetic in C/C++ (CWE-190 → CWE-120). Heuristic;
    /// `calloc` is never flagged (it overflow-checks itself) and
    /// compile-time-constant / bounds-gated arithmetic is suppressed.
    pub fn security_check_integer_overflow(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_integer_overflow(&corpus), &corpus.files);
        Ok(self.report("security_check_integer_overflow", revision, &findings))
    }

    /// `security_check_null_deref`: an allocation whose result is dereferenced
    /// before any NULL check (CWE-476), C/C++ v1. The 25-line scan window
    /// stops at a NULL-check form and resets on reassignment.
    pub fn security_check_null_deref(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_null_deref(&corpus), &corpus.files);
        Ok(self.report("security_check_null_deref", revision, &findings))
    }

    /// `security_check_ssrf`: a URL extracted from request input reaching an
    /// outbound fetch without an SSRF safeguard (CWE-918). Findings carry a
    /// trust-tier classification (`server-admin` demotes to low; `org-admin`
    /// retains); an admin gate downgrades one level; upstream input
    /// validation (regex / allowlist / prefix bound followed by an abort)
    /// suppresses.
    pub fn security_check_ssrf(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_ssrf(&corpus), &corpus.files);
        Ok(self.report("security_check_ssrf", revision, &findings))
    }

    /// `security_check_idor`: an object-lookup-by-id with no body-local
    /// authorization check (CWE-639/284). Public-token URL parameters
    /// (`:code` / `:token` / `:invite` / `:reset_token`) and session-derived
    /// self-references are suppressed; a route file whose registration also
    /// carries an authz marker gates its wrapped handlers.
    pub fn security_check_idor(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_idor(&corpus), &corpus.files);
        Ok(self.report("security_check_idor", revision, &findings))
    }

    /// `security_check_fail_open_verify`: a verify failure that is logged but
    /// not exited (CWE-755 → CWE-347/CWE-295), Go v1. Aggregator propagation
    /// (`errors.Join` / `multierr.Combine` / `AggregateError`) suppresses —
    /// the error IS propagated, just deferred to function exit.
    pub fn security_check_fail_open_verify(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_fail_open_verify(&corpus), &corpus.files);
        Ok(self.report("security_check_fail_open_verify", revision, &findings))
    }

    /// `security_check_fd_path_asymmetry`: path-resolving fs ops on a
    /// security-boundary path in a file that also carries fd-based ops
    /// (CWE-367, TOCTOU), Go v0. Identifier prior (high / medium / low) and
    /// the presence of an fd signal drive the severity matrix; medium/low
    /// without an fd signal are suppressed (operator-controlled FP class).
    pub fn security_check_fd_path_asymmetry(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(Self::detect_fd_path_asymmetry(&corpus), &corpus.files);
        Ok(self.report("security_check_fd_path_asymmetry", revision, &findings))
    }

    /// `security_check_path_join_absolute_rhs`: a Rust `join(rhs)` where `rhs`
    /// is archive-tainted (tar/zip entry path or derived) and no
    /// absolute-path guard precedes a write-class sink (CWE-22), Rust v0.
    /// `Path::join` returns the rhs verbatim when it is absolute — the
    /// string-concat traversal detectors miss this method-call shape.
    pub fn security_check_path_join_absolute_rhs(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings =
            filter_suppressed(Self::detect_path_join_absolute_rhs(&corpus), &corpus.files);
        Ok(self.report("security_check_path_join_absolute_rhs", revision, &findings))
    }

    /// `security_check_rest_handler_missing_auth`: a Rust REST handler lacking
    /// an authorization check while sibling handlers in the same file have
    /// one (CWE-862), Rust v0. Mutating verbs are high, reads are medium
    /// when a mutating authenticated sibling exists, solo handlers are a low
    /// audit; `// PUBLIC` markers, health-check paths, static-literal bodies
    /// and symmetric absence are suppressed.
    pub fn security_check_rest_handler_missing_auth(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let findings = filter_suppressed(
            Self::detect_rest_handler_missing_auth(&corpus),
            &corpus.files,
        );
        Ok(self.report(
            "security_check_rest_handler_missing_auth",
            revision,
            &findings,
        ))
    }

    /// `security_check_jwt_completeness`: a JWT is decoded or verified with
    /// signature verification disabled, with the `none` algorithm accepted,
    /// or with required claims unverified (CWE-347, Tier-3 bounty).
    pub fn security_check_jwt_completeness(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_jwt_completeness(&scanner), &corpus.files);
        Ok(self.report("security_check_jwt_completeness", revision, &findings))
    }

    /// `security_check_trust_anchor_source`: a security decision rests on a
    /// single / unverified trust anchor — TLS certificate verification is
    /// disabled or self-signed anchors are accepted (CWE-296, Tier-3 bounty).
    pub fn security_check_trust_anchor_source(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_trust_anchor_source(&scanner), &corpus.files);
        Ok(self.report("security_check_trust_anchor_source", revision, &findings))
    }

    /// `security_check_default_crypto`: a cryptographic configuration is
    /// left at an insecure default (unconfigured cipher / kdf / padding)
    /// instead of an explicit selection (CWE-1188, Tier-3 bounty).
    pub fn security_check_default_crypto(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_default_crypto(&scanner), &corpus.files);
        Ok(self.report("security_check_default_crypto", revision, &findings))
    }

    /// `security_check_encoding_mismatch`: a value is encoded in one codec
    /// and decoded in another (base64 vs hex, ascii vs utf-16, ...), so the
    /// decoded payload is never what was sent (CWE-345, Tier-3 bounty).
    pub fn security_check_encoding_mismatch(
        &self,
        ctx: &RequestContext,
        revision: &str,
    ) -> CodeResult<serde_json::Value> {
        let corpus = self.corpus(ctx, revision)?;
        let scanner = self.scanner(&corpus, self.config(ctx));
        let findings = filter_suppressed(Self::detect_encoding_mismatch(&scanner), &corpus.files);
        Ok(self.report("security_check_encoding_mismatch", revision, &findings))
    }

    // -- detectors ---------------------------------------------------------

    fn detect_control_flow(scanner: &ProScanner) -> Vec<Finding> {
        let sinks = [
            "eval(",
            "exec(",
            "system(",
            "spawn(",
            "function(",
            "shell_execute(",
            "child_process",
            "subprocess",
            "runtime.getruntime().exec",
            "runtime.exec",
            "processbuilder",
            "exec_sync",
            "execsync(",
            "os.popen(",
            "popen(",
        ];
        scanner.scan_lines("control-flow", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if sinks.iter().any(|s| lowered.contains(s)) {
                Some("dynamic / dangerous execution sink".to_string())
            } else {
                None
            }
        })
    }

    fn detect_data_flow(scanner: &ProScanner) -> Vec<Finding> {
        let sources = ["req.", "req ", "input", "args", "params", "query"];
        let sinks = ["query(", "exec(", "innerhtml", "write(", "system("];
        scanner.scan_lines("data-flow", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if sources.iter().any(|s| lowered.contains(s))
                && sinks.iter().any(|s| lowered.contains(s))
            {
                Some("untrusted input reaches a sink on the same line".to_string())
            } else {
                None
            }
        })
    }

    fn detect_injection(scanner: &ProScanner) -> Vec<Finding> {
        let sinks = ["query", "sql", "exec", "system", "innerhtml", "template"];
        scanner.scan_lines("injection", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            let in_sink = sinks.iter().any(|s| lowered.contains(s));
            let has_concat = line.contains('+') && (line.contains('"') || line.contains('\''));
            if has_concat && in_sink {
                return Some("string concatenation into a query / command sink".to_string());
            }
            let has_interpolation = (lowered.contains("format!(")
                || lowered.contains(".format(")
                || lowered.contains("f\"")
                || lowered.contains("f'"))
                && in_sink;
            if has_interpolation {
                Some("string interpolation into a query / command sink".to_string())
            } else {
                None
            }
        })
    }

    fn detect_crypto(scanner: &ProScanner) -> Vec<Finding> {
        let weak = [
            "md5(",
            "sha1(",
            "des ",
            "des(",
            "ecb",
            "arcfour",
            "rc4",
            "math.random",
            "insecure_random",
            "md5",
            "sha1",
            "sha224",
            "ripemd",
            "hmac-md5",
            "hmacmd5",
            "crypt(",
            "crypt_md5",
            "xor_cipher",
            "base64_decode_as_key",
        ];
        scanner.scan_lines("weak-crypto", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            if weak.iter().any(|w| lowered.contains(w)) {
                Some("weak / deprecated crypto primitive".to_string())
            } else {
                None
            }
        })
    }

    fn detect_jwt_completeness(scanner: &ProScanner) -> Vec<Finding> {
        // CWE-347: a JWT accepted without (full) signature verification.
        let none_alg = [
            "algorithms: [\"none\"]",
            "algorithms: ['none']",
            "\"alg\": \"none\"",
            "\"alg\":\"none\"",
            "algorithm: \"none\"",
            "algorithm: 'none'",
            "allow_none",
        ];
        let verify_off = [
            "verify_signature = false",
            "verify_signature=false",
            "verify_signature: false",
            "skip_verify",
            "without_signature_check",
        ];
        scanner.scan_lines("jwt-completeness", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            if none_alg.iter().any(|w| lowered.contains(w)) {
                Some("JWT accepts the `none` algorithm (no signature)".to_string())
            } else if verify_off.iter().any(|w| lowered.contains(w)) {
                Some("JWT signature verification explicitly disabled".to_string())
            } else if lowered.contains("jwt")
                && (lowered.contains("decode") || lowered.contains("parse"))
                && !lowered.contains("verify")
            {
                Some("JWT decoded without signature verification".to_string())
            } else {
                None
            }
        })
    }

    fn detect_trust_anchor_source(scanner: &ProScanner) -> Vec<Finding> {
        // CWE-296: the security decision rests on a single / unverified
        // trust anchor (certificate checks switched off, self-signed
        // anchors accepted).
        let bad = [
            "insecure_skip_verify",
            "verify_cert = false",
            "verify_cert=false",
            "verify_certificate = false",
            "verify_certificate=false",
            "reject_invalid_certificates = false",
            "reject_invalid_certificates=false",
            "ssl_verify_none",
            "verify_none",
            "no_verification",
            "allow_self_signed",
            "trust_self_signed",
            "check_hostname = false",
            "check_hostname=false",
        ];
        scanner.scan_lines("trust-anchor-source", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            if bad.iter().any(|b| lowered.contains(b)) {
                Some("security decision rests on an unverified trust anchor".to_string())
            } else {
                None
            }
        })
    }

    fn detect_default_crypto(scanner: &ProScanner) -> Vec<Finding> {
        // CWE-1188: a cryptographic configuration left at an insecure
        // default instead of an explicit selection.
        let bad = [
            "cipher: \"default\"",
            "cipher: 'default'",
            "use_default_cipher",
            "default_cipher",
            "fallback_cipher",
            "default_kdf",
            "kdf_iterations = 0",
            "kdf_iterations=0",
            "pbkdf2_iterations = 0",
            "pbkdf2_iterations=0",
            "pbkdf2_iterations: 0",
            "use_insecure_default",
            "insecure_default",
            "crypto_default",
        ];
        scanner.scan_lines("default-crypto", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            if bad.iter().any(|b| lowered.contains(b)) {
                Some("cryptographic configuration left at an insecure default".to_string())
            } else {
                None
            }
        })
    }

    fn detect_encoding_mismatch(scanner: &ProScanner) -> Vec<Finding> {
        // CWE-345: a value encoded in one codec is decoded in another, so
        // the decoded payload is never what was sent.
        let b64 = ["base64_encode", "b64encode", "to_base64", "btoa(", "b64."];
        let hex = ["from_hex", "hex_decode", "unhexlify", "fromhex"];
        // (encode codec, decode codec) pairs that never agree.
        let charset_pairs: [(&str, &str); 4] = [
            ("utf-8", "utf-16"),
            ("ascii", "utf-16"),
            ("latin-1", "utf-8"),
            ("utf-16", "ascii"),
        ];
        scanner.scan_lines("encoding-mismatch", Severity::Error, |_, line, _| {
            let lowered = line.to_lowercase();
            let has_encode = lowered.contains("encode") || lowered.contains("to_base64");
            if !has_encode {
                return None;
            }
            if b64.iter().any(|b| lowered.contains(b)) && hex.iter().any(|h| lowered.contains(h)) {
                Some("encoded as base64 but decoded as hex".to_string())
            } else if charset_pairs
                .iter()
                .any(|(a, b)| lowered.contains(a) && lowered.contains(b))
            {
                Some("encoded and decoded with different charsets".to_string())
            } else {
                None
            }
        })
    }

    fn detect_misconfig(scanner: &ProScanner) -> Vec<Finding> {
        let bad = [
            "debug = true",
            "debug=true",
            "0.0.0.0",
            "verify_tls = false",
            "verify_tls=false",
            "insecure",
            "allow_any",
            "password = \"",
            "******\"",
            "tls = false",
            "tls=false",
            "ssl = false",
            "ssl=false",
            "https = false",
            "https=false",
            "allow_unauthenticated",
            "permitall",
            "noauth",
            "auth_enabled = false",
            "auth_enabled=false",
            "cors: \"*\"",
        ];
        scanner.scan_lines("misconfig", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if bad.iter().any(|b| lowered.contains(b)) {
                Some("insecure configuration value".to_string())
            } else {
                None
            }
        })
    }

    fn detect_secrets_entropy(scanner: &ProScanner) -> Vec<Finding> {
        scanner.scan_lines("secrets-entropy", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if lowered.contains("private key-----") || lowered.contains("begin openpgp private key")
            {
                return Some("private key material present".to_string());
            }
            if line.contains("AKIA")
                || line.contains("xoxb-")
                || line.contains("xoxp-")
                || line.contains("ghp_")
                || line.contains("gho_")
                || line.contains("glpat-")
            {
                return Some("known secret / API-key prefix".to_string());
            }
            for quoted in extract_quoted(line) {
                if quoted.len() >= 16 && shannon_entropy(&quoted) > 4.0 {
                    return Some("high-entropy string (possible secret)".to_string());
                }
            }
            None
        })
    }

    fn detect_unchecked_returns(scanner: &ProScanner) -> Vec<Finding> {
        let handled = [
            "?", ".ok(", ".check", "assert", "expect(", "catch", "try ", "recover",
        ];
        let definitions = [
            "fn ", "pub fn", "impl ", "struct ", "trait ", "enum ", "type ",
        ];
        scanner.scan_lines("unchecked-return", Severity::Info, |_, line, _| {
            let trimmed = line.trim();
            let lowered = line.to_lowercase();
            let is_definition = definitions.iter().any(|d| lowered.starts_with(d));
            let has_call = trimmed.contains('(') && trimmed.contains(')');
            if has_call && !is_definition && !handled.iter().any(|h| lowered.contains(h)) {
                Some("call return value not visibly handled".to_string())
            } else {
                None
            }
        })
    }

    fn detect_resource_leaks(corpus: &RevisionCorpus) -> Vec<Finding> {
        let opens = [
            "open(",
            "fopen(",
            "connect(",
            "new file(",
            "create(",
            "socket(",
            "pipe(",
        ];
        let closes = [
            "close(",
            "fclose(",
            "disconnect(",
            "dispose(",
            "drop(",
            "shutdown(",
            "reset(",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            let lowered = content.to_lowercase();
            if opens.iter().any(|o| lowered.contains(o))
                && !closes.iter().any(|c| lowered.contains(c))
            {
                let line_no = content
                    .lines()
                    .enumerate()
                    .find(|(_, l)| {
                        let l = l.to_lowercase();
                        opens.iter().any(|o| l.contains(o))
                    })
                    .map(|(i, _)| (i + 1) as u32)
                    .unwrap_or(1);
                findings.push(Finding::new(
                    "resource-leak",
                    Severity::Warning,
                    path,
                    line_no,
                    "resource opened without a visible close",
                    None,
                ));
            }
        }
        findings
    }

    fn detect_input_validation(scanner: &ProScanner) -> Vec<Finding> {
        let inputs = ["req.", "req ", "args", "input", "params"];
        let sinks = ["query(", "exec(", "insert(", "update(", "write("];
        let guards = ["validate", "sanitize", "check", "assert", "escape", "trim"];
        scanner.scan_lines("input-validation", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if inputs.iter().any(|i| lowered.contains(i))
                && sinks.iter().any(|s| lowered.contains(s))
                && !guards.iter().any(|g| lowered.contains(g))
            {
                Some("unvalidated input reaches a sink".to_string())
            } else {
                None
            }
        })
    }

    fn detect_error_exposure(scanner: &ProScanner) -> Vec<Finding> {
        let leak = [
            ".message",
            ".stack",
            "e.message",
            "error.message",
            "stacktrace",
            "traceback",
            "print_stack",
        ];
        let expose = ["throw", "log(", "return", "send(", "respond("];
        scanner.scan_lines("error-exposure", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            if leak.iter().any(|l| lowered.contains(l))
                && expose.iter().any(|e| lowered.contains(e))
            {
                Some("internal error details may be exposed".to_string())
            } else {
                None
            }
        })
    }

    fn detect_search_path(scanner: &ProScanner) -> Vec<Finding> {
        scanner.scan_lines("search-path", Severity::Warning, |_, line, _| {
            let lowered = line.to_lowercase();
            let relative_load = (lowered.contains("load(\"")
                || lowered.contains("require(\"./")
                || lowered.contains("dlopen(\""))
                && !line.contains("/");
            if relative_load {
                Some("relative dynamic-load path (CWE-426/427)".to_string())
            } else {
                None
            }
        })
    }

    fn detect_iac(corpus: &RevisionCorpus) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !is_iac_file(path) {
                continue;
            }
            let markers = [
                ("user root", "container runs as root"),
                ("--privileged", "privileged container"),
                (":latest", "unpinned image tag"),
                ("0.0.0.0", "service bound to all interfaces"),
            ];
            for (i, line) in content.lines().enumerate() {
                let l = line.to_lowercase();
                for (marker, message) in markers {
                    if l.contains(marker) {
                        findings.push(Finding::new(
                            "iac",
                            Severity::Warning,
                            path,
                            (i + 1) as u32,
                            message,
                            Some(line.trim().to_string()),
                        ));
                    }
                }
            }
        }
        findings
    }

    fn detect_licenses(corpus: &RevisionCorpus) -> Vec<Finding> {
        let copyleft = ["gpl", "agpl", "lgpl", "mpl"];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !path.to_lowercase().contains("license") && !path.to_lowercase().ends_with(".md") {
                continue;
            }
            for (i, line) in content.lines().enumerate() {
                let l = line.to_lowercase();
                if copyleft.iter().any(|c| l.contains(c)) {
                    findings.push(Finding::new(
                        "copyleft-license",
                        Severity::Warning,
                        path,
                        (i + 1) as u32,
                        "copyleft license marker",
                        Some(line.trim().to_string()),
                    ));
                }
            }
        }
        findings
    }

    // -- Tier-3 bounty detectors (the docs 35-tool set) --------------------

    const INTEGER_ALLOCATORS: &[&str] = &[
        "malloc",
        "realloc",
        "kmalloc",
        "kzalloc",
        "kvmalloc",
        "kvzalloc",
        "krealloc",
        "vmalloc",
        "vzalloc",
        "g_malloc",
        "g_malloc0",
        "g_try_malloc",
        "g_try_malloc0",
        "aligned_alloc",
        "heapalloc",
        "localalloc",
        "globalalloc",
        "virtualalloc",
        "mmap",
    ];
    const INTEGER_COPY_FNS: &[&str] = &[
        "memcpy",
        "memmove",
        "memset",
        "strncpy",
        "strncat",
        "bcopy",
        "wmemcpy",
        "wmemmove",
        "wmemset",
        "memcpy_s",
        "memmove_s",
    ];

    fn detect_integer_overflow(corpus: &RevisionCorpus) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !is_cc_file(path) {
                continue;
            }
            let lines: Vec<String> = content.lines().map(String::from).collect();
            for (i, line) in lines.iter().enumerate() {
                // Pattern 1: allocation multiply overflow — an allocator whose
                // size argument is a multiplication of non-constant operands
                // (`calloc` deliberately excluded: it overflow-checks itself).
                for alloc in Self::INTEGER_ALLOCATORS {
                    if let Some(args) = call_args(line, alloc) {
                        if let Some((a, b)) = multiply_operands(&args) {
                            if !(is_const_operand(a) && is_const_operand(b))
                                && !has_bounds_gate(&lines, i, &[a.trim(), b.trim()])
                            {
                                findings.push(Finding::new(
                                    "integer-overflow",
                                    Severity::Error,
                                    path,
                                    (i + 1) as u32,
                                    &format!("{alloc}() size argument uses multiplication — the product can overflow size_t, producing a small allocation followed by a buffer overflow on write (CWE-190 → CWE-120)"),
                                    Some(line.trim().to_string()),
                                ));
                            }
                        }
                    }
                }
                // C++ `new T[expr]` with a non-constant multiplication size.
                if let Some(pos) = line.find("new ") {
                    let rest = &line[pos + 4..];
                    if let Some(open) = rest.find('[') {
                        if let Some(close) = rest[open..].find(']') {
                            let inner = &rest[open + 1..open + close];
                            if let Some((a, b)) = multiply_operands(inner) {
                                if !(is_const_operand(a) && is_const_operand(b)) {
                                    findings.push(Finding::new(
                                        "integer-overflow",
                                        Severity::Error,
                                        path,
                                        (i + 1) as u32,
                                        "new T[expr] with a multiplication size — the element count can overflow (CWE-190 → CWE-120)",
                                        Some(line.trim().to_string()),
                                    ));
                                }
                            }
                        }
                    }
                }
                // Pattern 2: length-copy arithmetic — a copy fn whose last
                // argument is an arithmetic length expression that can wrap
                // and write past the destination.
                for copy in Self::INTEGER_COPY_FNS {
                    if let Some(args) = call_args(line, copy) {
                        if let Some(last) = args.rsplit(',').next() {
                            let last = last.trim();
                            if has_arith_operand(last)
                                && !all_const_operands(last)
                                && !has_bounds_gate(&lines, i, &[last])
                            {
                                findings.push(Finding::new(
                                    "integer-overflow",
                                    Severity::Error,
                                    path,
                                    (i + 1) as u32,
                                    &format!("{copy}() length argument is a computed expression — the byte count can wrap and the destination buffer is written beyond its bounds (CWE-190 → CWE-120)"),
                                    Some(line.trim().to_string()),
                                ));
                            }
                        }
                    }
                }
            }
        }
        findings
    }

    const NULL_ALLOCATORS: &[&str] = &[
        "malloc",
        "calloc",
        "realloc",
        "aligned_alloc",
        "valloc",
        "reallocarray",
        "strdup",
        "strndup",
        "kmalloc",
        "kzalloc",
        "kcalloc",
        "kmalloc_array",
        "kvmalloc",
        "kvzalloc",
        "krealloc",
        "vmalloc",
        "vzalloc",
        "alloc_skb",
        "alloc_pages",
        "__get_free_pages",
        "g_malloc",
        "g_malloc0",
        "g_try_malloc",
        "g_try_malloc0",
        "g_strdup",
        "g_strndup",
        "g_new",
        "g_new0",
        "g_try_new",
        "g_try_new0",
        "fopen",
        "freopen",
        "popen",
        "tmpfile",
        "getenv",
        "secure_getenv",
        "heapalloc",
        "localalloc",
        "globalalloc",
        "virtualalloc",
        "cotaskmemalloc",
        "xstrdup",
        "openssl_malloc",
        "openssl_zalloc",
        "openssl_strdup",
        "crypto_malloc",
        "crypto_zalloc",
        "palloc",
        "palloc0",
        "repalloc",
        "pstrdup",
    ];

    fn detect_null_deref(corpus: &RevisionCorpus) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !is_cc_file(path) {
                continue;
            }
            let lines: Vec<String> = content.lines().map(String::from).collect();
            for (i, line) in lines.iter().enumerate() {
                // An assignment from an allocator: `<type> *p = alloc(` or
                // `p = alloc(`. Member / array LHS is rejected (cannot be
                // tracked); `if (p = alloc())` is itself a check.
                let Some(eq) = line.find('=') else {
                    continue;
                };
                let lhs = &line[..eq];
                if lhs.contains("->") || lhs.contains('[') || lhs.trim_start().starts_with("if") {
                    continue;
                }
                let var = match assigned_var(line) {
                    Some(v) => v,
                    None => continue,
                };
                if !Self::NULL_ALLOCATORS
                    .iter()
                    .any(|a| line.to_lowercase().contains(&format!("{a}(")))
                {
                    continue;
                }
                // Scan the next 25 lines (the window): a NULL-check form stops
                // the scan; a deref first flags; a reassignment resets.
                for j in (i + 1)..(i + 25) {
                    let next = match lines.get(j) {
                        Some(n) => n,
                        None => break,
                    };
                    let trimmed = next.trim_start();
                    if trimmed == "}" && j > i + 1 {
                        break; // left the function body
                    }
                    if trimmed.contains('=')
                        && trimmed.contains(&format!("{var} "))
                        && !trimmed.contains("!=")
                        && !trimmed.contains("==")
                    {
                        continue; // reassignment: the window resets here
                    }
                    if null_check_line(next, &var) {
                        break; // checked before deref
                    }
                    if deref_line(next, &var) {
                        findings.push(Finding::new(
                            "null-deref",
                            Severity::Error,
                            path,
                            (j + 1) as u32,
                            &format!("pointer `{var}` returned by an allocator (which may return NULL on failure) is dereferenced before any NULL check — a crash at minimum, often a DoS primitive (CWE-476)"),
                            Some(next.trim().to_string()),
                        ));
                        break;
                    }
                }
            }
        }
        findings
    }

    fn detect_ssrf(corpus: &RevisionCorpus) -> Vec<Finding> {
        const SOURCES: &[&str] = &[
            "c.query(",
            "req.body.url",
            "params[:url]",
            "@requestparam",
            "request.args.get(",
            "req.query",
            "body.url",
            ".url",
            ".endpoint",
            ".target_url",
        ];
        const SINKS: &[&str] = &[
            "http.get(",
            "http.post(",
            "http.newrequest(",
            "net.dial(",
            "requests.get(",
            "requests.post(",
            "urlopen(",
            "httpx.",
            "aiohttp.",
            "fetch(",
            "axios.",
            "http.request(",
            "got(",
            "url.openconnection(",
            "url.openstream(",
            "httpclient.send(",
            "okhttpclient.newcall(",
            "resttemplate.getobjectforurl(",
            "curl_opt_url",
            "reqwest::",
            "hyper::client",
            "ureq::",
            "webrequest.create(",
            "getasync(",
        ];
        const SAFEGUARDS: &[&str] = &[
            "ssrfprotect",
            "safeurl",
            "newsafehttptransport",
            "isprivateip",
            "isloopback",
            "allowlist",
            "allow_list",
            "hostallowlist",
            "datasourceproxytransport",
        ];
        const VALIDATIONS: &[&str] = &[
            "matchstring(",
            "re.fullmatch(",
            "pattern.matches(",
            "regexp.test(",
            "slices.contains(",
            "whitelist.contains(",
            "string.hasprefix(",
        ];
        const ABORTS: &[&str] = &[
            "return",
            "panic(",
            "raise ",
            "throw ",
            "jsonapierr",
            "abort(",
        ];
        const ADMIN_GATES: &[&str] = &[
            "isgrafanaadmin",
            "hasrole(",
            "@preauthorize",
            "requireadmin",
            "secured(\"admin\")",
            "[authorize(roles=\"admin\")]",
        ];
        const AUTH_MARKS: &[&str] = &[
            "requireauth",
            "authenticate(",
            "@authorize",
            "loginrequired",
        ];
        const SERVER_ADMIN: &[&str] = &[
            "authparams.url",
            "cfg.",
            "setting.",
            "/pluginproxy/",
            "plugin.",
        ];
        const ORG_ADMIN: &[&str] = &[
            "datasource.url",
            "dsinfo.",
            "webhook.",
            "notifier.",
            "/tsdb/",
            "/ngalert/",
            "/datasourceproxy/",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            let lowered = content.to_lowercase();
            let has_source = SOURCES.iter().any(|s| lowered.contains(s));
            if !has_source {
                continue;
            }
            let sink_line = SINKS.iter().find(|s| lowered.contains(**s)).and_then(|_| {
                content
                    .lines()
                    .enumerate()
                    .find(|(_, l)| SINKS.iter().any(|s| l.to_lowercase().contains(s)))
                    .map(|(i, _)| i + 1)
            });
            let Some(line_no) = sink_line else { continue };
            if SAFEGUARDS.iter().any(|s| lowered.contains(s)) {
                continue; // a safeguard is present
            }
            // Upstream input-validation tracing: a validation followed by an
            // abort suppresses (the input is constrained).
            if VALIDATIONS.iter().any(|v| lowered.contains(v))
                && ABORTS.iter().any(|a| lowered.contains(a))
            {
                continue;
            }
            // Trust-boundary tiering.
            let tier = if SERVER_ADMIN.iter().any(|m| lowered.contains(m)) {
                "server-admin"
            } else if ORG_ADMIN.iter().any(|m| lowered.contains(m)) {
                "org-admin"
            } else if AUTH_MARKS.iter().any(|m| lowered.contains(m)) {
                "authenticated"
            } else {
                "untrusted"
            };
            let mut severity = if tier == "server-admin" {
                Severity::Info // demoted: single-tenant trust
            } else {
                Severity::Error
            };
            if ADMIN_GATES.iter().any(|m| lowered.contains(m)) {
                severity = severity_downgrade(severity);
            }
            findings.push(Finding::new(
                "ssrf",
                severity,
                path,
                line_no as u32,
                &format!("URL extracted from request input reaches an outbound fetch without an SSRF safeguard (CWE-918) — Trust tier: {tier}"),
                None,
            ));
        }
        findings
    }

    fn detect_idor(corpus: &RevisionCorpus) -> Vec<Finding> {
        const LOOKUPS: &[&str] = &[
            ".first(",
            ".take(",
            "db.find",
            "getbyid(",
            "findbyid(",
            "loadbyid(",
            "lookupbyid(",
            ".objects.get(",
            ".query.get(",
            ".filter_by(",
            "repository.findbyid(",
            "entitymanager.find(",
            "where id =",
        ];
        const AUTHZ: &[&str] = &[
            "ac.evaluate(",
            "accesscontrol.evalpermission(",
            "authorizeinorg",
            "authorizer.authorize(",
            "subjectaccessreview",
            "@permission_required",
            "user.has_perm(",
            "authorize @resource",
            "@preauthorize",
            "@secured",
            "@useguards",
            "checkaccess(",
            "haspermission(",
            ".permit(",
            "authorize @",
        ];
        const PUBLIC_TOKENS: &[&str] = &[":code", ":token", ":invite", ":reset_token"];
        const SELF_REFS: &[&str] = &["signedinuser", "request.user.id", "user.id", "session.user"];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            let lowered = content.to_lowercase();
            if !LOOKUPS.iter().any(|l| lowered.contains(l)) {
                continue;
            }
            // Route-level authz middleware recognition: a routes file whose
            // registration also carries an authz marker gates the wrapped
            // handler (the dominant FP class on Go web frameworks).
            let is_route_file = lowered.contains("routes") || lowered.contains("router");
            if is_route_file
                && lowered.contains("wrap(")
                && AUTHZ.iter().any(|a| lowered.contains(a))
            {
                continue;
            }
            if AUTHZ.iter().any(|a| lowered.contains(a)) {
                continue; // a body-local authz exists
            }
            for (i, line) in content.lines().enumerate() {
                let l = line.to_lowercase();
                if !LOOKUPS.iter().any(|lk| l.contains(lk)) {
                    continue;
                }
                // Public-token URL-param suppression: the token IS the
                // authorization (invite / reset / verification codes).
                if PUBLIC_TOKENS.iter().any(|t| l.contains(t))
                    && (l.contains("code") || l.contains("token") || l.contains("invite"))
                {
                    continue;
                }
                // Session-derived ID exclusion: the lookup is on the caller's
                // own data, not on a URL-supplied id.
                if SELF_REFS.iter().any(|s| l.contains(s)) {
                    continue;
                }
                findings.push(Finding::new(
                    "idor",
                    Severity::Warning,
                    path,
                    (i + 1) as u32,
                    "object lookup by id with no body-local authorization check (CWE-639/284)",
                    Some(line.trim().to_string()),
                ));
                break; // one candidate per file (file-level heuristic)
            }
        }
        findings
    }

    fn detect_fail_open_verify(corpus: &RevisionCorpus) -> Vec<Finding> {
        const VERIFY_WORDS: &[&str] = &[
            "verify",
            "validate",
            "authenticate",
            "checksig",
            "checksum",
            "authorize",
            "checkauth",
            "digest",
            "hmaccheck",
        ];
        const LOGS: &[&str] = &[
            "log.", "logger.", "warn(", "warning(", "slog.", "logf(", "logf(",
        ];
        const EXITS: &[&str] = &["return", "panic(", "os.exit(", "log.fatal", "os._exit("];
        const AGGREGATORS: &[&str] = &[
            "errors.join(",
            "multierr.combine(",
            ".errorornil(",
            "aggregateerror(",
            "exceptiongroup",
        ];
        const FLAG_WORDS: &[&str] = &[
            "verify",
            "validate",
            "strict",
            "required",
            "mandatory",
            "enforce",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !path.to_lowercase().ends_with(".go") {
                continue; // v1: Go only (honest boundary)
            }
            let lowered = content.to_lowercase();
            if AGGREGATORS.iter().any(|a| lowered.contains(a)) {
                continue; // the errors ARE propagated, deferred to function exit
            }
            let lines: Vec<String> = content.lines().map(String::from).collect();
            for (i, line) in lines.iter().enumerate() {
                let l = line.to_lowercase();
                // Shape 1: `if err := Verify*(...); err != nil {` — a branch
                // that logs a warning and continues (no return / panic / exit).
                let has_verify = VERIFY_WORDS.iter().any(|v| l.contains(v));
                let err_gate = l.contains("err != nil") || l.contains("err!=nil");
                if has_verify && err_gate {
                    let mut branch: Vec<String> = Vec::new();
                    for j in (i + 1)..(i + 10) {
                        let next = match lines.get(j) {
                            Some(n) => n,
                            None => break,
                        };
                        if next.trim_start().starts_with('}') && !branch.is_empty() {
                            break;
                        }
                        branch.push(next.to_lowercase());
                    }
                    let has_log = branch.iter().any(|b| LOGS.iter().any(|w| b.contains(w)));
                    let has_exit = branch.iter().any(|b| EXITS.iter().any(|w| b.contains(w)));
                    if has_log && !has_exit {
                        findings.push(Finding::new(
                            "fail-open-verify",
                            Severity::Error,
                            path,
                            (i + 1) as u32,
                            "verify failure is logged without exiting — unverified input continues as verified (CWE-755 → CWE-347/CWE-295)",
                            Some(line.trim().to_string()),
                        ));
                    }
                }
                // Shape 2 (flag-conditional): an `err != nil` branch gated by a
                // verify/validate/strict flag where the strict path errors but
                // the default path warns and returns success-shaped.
                if err_gate {
                    for j in (i + 1)..(i + 7).min(lines.len()) {
                        let b = &lines[j];
                        let bl = b.to_lowercase();
                        if bl.contains("if")
                            && FLAG_WORDS.iter().any(|f| bl.contains(f))
                            && bl.contains("==")
                        {
                            // The default path warns and returns success-shaped.
                            let window: Vec<String> = lines
                                .iter()
                                .skip(j)
                                .take(6)
                                .map(|s| s.to_lowercase())
                                .collect();
                            let warns = window.iter().any(|w| LOGS.iter().any(|l2| w.contains(l2)));
                            let success_shape = window
                                .iter()
                                .any(|w| w.contains("return") && w.contains(", nil"));
                            if warns && success_shape {
                                findings.push(Finding::new(
                                    "fail-open-verify",
                                    Severity::Error,
                                    path,
                                    (j + 1) as u32,
                                    "flag-gated verify branch: the strict path errors but the default path warns and returns success — fail-open (CWE-755 → CWE-347/CWE-295)",
                                    Some(b.trim().to_string()),
                                ));
                                break;
                            }
                        }
                    }
                }
            }
        }
        findings
    }

    fn detect_fd_path_asymmetry(corpus: &RevisionCorpus) -> Vec<Finding> {
        const FS_OPS: &[&str] = &[
            "os.remove(",
            "os.symlink(",
            "os.mkdirall(",
            "os.openfile(",
            "os.lstat(",
            "os.stat(",
            "os.rename(",
            "os.writefile(",
            "os.readfile(",
            "os.readlink(",
        ];
        const FD_OPS: &[&str] = &[
            "openat(",
            "symlinkat(",
            "o_directory",
            "o_path",
            "o_nofollow",
            "pathrs.",
            "unlinkat(",
            "mkdirat(",
            "readdirat(",
        ];
        const HIGH: &[&str] = &[
            "Rootfs",
            "RootFS",
            "containerRoot",
            "chroot",
            "attestation_root",
        ];
        const MEDIUM: &[&str] = &["rootfs", "RootDir", "rootDir"];
        const LOW: &[&str] = &[
            "stateDir",
            "cacheDir",
            "dataDir",
            "workDir",
            "imagesDir",
            "confDir",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !path.to_lowercase().ends_with(".go") {
                continue; // v0: Go only (cross-file analysis deferred)
            }
            let lowered = content.to_lowercase();
            if !FS_OPS.iter().any(|f| lowered.contains(f)) {
                continue;
            }
            let has_fd = FD_OPS.iter().any(|f| lowered.contains(f));
            // Identifier sub-classification (case-sensitive priors).
            let prior = if HIGH.iter().any(|h| content.contains(h)) {
                "high"
            } else if MEDIUM.iter().any(|m| content.contains(m)) {
                "medium"
            } else if LOW.iter().any(|l| content.contains(l)) {
                "low"
            } else {
                continue; // no security-boundary path identifier
            };
            // Severity matrix (identifier prior × fd signal).
            let severity = match (prior, has_fd) {
                ("high", true) => Severity::Error,
                ("high", false) => Severity::Warning,
                ("medium", true) => Severity::Error,
                ("medium", false) => continue, // suppressed: operator-controlled FP
                ("low", true) => Severity::Warning,
                ("low", false) => continue, // suppressed: no migration signal
                (_, _) => continue,         // unknown prior
            };
            let line_no = content
                .lines()
                .enumerate()
                .find(|(_, l)| FS_OPS.iter().any(|f| l.to_lowercase().contains(f)))
                .map(|(i, _)| i + 1)
                .unwrap_or(1);
            findings.push(Finding::new(
                "fd-path-asymmetry",
                severity,
                path,
                line_no as u32,
                "path-resolving fs op on a security-boundary path in a file that also carries fd-based ops — incomplete migration to fd-anchored fs ops (CWE-367, TOCTOU)",
                None,
            ));
        }
        findings
    }

    fn detect_path_join_absolute_rhs(corpus: &RevisionCorpus) -> Vec<Finding> {
        const TAINTS: &[&str] = &[
            "tar::",
            "entry.path()",
            "tokio_tar",
            "astral_tokio_tar",
            "zip::",
            ".path_bytes(",
            "file.path()",
            "entry.link_name()",
            "linkname",
            "tar_path",
            "archive_path",
            "zip_path",
            "entry_path",
        ];
        const WRITE_SINKS: &[&str] = &[
            "fs::hard_link",
            "fs::symlink",
            "fs::write(",
            "xattr::set",
            "mknod",
        ];
        const READ_SINKS: &[&str] = &["fs::read(", "fs::metadata(", ".exists(", "path::exists"];
        const GUARDS: &[&str] = &[
            ".is_absolute()",
            ".is_relative()",
            ".strip_prefix(\"/\")",
            "component::rootdir",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !path.to_lowercase().ends_with(".rs") {
                continue; // v0: Rust only (honest boundary)
            }
            let lowered = content.to_lowercase();
            if !lowered.contains(".join(") {
                continue;
            }
            // A guard bound anywhere in the file suppresses (file-level
            // approximation of the per-variable guard).
            if GUARDS.iter().any(|g| lowered.contains(g)) {
                continue;
            }
            // An rhs that is a string literal is untainted; a join whose every
            // rhs is a literal (e.g. an `Iterator::join(",")` separator) is
            // suppressed.
            let mut join_line = None;
            for (i, line) in content.lines().enumerate() {
                if !line.contains(".join(") {
                    continue;
                }
                let after = line.split(".join(").last().unwrap_or("").trim_start();
                if after.starts_with('"') {
                    continue; // literal rhs — no taint
                }
                join_line = Some(i);
                break;
            }
            let Some(i) = join_line else { continue };
            if !TAINTS.iter().any(|t| lowered.contains(t)) {
                continue; // no taint source recognized
            }
            let has_write = WRITE_SINKS.iter().any(|w| lowered.contains(w));
            let has_read = READ_SINKS.iter().any(|r| lowered.contains(r));
            if !has_write && !has_read {
                continue;
            }
            // Severity bands: write + a canonicalize/starts_with downstream
            // check is medium; a write without it is high; read-only is a low
            // audit.
            let severity = if has_write
                && lowered.contains("canonicalize")
                && lowered.contains("starts_with(")
            {
                Severity::Warning
            } else if has_write {
                Severity::Error
            } else {
                Severity::Info
            };
            findings.push(Finding::new(
                "path-join-absolute-rhs",
                severity,
                path,
                (i + 1) as u32,
                "join() with an archive-tainted rhs and no absolute-path guard before a filesystem sink — Path::join returns the rhs verbatim when it is absolute (CWE-22)",
                Some(content.lines().nth(i).unwrap_or("").trim().to_string()),
            ));
        }
        findings
    }

    fn detect_rest_handler_missing_auth(corpus: &RevisionCorpus) -> Vec<Finding> {
        const VERBS: &[&str] = &["get", "post", "put", "delete", "head", "patch"];
        const MUTATING: &[&str] = &["post", "put", "delete", "patch"];
        const AUTH: &[&str] = &[
            "auth_agent",
            "auth_caller",
            "require_auth",
            "check_auth",
            "verify_token",
            "is_authenticated",
            "authenticateduser",
            "requireauth",
            "authbearer",
            "authenticate(",
            "authorization",
            "bearer",
            "verify_auth",
            "check_token",
            "auth_header",
            "with_auth",
        ];
        const PUBLIC_MARKERS: &[&str] = &[
            "// public",
            "// unauth",
            "intentionally unauthenticated",
            "#[unauth]",
        ];
        const HEALTH: &[&str] = &[
            "/health",
            "/livez",
            "/readyz",
            "/metrics",
            "/version",
            "/openapi",
            "/docs/",
            "/swagger",
            "health_check",
            "readiness",
            "liveness",
        ];
        let mut findings = Vec::new();
        for (path, content) in &corpus.files {
            if !path.to_lowercase().ends_with(".rs") {
                continue; // v0: Rust only (honest boundary)
            }
            let lines: Vec<String> = content.lines().map(String::from).collect();
            // Identify handlers: `async fn <verb>(` (including `pub`).
            let mut handlers: Vec<(String, usize, String)> = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let l = line.to_lowercase();
                if !l.contains("async fn ") {
                    continue;
                }
                let verb = VERBS.iter().find(|v| l.contains(&format!("fn {v}(")));
                let Some(verb) = verb else { continue };
                // The body: up to 40 lines, truncated at a test-module /
                // nested test boundary (the nested-test FP class).
                let mut body: Vec<String> = Vec::new();
                for j in (i + 1)..(i + 40) {
                    let next = match lines.get(j) {
                        Some(n) => n,
                        None => break,
                    };
                    let nl = next.to_lowercase();
                    if nl.contains("#[cfg(test)]")
                        || nl.contains("#[tokio::test]")
                        || nl.contains("#[test]")
                    {
                        break;
                    }
                    body.push(next.to_string());
                }
                handlers.push((verb.to_string(), i, body.join("\n")));
            }
            if handlers.is_empty() {
                continue;
            }
            let body_has_auth = |body: &str| {
                let b = body.to_lowercase();
                AUTH.iter().any(|a| b.contains(a))
            };
            let authed: Vec<bool> = handlers.iter().map(|(_, _, b)| body_has_auth(b)).collect();
            let any_authed = authed.iter().any(|a| *a);
            // Symmetric absence: all handlers lack auth = a consistent design
            // choice, not an oversight.
            if !any_authed {
                continue;
            }
            let authed_mutating = handlers
                .iter()
                .zip(authed.iter())
                .any(|((v, _, _), has_auth)| *has_auth && MUTATING.contains(&v.as_str()));
            for ((verb, i, body), has_auth) in handlers.iter().zip(authed.iter()) {
                if *has_auth {
                    continue;
                }
                let body_l = body.to_lowercase();
                let handler_l = lines[*i].to_lowercase();
                // Suppressed: an explicit public / unauthenticated marker
                // (5-line lookback above the handler).
                let lo = (*i).saturating_sub(5);
                let hi = *i;
                let lookback: Vec<String> = (lo..hi)
                    .filter(|k| *k < lines.len())
                    .filter_map(|k| lines.get(k).map(|l| l.to_lowercase()))
                    .collect();
                if PUBLIC_MARKERS
                    .iter()
                    .any(|m| lookback.iter().any(|l| l.contains(m)) || handler_l.contains(m))
                {
                    continue;
                }
                // Suppressed: a health-check / discovery path.
                if HEALTH
                    .iter()
                    .any(|h| body_l.contains(h) || handler_l.contains(h))
                {
                    continue;
                }
                // Suppressed: a static-literal-only body (no runtime access).
                let static_only = !body_l.contains(".await")
                    && !body_l.contains(".lock(")
                    && !body_l.contains(".query(")
                    && !body_l.contains("self.runtime");
                if static_only && body_l.len() <= 200 {
                    continue;
                }
                // Severity bands.
                let severity = if MUTATING.contains(&verb.as_str()) {
                    Severity::Error // copy-paste signal: a mutating endpoint
                } else if authed_mutating {
                    Severity::Warning // a sensitive read next to an authed
                                      // mutating sibling
                } else {
                    Severity::Info // audit
                };
                findings.push(Finding::new(
                    "rest-handler-missing-auth",
                    severity,
                    path,
                    (i + 1) as u32,
                    &format!("{verb}() handler without an authorization check while sibling handlers have one (CWE-862)"),
                    Some(lines[*i].trim().to_string()),
                ));
            }
        }
        findings
    }

    /// Extract the dependency list from the known lockfiles (8, CodeGraph
    /// `security_generate_sbom` parity).
    fn dependencies(corpus: &RevisionCorpus) -> serde_json::Value {
        const LOCKFILES: &[&str] = &[
            "package-lock.json",
            "yarn.lock",
            "cargo.lock",
            "go.sum",
            "requirements.txt",
            "pom.xml",
            "package.json",
            ".npmrc",
        ];
        let mut components = Vec::new();
        for (path, content) in &corpus.files {
            if !LOCKFILES.iter().any(|lf| path.ends_with(lf)) {
                continue;
            }
            let name = path.rsplit('/').next().unwrap_or(path).to_string();
            components.push(serde_json::json!({
                "type": "application",
                "name": name,
                "purl": format!("pkg:generic/{name}"),
            }));
            // For the line-based manifests, also list each dependency line.
            for line in content.lines() {
                let dep = parse_dependency_line(path, line);
                if let Some((dep_name, version)) = dep {
                    components.push(serde_json::json!({
                        "type": "library",
                        "name": dep_name,
                        "version": version,
                    }));
                }
            }
        }
        serde_json::Value::Array(components)
    }

    /// The auditable dependencies (name + version) from the line-based
    /// manifests, paired with their source path (for ecosystem inference).
    fn dependency_refs(corpus: &RevisionCorpus) -> Vec<(String, DependencyRef)> {
        const LOCKFILES: &[&str] = &[
            "package-lock.json",
            "yarn.lock",
            "cargo.lock",
            "go.sum",
            "requirements.txt",
            "pom.xml",
            "package.json",
            ".npmrc",
        ];
        let mut refs = Vec::new();
        for (path, content) in &corpus.files {
            if !LOCKFILES.iter().any(|lf| path.ends_with(lf)) {
                continue;
            }
            for line in content.lines() {
                if let Some((dep_name, version)) = parse_dependency_line(path, line) {
                    refs.push((
                        path.clone(),
                        DependencyRef {
                            name: dep_name,
                            version,
                            ecosystem: String::new(),
                        },
                    ));
                }
            }
        }
        refs
    }
}

fn describe_symbol(symbol: &Symbol) -> serde_json::Value {
    serde_json::json!({
        "name": symbol.name,
        "kind": symbol.kind,
        "file": symbol.definition.file_id,
        "line_start": symbol.definition.line_start,
        "line_end": symbol.definition.line_end,
    })
}

fn is_iac_file(path: &str) -> bool {
    let lowered = path.to_lowercase();
    lowered.contains("dockerfile")
        || lowered.contains("docker-compose")
        || lowered.ends_with(".tf")
        || lowered.contains("k8s")
        || lowered.contains("kubernetes")
        || (lowered.ends_with(".yaml") && lowered.contains("kind:"))
        || lowered.ends_with(".yml") && lowered.contains("kind:")
}

fn parse_dependency_line(path: &str, line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return None;
    }
    // `name version` (requirements / go.sum style) or `name@version`.
    if path.ends_with("requirements.txt") || path.ends_with("go.sum") {
        let mut parts = trimmed.split_whitespace();
        let name = parts.next()?;
        let version = parts.next().unwrap_or("");
        if name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Some((name.to_string(), version.to_string()));
        }
        return None;
    }
    if trimmed.contains('@') {
        let (name, version) = trimmed.split_once('@')?;
        return Some((name.trim().to_string(), version.to_string()));
    }
    None
}

fn extract_quoted(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != quote {
                j += 1;
            }
            if j < bytes.len() {
                out.push(line[start..j].to_string());
                i = j + 1;
            } else {
                break;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut freq: HashMap<char, f64> = HashMap::new();
    for c in s.chars() {
        *freq.entry(c).or_insert(0.0) += 1.0;
    }
    let len = s.chars().count() as f64;
    freq.values().fold(0.0, |acc, &count| {
        let p = count / len;
        acc - p * p.log2()
    })
}

// ---------------------------------------------------------------------------
// Tier-3 detector helpers (heuristic, line / token based).
// ---------------------------------------------------------------------------

/// Whether the path is a C / C++ source file.
fn is_cc_file(path: &str) -> bool {
    let lowered = path.to_lowercase();
    lowered.ends_with(".c")
        || lowered.ends_with(".h")
        || lowered.ends_with(".cpp")
        || lowered.ends_with(".cc")
        || lowered.ends_with(".hpp")
}

/// The argument text of the first whole-identifier `name(` call in `line`
/// (identifier-boundary match, so `xmalloc(` does not match `malloc(`).
fn call_args(line: &str, name: &str) -> Option<String> {
    let lower = line.to_lowercase();
    let needle = format!("{name}(");
    let mut start = 0usize;
    let pos = loop {
        let found = lower[start..].find(&needle)?;
        let abs = start + found;
        let before_ok = abs == 0 || !lower.as_bytes()[abs - 1].is_ascii_alphanumeric();
        if before_ok {
            break abs;
        }
        start = abs + 1;
    };
    let rest = &line[pos + name.len()..];
    let open = rest.find('(')?;
    let mut depth = 1usize;
    for (i, ch) in rest[open + 1..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[open + 1..open + 1 + i].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// The two operands of a top-level `*` in an expression, if any.
fn multiply_operands(expr: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    for (i, ch) in expr.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '*' if depth == 0 => return Some((&expr[..i], &expr[i + 1..])),
            _ => {}
        }
    }
    None
}

/// Whether an expression carries a top-level arithmetic operator (a `+`, a
/// `*`, or a `<<` shift).
fn has_arith_operand(expr: &str) -> bool {
    let mut depth = 0i32;
    for (i, ch) in expr.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '+' | '*' if depth == 0 => return true,
            '<' if expr[i..].starts_with("<<") && depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Whether one operand is a compile-time constant: `sizeof(...)`, an integer
/// literal, `strlen("literal")`, or a SCREAMING_CASE enum / define identifier.
fn is_const_operand(op: &str) -> bool {
    let op = op.trim();
    op.starts_with("sizeof(")
        || op.starts_with("strlen(\"")
        || (op.chars().all(|c| c.is_ascii_digit()) && !op.is_empty())
        || (op
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && !op.is_empty()
            && op.chars().any(|c| c.is_ascii_uppercase()))
}

/// All top-level operands of an arithmetic expression are compile-time
/// constants (the product is known at compile time and cannot wrap).
fn all_const_operands(expr: &str) -> bool {
    let mut depth = 0i32;
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0usize;
    for (i, ch) in expr.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '+' | '*' | '<' if depth == 0 => {
                parts.push(&expr[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&expr[start..]);
    let trimmed: Vec<&str> = parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    trimmed.len() >= 2 && trimmed.iter().all(|op| is_const_operand(op))
}

/// A `>=` / `>` bounds gate that exits the function, within the 50 lines
/// preceding `idx`, covering one of `idents` (strict: `<=` / `<` are rejected
/// — they allow the edge overflow).
fn has_bounds_gate(lines: &[String], idx: usize, idents: &[&str]) -> bool {
    let from = idx.saturating_sub(50);
    for i in from..idx {
        let l = lines[i].to_lowercase();
        let has_gate = l.contains(">= ") || l.contains("> ") || l.contains(">=\t");
        if l.contains("if") && has_gate && idents.iter().any(|id| !id.is_empty() && l.contains(id))
        {
            let exits = [
                "return", "goto", "abort(", "exit(", "panic!", "break", "continue",
            ];
            let next = lines
                .get(i + 1)
                .map(|w| w.to_lowercase())
                .unwrap_or_default();
            if exits.iter().any(|e| l.contains(e) || next.contains(e)) {
                return true;
            }
        }
    }
    false
}

/// The identifier assigned in `line` (the last identifier before the `=`,
/// with type words and `*` stripped), or `None` when there is no simple
/// identifier LHS.
fn assigned_var(line: &str) -> Option<String> {
    let eq = line.find('=')?;
    if line[eq + 1..].starts_with('=') {
        return None; // `==` comparison, not an assignment
    }
    let lhs = line[..eq].trim_end();
    let lhs = lhs.trim_end_matches('*').trim_end();
    let last = lhs.split_whitespace().last()?;
    let id: String = last
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if id.is_empty() || C_TYPE_WORDS.contains(&id.as_str()) {
        return None;
    }
    Some(id)
}

/// C / GLib type words that are not variable names.
const C_TYPE_WORDS: &[&str] = &[
    "void",
    "int",
    "char",
    "const",
    "unsigned",
    "signed",
    "struct",
    "size_t",
    "ssize_t",
    "long",
    "short",
    "float",
    "double",
    "bool",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "bool",
    "nint",
    "intptr_t",
    "uintptr_t",
];

/// Whether `line` is a NULL check on `var` (stops the deref scan).
fn null_check_line(line: &str, var: &str) -> bool {
    let l = line.to_lowercase();
    let forms = [
        format!("if (!{var})"),
        format!("if ({var})"),
        format!("if ({var} == null)"),
        format!("if (null == {var})"),
        format!("if ({var} != null)"),
        format!("if ({var} == 0)"),
        format!("if ({var} == nullptr)"),
        format!("bug_on(!{var})"),
        format!("warn_on(!{var})"),
        format!("assert({var})"),
    ];
    forms.iter().any(|f| l.contains(f))
}

/// Whether `line` dereferences `var` (arrow member access, star deref with
/// an identifier boundary, array index, or a parenthesized star deref).
fn deref_line(line: &str, var: &str) -> bool {
    if line.contains(&format!("{var}->")) {
        return true;
    }
    if let Some(pos) = line.find(&format!("*{var}")) {
        let after = pos + 1 + var.len();
        let boundary_ok = after >= line.len()
            || !line[after..]
                .chars()
                .next()
                .unwrap_or(' ')
                .is_ascii_alphanumeric();
        if boundary_ok {
            return true;
        }
    }
    line.contains(&format!("{var}["))
}

/// Downgrade a severity by one level (the admin-gate demotion).
fn severity_downgrade(severity: Severity) -> Severity {
    match severity {
        Severity::Critical => Severity::Error,
        Severity::Error => Severity::Warning,
        Severity::Warning | Severity::Info => Severity::Info,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ukma_contracts::{Consistency, ScopeRef};

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "t".to_string(),
            trace_id: "t".to_string(),
            scope: ScopeRef {
                tenant_id: "t".to_string(),
                project_id: "p".to_string(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "p".to_string(),
            scopes: vec!["code:read".to_string()],
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn corpus(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn run_count(
        service: &ProService,
        file: &str,
        content: &str,
        run: impl Fn(&ProService) -> CodeResult<serde_json::Value>,
    ) -> usize {
        service
            .index("r1", corpus(&[(file, content)]), Vec::new())
            .expect("index");
        let v = run(service).expect("detector runs");
        v["count"].as_u64().expect("count is an integer") as usize
    }

    #[test]
    fn w14_jwt_completeness_flags_unsigned_decodes() {
        let service = ProService::new();
        // Positive: a decode without any verification on the line.
        let n = run_count(
            &service,
            "src/auth.rs",
            "let claims = jwt::decode(token);\n",
            |s| s.security_check_jwt_completeness(&ctx(), "r1"),
        );
        assert!(n >= 1, "an unverified JWT decode must be flagged, got {n}");
        // Positive: the `none` algorithm accepted.
        let n = run_count(
            &service,
            "src/auth.rs",
            "let opts = ValidatorOptions { algorithms: [\"none\"], ..Default::default() };\n",
            |s| s.security_check_jwt_completeness(&ctx(), "r1"),
        );
        assert!(n >= 1, "the `none` algorithm must be flagged, got {n}");
        // Negative: a decode that verifies on the same line.
        let n = run_count(
            &service,
            "src/auth.rs",
            "let claims = jwt::decode_verify(token, &key);\n",
            |s| s.security_check_jwt_completeness(&ctx(), "r1"),
        );
        assert_eq!(n, 0, "a verified decode must not be flagged, got {n}");
    }

    #[test]
    fn w14_trust_anchor_source_flags_disabled_verification() {
        let service = ProService::new();
        // Positive: certificate verification switched off.
        let n = run_count(
            &service,
            "src/https.rs",
            "let client = ClientBuilder::new().insecure_skip_verify(true);\n",
            |s| s.security_check_trust_anchor_source(&ctx(), "r1"),
        );
        assert!(
            n >= 1,
            "a disabled certificate check must be flagged, got {n}"
        );
        // Negative: verification on.
        let n = run_count(
            &service,
            "src/https.rs",
            "let client = ClientBuilder::new().verify_certificate(true);\n",
            |s| s.security_check_trust_anchor_source(&ctx(), "r1"),
        );
        assert_eq!(
            n, 0,
            "an enabled certificate check must not be flagged, got {n}"
        );
    }

    #[test]
    fn w14_default_crypto_flags_insecure_defaults() {
        let service = ProService::new();
        // Positive: the cipher left at its default.
        let n = run_count(
            &service,
            "src/tls.rs",
            "let cipher = CipherConfig::use_default_cipher();\n",
            |s| s.security_check_default_crypto(&ctx(), "r1"),
        );
        assert!(n >= 1, "a default cipher must be flagged, got {n}");
        // Positive: zero kdf iterations (the unconfigured default).
        let n = run_count(
            &service,
            "src/kdf.rs",
            "let params = Pbkdf2Params { pbkdf2_iterations = 0, ..Default::default() };\n",
            |s| s.security_check_default_crypto(&ctx(), "r1"),
        );
        assert!(n >= 1, "zero kdf iterations must be flagged, got {n}");
        // Negative: an explicit selection.
        let n = run_count(
            &service,
            "src/tls.rs",
            "let cipher = CipherConfig::aes_256_gcm();\n",
            |s| s.security_check_default_crypto(&ctx(), "r1"),
        );
        assert_eq!(n, 0, "an explicit cipher must not be flagged, got {n}");
    }

    #[test]
    fn w14_encoding_mismatch_flags_cross_codec_pairs() {
        let service = ProService::new();
        // Positive: encoded as base64, decoded as hex.
        let n = run_count(
            &service,
            "src/codec.rs",
            "let bytes = base64_encode(payload).from_hex();\n",
            |s| s.security_check_encoding_mismatch(&ctx(), "r1"),
        );
        assert!(n >= 1, "a base64/hex cross pair must be flagged, got {n}");
        // Negative: the same codec both ways.
        let n = run_count(
            &service,
            "src/codec.rs",
            "let bytes = base64_encode(payload).base64_decode();\n",
            |s| s.security_check_encoding_mismatch(&ctx(), "r1"),
        );
        assert_eq!(n, 0, "a same-codec round trip must not be flagged, got {n}");
    }
}
