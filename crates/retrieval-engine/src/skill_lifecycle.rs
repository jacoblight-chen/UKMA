//! W-4.5 skill domain lifecycle (TC2): `add_skill` is the **sole mutation
//! entry**, with four classified sources and the channel alignment invariant.
//!
//! Honest boundary: the `skill.*` lifecycle operations (create / update /
//! remove / list / read) and the gateway `memory.skill_*` artifacts are
//! confirmed present in the contract registry and the memory-domain skill
//! service; this module adds the **pure policy** the plan row names — the
//! `add_skill` sole-mutation-entry policy, the four-source classification
//! (data / git URL / GitHub tree URL / local one-time signed temp_upload),
//! and the channel alignment (11 enum / 9 registered) — without touching the
//! wire-level API. Agent sharing and skill sharing are the same domain
//! (`agent/skills/` shares the skill domain).

/// The four `add_skill` sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddSkillSource {
    /// Inline content / data.
    Data,
    /// A git URL.
    GitUrl,
    /// A GitHub tree URL.
    GitHubTreeUrl,
    /// A local source (a one-time signed temp_upload).
    LocalTempUpload,
}

impl AddSkillSource {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::GitUrl => "git_url",
            Self::GitHubTreeUrl => "github_tree_url",
            Self::LocalTempUpload => "local_temp_upload",
        }
    }
}

/// Classify an `add_skill` source string into one of the four sources.
///
/// - `data` (or blank / inline) -> [AddSkillSource::Data]
/// - a GitHub tree URL (`https://github.com/<owner>/<repo>/tree/...`) ->
///   [AddSkillSource::GitHubTreeUrl]
/// - a git URL (`git://`, `git@`, `.git`) -> [AddSkillSource::GitUrl]
/// - anything else is a local one-time signed temp_upload ->
///   [AddSkillSource::LocalTempUpload]
pub fn classify_add_skill_source(source: &str) -> AddSkillSource {
    let s = source.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("data") {
        return AddSkillSource::Data;
    }
    if s.starts_with("https://github.com/") && s.contains("/tree/") {
        return AddSkillSource::GitHubTreeUrl;
    }
    if s.starts_with("git://")
        || s.starts_with("git@")
        || s.ends_with(".git")
        || s.contains("://git.")
    {
        return AddSkillSource::GitUrl;
    }
    AddSkillSource::LocalTempUpload
}

/// Sole-mutation-entry policy: only `add_skill` may modify a skill — every
/// other path is refused.
pub fn can_modify_skill(operation: &str) -> bool {
    operation == "add_skill"
}

/// The channel alignment invariant: 11 enum values, 9 registered.
pub const SKILL_CHANNEL_ENUM_COUNT: usize = 11;
pub const SKILL_CHANNEL_REGISTERED_COUNT: usize = 9;

/// Verify the channel alignment (11 enum / 9 registered).
pub fn channel_alignment_holds(enum_count: usize, registered_count: usize) -> bool {
    enum_count == SKILL_CHANNEL_ENUM_COUNT && registered_count == SKILL_CHANNEL_REGISTERED_COUNT
}

/// The domain token agent sharing and skill sharing share — they are the same
/// `skill` domain (`agent/skills/` lives in the skill domain).
pub const AGENT_SKILL_SHARED_DOMAIN: &str = "skill";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_sources_are_classified() {
        assert_eq!(classify_add_skill_source("data"), AddSkillSource::Data);
        assert_eq!(classify_add_skill_source(""), AddSkillSource::Data);
        assert_eq!(
            classify_add_skill_source("https://github.com/acme/repo/tree/main/skills"),
            AddSkillSource::GitHubTreeUrl
        );
        assert_eq!(
            classify_add_skill_source("git@github.com:acme/repo.git"),
            AddSkillSource::GitUrl
        );
        assert_eq!(
            classify_add_skill_source("/tmp/uploads/skill.zip"),
            AddSkillSource::LocalTempUpload
        );
    }

    #[test]
    fn only_add_skill_can_modify_a_skill() {
        assert!(can_modify_skill("add_skill"));
        assert!(!can_modify_skill("skill.update"));
        assert!(!can_modify_skill("skill.create"));
        assert!(!can_modify_skill("direct_write"));
    }

    #[test]
    fn the_channel_alignment_is_eleven_enum_nine_registered() {
        assert!(channel_alignment_holds(
            SKILL_CHANNEL_ENUM_COUNT,
            SKILL_CHANNEL_REGISTERED_COUNT
        ));
        assert!(!channel_alignment_holds(10, 9));
        assert!(!channel_alignment_holds(11, 10));
        // The shared-domain fact is pinned by the const (a documented
        // invariant, not a dynamic behavior): agent/skills/ lives in the
        // skill domain.
        assert_eq!(AGENT_SKILL_SHARED_DOMAIN.to_string(), "skill".to_string());
    }
}
