//! Skill and Rule artifacts (ADR-072, M9-S14).
//!
//! A skill is a versioned document at `ukma://{tenant}/{project}/skills/{name}/SKILL.md`;
//! a rule is a compiled predicate that can be recalled on demand. Both are
//! first-class records with their own storage, not memories with a kind label —
//! a skill has a name and a content digest, and a rule has clauses that either
//! compile or do not.
//!
//! Two decisions worth stating:
//!
//! - **Registration is idempotent on `(name, digest)`.** Re-registering identical
//!   content returns the version it already has; only new content bumps one.
//! - **A rule compiles or it is rejected.** There is no partial rule and no
//!   evaluator that guesses: an unknown field, an unknown operator or an
//!   unterminated quote is `INVALID_ARGUMENT` at compile time, which is the only
//!   moment a human can still fix it.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::{MemoryError, Result};

/// A registered skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    /// Name, unique per scope.
    pub name: String,
    /// Version, bumped only when the content changes.
    pub version: u64,
    /// One-line description.
    pub description: String,
    /// `SKILL.md` content. When `body_ref` is set and an ArtifactStore is
    /// available, the canonical body lives in the store; this field holds a
    /// fallback or summary.
    pub body: String,
    /// M9-S14-T5: reference to the skill body in an ArtifactStore.
    /// When set, the authoritative body is read from the store at this ref.
    #[serde(default)]
    pub body_ref: Option<String>,
    /// SHA-256 of `body`.
    pub digest: String,
    /// Capability tokens the skill needs.
    pub requires: Vec<String>,
    /// First registration.
    pub created_at: i64,
    /// Last content change.
    pub updated_at: i64,
    /// Whether the skill was tombstoned.
    pub deleted: bool,
}

/// Digest of a skill body.
pub fn skill_digest(body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

impl Skill {
    /// The `ukma://` address of the artifact.
    pub fn uri(&self, tenant_id: &str, project_id: &str) -> String {
        format!(
            "ukma://{tenant_id}/{project_id}/skills/{}/SKILL.md",
            self.name
        )
    }

    /// Whether a re-registration would change anything.
    pub fn would_change(&self, description: &str, body: &str, requires: &[String]) -> bool {
        self.deleted
            || self.digest != skill_digest(body)
            || self.description != description
            || self.requires != requires
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
/// A field a rule clause can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleField {
    /// Memory kind token.
    Kind,
    /// BCP-47 language.
    Language,
    /// Summary text.
    Summary,
    /// Body text.
    Content,
    /// Record id.
    Id,
    /// Ranking trust.
    Trust,
}

impl RuleField {
    /// Parse a field token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "kind" => Some(Self::Kind),
            "language" => Some(Self::Language),
            "summary" => Some(Self::Summary),
            "content" => Some(Self::Content),
            "id" => Some(Self::Id),
            "trust" => Some(Self::Trust),
            _ => None,
        }
    }

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kind => "kind",
            Self::Language => "language",
            Self::Summary => "summary",
            Self::Content => "content",
            Self::Id => "id",
            Self::Trust => "trust",
        }
    }

    /// Whether the field is numeric.
    fn numeric(self) -> bool {
        matches!(self, Self::Trust)
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
/// An operator a rule clause can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOp {
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// At least (numeric or lexicographic).
    Gte,
    /// At most.
    Lte,
    /// Case-insensitive substring.
    Contains,
}

impl RuleOp {
    /// Parse an operator token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "==" => Some(Self::Eq),
            "!=" => Some(Self::Ne),
            ">=" => Some(Self::Gte),
            "<=" => Some(Self::Lte),
            "contains" => Some(Self::Contains),
            _ => None,
        }
    }

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Gte => ">=",
            Self::Lte => "<=",
            Self::Contains => "contains",
        }
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
/// One clause: `field op literal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleClause {
    /// Field read.
    pub field: RuleField,
    /// Comparison.
    pub op: RuleOp,
    /// Literal compared against.
    pub value: String,
}

/// A compiled rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Stable id (`rule:{name}`).
    pub rule_id: String,
    /// Name, unique per scope.
    pub name: String,
    /// Version, bumped when the expression changes.
    pub version: u64,
    /// The source expression, kept so a reviewer can read what was compiled.
    pub expression: String,
    /// Clauses, all of which must hold.
    pub clauses: Vec<RuleClause>,
    /// Action token the caller interprets.
    pub action: String,
    /// The skill the action references, when one was supplied and validated.
    #[serde(default)]
    pub skill_ref: Option<String>,
    /// When it was compiled.
    pub compiled_at: i64,
}

impl Rule {
    /// The identity of a rule by name.
    pub fn id_of(name: &str) -> String {
        format!("rule:{name}")
    }
}

/// What a rule clause can be evaluated against.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSubject<'a> {
    /// Memory kind token.
    pub kind: &'a str,
    /// BCP-47 language.
    pub language: &'a str,
    /// Summary text.
    pub summary: &'a str,
    /// Body text.
    pub content: &'a str,
    /// Record id.
    pub id: &'a str,
    /// Ranking trust.
    pub trust: f64,
}

/// Compile an expression into a rule.
///
/// Grammar: one or more clauses joined by `&&`, each `field op literal`, where
/// `literal` may be bare or quoted with `"` or `'`. Nothing else is accepted, so a
/// rule that compiles has exactly one meaning.
pub fn compile_rule(
    name: &str,
    expression: &str,
    action: &str,
    skill_ref: Option<&str>,
    now: i64,
) -> Result<Rule> {
    if name.trim().is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "name".to_string(),
            reason: "must be non-empty".to_string(),
        });
    }
    let clauses = parse_expression(expression)?;
    if clauses.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "expression".to_string(),
            reason: "must contain at least one clause".to_string(),
        });
    }
    // A skill reference is a single path segment (the skill's own name rule);
    // it is validated against the live skill set by the caller.
    let skill_ref = match skill_ref {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains(char::is_whitespace)
            {
                return Err(MemoryError::InvalidArgument {
                    field: "skill_ref".to_string(),
                    reason: "must be a single path segment".to_string(),
                });
            }
            Some(trimmed.to_string())
        }
        None => None,
    };
    Ok(Rule {
        rule_id: Rule::id_of(name),
        name: name.to_string(),
        version: 1,
        expression: expression.trim().to_string(),
        clauses,
        action: action.to_string(),
        skill_ref,
        compiled_at: now,
    })
}

fn parse_expression(expression: &str) -> Result<Vec<RuleClause>> {
    let mut clauses = Vec::new();
    for raw in expression.split("&&") {
        let clause = raw.trim();
        if clause.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "expression".to_string(),
                reason: "has an empty clause (a stray `&&`?)".to_string(),
            });
        }
        clauses.push(parse_clause(clause)?);
    }
    Ok(clauses)
}

fn parse_clause(clause: &str) -> Result<RuleClause> {
    // Longest operators first so `>=` is never read as `>`.
    const OPERATORS: [&str; 5] = ["contains", "==", "!=", ">=", "<="];
    let (index, token) = OPERATORS
        .iter()
        .filter_map(|op| clause.find(op).map(|index| (index, *op)))
        .min_by_key(|(index, _)| *index)
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "expression".to_string(),
            reason: format!("clause `{clause}` has no operator (==, !=, >=, <=, contains)"),
        })?;
    let field_token = clause[..index].trim();
    let literal = clause[index + token.len()..].trim();
    let field = RuleField::parse(field_token).ok_or_else(|| MemoryError::InvalidArgument {
        field: "expression".to_string(),
        reason: format!(
            "unknown field `{field_token}`; expected kind, language, summary, content, id or trust"
        ),
    })?;
    let op = RuleOp::parse(token).expect("operator came from the table");
    let value = unquote(literal)?;
    if value.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "expression".to_string(),
            reason: format!("clause `{clause}` has an empty literal"),
        });
    }
    if field.numeric() || matches!(op, RuleOp::Gte | RuleOp::Lte) {
        value
            .parse::<f64>()
            .map_err(|_| MemoryError::InvalidArgument {
                field: "expression".to_string(),
                reason: format!(
                    "clause `{clause}` compares `{value}` numerically, which is not a number"
                ),
            })?;
    }
    Ok(RuleClause { field, op, value })
}

fn unquote(literal: &str) -> Result<String> {
    let trimmed = literal.trim();
    let first = trimmed.chars().next();
    if matches!(first, Some('"') | Some('\'')) {
        let quote = first.expect("checked");
        if trimmed.len() < 2 || !trimmed.ends_with(quote) {
            return Err(MemoryError::InvalidArgument {
                field: "expression".to_string(),
                reason: format!("unterminated quoted literal {trimmed}"),
            });
        }
        return Ok(trimmed[1..trimmed.len() - 1].to_string());
    }
    if trimmed.contains('"') || trimmed.contains('\'') {
        return Err(MemoryError::InvalidArgument {
            field: "expression".to_string(),
            reason: format!("literal {trimmed} mixes quoting and bare text"),
        });
    }
    Ok(trimmed.to_string())
}

/// Whether one clause holds for a subject.
fn clause_holds(clause: &RuleClause, subject: &RuleSubject<'_>) -> bool {
    match clause.field {
        RuleField::Trust => {
            let bound = clause.value.parse::<f64>().unwrap_or(f64::NAN);
            match clause.op {
                RuleOp::Eq => subject.trust == bound,
                RuleOp::Ne => subject.trust != bound,
                RuleOp::Gte => subject.trust >= bound,
                RuleOp::Lte => subject.trust <= bound,
                // A substring match on a number is meaningless; it cannot hold.
                RuleOp::Contains => false,
            }
        }
        field => {
            let actual = match field {
                RuleField::Kind => subject.kind,
                RuleField::Language => subject.language,
                RuleField::Summary => subject.summary,
                RuleField::Content => subject.content,
                RuleField::Id => subject.id,
                RuleField::Trust => unreachable!("handled above"),
            };
            match clause.op {
                RuleOp::Eq => actual == clause.value,
                RuleOp::Ne => actual != clause.value,
                RuleOp::Gte => actual >= clause.value.as_str(),
                RuleOp::Lte => actual <= clause.value.as_str(),
                RuleOp::Contains => actual.to_lowercase().contains(&clause.value.to_lowercase()),
            }
        }
    }
}

/// Whether a rule matches a subject. Every clause must hold.
pub fn rule_matches(rule: &Rule, subject: &RuleSubject<'_>) -> bool {
    rule.clauses
        .iter()
        .all(|clause| clause_holds(clause, subject))
}

/// A one-line rendering of a compiled rule, for a listing surface.
pub fn describe_rule(rule: &Rule) -> String {
    rule.clauses
        .iter()
        .map(|clause| {
            format!(
                "{} {} {}",
                clause.field.as_str(),
                clause.op.as_str(),
                clause.value
            )
        })
        .collect::<Vec<_>>()
        .join(" && ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject<'a>(kind: &'a str, summary: &'a str, trust: f64) -> RuleSubject<'a> {
        RuleSubject {
            kind,
            language: "en",
            summary,
            content: "the deploy key rotates on fridays",
            id: "mem-1",
            trust,
        }
    }

    #[test]
    fn a_two_clause_rule_compiles_and_matches() {
        let rule = compile_rule(
            "rotate",
            "kind == semantic && summary contains rotate",
            "inject",
            None,
            100,
        )
        .expect("compiles");
        assert_eq!(rule.clauses.len(), 2);
        assert!(rule_matches(
            &rule,
            &subject("semantic", "deploy key rotates", 0.5)
        ));
        assert!(!rule_matches(
            &rule,
            &subject("episodic", "deploy key rotates", 0.5)
        ));
        assert!(!rule_matches(
            &rule,
            &subject("semantic", "something else", 0.5)
        ));
    }

    #[test]
    fn a_numeric_threshold_holds_both_ways() {
        let rule = compile_rule("trusted", "trust >= 0.6", "inject", None, 1).expect("compiles");
        assert!(rule_matches(&rule, &subject("semantic", "s", 0.6)));
        assert!(!rule_matches(&rule, &subject("semantic", "s", 0.59)));
    }

    #[test]
    fn quoted_literals_may_contain_spaces() {
        let rule = compile_rule("q", "summary contains \"deploy key\"", "inject", None, 1)
            .expect("compiles");
        assert!(rule_matches(
            &rule,
            &subject("semantic", "the deploy key rotates", 0.5)
        ));
    }

    #[test]
    fn an_unterminated_quote_is_refused() {
        let error =
            compile_rule("q", "summary contains \"deploy", "inject", None, 1).expect_err("bad");
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn an_unknown_field_or_operator_is_refused() {
        assert!(compile_rule("q", "colour == red", "inject", None, 1).is_err());
        assert!(compile_rule("q", "kind ~ semantic", "inject", None, 1).is_err());
        assert!(compile_rule("q", "kind ==", "inject", None, 1).is_err());
        assert!(compile_rule("q", "", "inject", None, 1).is_err());
        assert!(compile_rule("q", "kind == a && ", "inject", None, 1).is_err());
    }

    #[test]
    fn a_numeric_operator_on_a_non_number_is_refused() {
        assert!(compile_rule("q", "trust >= high", "inject", None, 1).is_err());
    }

    #[test]
    fn a_rule_renders_back_to_its_own_grammar() {
        let rule =
            compile_rule("q", "kind == semantic && trust >= 0.5", "inject", None, 1).expect("ok");
        assert_eq!(describe_rule(&rule), "kind == semantic && trust >= 0.5");
    }

    #[test]
    fn a_rule_action_can_reference_a_skill() {
        let rule = compile_rule(
            "needs-notes",
            "kind == episodic",
            "skill:draft-release-notes",
            Some("draft-release-notes"),
            1,
        )
        .expect("compiles");
        assert_eq!(rule.skill_ref.as_deref(), Some("draft-release-notes"));

        // A malformed reference is refused at compile time.
        let bad = compile_rule("bad-ref", "kind == episodic", "skill:x/y", Some("x/y"), 1);
        match bad {
            Err(MemoryError::InvalidArgument { field, .. }) => assert_eq!(field, "skill_ref"),
            other => panic!("expected InvalidArgument(skill_ref), got {other:?}"),
        }
    }

    #[test]
    fn a_skill_digest_changes_only_with_its_body() {
        let first = skill_digest("body");
        assert_eq!(first, skill_digest("body"));
        assert_ne!(first, skill_digest("body "));
        assert_eq!(first.len(), 64);
    }
}
