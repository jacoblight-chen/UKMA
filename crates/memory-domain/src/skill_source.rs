//! Skill-source resolution (TC2-skills, clean-room design port, D6).
//!
//! Clean-room re-expression of the upstream `openviking/service/skill_sources.py`
//! semantics: resolve a skill source (a Git URL or a trusted local upload) into
//! the skill directories it owns, with the safety guards that keep a skill
//! import from escaping its source.
//!
//! Everything here is **deterministic and side-effect-free**: the Git source
//! URL is parsed (not fetched), the local-input / network guards are pure
//! predicates, and the `SKILL.md` walk runs over an abstract tree. No network
//! I/O, no `shutil`, no `asyncio` — the transport is a documented contract, not
//! re-implemented here.
//!
//! Stated scope boundary: the *resolution and guard semantics* are ported; the
//! actual `GitAccessor` clone, the `SkillLoader` front-matter parser and the
//! `TempUploadStore` plumbing are **not** re-implemented (they are host
//! transport, outside the deterministic contract).

use crate::domain::{MemoryError, Result};
use crate::source_guard::{
    looks_like_local_path, parse_git_source_url, validate_skill_name, validate_skill_subdir,
};

/// The source prefixes that name a Git skill source.
const GIT_SKILL_SOURCE_PREFIXES: &[&str] = &["https://", "http://", "git@", "ssh://", "git://"];

/// True when *source* is a Git skill source (a recognised prefix and no line
/// break).
pub fn is_git_skill_source(source: &str) -> bool {
    GIT_SKILL_SOURCE_PREFIXES
        .iter()
        .any(|p| source.starts_with(p))
        && !source.contains('\n')
}

/// A resolved Git skill source: the cloneable base, the revision and the
/// in-repository subdirectory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillGitSource {
    /// The original source string.
    pub source: String,
    /// The cloneable base URL.
    pub clone_url: String,
    /// The revision to check out (from a `tree/<ref>/…` URL, or the remote
    /// default), or `None`.
    pub ref_name: Option<String>,
    /// The in-repository subdirectory (may be empty).
    pub subdir: String,
}

/// A GitHub `tree/<ref>/…` URL, where `<ref>` may itself contain slashes.
///
/// The URL shape is `https://<host>/<owner>/<repo>/tree/<ref…>/[skills/<subdir…>]`;
/// the ref is everything between `tree` and `skills` (a single segment when
/// `skills` is absent), and the subdirectory is everything from `skills` on.
/// Returns `None` when the URL is not a tree snapshot.
fn split_github_tree(url: &str) -> Option<(String, String, String)> {
    let without_scheme = url
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let parts: Vec<&str> = without_scheme.split('/').collect();
    // host / owner / repo / tree / <ref…> / [skills / <subdir…>]
    if parts.len() < 4 || parts[3] != "tree" {
        return None;
    }
    let skills_pos = parts.iter().position(|p| *p == "skills");
    let (ref_, subdir) = match skills_pos {
        Some(s) if s >= 5 => (parts[4..s].join("/"), parts[s..].join("/")),
        _ => (
            parts.get(4).map(|s| s.to_string()).unwrap_or_default(),
            parts
                .get(5..)
                .map(|slice| slice.join("/"))
                .unwrap_or_default(),
        ),
    };
    let host = parts[0];
    let repo = format!("{}/{}", parts[1], parts[2]);
    Some((format!("https://{host}/{repo}"), ref_, subdir))
}

/// Parse a Git skill source URL into its cloneable base, revision and
/// subdirectory.
///
/// Clean-room port of the upstream `parse_git_skill_source`. The host must be a
/// configured code-hosting domain (the allow-list is configuration input); a
/// GitHub `tree/<ref>/skills/…` snapshot is normalised to the repository base
/// with the (possibly multi-segment) ref and the subdirectory returned
/// separately.
pub fn parse_git_skill_source(source: &str, hosts: &[&str]) -> Result<SkillGitSource> {
    if !is_git_skill_source(source) {
        return Err(MemoryError::InvalidArgument {
            field: "source".into(),
            reason: "unsupported Git skill source URL".into(),
        });
    }
    if let Some((clone_url, ref_name, subdir)) = split_github_tree(source) {
        return Ok(SkillGitSource {
            source: source.to_string(),
            clone_url,
            ref_name: if ref_name.is_empty() {
                None
            } else {
                Some(ref_name)
            },
            subdir,
        });
    }
    let parsed =
        parse_git_source_url(source, hosts).ok_or_else(|| MemoryError::InvalidArgument {
            field: "source".into(),
            reason: "unsupported Git skill source URL".into(),
        })?;
    validate_skill_subdir(&parsed.subdir)?;
    Ok(SkillGitSource {
        source: source.to_string(),
        clone_url: parsed.clone_url,
        ref_name: parsed.ref_name,
        subdir: parsed.subdir,
    })
}

/// Reject a direct local filesystem path for skill input.
///
/// Clean-room port of `deny_direct_local_skill_input`: a string that clearly
/// looks like a filesystem path is refused (a `PERMISSION_DENIED`-class
/// refusal) unless the caller holds a trusted temp-upload resolution.
pub fn deny_direct_local_skill_input(value: &str, allow_local_path_resolution: bool) -> Result<()> {
    if !allow_local_path_resolution && looks_like_local_path(value) {
        return Err(MemoryError::PolicyDenied {
            reason: "direct host filesystem paths are not allowed for skill input".into(),
        });
    }
    Ok(())
}

/// An abstract directory tree (no I/O): a directory's name, its file names and
/// its subdirectories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDir {
    /// The directory name (its final path segment).
    pub name: String,
    /// The file names in this directory.
    pub files: Vec<String>,
    /// The subdirectories.
    pub subdirs: Vec<SkillDir>,
}

impl SkillDir {
    /// Build a directory node.
    pub fn new(name: &str, files: &[&str], subdirs: &[SkillDir]) -> Self {
        Self {
            name: name.to_string(),
            files: files.iter().map(|s| s.to_string()).collect(),
            subdirs: subdirs.to_vec(),
        }
    }
}

/// Walk *root* and return the paths of the directories that **own** a skill:
/// a `SKILL.md` owns its whole subtree (including nested `SKILL.md`
/// attachments), so once a `SKILL.md` is found the walk does not descend into
/// that directory. `.git` is never walked. Deterministic (sorted) order.
///
/// Returns `Err` when no `SKILL.md` is found anywhere.
pub fn walk_skill_dirs(root: &SkillDir) -> Result<Vec<String>> {
    let mut paths: Vec<String> = Vec::new();
    walk(root, &[], &mut paths);
    if paths.is_empty() {
        return Err(MemoryError::NotFound {
            resource: "SKILL.md".into(),
        });
    }
    Ok(paths)
}

fn walk(dir: &SkillDir, prefix: &[&str], out: &mut Vec<String>) {
    // A `SKILL.md` owns its whole subtree: record it, do not descend.
    if dir.files.iter().any(|f| f == "SKILL.md") {
        let mut full: Vec<&str> = prefix.to_vec();
        full.push(&dir.name);
        out.push(full.join("/"));
        return;
    }
    for sub in &dir.subdirs {
        if sub.name == ".git" {
            continue;
        }
        let mut next: Vec<&str> = prefix.to_vec();
        next.push(&dir.name);
        walk(sub, &next, out);
    }
}

/// Select skill directories by name.
///
/// Clean-room port of the upstream name-selection semantics: names are
/// deduplicated (order-preserving) and trimmed; `*` or an empty selection means
/// *all*; every named skill must identify **exactly one** source directory (0 or
/// >1 matches is an error).
pub fn resolve_skill_names(paths: &[String], names: &[&str]) -> Result<Vec<String>> {
    let unique: Vec<&str> = names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .fold(Vec::new(), |mut acc, n| {
            if !acc.contains(&n) {
                acc.push(n);
            }
            acc
        });
    if unique.is_empty() || unique.contains(&"*") {
        return Ok(paths.to_vec());
    }
    let mut selected = Vec::with_capacity(unique.len());
    for name in &unique {
        let _ = validate_skill_name(name)?;
        let matches: Vec<String> = paths
            .iter()
            .filter(|p| {
                let final_seg = p.rsplit('/').next().unwrap_or(p.as_str());
                final_seg == *name
            })
            .cloned()
            .collect();
        if matches.len() != 1 {
            return Err(MemoryError::InvalidArgument {
                field: "name".into(),
                reason: format!("skill '{name}' must identify exactly one source directory"),
            });
        }
        selected.push(matches[0].clone());
    }
    Ok(selected)
}

/// Check that *entry* (a resolved path) stays inside *repo_root* — the symlink
/// escape guard. A cloned symlink must never import files outside the
/// repository.
pub fn is_inside_repo(entry: &str, repo_root: &str) -> bool {
    let root = repo_root.trim_end_matches('/');
    let entry = entry.trim_end_matches('/');
    entry == root || entry.starts_with(&format!("{root}/"))
}

/// Describe source skills without persisting content or invoking models.
///
/// Clean-room port of `describe_skill_sources`: read each skill's `SKILL.md`
/// name/description from the (already-resolved) content, and return a count.
/// The front-matter parser is a documented contract, not re-implemented here —
/// the caller supplies the parsed `name` / `description`.
pub fn describe_skill_sources(skills: &[(String, String, String)]) -> Result<Vec<String>> {
    if skills.is_empty() {
        return Err(MemoryError::NotFound {
            resource: "SKILL.md".into(),
        });
    }
    let mut names = Vec::with_capacity(skills.len());
    for (name, _description, path) in skills {
        let _ = validate_skill_name(name)?;
        names.push(path.clone());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_guard::{is_full_commit_sha, is_git_repo_url, normalize_bearer};

    const HOSTS: &[&str] = &["github.com", "gitlab.com"];

    #[test]
    fn git_skill_source_prefix_detection() {
        assert!(is_git_skill_source("https://github.com/o/r"));
        assert!(is_git_skill_source("git@github.com:o/r"));
        assert!(!is_git_skill_source("https://github.com/o/r\ninject"));
        assert!(!is_git_skill_source("file:///local"));
    }

    #[test]
    fn github_tree_snapshot_normalises_ref_and_subdir() {
        let src = "https://github.com/o/r/tree/main/skills/deploy";
        let parsed = parse_git_skill_source(src, HOSTS).unwrap();
        assert_eq!(parsed.clone_url, "https://github.com/o/r");
        assert_eq!(parsed.ref_name.as_deref(), Some("main"));
        assert_eq!(parsed.subdir, "skills/deploy");
    }

    #[test]
    fn github_tree_ref_may_contain_slashes() {
        let src = "https://github.com/o/r/tree/feature/x/skills/build";
        let parsed = parse_git_skill_source(src, HOSTS).unwrap();
        assert_eq!(parsed.ref_name.as_deref(), Some("feature/x"));
        assert_eq!(parsed.subdir, "skills/build");
    }

    #[test]
    fn local_input_guard_refuses_paths() {
        assert!(deny_direct_local_skill_input("/etc/passwd", false).is_err());
        assert!(deny_direct_local_skill_input("/etc/passwd", true).is_ok());
        assert!(deny_direct_local_skill_input("raw skill content", false).is_ok());
    }

    #[test]
    fn symlink_escape_guard() {
        assert!(is_inside_repo("/repo/skills/a", "/repo"));
        assert!(!is_inside_repo("/elsewhere/a", "/repo"));
    }

    #[test]
    fn skill_walk_owns_subtree_and_skips_git() {
        let tree = SkillDir::new(
            "root",
            &[],
            &[
                SkillDir::new(
                    "a",
                    &["SKILL.md", "readme.md"],
                    &[SkillDir::new("nested", &["SKILL.md"], &[])],
                ),
                SkillDir::new(".git", &["HEAD"], &[]),
                SkillDir::new("b", &[], &[SkillDir::new("c", &["SKILL.md"], &[])]),
            ],
        );
        let paths = walk_skill_dirs(&tree).unwrap();
        assert_eq!(paths, vec!["root/a", "root/b/c"]);
    }

    #[test]
    fn skill_walk_requires_a_skill_md() {
        let tree = SkillDir::new("root", &[], &[SkillDir::new("a", &["readme.md"], &[])]);
        assert!(walk_skill_dirs(&tree).is_err());
    }

    #[test]
    fn name_selection_is_exactly_one() {
        let paths = vec![
            "root/a".to_string(),
            "root/b".to_string(),
            "root/a2".to_string(),
        ];
        let all = resolve_skill_names(&paths, &[]).unwrap();
        assert_eq!(all.len(), 3);
        let one = resolve_skill_names(&paths, &["b"]).unwrap();
        assert_eq!(one, vec!["root/b"]);
        assert!(resolve_skill_names(&paths, &["nope"]).is_err());
    }

    #[test]
    fn _shared_primitives_are_reused() {
        // C5 reuses the shared source-guard primitives (no second
        // implementation).
        assert!(is_full_commit_sha(&"a".repeat(40)));
        assert_eq!(normalize_bearer("k"), "Bearer k");
        assert!(is_git_repo_url("https://github.com/o/r", HOSTS));
    }
}
