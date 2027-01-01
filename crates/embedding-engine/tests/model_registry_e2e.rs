//! End-to-end functional test of the model profile registry and the
//! embedding/reranker ports (§7.4, PROP-07, DB-004).
//!
//! The existing suites cover `embed_text`, `mem_gate` and `stamp`; this suite
//! covers the registry + port wiring that had no functional test:
//! registration identity rules, language routing, the fail-closed default
//! embedder (`MODEL_UNAVAILABLE` — never a silent zero vector), the
//! deterministic test double, and the selectable-model table.

use embedding_engine::{
    EmbeddingError, EmbeddingModel, EmbeddingPort, HashEmbedder, ModelProfile, ModelRegistry,
    PrivacyPolicy, RerankerPort, UnavailableEmbedder,
};
use storage_ports::Metric;

fn profile(profile_id: &str, dimension: usize, languages: &[&str]) -> ModelProfile {
    ModelProfile {
        profile_id: profile_id.into(),
        model_id: "bge-m3".into(),
        model_revision: "1".into(),
        digest: "sha256:abc".into(),
        tokenizer_revision: "tok-1".into(),
        dimension,
        metric: Metric::Cosine,
        normalization: "l2".into(),
        language_support: languages.iter().map(|lang| lang.to_string()).collect(),
        privacy_policy: PrivacyPolicy::LocalOnly,
    }
}

#[test]
fn registration_enforces_the_profile_identity_rules() {
    let mut registry = ModelRegistry::new();

    // A valid profile registers and is retrievable.
    registry.register(profile("p-384", 384, &["en"])).unwrap();
    assert!(registry.get("p-384").is_some());
    assert!(registry.get("missing").is_none());

    // Re-registering the same id with an identical identity is idempotent.
    registry.register(profile("p-384", 384, &["en"])).unwrap();
    assert_eq!(registry.all().len(), 1);

    // The same id with a different dimension is MODEL_PROFILE_MISMATCH —
    // vectors from two spaces may never share one id (PROP-07).
    match registry.register(profile("p-384", 768, &["en"])) {
        Err(EmbeddingError::ModelProfileMismatch { .. }) => {}
        other => panic!("expected MODEL_PROFILE_MISMATCH, got {other:?}"),
    }
    // A different model revision under the same id is also a mismatch.
    let mut drifted = profile("p-384", 384, &["en"]);
    drifted.model_revision = "2".into();
    assert!(registry.register(drifted).is_err());

    // A different id with a different dimension is fine: profiles coexist.
    registry.register(profile("p-768", 768, &["en"])).unwrap();
    assert_eq!(registry.all().len(), 2);
}

#[test]
fn invalid_profiles_are_rejected_with_invalid_argument() {
    let mut registry = ModelRegistry::new();
    // Zero dimension.
    assert!(registry.register(profile("bad", 0, &["en"])).is_err());
    // No language support.
    assert!(registry.register(profile("bad", 384, &[])).is_err());
    // Blank profile id.
    assert!(registry.register(profile("   ", 384, &["en"])).is_err());
    assert!(registry.all().is_empty(), "nothing invalid was registered");

    // The registered error codes are the closed v1.2.3 set.
    let error = registry.register(profile("bad", 0, &["en"])).unwrap_err();
    assert_eq!(error.code(), "INVALID_ARGUMENT");
}

#[test]
fn language_routing_selects_the_profiles_that_can_serve_a_tag() {
    let mut registry = ModelRegistry::new();
    registry.register(profile("en-only", 384, &["en"])).unwrap();
    registry
        .register(profile("multi", 1024, &["en", "zh"]))
        .unwrap();
    registry.register(profile("wildcard", 256, &["*"])).unwrap();

    let en = registry.for_language("en");
    assert_eq!(en.len(), 3, "wildcard profiles serve every language");
    let zh = registry.for_language("zh");
    assert_eq!(zh.len(), 2, "the en-only profile does not serve zh");
    assert!(registry
        .for_language("fr")
        .iter()
        .any(|p| p.profile_id == "wildcard"));
}

#[test]
fn a_profile_converts_to_the_vector_port_identity() {
    let base = profile("p-384", 384, &["en"]);
    let vector_profile = base.to_vector_profile();
    assert_eq!(vector_profile.profile_id, "p-384");
    assert_eq!(vector_profile.model_id, "bge-m3");
    assert_eq!(vector_profile.dimension, 384);
    assert_eq!(vector_profile.metric, Metric::Cosine);
    assert_eq!(vector_profile.normalization, "l2");

    // comparable_with is exactly the identity the registry enforces.
    assert!(base.comparable_with(&profile("p-384", 384, &["fr"])));
    assert!(!base.comparable_with(&profile("other", 768, &["en"])));
}

#[test]
fn the_default_embedder_fails_closed_with_model_unavailable() {
    let embedder = UnavailableEmbedder;
    // No model is bundled: every call refuses, with the registered code.
    let error = embedder
        .embed("qwen3-embedding-0.6b-int8-1024", &[String::from("hello")])
        .unwrap_err();
    assert_eq!(error.code(), "MODEL_UNAVAILABLE");
    assert!(!embedder.model_available("anything"));

    // The reranker port refuses the same way — never an empty "success".
    let error = embedder
        .rerank("p", "query", &[("a".into(), "text".into())])
        .unwrap_err();
    assert_eq!(error.code(), "MODEL_UNAVAILABLE");
}

#[test]
fn the_test_double_is_deterministic_and_dimension_exact() {
    // Explicitly a wiring double, not a semantic model: determinism and the
    // dimension contract are what this test may claim.
    let embedder = HashEmbedder::new(16);
    let texts = vec![
        String::from("graph traversal"),
        String::from("vector search"),
    ];
    let first = embedder.embed("p", &texts).unwrap();
    let second = embedder.embed("p", &texts).unwrap();
    assert_eq!(first, second, "the double is deterministic");
    assert_eq!(first.len(), 2);
    for vector in &first {
        assert_eq!(vector.len(), 16, "the declared dimension is exact");
        let norm: f32 = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5, "vectors are unit-normalised");
    }
    // An empty batch embeds to an empty list (no phantom vectors).
    assert!(embedder.embed("p", &[]).unwrap().is_empty());
}

#[test]
fn the_selectable_model_table_is_consistent() {
    // The default is the registered 1024-dim multilingual INT8 model
    // (`bge-m3-int8`, ML-B8); qwen3 stays selectable but is not the default.
    assert_eq!(EmbeddingModel::default(), EmbeddingModel::BgeM3Int8);
    assert_eq!(EmbeddingModel::DEFAULT, EmbeddingModel::BgeM3Int8);

    // Every name parses back to itself, and the CodeGraph aliases resolve to
    // the static channel.
    for name in EmbeddingModel::NAMES {
        let model = EmbeddingModel::from_name(name).expect("name parses");
        assert_eq!(model.name(), *name);
    }
    for alias in ["static", "static-code", "model2vec"] {
        assert_eq!(
            EmbeddingModel::from_name(alias),
            Some(EmbeddingModel::Static)
        );
    }
    assert_eq!(EmbeddingModel::from_name("nope"), None);

    // Name / profile id / dimension / ONNX requirement stay consistent.
    assert_eq!(EmbeddingModel::BgeSmall.dimension(), 384);
    assert_eq!(EmbeddingModel::Static.dimension(), 256);
    assert_eq!(EmbeddingModel::Qwen3Embedding06bInt8.dimension(), 1024);
    assert!(!EmbeddingModel::Static.requires_onnx());
    assert!(EmbeddingModel::BgeM3Int8.requires_onnx());
    assert!(!EmbeddingModel::Static.profile_id().is_empty());
}

#[test]
fn a_registered_profile_feeds_the_test_double_without_mismatch() {
    // Wiring check: the registry profile and the double agree on the
    // dimension, so a caller can register then embed under the same id.
    let mut registry = ModelRegistry::new();
    let model = profile("static-256", 256, &["*"]);
    registry.register(model.clone()).unwrap();

    let embedder = HashEmbedder::new(
        registry
            .get("static-256")
            .expect("profile registered")
            .dimension,
    );
    let vectors = embedder
        .embed("static-256", &[String::from("fn main() {}")])
        .unwrap();
    assert_eq!(vectors[0].len(), 256);
}
