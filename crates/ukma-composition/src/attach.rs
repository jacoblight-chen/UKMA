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
/// Unstated: ML-B8 (step 4) — the default `bge-m3-int8` is attached when the
/// provisioning ledger carries it; an unprovisioned default keeps lexical-only
/// retrieval and is recorded, never a startup error (a default is not the
/// operator's statement). A stated-but-unhonourable embedder is a startup
/// **error**: the same rule as [`attach_reranker`] — an explicit request that
/// cannot be honoured is never silently dropped.
pub fn attach_embedder(service: MemoryService) -> Result<MemoryService, String> {
    let config = ukma_config::load();
    let remote = config
        .embedding
        .base_url
        .value
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(String::from);
    let stated = config
        .embedding
        .model
        .value
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(String::from);
    let Some(model) = stated else {
        // ML-B8 (step 4): an unstated `[embedding] model` means the default
        // `bge-m3-int8` — attached only when the provisioning ledger carries
        // it, otherwise lexical-only and recorded (a default is not the
        // operator's statement, so it is never a startup error). A remote
        // endpoint without a model names nothing to serve: ignored as before.
        if remote.is_some() {
            return Ok(service);
        }
        return Ok(attach_default_embedder(service, &config));
    };
    let model = model.as_str();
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
        return Ok(service.with_embedder(load_local_onnx(&config, m, &model_path)?, m.profile_id()));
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

/// Attach the **default** embedding model when the operator stated none
/// (ML-B8 step 4): `bge-m3-int8` when the provisioning ledger carries it.
///
/// A default is not the operator's statement: an unprovisioned default keeps
/// lexical-only retrieval and is **recorded** on stderr — never a startup
/// error. Likewise a provisioned asset that fails to load degrades to
/// lexical-only with the failure named on stderr (failing startup over an
/// unrequested default would be worse than the missing vector channel).
#[cfg(feature = "onnx")]
fn attach_default_embedder(
    service: MemoryService,
    config: &ukma_config::UkmaConfig,
) -> MemoryService {
    let m = embedding_engine::EmbeddingModel::DEFAULT;
    let Some(dir) = embedding_engine::resolve_onnx_model_dir(m.name()) else {
        eprintln!(
            "ukma-composition: no [embedding] model is stated; the default `{}` has no \
             provisioning root — keeping lexical-only retrieval",
            m.name()
        );
        return service;
    };
    let model_path = dir.join("model.onnx");
    if !model_path.is_file() {
        eprintln!(
            "ukma-composition: no [embedding] model is stated; the default `{}` is not \
             provisioned (no {}) — keeping lexical-only retrieval (run `ukma model install \
             {} --from <dir>` to enable it)",
            m.name(),
            model_path.display(),
            m.name()
        );
        return service;
    }
    match load_local_onnx(config, m, &model_path) {
        Ok(port) => service.with_embedder(port, m.profile_id()),
        Err(error) => {
            eprintln!(
                "ukma-composition: the default embedding model `{}` could not be loaded \
                 ({error}); keeping lexical-only retrieval",
                m.name()
            );
            service
        }
    }
}

/// The no-`onnx` twin: the default `bge-m3-int8` is an ONNX model, so a build
/// without the runtime cannot serve it. A default is not an operator
/// statement — the build's missing feature is the recorded reason, never a
/// startup error.
#[cfg(not(feature = "onnx"))]
fn attach_default_embedder(
    service: MemoryService,
    _config: &ukma_config::UkmaConfig,
) -> MemoryService {
    service
}

/// Load a provisioned ONNX embedding model from `model_path` with the
/// configured pooling and tokenizer. Shared by the stated-model path and the
/// ML-B8 default path so the two cannot drift on pooling or tokenizer rules.
#[cfg(feature = "onnx")]
fn load_local_onnx(
    config: &ukma_config::UkmaConfig,
    m: embedding_engine::EmbeddingModel,
    model_path: &std::path::Path,
) -> Result<Arc<dyn embedding_engine::EmbeddingPort>, String> {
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
            // An unreadable tokenizer falls back to the wiring tokenizer: a
            // provisioned model still loads.
            Err(_) => {
                embedding_engine::RealOnnxEmbedder::load(&model_str, m.profile_id(), m.dimension())
            }
        },
        None => embedding_engine::RealOnnxEmbedder::load(&model_str, m.profile_id(), m.dimension()),
    }
    .map_err(|error| {
        format!(
            "embedding model `{}` could not be loaded from {}: {error}",
            m.name(),
            model_path.display()
        )
    })?;
    Ok(Arc::new(real))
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

/// Attach the dictionary-driven CJK analyser (FC-C4 / ML-B1 / ML-E1).
///
/// The source is `UKMA_CJK_ANALYZER` when set and non-empty (the
/// backwards-compatible override), else the `[language] analyzer` setting
/// (the config layer resolves the file layer; an empty env var is "unset",
/// matching the config layer's own precedence).
///
/// Semantics (ML-B1):
/// - `jieba` wires [`cjk::JiebaCjkAnalyzer`] and is the **default** when
///   nothing is stated (`None`, empty or `jieba`);
/// - `char` / `none` keep the domain's historical single-character CJK
///   granularity;
/// - any other value is a named **startup error** (ML-E1) — never a silent
///   downgrade to char granularity.
///
/// CJK segmentation is part of the index's tokenization contract. With the
/// analyser attached, the first index rebuild after start re-tokenizes every
/// document, so an existing deployment sees word-level retrieval after one
/// rebuild — no manual migration step.
pub fn attach_cjk_analyzer(service: MemoryService) -> Result<MemoryService, String> {
    let config = ukma_config::load();
    let configured = std::env::var("UKMA_CJK_ANALYZER")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            config
                .language
                .analyzer
                .value
                .as_deref()
                .map(|value| value.trim().to_string())
        });
    match configured.as_deref() {
        // ML-B1: the default is `jieba` — the dictionary analyser is the
        // shipped behaviour when nothing (or an empty value) is stated.
        None | Some("") | Some("jieba") => {
            Ok(service.with_cjk_analyzer(Arc::new(cjk::JiebaCjkAnalyzer::new())))
        }
        Some("char") | Some("none") => Ok(service),
        Some(other) => Err(format!(
            "UKMA_CJK_ANALYZER / [language] analyzer has an unrecognised value `{other}`; \
             expected one of: jieba, char, none (a named startup refusal, never a \
             silent fallback to char granularity)"
        )),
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
