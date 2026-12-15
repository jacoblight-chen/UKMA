//! W-3.7 git-history mining: `code.mining_history` (CAPI-46),
//! `code.mining_history_file` (CAPI-47) and `code.search_git_history`
//! (CAPI-48).
//!
//! Honest boundary. The source port exposes per-revision file content
//! (path -> content); it does not expose commit metadata (author,
//! timestamp, message, per-commit additions/deletions) and it carries no
//! commit graph. These operations therefore mine what is actually
//! available — per-revision file line counts and line text — and report
//! the absent metadata as `None` rather than fabricating it (the
//! `pro.mine_git_history` / `mine_git_history_for_file` /
//! `search_git_history` parity is on the line-count / line-text signal).
//! An unknown revision or file is an honest empty result, never
//! `NOT_FOUND` (the operations' error set does not declare it).

use super::*;

impl CodeIntelligenceService {
    /// `code.mining_history` (CAPI-46): mine the whole repository at one
    /// revision. Every exposed file becomes a row scored by its line count
    /// (the `hotspots` / `churn` / `ownership` signal the source port can
    /// actually provide). Author share is not computable — the port exposes
    /// no author metadata — which the summary states honestly.
    pub fn mining_history(
        &self,
        ctx: &RequestContext,
        request: &MiningHistoryQuery,
    ) -> CodeResult<MiningHistoryResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let limit = request.limit.unwrap_or(50).clamp(1, PageRequest::MAX_LIMIT);
        let resolved = self.sources.resolve(&request.revision);
        let files = self.sources.files_for(&resolved);
        let Some(files) = files else {
            // No source at the revision: an honest empty report (the error
            // set carries no NOT_FOUND).
            return Ok(MiningHistoryResult {
                mine_kind: request.mine_kind,
                entries: Vec::new(),
                summary: Some(format!(
                    "no source is exposed at revision {}",
                    request.revision
                )),
            });
        };
        let mut entries: Vec<MiningEntry> = files
            .iter()
            .map(|(path, content)| MiningEntry {
                subject: path.clone(),
                kind: request.mine_kind,
                score: Some(content.lines().count() as f64),
            })
            .collect();
        entries.sort_by(|left, right| {
            let l = left.score.unwrap_or(0.0);
            let r = right.score.unwrap_or(0.0);
            r.partial_cmp(&l)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.subject.cmp(&right.subject))
        });
        entries.truncate(limit as usize);
        let suffix = match request.mine_kind {
            MineKind::Ownership => {
                " (author metadata is not exposed by the source port)".to_string()
            }
            _ => String::new(),
        };
        let summary = format!(
            "{} files at revision {}{}",
            files.len(),
            request.revision,
            suffix
        );
        Ok(MiningHistoryResult {
            mine_kind: request.mine_kind,
            entries,
            summary: Some(summary),
        })
    }

    /// `code.mining_history_file` (CAPI-47): mine one file across every
    /// indexed revision of the repository. Per revision the row's
    /// `additions` carries the file's line count (the size signal the port
    /// can provide); `author` / `timestamp` / `message` / `deletions` are
    /// `None` (not exposed). `since` is an honest no-op — the port exposes
    /// no commit timestamps, so no time filter is possible. An unknown file
    /// is an empty report, never `NOT_FOUND`.
    pub fn mining_history_file(
        &self,
        ctx: &RequestContext,
        request: &MiningHistoryFileQuery,
    ) -> CodeResult<MiningHistoryFileResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let limit = request.limit.unwrap_or(50).clamp(1, PageRequest::MAX_LIMIT);
        let mut entries: Vec<FileHistoryEntry> = Vec::new();
        for sha in self.sources.list_revisions() {
            if let Some(sources) = self.sources.files_for(&sha) {
                if let Some(content) = sources.get(&request.path) {
                    entries.push(FileHistoryEntry {
                        revision: sha,
                        author: None,
                        timestamp: None,
                        message: None,
                        additions: Some(content.lines().count() as u64),
                        deletions: None,
                    });
                }
            }
        }
        let total_commits = entries.len() as u64;
        entries.truncate(limit as usize);
        Ok(MiningHistoryFileResult {
            path: request.path.clone(),
            total_commits,
            entries,
        })
    }

    /// `code.search_git_history` (CAPI-48): find a query in the line
    /// history. `None` (every field) searches the available corpus (file
    /// lines, case-insensitive) for parity with the Pro
    /// `search_git_history`; a specific commit field (`message` / `author` /
    /// `commit`) is an honest empty page — the source port exposes no
    /// commit metadata to match against. One row per revision that
    /// contains a match, in commit order. A blank query is an empty page
    /// (`INVALID_ARGUMENT` is not in the operation's error set).
    pub fn search_git_history(
        &self,
        ctx: &RequestContext,
        request: &GitHistorySearchQuery,
    ) -> CodeResult<Page<GitHistoryMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let limit = request.limit.unwrap_or(50).clamp(1, PageRequest::MAX_LIMIT);
        let page = PageRequest::new(limit);
        page.validate()?;
        if request.query.trim().is_empty() || request.field.is_some() {
            return build_page(Vec::new(), &page);
        }
        let needle = request.query.to_lowercase();
        let mut items: Vec<GitHistoryMatch> = Vec::new();
        for sha in self.sources.list_revisions() {
            let Some(sources) = self.sources.files_for(&sha) else {
                continue;
            };
            let matched = sources.values().any(|content| {
                content
                    .lines()
                    .any(|line| line.to_lowercase().contains(&needle))
            });
            if matched {
                items.push(GitHistoryMatch {
                    revision: sha,
                    author: None,
                    timestamp: None,
                    message: None,
                    matched_field: None,
                });
            }
        }
        items.sort_by(|left, right| left.revision.cmp(&right.revision));
        build_page(items, &page)
    }
}
