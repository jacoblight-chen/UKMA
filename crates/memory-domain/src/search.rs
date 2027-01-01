//! Memory retrieval: strict filtering, BM25 + optional vector channels, RRF
//! fusion and the memory-domain final score (§24.1–§24.2).
//!
//! A strategy that could not run is reported in `skipped`, never disguised as a
//! zero-result strategy, and a missing embedding model makes the response
//! `partial` (§28.3 fault table).

use std::collections::BTreeMap;

use embedding_engine::EmbeddingPort;
use retrieval_engine::{Bm25Index, LangMatch};

use crate::domain::{DetailLevel, MemoryError, MemoryKind, MemoryQuery, Result};
use crate::time::format_rfc3339;

/// Largest number of candidates a single search scans (§31.4 resource limit).
pub const MAX_CANDIDATES: usize = 10_000;
/// Largest `max_results` a caller may ask for.
pub const MAX_RESULTS: u32 = 200;
/// Token ceiling applied to a response.
pub const MAX_RESPONSE_TOKENS: u32 = 100_000;

/// A memory document prepared for retrieval.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchDocument {
    /// Memory id.
    pub id: String,
    /// Store the document lives in.
    pub kind: MemoryKind,
    /// Searchable text (summary plus body).
    pub text: String,
    /// Creation instant.
    pub created_at: i64,
    /// Ranking trust in `[0,1]`.
    pub trust: f64,
    /// Importance in `[0,1]`.
    pub importance: f64,
    /// BCP-47 language.
    pub language: String,
    /// Whether the document is a folded derivation.
    pub folded: bool,
    /// Token count of the text.
    pub token_count: u32,
}

/// What the search actually did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelReport {
    /// Strategies that ran.
    pub executed: Vec<&'static str>,
    /// Strategies that could not run, with the reason.
    pub skipped: Vec<(&'static str, String)>,
    /// Factors that replaced a missing input, with the value used.
    pub defaults: Vec<(&'static str, String)>,
}

impl ChannelReport {
    /// Whether any strategy was skipped.
    pub fn is_partial(&self) -> bool {
        !self.skipped.is_empty()
    }
}

/// One ranked hit.
#[derive(Debug, Clone, PartialEq)]
pub struct RankedHit {
    /// Memory id.
    pub id: String,
    /// Final score.
    pub score: f64,
    /// Rank per contributing channel.
    pub channel_ranks: BTreeMap<String, usize>,
}

/// Outcome of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchOutcome {
    /// Hits, best first.
    pub hits: Vec<RankedHit>,
    /// Channel report.
    pub report: ChannelReport,
    /// Ids dropped because the token budget ran out.
    pub omitted_for_budget: usize,
}

/// A CJK analysis port (FC-C4, FMA §10.2): splits one run of consecutive CJK
/// characters into index units.
///
/// The domain defines the seam; the concrete dictionary-driven analyser lives
/// in a higher layer and is attached at composition time (the same
/// ports-and-adapters discipline as [`embedding_engine::EmbeddingPort`]). With
/// no analyser attached, CJK text keeps the single-character granularity that
/// has always been the default — attaching an analyser is an explicit,
/// deployment-side upgrade, never a silent re-segmentation.
pub trait CjkAnalyzer: Send + Sync {
    /// Split one run of consecutive CJK characters into index units.
    ///
    /// The run is guaranteed non-empty and to contain only [`is_cjk`]
    /// characters; an empty result simply contributes no tokens for the run.
    fn analyze(&self, run: &str) -> Vec<String>;

    /// The analyser's stable name (ML-B1). A default of `"cjk"` keeps every
    /// existing implementation source-compatible; an analyser that segments
    /// differently (e.g. a dictionary-driven one) overrides it so the
    /// `ChannelReport` can say *which* segmentation ran, not just that one did.
    fn name(&self) -> &'static str {
        "cjk"
    }

    /// The analyser's version (ML-B1). A default of `"v1"` keeps existing
    /// implementations source-compatible; the version is part of the
    /// tokenization contract, so a segmentation change bumps it and the first
    /// rebuild after the bump re-tokenizes.
    fn version(&self) -> &'static str {
        "v1"
    }
}

/// Lower-cased tokenizer: alphanumeric runs plus single CJK characters.
///
/// Each Latin run is passed through [`stem`], a conservative suffix stemmer,
/// so morphological variants ("migrate"/"migrated"/"migrating", "car"/"cars")
/// land on the same index term. The stemmer is deliberately **not** a
/// lemmatizer: it applies at most one suffix rule per token with guards that
/// protect short tokens and common false positives ("this", "status", "care").
/// Known gaps stay open and are covered by tests: irregular forms ("move" vs
/// "moved" is protected, not merged), `-ies` plurals ("cities" ≠ "city"), and
/// doubled-consonant stems ("running" → "runn"). CJK characters are never
/// stemmed; with no [`CjkAnalyzer`] attached the segmentation is
/// single-character (the historical default), and [`tokenize_with`] upgrades
/// it when an analyser is wired.
pub fn tokenize(text: &str) -> Vec<String> {
    tokenize_with(text, None)
}

/// [`tokenize`] with an optional CJK analyser for CJK runs.
///
/// Latin handling (lower-casing + stemming) is identical with and without an
/// analyser; only CJK runs change: each maximal run of CJK characters is
/// passed to `analyzer.analyze` as one unit instead of being split per
/// character. `None` reproduces [`tokenize`] exactly.
pub fn tokenize_with(text: &str, analyzer: Option<&dyn CjkAnalyzer>) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut cjk_run = String::new();
    for character in text.chars() {
        if is_cjk(character) {
            if !current.is_empty() {
                tokens.push(stem(&std::mem::take(&mut current)));
            }
            cjk_run.push(character);
        } else {
            if !cjk_run.is_empty() {
                flush_cjk_run(&mut tokens, &mut cjk_run, analyzer);
            }
            if character.is_alphanumeric() {
                for lowered in character.to_lowercase() {
                    current.push(lowered);
                }
            } else if !current.is_empty() {
                tokens.push(stem(&std::mem::take(&mut current)));
            }
        }
    }
    if !cjk_run.is_empty() {
        flush_cjk_run(&mut tokens, &mut cjk_run, analyzer);
    }
    if !current.is_empty() {
        tokens.push(stem(&current));
    }
    tokens
}

/// Flush one buffered CJK run: per-character without an analyser (the
/// historical behaviour), one analyzed unit list with one.
fn flush_cjk_run(tokens: &mut Vec<String>, run: &mut String, analyzer: Option<&dyn CjkAnalyzer>) {
    match analyzer {
        Some(analyzer) => tokens.extend(analyzer.analyze(run)),
        None => tokens.extend(run.chars().map(|character| character.to_string())),
    }
    run.clear();
}

/// One-rule-at-a-time suffix stemmer for an already lower-cased Latin run.
///
/// Rules, in order (each applied at most once, so the mapping stays shallow):
/// 1. plural `-s` — skipped for short tokens and `ss`/`us`/`is`/`ous` endings;
/// 2. trailing `-e` — only on tokens of five bytes or more, which keeps
///    "care" (≠ "car") and "code" distinct while unifying "migrate" stems;
/// 3. past tense `-ed` — leaves a stem of at least three bytes;
/// 4. progressive `-ing` — leaves a stem of at least three bytes.
///
/// Byte length (not character count) guards the rules, so multi-byte CJK or
/// accented tokens fall through untouched.
fn stem(token: &str) -> String {
    let mut stemmed = token;
    if stemmed.len() >= 4
        && stemmed.ends_with('s')
        && !stemmed.ends_with("ss")
        && !stemmed.ends_with("us")
        && !stemmed.ends_with("is")
        && !stemmed.ends_with("ous")
    {
        stemmed = &stemmed[..stemmed.len() - 1];
    }
    if stemmed.len() >= 5 && stemmed.ends_with('e') {
        stemmed = &stemmed[..stemmed.len() - 1];
    }
    if stemmed.len() >= 5 && stemmed.ends_with("ed") && stemmed.len() - 2 >= 3 {
        stemmed = &stemmed[..stemmed.len() - 2];
    }
    if stemmed.len() >= 6 && stemmed.ends_with("ing") && stemmed.len() - 3 >= 3 {
        stemmed = &stemmed[..stemmed.len() - 3];
    }
    stemmed.to_string()
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32,
        0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF)
}

/// Validate a query before doing any work.
pub fn validate_query(query: &MemoryQuery) -> Result<()> {
    if query.query.trim().is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "query".to_string(),
            reason: "must be non-empty".to_string(),
        });
    }
    if query.max_results == 0 || query.max_results > MAX_RESULTS {
        return Err(MemoryError::InvalidArgument {
            field: "max_results".to_string(),
            reason: format!("must be in 1..={MAX_RESULTS}"),
        });
    }
    if query.max_tokens == 0 {
        return Err(MemoryError::InvalidArgument {
            field: "max_tokens".to_string(),
            reason: "must be greater than zero".to_string(),
        });
    }
    if let Some(min_trust) = query.min_trust {
        if !min_trust.is_finite() || !(0.0..=1.0).contains(&min_trust) {
            return Err(MemoryError::InvalidArgument {
                field: "min_trust".to_string(),
                reason: format!("must be in [0,1], got {min_trust}"),
            });
        }
    }
    for text in [&query.after, &query.before].into_iter().flatten() {
        crate::time::parse_rfc3339(text)?;
    }
    Ok(())
}

fn passes_filter(
    query: &MemoryQuery,
    document: &SearchDocument,
    after: Option<i64>,
    before: Option<i64>,
) -> bool {
    if !query.kinds.is_empty() && !query.kinds.contains(&document.kind) {
        return false;
    }
    if let Some(language) = &query.language {
        // ML-A2: the filter compares normalised tags — `zh-hant`, `zh_Hant`
        // and `ZH-HANT` name the same language and must not filter to
        // different record sets. The shallow normalisation (trim/lowercase/
        // `_`→`-`) is the storage-ports contract, shared with shard routing.
        let wanted = storage_ports::normalize_language_tag(language);
        let actual = storage_ports::normalize_language_tag(&document.language);
        if actual != wanted {
            return false;
        }
    }
    if let Some(after) = after {
        if document.created_at < after {
            return false;
        }
    }
    if let Some(before) = before {
        if document.created_at > before {
            return false;
        }
    }
    if let Some(min_trust) = query.min_trust {
        if document.trust < min_trust {
            return false;
        }
    }
    true
}

/// Pre-ranked channel results handed to [`rerank_and_fuse`].
///
/// Candidate generation happens in [`crate::index::MemoryIndex`] so a query
/// costs O(matches); this type is the seam between generation and scoring.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Channels {
    /// Lexical channel: `(id, bm25 score)` best first.
    pub lexical: Vec<(String, f64)>,
    /// Vector channel: `(id, similarity)` best first.
    pub vector: Vec<(String, f64)>,
    /// What each channel actually did.
    pub report: ChannelReport,
}

/// Fuse pre-ranked channels (RRF) and apply the memory final score (`§24.2`).
///
/// `preferred` is the caller's confident language preference (FMA §10.6):
/// when the query names no language, records in the preferred language keep
/// the full language factor while other-language records take the
/// cross-lingual factor (`0.85`) — a preference *reorders*, it never
/// excludes, and `None` leaves the ranking exactly as it was.
pub fn rerank_and_fuse(
    query: &MemoryQuery,
    documents: &[SearchDocument],
    channels: Channels,
    now: i64,
    preferred: Option<&str>,
) -> Result<SearchOutcome> {
    rerank_and_fuse_with(query, documents, channels, now, preferred, None)
}

/// [`rerank_and_fuse`] with an optional **detected** query language (ML-A1).
///
/// `detected` is the caller's decided detection result (vocabulary-decided,
/// or script-unique `ja`/`ko`) with its [`crate::language::DetectionBasis`];
/// it sits between the declared `query.language` and the learned `preferred`
/// in the effective-language chain that drives the §8.6 cross-lingual trust
/// product. `und-*` candidates and undetermined answers must never be passed
/// here — the caller gates on [`crate::language::decided_query_detection`]
/// (an `und-*` tag would score every record `Other`, a penalty, not an
/// answer). `None` reproduces [`rerank_and_fuse`] exactly.
pub fn rerank_and_fuse_with(
    query: &MemoryQuery,
    documents: &[SearchDocument],
    channels: Channels,
    now: i64,
    preferred: Option<&str>,
    detected: Option<(&str, crate::language::DetectionBasis)>,
) -> Result<SearchOutcome> {
    validate_query(query)?;
    let after = match &query.after {
        Some(text) => Some(crate::time::parse_rfc3339(text)?),
        None => None,
    };
    let before = match &query.before {
        Some(text) => Some(crate::time::parse_rfc3339(text)?),
        None => None,
    };

    let filtered: Vec<&SearchDocument> = documents
        .iter()
        .filter(|document| passes_filter(query, document, after, before))
        .collect();
    if filtered.len() > MAX_CANDIDATES {
        return Err(MemoryError::ResourceLimit {
            detail: format!(
                "{} candidates exceed the {MAX_CANDIDATES} candidate limit",
                filtered.len()
            ),
        });
    }
    let mut report = channels.report.clone();
    let allowed: std::collections::BTreeSet<&str> = filtered
        .iter()
        .map(|document| document.id.as_str())
        .collect();

    let mut ranked_channels: Vec<(String, Vec<String>)> = Vec::new();
    let lexical_ids: Vec<String> = channels
        .lexical
        .iter()
        .map(|(id, _)| id.clone())
        .filter(|id| allowed.contains(id.as_str()))
        .collect();
    if !lexical_ids.is_empty() || report.executed.contains(&"lexical") {
        ranked_channels.push(("lexical".to_string(), lexical_ids));
    }
    let vector_ids: Vec<String> = channels
        .vector
        .iter()
        .map(|(id, _)| id.clone())
        .filter(|id| allowed.contains(id.as_str()))
        .collect();
    if !vector_ids.is_empty() {
        ranked_channels.push(("vector".to_string(), vector_ids));
    }
    if report.executed.is_empty() {
        report.executed.push("lexical");
    }

    if filtered.is_empty() {
        return Ok(SearchOutcome {
            hits: Vec::new(),
            report,
            omitted_for_budget: 0,
        });
    }

    let fused = if ranked_channels.is_empty() {
        Vec::new()
    } else {
        retrieval_engine::rrf(&ranked_channels)
    };

    report.defaults.push((
        "novelty_bonus",
        "no novelty model in this build; factor recorded as 1.0".to_string(),
    ));
    // ML-A1: the query-language provenance, recorded so a caller can tell
    // "the query declared a language" from "we detected one" from "a learned
    // preference reordered" — an answer that cannot name its basis is not an
    // answer (the same rule as `DetectionBasis`). The value is exactly one of
    // `declared` / `detected:<tag>/<basis>` / `preference` / `none`.
    let query_language_basis: String = if query.language.is_some() {
        "declared".to_string()
    } else if let Some((tag, basis)) = detected {
        format!("detected:{tag}/{}", basis.as_str())
    } else if preferred.is_some() {
        "preference".to_string()
    } else {
        "none".to_string()
    };
    report
        .defaults
        .push(("query_language", query_language_basis));
    // Per-document language factor: an explicit query language is checked per
    // record, and without one the learned preference gives the preferred
    // language the full factor and other languages the cross-lingual factor.
    // A detected language does not change the per-document factor (it is a
    // weaker signal than a declaration; only the trust product below uses
    // it) — recorded so the choice is auditable.
    if query.language.is_none() && detected.is_none() {
        if let Some(preferred) = preferred {
            report.defaults.push((
                "language_preference",
                format!("{preferred} keeps the full factor; others take 0.85"),
            ));
        }
    }
    // ML-A1 (2027-01-01 fix): the detected query language takes the same place
    // in the effective-language chain for BOTH factors: declared > detected >
    // preferred. Before the fix the per-document factor still keyed off the
    // corpus preference while the trust product used the detection, so in a
    // corpus whose preference was another language the two signals penalized
    // opposite records and nearly cancelled (`0.85` vs `0.855`).
    let detected_tag: Option<&str> = detected.map(|(tag, _)| tag);
    let lang_factor = |document: &SearchDocument| -> LangMatch {
        // ML-A2: the comparison is normalised on both sides, so a record
        // stored as `zh-hant` matches a query declared as `ZH_HANT`.
        let actual = storage_ports::normalize_language_tag(&document.language);
        match &query.language {
            Some(language) if actual == storage_ports::normalize_language_tag(language) => {
                LangMatch::Same
            }
            Some(_) => LangMatch::Other,
            None => match detected_tag {
                Some(tag) if actual == storage_ports::normalize_language_tag(tag) => {
                    LangMatch::Same
                }
                Some(_) => LangMatch::VerifiedTranslation,
                None => match preferred {
                    Some(wanted) if actual == storage_ports::normalize_language_tag(wanted) => {
                        LangMatch::Same
                    }
                    Some(_) => LangMatch::VerifiedTranslation,
                    None => LangMatch::Same,
                },
            },
        }
    };
    // §8.6 cross-lingual trust product: a hit retrieved across a language
    // boundary carries `trust * omega_lang_src * omega_trans`; the effective
    // query language is the declared one, else the decided detection (ML-A1),
    // else the learned preference.
    let effective_lang: Option<&str> = query.language.as_deref().or(detected_tag).or(preferred);
    if effective_lang.is_some() {
        report.defaults.push((
            "cross_lingual_trust",
            format!(
                "hits in another language take trust * {} (omega_lang_src 0.95 * omega_trans 0.90)",
                crate::language::cross_lingual_trust_factor("a", "b")
            ),
        ));
    }

    let mut ranked: Vec<RankedHit> = Vec::new();
    for hit in fused {
        let Some(document) = filtered.iter().find(|document| document.id == hit.id) else {
            continue;
        };
        let recency =
            retrieval_engine::recency(now.saturating_sub(document.created_at) as f64 / 86_400.0);
        let trust = match effective_lang {
            Some(language) => {
                document.trust
                    * crate::language::cross_lingual_trust_factor(&document.language, language)
            }
            None => document.trust,
        };
        let score = retrieval_engine::final_score(
            hit.score,
            document.importance,
            recency,
            trust,
            1.0,
            lang_factor(document).factor(),
        )
        .map_err(|reason| MemoryError::InvalidArgument {
            field: "score".to_string(),
            reason,
        })?;
        ranked.push(RankedHit {
            id: hit.id,
            score,
            channel_ranks: hit.channel_ranks,
        });
    }
    ranked.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.id.cmp(&right.id))
    });

    let token_ceiling = query.max_tokens.min(MAX_RESPONSE_TOKENS);
    let detail_multiplier = match query.detail {
        DetailLevel::Title => 1,
        // L0/L1 are smaller than the summary they stand in for (ADR-067).
        DetailLevel::Abstract => 1,
        DetailLevel::Overview => 2,
        DetailLevel::Facts => 2,
        DetailLevel::Summary => 4,
        DetailLevel::Full => 1,
    };
    let mut used = 0u32;
    let mut kept = Vec::new();
    let mut omitted = 0usize;
    for hit in ranked {
        let Some(document) = filtered.iter().find(|document| document.id == hit.id) else {
            continue;
        };
        let cost = match query.detail {
            DetailLevel::Abstract => document.token_count.min(80),
            DetailLevel::Overview => document.token_count.min(400),
            DetailLevel::Full => document.token_count,
            _ => (document.token_count / detail_multiplier).max(1),
        };
        if used.saturating_add(cost) > token_ceiling {
            omitted += 1;
            continue;
        }
        used += cost;
        kept.push(hit);
        if kept.len() == query.max_results as usize {
            break;
        }
    }
    if omitted > 0 {
        report.skipped.push((
            "token_budget",
            format!("{omitted} hits omitted to stay inside {token_ceiling} tokens"),
        ));
    }
    Ok(SearchOutcome {
        hits: kept,
        report,
        omitted_for_budget: omitted,
    })
}

/// Build [`Channels`] by scoring the whole corpus (the test oracle).
///
/// This is the only remaining O(N) path in the crate: it exists so the
/// production path (`crate::index::MemoryIndex` + [`rerank_and_fuse`]) can be
/// checked against a direct re-score of the same corpus. Callers that hold an
/// index never call it; `MemoryService::search` does not.
pub fn score_corpus(
    query: &MemoryQuery,
    documents: &[SearchDocument],
    embedder: Option<&dyn EmbeddingPort>,
    profile_id: &str,
) -> Channels {
    let query_tokens = tokenize(&query.query);
    let corpus: Vec<Vec<String>> = documents
        .iter()
        .map(|document| tokenize(&document.text))
        .collect();
    let index = Bm25Index::build(&corpus);
    let mut out = Channels::default();
    out.report.executed.push("lexical");
    if let Ok(ranked) = index.rank(&query_tokens) {
        out.lexical = ranked
            .iter()
            .filter(|(_, score)| *score > 0.0)
            .map(|(position, score)| (documents[*position].id.clone(), *score))
            .collect();
    }

    match embedder {
        None => out.report.skipped.push((
            "vector",
            "no embedding port configured; lexical channel is authoritative".to_string(),
        )),
        Some(port) => {
            let texts: Vec<String> = documents.iter().map(|d| d.text.clone()).collect();
            match port.embed(profile_id, &texts) {
                Ok(vectors) => match port.embed(profile_id, std::slice::from_ref(&query.query)) {
                    Ok(query_vectors) if query_vectors.len() == 1 => {
                        let query_vector = &query_vectors[0];
                        let mut scored: Vec<(usize, f64)> = Vec::new();
                        for (position, vector) in vectors.iter().enumerate() {
                            match retrieval_engine::cosine(query_vector, vector) {
                                Ok(score) => scored.push((position, score)),
                                Err(_) => {
                                    out.report.skipped.push((
                                        "vector",
                                        "embedding dimensions disagree with the query".into(),
                                    ));
                                    break;
                                }
                            }
                        }
                        scored.sort_by(|left, right| {
                            right
                                .1
                                .partial_cmp(&left.1)
                                .unwrap_or(std::cmp::Ordering::Equal)
                                .then_with(|| left.0.cmp(&right.0))
                        });
                        out.vector = scored
                            .into_iter()
                            .filter(|(_, score)| *score > 0.0)
                            .map(|(position, score)| (documents[position].id.clone(), score))
                            .collect();
                        out.report.executed.push("vector");
                    }
                    Ok(_) => out.report.skipped.push((
                        "vector",
                        "embedding port returned an unexpected number of query vectors".into(),
                    )),
                    Err(error) => out
                        .report
                        .skipped
                        .push(("vector", format!("MODEL_UNAVAILABLE: {error}"))),
                },
                Err(error) => out
                    .report
                    .skipped
                    .push(("vector", format!("MODEL_UNAVAILABLE: {error}"))),
            }
        }
    }
    out
}

/// Human-readable instant used in reports.
pub fn describe_instant(instant: i64) -> String {
    format_rfc3339(instant)
}

#[cfg(test)]
mod tests {
    use super::*;
    use embedding_engine::HashEmbedder;

    fn document(id: &str, text: &str, created_at: i64) -> SearchDocument {
        SearchDocument {
            id: id.to_string(),
            kind: MemoryKind::Episodic,
            text: text.to_string(),
            created_at,
            trust: 0.8,
            importance: 0.7,
            language: "en".to_string(),
            folded: false,
            token_count: tokenize(text).len() as u32,
        }
    }

    fn query(text: &str) -> MemoryQuery {
        MemoryQuery {
            query: text.to_string(),
            kinds: Vec::new(),
            language: None,
            after: None,
            before: None,
            min_trust: None,
            max_results: 10,
            detail: DetailLevel::Full,
            max_tokens: 10_000,
            rerank: None,
            namespaces: Vec::new(),
            plan: false,
            tenant_wide: false,
        }
    }

    #[test]
    fn tokenizer_splits_words_and_single_cjk_characters() {
        assert_eq!(tokenize("Hello, World!"), vec!["hello", "world"]);
        assert_eq!(tokenize("訂單 Order"), vec!["訂", "單", "order"]);
        assert_eq!(tokenize("  "), Vec::<String>::new());
        assert_eq!(tokenize("A1_b2"), vec!["a1", "b2"]);
    }

    /// A stub analyser that splits a CJK run into fixed-size bigrams —
    /// stands in for a dictionary analyser (jieba-rs lives in a higher layer)
    /// without taking the dependency here.
    struct BigramAnalyzer;

    impl CjkAnalyzer for BigramAnalyzer {
        fn analyze(&self, run: &str) -> Vec<String> {
            let characters: Vec<char> = run.chars().collect();
            if characters.len() == 1 {
                return vec![run.to_string()];
            }
            characters
                .windows(2)
                .map(|pair| pair.iter().collect::<String>())
                .collect()
        }
    }

    #[test]
    fn the_cjk_seam_is_additive_and_latin_handling_is_untouched() {
        // Negative: without an analyser, `tokenize_with` reproduces
        // `tokenize` exactly — the historical single-character granularity.
        for text in [
            "訂單 Order",
            "天空是蓝色的",
            "Hello 世界 World",
            "  ",
            "A1_b2",
        ] {
            assert_eq!(
                tokenize_with(text, None),
                tokenize(text),
                "the default must be byte-identical for {text:?}"
            );
        }
        // Positive: with an analyser, only the CJK runs change — each maximal
        // run becomes analyzed units; Latin handling is untouched.
        let tokens = tokenize_with("訂單 Order 天空", Some(&BigramAnalyzer));
        assert_eq!(tokens, vec!["訂單", "order", "天空"]);
        // A single-character CJK run stays one unit (the analyser decides).
        assert_eq!(
            tokenize_with("空", Some(&BigramAnalyzer)),
            vec!["空".to_string()]
        );
        // An analyser returning nothing contributes no tokens for the run.
        struct EmptyAnalyzer;
        impl CjkAnalyzer for EmptyAnalyzer {
            fn analyze(&self, _run: &str) -> Vec<String> {
                Vec::new()
            }
        }
        assert_eq!(
            tokenize_with("天空 order", Some(&EmptyAnalyzer)),
            vec!["order"]
        );
    }

    #[test]
    fn stemming_merges_morphological_variants() {
        // Plurals land on the singular stem.
        assert_eq!(tokenize("cars"), tokenize("car"));
        assert_eq!(tokenize("teams"), tokenize("team"));
        assert_eq!(tokenize("keys"), tokenize("key"));
        assert_eq!(tokenize("databases"), tokenize("database"));
        // Verb forms converge: migrate / migrated / migrating / migrate-ing.
        let variants = ["migrate", "migrated", "migrating"];
        let stems: Vec<Vec<String>> = variants.iter().map(|v| tokenize(v)).collect();
        assert!(
            stems.iter().all(|tokens| tokens == &stems[0]),
            "verb variants must share one stem: {stems:?}"
        );
        assert_eq!(tokenize("parses"), tokenize("parsed"));
        assert_eq!(tokenize("parsed"), tokenize("parsing"));
        // A document and a query built from variants match through the index.
        let documents = vec![document("m1", "the team migrated to postgres", 0)];
        let outcome = rerank_and_fuse(
            &query("which database did the team migrate to"),
            &documents,
            score_corpus(
                &query("which database did the team migrate to"),
                &documents,
                None,
                "p",
            ),
            0,
            None,
        )
        .unwrap();
        assert_eq!(outcome.hits[0].id, "m1", "variant stems must retrieve");
    }

    #[test]
    fn stemming_guards_protect_common_words() {
        // Short tokens and ss/us/is/ous endings survive untouched.
        for word in ["this", "status", "less", "was", "is", "as", "gas", "s"] {
            assert_eq!(tokenize(word), vec![word], "{word} must not be stemmed");
        }
        // The trailing-e rule is length-guarded: "care" stays distinct from
        // "car" (precision first), even though a lemmatizer might merge them.
        assert_ne!(tokenize("care"), tokenize("car"));
        // Digits are never touched.
        assert_eq!(tokenize("1998"), vec!["1998"]);
    }

    #[test]
    fn stemming_discloses_known_gaps() {
        // The stemmer is not a lemmatizer: these documented gaps must stay
        // open, so a future "improvement" that silently changes them fails.
        assert_ne!(tokenize("move"), tokenize("moved"), "irregular gap: move");
        assert_ne!(tokenize("city"), tokenize("cities"), "-ies gap: city");
        assert_eq!(tokenize("running"), vec!["runn"], "double-consonant gap");
    }

    /// The retrieval-level proof of the stemmer's value: a query whose
    /// content words match a document *only through morphology* is retrieved,
    /// while a document that shares nothing (raw or stemmed) stays out.
    /// Without the stemmer, "migrate server" shares no token with
    /// "we migrated the servers ..." and the target would score 0.
    #[test]
    fn stemming_retrieval_flips_miss_to_hit_with_negative_control() {
        let target = document("t1", "we migrated the servers last quarter", 0);
        let control = document("c1", "zebra kites orbit", 0);
        let documents = vec![control, target];
        let q = query("migrate server");
        let outcome = rerank_and_fuse(
            &q,
            &documents,
            score_corpus(&q, &documents, None, "p"),
            0,
            None,
        )
        .unwrap();
        assert_eq!(
            outcome.hits.len(),
            1,
            "only the stem-bridged target is retrieved: {outcome:?}"
        );
        assert_eq!(
            outcome.hits[0].id, "t1",
            "the stem-bridged target is rank 1"
        );
        // The bridge is real: the raw content words differ, the stems match.
        assert_ne!("migrated", "migrate", "raw forms differ");
        assert_eq!(
            tokenize("migrated"),
            tokenize("migrate"),
            "the stems match (this is what retrieves the target)"
        );
    }

    /// A second retrieval proof with a distractor: the stem-bridged document
    /// must rank above an unrelated one, so the test cannot pass by accident
    /// of corpus size.
    #[test]
    fn stemming_retrieval_ranks_the_bridged_target_above_a_distractor() {
        let bridged = document("b1", "the team migrated the databases", 0);
        let distractor = document("d1", "the weather forecast predicts rain", 0);
        let documents = vec![distractor, bridged];
        let q = query("when did the team migrate the database");
        let outcome = rerank_and_fuse(
            &q,
            &documents,
            score_corpus(&q, &documents, None, "p"),
            0,
            None,
        )
        .unwrap();
        assert!(
            !outcome.hits.is_empty(),
            "the bridged target must be retrieved: {outcome:?}"
        );
        assert_eq!(
            outcome.hits[0].id, "b1",
            "the stem-bridged target outranks the distractor"
        );
    }

    /// Edge cases and over-stemming guards: case folding, hyphenation,
    /// single/short tokens, and the length-guarded `-e` rule.
    #[test]
    fn stemmer_edge_cases_and_over_stemming_guards() {
        // Case is folded before any rule runs.
        assert_eq!(tokenize("Migrated"), tokenize("migrate"));
        assert_eq!(tokenize("Teams"), tokenize("team"));
        // Hyphen is a boundary; neither half is over-stemmed.
        assert_eq!(tokenize("well-known"), vec!["well", "known"]);
        // Single characters and very short tokens are never touched.
        assert_eq!(tokenize("a"), vec!["a"]);
        assert_eq!(tokenize("ab"), vec!["ab"]);
        // The `-e` rule is length-guarded: 4-letter words keep their `e`.
        assert_eq!(tokenize("code"), vec!["code"]);
        assert_eq!(tokenize("make"), vec!["make"]);
        // The conservative stemmer strips at most one `s`, so a `-es` plural
        // of an `s`-final stem is not fully reduced (documented limitation,
        // the same shape as the "cities" gap).
        assert_eq!(tokenize("buses"), vec!["buse"]);
        // A word already at its stem is unchanged.
        assert_eq!(tokenize("car"), vec!["car"]);
    }

    #[test]
    fn query_validation_rejects_unbounded_requests() {
        let mut bad = query("x");
        bad.max_results = 0;
        assert_eq!(validate_query(&bad).unwrap_err().code(), "INVALID_ARGUMENT");
        let mut bad = query("x");
        bad.max_results = MAX_RESULTS + 1;
        assert!(validate_query(&bad).is_err());
        let bad = query("  ");
        assert!(validate_query(&bad).is_err());
        let mut bad = query("x");
        bad.max_tokens = 0;
        assert!(validate_query(&bad).is_err());
        let mut bad = query("x");
        bad.min_trust = Some(1.5);
        assert!(validate_query(&bad).is_err());
        let mut bad = query("x");
        bad.after = Some("yesterday".into());
        assert!(validate_query(&bad).is_err());
    }

    #[test]
    fn lexical_channel_ranks_the_matching_document_first() {
        let documents = vec![
            document("m1", "alpha beta", 0),
            document("m2", "unrelated content", 0),
            document("m3", "alpha alpha", 0),
        ];
        let outcome = rerank_and_fuse(
            &query("alpha"),
            &documents,
            score_corpus(&query("alpha"), &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert_eq!(outcome.hits[0].id, "m3");
        assert_eq!(outcome.hits[1].id, "m1");
        assert_eq!(
            outcome.hits.len(),
            2,
            "a document without the term is absent"
        );
        assert!(outcome
            .report
            .skipped
            .iter()
            .any(|(name, _)| *name == "vector"));
    }

    #[test]
    fn filters_run_before_ranking() {
        let documents = vec![
            document("in-scope", "alpha", 100),
            SearchDocument {
                kind: MemoryKind::Semantic,
                ..document("wrong-kind", "alpha alpha alpha", 100)
            },
            SearchDocument {
                trust: 0.1,
                ..document("low-trust", "alpha alpha", 100)
            },
            document("too-old", "alpha", 1),
        ];
        let mut request = query("alpha");
        request.kinds = vec![MemoryKind::Episodic];
        request.min_trust = Some(0.5);
        request.after = Some(format_rfc3339(50));
        let outcome = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            200,
            None,
        )
        .unwrap();
        assert_eq!(outcome.hits.len(), 1);
        assert_eq!(outcome.hits[0].id, "in-scope");
    }

    #[test]
    fn a_language_filter_narrows_the_candidate_set() {
        let documents = vec![
            document("en", "alpha", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha", 0)
            },
        ];
        let all = rerank_and_fuse(
            &query("alpha"),
            &documents,
            score_corpus(&query("alpha"), &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        let mut request = query("alpha");
        request.language = Some("en".to_string());
        let filtered = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert_eq!(all.hits.len(), 2);
        assert_eq!(filtered.hits.len(), 1);
        assert_eq!(filtered.hits[0].id, "en");
    }

    /// ML-A2 (positive): the filter compares normalised tags — spelling
    /// variants of one language select the same record set.
    #[test]
    fn the_language_filter_normalises_spelling_variants() {
        let documents = vec![SearchDocument {
            language: "zh-Hant".to_string(),
            ..document("zh", "alpha", 0)
        }];
        for variant in ["zh-hant", "zh_Hant", "ZH-HANT", "  zh-hant "] {
            let mut request = query("alpha");
            request.language = Some(variant.to_string());
            let outcome = rerank_and_fuse(
                &request,
                &documents,
                score_corpus(&request, &documents, None, "profile"),
                0,
                None,
            )
            .unwrap();
            assert_eq!(outcome.hits.len(), 1, "variant {variant} must match");
            assert_eq!(outcome.hits[0].id, "zh");
        }
    }

    /// ML-A2 (negative): a different primary language never matches.
    #[test]
    fn the_language_filter_still_separates_languages() {
        let documents = vec![SearchDocument {
            language: "zh-hant".to_string(),
            ..document("zh", "alpha", 0)
        }];
        let mut request = query("alpha");
        request.language = Some("ja".to_string());
        let outcome = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome.hits.is_empty(), "ja must not match zh-hant");
    }

    #[test]
    fn a_confident_preference_prioritizes_its_language_without_excluding_others() {
        // Two identical-content records in different languages: the fused
        // ranks tie, so the language factor decides the order.
        let documents = vec![
            document("en", "alpha beta gamma", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha beta gamma", 0)
            },
        ];
        let base = rerank_and_fuse(
            &query("alpha beta"),
            &documents,
            score_corpus(&query("alpha beta"), &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert_eq!(base.hits.len(), 2, "no preference excludes nothing");

        let preferred = rerank_and_fuse(
            &query("alpha beta"),
            &documents,
            score_corpus(&query("alpha beta"), &documents, None, "profile"),
            0,
            Some("zh-Hant"),
        )
        .unwrap();
        assert_eq!(
            preferred.hits.len(),
            2,
            "a preference reorders, never excludes"
        );
        assert_eq!(
            preferred.hits[0].id, "zh",
            "the preferred language ranks first"
        );
        let zh_score = preferred.hits[0].score;
        let en_score = preferred.hits[1].score;
        assert!(zh_score > en_score, "{zh_score} > {en_score}");
        // The recorded policy makes the reordering auditable.
        assert!(preferred
            .report
            .defaults
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("language_preference")));

        // An explicit query language still wins: it is a filter, not a
        // preference — the zh record never becomes a candidate.
        let mut request = query("alpha beta");
        request.language = Some("en".to_string());
        let filtered = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            Some("zh-Hant"),
        )
        .unwrap();
        assert_eq!(filtered.hits.len(), 1);
        assert_eq!(filtered.hits[0].id, "en");
    }

    #[test]
    fn cross_lingual_hits_carry_the_trust_product_while_same_language_hits_stay_full() {
        // §8.6: with a preference, the hit in the preferred language keeps
        // its full trust and factor (the score must not move), while a hit
        // retrieved across the language boundary takes
        // `trust * omega_lang_src * omega_trans` and scores strictly lower.
        let documents = vec![
            document("en", "alpha beta gamma", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha beta gamma", 0)
            },
        ];
        let request = query("alpha beta");
        let base = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        let preferred = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            Some("zh-Hant"),
        )
        .unwrap();
        let base_zh = base.hits.iter().find(|hit| hit.id == "zh").unwrap().score;
        let pref_zh = preferred
            .hits
            .iter()
            .find(|hit| hit.id == "zh")
            .unwrap()
            .score;
        let base_en = base.hits.iter().find(|hit| hit.id == "en").unwrap().score;
        let pref_en = preferred
            .hits
            .iter()
            .find(|hit| hit.id == "en")
            .unwrap()
            .score;
        assert!(
            (pref_zh - base_zh).abs() < 1e-12,
            "the same-language hit keeps the full trust and factor: {pref_zh} vs {base_zh}"
        );
        assert!(
            pref_en < base_en,
            "the cross-lingual hit must carry the trust product: {pref_en} < {base_en}"
        );
        assert!(preferred
            .report
            .defaults
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("cross_lingual_trust")));
    }

    /// ML-A1 (positive): a decided detection between the declared language and
    /// the preference drives the trust product — the same-language hit keeps
    /// its score, the other-language hit carries the product, and the report
    /// names the basis `detected` with the tag.
    #[test]
    fn a_detected_query_language_drives_the_trust_product() {
        let documents = vec![
            document("en", "alpha beta gamma", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha beta gamma", 0)
            },
        ];
        let request = query("alpha beta");
        let base = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        let detected = rerank_and_fuse_with(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
            Some(("en", crate::language::DetectionBasis::Vocabulary)),
        )
        .unwrap();
        let base_en = base.hits.iter().find(|hit| hit.id == "en").unwrap().score;
        let det_en = detected
            .hits
            .iter()
            .find(|hit| hit.id == "en")
            .unwrap()
            .score;
        let base_zh = base.hits.iter().find(|hit| hit.id == "zh").unwrap().score;
        let det_zh = detected
            .hits
            .iter()
            .find(|hit| hit.id == "zh")
            .unwrap()
            .score;
        assert!(
            (det_en - base_en).abs() < 1e-12,
            "the same-language hit keeps its score: {det_en} vs {base_en}"
        );
        assert!(
            det_zh < base_zh,
            "the cross-lingual hit must carry the trust product: {det_zh} < {base_zh}"
        );
        assert!(detected
            .report
            .defaults
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("query_language")
                && *value == "detected:en/vocabulary"));
    }

    /// ML-A1 (2027-01-01 fix): a decided detection outranks the corpus
    /// preference for the per-document language factor as well as for the
    /// trust product — the two signals no longer penalize opposite records in
    /// a corpus whose preference is another language.
    #[test]
    fn a_detected_language_takes_precedence_over_the_corpus_preference() {
        let documents = vec![
            document("en", "alpha beta gamma", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha beta gamma", 0)
            },
        ];
        let request = query("alpha beta");
        let base = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        let outranked = rerank_and_fuse_with(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            Some("zh-Hant"),
            Some(("en", crate::language::DetectionBasis::Vocabulary)),
        )
        .unwrap();
        let score = |outcome: &SearchOutcome, id: &str| {
            outcome.hits.iter().find(|hit| hit.id == id).unwrap().score
        };
        assert!(
            (score(&outranked, "en") - score(&base, "en")).abs() < 1e-12,
            "the detected language's record keeps the full factor; the corpus preference must not penalize it"
        );
        assert!(
            score(&outranked, "zh") < score(&base, "zh"),
            "the other-language record is the one that takes the cross-lingual factors"
        );
    }

    /// ML-A1 (negative): `None` detection reproduces the historical ranking
    /// exactly, and the report says `none`.
    #[test]
    fn an_undecided_detection_leaves_the_ranking_untouched() {
        let documents = vec![
            document("en", "alpha beta gamma", 0),
            SearchDocument {
                language: "zh-Hant".to_string(),
                ..document("zh", "alpha beta gamma", 0)
            },
        ];
        let request = query("alpha beta");
        let base = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        let none = rerank_and_fuse_with(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
            None,
        )
        .unwrap();
        assert_eq!(base.hits.len(), none.hits.len());
        for (left, right) in base.hits.iter().zip(none.hits.iter()) {
            assert_eq!(left.id, right.id);
            assert!((left.score - right.score).abs() < 1e-12);
        }
        assert!(none.report.defaults.iter().any(|(key, value)| key
            .eq_ignore_ascii_case("query_language")
            && value.contains("none")));
    }

    #[test]
    fn a_missing_embedding_model_is_reported_as_partial() {
        let documents = vec![document("m1", "alpha", 0)];
        let outcome = rerank_and_fuse(
            &query("alpha"),
            &documents,
            score_corpus(&query("alpha"), &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome.report.is_partial());
        let reason = &outcome.report.skipped[0].1;
        assert!(reason.contains("lexical channel is authoritative"));
    }

    #[test]
    fn the_vector_channel_runs_when_a_profile_exists() {
        let embedder = HashEmbedder::new(64);
        let documents = vec![document("m1", "alpha beta", 0), document("m2", "gamma", 0)];
        let outcome = rerank_and_fuse(
            &query("alpha"),
            &documents,
            score_corpus(&query("alpha"), &documents, Some(&embedder), "p"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome.report.executed.contains(&"vector"));
        assert!(!outcome.report.is_partial());
        assert_eq!(outcome.hits[0].id, "m1");
    }

    #[test]
    fn the_token_budget_trims_results_and_says_so() {
        let documents: Vec<SearchDocument> = (0..5)
            .map(|index| document(&format!("m{index}"), "alpha beta gamma", 0))
            .collect();
        let mut request = query("alpha");
        request.max_tokens = 4;
        let outcome = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome.hits.len() < documents.len());
        assert!(outcome.omitted_for_budget > 0);
        assert!(outcome
            .report
            .skipped
            .iter()
            .any(|(name, _)| *name == "token_budget"));
    }

    #[test]
    fn max_results_is_respected() {
        let documents: Vec<SearchDocument> = (0..6)
            .map(|index| document(&format!("m{index}"), "alpha", 0))
            .collect();
        let mut request = query("alpha");
        request.max_results = 2;
        let outcome = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert_eq!(outcome.hits.len(), 2);
    }

    #[test]
    fn an_empty_filtered_set_returns_no_hits_without_error() {
        let documents = vec![document("m1", "alpha", 0)];
        let mut request = query("alpha");
        request.kinds = vec![MemoryKind::Semantic];
        let outcome = rerank_and_fuse(
            &request,
            &documents,
            score_corpus(&request, &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome.hits.is_empty());
        assert!(outcome.report.executed.contains(&"lexical"));
    }

    #[test]
    fn novelty_default_is_recorded() {
        let documents = vec![document("m1", "alpha", 0)];
        let outcome = rerank_and_fuse(
            &query("alpha"),
            &documents,
            score_corpus(&query("alpha"), &documents, None, "profile"),
            0,
            None,
        )
        .unwrap();
        assert!(outcome
            .report
            .defaults
            .iter()
            .any(|(name, _)| *name == "novelty_bonus"));
        assert_eq!(describe_instant(0), "1970-01-01T00:00:00Z");
    }
}

#[cfg(test)]
mod ml002_analyzer_tests {
    use super::tokenize;
    use std::collections::BTreeMap;
    use storage_ports::testing::InMemoryFullText;
    use storage_ports::{FullTextDoc, FullTextPort};
    use ukma_contracts::ScopeRef;

    /// ML-002: the declared analyzers are same-version reproducible.
    ///
    /// ML-B2 renamed the declared ids to describe the real tokenizer
    /// (`unicode-lower-v1` / `cjk-bigram-v1`); the test id keeps its original
    /// name (registry ids never change — §12 rule 7).
    ///
    /// 1. The tokenizer is pure: repeated runs over mixed zh/en/ja text
    ///    yield identical token sequences.
    /// 2. The FTS port under `cjk-bigram-v1` returns identical hits (id,
    ///    score, order) across repeated searches of one indexed corpus —
    ///    the same analyzer version gives reproducible results.
    /// 3. Analyzer versions keep separate indexes: a document indexed under
    ///    `cjk-bigram-v1` is invisible to `unicode-lower-v1`.
    #[test]
    fn ml002_icu_and_cjk_analyzers_are_same_version_reproducible() {
        let samples = [
            "订单已按序发货 order shipped 注文は順次発送された",
            "订单 order 注文",
            "The Order Shipped In Order",
            "a1b2 注文 mixed テスト test",
        ];
        for sample in samples {
            let first = tokenize(sample);
            for _ in 0..5 {
                assert_eq!(
                    tokenize(sample),
                    first,
                    "tokenizing {sample} must be reproducible"
                );
            }
        }

        let scope = ScopeRef {
            tenant_id: "tenant-a".to_string(),
            project_id: "project-a".to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        };
        let index = InMemoryFullText::new();
        let analyzers = index.analyzers();
        assert!(
            analyzers.contains(&"cjk-bigram-v1".to_string()),
            "{analyzers:?}"
        );
        assert!(
            analyzers.contains(&"unicode-lower-v1".to_string()),
            "{analyzers:?}"
        );

        // CJK word-segmented documents (jieba-style tokens, one per word)
        // under the `cjk-bigram-v1` namespace — the store's tokenizer is the
        // same lowercase + bigram pipeline for every namespace (ML-B2).
        let cjk = "cjk-bigram-v1";
        index
            .index(
                &scope,
                cjk,
                &FullTextDoc {
                    id: "d1".to_string(),
                    revision: "r1".to_string(),
                    fields: BTreeMap::from([(
                        "summary".to_string(),
                        "订单 已按序发货 order shipped".to_string(),
                    )]),
                },
            )
            .unwrap();
        index
            .index(
                &scope,
                cjk,
                &FullTextDoc {
                    id: "d2".to_string(),
                    revision: "r2".to_string(),
                    fields: BTreeMap::from([(
                        "summary".to_string(),
                        "注文 順次発送 された".to_string(),
                    )]),
                },
            )
            .unwrap();

        let first_hits = index.search(&scope, cjk, None, "订单", 10).unwrap();
        assert_eq!(first_hits.len(), 1, "{first_hits:?}");
        assert_eq!(first_hits[0].id, "d1");
        for _ in 0..3 {
            assert_eq!(
                index.search(&scope, cjk, None, "订单", 10).unwrap(),
                first_hits,
                "the same analyzer version must give reproducible hits"
            );
        }
        // A query in the other language matches only its own document.
        let ja_hits = index.search(&scope, cjk, None, "注文", 10).unwrap();
        assert_eq!(ja_hits.len(), 1, "{ja_hits:?}");
        assert_eq!(ja_hits[0].id, "d2");

        // Analyzer versions keep separate indexes.
        let other = index
            .search(&scope, "unicode-lower-v1", None, "订单", 10)
            .unwrap();
        assert!(
            other.is_empty(),
            "a document indexed under cjk-bigram-v1 must be invisible to unicode-lower-v1: {other:?}"
        );
    }
}
