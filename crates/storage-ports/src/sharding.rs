//! Language sharding of the vector space (FC-D1, FMA §10.4).
//!
//! The reference deployment partitions vectors into
//! [`DEFAULT_LANGUAGE_SHARD_COUNT`] logical language shards. This module is
//! the *routing contract*: a pure, deterministic mapping from a language tag
//! to a shard index, shared by the vector-port shard declaration, the storage
//! router's query routing and the memory domain's shard accounting — so no
//! layer can drift into a second, incompatible sharding rule.
//!
//! The mapping is a stable FNV-1a over the tag bytes: the same language
//! always routes to the same shard on every layer and every process, and the
//! index is always in `0..shard_count`. `None` (no language signal) routes to
//! shard 0 — the deterministic home for language-agnostic vectors — never to
//! a random or "all shards" answer, which would make the shard set a moving
//! target.
//!
//! This module also holds [`ShardedVectorStore`], the *physical* partition:
//! a composable `VectorPort` that spreads vectors across N real sub-stores by
//! the same routing rule. Writes land in exactly one shard (partitioning is a
//! physical fact, not a naming convention); reads fan out and merge, so the
//! sharded store returns the same results as an unsharded one — partitioning
//! changes where bytes live, never what a query can see.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::{PortResult, StorageError};
use crate::ports::{EmbeddingProfile, Metric, VectorHit, VectorItem, VectorPort};
use crate::validate_scope;
use ukma_contracts::ScopeRef;

/// Reference number of logical language shards (FMA §10.4).
pub const DEFAULT_LANGUAGE_SHARD_COUNT: usize = 4;

/// The `VectorItem` metadata key that carries the item's language tag for
/// shard routing (FC-D1). An item without the key routes like the `None`
/// language: shard 0.
pub const LANGUAGE_METADATA_KEY: &str = "ukma.language";

/// FNV-1a offset basis (64-bit).
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a prime (64-bit).
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Normalise a BCP-47-style tag for comparison and routing (ML-A2).
///
/// The normalisation is deliberately shallow — trim, lowercase, `_` → `-` —
/// because a tag's *identity* for filtering and sharding is its byte content:
/// `zh-Hant`, `zh-hant` and `zh_hant` name the same language and must not
/// filter to different record sets or hash to different shards. Subtag order
/// and case distinctions beyond ASCII casing are **not** canonicalised (a
/// full BCP-47 canonicaliser is out of scope; the shallow rule is the
/// contract). An all-whitespace tag normalises to the empty string, which
/// callers treat as "no language".
pub fn normalize_language_tag(tag: &str) -> String {
    tag.trim()
        .chars()
        .map(|c| {
            if c == '_' {
                '-'
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        })
        .collect()
}

/// The shard index a language tag routes to, in `0..shard_count`.
///
/// The tag is normalised ([`normalize_language_tag`]) before hashing, so
/// case and separator spelling cannot split one language across shards
/// (ML-A2). `None` is the no-language-signal case and routes to shard 0; an
/// empty (or all-whitespace) tag normalises to the empty string and takes
/// the same shard-0 home (2027-01-01 fix: the normalisation contract already
/// says an empty tag is "no language" — routing it by a hash of "" put a
/// metadata-less-signal item on a non-zero shard). A `shard_count` of 0 is
/// refused with `None` — there is no shard to route to, and returning an
/// index into an empty shard set would be a fabrication.
pub fn language_shard(language: Option<&str>, shard_count: usize) -> Option<usize> {
    if shard_count == 0 {
        return None;
    }
    let Some(tag) = language else {
        return Some(0);
    };
    let tag = normalize_language_tag(tag);
    if tag.is_empty() {
        return Some(0);
    }
    let mut hash = FNV_OFFSET;
    for byte in tag.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    Some((hash % shard_count as u64) as usize)
}

/// A physically partitioned `VectorPort` (FC-D1): vectors are spread across
/// `shards.len()` real sub-stores by [`language_shard`], so `shard_count()`
/// reports a physical fact the storage router can validate a deployment
/// declaration against.
///
/// Semantics preserved by design:
/// - **writes** route per item: each vector lands in exactly one sub-store
///   (the one its `ukma.language` metadata maps to; absent → shard 0);
/// - **searches** fan out to every shard and merge, so a query sees the same
///   result set an unsharded store would return — partitioning is a storage
///   layout, never a visibility boundary (a deployment that wants
///   language-scoped visibility filters explicitly, it does not get it for
///   free and does not silently lose cross-shard hits);
/// - **deletes** fan out: the routing table would be a second source of truth
///   about where an item lives; the fan-out is the honest answer.
pub struct ShardedVectorStore {
    shards: Vec<Arc<dyn VectorPort>>,
}

impl ShardedVectorStore {
    /// Build a sharded store over non-empty `shards`.
    ///
    /// An empty shard list is refused: there would be nowhere to route and
    /// nothing to answer — never a store that silently accepts and loses.
    pub fn new(shards: Vec<Arc<dyn VectorPort>>) -> PortResult<Self> {
        if shards.is_empty() {
            return Err(StorageError::InvalidArgument {
                field: "shards",
                reason: "a sharded vector store needs at least one physical shard".to_string(),
            });
        }
        Ok(Self { shards })
    }
}

impl VectorPort for ShardedVectorStore {
    fn shard_count(&self) -> usize {
        self.shards.len()
    }

    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        // Every shard holds the same profile: the vector space is one logical
        // profile partitioned physically, not per-shard profiles.
        for shard in &self.shards {
            shard.declare_profile(scope, profile)?;
        }
        Ok(())
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        // Read from the first shard that knows it; all shards carry identical
        // declarations, so the first answer is the answer.
        for shard in &self.shards {
            if let Some(profile) = shard.profile(scope, profile_id)? {
                return Ok(Some(profile));
            }
        }
        Ok(None)
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        validate_scope(scope)?;
        // Route per item: group by destination shard, each shard receives
        // only its own slice, so the partition is physical (a shard's store
        // genuinely never sees the other languages' vectors).
        let mut slices: Vec<Vec<VectorItem>> = vec![Vec::new(); self.shards.len()];
        for item in items {
            let language = item.metadata.get(LANGUAGE_METADATA_KEY).map(String::as_str);
            let home = language_shard(language, self.shards.len()).ok_or_else(|| {
                StorageError::InvalidArgument {
                    field: "shards",
                    reason: "the sharded store has no shards".to_string(),
                }
            })?;
            slices[home].push(item.clone());
        }
        for (index, shard) in self.shards.iter().enumerate() {
            if !slices[index].is_empty() {
                shard.upsert(scope, profile_id, &slices[index])?;
            }
        }
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        for shard in &self.shards {
            shard.delete(scope, profile_id, id)?;
        }
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        validate_scope(scope)?;
        // RM-C6: `score` is a similarity for cosine/dot (higher is better)
        // and a DISTANCE for L2 (lower is better) — the convention every
        // concrete `VectorPort` sorts by. Merging with one fixed direction
        // put the farthest vectors first under L2 and let `truncate(k)` drop
        // the real neighbours.
        let metric = self
            .profile(scope, profile_id)?
            .map(|profile| profile.metric)
            .ok_or_else(|| StorageError::ModelProfileMismatch {
                detail: format!("profile `{profile_id}` is not declared in scope"),
            })?;
        let mut merged: Vec<VectorHit> = Vec::new();
        for shard in &self.shards {
            merged.extend(shard.search(scope, profile_id, query, k, filter)?);
        }
        merged.sort_by(|left, right| {
            let ordering = match metric {
                Metric::L2 => left.score.partial_cmp(&right.score),
                _ => right.score.partial_cmp(&left.score),
            };
            ordering
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.id.cmp(&right.id))
        });
        merged.truncate(k);
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Positive: the mapping is deterministic and always in range.
    #[test]
    fn routing_is_deterministic_and_in_range() {
        for tag in ["en", "zh-Hant", "ja", "de", "und-Latn", ""] {
            let first = language_shard(Some(tag), DEFAULT_LANGUAGE_SHARD_COUNT);
            for _ in 0..10 {
                assert_eq!(
                    first,
                    language_shard(Some(tag), DEFAULT_LANGUAGE_SHARD_COUNT)
                );
            }
            let shard = first.expect("non-zero shard count");
            assert!(shard < DEFAULT_LANGUAGE_SHARD_COUNT, "tag {tag} -> {shard}");
        }
    }

    /// Boundary: no language signal routes to shard 0, never randomly.
    #[test]
    fn the_absent_language_routes_to_shard_zero() {
        assert_eq!(language_shard(None, DEFAULT_LANGUAGE_SHARD_COUNT), Some(0));
        // A single shard holds everything.
        assert_eq!(language_shard(Some("en"), 1), Some(0));
        assert_eq!(language_shard(None, 1), Some(0));
    }

    /// Positive (ML-A2): the normalisation is shallow and stable.
    #[test]
    fn the_normalisation_trims_lowercases_and_unifies_separators() {
        assert_eq!(normalize_language_tag("  zh-Hant "), "zh-hant");
        assert_eq!(normalize_language_tag("zh_hant"), "zh-hant");
        assert_eq!(normalize_language_tag("ZH-HANT"), "zh-hant");
        assert_eq!(normalize_language_tag("  "), "");
        assert_eq!(normalize_language_tag(""), "");
    }

    /// Positive (ML-A2): spelling variants of one tag route to one shard.
    #[test]
    fn spelling_variants_of_a_tag_share_one_shard() {
        for shard_count in [2usize, 4] {
            let home = language_shard(Some("zh-Hant"), shard_count);
            assert_eq!(language_shard(Some("zh_hant"), shard_count), home);
            assert_eq!(language_shard(Some("ZH-HANT"), shard_count), home);
            assert_eq!(language_shard(Some("  zh-hant  "), shard_count), home);
        }
    }

    /// Negative (ML-A2): a different primary language keeps its own routing.
    #[test]
    fn a_different_language_is_not_folded_into_a_variant() {
        // Whatever shard "ja" routes to, "zh" routing must not equal it by
        // accident of normalisation: normalisation only folds spelling.
        let ja = language_shard(Some("ja"), 64).expect("shard");
        let zh = language_shard(Some("ZH"), 64).expect("shard");
        assert_ne!(ja, zh);
    }

    /// Failure path (ML-A2): an empty or all-whitespace tag normalises to the
    /// empty string and routes to shard 0 like the absent language — the
    /// routing agrees with the normalisation contract ("callers treat it as
    /// no language").
    #[test]
    fn an_empty_tag_takes_the_no_language_home() {
        for shard_count in [1usize, 2, 4, 64] {
            assert_eq!(language_shard(Some(""), shard_count), Some(0));
            assert_eq!(language_shard(Some("   "), shard_count), Some(0));
            assert_eq!(language_shard(None, shard_count), Some(0));
        }
    }

    /// Failure path: an empty shard set is refused, never indexed into.
    #[test]
    fn an_empty_shard_set_is_refused() {
        assert_eq!(language_shard(Some("en"), 0), None);
        assert_eq!(language_shard(None, 0), None);
    }

    // ---- FC-D1: the physical sharded store ----

    use crate::ports::{EmbeddingProfile, VectorItem, VectorPort};
    use crate::testing::InMemoryVector;
    use crate::Metric;

    fn scope() -> ScopeRef {
        ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn profile() -> EmbeddingProfile {
        EmbeddingProfile {
            profile_id: "shard-test-4".into(),
            model_id: "shard-test".into(),
            model_revision: "1".into(),
            dimension: 4,
            metric: Metric::Cosine,
            normalization: "l2".into(),
        }
    }

    fn item(id: &str, vector: [f32; 4], language: Option<&str>) -> VectorItem {
        let mut metadata = BTreeMap::new();
        if let Some(language) = language {
            metadata.insert(LANGUAGE_METADATA_KEY.to_string(), language.to_string());
        }
        VectorItem {
            id: id.into(),
            revision: "r1".into(),
            vector: vector.to_vec(),
            metadata,
        }
    }

    fn sharded(count: usize) -> ShardedVectorStore {
        ShardedVectorStore::new(
            (0..count)
                .map(|_| Arc::new(InMemoryVector::new()) as Arc<dyn VectorPort>)
                .collect(),
        )
        .expect("non-empty shards")
    }

    /// Failure path: a store without shards is refused at construction.
    #[test]
    fn a_store_without_shards_is_refused_not_silently_empty() {
        assert!(matches!(
            ShardedVectorStore::new(Vec::new()),
            Err(StorageError::InvalidArgument { .. })
        ));
    }

    /// Positive: the declaration is a physical fact — four real sub-stores
    /// report `shard_count() == 4`, and the router can validate a deployment
    /// declaration against it.
    #[test]
    fn the_shard_count_is_a_physical_fact() {
        let store = sharded(4);
        assert_eq!(store.shard_count(), 4);
        assert_eq!(store.shard_count(), DEFAULT_LANGUAGE_SHARD_COUNT);
    }

    /// ML-C2 (docs/UKMA_L0-L5_Multilingual_Plan.md): the two-shard acceptance
    /// the card asks for. `en` and `zh-Hant` are verified (via `language_shard`,
    /// not by guessing) to route to different shards of a 2-shard store, so the
    /// two vectors land in **different** physical sub-stores — and a search
    /// still sees both (partitioning changes layout, never visibility).
    #[test]
    fn two_tags_routed_to_different_shards_land_in_different_sub_stores() {
        // The routing precondition: the pair must hash apart, verified with the
        // same mapping the store uses — never assumed.
        assert_ne!(
            language_shard(Some("en"), 2),
            language_shard(Some("zh-Hant"), 2),
            "the test pair must route apart in a 2-shard store"
        );
        let shards: Vec<Arc<InMemoryVector>> =
            (0..2).map(|_| Arc::new(InMemoryVector::new())).collect();
        let store = ShardedVectorStore::new(
            shards
                .iter()
                .map(|s| s.clone() as Arc<dyn VectorPort>)
                .collect(),
        )
        .expect("shards");
        let scope = scope();
        store
            .declare_profile(&scope, &profile())
            .expect("declare everywhere");
        store
            .upsert(
                &scope,
                "shard-test-4",
                &[
                    item("en-1", [1.0, 0.0, 0.0, 0.0], Some("en")),
                    item("zh-1", [0.0, 1.0, 0.0, 0.0], Some("zh-Hant")),
                ],
            )
            .expect("upsert");
        // Each vector lives in exactly one sub-store, and the two live in
        // *different* ones (one hit per shard, disjoint ids).
        let mut en_shard = None;
        let mut zh_shard = None;
        for (index, shard) in shards.iter().enumerate() {
            let hits = shard
                .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 10, None)
                .expect("per-shard search");
            for hit in hits {
                if hit.id == "en-1" {
                    assert!(en_shard.is_none(), "en-1 must live in exactly one shard");
                    en_shard = Some(index);
                } else if hit.id == "zh-1" {
                    assert!(zh_shard.is_none(), "zh-1 must live in exactly one shard");
                    zh_shard = Some(index);
                }
            }
        }
        assert_eq!(
            (en_shard.as_ref(), zh_shard.as_ref()),
            (
                Some(&language_shard(Some("en"), 2).unwrap()),
                Some(&language_shard(Some("zh-Hant"), 2).unwrap())
            ),
            "each vector must land in the shard its tag routes to"
        );
        assert_ne!(en_shard, zh_shard, "the two tags land in different shards");
        // The fan-out search sees both — partitioning is layout, not visibility.
        let merged = store
            .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 10, None)
            .expect("merged search");
        let mut ids: Vec<&str> = merged.iter().map(|hit| hit.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["en-1", "zh-1"], "the search sees both shards");
    }

    /// Positive: writes land in exactly one sub-store (the partition is
    /// physical), and a search fans out to see every shard's vectors.
    #[test]
    fn writes_partition_physically_and_searches_merge() {
        let shards: Vec<Arc<InMemoryVector>> =
            (0..4).map(|_| Arc::new(InMemoryVector::new())).collect();
        let store = ShardedVectorStore::new(
            shards
                .iter()
                .map(|s| s.clone() as Arc<dyn VectorPort>)
                .collect(),
        )
        .expect("shards");
        let scope = scope();
        store
            .declare_profile(&scope, &profile())
            .expect("declare everywhere");
        // The profile is declared on every shard (one logical space).
        for shard in &shards {
            assert!(shard.profile(&scope, "shard-test-4").unwrap().is_some());
        }
        store
            .upsert(
                &scope,
                "shard-test-4",
                &[
                    item("en-1", [1.0, 0.0, 0.0, 0.0], Some("en")),
                    item("zh-1", [0.0, 1.0, 0.0, 0.0], Some("zh-Hant")),
                    item("none-1", [0.0, 0.0, 1.0, 0.0], None),
                ],
            )
            .expect("upsert");
        // Each item lives in exactly one sub-store; the union covers all three.
        let mut seen = std::collections::BTreeSet::new();
        for shard in &shards {
            let hits = shard
                .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 10, None)
                .expect("per-shard search");
            for hit in hits {
                assert!(
                    seen.insert(hit.id.clone()),
                    "{} must live in one shard",
                    hit.id
                );
            }
        }
        assert_eq!(seen.len(), 3, "all three items exist somewhere");
        // The fan-out search sees all of them, best score first.
        let merged = store
            .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 10, None)
            .expect("merged search");
        let ids: Vec<&str> = merged.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(
            ids.first(),
            Some(&"en-1"),
            "the exact match ranks first: {ids:?}"
        );
        assert_eq!(merged.len(), 3, "the fan-out sees every shard: {ids:?}");
        // The merged result equals what an unsharded store would return for
        // the same three vectors (partitioning changes layout, not answers).
        let plain = InMemoryVector::new();
        plain.declare_profile(&scope, &profile()).unwrap();
        plain
            .upsert(
                &scope,
                "shard-test-4",
                &[
                    item("en-1", [1.0, 0.0, 0.0, 0.0], Some("en")),
                    item("zh-1", [0.0, 1.0, 0.0, 0.0], Some("zh-Hant")),
                    item("none-1", [0.0, 0.0, 1.0, 0.0], None),
                ],
            )
            .unwrap();
        let unsharded = plain
            .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 10, None)
            .unwrap();
        assert_eq!(
            merged.iter().map(|h| h.id.clone()).collect::<Vec<_>>(),
            unsharded.iter().map(|h| h.id.clone()).collect::<Vec<_>>()
        );
    }

    /// Positive: delete fans out (the routing table would be a second source
    /// of truth about where an item lives), and k still truncates the merge.
    #[test]
    fn delete_fans_out_and_k_truncates_the_merged_result() {
        let store = sharded(4);
        let scope = scope();
        store.declare_profile(&scope, &profile()).unwrap();
        store
            .upsert(
                &scope,
                "shard-test-4",
                &[
                    item("a", [1.0, 0.0, 0.0, 0.0], Some("en")),
                    item("b", [0.0, 1.0, 0.0, 0.0], Some("ja")),
                    item("c", [0.0, 0.0, 1.0, 0.0], Some("de")),
                ],
            )
            .unwrap();
        let k1 = store
            .search(&scope, "shard-test-4", &[1.0, 0.0, 0.0, 0.0], 1, None)
            .unwrap();
        assert_eq!(k1.len(), 1, "k truncates the merged result");
        store.delete(&scope, "shard-test-4", "b").unwrap();
        let after = store
            .search(&scope, "shard-test-4", &[0.0, 0.0, 0.0, 0.0], 10, None)
            .unwrap();
        assert!(
            after.iter().all(|hit| hit.id != "b"),
            "the delete must reach the shard `b` lives in: {after:?}"
        );
        assert_eq!(after.len(), 2);
    }

    /// Sanity: the reference count actually spreads tags across shards (a
    /// mapping that sent everything to one shard would be a constant, not a
    /// routing rule).
    #[test]
    fn the_reference_count_spreads_real_tags() {
        let tags = [
            "en", "zh-Hans", "zh-Hant", "ja", "ko", "de", "fr", "es", "ru", "ar", "hi", "th",
        ];
        let mut seen = std::collections::BTreeSet::new();
        for tag in tags {
            seen.insert(language_shard(Some(tag), DEFAULT_LANGUAGE_SHARD_COUNT).unwrap());
        }
        assert!(
            seen.len() >= 2,
            "the routing must not be a constant: shards seen = {seen:?}"
        );
    }

    fn l2_profile() -> EmbeddingProfile {
        EmbeddingProfile {
            profile_id: "shard-l2".into(),
            model_id: "shard-test".into(),
            model_revision: "1".into(),
            dimension: 4,
            metric: Metric::L2,
            normalization: "none".into(),
        }
    }

    /// RM-C6: under L2 `score` is a distance — the merge keeps the nearest
    /// vectors first and `truncate(k)` keeps the real neighbours instead of
    /// the farthest ones.
    #[test]
    fn an_l2_search_keeps_the_nearest_vectors_first() {
        let store = sharded(2);
        let scope = scope();
        store.declare_profile(&scope, &l2_profile()).unwrap();
        store
            .upsert(
                &scope,
                "shard-l2",
                &[
                    item("near-en", [0.1, 0.0, 0.0, 0.0], Some("en")),
                    item("mid-ja", [2.0, 0.0, 0.0, 0.0], Some("ja")),
                    item("far-zh", [9.0, 0.0, 0.0, 0.0], Some("zh-Hant")),
                ],
            )
            .unwrap();
        let hits = store
            .search(&scope, "shard-l2", &[0.0, 0.0, 0.0, 0.0], 2, None)
            .unwrap();
        assert_eq!(hits.len(), 2, "k truncates the merge");
        assert_eq!(
            hits[0].id, "near-en",
            "the nearest vector must be first under L2: {hits:?}"
        );
        assert!(
            hits[0].score <= hits[1].score,
            "L2 exposes a distance (lower is closer): {hits:?}"
        );
        assert!(
            hits.iter().all(|hit| hit.id != "far-zh"),
            "the farthest vector is truncated away: {hits:?}"
        );

        // The merged result equals what an unsharded store returns.
        let plain = InMemoryVector::new();
        plain.declare_profile(&scope, &l2_profile()).unwrap();
        plain
            .upsert(
                &scope,
                "shard-l2",
                &[
                    item("near-en", [0.1, 0.0, 0.0, 0.0], Some("en")),
                    item("mid-ja", [2.0, 0.0, 0.0, 0.0], Some("ja")),
                    item("far-zh", [9.0, 0.0, 0.0, 0.0], Some("zh-Hant")),
                ],
            )
            .unwrap();
        let unsharded = plain
            .search(&scope, "shard-l2", &[0.0, 0.0, 0.0, 0.0], 2, None)
            .unwrap();
        assert_eq!(
            hits.iter().map(|hit| hit.id.clone()).collect::<Vec<_>>(),
            unsharded
                .iter()
                .map(|hit| hit.id.clone())
                .collect::<Vec<_>>()
        );
    }

    /// Negative: equal scores keep a deterministic order (id tie-break), so
    /// two runs and two shard layouts return the same list.
    #[test]
    fn equal_scores_are_tie_broken_by_id() {
        let store = sharded(2);
        let scope = scope();
        store.declare_profile(&scope, &l2_profile()).unwrap();
        store
            .upsert(
                &scope,
                "shard-l2",
                &[
                    item("b", [1.0, 0.0, 0.0, 0.0], Some("en")),
                    item("a", [1.0, 0.0, 0.0, 0.0], Some("ja")),
                ],
            )
            .unwrap();
        let first = store
            .search(&scope, "shard-l2", &[0.0, 0.0, 0.0, 0.0], 2, None)
            .unwrap();
        let second = store
            .search(&scope, "shard-l2", &[0.0, 0.0, 0.0, 0.0], 2, None)
            .unwrap();
        assert_eq!(
            first.iter().map(|h| h.id.clone()).collect::<Vec<_>>(),
            second.iter().map(|h| h.id.clone()).collect::<Vec<_>>()
        );
        assert_eq!(
            first[0].score, first[1].score,
            "the fixture must produce a tie"
        );
        assert_eq!(
            first.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"],
            "a tie is broken by id, deterministically"
        );
    }
}
