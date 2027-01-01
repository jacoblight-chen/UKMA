//! Multilingual ingestion, cross-lingual gates, the translation cache and the
//! embedding-profile generation rule (§25, ML-001..004).
//!
//! Segments keep their original byte offsets: normalisation, translation and
//! stop-word removal never destroy the position of the source characters. This
//! module identifies **scripts**, not languages; a script tag such as `und-Hans`
//! is a candidate, not a language decision.

use std::collections::BTreeMap;

use retrieval_engine;
use storage_ports::Metric;

use crate::domain::{MemoryError, Result};
pub use crate::facts::{THETA_ALIGN, THETA_CROSS};

/// Source-language weighting for an untranslated chain (§25.5 `omega_lang_src=.95`).
pub const OMEGA_SOURCE: f64 = 0.95;
/// Weighting for an unverified translation chain (§25.5 `omega_trans=.90`).
pub const OMEGA_TRANS: f64 = 0.9;
/// Translation cache lifetime in hours (§25.4 `cache_ttl=24h`).
pub const TRANSLATION_CACHE_TTL_HOURS: f64 = 24.0;
/// Laplace prior for the language preference (§25.4 `alpha=1.0`).
pub const LANGUAGE_PRIOR_ALPHA: f64 = 1.0;
/// Reference number of logical language shards (§25.3).
///
/// The value lives in the port contract (`storage_ports::DEFAULT_LANGUAGE_SHARD_COUNT`)
/// so the vector-port shard declaration, the storage router's query routing and
/// this domain share one sharding rule — FC-D1 upgraded the local constant to
/// a reference to the contract it must agree with.
pub const LANGUAGE_SHARD_COUNT: usize = storage_ports::DEFAULT_LANGUAGE_SHARD_COUNT;

/// The vector shard a language routes to (FC-D1): the deterministic
/// `storage_ports::language_shard` mapping within [`LANGUAGE_SHARD_COUNT`].
/// `None` (no language signal) routes to shard 0.
///
/// **Status (ML-C3, kept by decision):** the domain's shard-accounting seam.
/// No product caller today — the vector write path and the `ukma.language`
/// producer route through `storage_ports` directly — but kept (OP-D3
/// keep-and-annotate) as the named answer to "which shard would this language
/// land in," tied to the domain's [`LANGUAGE_SHARD_COUNT`], for a deployment
/// or embedder that asks it.
pub fn shard_of(language: Option<&str>) -> Option<usize> {
    storage_ports::language_shard(language, LANGUAGE_SHARD_COUNT)
}

/// Writing system of a character run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Script {
    /// Latin.
    Latin,
    /// Han.
    Han,
    /// Hiragana.
    Hiragana,
    /// Katakana.
    Katakana,
    /// Hangul.
    Hangul,
    /// Cyrillic.
    Cyrillic,
    /// Arabic.
    Arabic,
    /// Devanagari.
    Devanagari,
    /// Thai.
    Thai,
    /// Anything else, including punctuation and digits.
    Other,
}

impl Script {
    /// BCP-47-style script subtag used as a candidate tag.
    pub fn candidate_tag(self) -> &'static str {
        match self {
            Script::Latin => "und-Latn",
            Script::Han => "und-Hans",
            Script::Hiragana => "und-Hira",
            Script::Katakana => "und-Kana",
            Script::Hangul => "und-Hang",
            Script::Cyrillic => "und-Cyrl",
            Script::Arabic => "und-Arab",
            Script::Devanagari => "und-Deva",
            Script::Thai => "und-Thai",
            Script::Other => "und-Zyyy",
        }
    }

    /// Whether the script is a CJK one that needs a dedicated analyser (§25.1).
    pub fn needs_cjk_analyzer(self) -> bool {
        matches!(self, Script::Han | Script::Hiragana | Script::Katakana)
    }
}

/// Script of one character.
pub fn script_of(character: char) -> Script {
    let code = character as u32;
    match code {
        0x0041..=0x024F | 0x1E00..=0x1EFF => Script::Latin,
        0x3040..=0x309F => Script::Hiragana,
        0x30A0..=0x30FF => Script::Katakana,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => Script::Han,
        0xAC00..=0xD7AF | 0x1100..=0x11FF => Script::Hangul,
        0x0400..=0x04FF => Script::Cyrillic,
        0x0600..=0x06FF | 0x0750..=0x077F => Script::Arabic,
        0x0900..=0x097F => Script::Devanagari,
        0x0E00..=0x0E7F => Script::Thai,
        _ => Script::Other,
    }
}

/// One script run with its original byte span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Script of the run.
    pub script: Script,
    /// Original text, unchanged.
    pub text: String,
    /// Inclusive byte offset of the first character.
    pub start: usize,
    /// Exclusive byte offset after the last character.
    pub end: usize,
}

/// Split text into script runs without losing offsets (§25.1).
pub fn segment(text: &str) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for (offset, character) in text.char_indices() {
        let script = script_of(character);
        let end = offset + character.len_utf8();
        match segments.last_mut() {
            Some(last) if last.script == script => {
                last.text.push(character);
                last.end = end;
            }
            _ => segments.push(Segment {
                script,
                text: character.to_string(),
                start: offset,
                end,
            }),
        }
    }
    segments
}

/// Whether the text mixes writing-system families (ML-001).
///
/// Hiragana and Katakana are one family (kana): a normal Japanese sentence
/// mixes them ("これはテストです") and is **not** a mixed-script text. Counting
/// them as two scripts marked every Japanese query `multilingual` (2027-01-01
/// fix); the family-collapsed decision matches ML-A1's script evidence.
pub fn is_mixed_script(text: &str) -> bool {
    let mut families: Vec<Script> = Vec::new();
    for segment in segment(text) {
        let family = match segment.script {
            Script::Other => continue,
            Script::Katakana => Script::Hiragana,
            other => other,
        };
        if !families.contains(&family) {
            families.push(family);
        }
    }
    families.len() > 1
}

/// Candidate tags of every script seen, in first-appearance order.
pub fn candidate_tags(text: &str) -> Vec<&'static str> {
    let mut tags: Vec<&'static str> = Vec::new();
    for segment in segment(text) {
        if segment.script == Script::Other {
            continue;
        }
        let tag = segment.script.candidate_tag();
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// What a language detection rests on — the provenance of the answer.
///
/// A detection that cannot name its basis is not a detection: callers that
/// persist the tag MUST persist the basis with it, so a downstream gate can
/// tell "decided" from "script convention" (FMA §15.2 language-detection row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionBasis {
    /// Stopword-vocabulary evidence from the text itself.
    Vocabulary,
    /// Script evidence (kana ⇒ ja, Hangul ⇒ ko and similar script-unique
    /// answers).
    Script,
    /// No evidence either way: the tag is an honest `und-*` candidate, never
    /// a guessed language.
    Undetermined,
}

impl DetectionBasis {
    /// Stable token for audit records.
    pub fn as_str(self) -> &'static str {
        match self {
            DetectionBasis::Vocabulary => "vocabulary",
            DetectionBasis::Script => "script",
            DetectionBasis::Undetermined => "undetermined",
        }
    }
}

/// One language detection with its provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct LanguageDetection {
    /// BCP-47-style tag: a language code when decided, an `und-*` candidate
    /// otherwise.
    pub tag: String,
    /// What the answer rests on.
    pub basis: DetectionBasis,
    /// Confidence in `[0,1]`; `0.0` for an undetermined answer.
    pub confidence: f64,
}

/// Stopword vocabulary per Latin-script language, lowercased. The sets are
/// small and deliberately overlap-free on their discriminating words.
const VOCABULARY_EN: &[&str] = &[
    "the", "is", "are", "was", "were", "of", "and", "to", "in", "that", "it", "for", "with", "as",
    "on", "you", "this", "but", "not", "have", "has", "had", "be", "they", "from", "or", "an",
    "at", "by", "your", "what", "how", "why", "please",
];
// 2027-01-01 fix: `made` is English, not a German stopword — it was removed
// (it made an English sentence containing "made" score a German hit).
const VOCABULARY_DE: &[&str] = &[
    "der", "die", "das", "und", "ist", "nicht", "für", "mit", "auf", "eines", "einen", "zu", "im",
    "wir", "ich", "sind", "wurde", "aber", "oder", "nach", "bei",
];
const VOCABULARY_FR: &[&str] = &[
    "le", "la", "les", "des", "une", "et", "est", "dans", "pour", "que", "qui", "vous", "nous",
    "elle", "ce", "cette", "avec", "sur", "plus", "pas", "fait", "comme", "tout",
];
const VOCABULARY_ES: &[&str] = &[
    "los", "las", "que", "por", "para", "con", "se", "su", "del", "al", "este", "esta", "eso",
    "como", "más", "pero", "cuando", "todo", "también", "entre", "sobre",
];
const VOCABULARY_PT: &[&str] = &[
    "os", "as", "do", "da", "não", "com", "uma", "no", "na", "nos", "nas", "pelo", "pela", "você",
    "isso", "mas", "muito", "estado", "são",
];
// ML-A4 (2027-01-01): the vocabulary grew from 5 to 12 languages. The sets
// stay deliberately overlap-free — a word in two sets would create a tie the
// scorer then *refuses* to decide (a tie is an abstention, not a decision),
// so every addition was checked against the five sets above.
const VOCABULARY_IT: &[&str] = &[
    "che", "per", "non", "ma", "uno", "una", "sono", "della", "anche", "molto", "questo", "quello",
    "quale", "essere", "dove", "dopo", "prima", "ancora", "nello", "senza",
];
const VOCABULARY_NL: &[&str] = &[
    "het", "een", "van", "niet", "dat", "ook", "zijn", "met", "voor", "nog", "kan", "word", "maar",
    "dus", "meer", "alles", "heeft", "deze", "geen", "worden",
];
const VOCABULARY_SV: &[&str] = &[
    "och", "att", "som", "på", "var", "sig", "hen", "dem", "blir", "skulle", "inte", "genom",
    "mig", "oss", "dig", "dess", "varje", "denna", "sina", "haft",
];
const VOCABULARY_PL: &[&str] = &[
    "się", "nie", "dla", "przez", "ale", "jest", "są", "był", "była", "tak", "ten", "ta", "jego",
    "jej", "nam", "tobie", "bardzo", "też",
];
const VOCABULARY_TR: &[&str] = &[
    "ve", "bir", "bu", "için", "ile", "değil", "ama", "fakat", "daha", "gibi", "olan", "ise",
    "evet", "hayır", "neden", "kim",
];
const VOCABULARY_ID: &[&str] = &[
    "yang", "dan", "di", "ke", "dengan", "untuk", "saya", "kamu", "mereka", "ini", "itu", "ada",
    "tidak", "bukan", "juga", "akan", "telah", "bisa", "dapat", "dari",
];
const VOCABULARY_VI: &[&str] = &[
    "và", "của", "là", "không", "có", "các", "tôi", "bạn", "trong", "với", "cho", "một", "được",
    "khi", "những", "này", "đó", "chúng", "đang", "cần",
];

/// The vocabulary languages in scoring order; ties break toward the earlier
/// entry only when the hit counts differ, never on equal evidence.
const VOCABULARY_LANGUAGES: &[(&str, &[&str])] = &[
    ("en", VOCABULARY_EN),
    ("de", VOCABULARY_DE),
    ("fr", VOCABULARY_FR),
    ("es", VOCABULARY_ES),
    ("pt", VOCABULARY_PT),
    ("it", VOCABULARY_IT),
    ("nl", VOCABULARY_NL),
    ("sv", VOCABULARY_SV),
    ("pl", VOCABULARY_PL),
    ("tr", VOCABULARY_TR),
    ("id", VOCABULARY_ID),
    ("vi", VOCABULARY_VI),
];

/// Minimum vocabulary hits for a decided answer.
const MIN_VOCABULARY_HITS: usize = 2;
/// Minimum hit rate (hits / letters-tokens) for a decided answer.
const MIN_VOCABULARY_RATE: f64 = 0.2;

/// Lowercased letter tokens of the text (mixed scripts included; each run of
/// letters counts as one token).
fn letter_tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_alphabetic() {
            current.extend(character.to_lowercase());
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Score one vocabulary language: `(hits, rate)`.
fn vocabulary_hits(tokens: &[String], vocabulary: &[&str]) -> (usize, f64) {
    let mut hits = 0usize;
    for token in tokens {
        if vocabulary.contains(&token.as_str()) {
            hits += 1;
        }
    }
    let rate = if tokens.is_empty() {
        0.0
    } else {
        hits as f64 / tokens.len() as f64
    };
    (hits, rate)
}

/// Detect the language of a text with declared provenance (FMA §2.2/§15.2).
///
/// Decision order:
/// 1. **Vocabulary** — a stopword hit (≥ [`MIN_VOCABULARY_HITS`] hits and ≥
///    [`MIN_VOCABULARY_RATE`] hit rate, unique maximum) decides the language.
/// 2. **Script** — script-unique scripts decide: kana ⇒ `ja`, Hangul ⇒ `ko`.
///    Scripts shared by many languages (Han, Cyrillic, Arabic) yield an
///    honest `und-*` candidate, never a guessed language.
/// 3. **Undetermined** — Latin-only text without vocabulary evidence stays
///    `und-Latn` with `confidence = 0.0`. The Latin default is *not* `en`:
///    assuming it is exactly the trap that makes a detector's number lie.
pub fn detect_language(text: &str) -> LanguageDetection {
    let tokens = letter_tokens(text);
    if !tokens.is_empty() {
        let mut best: Option<(&'static str, usize, f64)> = None;
        let mut tie = false;
        for (language, vocabulary) in VOCABULARY_LANGUAGES {
            let (hits, rate) = vocabulary_hits(&tokens, vocabulary);
            if hits < MIN_VOCABULARY_HITS || rate < MIN_VOCABULARY_RATE {
                continue;
            }
            match best {
                Some((_, best_hits, _)) if hits > best_hits => {
                    best = Some((language, hits, rate));
                    tie = false;
                }
                Some((current, best_hits, _)) if hits == best_hits => {
                    tie |= *current != **language;
                }
                // Fewer hits than the incumbent: the incumbent stands.
                Some((_, _, _)) => {}
                None => best = Some((language, hits, rate)),
            }
        }
        if let Some((language, _hits, rate)) = best {
            if !tie {
                return LanguageDetection {
                    tag: language.to_string(),
                    basis: DetectionBasis::Vocabulary,
                    confidence: rate.min(1.0),
                };
            }
        }
    }
    // Script layer.
    let mut scripts: Vec<Script> = Vec::new();
    for segment in segment(text) {
        if segment.script != Script::Other && !scripts.contains(&segment.script) {
            scripts.push(segment.script);
        }
    }
    let non_latin: Vec<Script> = scripts
        .iter()
        .copied()
        .filter(|script| *script != Script::Latin && *script != Script::Other)
        .collect();
    if non_latin.contains(&Script::Hiragana) || non_latin.contains(&Script::Katakana) {
        return LanguageDetection {
            tag: "ja".to_string(),
            basis: DetectionBasis::Script,
            confidence: 0.9,
        };
    }
    if non_latin.contains(&Script::Hangul) {
        return LanguageDetection {
            tag: "ko".to_string(),
            basis: DetectionBasis::Script,
            confidence: 0.9,
        };
    }
    if let Some(script) = non_latin.first() {
        // A shared script names a candidate family, not a language.
        return LanguageDetection {
            tag: script.candidate_tag().to_string(),
            basis: DetectionBasis::Script,
            confidence: 0.5,
        };
    }
    LanguageDetection {
        tag: "und-Latn".to_string(),
        basis: DetectionBasis::Undetermined,
        confidence: 0.0,
    }
}

/// The **decided** query language of a text, for the effective-language
/// chain (ML-A1).
///
/// Only a decided answer is returned: vocabulary-decided languages, and the
/// script-unique answers (`ja` from kana, `ko` from Hangul). `und-*`
/// candidates and undetermined answers return `None` — an `und-*` tag passed
/// as the effective language would mark every real record `Other` (the 0.425
/// factor plus the cross-lingual trust product), which is a penalty, not an
/// answer. The basis travels with the tag ([`DetectionBasis`]); this function
/// is the gate that keeps the guessy half out of the ranking.
pub fn decided_query_language(text: &str) -> Option<String> {
    decided_query_detection(text).map(|detection| detection.tag)
}

/// The **decided** detection of a text with its basis (ML-A1): the tag and
/// the [`DetectionBasis`] travel together so a caller can record *why* the
/// answer is a decision (`vocabulary` / `script`) and not a candidate.
///
/// Same gate as [`decided_query_language`]: an undetermined answer or an
/// `und-*` candidate returns `None`.
pub fn decided_query_detection(text: &str) -> Option<LanguageDetection> {
    let detection = detect_language(text);
    match detection.basis {
        DetectionBasis::Undetermined => None,
        _ if detection.tag.starts_with("und-") => None,
        _ => Some(detection),
    }
}

/// The language tags the detector can **decide** (ML-D2: the capability
/// surface `system.capabilities` projects this set). It is the twelve
/// vocabulary languages plus the two script-unique answers (kana ⇒ `ja`,
/// Hangul ⇒ `ko`). Scripts shared by many languages (Han, Cyrillic, Arabic)
/// stay `und-*` *candidates* — never a decided language — so they are
/// deliberately absent: listing them would overstate what the detector can
/// decide. This is a static fact about the detector, not a measurement.
pub fn detection_languages() -> Vec<&'static str> {
    let mut languages: Vec<&'static str> =
        VOCABULARY_LANGUAGES.iter().map(|(tag, _)| *tag).collect();
    languages.push("ja");
    languages.push("ko");
    languages
}

/// Language relationship of a hit to the query (§24.2, §25.4).
pub use retrieval_engine::LangMatch as LanguageRelation;

/// Ranking multiplier: `1.0` same language, `0.85` verified translation, `0.425`
/// otherwise (§24.2).
pub fn lang_match_factor(relation: LanguageRelation) -> f64 {
    relation.factor()
}

/// Alignment-weighted similarity: `min(1, align/0.85)` (§24.2).
pub fn omega_align(align_score: f64) -> f64 {
    retrieval_engine::omega_align(align_score)
}

/// Cross-lingual trust product (§8.6):
/// `trust_adjusted = trust_base * omega_lang_src * omega_trans`.
///
/// Same-language retrieval keeps the full trust (`1.0`); a hit retrieved
/// across a language boundary carries the product `0.95 * 0.90 = 0.855`.
pub fn cross_lingual_trust_factor(source_lang: &str, query_lang: &str) -> f64 {
    if source_lang == query_lang {
        1.0
    } else {
        OMEGA_SOURCE * OMEGA_TRANS
    }
}

/// Result of the cross-lingual merge gate (§25.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossLingualGate {
    /// Whether the claims may be merged as one concept.
    pub merge_allowed: bool,
    /// Why the merge was refused, empty when allowed.
    pub reasons: Vec<&'static str>,
}

/// Cross-lingual merge gate: entity match, calibrated similarity, compatible
/// qualifiers and valid provenance are all required (§25.4).
pub fn cross_lingual_gate(
    entity_match: bool,
    calibrated_similarity: f64,
    qualifiers_compatible: bool,
    provenance_valid: bool,
) -> CrossLingualGate {
    let mut reasons = Vec::new();
    if !entity_match {
        reasons.push("entity_mismatch");
    }
    if !calibrated_similarity.is_finite() || calibrated_similarity < THETA_ALIGN {
        reasons.push("similarity_below_theta_align");
    }
    if !qualifiers_compatible {
        reasons.push("incompatible_qualifier");
    }
    if !provenance_valid {
        reasons.push("invalid_provenance");
    }
    CrossLingualGate {
        merge_allowed: reasons.is_empty(),
        reasons,
    }
}

/// Key of a translation-cache entry (§25.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationCacheKey {
    /// `sha256:` hash of the source text.
    pub text_hash: String,
    /// Source language.
    pub source_lang: String,
    /// Target language.
    pub target_lang: String,
    /// Translator version.
    pub translator_version: String,
    /// ACL scope, so tenants never share a cache entry.
    pub acl_scope: String,
    /// Source revision.
    pub source_revision: String,
}

impl TranslationCacheKey {
    /// Validate every component is present.
    pub fn new(
        text_hash: impl Into<String>,
        source_lang: impl Into<String>,
        target_lang: impl Into<String>,
        translator_version: impl Into<String>,
        acl_scope: impl Into<String>,
        source_revision: impl Into<String>,
    ) -> Result<Self> {
        let key = Self {
            text_hash: text_hash.into(),
            source_lang: source_lang.into(),
            target_lang: target_lang.into(),
            translator_version: translator_version.into(),
            acl_scope: acl_scope.into(),
            source_revision: source_revision.into(),
        };
        if key.text_hash.trim().is_empty()
            || key.source_lang.trim().is_empty()
            || key.target_lang.trim().is_empty()
            || key.translator_version.trim().is_empty()
            || key.acl_scope.trim().is_empty()
            || key.source_revision.trim().is_empty()
        {
            return Err(MemoryError::InvalidArgument {
                field: "translation_cache_key".to_string(),
                reason: "every component is required (§25.4)".to_string(),
            });
        }
        Ok(key)
    }

    /// Stable cache key string.
    pub fn cache_key(&self) -> String {
        format!(
            "tc:{}:{}:{}:{}:{}:{}",
            self.text_hash,
            self.source_lang,
            self.target_lang,
            self.translator_version,
            self.acl_scope,
            self.source_revision
        )
    }

    /// Whether an entry created at `created_at` is still fresh at `now`.
    pub fn is_fresh(created_at: i64, now: i64) -> bool {
        now.saturating_sub(created_at) < (TRANSLATION_CACHE_TTL_HOURS * 3_600.0) as i64
    }
}

/// Language preference with a Laplace prior (§25.4).
///
/// An explicit user setting wins over the learned prior.
pub fn preferred_language(
    counts: &BTreeMap<String, u32>,
    explicit: Option<&str>,
) -> Option<String> {
    if let Some(explicit) = explicit {
        if !explicit.trim().is_empty() {
            return Some(explicit.to_string());
        }
    }
    let total: f64 = counts.values().map(|count| f64::from(*count)).sum();
    let denominator = total + LANGUAGE_PRIOR_ALPHA * counts.len() as f64;
    if denominator <= 0.0 {
        return None;
    }
    counts
        .iter()
        .map(|(language, count)| {
            (
                language.clone(),
                (f64::from(*count) + LANGUAGE_PRIOR_ALPHA) / denominator,
            )
        })
        .max_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.0.cmp(&left.0))
        })
        .map(|(language, _)| language)
}

/// Probability above which a learned language preference is confident enough
/// to influence ranking (FMA §10.6 `P(L_pref) > 0.7`).
pub const LANGUAGE_PREFERENCE_THRESHOLD: f64 = 0.7;

/// The confident language preference: `Some((language, probability))` only
/// when there is something to be confident *about*.
///
/// An explicit user setting always wins (the user declared it; no prior
/// needed). A learned prior qualifies only at `P >= `
/// [`LANGUAGE_PREFERENCE_THRESHOLD`]; below it the answer is `None`, and
/// callers must treat "no preference" as "no reordering" — a weak prior must
/// never silently reshuffle results.
pub fn confident_preferred_language(
    counts: &BTreeMap<String, u32>,
    explicit: Option<&str>,
) -> Option<(String, f64)> {
    if let Some(explicit) = explicit {
        if !explicit.trim().is_empty() {
            return Some((explicit.to_string(), 1.0));
        }
    }
    let total: f64 = counts.values().map(|count| f64::from(*count)).sum();
    let denominator = total + LANGUAGE_PRIOR_ALPHA * counts.len() as f64;
    if denominator <= 0.0 {
        return None;
    }
    let (language, probability) = counts
        .iter()
        .map(|(language, count)| {
            (
                language.clone(),
                (f64::from(*count) + LANGUAGE_PRIOR_ALPHA) / denominator,
            )
        })
        .max_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.0.cmp(&left.0))
        })?;
    if probability >= LANGUAGE_PREFERENCE_THRESHOLD {
        Some((language, probability))
    } else {
        None
    }
}

/// Identity of an embedding profile (§21.5, §25.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddingProfileKey {
    /// Profile id.
    pub profile_id: String,
    /// Model id.
    pub model_id: String,
    /// Model revision.
    pub model_revision: String,
    /// Vector dimension.
    pub dimension: usize,
    /// Distance metric.
    pub metric: Metric,
    /// Tokenizer revision; it can change token boundaries.
    pub tokenizer_revision: String,
    /// Normalisation.
    pub normalization: String,
    /// Quantisation.
    pub quantization: String,
}

impl EmbeddingProfileKey {
    /// Whether two profiles can share one vector space.
    pub fn comparable_with(&self, other: &Self) -> bool {
        self.model_id == other.model_id
            && self.model_revision == other.model_revision
            && self.dimension == other.dimension
            && self.metric == other.metric
            && self.tokenizer_revision == other.tokenizer_revision
            && self.normalization == other.normalization
            && self.quantization == other.quantization
    }
}

/// Whether moving from `previous` to `next` requires a new index generation and
/// an atomic alias switch (§25.2, ML-003).
pub fn requires_new_generation(previous: &EmbeddingProfileKey, next: &EmbeddingProfileKey) -> bool {
    !previous.comparable_with(next)
}

/// Status of Matryoshka-dimensional truncation (§25.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TruncationStatus {
    /// The full documented dimension.
    Full,
    /// Truncated; requires a local quality test this build cannot run (§25.2).
    RequiresLocalQualityTest,
}

/// Truncation status of a dimension for the reference 1024-dimension model.
pub fn truncation_status(dimension: usize) -> TruncationStatus {
    if dimension >= 1_024 {
        TruncationStatus::Full
    } else {
        TruncationStatus::RequiresLocalQualityTest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_decided_language_set_is_the_vocabulary_plus_the_two_script_unique() {
        // ML-D2: the capability surface projects exactly the decided set — the
        // twelve vocabulary languages plus `ja`/`ko`. Shared-script families
        // stay `und-*` candidates and must not appear (that would overstate
        // what the detector decides).
        let languages = detection_languages();
        assert_eq!(
            languages.len(),
            14,
            "12 vocabulary + ja + ko, no duplicates"
        );
        for expected in [
            "en", "de", "fr", "es", "pt", "it", "nl", "sv", "pl", "tr", "id", "vi", "ja", "ko",
        ] {
            assert!(
                languages.contains(&expected),
                "{expected} is a decided language"
            );
        }
        // No `und-*` candidate leaks into the decided set.
        assert!(
            !languages.iter().any(|tag| tag.starts_with("und-")),
            "und-* candidates are never decided languages"
        );
    }

    #[test]
    fn segmentation_keeps_original_byte_offsets() {
        let text = "订单 shipped 已到";
        let segments = segment(text);
        let rebuilt: String = segments
            .iter()
            .map(|segment| segment.text.clone())
            .collect();
        assert_eq!(rebuilt, text);
        for segment in &segments {
            assert_eq!(&text[segment.start..segment.end], segment.text);
        }
        assert!(segments.iter().any(|segment| segment.script == Script::Han));
        assert!(segments
            .iter()
            .any(|segment| segment.script == Script::Latin));
    }

    #[test]
    fn mixed_scripts_are_detected_and_tagged() {
        assert!(is_mixed_script("订单 shipped"));
        assert!(!is_mixed_script("只是中文"));
        assert!(!is_mixed_script("only latin text"));
        // 2027-01-01 fix: Hiragana + Katakana is one family (kana) — an
        // ordinary Japanese sentence is not a mixed-script text, while Han +
        // kana (or Han + Latin) is.
        assert!(!is_mixed_script("これはテストです"));
        assert!(is_mixed_script("訂單はテスト"));
        let tags = candidate_tags("订单 shipped");
        assert_eq!(tags, vec!["und-Hans", "und-Latn"]);
        assert_eq!(Script::Han.candidate_tag(), "und-Hans");
        assert!(Script::Hiragana.needs_cjk_analyzer());
        assert!(!Script::Latin.needs_cjk_analyzer());
        assert_eq!(script_of('あ'), Script::Hiragana);
        assert_eq!(script_of('ア'), Script::Katakana);
        assert_eq!(script_of('한'), Script::Hangul);
        assert_eq!(script_of('Ж'), Script::Cyrillic);
        assert_eq!(script_of('!'), Script::Other);
    }

    #[test]
    fn vocabulary_evidence_decides_a_language() {
        let detection = detect_language("The quick brown fox is not happy with this query.");
        assert_eq!(detection.tag, "en");
        assert_eq!(detection.basis, DetectionBasis::Vocabulary);
        assert!(detection.confidence > 0.0 && detection.confidence <= 1.0);

        let detection = detect_language("Ich bin nicht sicher, ob das für uns funktioniert.");
        assert_eq!(detection.tag, "de");
        assert_eq!(detection.basis, DetectionBasis::Vocabulary);
    }

    #[test]
    fn latin_text_without_vocabulary_evidence_is_never_assumed_english() {
        // The trap this detector must not repeat: "Latin ⇒ en" as a decision.
        let detection = detect_language("kxbrj qwt zpvhl fmngp dwqrt");
        assert_eq!(detection.tag, "und-Latn");
        assert_eq!(detection.basis, DetectionBasis::Undetermined);
        assert_eq!(detection.confidence, 0.0);
        // Empty and punctuation-only text is also undetermined.
        let detection = detect_language("");
        assert_eq!(detection.basis, DetectionBasis::Undetermined);
        let detection = detect_language("1234 !!! ???");
        assert_eq!(detection.basis, DetectionBasis::Undetermined);
    }

    #[test]
    fn script_unique_scripts_decide_and_shared_scripts_only_candidate() {
        let detection = detect_language("订单 shipped 已到");
        // Han is shared: an und-* candidate, basis script, never "zh" as a decision.
        assert_eq!(detection.basis, DetectionBasis::Script);
        assert!(detection.tag.starts_with("und-"), "tag = {}", detection.tag);

        let detection = detect_language("これはテストです");
        assert_eq!(detection.tag, "ja");
        assert_eq!(detection.basis, DetectionBasis::Script);

        let detection = detect_language("안녕하세요 테스트입니다");
        assert_eq!(detection.tag, "ko");
        assert_eq!(detection.basis, DetectionBasis::Script);
    }

    #[test]
    fn a_learned_preference_qualifies_only_at_the_threshold() {
        // 4 of 5 in zh-Hant: P = (4+1)/(5+2) ≈ 0.714 — confident.
        let mut counts = BTreeMap::new();
        counts.insert("zh-Hant".to_string(), 4u32);
        counts.insert("en".to_string(), 1u32);
        let (language, probability) = confident_preferred_language(&counts, None).unwrap();
        assert_eq!(language, "zh-Hant");
        assert!(probability >= LANGUAGE_PREFERENCE_THRESHOLD);

        // 2 of 5: P = (2+1)/(5+2) ≈ 0.43 — below the threshold, no preference.
        let mut weak = BTreeMap::new();
        weak.insert("zh-Hant".to_string(), 2u32);
        weak.insert("en".to_string(), 2u32);
        weak.insert("fr".to_string(), 1u32);
        assert!(confident_preferred_language(&weak, None).is_none());

        // An explicit setting always wins, at confidence 1.0.
        let (language, probability) = confident_preferred_language(&counts, Some("de")).unwrap();
        assert_eq!(language, "de");
        assert_eq!(probability, 1.0);

        // Empty history: nothing to be confident about.
        assert!(confident_preferred_language(&BTreeMap::new(), None).is_none());
    }

    #[test]
    fn the_detection_basis_tokens_are_stable() {
        assert_eq!(DetectionBasis::Vocabulary.as_str(), "vocabulary");
        assert_eq!(DetectionBasis::Script.as_str(), "script");
        assert_eq!(DetectionBasis::Undetermined.as_str(), "undetermined");
    }

    /// ML-A4 (positive): every added vocabulary language decides its own
    /// stopword sentence, and the decision is exclusive (no other set fires).
    #[test]
    fn the_extended_vocabulary_decides_each_added_language() {
        let samples = [
            ("it", "non c'è molto da fare, ma questo non è un problema"),
            ("nl", "niet het een, maar ook wel voor dat"),
            ("sv", "och att som på, var sig hen dem blir inte"),
            ("pl", "się nie dla przez ale jest są, ten ta jego"),
            ("tr", "bu bir için değil, ama daha gibi, neden kim"),
            (
                "id",
                "yang dan di ke dengan untuk saya kamu, itu tidak bukan",
            ),
            ("vi", "và của là không có các tôi bạn trong với cho"),
        ];
        for (expected, text) in samples {
            let detection = detect_language(text);
            assert_eq!(detection.tag, expected, "text: {text}");
            assert_eq!(detection.basis, DetectionBasis::Vocabulary);
        }
    }

    /// ML-A4 (negative): one hit is below `MIN_VOCABULARY_HITS` — abstain.
    #[test]
    fn a_single_stopword_hit_is_not_a_decision() {
        let detection = detect_language("the strange xylophone");
        assert_eq!(detection.tag, "und-Latn");
        assert_eq!(detection.basis, DetectionBasis::Undetermined);
    }

    /// ML-A4 (negative): equal hits in two sets are a tie — abstain, never
    /// break toward the earlier entry on equal evidence.
    #[test]
    fn equal_hits_in_two_vocabularies_abstain() {
        // "non" is Italian, "und" is German: 2 hits each, equal rate.
        let detection = detect_language("non non und und");
        assert_eq!(detection.tag, "und-Latn");
        assert_eq!(detection.basis, DetectionBasis::Undetermined);
    }

    /// ML-A1 (positive): the decided query language passes only decided tags.
    #[test]
    fn the_decided_query_language_passes_decided_answers_only() {
        // Vocabulary-decided: en.
        assert_eq!(
            decided_query_language("The quick brown fox is not happy with this query.").as_deref(),
            Some("en")
        );
        // Script-unique: ja / ko.
        assert_eq!(
            decided_query_language("これはテストです").as_deref(),
            Some("ja")
        );
        assert_eq!(
            decided_query_language("안녕하세요 테스트입니다").as_deref(),
            Some("ko")
        );
    }

    /// ML-A1 (negative): `und-*` candidates and undetermined answers gate to
    /// `None` — they must never enter the effective-language chain.
    #[test]
    fn the_decided_query_language_never_passes_an_und_candidate() {
        // Han is a shared script: an `und-Hans` candidate, not a decision.
        assert_eq!(decided_query_language("订单 shipped 已到"), None);
        // Latin without vocabulary evidence: undetermined.
        assert_eq!(decided_query_language("kxbrj qwt zpvhl fmngp dwqrt"), None);
        // Empty / punctuation-only: undetermined.
        assert_eq!(decided_query_language(""), None);
        assert_eq!(decided_query_language("1234 !!! ???"), None);
    }

    /// ML-A1: the decided detection carries its basis (vocabulary / script)
    /// with the tag — the report records `detected:<tag>/<basis>`.
    #[test]
    fn the_decided_query_detection_carries_its_basis() {
        let vocabulary = decided_query_detection("The quick brown fox is not happy.")
            .expect("a vocabulary decision");
        assert_eq!(vocabulary.tag, "en");
        assert_eq!(vocabulary.basis, DetectionBasis::Vocabulary);
        let script = decided_query_detection("これはテストです").expect("a script decision");
        assert_eq!(script.tag, "ja");
        assert_eq!(script.basis, DetectionBasis::Script);
        // The gate is the same as `decided_query_language`.
        assert!(decided_query_detection("订单 shipped 已到").is_none());
        assert!(decided_query_detection("1234 !!!").is_none());
    }

    #[test]
    fn language_match_factors_are_the_registered_values() {
        assert_eq!(lang_match_factor(LanguageRelation::Same), 1.0);
        assert_eq!(
            lang_match_factor(LanguageRelation::VerifiedTranslation),
            0.85
        );
        assert_eq!(lang_match_factor(LanguageRelation::Other), 0.425);
        assert_eq!(omega_align(0.85), 1.0);
        assert!((omega_align(0.425) - 0.5).abs() < 1e-12);
        assert_eq!(omega_align(-1.0), 0.0);
    }

    #[test]
    fn the_cross_lingual_gate_requires_every_condition() {
        let ok = cross_lingual_gate(true, 0.9, true, true);
        assert!(ok.merge_allowed);
        assert!(ok.reasons.is_empty());

        let negated = cross_lingual_gate(true, 0.95, false, true);
        assert!(!negated.merge_allowed);
        assert_eq!(negated.reasons, vec!["incompatible_qualifier"]);

        let weak = cross_lingual_gate(true, 0.8, true, true);
        assert_eq!(weak.reasons, vec!["similarity_below_theta_align"]);

        let all = cross_lingual_gate(false, f64::NAN, false, false);
        assert_eq!(all.reasons.len(), 4);
        assert_eq!(THETA_ALIGN, 0.85);
        assert_eq!(THETA_CROSS, 0.75);
    }

    #[test]
    fn a_translation_cache_key_carries_scope_and_revision_and_expires_in_a_day() {
        let key = TranslationCacheKey::new(
            "sha256:aa",
            "en",
            "zh-Hant",
            "translator-3",
            "tenant-a/project-b",
            "rev-7",
        )
        .unwrap();
        assert!(key.cache_key().contains("tenant-a/project-b"));
        assert!(key.cache_key().contains("rev-7"));
        assert!(TranslationCacheKey::is_fresh(0, 3_600));
        assert!(!TranslationCacheKey::is_fresh(0, 24 * 3_600));
        assert_eq!(
            TranslationCacheKey::new("", "en", "fr", "t", "a", "r")
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn the_language_prior_starts_uniform_and_prefers_explicit_settings() {
        let counts: BTreeMap<String, u32> = BTreeMap::new();
        assert_eq!(preferred_language(&counts, None), None);
        assert_eq!(
            preferred_language(&counts, Some("zh-Hant")),
            Some("zh-Hant".to_string())
        );

        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        counts.insert("en".into(), 3);
        counts.insert("zh-Hant".into(), 1);
        assert_eq!(preferred_language(&counts, None), Some("en".to_string()));
        assert_eq!(
            preferred_language(&counts, Some("zh-Hant")),
            Some("zh-Hant".to_string()),
            "the explicit preference wins"
        );
        assert_eq!(LANGUAGE_SHARD_COUNT, 4);
        assert_eq!(OMEGA_SOURCE, 0.95);
        assert_eq!(OMEGA_TRANS, 0.9);
    }

    #[test]
    fn language_shard_routing_is_deterministic_and_in_range() {
        // FC-D1: the domain's shard accounting routes through the port
        // contract, so it can never drift from the router's rule.
        assert_eq!(
            LANGUAGE_SHARD_COUNT,
            storage_ports::DEFAULT_LANGUAGE_SHARD_COUNT
        );
        for tag in [Some("en"), Some("zh-Hant"), Some("ja"), None] {
            let shard = shard_of(tag).expect("a non-zero shard count");
            assert!(shard < LANGUAGE_SHARD_COUNT, "tag {tag:?} -> {shard}");
            assert_eq!(shard, shard_of(tag).unwrap(), "routing is deterministic");
        }
        // No language signal has a declared home, not a random one.
        assert_eq!(shard_of(None), Some(0));
    }

    #[test]
    fn the_cross_lingual_trust_product_is_the_omega_pair_and_never_touches_same_language() {
        // §8.6 constant regression: 0.95 * 0.90 = 0.855.
        assert!((cross_lingual_trust_factor("en", "zh-Hant") - 0.855).abs() < 1e-9);
        assert!((cross_lingual_trust_factor("zh-Hant", "en") - 0.855).abs() < 1e-9);
        // The invariant: not cross-lingual means the factor is exactly 1.0.
        assert_eq!(cross_lingual_trust_factor("en", "en"), 1.0);
        assert_eq!(cross_lingual_trust_factor("und-Latn", "und-Latn"), 1.0);
    }

    #[test]
    fn an_incompatible_embedding_profile_requires_a_new_generation() {
        let base = EmbeddingProfileKey {
            profile_id: "bge-m3-1024".into(),
            model_id: "bge-m3".into(),
            model_revision: "1".into(),
            dimension: 1_024,
            metric: Metric::Cosine,
            tokenizer_revision: "tok-1".into(),
            normalization: "l2".into(),
            quantization: "f32".into(),
        };
        assert!(!requires_new_generation(&base, &base.clone()));

        let truncated = EmbeddingProfileKey {
            profile_id: "bge-m3-512".into(),
            dimension: 512,
            ..base.clone()
        };
        assert!(requires_new_generation(&base, &truncated));
        assert_eq!(truncation_status(1_024), TruncationStatus::Full);
        assert_eq!(
            truncation_status(512),
            TruncationStatus::RequiresLocalQualityTest
        );

        let retokenized = EmbeddingProfileKey {
            tokenizer_revision: "tok-2".into(),
            ..base.clone()
        };
        assert!(requires_new_generation(&base, &retokenized));

        let requantised = EmbeddingProfileKey {
            quantization: "q4".into(),
            ..base.clone()
        };
        assert!(requires_new_generation(&base, &requantised));
    }
}
