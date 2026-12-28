//! Real ONNX Runtime backing for embedding and reranking (feature `onnx`).
//!
//! CodeGraph-port of the model2vec inference path: tokenizer selection and
//! normalization, static model provisioning, session loading (gated on the
//! `UKMA_ONNX_RUNTIME` env var), and embedding/reranking with configurable
//! pooling.
//!
//! Layout:
//! - [`tokenizer`] — Hugging Face tokenizer loading and tokenization
//!   (BPE / Unigram pre-tokenizers in [`tokenizer::bpe`] / [`tokenizer::unigram`])
//! - [`runtime`] — ONNX Runtime session wrapper and pooling
//! - [`embedder`] — [`RealOnnxEmbedder`] implementing [`crate::EmbeddingPort`]
//!   and [`crate::RerankerPort`]
//! - [`cross_encoder`] — [`RealOnnxReranker`]: the true cross-encoder
//!   session (FC-C3) consuming sequence-classification graphs

mod cross_encoder;
mod embedder;
pub(crate) mod runtime;
mod tokenizer;

pub use cross_encoder::RealOnnxReranker;
pub use embedder::RealOnnxEmbedder;
pub use runtime::{OnnxRuntime, Pooling};
pub use tokenizer::{HfTokenizer, HfTokenizerError, PairTokens, Tokenizer, WhitespaceTokenizer};

#[cfg(test)]
mod tests {
    use super::*;

    /// Oracle reference vectors (HuggingFace `tokenizers` implementation),
    /// generated with the same test strings and frozen for regression.
    const REF_QWEN3: &[(&str, &[i64])] = &[
        ("hello world", &[14990, 1879, 151643]),
        (
            "UKMA is a knowledge base for code.",
            &[24537, 4835, 374, 264, 6540, 2331, 369, 2038, 13, 151643],
        ),
        (
            "the cat sat on the mat",
            &[1782, 8251, 7578, 389, 279, 5517, 151643],
        ),
        (
            "Similar sentences should have high cosine similarity.",
            &[34402, 22870, 1265, 614, 1550, 75259, 37623, 13, 151643],
        ),
        (
            "機器學習 人工智慧 支持",
            &[
                100482, 31548, 106745, 220, 102249, 101934, 80090, 107, 68878, 151643,
            ],
        ),
        (
            "F:/UKMA/crates is a directory path",
            &[
                37, 14375, 24537, 4835, 2899, 66485, 374, 264, 6220, 1815, 151643,
            ],
        ),
        (
            "Don't stop; it's a test with 'quotes' and 123 numbers",
            &[
                8002, 944, 2936, 26, 432, 594, 264, 1273, 448, 364, 53282, 6, 323, 220, 16, 17, 18,
                5109, 151643,
            ],
        ),
        (
            "café naïve résumé —em-dash and 'quotes', (parens)",
            &[
                924, 58858, 94880, 586, 9333, 1242, 963, 1959, 336, 1737, 988, 323, 364, 53282,
                516, 320, 3380, 4412, 8, 151643,
            ],
        ),
        (
            "   leading and trailing spaces   ",
            &[256, 6388, 323, 27748, 12621, 262, 151643],
        ),
    ];

    const REF_BGE_M3: &[(&str, &[i64])] = &[
        ("hello world", &[0, 33600, 31, 8999, 2]),
        (
            "UKMA is a knowledge base for code.",
            &[0, 17274, 8218, 83, 10, 51359, 3647, 100, 18151, 5, 2],
        ),
        (
            "the cat sat on the mat",
            &[0, 70, 7515, 11736, 98, 70, 2589, 2],
        ),
        (
            "Similar sentences should have high cosine similarity.",
            &[
                0, 209683, 149357, 7, 5608, 765, 11192, 552, 14186, 21373, 2481, 5, 2,
            ],
        ),
        (
            "機器學習 人工智慧 支持",
            &[0, 6, 74086, 14492, 6, 66537, 23841, 6, 7499, 2],
        ),
        (
            "F:/UKMA/crates is a directory path",
            &[
                0, 563, 12, 64, 15766, 8218, 64, 187906, 83, 10, 14364, 53, 60875, 2,
            ],
        ),
        (
            "Don't stop; it's a test with 'quotes' and 123 numbers",
            &[
                0, 7650, 25, 18, 7279, 74, 442, 25, 7, 10, 3034, 678, 242, 68726, 7, 25, 136,
                37638, 101935, 2,
            ],
        ),
        (
            "café naïve résumé —em-dash and 'quotes', (parens)",
            &[
                0, 26216, 24, 9392, 272, 233482, 292, 195, 9, 155892, 136, 242, 68726, 7, 25, 4,
                15, 2500, 1755, 16, 2,
            ],
        ),
        (
            "   leading and trailing spaces   ",
            &[0, 105207, 136, 141037, 214, 32628, 7, 6, 2],
        ),
    ];

    /// Load the deployment tokenizer file, selecting the family under test.
    type FamilyRefs = &'static [(&'static str, &'static [i64])];

    fn load_family_tokenizer() -> Option<(HfTokenizer, FamilyRefs)> {
        let (family, refs) = match std::env::var("UKMA_TEST_MODEL").as_deref() {
            Ok("qwen3") => ("qwen3", REF_QWEN3),
            Ok("bge-m3") => ("bge-m3", REF_BGE_M3),
            _ => return None,
        };
        let path = std::env::var("UKMA_ONNX_TOKENIZER_PATH").ok()?;
        let tok = HfTokenizer::from_file(&path).ok()?;
        let _ = family;
        Some((tok, refs))
    }

    /// Tokenizer parity with the HuggingFace reference implementation.
    ///
    /// Environment-gated: set `UKMA_TEST_MODEL=qwen3|bge-m3` and
    /// `UKMA_ONNX_TOKENIZER_PATH=<tokenizer.json>` to enable (skipped when
    /// the deployment artifacts are absent).
    #[test]
    fn tokenizer_matches_hf_oracle_reference_ids() {
        let Some((tok, refs)) = load_family_tokenizer() else {
            eprintln!(
                "SKIP tokenizer_matches_hf_oracle_reference_ids \
                 (set UKMA_TEST_MODEL=qwen3|bge-m3 and UKMA_ONNX_TOKENIZER_PATH)"
            );
            return;
        };
        for (text, expected) in refs {
            let got = tok.tokenize(text, 8192);
            assert_eq!(&got, expected, "text={text:?}");
        }
    }

    /// Positive (wiring): the fallback tokenizer is deterministic and bounded.
    #[test]
    fn whitespace_tokenizer_is_deterministic_and_bounded() {
        let tokenizer = WhitespaceTokenizer::new(8);
        let a = tokenizer.tokenize("the quick brown fox", 8);
        let b = tokenizer.tokenize("the quick brown fox", 8);
        assert_eq!(a, b, "tokenization must be deterministic");
        assert!(a.len() <= 8, "must respect max_len");
        assert!(a.len() == 4, "4 whitespace tokens expected");
    }

    /// Failure path: tokenizer JSON that is malformed or uses an unsupported
    /// model type is rejected at load time.
    #[test]
    fn hf_tokenizer_rejects_unsupported_or_malformed_json() {
        // `HfTokenizerError` has a private payload, so the test identifies
        // the error type via its `Display` prefix.
        for bad in ["not json", r#"{"model":{"type":"WordPiece"}}"#, r#"{}"#] {
            let err = match HfTokenizer::from_json(bad) {
                Err(e) => e,
                Ok(_) => panic!("must reject malformed/unsupported json"),
            };
            assert!(
                err.to_string().starts_with("tokenizer.json:"),
                "expected a HfTokenizerError, got {err}"
            );
        }
        // A syntactically valid BPE file with empty merges parses and
        // tokenizes to per-byte ids (no merges applied).
        let ok =
            HfTokenizer::from_json(r#"{"model":{"type":"BPE","vocab":{"a":1,"b":2},"merges":[]}}"#);
        let tok = ok.expect("valid BPE json must parse");
        let ids = tok.tokenize("ab", 16);
        assert_eq!(ids, vec![1, 2]);
    }
}
