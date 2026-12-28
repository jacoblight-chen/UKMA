//! Real-model validation (environment-gated).
//!
//! Loads the deployment-provisioned ONNX Runtime model and tokenizer and
//! asserts embedding-quality invariants on *real* INT8 weights and the
//! model-matching tokenizer:
//!
//! * `ORT_LIB_LOCATION`        — ONNX Runtime library path
//! * `UKMA_ONNX_MODEL_PATH`    — `model_int8.onnx`
//! * `UKMA_ONNX_TOKENIZER_PATH`— `tokenizer.json`
//! * `UKMA_TEST_MODEL`         — `qwen3` or `bge-m3` (selects profile/pooling)
//!
//! When any variable is unset the tests print SKIP and pass; the invariants
//! only run against the real artifacts.

#[cfg(feature = "onnx")]
mod real_models {
    use embedding_engine::{
        EmbeddingError, EmbeddingPort, HfTokenizer, Pooling, RealOnnxEmbedder, RerankerPort,
    };

    struct ModelConfig {
        model_path: String,
        tokenizer_path: String,
        profile_id: &'static str,
        dimension: usize,
        pooling: Pooling,
        max_len: usize,
        /// A profile that is NOT the one under test (for the unavailable
        /// cross-profile check).
        other_profile: &'static str,
        /// Model-appropriate semantic pair (natural language for text models,
        /// code for the code-embedding model).
        similar: [&'static str; 2],
        dissimilar: [&'static str; 2],
    }

    fn config() -> Option<ModelConfig> {
        let c = match std::env::var("UKMA_TEST_MODEL").as_deref() {
            Ok("qwen3") => (
                "qwen3-embedding-0.6b-int8-1024",
                1024,
                Pooling::LastToken,
                8192,
                "bge-m3-int8-1024",
                ["the cat sat on the mat", "a cat sat on a mat"],
                [
                    "the cat sat on the mat",
                    "quarterly financial report on revenue growth",
                ],
            ),
            Ok("bge-m3") => (
                "bge-m3-int8-1024",
                1024,
                Pooling::Mean,
                8192,
                "qwen3-embedding-0.6b-int8-1024",
                ["the cat sat on the mat", "a cat sat on a mat"],
                [
                    "the cat sat on the mat",
                    "quarterly financial report on revenue growth",
                ],
            ),
            Ok("bge-small") => (
                "bge-small-384",
                384,
                Pooling::Cls,
                512,
                "jina-code-v2-768",
                ["the cat sat on the mat", "a cat sat on a mat"],
                [
                    "the cat sat on the mat",
                    "quarterly financial report on revenue growth",
                ],
            ),
            Ok("jina-v2") => (
                "jina-code-v2-768",
                768,
                Pooling::Mean,
                8192,
                "bge-small-384",
                [
                    "def foo(x: int) -> int { return x + 1; }",
                    "def bar(x: int) -> int { return x + 1; }",
                ],
                [
                    "def foo(x: int) -> int { return x + 1; }",
                    "SELECT * FROM users WHERE id = 1;",
                ],
            ),
            Ok("granite") => (
                "granite-97m-384",
                384,
                Pooling::Cls,
                32768,
                "bge-small-384",
                ["the cat sat on the mat", "a cat sat on a mat"],
                [
                    "the cat sat on the mat",
                    "quarterly financial report on revenue growth",
                ],
            ),
            _ => return None,
        };
        let (profile_id, dimension, pooling, max_len, other_profile, similar, dissimilar) = c;
        let model_path = std::env::var("UKMA_ONNX_MODEL_PATH").ok()?;
        let tokenizer_path = std::env::var("UKMA_ONNX_TOKENIZER_PATH").ok()?;
        Some(ModelConfig {
            model_path,
            tokenizer_path,
            profile_id,
            dimension,
            pooling,
            max_len,
            other_profile,
            similar,
            dissimilar,
        })
    }

    fn load(cfg: &ModelConfig) -> Result<RealOnnxEmbedder, String> {
        let tok =
            HfTokenizer::from_file(&cfg.tokenizer_path).map_err(|e| format!("tokenizer: {e}"))?;
        RealOnnxEmbedder::load_with_config(
            &cfg.model_path,
            cfg.profile_id,
            cfg.dimension,
            Box::new(tok),
            cfg.pooling,
            cfg.max_len,
        )
        .map_err(|e| format!("load: {e:?}"))
    }

    fn cosine(a: &[f32], b: &[f32]) -> f64 {
        a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() as f64
    }

    fn norm(v: &[f32]) -> f64 {
        v.iter().map(|x| x * x).sum::<f32>().sqrt() as f64
    }

    /// Real-model invariants: dimensionality, L2 normalization, determinism,
    /// and semantic ordering (similar > dissimilar) on real INT8 inference.
    #[test]
    fn real_model_embedding_invariants() {
        let Some(cfg) = config() else {
            eprintln!("SKIP real_model_embedding_invariants (set UKMA_TEST_MODEL, UKMA_ONNX_MODEL_PATH, UKMA_ONNX_TOKENIZER_PATH, ORT_LIB_LOCATION)");
            return;
        };
        let embedder = load(&cfg).expect("real model must load");
        assert!(embedder.is_loaded());
        assert!(embedder.model_available(cfg.profile_id));

        let similar: Vec<String> = cfg.similar.iter().map(|s| s.to_string()).collect();
        let dissimilar: Vec<String> = cfg.dissimilar.iter().map(|s| s.to_string()).collect();
        let sims = embedder
            .embed(cfg.profile_id, &similar)
            .expect("embed similar pair");
        let diss = embedder
            .embed(cfg.profile_id, &dissimilar)
            .expect("embed dissimilar pair");

        for v in sims.iter().chain(diss.iter()) {
            assert_eq!(v.len(), cfg.dimension, "dimension mismatch");
            assert!((norm(v) - 1.0).abs() < 1e-2, "L2 norm not ~1: {}", norm(v));
        }
        // Determinism: identical inputs produce identical embeddings.
        let again = embedder
            .embed(cfg.profile_id, &[similar[0].clone()])
            .expect("embed again");
        assert_eq!(sims[0], again[0], "embeddings must be deterministic");

        let c_sim = cosine(&sims[0], &sims[1]);
        let c_dis = cosine(&diss[0], &diss[1]);
        assert!(
            c_sim > c_dis,
            "semantic ordering violated: similar={c_sim} dissimilar={c_dis}"
        );
        assert!(c_sim > 0.4, "similar pair unexpectedly low: {c_sim}");
        eprintln!(
            "OK real_model_embedding_invariants ({}): c_sim={c_sim:.4} c_dis={c_dis:.4}",
            cfg.profile_id
        );
    }

    /// Rerank on real embeddings orders the semantically similar candidate
    /// first.
    #[test]
    fn real_model_rerank_orders_similar_first() {
        let Some(cfg) = config() else {
            eprintln!("SKIP real_model_rerank_orders_similar_first (env not set)");
            return;
        };
        let embedder = load(&cfg).expect("real model must load");
        let query = cfg.similar[0].to_string();
        let scored = embedder
            .rerank(
                cfg.profile_id,
                &query,
                &[
                    ("dissimilar".to_string(), cfg.dissimilar[1].to_string()),
                    ("similar".to_string(), cfg.similar[1].to_string()),
                ],
            )
            .expect("rerank");
        assert_eq!(
            scored.first().map(|(id, _)| id.as_str()),
            Some("similar"),
            "rerank order: {scored:?}"
        );
        eprintln!(
            "OK real_model_rerank_orders_similar_first ({}): {scored:?}",
            cfg.profile_id
        );
    }

    /// FC-C3 live smoke: the provisioned bge-reranker-v2-m3 FP16 monolith
    /// scores query/document pairs through the true cross-encoder session.
    ///
    /// Gated on the provisioned ledger directory (or `UKMA_RERANKER_MODEL_DIR`
    /// override) plus `ORT_LIB_LOCATION`; when absent the test prints SKIP and
    /// passes. Assertions are the session contract on *real* FP16 bytes:
    /// relevant pair outranks irrelevant, scores are sigmoid-bounded,
    /// deterministic, and a wrong profile is `MODEL_UNAVAILABLE`.
    #[test]
    fn real_cross_encoder_reranks_relevant_first() {
        let dir = std::env::var("UKMA_RERANKER_MODEL_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                embedding_engine::resolve_onnx_model_dir("bge-reranker-v2-m3")
                    .filter(|d| d.is_dir())
            });
        let Some(dir) = dir else {
            eprintln!("SKIP real_cross_encoder_reranks_relevant_first (no provisioned bge-reranker-v2-m3 directory and no UKMA_RERANKER_MODEL_DIR)");
            return;
        };
        if std::env::var("ORT_LIB_LOCATION")
            .ok()
            .filter(|s| !s.is_empty())
            .is_none()
        {
            eprintln!("SKIP real_cross_encoder_reranks_relevant_first (ORT_LIB_LOCATION unset)");
            return;
        }
        let model_path = dir.join("model.onnx");
        let tokenizer_path = dir.join("tokenizer.json");
        assert!(
            model_path.is_file(),
            "provisioned model.onnx missing in {dir:?}"
        );
        assert!(
            tokenizer_path.is_file(),
            "provisioned tokenizer.json missing in {dir:?}"
        );
        let tokenizer = embedding_engine::HfTokenizer::from_file(&tokenizer_path.to_string_lossy())
            .expect("the provisioned tokenizer.json must parse");
        let reranker = embedding_engine::RealOnnxReranker::load(
            &model_path.to_string_lossy(),
            "bge-reranker-v2-m3",
            Box::new(tokenizer),
            8192,
        )
        .expect("the FP16 cross-encoder session must load");

        let query = "What is the capital of France?";
        let scored = reranker
            .rerank(
                "bge-reranker-v2-m3",
                query,
                &[
                    (
                        "irrelevant".to_string(),
                        "The quarterly revenue grew by 12 percent after the merger.".to_string(),
                    ),
                    (
                        "relevant".to_string(),
                        "Paris is the capital and largest city of France.".to_string(),
                    ),
                ],
            )
            .expect("real cross-encoder rerank");
        assert_eq!(scored.len(), 2);
        // Bounded: every score is a sigmoid squash in (0, 1).
        for (_, score) in &scored {
            assert!(
                (0.0..1.0).contains(score),
                "score {score} must be sigmoid-bounded"
            );
        }
        // Ordering: the relevant pair outranks the irrelevant one.
        assert_eq!(
            scored.first().map(|(id, _)| id.as_str()),
            Some("relevant"),
            "cross-encoder order: {scored:?}"
        );
        let relevant = scored[0].1;
        let irrelevant = scored[1].1;
        assert!(
            relevant > irrelevant,
            "relevant {relevant} must outrank irrelevant {irrelevant}"
        );
        // Determinism: the same pair scores identically on a second run.
        let first = reranker
            .rerank(
                "bge-reranker-v2-m3",
                query,
                &[(
                    "relevant".to_string(),
                    "Paris is the capital and largest city of France.".to_string(),
                )],
            )
            .expect("determinism run");
        assert_eq!(
            first[0].1, relevant,
            "cross-encoder scores must be deterministic"
        );
        // Wrong profile is unavailable, never inferred on.
        assert!(matches!(
            reranker.rerank(
                "some-other-profile",
                query,
                &[("x".to_string(), "y".to_string())]
            ),
            Err(EmbeddingError::ModelUnavailable { .. })
        ));
        eprintln!(
            "OK real_cross_encoder_reranks_relevant_first: relevant={relevant:.4} irrelevant={irrelevant:.4}"
        );
    }

    /// FC-C1 live smoke: the installed folding-MLP (operator training run,
    /// pinned digest `ec37d529…93fdb`) loads through the Rust consumer and
    /// scores a complete 22-d vector.
    ///
    /// Gated on the provisioned `scorer_models/folding-mlp` directory (or
    /// `UKMA_SCORER_MODEL_DIR`) plus `ORT_LIB_LOCATION`; when absent the test
    /// prints SKIP and passes. No quality claim rides on this test — it
    /// proves the *consumer* runs the provisioned bytes, not the model's
    /// value (the promotion gate owns that question).
    #[test]
    fn real_folding_mlp_scores_the_installed_model() {
        let dir = std::env::var("UKMA_SCORER_MODEL_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let root = std::env::var("USERPROFILE")
                    .or_else(|_| std::env::var("HOME"))
                    .map(std::path::PathBuf::from)
                    .ok()?;
                let dir = root
                    .join(".codegraph")
                    .join("scorer_models")
                    .join("folding-mlp");
                dir.is_dir().then_some(dir)
            });
        let Some(dir) = dir else {
            eprintln!("SKIP real_folding_mlp_scores_the_installed_model (no installed scorer_models/folding-mlp and no UKMA_SCORER_MODEL_DIR)");
            return;
        };
        if std::env::var("ORT_LIB_LOCATION")
            .ok()
            .filter(|s| !s.is_empty())
            .is_none()
        {
            eprintln!("SKIP real_folding_mlp_scores_the_installed_model (ORT_LIB_LOCATION unset)");
            return;
        }
        let model_path = dir.join("model.onnx");
        assert!(
            model_path.is_file(),
            "installed model.onnx missing in {dir:?}"
        );
        let scorer = embedding_engine::MlpScorer::load(&model_path.to_string_lossy())
            .expect("the installed folding-MLP must load");
        // A complete, neutral 22-d vector in the fixed §22.2 order.
        let features = vec![0.5f32; embedding_engine::FOLDING_MLP_INPUT_DIM];
        let score = scorer.score(&features).expect("score the neutral vector");
        assert!(
            (0.0..=1.0).contains(&score),
            "the sigmoid graph must bound the score: {score}"
        );
        let again = scorer.score(&features).expect("determinism run");
        assert_eq!(score, again, "the graph must be deterministic");
        // An incomplete vector is refused, not zero-filled (§22.2).
        let short = vec![0.5f32; embedding_engine::FOLDING_MLP_INPUT_DIM - 1];
        assert!(scorer.score(&short).is_err());
        eprintln!("OK real_folding_mlp_scores_the_installed_model: score={score:.4}");
    }

    /// Authorization/availability path: a profile other than the loaded one
    /// must be reported unavailable (no cross-profile inference).
    #[test]
    fn real_model_wrong_profile_is_unavailable() {
        let Some(cfg) = config() else {
            eprintln!("SKIP real_model_wrong_profile_is_unavailable (env not set)");
            return;
        };
        let embedder = load(&cfg).expect("real model must load");
        let other = cfg.other_profile;
        assert!(
            !embedder.model_available(other),
            "a different profile must not be available: {other}"
        );
        assert!(
            matches!(
                embedder.embed(other, &["x".to_string()]),
                Err(EmbeddingError::ModelUnavailable { .. })
            ),
            "cross-profile embed must be unavailable"
        );
        eprintln!(
            "OK real_model_wrong_profile_is_unavailable ({})",
            cfg.profile_id
        );
    }
}

#[cfg(not(feature = "onnx"))]
mod no_onnx {
    #[test]
    fn real_model_tests_require_the_onnx_feature() {
        eprintln!("SKIP real model tests (build with --features onnx)");
    }
}
