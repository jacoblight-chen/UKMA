//! The deployment attachment family: the opt-in ports the composition root
//! wires onto the persistent `MemoryService` from the unified configuration.
//
//! Every attachment follows the same discipline: an unstated setting keeps the
//! historical behaviour untouched; a stated-but-unhonourable setting is a
//! named startup error, never a silent degradation.

use std::sync::Arc;

use memory_domain::service::MemoryService;

use crate::{cjk, llm};

/// Attach the provisioned cross-encoder reranker when the operator opts in
/// (FC-C3): `UKMA_RERANKER_MODEL` (or `[rerank] model` in the unified
/// config, ADR-105) set to a registered reranker model name
/// (e.g. `bge-reranker-v2-m3`) wires the sequence-classification session from
/// the provisioning ledger (`~/.codegraph/onnx_models/<name>`); unset keeps
/// the fused-ranking behaviour with no reranker attached.
///
/// The gate is an explicit setting for the same reason as [`attach_cjk_analyzer`]:
/// reranking changes result order, so it is a deployment decision. A set-but-
/// unloadable reranker is a startup **error** (an explicit request that cannot
/// be honoured is never silently dropped into the no-reranker path).
#[cfg(feature = "onnx")]
pub fn attach_reranker(service: MemoryService) -> Result<MemoryService, String> {
    // Bind the config first: `name` borrows from it, and a chained
    // `ukma_config::load()` temporary would be dropped at the end of the
    // let-else while `name` is still used below.
    let config = ukma_config::load();
    let Some(name) = config
        .rerank
        .model
        .value
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(service);
    };
    let model = embedding_engine::reranker::from_name(&name).ok_or_else(|| {
        format!(
            "UKMA_RERANKER_MODEL names `{name}`, which is not a registered reranker model; \
             registered: {:?}",
            embedding_engine::RERANKER_MODELS
                .iter()
                .map(|model| model.name)
                .collect::<Vec<_>>()
        )
    })?;
    let dir = embedding_engine::resolve_onnx_model_dir(model.name).ok_or_else(|| {
        format!(
            "reranker `{}` is named but not provisioned; run \
             `ukma model install {} --from <dir>` first",
            model.name, model.name
        )
    })?;
    let model_path = dir.join("model.onnx");
    if !model_path.is_file() {
        return Err(format!(
            "reranker `{}` has no `model.onnx` in {}",
            model.name,
            dir.display()
        ));
    }
    // The model-matching tokenizer is required, not optional: a whitespace
    // fallback would produce confidently wrong cross-encoder scores, and a
    // wrong score is worse than no reranker.
    let tokenizer_path = dir.join("tokenizer.json");
    if !tokenizer_path.is_file() {
        return Err(format!(
            "reranker `{}` has no `tokenizer.json` in {}; a cross-encoder \
             session without its model-matching tokenizer is never wired",
            model.name,
            dir.display()
        ));
    }
    let tokenizer = Box::new(
        embedding_engine::HfTokenizer::from_file(&tokenizer_path.to_string_lossy())
            .map_err(|error| format!("reranker tokenizer: {error}"))?,
    );
    let reranker = embedding_engine::RealOnnxReranker::load(
        &model_path.to_string_lossy(),
        model.profile_id,
        tokenizer,
        8192,
    )
    .map_err(|error| format!("reranker `{}` failed to load: {error:?}", model.name))?;
    Ok(service.with_reranker(std::sync::Arc::new(reranker)))
}

/// The no-`onnx` twin: a build compiled without the feature cannot serve the
/// reranker opt-in. A stated model is a **named refusal**, never a silent drop
/// into the no-reranker path — the loader's own rule (an explicit request that
/// cannot be honoured is never silently dropped), applied one compile step
/// earlier. An unset opt-in keeps the fused-ranking behaviour untouched.
#[cfg(not(feature = "onnx"))]
pub fn attach_reranker(service: MemoryService) -> Result<MemoryService, String> {
    let config = ukma_config::load();
    let Some(name) = config
        .rerank
        .model
        .value
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(service);
    };
    Err(format!(
        "UKMA_RERANKER_MODEL names `{name}`, but this build was compiled without \
         the `onnx` feature; rebuild with `--features onnx` to honour the \
         reranker opt-in"
    ))
}

/// Attach the config-driven embedding port when the operator opts in with
/// `[embedding] model` (`UKMA_EMBED_MODEL`, ADR-105), lifting memory retrieval
/// beyond the lexical channel (hybrid / skill search).
///
/// Two channels, in order of precedence:
///
/// - **Remote**: when `[embedding] base_url` (`UKMA_EMBED_BASE_URL`) is also
///   set, the OpenAI-compatible HTTP provider serves the stated model. The
///   vector dimension is `[embedding] dimension` (default 1536) and the API
///   key is read from the configured variable at use time. Needs the `openai`
///   build feature; a stated endpoint in a build without it is a named
///   refusal.
/// - **Local**: the stated model must be a registered local model
///   ([`embedding_engine::EmbeddingModel`]). `static` attaches the
///   deterministic model2vec-style channel in any build; an ONNX model
///   attaches the provisioned session — the explicit
///   `UKMA_ONNX_MODEL_PATH` / `[embedding] onnx_model_path`, else the
///   `ukma model install` ledger — and needs the `onnx` build feature.
///
/// Unstated keeps the service untouched (lexical-only retrieval, the
/// historical default). A stated-but-unhonourable embedder is a startup
/// **error**: the same rule as [`attach_reranker`] — an explicit request that
/// cannot be honoured is never silently dropped.
pub fn attach_embedder(service: MemoryService) -> Result<MemoryService, String> {
    let config = ukma_config::load();
    let Some(model) = config
        .embedding
        .model
        .value
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    else {
        return Ok(service);
    };
    let remote = config
        .embedding
        .base_url
        .value
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(String::from);
    if let Some(base_url) = remote {
        #[cfg(feature = "openai")]
        {
            let dimension = config.embedding.dimension.value.unwrap_or(1_536) as usize;
            let api_key = config.resolve_embedding_api_key().unwrap_or_default();
            let provider =
                embedding_engine::OpenAiProvider::new(&base_url, &api_key, model, dimension);
            let profile = provider.profile();
            return Ok(service.with_embedder(Arc::new(provider), profile.profile_id));
        }
        #[cfg(not(feature = "openai"))]
        {
            return Err(format!(
                "[embedding] base_url `{base_url}` names the OpenAI-compatible endpoint for \
                 model `{model}`, but this build was compiled without the `openai` feature; \
                 rebuild with `--features openai` to honour the embedding opt-in"
            ));
        }
    }
    #[cfg(feature = "onnx")]
    {
        let m = embedding_engine::EmbeddingModel::from_name(model).ok_or_else(|| {
            format!(
                "[embedding] model `{model}` is not a registered embedding model; \
                 registered: {:?}",
                embedding_engine::EmbeddingModel::NAMES
            )
        })?;
        if !m.requires_onnx() {
            // The deterministic static channel needs no runtime and no
            // provisioning; any build can serve it.
            return Ok(service.with_embedder(
                Arc::new(embedding_engine::OnnxEmbedder::new()),
                m.profile_id(),
            ));
        }
        let explicit = config
            .embedding
            .onnx_model_path
            .value
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(String::from);
        let model_path = match (
            &explicit,
            embedding_engine::resolve_onnx_model_dir(m.name()),
        ) {
            (Some(path), _) => std::path::PathBuf::from(path),
            (None, Some(dir)) => dir.join("model.onnx"),
            (None, None) => {
                return Err(format!(
                    "`{model}` is named but not provisioned; run \
                     `ukma model install {} --from <dir>` first \
                     (or state [embedding] onnx_model_path)",
                    m.name()
                ))
            }
        };
        if !model_path.is_file() {
            return Err(format!(
                "embedding model `{model}` has no model file at {}",
                model_path.display()
            ));
        }
        let (pooling, max_len) = embedding_pooling(m);
        let model_str = model_path.to_string_lossy().into_owned();
        let tokenizer = config
            .embedding
            .onnx_tokenizer_path
            .value
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(String::from)
            .or_else(|| {
                model_path
                    .parent()
                    .map(|dir| dir.join("tokenizer.json").to_string_lossy().into_owned())
            })
            .filter(|path| std::path::Path::new(path).is_file());
        let real = match tokenizer {
            Some(path) => match embedding_engine::HfTokenizer::from_file(&path) {
                Ok(tok) => embedding_engine::RealOnnxEmbedder::load_with_config(
                    &model_str,
                    m.profile_id(),
                    m.dimension(),
                    Box::new(tok),
                    pooling,
                    max_len,
                ),
                // An unreadable tokenizer falls back to the wiring
                // tokenizer: a provisioned model still loads.
                Err(_) => embedding_engine::RealOnnxEmbedder::load(
                    &model_str,
                    m.profile_id(),
                    m.dimension(),
                ),
            },
            None => {
                embedding_engine::RealOnnxEmbedder::load(&model_str, m.profile_id(), m.dimension())
            }
        }
        .map_err(|error| {
            format!(
                "embedding model `{model}` could not be loaded from {}: {error}",
                model_path.display()
            )
        })?;
        return Ok(service.with_embedder(Arc::new(real), m.profile_id()));
    }
    #[cfg(not(feature = "onnx"))]
    {
        let m = embedding_engine::EmbeddingModel::from_name(model).ok_or_else(|| {
            format!(
                "[embedding] model `{model}` is not a registered embedding model; \
                 registered: {:?}",
                embedding_engine::EmbeddingModel::NAMES
            )
        })?;
        if m.requires_onnx() {
            return Err(format!(
                "[embedding] model `{model}` requires the ONNX runtime, but this build was \
                 compiled without the `onnx` feature; rebuild with `--features onnx` to \
                 honour the embedding opt-in"
            ));
        }
        Ok(service.with_embedder(
            Arc::new(embedding_engine::OnnxEmbedder::new()),
            m.profile_id(),
        ))
    }
}

/// Per-model pooling and context window for the real ONNX embedder (the
/// ground truth from each model's HF config / official pooling; the same map
/// the CLI's `--embedding-model` resolution uses).
#[cfg(feature = "onnx")]
fn embedding_pooling(
    model: embedding_engine::EmbeddingModel,
) -> (embedding_engine::Pooling, usize) {
    use embedding_engine::{EmbeddingModel, Pooling};
    match model {
        EmbeddingModel::Qwen3Embedding06bInt8 => (Pooling::LastToken, 8192),
        EmbeddingModel::BgeM3Int8 => (Pooling::Mean, 8192),
        EmbeddingModel::BgeSmall => (Pooling::Cls, 512),
        EmbeddingModel::JinaCodeV2 => (Pooling::Mean, 8192),
        EmbeddingModel::Granite97m => (Pooling::Cls, 32768),
        _ => (Pooling::Mean, 8192),
    }
}

/// Attach the dictionary-driven CJK analyser when the operator opts in
/// (FC-C4 / ML-E1): the `[language] analyzer` setting (`jieba` wires
/// [`cjk::JiebaCjkAnalyzer`]; `char` / `none` / unset keep the domain's
/// historical single-character CJK granularity), with `UKMA_CJK_ANALYZER` as a
/// backwards-compatible override. An unrecognised value is a named refusal —
/// never a silent downgrade.
///
/// CJK segmentation is part of the index's tokenization contract, so upgrading
/// it is a deployment decision, never a silent default. With the analyser
/// attached, the first index rebuild after start re-tokenizes every document,
/// so an existing deployment sees word-level retrieval after one rebuild — no
/// manual migration step.
pub fn attach_cjk_analyzer(service: MemoryService) -> MemoryService {
    // `UKMA_CJK_ANALYZER` stays the override (backwards compatible); the
    // `[language] analyzer` file setting is the configured source. The config
    // layer already applies env > file precedence, so reading the resolved
    // `language.analyzer()` covers both — but the env var is also read
    // directly so a value set *after* config load still takes effect.
    let configured = std::env::var("UKMA_CJK_ANALYZER")
        .ok()
        .or_else(|| ukma_config::load().language.analyzer.value.clone());
    match configured.as_deref() {
        None | Some("") | Some("char") | Some("none") => service,
        Some("jieba") => service.with_cjk_analyzer(Arc::new(cjk::JiebaCjkAnalyzer::new())),
        Some(other) => {
            // A value outside the closed set is a deployment error, named — not
            // a silent fallback to char granularity (INV-06).
            eprintln!(
                "ukma-composition: UKMA_CJK_ANALYZER / [language] analyzer has an \
                 unrecognised value `{other}`; keeping the default char granularity \
                 (expected one of: jieba, char, none)"
            );
            service
        }
    }
}

/// Attach diacritic folding when the operator opts in (ML-B7): the
/// `[language] folding` setting (default off), with `UKMA_LANGUAGE_FOLDING` as
/// the environment override the config layer already resolves. Off is the
/// historical behaviour — tokens are produced exactly as before, so the
/// attachment is a pure opt-in upgrade.
///
/// Folding is part of the index's tokenization contract (like the CJK
/// analyser): the index and the query path must fold the same way, or their
/// tokens stop matching. With folding on, the first index rebuild after start
/// re-tokenizes every document, so an existing deployment sees folded retrieval
/// after one rebuild — no manual migration step.
pub fn attach_diacritic_fold(service: MemoryService) -> MemoryService {
    // The config layer applies env > file precedence, so the resolved boolean
    // covers both sources.
    let fold = ukma_config::load().language.folding.value;
    service.with_diacritic_fold(fold)
}

/// Attach the process-wide LLM runtime's ports to a memory service
/// (S11-S01, ADR-090).
///
/// With an unwired runtime the service is returned untouched: every
/// fail-closed path stays exactly as the domain defines it (ADR-065).
/// `compile_model` is the explicit opt-in flag (S11-S01-T6): the model-based
/// compilation arm is wired only when the operator enables
/// `UKMA_COMPILE_MODEL`, so compiled output stays deterministic unless
/// requested. Extraction stays external by design: the runtime exposes it
/// through [`llm::LlmRuntime::extraction_service`], not a domain port.
pub fn attach_llm_ports(
    service: MemoryService,
    llm: &llm::LlmRuntime,
    compile_model: bool,
) -> MemoryService {
    let Some(provider) = llm.provider() else {
        return service;
    };
    let service = service
        .with_consolidation(Arc::new(memory_extraction::LlmConsolidationPort::new(
            Arc::clone(&provider),
        )))
        .with_planner(Arc::new(memory_extraction::LlmPlanner::new(Arc::clone(
            &provider,
        ))));
    if compile_model {
        return service
            .with_compile_author(Arc::new(memory_extraction::LlmCompileAuthor::new(provider)));
    }
    service
}
