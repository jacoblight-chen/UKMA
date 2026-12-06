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

use crate::domain::{MemoryError, Result, RuleSearchQuery};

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

// -- rule_search (Phase 12 S12, ADR-111) -----------------------------------

/// Whether one clause holds for a search query (Phase 12 S12, ADR-111).
///
/// Mirrors [`clause_holds`] over a *partial* document: a clause over a
/// field the query does not supply is *undecidable* and cannot hold. A
/// hit requires every clause to hold, so an undecidable clause keeps its
/// rule out of the hits (fail-closed, INV-06). `contains` on `trust`
/// cannot hold, mirroring [`clause_holds`].
fn clause_holds_query(clause: &RuleClause, query: &RuleSearchQuery) -> bool {
    match clause.field {
        RuleField::Trust => match &query.trust {
            Some(trust) => {
                let bound = clause.value.parse::<f64>().unwrap_or(f64::NAN);
                match clause.op {
                    RuleOp::Eq => *trust == bound,
                    RuleOp::Ne => *trust != bound,
                    RuleOp::Gte => *trust >= bound,
                    RuleOp::Lte => *trust <= bound,
                    // A substring match on a number is meaningless; it cannot hold.
                    RuleOp::Contains => false,
                }
            }
            None => false,
        },
        field => {
            let actual = match field {
                RuleField::Kind => &query.kind,
                RuleField::Language => &query.language,
                RuleField::Summary => &query.summary,
                RuleField::Content => &query.content,
                RuleField::Id => &query.id,
                RuleField::Trust => unreachable!("handled above"),
            };
            match actual {
                Some(actual) => {
                    let actual = actual.as_str();
                    match clause.op {
                        RuleOp::Eq => actual == clause.value,
                        RuleOp::Ne => actual != clause.value,
                        RuleOp::Gte => actual >= clause.value.as_str(),
                        RuleOp::Lte => actual <= clause.value.as_str(),
                        RuleOp::Contains => {
                            actual.to_lowercase().contains(&clause.value.to_lowercase())
                        }
                    }
                }
                None => false,
            }
        }
    }
}

/// Whether a compiled rule matches a search query (Phase 12 S12, ADR-111).
/// Every clause must hold; a clause over an unsupplied field is
/// undecidable and cannot hold.
pub fn rule_matches_query(rule: &Rule, query: &RuleSearchQuery) -> bool {
    rule.clauses
        .iter()
        .all(|clause| clause_holds_query(clause, query))
}

/// One indexed condition of `memory.rule_search` (Phase 12 S12, ADR-111).
#[derive(Debug, Clone)]
pub struct RuleSearchIndexEntry {
    /// The rule's rendered conditions (what the fuzzy arm matches against).
    text: String,
    /// The embedding of the rendered conditions, when an embedder is
    /// wired and the embedding succeeds.
    vector: Option<Vec<f32>>,
}

impl RuleSearchIndexEntry {
    /// The rendered conditions.
    pub fn text(&self) -> &str {
        &self.text
    }
    /// The embedding, when one exists.
    pub fn vector(&self) -> Option<&[f32]> {
        self.vector.as_deref()
    }
}

/// The derived condition index of `memory.rule_search` (Phase 12 S12,
/// ADR-111): rule id to the rendered conditions plus their embedding.
/// Derived, never canonical — the canonical rules live in the service
/// state, and the index is rebuilt when it goes stale (the same
/// discipline as the skill find index).
#[derive(Debug, Clone, Default)]
pub struct RuleSearchIndex {
    entries: std::collections::BTreeMap<String, RuleSearchIndexEntry>,
}

impl RuleSearchIndex {
    /// An empty index.
    pub fn new() -> Self {
        Self::default()
    }
    /// Whether no rule is indexed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Whether any indexed condition carries an embedding.
    pub fn has_vectors(&self) -> bool {
        self.entries.values().any(|entry| entry.vector.is_some())
    }
    /// The indexed rule ids, ascending.
    pub fn rule_ids(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }
    /// The entry for one rule id.
    pub fn get(&self, rule_id: &str) -> Option<&RuleSearchIndexEntry> {
        self.entries.get(rule_id)
    }
    /// Replace every entry (a derived index is always rebuilt wholesale).
    pub fn replace_all(&mut self, entries: Vec<(String, RuleSearchIndexEntry)>) {
        self.entries.clear();
        for (rule_id, entry) in entries {
            self.entries.insert(rule_id, entry);
        }
    }
}

/// Build one indexed entry for a rule (Phase 12 S12, ADR-111): the
/// rendered conditions, plus their embedding when a vector was supplied.
pub fn rule_search_index_entry(rule: &Rule, vector: Option<Vec<f32>>) -> RuleSearchIndexEntry {
    RuleSearchIndexEntry {
        text: describe_rule(rule),
        vector,
    }
}

// -- Skill completion (Phase 12 S11, ADR-110) -------------------------------

/// The `SKILL.md` name format (ADR-110).
pub const SKILL_NAME_FORMAT: &str = "^[a-z0-9][a-z0-9-]*$";
/// The size cap of a `SKILL.md` body (ADR-110). A skill document is a
/// short, readable artifact — the cap bounds it without cutting any real
/// skill.
pub const SKILL_MAX_BODY_BYTES: usize = 64 * 1024;

/// Whether a name matches `^[a-z0-9][a-z0-9-]*$` (ADR-110).
pub fn is_valid_skill_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A `SKILL.md` frontmatter parse outcome.
enum Frontmatter {
    /// The document has no opening `---`.
    Missing,
    /// The block is opened but never closed.
    Malformed,
    /// The flat `key: value` fields of the block.
    Ok(std::collections::BTreeMap<String, String>),
}

/// Parse the YAML frontmatter block (the lines between the opening and
/// closing `---`) as a flat `key: value` map. A missing opening `---` is
/// `Missing`; an opened block without a closing `---` is `Malformed`.
fn parse_frontmatter(body: &str) -> Frontmatter {
    let lines: Vec<&str> = body.lines().collect();
    // The block must open with `---` on the first non-empty line.
    let open = match lines.iter().position(|line| !line.trim().is_empty()) {
        Some(index) if lines[index].trim() == "---" => index,
        _ => return Frontmatter::Missing,
    };
    let mut closed = false;
    let mut fields = std::collections::BTreeMap::new();
    for line in lines.iter().skip(open + 1) {
        if line.trim() == "---" {
            closed = true;
            break;
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            if !key.is_empty() && !fields.contains_key(key) {
                fields.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    if !closed {
        return Frontmatter::Malformed;
    }
    Frontmatter::Ok(fields)
}

/// Deterministic schema validation of a `SKILL.md` document (ADR-110).
///
/// Returns a structured violations list; an empty list means the document
/// is valid. A document that fails validation is a **200 + `violations[]`**
/// result, not an error code. Nothing here calls a model.
pub fn validate_skill_markdown(body: &str) -> Vec<crate::domain::SkillViolation> {
    use crate::domain::SkillViolation;
    let mut violations: Vec<SkillViolation> = Vec::new();
    // The size cap.
    if body.len() > SKILL_MAX_BODY_BYTES {
        violations.push(SkillViolation {
            field: "size".to_string(),
            code: "LIMIT".to_string(),
            message: format!(
                "the body is {} bytes, above the cap of {SKILL_MAX_BODY_BYTES} bytes",
                body.len()
            ),
        });
    }
    // The frontmatter block and its required fields.
    match parse_frontmatter(body) {
        Frontmatter::Missing => violations.push(SkillViolation {
            field: "frontmatter".to_string(),
            code: "MISSING".to_string(),
            message: "the document has no YAML frontmatter block".to_string(),
        }),
        Frontmatter::Malformed => violations.push(SkillViolation {
            field: "frontmatter".to_string(),
            code: "MALFORMED".to_string(),
            message: "the frontmatter block is not terminated by a closing `---` line".to_string(),
        }),
        Frontmatter::Ok(fields) => {
            // `name`: required, non-empty, and the format.
            let name = fields.get("name").map(|value| value.trim());
            match name {
                None | Some("") => violations.push(SkillViolation {
                    field: "name".to_string(),
                    code: "MISSING".to_string(),
                    message: "the frontmatter has no non-empty `name`".to_string(),
                }),
                Some(name) if !is_valid_skill_name(name) => violations.push(SkillViolation {
                    field: "name".to_string(),
                    code: "FORMAT".to_string(),
                    message: format!("the name must match {SKILL_NAME_FORMAT}"),
                }),
                Some(_) => {}
            }
            // `description`: required, non-empty.
            match fields.get("description").map(|value| value.trim()) {
                None => violations.push(SkillViolation {
                    field: "description".to_string(),
                    code: "MISSING".to_string(),
                    message: "the frontmatter has no `description`".to_string(),
                }),
                Some("") => violations.push(SkillViolation {
                    field: "description".to_string(),
                    code: "MISSING".to_string(),
                    message: "the frontmatter `description` must be non-empty".to_string(),
                }),
                Some(_) => {}
            }
        }
    }
    violations
}

/// The cosine similarity of two same-length vectors, in `[-1, 1]`; `0.0`
/// when the dimensions differ or the vectors are degenerate.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut norm_a, mut norm_b) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b.iter()) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denominator = (norm_a * norm_b).sqrt();
    if denominator == 0.0 {
        0.0
    } else {
        dot / denominator
    }
}

/// One indexed skill for `memory.skill_find` (ADR-110).
#[derive(Debug, Clone)]
pub struct SkillFindIndexEntry {
    /// The `name + description` search text.
    text: String,
    /// The tokenized text (the lexical arm).
    tokens: Vec<String>,
    /// The text's embedding (the semantic arm), when the profile is wired.
    vector: Option<Vec<f32>>,
}

impl SkillFindIndexEntry {
    pub fn new(text: String, tokens: Vec<String>, vector: Option<Vec<f32>>) -> Self {
        Self {
            text,
            tokens,
            vector,
        }
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn tokens(&self) -> &[String] {
        &self.tokens
    }
    pub fn vector(&self) -> Option<&[f32]> {
        self.vector.as_deref()
    }
}

/// The derived projection `memory.skill_find` ranks over (ADR-110).
///
/// For each live skill it stores the `name + description` text, its tokenized
/// form (the lexical arm) and — when the embedding profile is wired — the
/// text's embedding (the semantic arm). The corpus is embedded in one batch
/// at index time, never per query. A derived projection, like the memory
/// search index: never persisted as canonical data.
#[derive(Debug, Clone, Default)]
pub struct SkillFindIndex {
    entries: std::collections::BTreeMap<String, SkillFindIndexEntry>,
}

impl SkillFindIndex {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Whether the corpus is embedded (the semantic arm can run).
    pub fn has_vectors(&self) -> bool {
        self.entries.values().any(|entry| entry.vector.is_some())
    }
    pub fn names(&self) -> Vec<&String> {
        self.entries.keys().collect()
    }
    pub fn get(&self, name: &str) -> Option<&SkillFindIndexEntry> {
        self.entries.get(name)
    }
    pub fn replace_all(
        &mut self,
        entries: std::collections::BTreeMap<String, SkillFindIndexEntry>,
    ) {
        self.entries = entries;
    }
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

    // -- rule_search (Phase 12 S12, ADR-111, T1: the full enumeration) ----

    fn search_query(
        kind: Option<&str>,
        language: Option<&str>,
        summary: Option<&str>,
        content: Option<&str>,
        id: Option<&str>,
        trust: Option<f64>,
    ) -> RuleSearchQuery {
        RuleSearchQuery {
            kind: kind.map(str::to_string),
            language: language.map(str::to_string),
            summary: summary.map(str::to_string),
            content: content.map(str::to_string),
            id: id.map(str::to_string),
            trust,
            text: None,
        }
    }

    #[test]
    fn the_rule_search_evaluator_is_total_over_fields_and_operators() {
        // The full enumeration (T1): every field × every operator, pinned
        // on both the holding and the non-holding query. A single-clause
        // rule per arm, so `rule_matches_query` reduces to the one
        // clause under test.
        let compile = |expression: &str| -> Rule {
            compile_rule("eval", expression, "act", None, 1_000).expect("the clause compiles")
        };
        let cases: [(&str, &RuleSearchQuery, bool); 60] = [
            // kind (string field): all five operators, holds and misses.
            (
                "kind == doc",
                &search_query(Some("doc"), None, None, None, None, None),
                true,
            ),
            (
                "kind == doc",
                &search_query(Some("x"), None, None, None, None, None),
                false,
            ),
            (
                "kind != doc",
                &search_query(Some("x"), None, None, None, None, None),
                true,
            ),
            (
                "kind != doc",
                &search_query(Some("doc"), None, None, None, None, None),
                false,
            ),
            (
                "kind >= 5",
                &search_query(Some("doc"), None, None, None, None, None),
                true,
            ),
            (
                "kind >= 5",
                &search_query(Some("1"), None, None, None, None, None),
                false,
            ),
            (
                "kind <= 5",
                &search_query(Some("1"), None, None, None, None, None),
                true,
            ),
            (
                "kind <= 5",
                &search_query(Some("doc"), None, None, None, None, None),
                false,
            ),
            (
                "kind contains oc",
                &search_query(Some("XDOC"), None, None, None, None, None),
                true,
            ),
            (
                "kind contains oc",
                &search_query(Some("xyz"), None, None, None, None, None),
                false,
            ),
            // language.
            (
                "language == en",
                &search_query(None, Some("en"), None, None, None, None),
                true,
            ),
            (
                "language == en",
                &search_query(None, Some("zh"), None, None, None, None),
                false,
            ),
            (
                "language != en",
                &search_query(None, Some("zh"), None, None, None, None),
                true,
            ),
            (
                "language != en",
                &search_query(None, Some("en"), None, None, None, None),
                false,
            ),
            (
                "language >= 5",
                &search_query(None, Some("zz"), None, None, None, None),
                true,
            ),
            (
                "language >= 5",
                &search_query(None, Some("1"), None, None, None, None),
                false,
            ),
            (
                "language <= 5",
                &search_query(None, Some("1"), None, None, None, None),
                true,
            ),
            (
                "language <= 5",
                &search_query(None, Some("zz"), None, None, None, None),
                false,
            ),
            (
                "language contains n",
                &search_query(None, Some("EN"), None, None, None, None),
                true,
            ),
            (
                "language contains n",
                &search_query(None, Some("zh"), None, None, None, None),
                false,
            ),
            // summary (same shape as kind).
            (
                "summary == hello",
                &search_query(None, None, Some("hello"), None, None, None),
                true,
            ),
            (
                "summary == hello",
                &search_query(None, None, Some("bye"), None, None, None),
                false,
            ),
            (
                "summary != hello",
                &search_query(None, None, Some("bye"), None, None, None),
                true,
            ),
            (
                "summary != hello",
                &search_query(None, None, Some("hello"), None, None, None),
                false,
            ),
            (
                "summary >= 5",
                &search_query(None, None, Some("zz"), None, None, None),
                true,
            ),
            (
                "summary >= 5",
                &search_query(None, None, Some("1"), None, None, None),
                false,
            ),
            (
                "summary <= 5",
                &search_query(None, None, Some("1"), None, None, None),
                true,
            ),
            (
                "summary <= 5",
                &search_query(None, None, Some("zz"), None, None, None),
                false,
            ),
            (
                "summary contains ll",
                &search_query(None, None, Some("HHello"), None, None, None),
                true,
            ),
            (
                "summary contains ll",
                &search_query(None, None, Some("bye"), None, None, None),
                false,
            ),
            // content.
            (
                "content == body",
                &search_query(None, None, None, Some("body"), None, None),
                true,
            ),
            (
                "content == body",
                &search_query(None, None, None, Some("head"), None, None),
                false,
            ),
            (
                "content != body",
                &search_query(None, None, None, Some("head"), None, None),
                true,
            ),
            (
                "content != body",
                &search_query(None, None, None, Some("body"), None, None),
                false,
            ),
            (
                "content >= 5",
                &search_query(None, None, None, Some("zz"), None, None),
                true,
            ),
            (
                "content >= 5",
                &search_query(None, None, None, Some("1"), None, None),
                false,
            ),
            (
                "content <= 5",
                &search_query(None, None, None, Some("1"), None, None),
                true,
            ),
            (
                "content <= 5",
                &search_query(None, None, None, Some("zz"), None, None),
                false,
            ),
            (
                "content contains dy",
                &search_query(None, None, None, Some("bODY"), None, None),
                true,
            ),
            (
                "content contains dy",
                &search_query(None, None, None, Some("head"), None, None),
                false,
            ),
            // id.
            (
                "id == rec-1",
                &search_query(None, None, None, None, Some("rec-1"), None),
                true,
            ),
            (
                "id == rec-1",
                &search_query(None, None, None, None, Some("rec-2"), None),
                false,
            ),
            (
                "id != rec-1",
                &search_query(None, None, None, None, Some("rec-2"), None),
                true,
            ),
            (
                "id != rec-1",
                &search_query(None, None, None, None, Some("rec-1"), None),
                false,
            ),
            (
                "id >= 9",
                &search_query(None, None, None, None, Some("rec-1"), None),
                true,
            ),
            (
                "id >= 9",
                &search_query(None, None, None, None, Some("0"), None),
                false,
            ),
            (
                "id <= 9",
                &search_query(None, None, None, None, Some("0"), None),
                true,
            ),
            (
                "id <= 9",
                &search_query(None, None, None, None, Some("rec-1"), None),
                false,
            ),
            (
                "id contains rec",
                &search_query(None, None, None, None, Some("REC-1"), None),
                true,
            ),
            (
                "id contains rec",
                &search_query(None, None, None, None, Some("xyz"), None),
                false,
            ),
            // trust (numeric field): all five operators, holds and misses.
            (
                "trust == 0.5",
                &search_query(None, None, None, None, None, Some(0.5)),
                true,
            ),
            (
                "trust == 0.5",
                &search_query(None, None, None, None, None, Some(0.9)),
                false,
            ),
            (
                "trust != 0.5",
                &search_query(None, None, None, None, None, Some(0.9)),
                true,
            ),
            (
                "trust != 0.5",
                &search_query(None, None, None, None, None, Some(0.5)),
                false,
            ),
            (
                "trust >= 0.5",
                &search_query(None, None, None, None, None, Some(0.75)),
                true,
            ),
            (
                "trust >= 0.5",
                &search_query(None, None, None, None, None, Some(0.25)),
                false,
            ),
            (
                "trust <= 0.5",
                &search_query(None, None, None, None, None, Some(0.25)),
                true,
            ),
            (
                "trust <= 0.5",
                &search_query(None, None, None, None, None, Some(0.75)),
                false,
            ),
            // `contains` on a number cannot hold, for any supplied value.
            (
                "trust contains 5",
                &search_query(None, None, None, None, None, Some(0.5)),
                false,
            ),
            (
                "trust contains 5",
                &search_query(None, None, None, None, None, Some(0.9)),
                false,
            ),
        ];
        for (expression, query, expected) in cases {
            let rule = compile(expression);
            assert_eq!(
                rule_matches_query(&rule, query),
                expected,
                "the evaluator is off on `{expression}` against {query:?}"
            );
        }
    }

    #[test]
    fn an_undecidable_clause_keeps_its_rule_out_of_the_hits() {
        // A clause over a field the query does not supply cannot hold, for
        // every operator (the fail-closed half of the enumeration).
        let rule = compile_rule(
            "partial",
            "kind == doc && language != zh && summary >= 1 && content >= 1 && id contains x && trust >= 0.1",
            "act",
            None,
            1_000,
        )
        .expect("compiles");
        let empty = search_query(None, None, None, None, None, None);
        for clause in &rule.clauses {
            assert!(
                !clause_holds_query(clause, &empty),
                "a clause over an unsupplied field cannot hold ({} {} {})",
                clause.field.as_str(),
                clause.op.as_str(),
                clause.value
            );
        }
        assert!(!rule_matches_query(&rule, &empty));

        // A full match is a hit; one undecidable clause among holding ones
        // is not (the `language` field is unsupplied in the query).
        let hit = search_query(
            Some("doc"),
            Some("en"),
            Some("c"),
            Some("a"),
            Some("xy"),
            Some(0.75),
        );
        assert!(rule_matches_query(&rule, &hit));
        let partial = search_query(
            Some("doc"),
            None,
            Some("c"),
            Some("a"),
            Some("xy"),
            Some(0.75),
        );
        assert!(!rule_matches_query(&rule, &partial));
    }
}
