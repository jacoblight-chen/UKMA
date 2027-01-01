//! The CJK analysis adapter (FC-C4): the concrete `CjkAnalyzer` the domain
//! port names but must not know.
//!
//! The domain (`memory_domain::search::CjkAnalyzer`) defines the seam; this
//! composition-root adapter supplies the dictionary-driven segmentation
//! (jieba-rs). With no adapter attached the domain keeps its historical
//! single-character CJK granularity — attaching this analyser is an explicit,
//! deployment-side upgrade wired at composition time, never a silent
//! re-segmentation of an existing index.

use memory_domain::search::CjkAnalyzer;

/// A dictionary-driven CJK analyser backed by jieba-rs.
///
/// One `Jieba` instance is built once (the dictionary load is the expensive
/// part) and shared behind the analyser; `jieba_rs::Jieba` is thread-safe.
#[derive(Debug, Default)]
pub struct JiebaCjkAnalyzer {
    jieba: jieba_rs::Jieba,
}

impl JiebaCjkAnalyzer {
    /// Build the analyser (loads the bundled dictionary once).
    pub fn new() -> Self {
        Self {
            jieba: jieba_rs::Jieba::new(),
        }
    }
}

impl CjkAnalyzer for JiebaCjkAnalyzer {
    fn analyze(&self, run: &str) -> Vec<String> {
        // `hmm = false`: the default dictionary cut. Search tokens are
        // compared for equality, so blank or punctuation-only fragments the
        // cutter may emit contribute nothing.
        self.jieba
            .cut(run, false)
            .into_iter()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty())
            .collect()
    }

    /// ML-B1: the dictionary-driven analyser names itself, so the
    /// `ChannelReport` can say *which* segmentation ran (and a segmentation
    /// change is a version bump, not a silent re-tokenization).
    fn name(&self) -> &'static str {
        "cjk-jieba"
    }

    fn version(&self) -> &'static str {
        "v1"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_chinese_run_is_segmented_into_dictionary_words() {
        let analyzer = JiebaCjkAnalyzer::new();
        let tokens = analyzer.analyze("學習方式");
        // The dictionary knows "學習" and "方式" as words; the exact cut is
        // the dictionary's, but single-character granularity is not.
        assert!(
            tokens.len() < 4,
            "word segmentation must beat character granularity: {tokens:?}"
        );
        assert!(
            tokens.iter().any(|token| token.chars().count() > 1),
            "at least one multi-character word: {tokens:?}"
        );
    }

    #[test]
    fn the_analyzer_satisfies_the_domain_port_and_is_shareable() {
        // The port contract: Send + Sync, shareable behind an Arc.
        let analyzer: Arc<dyn CjkAnalyzer> = Arc::new(JiebaCjkAnalyzer::new());
        let joined: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..2)
                .map(|_| scope.spawn(|| analyzer.analyze("學習方式")))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap().join("/"))
                .collect()
        });
        assert_eq!(joined.len(), 2);
        assert_eq!(joined[0], joined[1], "segmentation is deterministic");
    }

    #[test]
    fn an_empty_or_blank_run_contributes_nothing() {
        let analyzer = JiebaCjkAnalyzer::new();
        assert!(analyzer.analyze("").is_empty());
    }
}
