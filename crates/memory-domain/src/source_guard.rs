//! Shared remote-source / credential guards (clean-room design port, D6).
//!
//! These are the deterministic, side-effect-free primitives shared by the C5
//! skill-source resolution (TC2-skills) and the C6 connector delegation
//! (TC2-federation). They are **semantics only** — the upstream behaviour is
//! re-expressed as pure predicates over explicit inputs, never as copied code
//! (D6 C-a: a wrong edge is worse than a missing one, so ambiguous input is
//! rejected, not guessed).
//!
//! Scope boundary (stated honestly): the git-URL classifier implements the
//! *documented contract* of the upstream `parse_git_repo_url` / `is_git_repo_url`
//! (accepted http(s) shapes, explicit git transports, reserved top-level pages,
//! browse routes). Per-platform domain *allow-lists are configuration input* to
//! these predicates, not a second hard-coded list maintained here.

use crate::domain::{MemoryError, Result};

/// The maximum length of a stored skill name.
pub const MAX_SKILL_NAME_LENGTH: usize = 64;

/// A commit SHA that is fully (40-hex) qualified.
///
/// Only the full form may be delegated / fetched by SHA over the wire; an
/// abbreviated SHA stays on the local pipeline where a full clone resolves it.
pub fn is_full_commit_sha(reference: &str) -> bool {
    reference.len() == 40 && reference.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Normalise an API key into a `Bearer` header value.
///
/// A key that already carries a case-insensitive `bearer ` prefix is used as
/// given; otherwise it is prefixed.
pub fn normalize_bearer(api_key: &str) -> String {
    if api_key.to_lowercase().starts_with("bearer ") {
        api_key.to_string()
    } else {
        format!("Bearer {api_key}")
    }
}

/// True when the string *clearly looks like a filesystem path*.
///
/// The shape test is conservative: an empty string, or one containing a line
/// break, is never treated as a path.
pub fn looks_like_local_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\n') || value.contains('\r') {
        return false;
    }
    let windows_drive = value
        .get(..1)
        .map(|c| c.chars().next().is_some_and(|c| c.is_ascii_alphabetic()))
        .unwrap_or(false)
        && value.len() >= 3
        && value.as_bytes()[1] == b':';
    value.starts_with('/')
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with("~/")
        || value.starts_with(".\\")
        || value.starts_with("..\\")
        || value.starts_with("~\\")
        || value.contains('/')
        || value.contains('\\')
        || windows_drive
}

/// The source prefixes that name a network (remotely fetchable) source.
const NETWORK_SOURCE_PREFIXES: &[&str] = &["http://", "https://", "git@", "ssh://", "git://"];

/// True when *source* begins with a network source prefix.
pub fn is_network_source(source: &str) -> bool {
    NETWORK_SOURCE_PREFIXES
        .iter()
        .any(|p| source.starts_with(p))
}

/// Validate and normalise a skill name.
///
/// The name must be a non-empty string, at most `MAX_SKILL_NAME_LENGTH`
/// characters, and may only contain ASCII letters, numbers, underscores and
/// hyphens. Returns the trimmed name.
pub fn validate_skill_name(name: &str) -> Result<String> {
    let normalized = name.trim();
    if normalized.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "name".into(),
            reason: "skill name must be a non-empty string".into(),
        });
    }
    if normalized.chars().count() > MAX_SKILL_NAME_LENGTH {
        return Err(MemoryError::InvalidArgument {
            field: "name".into(),
            reason: format!("skill name cannot exceed {MAX_SKILL_NAME_LENGTH} characters"),
        });
    }
    if !normalized
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(MemoryError::InvalidArgument {
            field: "name".into(),
            reason: "skill name may only contain ASCII letters, numbers, underscores and hyphens"
                .into(),
        });
    }
    Ok(normalized.to_string())
}

/// Validate a skill-source subdirectory.
///
/// The subdirectory must stay *inside* the repository: no backslashes, not an
/// absolute (POSIX) path, and no `..` segment.
pub fn validate_skill_subdir(subdir: &str) -> Result<()> {
    if subdir.contains('\\') {
        return Err(MemoryError::InvalidArgument {
            field: "subdir".into(),
            reason: "skill source subdir must not contain backslashes".into(),
        });
    }
    let segments: Vec<&str> = subdir.split('/').filter(|s| !s.is_empty()).collect();
    if segments.contains(&"..") {
        return Err(MemoryError::InvalidArgument {
            field: "subdir".into(),
            reason: "skill source subdir must not escape the repository (no `..` segments)".into(),
        });
    }
    if subdir.starts_with('/') {
        return Err(MemoryError::InvalidArgument {
            field: "subdir".into(),
            reason: "skill source subdir must not be an absolute path".into(),
        });
    }
    Ok(())
}

/// A parsed cloneable git source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGitSource {
    /// The cloneable base URL (a tree/commit snapshot URL is normalised to the
    /// repository base; explicit transports preserve their full path).
    pub clone_url: String,
    /// The revision to check out (from a tree/commit URL, or the default
    /// branch/commit), or `None` when the remote default is used.
    pub ref_name: Option<String>,
    /// The in-repository subdirectory, if the URL named one.
    pub subdir: String,
}

/// Top-level path segments that mark an http(s) URL as a platform-reserved
/// page rather than a repository.
const RESERVED_TOP_LEVEL_SEGMENTS: &[&str] = &[
    "dashboard",
    "help",
    "join",
    "login",
    "new",
    "search",
    "settings",
    "apps",
    "codespaces",
    "collections",
    "enterprise",
    "features",
    "issues",
    "marketplace",
    "notifications",
    "orgs",
    "pricing",
    "pulls",
    "sponsors",
    "topics",
    "trending",
    "admin",
    "explore",
    "groups",
    "users",
];

/// Repo-page path segments that mark an http(s) URL as a browse page rather
/// than a cloneable repository.
const NON_REPO_PATH_SEGMENTS: &[&str] = &[
    "blob",
    "commit",
    "commits",
    "issues",
    "merge_requests",
    "pull",
    "pulls",
    "raw",
    "releases",
    "wiki",
];

/// The Azure DevOps repository marker (`org/project/_git/repo`).
const AZURE_GIT_MARKER: &str = "_git";

/// True when *url* is a cloneable git repository URL.
///
/// Clean-room port of the documented `is_git_repo_url` contract. `hosts` are
/// the configured code-hosting domains (the allow-list is configuration
/// input, not a second hard-coded list).
///
/// - `git@` / `ssh://` / `git://` transports accept any non-empty path on a
///   configured host; the complete path is preserved.
/// - `http(s)` URLs must be on a configured host and must not be a
///   platform-reserved top-level page, a single-segment path, or a browse
///   route (`issues`, `pull`, `blob`, …).
/// - Accepted `http(s)` shapes: `owner/repo` (with or without `.git`), nested
///   clone URLs ending in `.git`, `owner/repo/tree/<ref>` with a single-segment
///   ref, GitLab `…/repo/-/tree/<ref>` and `…/repo/-/commit/<sha>`, and
///   Azure DevOps `org/project/_git/repo`.
pub fn is_git_repo_url(url: &str, hosts: &[&str]) -> bool {
    parse_git_source_url(url, hosts).is_some()
}

/// Split a URL into `(scheme, host, path)` without allocating a full `Url`.
fn split_scheme_host_path(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = match url.find("://") {
        Some(i) => (&url[..i], &url[i + 3..]),
        None => ("", url),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    Some((scheme, host, path))
}

/// Parse a whitelisted cloneable git source URL into its cloneable base,
/// revision and subdirectory.
///
/// Clean-room port of the documented `parse_git_repo_url` contract. Returns
/// `None` for browse pages, reserved top-level pages, single-segment http(s)
/// paths, and hosts that are not configured.
pub fn parse_git_source_url(url: &str, hosts: &[&str]) -> Option<ParsedGitSource> {
    // Explicit `git@` SCP-style transport: any non-empty path on a host.
    if let Some(rest) = url.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        if host.is_empty() || path.is_empty() {
            return None;
        }
        if !host_configured(host, hosts) {
            return None;
        }
        return Some(ParsedGitSource {
            clone_url: url.to_string(),
            ref_name: None,
            subdir: String::new(),
        });
    }

    let (scheme, host, path) = split_scheme_host_path(url)?;
    if scheme.is_empty() || host.is_empty() {
        return None;
    }
    if !matches!(scheme, "http" | "https" | "git" | "ssh") {
        return None;
    }
    if !host_configured(host, hosts) {
        return None;
    }

    // `git://` / `ssh://` explicit transports: preserve the complete path.
    if scheme == "git" || scheme == "ssh" {
        if path.is_empty() {
            return None;
        }
        return Some(ParsedGitSource {
            clone_url: url.to_string(),
            ref_name: None,
            subdir: String::new(),
        });
    }

    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    // Reserved top-level platform pages are not repositories.
    if RESERVED_TOP_LEVEL_SEGMENTS
        .iter()
        .any(|r| *r == parts[0].to_ascii_lowercase())
    {
        return None;
    }
    if parts.len() == 1 {
        return None;
    }

    // Azure DevOps: `org/project/_git/repo` (browse `?path=` URLs excluded).
    if let Some(azure_repo) = extract_azure_devops_repo_parts(&parts) {
        return Some(ParsedGitSource {
            clone_url: format!("{scheme}://{host}/{}", azure_repo.join("/")),
            ref_name: None,
            subdir: String::new(),
        });
    }

    // GitLab `/-/` separator: everything before it is the (possibly nested)
    // repository, everything after is a web route.
    if let Some(dash_index) = parts.iter().position(|p| *p == "-") {
        if dash_index >= 2 {
            let repo: Vec<&str> = parts[..dash_index].to_vec();
            let browse = &parts[dash_index + 1..];
            if browse.len() == 2 {
                let (route, ref_) = (browse[0], browse[1]);
                if (route == "tree" || route == "commit") && !ref_.is_empty() {
                    return Some(ParsedGitSource {
                        clone_url: format!("{scheme}://{host}/{}", repo.join("/")),
                        ref_name: Some(ref_.to_string()),
                        subdir: String::new(),
                    });
                }
            }
            return None;
        }
    }

    // A browse route anywhere in the path is not a repository.
    if parts
        .iter()
        .any(|p| NON_REPO_PATH_SEGMENTS.contains(&p.to_ascii_lowercase().as_str()))
    {
        // `tree` is allowed only as the single-segment-ref snapshot shape.
        let tree_pos = parts.iter().position(|p| *p == "tree");
        tree_pos?;
        // `owner/repo/tree/<ref>` with a single-segment ref.
        if let Some(pos) = tree_pos {
            let repo: Vec<&str> = parts[..pos].to_vec();
            if repo.len() >= 2 && pos + 1 < parts.len() && pos + 2 >= parts.len() {
                let ref_ = parts[pos + 1];
                if !ref_.is_empty() {
                    return Some(ParsedGitSource {
                        clone_url: format!("{scheme}://{host}/{}", repo.join("/")),
                        ref_name: Some(ref_.to_string()),
                        subdir: String::new(),
                    });
                }
            }
        }
        return None;
    }

    // Nested clone URLs ending in `.git` (subgroups) or plain `owner/repo`.
    if parts.last().is_some_and(|p| p.ends_with(".git")) {
        return Some(ParsedGitSource {
            clone_url: format!("{scheme}://{host}/{}", parts.join("/")),
            ref_name: None,
            subdir: String::new(),
        });
    }
    if parts.len() >= 2 {
        return Some(ParsedGitSource {
            clone_url: format!("{scheme}://{host}/{}", parts.join("/")),
            ref_name: None,
            subdir: String::new(),
        });
    }
    None
}

/// Extract the Azure DevOps repository parts (`org/project/_git/repo`).
fn extract_azure_devops_repo_parts<'a>(parts: &[&'a str]) -> Option<Vec<&'a str>> {
    let git_pos = parts.iter().position(|p| *p == AZURE_GIT_MARKER)?;
    if git_pos + 1 < parts.len() {
        return Some(parts[..=git_pos + 1].to_vec());
    }
    None
}

/// True when *host* is one of the configured code-hosting domains.
fn host_configured(host: &str, hosts: &[&str]) -> bool {
    hosts.contains(&host)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTS: &[&str] = &["github.com", "gitlab.com", "dev.azure.com"];

    #[test]
    fn sha_full_40_hex_is_delegable() {
        let full = "a".repeat(40);
        assert!(is_full_commit_sha(&full));
        assert!(!is_full_commit_sha(&"a".repeat(7)));
        assert!(!is_full_commit_sha(&"g".repeat(40)));
    }

    #[test]
    fn bearer_normalisation_preserves_existing_prefix() {
        assert_eq!(normalize_bearer("abc"), "Bearer abc");
        assert_eq!(normalize_bearer("Bearer abc"), "Bearer abc");
        assert_eq!(normalize_bearer("bearer abc"), "bearer abc");
    }

    #[test]
    fn local_path_shape_is_conservative() {
        assert!(looks_like_local_path("/etc/passwd"));
        assert!(looks_like_local_path("./relative"));
        assert!(looks_like_local_path("C:\\windows"));
        assert!(!looks_like_local_path(""));
        assert!(!looks_like_local_path("multi\nline"));
        assert!(!looks_like_local_path("plain token"));
    }

    #[test]
    fn skill_name_validation() {
        assert_eq!(validate_skill_name("  My-Skill_1 ").unwrap(), "My-Skill_1");
        assert!(validate_skill_name("").is_err());
        assert!(validate_skill_name(&"a".repeat(65)).is_err());
        assert!(validate_skill_name("bad name").is_err());
    }

    #[test]
    fn subdir_safety() {
        assert!(validate_skill_subdir("skills").is_ok());
        assert!(validate_skill_subdir("a/b").is_ok());
        assert!(validate_skill_subdir("a/../b").is_err());
        assert!(validate_skill_subdir("/abs").is_err());
        assert!(validate_skill_subdir("a\\b").is_err());
    }

    #[test]
    fn git_repo_url_classifier() {
        assert!(is_git_repo_url("https://github.com/owner/repo", HOSTS));
        assert!(is_git_repo_url("https://github.com/owner/repo.git", HOSTS));
        assert!(is_git_repo_url(
            "https://github.com/owner/repo/tree/main",
            HOSTS
        ));
        assert!(is_git_repo_url("git@github.com:owner/repo", HOSTS));
        // Browse pages and reserved top-level pages are not repositories.
        assert!(!is_git_repo_url(
            "https://github.com/owner/repo/issues/123",
            HOSTS
        ));
        assert!(!is_git_repo_url("https://github.com/topics/rust", HOSTS));
        // Unconfigured host.
        assert!(!is_git_repo_url("https://example.com/owner/repo", HOSTS));
    }
}
