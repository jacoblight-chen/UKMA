//! W-3.7 git-history mining goldens: `code.mining_history` (CAPI-46),
//! `code.mining_history_file` (CAPI-47) and `code.search_git_history`
//! (CAPI-48).
//!
//! The operations mine what the source port actually exposes (per-revision
//! file content). Each golden covers the positive path, the validation /
//! limit edge, the authorization (FORBIDDEN) path, the alias (revision
//! resolution) path and the unknown-target (honest empty, never
//! NOT_FOUND) path.

use std::sync::Arc;

use code_intelligence::domain::{
    GitHistorySearchQuery, HistorySearchField, MineKind, MiningHistoryFileQuery,
    MiningHistoryQuery, SourceFile,
};
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use code_intelligence::UnportedParser;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMIT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Build the two-revision source set: A has `a.rs` (3 lines) and `b.rs`
/// (4 lines); B has `a.rs` (2 lines) and `c.rs` (1 line).
fn sources() -> InMemorySources {
    InMemorySources::new()
        .with_commit(
            COMMIT_A,
            vec![
                SourceFile::new("src/a.rs", "l1\nl2\nl3\n"),
                SourceFile::new("src/b.rs", "l1\nl2\nl3\nl4\n"),
            ],
        )
        .with_commit(
            COMMIT_B,
            vec![
                SourceFile::new("src/a.rs", "l1\nl2\n"),
                SourceFile::new("src/c.rs", "l1\n"),
            ],
        )
}

/// A service over the two-revision source set.
fn service() -> CodeIntelligenceService {
    CodeIntelligenceService::new(Arc::new(UnportedParser::new()), Arc::new(sources()))
}

fn ctx(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: "tenant-1".to_string(),
            project_id: "project-1".to_string(),
            repo_id: Some(REPO.to_string()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn read_ctx() -> RequestContext {
    ctx(&["code:read"])
}

// ---------------------------------------------------------------------------
// CAPI-46 code.mining_history
// ---------------------------------------------------------------------------

#[test]
fn capi46_mining_history_mines_the_whole_revision_by_line_count() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .mining_history(
            &ctx,
            &MiningHistoryQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                mine_kind: MineKind::Hotspots,
                limit: None,
            },
        )
        .expect("mining must succeed");
    // b.rs (4 lines) ranks above a.rs (3 lines).
    assert_eq!(result.entries.len(), 2);
    assert_eq!(result.entries[0].subject, "src/b.rs");
    assert_eq!(result.entries[0].score, Some(4.0));
    assert_eq!(result.entries[1].subject, "src/a.rs");
    assert_eq!(result.entries[1].score, Some(3.0));
    assert_eq!(result.entries[0].kind, MineKind::Hotspots);
    assert!(result.summary.is_some());
}

#[test]
fn capi46_mining_history_unknown_revision_is_an_empty_report() {
    let svc = service();
    let ctx = read_ctx();
    let missing = "cccccccccccccccccccccccccccccccccccc";
    let result = svc
        .mining_history(
            &ctx,
            &MiningHistoryQuery {
                repository_id: REPO.to_string(),
                revision: missing.to_string(),
                mine_kind: MineKind::Churn,
                limit: None,
            },
        )
        .expect("mining must succeed (honest empty, not an error)");
    assert!(result.entries.is_empty());
    assert!(result.summary.as_deref().unwrap().contains("no source"));
}

#[test]
fn capi46_mining_history_limit_truncates_the_rows() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .mining_history(
            &ctx,
            &MiningHistoryQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                mine_kind: MineKind::Ownership,
                limit: Some(1),
            },
        )
        .expect("mining must succeed");
    assert_eq!(result.entries.len(), 1);
    assert_eq!(result.entries[0].subject, "src/b.rs");
    // Ownership states honestly that author metadata is unavailable.
    assert!(result
        .summary
        .as_deref()
        .unwrap()
        .contains("author metadata"));
}

#[test]
fn capi46_mining_history_resolves_a_registered_alias() {
    let svc = CodeIntelligenceService::new(
        Arc::new(UnportedParser::new()),
        Arc::new(sources().with_alias("@cwd", COMMIT_B)),
    );
    let ctx = read_ctx();
    let result = svc
        .mining_history(
            &ctx,
            &MiningHistoryQuery {
                repository_id: REPO.to_string(),
                revision: "@cwd".to_string(),
                mine_kind: MineKind::Hotspots,
                limit: None,
            },
        )
        .expect("mining must succeed");
    // COMMIT_B has a.rs (2) and c.rs (1).
    assert_eq!(result.entries.len(), 2);
    assert_eq!(result.entries[0].subject, "src/a.rs");
    assert_eq!(result.entries[0].score, Some(2.0));
}

#[test]
fn capi46_mining_history_requires_the_read_scope() {
    let svc = service();
    let ctx = ctx(&["memory:read"]);
    let err = svc
        .mining_history(
            &ctx,
            &MiningHistoryQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                mine_kind: MineKind::Hotspots,
                limit: None,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, code_intelligence::CodeError::Forbidden { .. }),
        "a caller without code:read must be FORBIDDEN, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// CAPI-47 code.mining_history_file
// ---------------------------------------------------------------------------

#[test]
fn capi47_mining_history_file_walks_a_file_across_revisions() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .mining_history_file(
            &ctx,
            &MiningHistoryFileQuery {
                repository_id: REPO.to_string(),
                path: "src/a.rs".to_string(),
                since: None,
                limit: None,
            },
        )
        .expect("mining must succeed");
    // a.rs exists in both revisions (3 lines in A, 2 in B).
    assert_eq!(result.total_commits, 2);
    assert_eq!(result.entries.len(), 2);
    let a = result
        .entries
        .iter()
        .find(|e| e.revision == COMMIT_A)
        .expect("revision A present");
    let b = result
        .entries
        .iter()
        .find(|e| e.revision == COMMIT_B)
        .expect("revision B present");
    assert_eq!(a.additions, Some(3));
    assert_eq!(b.additions, Some(2));
    // Commit metadata is not exposed by the source port.
    assert!(a.author.is_none() && a.timestamp.is_none() && a.message.is_none());
    assert!(a.deletions.is_none());
}

#[test]
fn capi47_mining_history_file_absent_file_is_an_empty_report() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .mining_history_file(
            &ctx,
            &MiningHistoryFileQuery {
                repository_id: REPO.to_string(),
                path: "src/none.rs".to_string(),
                since: None,
                limit: None,
            },
        )
        .expect("mining must succeed (honest empty)");
    assert_eq!(result.total_commits, 0);
    assert!(result.entries.is_empty());
}

#[test]
fn capi47_mining_history_file_limit_truncates_the_rows() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .mining_history_file(
            &ctx,
            &MiningHistoryFileQuery {
                repository_id: REPO.to_string(),
                path: "src/a.rs".to_string(),
                since: None,
                limit: Some(1),
            },
        )
        .expect("mining must succeed");
    // total_commits reflects the full history (2), the page is truncated to 1.
    assert_eq!(result.total_commits, 2);
    assert_eq!(result.entries.len(), 1);
}

#[test]
fn capi47_mining_history_file_requires_the_read_scope() {
    let svc = service();
    let ctx = ctx(&[]);
    let err = svc
        .mining_history_file(
            &ctx,
            &MiningHistoryFileQuery {
                repository_id: REPO.to_string(),
                path: "src/a.rs".to_string(),
                since: None,
                limit: None,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, code_intelligence::CodeError::Forbidden { .. }),
        "a caller without code:read must be FORBIDDEN, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// CAPI-48 code.search_git_history
// ---------------------------------------------------------------------------

#[test]
fn capi48_search_git_history_matches_line_text_across_revisions() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .search_git_history(
            &ctx,
            &GitHistorySearchQuery {
                repository_id: REPO.to_string(),
                query: "l4".to_string(),
                field: None,
                limit: None,
            },
        )
        .expect("search must succeed");
    // Only revision A contains "l4" (in b.rs).
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].revision, COMMIT_A);
    assert!(result.items[0].matched_field.is_none());
}

#[test]
fn capi48_search_git_history_no_match_is_an_empty_page() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .search_git_history(
            &ctx,
            &GitHistorySearchQuery {
                repository_id: REPO.to_string(),
                query: "zzz-not-present".to_string(),
                field: None,
                limit: None,
            },
        )
        .expect("search must succeed");
    assert!(result.items.is_empty());
}

#[test]
fn capi48_search_git_history_blank_query_is_an_empty_page() {
    let svc = service();
    let ctx = read_ctx();
    let result = svc
        .search_git_history(
            &ctx,
            &GitHistorySearchQuery {
                repository_id: REPO.to_string(),
                query: "   ".to_string(),
                field: None,
                limit: None,
            },
        )
        .expect("search must succeed (honest empty, no INVALID_ARGUMENT)");
    assert!(result.items.is_empty());
}

#[test]
fn capi48_search_git_history_commit_field_is_an_honest_empty() {
    let svc = service();
    let ctx = read_ctx();
    // A specific commit field (message / author / commit) is not exposed by
    // the source port, so a field-scoped search is an honest empty page.
    for field in [
        HistorySearchField::Message,
        HistorySearchField::Author,
        HistorySearchField::Commit,
    ] {
        let result = svc
            .search_git_history(
                &ctx,
                &GitHistorySearchQuery {
                    repository_id: REPO.to_string(),
                    query: "l4".to_string(),
                    field: Some(field),
                    limit: None,
                },
            )
            .expect("search must succeed");
        assert!(result.items.is_empty(), "{field:?} must be an honest empty");
    }
}

#[test]
fn capi48_search_git_history_requires_the_read_scope() {
    let svc = service();
    let ctx = ctx(&[]);
    let err = svc
        .search_git_history(
            &ctx,
            &GitHistorySearchQuery {
                repository_id: REPO.to_string(),
                query: "l4".to_string(),
                field: None,
                limit: None,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, code_intelligence::CodeError::Forbidden { .. }),
        "a caller without code:read must be FORBIDDEN, got {err:?}"
    );
}
