//! In-memory source snapshots and the development-only scope
//! authorizer. No durability or cross-process guarantee (dev/test only).

use super::*;

/// In-memory source snapshots. Development/test only: it makes no durability or
/// cross-process claim.
#[derive(Debug, Default)]
pub struct InMemorySources {
    snapshots: BTreeMap<String, SourceSnapshot>,
    aliases: BTreeMap<String, String>,
}

impl InMemorySources {
    /// Empty source set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a clean snapshot for `commit_sha`.
    pub fn with_commit(mut self, commit_sha: &str, files: Vec<SourceFile>) -> Self {
        self.insert(SourceSnapshot {
            commit_sha: commit_sha.to_string(),
            files,
            dirty: false,
        });
        self
    }

    /// Register a snapshot that contains uncommitted changes.
    pub fn with_dirty_commit(mut self, commit_sha: &str, files: Vec<SourceFile>) -> Self {
        self.insert(SourceSnapshot {
            commit_sha: commit_sha.to_string(),
            files,
            dirty: true,
        });
        self
    }

    /// Add one snapshot.
    pub fn insert(&mut self, snapshot: SourceSnapshot) {
        self.snapshots.insert(snapshot.commit_sha.clone(), snapshot);
    }

    /// Register `alias` (for example `@cwd`) as standing for the real
    /// `commit_sha`. An alias is inert unless registered, so the default
    /// behavior for every existing source is unchanged.
    pub fn with_alias(mut self, alias: &str, commit_sha: &str) -> Self {
        self.aliases
            .insert(alias.to_string(), commit_sha.to_string());
        self
    }
}

impl SourceSnapshotPort for InMemorySources {
    fn snapshot(&self, revision: &RepoRevision) -> CodeResult<SourceSnapshot> {
        let sha = self.resolve(&revision.commit_sha);
        let resolved = RepoRevision {
            commit_sha: sha,
            ..revision.clone()
        };
        resolved.validate()?;
        self.snapshots
            .get(&resolved.commit_sha)
            .cloned()
            .ok_or_else(|| CodeError::SourceUnavailable {
                revision: resolved.commit_sha.clone(),
            })
    }

    fn resolve(&self, commit_sha: &str) -> String {
        self.aliases
            .get(commit_sha)
            .cloned()
            .unwrap_or_else(|| commit_sha.to_string())
    }

    fn files_for(&self, commit_sha: &str) -> Option<BTreeMap<String, String>> {
        self.snapshots.get(commit_sha).map(|snapshot| {
            snapshot
                .files
                .iter()
                .map(|file| (file.path.clone(), file.content.clone()))
                .collect()
        })
    }

    fn list_revisions(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.snapshots.keys().cloned().collect();
        keys.sort();
        keys
    }
}

/// A [`SourceSnapshotPort`] whose snapshot set can be atomically replaced at
/// runtime (CodeGraph `--watch` hot-swap). The code domain reads the snapshot
/// on every call, so a `replace` is immediately visible to in-flight and future
/// tool calls without rebuilding the gateway.
pub struct SwappableSources {
    inner: std::sync::RwLock<InMemorySources>,
}

impl SwappableSources {
    /// Wrap an initial source set.
    pub fn new(initial: InMemorySources) -> Self {
        Self {
            inner: std::sync::RwLock::new(initial),
        }
    }

    /// Atomically replace the whole snapshot set (including `@cwd` alias).
    pub fn replace(&self, new: InMemorySources) {
        let mut guard = self.inner.write().expect("source lock poisoned");
        *guard = new;
    }
}

impl SourceSnapshotPort for SwappableSources {
    fn snapshot(&self, revision: &RepoRevision) -> CodeResult<SourceSnapshot> {
        self.inner
            .read()
            .expect("source lock poisoned")
            .snapshot(revision)
    }

    fn resolve(&self, commit_sha: &str) -> String {
        self.inner
            .read()
            .expect("source lock poisoned")
            .resolve(commit_sha)
    }

    fn files_for(&self, commit_sha: &str) -> Option<BTreeMap<String, String>> {
        self.inner
            .read()
            .expect("source lock poisoned")
            .files_for(commit_sha)
    }

    fn list_revisions(&self) -> Vec<String> {
        self.inner
            .read()
            .expect("source lock poisoned")
            .list_revisions()
    }
}

// ---------------------------------------------------------------------------
// Authorization port
// ---------------------------------------------------------------------------

/// Authorization decisions for the code operations. The default
/// [`ScopeAuthorizer`] only checks the scope list; a policy-backed authorizer
/// (P6/P10) adds per-resource rules without changing the operation surface.
pub trait CodeAuthorizer: Send + Sync {
    /// Require `scope` on the request context.
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> CodeResult<()>;

    /// Per-symbol read permission. Defaults to allow.
    fn check_symbol(&self, _ctx: &RequestContext, _symbol: &Symbol) -> CodeResult<()> {
        Ok(())
    }

    /// Per-file read permission. Defaults to allow.
    fn check_path(&self, _ctx: &RequestContext, _path: &str) -> CodeResult<()> {
        Ok(())
    }
}

/// Default authorizer: the delegated scope must be present on the context.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeAuthorizer;

impl CodeAuthorizer for ScopeAuthorizer {
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> CodeResult<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(CodeError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Index
// ---------------------------------------------------------------------------
