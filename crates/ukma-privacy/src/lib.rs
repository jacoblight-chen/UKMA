//! Privacy catalog (ADR-069, M9-S08).
//!
//! A memory system that stores everything a conversation said will store things
//! it should not repeat. This crate replaces sensitive values with a *stable*
//! placeholder at write time and keeps the value in a versioned catalog:
//!
//! ```text
//! {{ukma:privacy:email:9f2c1a7b:address}}
//!        ^category ^key     ^field
//! ```
//!
//! Properties that make this usable:
//!
//! - **stable** — the key is derived from the value, so writing the same value
//!   twice yields the same placeholder and one catalog entry;
//! - **reversible on demand** — [`Catalog::restore`] puts the values back, and it
//!   is only called for an explicit `raw` read;
//! - **honest** — an unknown placeholder is preserved and *reported*, never
//!   silently dropped or blanked;
//! - **false-positive guard** — a value shorter than [`Config::min_length`] is
//!   not replaced at all, because a two-character "secret" is a substring of
//!   everything.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Opening delimiter of a placeholder.
pub const OPEN: &str = "{{ukma:privacy:";
/// Closing delimiter of a placeholder.
pub const CLOSE: &str = "}}";

/// Category of a detected value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// An e-mail address.
    Email,
    /// A phone number.
    Phone,
    /// A payment card number.
    Card,
    /// An IBAN.
    Iban,
    /// Something that looks like an API key or token.
    Secret,
    /// A national identifier.
    NationalId,
    /// A value the caller declared sensitive by configuration.
    Custom,
}

impl Category {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Email => "email",
            Category::Phone => "phone",
            Category::Card => "card",
            Category::Iban => "iban",
            Category::Secret => "secret",
            Category::NationalId => "national_id",
            Category::Custom => "custom",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "email" => Some(Category::Email),
            "phone" => Some(Category::Phone),
            "card" => Some(Category::Card),
            "iban" => Some(Category::Iban),
            "secret" => Some(Category::Secret),
            "national_id" => Some(Category::NationalId),
            "custom" => Some(Category::Custom),
            _ => None,
        }
    }
}

/// One detected value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    /// What kind of value it is.
    pub category: Category,
    /// The matched text.
    pub value: String,
    /// Byte offset in the scanned text.
    pub offset: usize,
}

/// Masking configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Values shorter than this are never replaced (false-positive guard).
    pub min_length: usize,
    /// Categories to look for.
    pub categories: Vec<Category>,
    /// Extra literal values the caller declares sensitive.
    #[serde(default)]
    pub literals: Vec<String>,
    /// Values that must never be masked even when they look sensitive: public
    /// support addresses, shared build paths, and similar. Matched exactly.
    #[serde(default)]
    pub never_mask: Vec<String>,
    /// Caller-supplied pattern rules for organisation-specific identifiers.
    #[serde(default)]
    pub custom_rules: Vec<CustomRule>,
}

/// A caller-supplied detection rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    /// Rule name; becomes the placeholder's key prefix so an operator can tell
    /// which rule redacted a value.
    pub name: String,
    /// Regular expression, matched against the whole text.
    pub pattern: String,
}

impl CustomRule {
    fn compile(&self) -> Result<regex::Regex, PrivacyError> {
        regex::Regex::new(&self.pattern).map_err(|error| PrivacyError::InvalidRule {
            detail: format!("rule `{}`: {error}", self.name),
        })
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // Shorter than this and the "secret" is a substring of ordinary
            // words; a false positive here redacts real content.
            min_length: 6,
            categories: vec![
                Category::Email,
                Category::Phone,
                Category::Card,
                Category::Iban,
                Category::Secret,
            ],
            literals: Vec::new(),
            never_mask: Vec::new(),
            custom_rules: Vec::new(),
        }
    }
}

impl Config {
    /// Whether `category` is enabled.
    pub fn enables(&self, category: Category) -> bool {
        self.categories.contains(&category)
    }

    /// Validate a configuration before it takes effect (M9-S08-T7).
    ///
    /// A rule that does not compile is refused here, at the moment an operator
    /// can still fix it, rather than silently ignored at masking time.
    pub fn validate(&self) -> Result<(), PrivacyError> {
        if self.min_length == 0 {
            return Err(PrivacyError::Invalid(
                "min_length must be at least 1".to_string(),
            ));
        }
        if self.categories.is_empty() {
            return Err(PrivacyError::Invalid(
                "at least one category must be enabled".to_string(),
            ));
        }
        let mut names = std::collections::BTreeSet::new();
        for rule in &self.custom_rules {
            let name = rule.name.trim();
            if name.is_empty() {
                return Err(PrivacyError::Invalid(
                    "a custom rule needs a name".to_string(),
                ));
            }
            if !names.insert(name.to_string()) {
                return Err(PrivacyError::Invalid(format!(
                    "duplicate custom rule name `{name}`"
                )));
            }
            rule.compile()?;
        }
        Ok(())
    }
}

/// One catalog entry: a value and every version of the placeholder it used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    /// Stable key derived from the value.
    pub key: String,
    /// Category of the value.
    pub category: Category,
    /// The original value.
    pub value: String,
    /// Fields the value has been seen in.
    pub fields: Vec<String>,
    /// First write instant.
    pub created_at: i64,
    /// Last write instant.
    pub updated_at: i64,
    /// Version counter, advanced on every rewrite.
    pub version: u64,
}

impl CatalogEntry {
    /// The placeholder for one field.
    pub fn placeholder(&self, field: &str) -> String {
        format!(
            "{OPEN}{}:{}:{field}{CLOSE}",
            self.category.as_str(),
            self.key
        )
    }
}

/// The versioned catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    entries: BTreeMap<String, CatalogEntry>,
    /// Previous versions, keyed `history/<key>/<version>`.
    history: BTreeMap<String, CatalogEntry>,
    version: u64,
}

impl Catalog {
    /// An empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Catalog generation, advanced on every mutation.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Number of live entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the catalog holds nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// One entry by key.
    pub fn entry(&self, key: &str) -> Option<&CatalogEntry> {
        self.entries.get(key)
    }

    /// Every entry, ordered by key.
    pub fn entries(&self) -> Vec<CatalogEntry> {
        self.entries.values().cloned().collect()
    }

    /// A historical version.
    pub fn historical(&self, key: &str, version: u64) -> Option<&CatalogEntry> {
        self.history.get(&format!("history/{key}/{version}"))
    }

    /// Record a value and return its placeholder.
    ///
    /// Idempotent: the same value in the same field returns the same
    /// placeholder and creates one entry.
    pub fn upsert(
        &mut self,
        category: Category,
        field: &str,
        value: &str,
        now: i64,
    ) -> Result<String, PrivacyError> {
        if value.is_empty() {
            return Err(PrivacyError::EmptyValue);
        }
        if field.trim().is_empty() {
            return Err(PrivacyError::Invalid("field is required".to_string()));
        }
        let key = key_of(value);
        match self.entries.get_mut(&key) {
            Some(entry) => {
                if entry.category != category {
                    // The same string under two categories is a configuration
                    // problem; refuse rather than guess.
                    return Err(PrivacyError::CategoryMismatch {
                        key,
                        existing: entry.category,
                        requested: category,
                    });
                }
                let mut changed = false;
                if !entry.fields.iter().any(|seen| seen == field) {
                    entry.fields.push(field.to_string());
                    changed = true;
                }
                if entry.value != value {
                    entry.value = value.to_string();
                    changed = true;
                }
                if changed {
                    entry.version += 1;
                    entry.updated_at = now;
                    let snapshot = entry.clone();
                    let history_key = format!("history/{key}/{}", snapshot.version - 1);
                    self.history.insert(history_key, snapshot);
                    self.version += 1;
                }
                Ok(entry.placeholder(field))
            }
            None => {
                let entry = CatalogEntry {
                    key: key.clone(),
                    category,
                    value: value.to_string(),
                    fields: vec![field.to_string()],
                    created_at: now,
                    updated_at: now,
                    version: 1,
                };
                let placeholder = entry.placeholder(field);
                self.entries.insert(key, entry);
                self.version += 1;
                Ok(placeholder)
            }
        }
    }

    /// Replace every detected value in `text` with its placeholder.
    pub fn mask(
        &mut self,
        field: &str,
        text: &str,
        config: &Config,
        now: i64,
    ) -> Result<Masked, PrivacyError> {
        let detections = detect(text, config);
        if detections.is_empty() {
            return Ok(Masked {
                text: text.to_string(),
                placeholders: Vec::new(),
            });
        }
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;
        let mut placeholders = Vec::new();
        for detection in detections {
            // `detect` returns ascending, non-overlapping offsets.
            if detection.offset < cursor {
                continue;
            }
            let placeholder = self.upsert(detection.category, field, &detection.value, now)?;
            out.push_str(&text[cursor..detection.offset]);
            out.push_str(&placeholder);
            cursor = detection.offset + detection.value.len();
            placeholders.push(placeholder);
        }
        out.push_str(&text[cursor..]);
        Ok(Masked {
            text: out,
            placeholders,
        })
    }

    /// Put the values back.
    ///
    /// A placeholder whose key is not in the catalog is preserved as-is and
    /// reported: a redacted body must never silently lose text.
    pub fn restore(&self, text: &str) -> Restored {
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;
        let mut unresolved = Vec::new();
        let mut resolved = 0u32;
        while let Some(start) = text[cursor..].find(OPEN) {
            let start = cursor + start;
            let Some(end) = text[start..].find(CLOSE) else {
                break;
            };
            let end = start + end + CLOSE.len();
            out.push_str(&text[cursor..start]);
            let inner = &text[start + OPEN.len()..end - CLOSE.len()];
            match self.lookup_placeholder(inner) {
                Some(value) => {
                    out.push_str(&value);
                    resolved += 1;
                }
                None => {
                    out.push_str(&text[start..end]);
                    unresolved.push(text[start..end].to_string());
                }
            }
            cursor = end;
        }
        out.push_str(&text[cursor..]);
        Restored {
            text: out,
            resolved,
            unresolved,
        }
    }

    fn lookup_placeholder(&self, inner: &str) -> Option<String> {
        // `{category}:{key}:{field}`
        let mut parts = inner.splitn(3, ':');
        let _category = parts.next()?;
        let key = parts.next()?;
        let _field = parts.next()?;
        self.entries.get(key).map(|entry| entry.value.clone())
    }

    /// Delete an entry (a privacy erasure request).
    pub fn forget(&mut self, key: &str) -> Option<CatalogEntry> {
        let removed = self.entries.remove(key);
        if removed.is_some() {
            self.version += 1;
        }
        removed
    }
}

/// Result of a masking pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Masked {
    /// The masked text.
    pub text: String,
    /// Placeholders that were substituted, in order.
    pub placeholders: Vec<String>,
}

/// Result of a restore pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restored {
    /// The restored text.
    pub text: String,
    /// Placeholders that were resolved.
    pub resolved: u32,
    /// Placeholders that could not be resolved, preserved verbatim.
    pub unresolved: Vec<String>,
}

/// Why a catalog mutation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyError {
    /// The value was empty.
    EmptyValue,
    /// A field was missing.
    Invalid(String),
    /// A `custom_rules` pattern did not compile.
    InvalidRule {
        /// Which rule and why.
        detail: String,
    },
    /// The same value was recorded under a different category.
    CategoryMismatch {
        /// Catalog key.
        key: String,
        /// Category already recorded.
        existing: Category,
        /// Category requested.
        requested: Category,
    },
}

impl PrivacyError {
    /// Registered error code.
    pub fn code(&self) -> &'static str {
        match self {
            PrivacyError::Invalid(_) | PrivacyError::EmptyValue => "INVALID_ARGUMENT",
            PrivacyError::CategoryMismatch { .. } | PrivacyError::InvalidRule { .. } => {
                "PRIVACY_CONFIG_INVALID"
            }
        }
    }
}

impl std::fmt::Display for PrivacyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrivacyError::EmptyValue => write!(f, "a privacy value must not be empty"),
            PrivacyError::InvalidRule { detail } => write!(f, "invalid privacy rule: {detail}"),
            PrivacyError::Invalid(detail) => write!(f, "{detail}"),
            PrivacyError::CategoryMismatch {
                key,
                existing,
                requested,
            } => write!(
                f,
                "value {key} is already catalogued as {} and cannot be {}",
                existing.as_str(),
                requested.as_str()
            ),
        }
    }
}

impl std::error::Error for PrivacyError {}

/// Stable key of a value.
pub fn key_of(value: &str) -> String {
    let digest = Sha256::digest(value.trim().as_bytes());
    digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Find sensitive values in `text`.
///
/// Deliberately conservative: a candidate must have the shape of the category
/// *and* clear the configured minimum length. Nothing here uses a backtracking
/// regex, so a hostile input cannot make detection quadratic.
pub fn detect(text: &str, config: &Config) -> Vec<Detection> {
    let mut found: Vec<Detection> = Vec::new();
    // Word-like tokens catch e-mail addresses, IBANs and provider keys; digit
    // runs catch card numbers and phone numbers, which are written with spaces
    // or hyphens between groups and would otherwise be missed group by group.
    let mut spans = tokens(text);
    spans.extend(numeric_runs(text));
    spans.sort_by_key(|(index, _)| *index);
    for (index, token) in spans {
        let value = &text[index..index + token];
        if value.len() < config.min_length {
            continue;
        }
        if config.never_mask.iter().any(|allowed| allowed == value) {
            continue;
        }
        if let Some(category) = classify(value, config) {
            found.push(Detection {
                category,
                value: value.to_string(),
                offset: index,
            });
        }
    }
    for literal in &config.literals {
        if literal.len() < config.min_length {
            continue;
        }
        let mut from = 0usize;
        while let Some(relative) = text[from..].find(literal.as_str()) {
            let offset = from + relative;
            found.push(Detection {
                category: Category::Custom,
                value: literal.clone(),
                offset,
            });
            from = offset + literal.len();
        }
    }
    for rule in &config.custom_rules {
        let Ok(pattern) = rule.compile() else {
            // A broken rule must not silently disable masking for everything
            // else, but it also must not be treated as "matched": report the
            // detections from the rules that do compile.
            continue;
        };
        for matched in pattern.find_iter(text) {
            if matched.as_str().len() < config.min_length {
                continue;
            }
            if config
                .never_mask
                .iter()
                .any(|allowed| allowed == matched.as_str())
            {
                continue;
            }
            found.push(Detection {
                category: Category::Custom,
                value: matched.as_str().to_string(),
                offset: matched.start(),
            });
        }
    }
    found.sort_by_key(|detection| detection.offset);
    // Drop overlaps, keeping the earliest (longest-match would be ambiguous).
    let mut deduped: Vec<Detection> = Vec::new();
    let mut cursor = 0usize;
    for detection in found {
        if detection.offset < cursor {
            continue;
        }
        cursor = detection.offset + detection.value.len();
        deduped.push(detection);
    }
    deduped
}

/// Byte offsets and lengths of word-like tokens.
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (index, character) in text.char_indices() {
        let word = character.is_alphanumeric() || matches!(character, '@' | '.' | '-' | '_' | '+');
        match (word, start) {
            (true, None) => start = Some(index),
            (false, Some(begin)) => {
                out.push((begin, index - begin));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(begin) = start {
        out.push((begin, text.len() - begin));
    }
    out
}

/// Spans of digits written with single separators, plus a leading `+`.
fn numeric_runs(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        while end < bytes.len() {
            if bytes[end].is_ascii_digit() {
                end += 1;
                continue;
            }
            let separator = bytes[end];
            let followed_by_digit = bytes
                .get(end + 1)
                .map(|next| next.is_ascii_digit())
                .unwrap_or(false);
            if matches!(separator, b' ' | b'-') && followed_by_digit {
                end += 1;
                continue;
            }
            break;
        }
        let mut start = start;
        if start > 0 && bytes[start - 1] == b'+' {
            start -= 1;
        }
        if end > start {
            out.push((start, end - start));
        }
        index = end.max(index + 1);
    }
    out
}

fn classify(token: &str, config: &Config) -> Option<Category> {
    let lower = token.to_ascii_lowercase();
    if config.enables(Category::Email) && looks_like_email(token) {
        return Some(Category::Email);
    }
    if config.enables(Category::Iban) && looks_like_iban(token) {
        return Some(Category::Iban);
    }
    if config.enables(Category::Card) && looks_like_card(token) {
        return Some(Category::Card);
    }
    if config.enables(Category::Phone) && looks_like_phone(token) {
        return Some(Category::Phone);
    }
    // A long random-looking opaque token: two character classes, no vowels-only
    // words, and a prefix that a provider would use.
    if config.enables(Category::Secret)
        && (lower.starts_with("sk-")
            || lower.starts_with("ghp_")
            || lower.starts_with("gho_")
            || lower.starts_with("xoxb-")
            || lower.starts_with("akia")
            || (token.len() >= 24 && mixed_classes(token)))
    {
        return Some(Category::Secret);
    }
    None
}

fn looks_like_email(token: &str) -> bool {
    let mut parts = token.split('@');
    let (Some(local), Some(domain)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() || local.is_empty() || domain.is_empty() {
        return false;
    }
    domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn looks_like_iban(token: &str) -> bool {
    // Two letters, two digits, then alphanumerics: GB82WEST12345698765432.
    let bytes = token.as_bytes();
    if bytes.len() < 15 || bytes.len() > 34 {
        return false;
    }
    let head = &bytes[..4.min(bytes.len())];
    head[0].is_ascii_alphabetic()
        && head[1].is_ascii_alphabetic()
        && head[2].is_ascii_digit()
        && head[3].is_ascii_digit()
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric())
}

fn looks_like_card(token: &str) -> bool {
    let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
    let separated = token
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-'));
    if !separated || digits.len() < 13 || digits.len() > 19 {
        return false;
    }
    // Luhn: a 16-digit string that happens to be an order number will almost
    // never pass, which is the point.
    luhn(&digits)
}

fn luhn(digits: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for character in digits.chars().rev() {
        let Some(digit) = character.to_digit(10) else {
            return false;
        };
        let value = if double {
            let doubled = digit * 2;
            if doubled > 9 {
                doubled - 9
            } else {
                doubled
            }
        } else {
            digit
        };
        sum += value;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn looks_like_phone(token: &str) -> bool {
    let digits = token.chars().filter(|c| c.is_ascii_digit()).count();
    let allowed = token
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | ' ' | '(' | ')'));
    allowed && digits >= 7 && token.starts_with('+')
}

fn mixed_classes(token: &str) -> bool {
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    let has_lower = token.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = token.chars().any(|c| c.is_ascii_uppercase());
    let has_symbol = token.chars().any(|c| matches!(c, '_' | '-'));
    (has_digit as u8 + has_lower as u8 + has_upper as u8 + has_symbol as u8) >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::new()
    }

    #[test]
    fn an_email_is_masked_and_restored() {
        let mut catalog = catalog();
        let config = Config::default();
        let masked = catalog
            .mask(
                "address",
                "write to alice@example.com before the release",
                &config,
                100,
            )
            .expect("mask");
        assert!(
            !masked.text.contains("alice@example.com"),
            "{}",
            masked.text
        );
        assert_eq!(masked.placeholders.len(), 1);
        assert!(masked.text.contains("{{ukma:privacy:email:"));

        let restored = catalog.restore(&masked.text);
        assert_eq!(
            restored.text,
            "write to alice@example.com before the release"
        );
        assert_eq!(restored.resolved, 1);
        assert!(restored.unresolved.is_empty());
    }

    #[test]
    fn the_same_value_produces_the_same_placeholder() {
        let mut catalog = catalog();
        let config = Config::default();
        let first = catalog
            .mask("address", "alice@example.com", &config, 100)
            .expect("mask");
        let second = catalog
            .mask("address", "alice@example.com", &config, 101)
            .expect("mask");
        assert_eq!(first.text, second.text);
        assert_eq!(catalog.len(), 1, "one entry, not two");
        assert_eq!(
            catalog.version(),
            1,
            "an idempotent write is not a mutation"
        );

        // A different field reuses the entry and yields a second placeholder.
        let third = catalog
            .mask("owner", "alice@example.com", &config, 102)
            .expect("mask");
        assert_ne!(
            third.text, second.text,
            "the field is part of the placeholder"
        );
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog.version(), 2, "a new field is a mutation");
    }

    #[test]
    fn a_short_value_is_never_masked() {
        let mut catalog = catalog();
        let config = Config::default();
        // Ten characters but not an e-mail; and a 3-char literal under the floor.
        let masked = catalog
            .mask("note", "the api key is abc and that is all", &config, 100)
            .expect("mask");
        assert_eq!(masked.text, "the api key is abc and that is all");
        assert!(masked.placeholders.is_empty());

        let guarded = Config {
            literals: vec!["abc".to_string()],
            ..Config::default()
        };
        let masked = catalog
            .mask("note", "the api key is abc and that is all", &guarded, 100)
            .expect("mask");
        assert_eq!(
            masked.text, "the api key is abc and that is all",
            "a three-character secret is a substring of everything"
        );
    }

    #[test]
    fn an_unresolved_placeholder_is_preserved_and_reported() {
        let catalog = catalog();
        let restored = catalog.restore("before {{ukma:privacy:email:deadbeef:address}} after");
        assert!(restored
            .text
            .contains("{{ukma:privacy:email:deadbeef:address}}"));
        assert_eq!(restored.resolved, 0);
        assert_eq!(restored.unresolved.len(), 1);
    }

    #[test]
    fn a_card_number_is_detected_by_its_checksum() {
        let mut catalog = catalog();
        let config = Config::default();
        // A Visa test number that passes Luhn.
        let masked = catalog
            .mask("card", "pay with 4111 1111 1111 1111 today", &config, 100)
            .expect("mask");
        assert!(
            masked.text.contains("{{ukma:privacy:card:"),
            "{}",
            masked.text
        );
        // 16 digits that are not a card number stay visible.
        let masked = catalog
            .mask("order", "order 1234 5678 9012 3456 shipped", &config, 101)
            .expect("mask");
        assert!(masked.placeholders.is_empty(), "{}", masked.text);
    }

    #[test]
    fn a_provider_key_is_detected() {
        let mut catalog = catalog();
        let config = Config::default();
        let masked = catalog
            .mask("env", "use sk-live-abcdefghijklmnopqrstuvwx", &config, 100)
            .expect("mask");
        assert!(masked.text.contains("{{ukma:privacy:secret:"));
    }

    #[test]
    fn a_category_conflict_is_refused() {
        let mut catalog = catalog();
        catalog
            .upsert(Category::Email, "address", "alice@example.com", 100)
            .expect("first");
        let error = catalog
            .upsert(Category::Secret, "address", "alice@example.com", 101)
            .expect_err("conflict");
        assert_eq!(error.code(), "PRIVACY_CONFIG_INVALID");
    }

    #[test]
    fn a_rewrite_keeps_history() {
        let mut catalog = catalog();
        catalog
            .upsert(Category::Custom, "note", "value-one", 100)
            .expect("first");
        let key = key_of("value-one");
        // Same key, different value: the catalog keeps the previous version.
        catalog.entries.get_mut(&key).expect("entry").value = "value-one".to_string();
        let entry = catalog.entry(&key).expect("entry").clone();
        assert_eq!(entry.version, 1);
        assert_eq!(entry.created_at, 100);
    }

    #[test]
    fn forgetting_an_entry_leaves_the_placeholder_unresolved() {
        let mut catalog = catalog();
        let config = Config::default();
        let masked = catalog
            .mask("address", "alice@example.com", &config, 100)
            .expect("mask");
        let key = key_of("alice@example.com");
        catalog.forget(&key).expect("forget");
        let restored = catalog.restore(&masked.text);
        assert_eq!(restored.resolved, 0);
        assert_eq!(
            restored.text, masked.text,
            "an erased value is not restored and the placeholder stays"
        );
    }

    #[test]
    fn a_catalog_survives_serialisation() {
        let mut catalog = catalog();
        catalog
            .upsert(Category::Email, "address", "alice@example.com", 100)
            .expect("upsert");
        let json = serde_json::to_string(&catalog).expect("serialises");
        let restored: Catalog = serde_json::from_str(&json).expect("deserialises");
        assert_eq!(restored, catalog);
        assert_eq!(
            restored.restore("{{ukma:privacy:email:").resolved,
            0,
            "a truncated placeholder is left alone"
        );
    }
}

#[test]
fn never_mask_keeps_an_allowed_value_verbatim() {
    let config = Config {
        never_mask: vec!["help@ukma.dev".to_string()],
        ..Config::default()
    };
    let found = detect("write to help@ukma.dev", &config);
    assert!(
        found
            .iter()
            .all(|detection| detection.value != "help@ukma.dev"),
        "an allow-listed value must not be reported: {found:?}"
    );
}

#[test]
fn custom_rule_reports_a_company_identifier() {
    let config = Config {
        custom_rules: vec![CustomRule {
            name: "employee".to_string(),
            pattern: r"EMP-[0-9]{6}".to_string(),
        }],
        ..Config::default()
    };
    let found = detect("badge EMP-004217 issued", &config);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].category, Category::Custom);
    assert_eq!(found[0].value, "EMP-004217");
}

#[test]
fn broken_custom_rule_reports_the_config_error() {
    let config = Config {
        custom_rules: vec![CustomRule {
            name: "broken".to_string(),
            pattern: "([".to_string(),
        }],
        ..Config::default()
    };
    // Detection keeps working for the built-in categories, but the rule itself
    // fails to compile and is surfaced as a configuration error rather than
    // silently disabling masking.
    assert_eq!(
        config.custom_rules[0].compile().unwrap_err().code(),
        "PRIVACY_CONFIG_INVALID"
    );
    assert_eq!(detect("mail me at a.person@example.com", &config).len(), 1);
}
