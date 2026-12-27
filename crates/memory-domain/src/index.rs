//! Incremental retrieval index (ADR-071, M9-S02).
//!
//! The previous implementation rebuilt a BM25 index over the whole corpus and
//! re-embedded every document on **every query** (O(N) per request). This module
//! keeps a postings-driven inverted index and a per-kind HNSW, so a query costs
//! O(matches) for the lexical channel and one query embedding for the vector
//! channel.
//!
//! Invariants (ADR-071):
//! - a reader never observes a half-built generation: [`MemoryIndex::generation`]
//!   only advances when a rebuild finishes;
//! - the index never holds data the canonical records do not: it is a derived
//!   projection, rebuilt from the items after a restart;
//! - `MAX_CANDIDATES` bounds *matches*, not the corpus.

use std::collections::{BTreeMap, BTreeSet};

use embedding_engine::{Kind, VectorSpaceManager};
use retrieval_engine::hnsw::HnswHit;
use retrieval_engine::Bm25Stats;
use storage_ports::Metric;

use crate::domain::MemoryKind;
use crate::search::{tokenize_with, MAX_CANDIDATES};

/// One indexed document.
#[derive(Debug, Clone, PartialEq)]
struct IndexedDoc {
    tenant_id: String,
    project_id: String,
    kind: MemoryKind,
    /// Token length, for BM25 length normalisation.
    len: usize,
    /// Term frequencies.
    term_freqs: BTreeMap<String, u32>,
    /// Per-language rank fields (token length + term frequencies), §5.2.5.
    /// BM25 ranks over the *maximum* of these fields, so a translated claim
    /// is scored by its best language match instead of a concatenated blend.
    /// Empty means `(len, term_freqs)` is the only rank field — the
    /// pre-existing behaviour for documents without translations.
    rank_fields: Vec<RankField>,
}

/// One language variant's BM25 rank field (§5.2.5).
#[derive(Debug, Clone, PartialEq)]
struct RankField {
    /// Token length of this variant, for length normalisation.
    len: usize,
    /// Term frequencies of this variant.
    term_freqs: BTreeMap<String, u32>,
}

/// Per-kind vector index with the profile it was built for.
struct VectorSpace {
    manager: VectorSpaceManager,
    profile_id: String,
    dimension: usize,
}

/// The memory retrieval index.
///
/// Documents are partitioned by `(tenant, project)` for candidate filtering:
/// a query only ever considers partitions the caller may see, so a cross-tenant
/// search cannot even observe the presence of another tenant's documents.
pub struct MemoryIndex {
    docs: BTreeMap<String, IndexedDoc>,
    postings: BTreeMap<String, BTreeSet<String>>,
    doc_freq: BTreeMap<String, usize>,
    total_len: usize,
    generation: u64,
    vectors: Option<VectorSpace>,
    /// The CJK analyser document text is tokenized with (FC-C4). `None` is
    /// the historical single-character granularity. The analyser must be set
    /// before documents are inserted and stay stable for their lifetime: a
    /// document's tokens are only comparable with a query's when both were
    /// produced by the same analyser, so [`Self::set_cjk_analyzer`] belongs
    /// immediately before a full [`Self::rebuild`].
    cjk_analyzer: Option<std::sync::Arc<dyn crate::search::CjkAnalyzer>>,
}

impl std::fmt::Debug for MemoryIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryIndex")
            .field("docs", &self.docs.len())
            .field("terms", &self.postings.len())
            .field("generation", &self.generation)
            .field("vectors", &self.vectors.is_some())
            .finish()
    }
}

impl Default for MemoryIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryIndex {
    /// Empty, lexical-only index.
    pub fn new() -> Self {
        Self {
            docs: BTreeMap::new(),
            postings: BTreeMap::new(),
            doc_freq: BTreeMap::new(),
            total_len: 0,
            generation: 0,
            vectors: None,
            cjk_analyzer: None,
        }
    }

    /// Set the CJK analyser used to tokenize document text (FC-C4).
    ///
    /// Set this immediately before a full [`Self::rebuild`]: documents already
    /// indexed were tokenized with the previous analyser (or the
    /// single-character default), and mixing analysers inside one index makes
    /// their tokens incomparable.
    pub fn set_cjk_analyzer(
        &mut self,
        analyzer: Option<std::sync::Arc<dyn crate::search::CjkAnalyzer>>,
    ) {
        self.cjk_analyzer = analyzer;
    }

    /// Empty index that also maintains one HNSW collection per memory kind.
    ///
    /// Every kind is registered with the same profile, because one embedder
    /// produces one vector space (ADR-071).
    pub fn with_vectors(profile_id: impl Into<String>, dimension: usize) -> Result<Self, String> {
        let profile_id = profile_id.into();
        let mut manager = VectorSpaceManager::new();
        let profile = embedding_engine::ModelProfile {
            profile_id: profile_id.clone(),
            model_id: profile_id.clone(),
            model_revision: "1".to_string(),
            digest: String::new(),
            tokenizer_revision: "tok-1".to_string(),
            dimension,
            metric: Metric::Cosine,
            normalization: "l2".to_string(),
            language_support: vec!["*".to_string()],
            privacy_policy: embedding_engine::PrivacyPolicy::LocalOnly,
        };
        for kind in Kind::ALL {
            manager
                .register(kind, profile.clone())
                .map_err(|error| format!("register {kind:?}: {error:?}"))?;
        }
        let mut index = Self::new();
        index.vectors = Some(VectorSpace {
            manager,
            profile_id,
            dimension,
        });
        Ok(index)
    }

    /// Generation token; advances only when the whole index is rebuilt.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Number of indexed documents.
    pub fn len(&self) -> usize {
        self.docs.len()
    }

    /// Whether the index holds nothing.
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Whether the vector channel is available.
    pub fn has_vectors(&self) -> bool {
        self.vectors.is_some()
    }

    /// Registered vector dimension (`0` when the vector channel is off).
    pub fn vector_dimension(&self) -> usize {
        self.vectors
            .as_ref()
            .map(|space| space.dimension)
            .unwrap_or(0)
    }

    /// Drop everything. The generation advances so readers can tell.
    pub fn clear(&mut self) {
        let profile = self
            .vectors
            .as_ref()
            .map(|space| (space.profile_id.clone(), space.dimension));
        let analyzer = self.cjk_analyzer.take();
        *self = Self::new();
        self.cjk_analyzer = analyzer;
        if let Some((profile_id, dimension)) = profile {
            if let Ok(fresh) = Self::with_vectors(profile_id, dimension) {
                self.vectors = fresh.vectors;
            }
        }
        self.generation += 1;
    }

    /// Insert or replace one document (idempotent on `id`).
    pub fn upsert(
        &mut self,
        id: &str,
        kind: MemoryKind,
        tenant_id: &str,
        project_id: &str,
        text: &str,
        vector: Option<&[f32]>,
    ) {
        self.remove(id);
        let tokens = tokenize_with(text, self.cjk_analyzer.as_deref());
        let mut term_freqs: BTreeMap<String, u32> = BTreeMap::new();
        for token in &tokens {
            *term_freqs.entry(token.clone()).or_insert(0) += 1;
        }
        for term in term_freqs.keys() {
            self.postings
                .entry(term.clone())
                .or_default()
                .insert(id.to_string());
            *self.doc_freq.entry(term.clone()).or_insert(0) += 1;
        }
        self.total_len += tokens.len();
        self.docs.insert(
            id.to_string(),
            IndexedDoc {
                tenant_id: tenant_id.to_string(),
                project_id: project_id.to_string(),
                kind,
                len: tokens.len(),
                term_freqs,
                rank_fields: Vec::new(),
            },
        );
        if let (Some(space), Some(vector)) = (self.vectors.as_mut(), vector) {
            let kind = kind_to_vector_kind(kind);
            let _ = space.manager.insert(kind, id, vector, Vec::new());
        }
    }

    /// Remove one document (no-op when absent).
    pub fn remove(&mut self, id: &str) {
        let Some(doc) = self.docs.remove(id) else {
            return;
        };
        for term in doc.term_freqs.keys() {
            if let Some(ids) = self.postings.get_mut(term) {
                ids.remove(id);
                if ids.is_empty() {
                    self.postings.remove(term);
                }
            }
            if let Some(count) = self.doc_freq.get_mut(term) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.doc_freq.remove(term);
                }
            }
        }
        self.total_len = self.total_len.saturating_sub(doc.len);
        if let Some(space) = self.vectors.as_mut() {
            space.manager.delete(kind_to_vector_kind(doc.kind), id);
        }
    }

    /// Attach per-language rank fields to one document (§5.2.5).
    ///
    /// Each text becomes one BM25 rank field; scoring takes the *maximum*
    /// over the fields, so a translated claim is ranked by its best language
    /// match. An empty or all-blank list leaves the document on its single
    /// concatenated field (the pre-existing behaviour). Documents that are
    /// not indexed are ignored.
    pub fn set_rank_fields(&mut self, id: &str, texts: &[&str]) {
        let Some(doc) = self.docs.get_mut(id) else {
            return;
        };
        // Clone the analyzer handle up front: `doc` mutably borrows
        // `self.docs` for the whole assignment below.
        let analyzer = self.cjk_analyzer.clone();
        doc.rank_fields = texts
            .iter()
            .filter(|text| !text.trim().is_empty())
            .map(|text| {
                let tokens = tokenize_with(text, analyzer.as_deref());
                let mut term_freqs: BTreeMap<String, u32> = BTreeMap::new();
                for token in &tokens {
                    *term_freqs.entry(token.clone()).or_insert(0) += 1;
                }
                RankField {
                    len: tokens.len(),
                    term_freqs,
                }
            })
            .collect();
    }

    /// Corpus statistics (for BM25 scoring).
    pub fn stats(&self) -> Bm25Stats {
        Bm25Stats {
            doc_count: self.docs.len(),
            total_len: self.total_len,
            doc_freq: self.doc_freq.clone(),
        }
    }

    /// Candidate ids that contain at least one query term, in id order.
    ///
    /// Filtering is by partition (`tenant_id`, optional `project_id`) so a
    /// caller never sees another partition's matches. The result is capped at
    /// [`MAX_CANDIDATES`]; exceeding the cap is reported by the caller, never
    /// silently truncated (ADR-071).
    pub fn candidates(
        &self,
        query_tokens: &[String],
        tenant_id: &str,
        project_id: Option<&str>,
    ) -> (Vec<String>, bool) {
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for token in query_tokens {
            if let Some(postings) = self.postings.get(token) {
                for id in postings {
                    if let Some(doc) = self.docs.get(id) {
                        if doc.tenant_id != tenant_id {
                            continue;
                        }
                        if let Some(project) = project_id {
                            if doc.project_id != project {
                                continue;
                            }
                        }
                        ids.insert(id.as_str());
                        if ids.len() > MAX_CANDIDATES {
                            return (Vec::new(), true);
                        }
                    }
                }
            }
        }
        (ids.into_iter().map(str::to_string).collect(), false)
    }

    /// Candidate ids that contain at least one query term, filtered by an
    /// arbitrary partition predicate (used by `memory.search.namespaces`).
    ///
    /// Same budget contract as [`Self::candidates`]: the cap is reported, never
    /// silently truncated.
    pub fn candidates_multi(
        &self,
        query_tokens: &[String],
        include: &dyn Fn(&str, &str) -> bool,
    ) -> (Vec<String>, bool) {
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for token in query_tokens {
            if let Some(postings) = self.postings.get(token) {
                for id in postings {
                    if let Some(doc) = self.docs.get(id) {
                        if !include(&doc.tenant_id, &doc.project_id) {
                            continue;
                        }
                        ids.insert(id.as_str());
                        if ids.len() > MAX_CANDIDATES {
                            return (Vec::new(), true);
                        }
                    }
                }
            }
        }
        (ids.into_iter().map(str::to_string).collect(), false)
    }

    /// BM25 over the postings of the query terms only.
    ///
    /// A document with per-language rank fields (§5.2.5) is scored by the
    /// *maximum* over its fields, each with its own length normalisation; a
    /// document without them scores on its single concatenated field.
    ///
    /// Returns `(id, score)` best first, ties broken by id for determinism.
    pub fn bm25_rank(
        &self,
        query_tokens: &[String],
        candidates: &[String],
        limit: usize,
    ) -> Vec<(String, f64)> {
        let stats = self.stats();
        let mut scored: Vec<(String, f64)> = candidates
            .iter()
            .filter_map(|id| {
                let doc = self.docs.get(id)?;
                let score = if doc.rank_fields.is_empty() {
                    stats.score(query_tokens, &doc.term_freqs, doc.len)
                } else {
                    doc.rank_fields
                        .iter()
                        .map(|field| stats.score(query_tokens, &field.term_freqs, field.len))
                        .fold(0.0, f64::max)
                };
                (score > 0.0).then(|| (id.clone(), score))
            })
            .collect();
        scored.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.0.cmp(&right.0))
        });
        scored.truncate(limit);
        scored
    }

    /// Per-kind HNSW search with one query vector.
    pub fn vector_rank(
        &self,
        query_vector: &[f32],
        candidates: &[String],
        limit: usize,
    ) -> Vec<(String, f64)> {
        let Some(space) = self.vectors.as_ref() else {
            return Vec::new();
        };
        if query_vector.len() != space.dimension {
            return Vec::new();
        }
        let allowed: BTreeSet<&str> = candidates.iter().map(String::as_str).collect();
        let mut hits: Vec<HnswHit> = Vec::new();
        for kind in Kind::ALL {
            if let Ok(found) = space.manager.search(kind, query_vector, limit, None) {
                hits.extend(found);
            }
        }
        let mut ranked: Vec<(String, f64)> = hits
            .into_iter()
            .filter(|hit| allowed.contains(hit.id.as_str()))
            .map(|hit| (hit.id, hit.score))
            .collect();
        ranked.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.0.cmp(&right.0))
        });
        ranked.truncate(limit);
        ranked
    }

    /// Rebuild the whole index from canonical documents.
    ///
    /// The generation advances exactly once, after the last insert, so no reader
    /// can observe a partial rebuild (ADR-071).
    pub fn rebuild<'a, I>(&mut self, documents: I)
    where
        I: IntoIterator<
            Item = (
                &'a str,
                MemoryKind,
                &'a str,
                &'a str,
                &'a str,
                Option<&'a [f32]>,
            ),
        >,
    {
        let vectors = self.vectors.take();
        let analyzer = self.cjk_analyzer.take();
        let generation = self.generation;
        *self = Self::new();
        self.vectors = vectors;
        self.cjk_analyzer = analyzer;
        self.generation = generation;
        for (id, kind, tenant_id, project_id, text, vector) in documents {
            self.upsert(id, kind, tenant_id, project_id, text, vector);
        }
        self.generation += 1;
    }
}

fn kind_to_vector_kind(kind: MemoryKind) -> Kind {
    match kind {
        MemoryKind::Working => Kind::Working,
        MemoryKind::Episodic => Kind::Episodic,
        MemoryKind::Semantic => Kind::Semantic,
        MemoryKind::Procedural => Kind::Procedural,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::tokenize;

    fn index() -> MemoryIndex {
        MemoryIndex::new()
    }

    #[test]
    fn upsert_is_idempotent_and_remove_restores_the_stats() {
        let mut index = index();
        index.upsert("a", MemoryKind::Episodic, "t", "p", "alpha beta", None);
        index.upsert("a", MemoryKind::Episodic, "t", "p", "alpha beta", None);
        assert_eq!(index.len(), 1);
        assert_eq!(index.stats().doc_count, 1);
        assert_eq!(index.stats().total_len, 2);

        index.remove("a");
        assert!(index.is_empty());
        assert_eq!(index.stats().total_len, 0);
        assert!(index.stats().doc_freq.is_empty());
        assert!(index.postings.is_empty());
    }

    #[test]
    fn candidates_are_partition_scoped() {
        let mut index = index();
        index.upsert(
            "mine",
            MemoryKind::Episodic,
            "tenant-a",
            "p1",
            "shared term",
            None,
        );
        index.upsert(
            "other",
            MemoryKind::Episodic,
            "tenant-b",
            "p1",
            "shared term",
            None,
        );
        let tokens = tokenize("shared");
        let (ids, overflow) = index.candidates(&tokens, "tenant-a", None);
        assert!(!overflow);
        assert_eq!(ids, vec!["mine".to_string()]);
        let (ids, _) = index.candidates(&tokens, "tenant-a", Some("p2"));
        assert!(ids.is_empty(), "another project must not match");
    }

    #[test]
    fn bm25_ranks_the_matching_document_first() {
        let mut index = index();
        index.upsert(
            "a",
            MemoryKind::Episodic,
            "t",
            "p",
            "sqlite wal durability",
            None,
        );
        index.upsert(
            "b",
            MemoryKind::Episodic,
            "t",
            "p",
            "postgres replication",
            None,
        );
        index.upsert("c", MemoryKind::Episodic, "t", "p", "unrelated prose", None);
        let tokens = tokenize("sqlite");
        let (candidates, _) = index.candidates(&tokens, "t", None);
        let ranked = index.bm25_rank(&tokens, &candidates, 10);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].0, "a");
    }

    #[test]
    fn rank_fields_score_by_the_maximum_variant_not_a_concatenated_blend() {
        let mut index = index();
        // The recall field stays the concatenation: the zh query finds the
        // document through the postings either way.
        index.upsert(
            "a",
            MemoryKind::Episodic,
            "t",
            "p",
            "the sky is blue 天空是蓝色的",
            None,
        );
        index.upsert("b", MemoryKind::Episodic, "t", "p", "天空非常蓝", None);
        let zh_tokens = tokenize("天空");
        let (candidates, _) = index.candidates(&zh_tokens, "t", None);
        assert_eq!(candidates.len(), 2, "postings recall the concatenation");

        // Without rank fields, "a" is diluted by its longer blended field.
        let blended = index.bm25_rank(&zh_tokens, &candidates, 10);
        let blended_a = blended.iter().find(|(id, _)| id == "a").unwrap().1;
        let blended_b = blended.iter().find(|(id, _)| id == "b").unwrap().1;
        assert!(
            blended_b > blended_a,
            "the blend must dilute the translated doc: {blended_b} > {blended_a}"
        );

        // §5.2.5: with per-language rank fields, "a" scores on its best
        // variant (the zh field alone), not the blend.
        index.set_rank_fields("a", &["the sky is blue", "天空是蓝色的"]);
        let ranked = index.bm25_rank(&zh_tokens, &candidates, 10);
        let ranked_a = ranked.iter().find(|(id, _)| id == "a").unwrap().1;
        assert!(
            ranked_a > blended_a,
            "the max over variants must beat the blend: {ranked_a} > {blended_a}"
        );
        // The score equals the zh variant's own field score under the same
        // corpus statistics: same terms, its own length normalisation, no
        // English dilution.
        let stats = index.stats();
        let zh_field = &index.docs["a"].rank_fields[1];
        let expected = stats.score(&zh_tokens, &zh_field.term_freqs, zh_field.len);
        assert!(
            (ranked_a - expected).abs() < 1e-12,
            "the max field is the variant's own score: {ranked_a} vs {expected}"
        );
    }

    #[test]
    fn rank_fields_without_translations_keep_the_single_field_path() {
        let mut index = index();
        index.upsert("a", MemoryKind::Episodic, "t", "p", "alpha beta", None);
        // An empty field list is a no-op: the document keeps its one field.
        index.set_rank_fields("a", &[]);
        index.set_rank_fields("missing", &["ghost"]);
        let tokens = tokenize("alpha");
        let (candidates, _) = index.candidates(&tokens, "t", None);
        let ranked = index.bm25_rank(&tokens, &candidates, 10);
        assert_eq!(ranked.len(), 1);
        assert!(ranked[0].1 > 0.0);
    }

    /// A stub analyser splitting CJK runs into words (the real dictionary
    /// analyser lives in a higher layer; the domain only owns the seam).
    struct WordAnalyzer;

    impl crate::search::CjkAnalyzer for WordAnalyzer {
        fn analyze(&self, run: &str) -> Vec<String> {
            // Deterministic stand-in: split the run in half.
            let mid = run.chars().count() / 2;
            let characters: Vec<char> = run.chars().collect();
            vec![
                characters[..mid].iter().collect::<String>(),
                characters[mid..].iter().collect::<String>(),
            ]
        }
    }

    #[test]
    fn the_index_tokenizes_documents_with_the_attached_analyzer() {
        let mut index = MemoryIndex::new();
        index.set_cjk_analyzer(Some(std::sync::Arc::new(WordAnalyzer)));
        // "學習方式" (4 chars) becomes two word units, not four characters.
        index.upsert("a", MemoryKind::Episodic, "t", "p", "學習方式", None);
        let word_tokens = crate::search::tokenize_with("學習方式", Some(&WordAnalyzer));
        assert_eq!(word_tokens, vec!["學習".to_string(), "方式".to_string()]);
        let (candidates, _) = index.candidates(&word_tokens, "t", None);
        assert_eq!(
            candidates,
            vec!["a".to_string()],
            "the word unit must match"
        );
        // A character-level query does NOT match the word-tokenized document:
        // the analyser is part of the index's tokenization contract. The
        // characters are taken from the same run so the mismatch is about
        // granularity, not about different code points.
        let run = "學習方式";
        let char_tokens: Vec<String> = run.chars().take(2).map(|c| c.to_string()).collect();
        let (candidates, _) = index.candidates(&char_tokens, "t", None);
        assert!(candidates.is_empty(), "granularity must be consistent");
    }

    #[test]
    fn the_default_index_keeps_single_character_granularity() {
        let mut index = MemoryIndex::new();
        index.upsert("a", MemoryKind::Episodic, "t", "p", "學習方式", None);
        let run = "學習方式";
        let char_tokens: Vec<String> = run.chars().take(2).map(|c| c.to_string()).collect();
        let (candidates, _) = index.candidates(&char_tokens, "t", None);
        assert_eq!(candidates, vec!["a".to_string()]);
    }

    #[test]
    fn generations_only_advance_on_rebuild() {
        let mut index = index();
        let initial = index.generation();
        index.upsert("a", MemoryKind::Episodic, "t", "p", "alpha", None);
        assert_eq!(
            index.generation(),
            initial,
            "incremental upserts do not publish"
        );

        index.rebuild([("a", MemoryKind::Episodic, "t", "p", "alpha", None)]);
        assert_eq!(index.generation(), initial + 1);
    }

    #[test]
    fn oversized_match_sets_are_reported_not_truncated() {
        let mut index = index();
        for n in 0..=MAX_CANDIDATES {
            index.upsert(
                &format!("id-{n}"),
                MemoryKind::Episodic,
                "t",
                "p",
                "common",
                None,
            );
        }
        let tokens = tokenize("common");
        let (ids, overflow) = index.candidates(&tokens, "t", None);
        assert!(overflow, "the cap must be reported");
        assert!(ids.is_empty());
    }
}
