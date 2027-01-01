//! The in-process translation cache (ML-A6, FMA §25.4).
//!
//! The concrete `TranslationCachePort` the domain seam names but must not
//! own: an in-process, TTL-bounded map keyed by [`TranslationCacheKey`]
//! (text hash + language pair + translator version + ACL scope + revision).
//! It stores **accepted** translations only — the producer is
//! `memory.review_extraction` (the first real producer of translation data,
//! `service/mod.rs`); the cache is a derived projection, never canonical:
//! a `put` failure at review time does not fail the review (the translation
//! is already attached to the item), and the cache can always be rebuilt
//! from the canonical `translations[]` by a full warm.
//!
//! Isolation: every key carries its `acl_scope` (tenant␟project), so one
//! scope never reads another's entry — the key check is the whole gate.
//! Freshness: `TRANSLATION_CACHE_TTL_HOURS` (24 h, §25.4); `warm` prunes
//! expired entries and counts the live ones for the asked language.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::domain::Result;
use crate::language::{TranslationCacheKey, TRANSLATION_CACHE_TTL_HOURS};
use crate::service::{TranslationCachePort, TranslationSeed};

/// One cached translation: the text plus when it was written.
#[derive(Debug, Clone)]
struct Entry {
    translated: String,
    source_lang: String,
    created_at: i64,
}

/// An in-process, TTL-bounded translation cache (ML-A6).
#[derive(Debug, Default)]
pub struct InMemoryTranslationCache {
    entries: Mutex<HashMap<String, Entry>>,
}

impl InMemoryTranslationCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of entries currently held (live or expired; `warm` prunes).
    pub fn len(&self) -> usize {
        let guard = ukma_types::lock::lock_recover(&self.entries);
        guard.len()
    }

    /// Whether the cache holds nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// A poisoned lock is never an error path here: `ukma_types::lock::lock_recover`
// recovers the guard, counts the event (OP-A1) and clears the poison, so every
// method below observes a healthy map either way.

impl TranslationCachePort for InMemoryTranslationCache {
    fn warm(&self, language: &str, now: i64, seeds: &[TranslationSeed]) -> Result<u64> {
        let mut guard = ukma_types::lock::lock_recover(&self.entries);
        // ML-A6: a warm rebuilds the derived projection from the approved
        // translations the service offers (`seeds`). The cache is derived, not
        // canonical: a seed carrying a blank key component is skipped (never
        // stored under a fabricated key), and a seed of an existing key
        // refreshes the entry. A warm is not an LLM call and never goes back
        // to the translation source — the canonical `translations[]` is the
        // source.
        for seed in seeds {
            let Ok(key) = TranslationCacheKey::new(
                seed.text_hash.clone(),
                seed.source_lang.clone(),
                seed.target_lang.clone(),
                seed.translator_version.clone(),
                seed.acl_scope.clone(),
                seed.source_revision.clone(),
            ) else {
                continue;
            };
            guard.insert(
                key.cache_key(),
                Entry {
                    translated: seed.translated_text.clone(),
                    source_lang: seed.source_lang.clone(),
                    created_at: now,
                },
            );
        }
        // Expired entries are pruned; live entries of the asked language are
        // counted. The count is the maintenance report's `touched` — a fact,
        // never a guess.
        let pruned: Vec<String> = guard
            .iter()
            .filter(|(_, entry)| !TranslationCacheKey::is_fresh(entry.created_at, now))
            .map(|(key, _)| key.clone())
            .collect();
        for key in pruned {
            guard.remove(&key);
        }
        let live = guard
            .values()
            .filter(|entry| entry.source_lang == language)
            .count() as u64;
        Ok(live)
    }

    fn put(&self, key: &TranslationCacheKey, translated: &str, now: i64) -> Result<()> {
        let mut guard = ukma_types::lock::lock_recover(&self.entries);
        guard.insert(
            key.cache_key(),
            Entry {
                translated: translated.to_string(),
                source_lang: key.source_lang.clone(),
                created_at: now,
            },
        );
        Ok(())
    }

    fn get(&self, key: &TranslationCacheKey, now: i64) -> Result<Option<String>> {
        let guard = ukma_types::lock::lock_recover(&self.entries);
        Ok(guard.get(&key.cache_key()).and_then(|entry| {
            // An expired entry reads as `None`: the cache never serves a
            // stale translation as fresh (the TTL is the contract).
            if TranslationCacheKey::is_fresh(entry.created_at, now) {
                Some(entry.translated.clone())
            } else {
                None
            }
        }))
    }
}

/// The TTL the cache honours, exposed for callers that schedule a warm
/// (the maintenance worker uses the job, not this constant).
pub const CACHE_TTL_HOURS: f64 = TRANSLATION_CACHE_TTL_HOURS;

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str, source: &str, target: &str) -> TranslationCacheKey {
        TranslationCacheKey::new(
            format!("sha256:{text}"),
            source,
            target,
            "review-extraction-v1",
            "tenant-a␟project-b",
            "rev-1",
        )
        .expect("a complete key")
    }

    const NOW: i64 = 1_700_000_000;

    /// Positive: put → get round-trips.
    #[test]
    fn a_put_entry_reads_back() {
        let cache = InMemoryTranslationCache::new();
        let k = key("order shipped", "en", "zh");
        cache.put(&k, "訂單已發貨", NOW).unwrap();
        assert_eq!(cache.get(&k, NOW).unwrap().as_deref(), Some("訂單已發貨"));
        assert!(!cache.is_empty());
    }

    /// Negative: an unknown key reads as `None`, never as another entry.
    #[test]
    fn an_unknown_key_reads_as_none() {
        let cache = InMemoryTranslationCache::new();
        let known = key("order shipped", "en", "zh");
        cache.put(&known, "訂單已發貨", NOW).unwrap();
        let unknown = key("order cancelled", "en", "zh");
        assert_eq!(cache.get(&unknown, NOW).unwrap(), None);
    }

    /// Failure path: an expired entry never reads as fresh.
    #[test]
    fn an_expired_entry_never_reads_as_fresh() {
        let cache = InMemoryTranslationCache::new();
        let k = key("order shipped", "en", "zh");
        cache.put(&k, "訂單", NOW).unwrap();
        let later = NOW + (TRANSLATION_CACHE_TTL_HOURS as i64 + 1) * 3_600;
        assert_eq!(cache.get(&k, later).unwrap(), None);
    }

    /// Isolation: the ACL scope is part of the key — one scope never reads
    /// another's entry even for the same text pair.
    #[test]
    fn another_acl_scope_never_reads_the_entry() {
        let cache = InMemoryTranslationCache::new();
        let a = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "review-extraction-v1",
            "tenant-a␟project-b",
            "rev-1",
        )
        .unwrap();
        let b = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "review-extraction-v1",
            "tenant-x␟project-y",
            "rev-1",
        )
        .unwrap();
        cache.put(&a, "訂單", NOW).unwrap();
        assert_eq!(cache.get(&b, NOW).unwrap(), None);
    }

    /// Version: a different translator version is a different entry.
    #[test]
    fn a_different_translator_version_is_a_different_entry() {
        let cache = InMemoryTranslationCache::new();
        let v1 = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "v1",
            "tenant-a␟project-b",
            "rev-1",
        )
        .unwrap();
        let v2 = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "v2",
            "tenant-a␟project-b",
            "rev-1",
        )
        .unwrap();
        cache.put(&v1, "訂單", NOW).unwrap();
        assert_eq!(cache.get(&v2, NOW).unwrap(), None);
    }

    /// Freshness (failure path): an expired entry is pruned by `warm` and
    /// stops counting; a live entry of the asked language counts.
    #[test]
    fn warm_prunes_expired_and_counts_live() {
        let cache = InMemoryTranslationCache::new();
        let now = NOW;
        let live = key("live text", "en", "zh");
        let expired = key("expired text", "en", "ja");
        cache.put(&live, "訂單", now).unwrap();
        cache
            .put(
                &expired,
                "注文",
                now - (TRANSLATION_CACHE_TTL_HOURS as i64 + 1) * 3_600,
            )
            .unwrap();
        let warmed = cache.warm("en", now, &[]).unwrap();
        assert_eq!(warmed, 1, "only the live entry counts");
        assert_eq!(cache.len(), 1, "the expired entry is pruned");
        // A language with no live entries counts zero, never an error.
        assert_eq!(cache.warm("de", now, &[]).unwrap(), 0);
    }

    /// Warm (ML-A6): the seeds are the canonical approved translations — a
    /// fresh cache is populated from them without a `put` from the review
    /// path, the seed's full key (including the translator version) is kept,
    /// and a blank-component seed is skipped rather than stored.
    #[test]
    fn warm_seeds_the_cache_from_approved_translations() {
        let cache = InMemoryTranslationCache::new();
        let seed = TranslationSeed {
            text_hash: "sha256:order".into(),
            source_lang: "en".into(),
            target_lang: "zh".into(),
            translator_version: "translator-9".into(),
            acl_scope: "tenant-a␟project-b".into(),
            source_revision: "rev-1".into(),
            translated_text: "訂單".into(),
        };
        // A seed with a blank component (a record persisted before the
        // translator version existed) is skipped, not stored under a guess.
        let blank = TranslationSeed {
            translator_version: String::new(),
            ..seed.clone()
        };
        let warmed = cache.warm("en", NOW, &[seed.clone(), blank]).unwrap();
        assert_eq!(warmed, 1, "only the valid seed is counted");
        let key = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "translator-9",
            "tenant-a␟project-b",
            "rev-1",
        )
        .unwrap();
        assert_eq!(cache.get(&key, NOW).unwrap().as_deref(), Some("訂單"));
        // The version is part of the keyed identity: another version is not
        // this entry.
        let other_version = TranslationCacheKey::new(
            "sha256:order",
            "en",
            "zh",
            "translator-10",
            "tenant-a␟project-b",
            "rev-1",
        )
        .unwrap();
        assert_eq!(cache.get(&other_version, NOW).unwrap(), None);
    }
}
