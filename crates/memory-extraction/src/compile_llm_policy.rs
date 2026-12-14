//! W-5.1 compile LLM layer (skill-driven output): the four output shapes, the
//! DSL AST whitelist (named refusal outside it), the 8000-char cap, the
//! hash-conditional write (C4), and the best-effort verification-state
//! marker.
//!
//! Honest boundary: the deterministic compilation layer (C4, map/reduce
//! authoring, the model compiler behind `UKMA_COMPILE_MODEL`) is confirmed
//! present in this crate. What this slice adds is the **pure policy** the
//! plan row names: the skill-driven output-shape selection, the DSL AST
//! whitelist with a named refusal, the output-size cap, the
//! hash-conditional write, and the verification-state marker — without
//! touching the wire-level API. The LLM layer is best-effort: its
//! verification state is reported honestly (a spec §1.2 non-goal; an
//! unvalidated compilation is never presented as validated).

/// The four compile output shapes (the skill decides the shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputShape {
    /// An LLM Wiki.
    Wiki,
    /// A Knowledge Graph.
    KnowledgeGraph,
    /// A Daily Report.
    DailyReport,
    /// A Distillation.
    Distillation,
}

impl OutputShape {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wiki => "wiki",
            Self::KnowledgeGraph => "knowledge_graph",
            Self::DailyReport => "daily_report",
            Self::Distillation => "distillation",
        }
    }

    /// Parse a wire token; `None` for an unknown token.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "wiki" => Some(Self::Wiki),
            "knowledge_graph" => Some(Self::KnowledgeGraph),
            "daily_report" => Some(Self::DailyReport),
            "distillation" => Some(Self::Distillation),
            _ => None,
        }
    }
}

/// The output container (how the compilation is written out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// A single wiki document.
    Wiki,
    /// A set of files.
    Files,
}

impl OutputFormat {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wiki => "wiki",
            Self::Files => "files",
        }
    }

    /// Parse a wire token; `None` for an unknown token.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "wiki" => Some(Self::Wiki),
            "files" => Some(Self::Files),
            _ => None,
        }
    }
}

/// The compilation DSL AST whitelist (the allowed node/operation tokens).
pub const DSL_AST_WHITELIST: &[&str] = &[
    "section",
    "paragraph",
    "list",
    "item",
    "quote",
    "citation",
    "table",
    "row",
    "cell",
    "heading",
];

/// The result of a DSL AST whitelist check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AstCheck {
    /// Every token is in the whitelist.
    Ok,
    /// A token outside the whitelist was found — a **named refusal** (never
    /// silently accepted).
    Refused { token: String },
}

/// Check a compile DSL AST against the whitelist.
///
/// The first off-whitelist token (in order) is the named refusal.
pub fn check_dsl_ast(tokens: &[&str]) -> AstCheck {
    for token in tokens {
        if !DSL_AST_WHITELIST.contains(token) {
            return AstCheck::Refused {
                token: token.to_string(),
            };
        }
    }
    AstCheck::Ok
}

/// The compilation output-size cap (characters).
pub const MAX_COMPILE_OUTPUT_CHARS: usize = 8_000;

/// Whether a compilation of the given length is within the cap.
pub fn within_output_cap(len: usize) -> bool {
    len <= MAX_COMPILE_OUTPUT_CHARS
}

/// The hash-conditional write decision (C4: a write like any other).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteDecision {
    /// The content hash is unchanged — do not rewrite.
    NoChange,
    /// The content hash changed — write.
    Write,
}

/// Decide whether to write from the previous and new content hashes.
///
/// `None` previous hash (a first write) always writes.
pub fn hash_conditional_write(previous: Option<&str>, new: &str) -> WriteDecision {
    match previous {
        Some(p) if p == new => WriteDecision::NoChange,
        _ => WriteDecision::Write,
    }
}

/// The best-effort verification state (reported honestly; spec §1.2
/// non-goal — an unvalidated compilation is never presented as validated).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationState {
    /// The compilation passed its verification (citations resolve, shape
    /// validated).
    Validated,
    /// Best-effort only: the verification was not completed (the model was
    /// unavailable / errored / the response did not validate).
    Unvalidated,
}

impl VerificationState {
    /// Whether this state is the honest `validated` marker (never a
    /// fabricated one).
    pub fn is_validated(&self) -> bool {
        matches!(self, Self::Validated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_output_shapes_round_trip() {
        for shape in [
            OutputShape::Wiki,
            OutputShape::KnowledgeGraph,
            OutputShape::DailyReport,
            OutputShape::Distillation,
        ] {
            assert_eq!(OutputShape::from_token(shape.as_str()), Some(shape));
        }
        assert_eq!(OutputShape::from_token("bogus"), None);
    }

    #[test]
    fn the_two_output_formats_round_trip() {
        assert_eq!(OutputFormat::from_token("wiki"), Some(OutputFormat::Wiki));
        assert_eq!(OutputFormat::from_token("files"), Some(OutputFormat::Files));
        assert_eq!(OutputFormat::from_token("bogus"), None);
    }

    #[test]
    fn an_off_whitelist_dsl_token_is_a_named_refusal() {
        assert_eq!(check_dsl_ast(&["section", "paragraph"]), AstCheck::Ok);
        assert_eq!(
            check_dsl_ast(&["section", "exec", "paragraph"]),
            AstCheck::Refused {
                token: "exec".to_string()
            }
        );
    }

    #[test]
    fn the_eight_thousand_char_cap() {
        assert!(within_output_cap(8_000));
        assert!(!within_output_cap(8_001));
        assert!(within_output_cap(0));
    }

    #[test]
    fn the_hash_conditional_write_skips_unchanged() {
        assert_eq!(
            hash_conditional_write(Some("abc"), "abc"),
            WriteDecision::NoChange
        );
        assert_eq!(
            hash_conditional_write(Some("abc"), "def"),
            WriteDecision::Write
        );
        assert_eq!(hash_conditional_write(None, "abc"), WriteDecision::Write);
    }

    #[test]
    fn the_verification_state_is_reported_honestly() {
        assert!(VerificationState::Validated.is_validated());
        assert!(!VerificationState::Unvalidated.is_validated());
    }
}
