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

/// The Matryoshka coarse space (FC-C2): a second per-kind HNSW collection at
/// the smallest registered Matryoshka dimension (256 of the 1024-d reference
/// space). Its vectors are the L2-renormalised leading prefixes of the full
/// vectors, so a query can recall a shortlist cheaply and the fine stage
/// re-scores exactly those ids at full dimension — the truncated stage never
/// ships as a final score (`truncation_status` semantics).
struct CoarseSpace {
    manager: VectorSpaceManager,
    dimension: usize,
}

/// Recall expansion of the coarse stage: the shortlist is this many times the
/// requested limit, so a coarse-rank miss does not automatically delete a
/// document from the answer (the fine stage still re-scores the whole
/// shortlist).
const COARSE_OVERFETCH: usize = 4;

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
    /// The Matryoshka coarse recall space (FC-C2), present only when the
    /// fine dimension is strictly larger than the coarse one and the coarse
    /// dimension is registered.
    coarse: Option<CoarseSpace>,
    /// The CJK analyser document text is tokenized with (FC-C4). `None` is
    /// the historical single-character granularity. The analyser must be set
    /// before documents are inserted and stay stable for their lifetime: a
    /// document's tokens are only comparable with a query's when both were
    /// produced by the same analyser, so [`Self::set_cjk_analyzer`] belongs
    /// immediately before a full [`Self::rebuild`].
    cjk_analyzer: Option<std::sync::Arc<dyn crate::search::CjkAnalyzer>>,
    /// Diacritic folding applied to document text before tokenization (ML-B7,
    /// `[language] folding`). Off by default: when off, tokens are produced
    /// exactly as before. When on, the index and the query path fold together
    /// so `café` meets `cafe`; the two must never diverge, so [`Self::set_fold`]
    /// belongs immediately before a full [`Self::rebuild`], like the analyser.
    fold: bool,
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
            coarse: None,
            cjk_analyzer: None,
            fold: false,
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

    /// Toggle diacritic folding for document text (ML-B7).
    ///
    /// Set this immediately before a full [`Self::rebuild`], like
    /// [`Self::set_cjk_analyzer`]: documents indexed with folding off carry
    /// unfolded tokens, and the query path must fold the same way for them to
    /// meet. Off by default — turning it on is a deployment decision.
    pub fn set_fold(&mut self, fold: bool) {
        self.fold = fold;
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
            profile_id: profile_id.clone(),
            dimension,
        });
        // FC-C2: the Matryoshka coarse space exists only when the fine
        // dimension is strictly larger than a registered coarse dimension.
        // For any other dimension the index stays single-stage (the caller's
        // `two_stage_vector_rank` answers `None` and the single-stage path
        // runs unchanged).
        if let Some(coarse_dimension) = embedding_engine::matryoshka::MATRYOSHKA_DIMENSIONS
            .iter()
            .copied()
            .find(|candidate| *candidate < dimension)
        {
            let mut coarse_manager = VectorSpaceManager::new();
            let coarse_profile = embedding_engine::ModelProfile {
                profile_id: format!("{profile_id}@matryoshka-{coarse_dimension}"),
                model_id: profile_id,
                model_revision: "1".to_string(),
                digest: String::new(),
                tokenizer_revision: "tok-1".to_string(),
                dimension: coarse_dimension,
                metric: Metric::Cosine,
                normalization: "l2".to_string(),
                language_support: vec!["*".to_string()],
                privacy_policy: embedding_engine::PrivacyPolicy::LocalOnly,
            };
            for kind in Kind::ALL {
                coarse_manager
                    .register(kind, coarse_profile.clone())
                    .map_err(|error| format!("register coarse {kind:?}: {error:?}"))?;
            }
            index.coarse = Some(CoarseSpace {
                manager: coarse_manager,
                dimension: coarse_dimension,
            });
        }
        Ok(index)
    }

    /// The coarse Matryoshka dimension when the index maintains a coarse
    /// recall space (FC-C2); `None` for single-stage indexes.
    pub fn coarse_dimension(&self) -> Option<usize> {
        self.coarse.as_ref().map(|space| space.dimension)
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

    /// The profile id the vector channel was built for (`None` when the
    /// vector channel is off). ML-B8: `rebuild_index` compares this against
    /// the service's active `embedding_profile` so a same-dimension model
    /// switch (e.g. `bge-m3-int8-1024` ↔ `qwen3-embedding-0.6b-int8-1024`)
    /// rebuilds instead of silently keeping the old profile's vectors.
    pub fn vector_profile_id(&self) -> Option<&str> {
        self.vectors.as_ref().map(|space| space.profile_id.as_str())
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
                self.coarse = fresh.coarse;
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
        // ML-B7: fold diacritics before tokenizing when enabled, so an accented
        // document meets a plain query. Off by default — tokens unchanged.
        let folded;
        let text_ref = if self.fold {
            folded = storage_ports::fold_diacritics(text);
            &folded
        } else {
            text
        };
        let tokens = tokenize_with(text_ref, self.cjk_analyzer.as_deref());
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
        // FC-C2: maintain the coarse recall space. A vector whose Matryoshka
        // prefix is degenerate (zero norm — refused by `truncate`) stays in
        // the fine space only: such a vector carries no direction to match on
        // at any dimension, so missing it from coarse recall is the honest
        // cost, not something to paper over with a fabricated prefix.
        let coarse_dimension = self.coarse.as_ref().map(|space| space.dimension);
        if let (Some(coarse), Some(vector), Some(coarse_dimension)) =
            (self.coarse.as_mut(), vector, coarse_dimension)
        {
            let kind = kind_to_vector_kind(kind);
            if let Ok(prefix) = embedding_engine::matryoshka_truncate(vector, coarse_dimension) {
                let _ = coarse.manager.insert(kind, id, &prefix, Vec::new());
            }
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
        if let Some(coarse) = self.coarse.as_mut() {
            coarse.manager.delete(kind_to_vector_kind(doc.kind), id);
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
        let fold = self.fold;
        doc.rank_fields = texts
            .iter()
            .filter(|text| !text.trim().is_empty())
            .map(|text| {
                // ML-B7: fold each rank-field text before tokenizing, matching
                // the `upsert` path so every indexed text folds the same way.
                let folded;
                let text_ref = if fold {
                    folded = storage_ports::fold_diacritics(text);
                    &folded
                } else {
                    *text
                };
                let tokens = tokenize_with(text_ref, analyzer.as_deref());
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

    /// Matryoshka two-stage vector ranking (FC-C2, FMA §10.3/§10.4).
    ///
    /// Stage 1 (coarse): the query is truncated to the coarse Matryoshka
    /// dimension (256) and recalled through the coarse HNSW space with a
    /// [`COARSE_OVERFETCH`] expansion. Stage 2 (fine): exactly the shortlisted
    /// ids are re-scored at the **full** dimension against their stored full
    /// vectors — the truncated stage never ships as a final score, which is
    /// what keeps `truncation_status`'s "requires local quality test" verdict
    /// off the wire: the quality-relevant score is always the full one.
    ///
    /// Returns `None` when this index is single-stage (no vector channel, or
    /// a dimension with no registered smaller Matryoshka prefix); the caller
    /// then keeps the single-stage [`Self::vector_rank`] path unchanged.
    pub fn two_stage_vector_rank(
        &self,
        query_vector: &[f32],
        candidates: &[String],
        limit: usize,
    ) -> Option<Vec<(String, f64)>> {
        let space = self.vectors.as_ref()?;
        let coarse = self.coarse.as_ref()?;
        if query_vector.len() != space.dimension {
            return None;
        }
        let coarse_prefix =
            embedding_engine::matryoshka_truncate(query_vector, coarse.dimension).ok()?;
        let allowed: BTreeSet<&str> = candidates.iter().map(String::as_str).collect();
        // Stage 1: coarse recall with the expansion factor.
        let recall = limit.saturating_mul(COARSE_OVERFETCH).max(limit);
        let mut shortlist: Vec<String> = Vec::new();
        for kind in Kind::ALL {
            if let Ok(hits) = coarse.manager.search(kind, &coarse_prefix, recall, None) {
                for hit in hits {
                    if allowed.contains(hit.id.as_str()) && !shortlist.contains(&hit.id) {
                        shortlist.push(hit.id);
                    }
                }
            }
        }
        // Stage 2: full-dimension re-score of the shortlist only. An id lives
        // in exactly one kind's collection; the scan finds it without the
        // caller having to know which.
        let mut ranked: Vec<(String, f64)> = Vec::new();
        for id in &shortlist {
            let Some(full) = Kind::ALL
                .iter()
                .filter_map(|kind| space.manager.vector(*kind, id))
                .next()
            else {
                continue;
            };
            let score: f64 = query_vector
                .iter()
                .zip(full.iter())
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum();
            ranked.push((id.clone(), score));
        }
        ranked.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.0.cmp(&right.0))
        });
        ranked.truncate(limit);
        Some(ranked)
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
        let coarse = self.coarse.take();
        let analyzer = self.cjk_analyzer.take();
        let generation = self.generation;
        let fold = self.fold;
        *self = Self::new();
        self.vectors = vectors;
        self.coarse = coarse;
        self.cjk_analyzer = analyzer;
        self.generation = generation;
        self.fold = fold;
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

/// Deterministic 1024-d unit vector: a shared 256-d Matryoshka prefix
/// pattern plus a per-document tail (FC-C2 tests).
#[cfg(test)]
fn doc_vector(prefix_id: u8, tail_id: u8) -> Vec<f32> {
    let mut vector = Vec::with_capacity(1024);
    for index in 0..256 {
        vector.push(if (index + usize::from(prefix_id)) % 7 == 0 {
            0.5
        } else {
            0.01
        });
    }
    for index in 0..768 {
        vector.push(if index % 5 == usize::from(tail_id) % 5 {
            0.4
        } else {
            0.02
        });
    }
    let norm: f32 = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    vector.iter().map(|x| x / norm).collect()
}

/// Deterministic query: the 256-d prefix pattern of `prefix_id` plus the
/// tail pattern of `tail_id` (same component counts as [`doc_vector`], so
/// query and document norms stay aligned and the comparison is about the
/// patterns, not a normalisation artefact).
#[cfg(test)]
fn query_vector(prefix_id: u8, tail_id: u8) -> Vec<f32> {
    let mut vector = Vec::with_capacity(1024);
    for index in 0..256 {
        vector.push(if (index + usize::from(prefix_id)) % 7 == 0 {
            0.5
        } else {
            0.0
        });
    }
    for index in 0..768 {
        vector.push(if index % 5 == usize::from(tail_id) % 5 {
            0.4
        } else {
            0.0
        });
    }
    let norm: f32 = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    vector.iter().map(|x| x / norm).collect()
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

    // ---- FC-C2: Matryoshka two-stage retrieval ----

    #[test]
    fn a_1024_dim_index_maintains_the_256_dim_coarse_space() {
        let index = MemoryIndex::with_vectors("bge-m3-int8-1024", 1024).unwrap();
        assert_eq!(index.coarse_dimension(), Some(256));
        assert_eq!(index.vector_dimension(), 1024);
    }

    #[test]
    fn a_dimension_without_a_smaller_registered_prefix_stays_single_stage() {
        // 384 (bge-small) is not a registered Matryoshka dimension and 256 is
        // the only smaller one — but 256 < 384 IS registered, so a 384 index
        // does get a coarse space; 256 itself has none.
        let index = MemoryIndex::with_vectors("bge-small-384", 256).unwrap();
        assert_eq!(index.coarse_dimension(), None);
        let query = doc_vector(1, 0);
        assert_eq!(
            index.two_stage_vector_rank(&query, &["a".to_string()], 4),
            None,
            "a single-stage index must answer None so the caller keeps its path"
        );
    }

    #[test]
    fn two_stage_scores_come_from_the_full_dimension_not_the_truncated_prefix() {
        let mut index = MemoryIndex::with_vectors("bge-m3-int8-1024", 1024).unwrap();
        // a and b share the 256-d prefix (coarse tie); a matches the query
        // tail, b does not (fine distinguishes them). tail ids 0 and 1 carry
        // the same component count, so the norms align and the fine score is
        // about the patterns, not a normalisation artefact.
        index.upsert(
            "a",
            MemoryKind::Episodic,
            "t",
            "p",
            "alpha",
            Some(&doc_vector(1, 0)),
        );
        index.upsert(
            "b",
            MemoryKind::Episodic,
            "t",
            "p",
            "beta",
            Some(&doc_vector(1, 1)),
        );
        let candidates = vec!["a".to_string(), "b".to_string()];
        let ranked = index
            .two_stage_vector_rank(&query_vector(1, 0), &candidates, 4)
            .expect("two-stage path");
        assert_eq!(ranked[0].0, "a", "the full-dimension winner must lead");
        // The score is the full-dimension dot, equal to the single-stage score.
        let single = index.vector_rank(&query_vector(1, 0), &candidates, 4);
        let single_a = single.iter().find(|(id, _)| id == "a").map(|(_, s)| *s);
        assert!(
            (ranked[0].1 - single_a.unwrap()).abs() < 1e-5,
            "two-stage score {} must equal the full-dimension score {}",
            ranked[0].1,
            single_a.unwrap()
        );
    }

    #[test]
    fn remove_takes_a_document_out_of_both_spaces() {
        let mut index = MemoryIndex::with_vectors("bge-m3-int8-1024", 1024).unwrap();
        index.upsert(
            "a",
            MemoryKind::Episodic,
            "t",
            "p",
            "alpha",
            Some(&doc_vector(1, 0)),
        );
        index.remove("a");
        let candidates = vec!["a".to_string()];
        let ranked = index
            .two_stage_vector_rank(&query_vector(1, 0), &candidates, 4)
            .expect("two-stage path");
        assert!(
            ranked.is_empty(),
            "a removed id must not survive in the coarse space"
        );
    }

    #[test]
    fn a_zero_prefix_vector_stays_fine_only_and_is_never_fabricated_into_coarse() {
        let mut index = MemoryIndex::with_vectors("bge-m3-int8-1024", 1024).unwrap();
        // Zero 256-d prefix, non-zero tail: `truncate` refuses it, so the
        // document exists in the fine space only — an honest coarse-recall
        // miss, not a fabricated prefix.
        let mut vector = vec![0.0f32; 1024];
        vector[500] = 1.0;
        index.upsert("z", MemoryKind::Episodic, "t", "p", "zeta", Some(&vector));
        let candidates = vec!["z".to_string()];
        let ranked = index
            .two_stage_vector_rank(&query_vector(1, 0), &candidates, 4)
            .expect("two-stage path");
        assert!(
            ranked.is_empty(),
            "a degenerate prefix must not be papered over"
        );
        // The fine space still holds it (single stage can still find it).
        assert!(!index.vector_rank(&vector, &candidates, 4).is_empty());
    }
}
