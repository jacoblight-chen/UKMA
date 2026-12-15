//! The optional vector channel for the harness (M9-S16 expansion).
//!
//! `--embedding static` wires a real embedding model (the model2vec static
//! lookup table, CodeGraph `jina-code-static-256` convention) into the
//! harness's `MemoryService`, so a report can claim the vector channel ran:
//! the corpus is embedded at index time, the query is embedded at search
//! time, and the two channels are fused with RRF (§24.2).
//!
//! Two honesty rules, shared with the judge arm:
//!
//! 1. **Fail closed, by name.** A run that asked for a vector channel and
//!    cannot load one is a named refusal (exit 1), never a silent downgrade
//!    to lexical-only that would still print a "vector" report.
//! 2. **A test double is not a quality claim.** The wiring can be exercised
//!    with the repository's toy fixture model (4 dimensions) to prove the
//!    channel executes, but a number measured through a toy model measures
//!    nothing; only a provisioned real model supports a quality claim.

use std::path::PathBuf;
use std::sync::Arc;

use embedding_engine::{resolve_static_model_dir, EmbeddingPort, Model2VecEmbedder, StaticModel};

/// The profile id the static channel registers under (CodeGraph convention).
pub const PROFILE_ID: &str = "static-256";

/// Names accepted by `--embedding`; all resolve to the static channel.
pub const NAMES: &[&str] = &["static", "static-code", "model2vec"];

/// The files a provisioned `static-code` model directory must contain
/// (the `static-code` entry in `models/manifest.json`).
pub const REQUIRED_FILES: &[&str] = &["config.json", "tokenizer.json", "model.safetensors"];

/// A loaded embedding arm: the port plus the facts the report discloses.
pub struct EmbeddingArm {
    embedder: Arc<dyn EmbeddingPort>,
    /// Profile id recorded in the report.
    pub profile_id: String,
    /// Vector dimension the model actually encodes.
    pub dimension: usize,
    /// Where the model was loaded from.
    pub location: PathBuf,
}

impl std::fmt::Debug for EmbeddingArm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbeddingArm")
            .field("profile_id", &self.profile_id)
            .field("dimension", &self.dimension)
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

impl EmbeddingArm {
    /// Resolve and load the static arm.
    ///
    /// Directory order: `dir_override` (`--embedding-dir`), then the
    /// `CODEGRAPH_STATIC_MODEL` environment variable, then the default
    /// `~/.codegraph/static_models/jina-code-static-256` convention. A
    /// missing directory, an unreadable model, or a dimension mismatch is a
    /// named error — the caller exits 1 rather than degrading silently.
    pub fn from_options(name: &str, dir_override: Option<&str>) -> Result<Self, String> {
        if !NAMES.contains(&name) {
            return Err(format!(
                "unknown --embedding `{name}`; the only channel is `static` (model2vec)"
            ));
        }
        let dir = resolve_dir(dir_override);
        if !dir.is_dir() {
            return Err(format!(
                "the static embedding model is not provisioned: `{}` does not exist.\n\
                 Provision it with `ukma model install static-code --from <staged-dir>` \
                 (it stages config.json, tokenizer.json and model.safetensors), or point \
                 --embedding-dir / CODEGRAPH_STATIC_MODEL at an existing model directory. \
                 The harness refuses to run a vector-channel report on a lexical-only \
                 channel.",
                dir.display()
            ));
        }
        let missing: Vec<&str> = REQUIRED_FILES
            .iter()
            .filter(|name| !dir.join(*name).is_file())
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "the static embedding model is not provisioned: `{}` is missing {}.\n\
                 Provision it with `ukma model install static-code --from <staged-dir>` \
                 (it stages config.json, tokenizer.json and model.safetensors), or point \
                 --embedding-dir / CODEGRAPH_STATIC_MODEL at a model directory containing \
                 all of them. The harness refuses to run a vector-channel report on a \
                 lexical-only channel.",
                dir.display(),
                missing.join(", ")
            ));
        }
        let config = StaticModel::from_dir(&dir).map_err(|error| {
            format!(
                "the static embedding model in `{}` could not be read: {error}",
                dir.display()
            )
        })?;
        let dimension = config.dim();
        let embedder = Model2VecEmbedder::load(&dir, PROFILE_ID, dimension).map_err(|error| {
            format!(
                "the static embedding model in `{}` could not be loaded: {error}",
                dir.display()
            )
        })?;
        Ok(Self {
            embedder: Arc::new(embedder),
            profile_id: PROFILE_ID.to_string(),
            dimension,
            location: dir,
        })
    }

    /// The embedding port, for `MemoryService::with_embedder`.
    pub fn embedder(&self) -> Arc<dyn EmbeddingPort> {
        self.embedder.clone()
    }
}

fn resolve_dir(dir_override: Option<&str>) -> PathBuf {
    if let Some(dir) = dir_override.filter(|value| !value.trim().is_empty()) {
        return PathBuf::from(dir);
    }
    resolve_static_model_dir().unwrap_or_else(|| {
        PathBuf::from("~")
            .join(".codegraph")
            .join("static_models")
            .join("jina-code-static-256")
    })
}

/// The repository's toy fixture model (4 dimensions): enough to prove the
/// loading and search paths execute, NOT enough to support a quality claim.
#[cfg(test)]
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("crates")
        .join("embedding-engine")
        .join("tests")
        .join("fixtures")
        .join("static_bpe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_channel_name_is_refused() {
        let error = EmbeddingArm::from_options("hash", None).unwrap_err();
        assert!(error.contains("unknown --embedding"), "got: {error}");
    }

    #[test]
    fn a_missing_model_directory_is_a_named_refusal() {
        let error = EmbeddingArm::from_options("static", Some("/definitely/not/here")).unwrap_err();
        assert!(
            error.contains("/definitely/not/here") && error.contains("not provisioned"),
            "the refusal must name the directory: {error}"
        );
    }

    #[test]
    fn the_fixture_model_loads_and_encodes() {
        let arm = EmbeddingArm::from_options("static", Some(fixture_dir().to_str().unwrap()))
            .expect("the repository fixture must load");
        assert_eq!(arm.dimension, 4, "the fixture is 4-dimensional");
        assert_eq!(arm.profile_id, PROFILE_ID);
        let vectors = arm
            .embedder()
            .embed(PROFILE_ID, &["hello world".to_string()])
            .expect("the fixture encodes");
        assert_eq!(vectors.len(), 1);
        assert_eq!(vectors[0].len(), 4);
    }

    /// A unique scratch directory per call (the `process::id()` reuse lesson
    /// from the cli worker tests); the caller cleans it up.
    fn scratch_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ukma-meval-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_existing_but_modelless_directory_is_a_named_refusal() {
        let dir = scratch_dir("empty-model");
        let error = EmbeddingArm::from_options("static", Some(dir.to_str().unwrap())).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        let path = dir.to_str().unwrap();
        assert!(
            error.contains("not provisioned") && error.contains(path),
            "the refusal must be named and name the directory: {error}"
        );
        // Only the first line carries the missing-file list; the guidance
        // line names all three files unconditionally.
        let named = error
            .split("is missing")
            .nth(1)
            .unwrap()
            .split('\n')
            .next()
            .unwrap();
        for name in REQUIRED_FILES {
            assert!(
                named.contains(name),
                "the refusal must name the missing file {name}: {error}"
            );
        }
    }

    #[test]
    fn a_partially_staged_directory_names_only_what_is_missing() {
        let dir = scratch_dir("partial-model");
        std::fs::write(dir.join("config.json"), b"{}").unwrap();
        let error = EmbeddingArm::from_options("static", Some(dir.to_str().unwrap())).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        // Only the first line carries the missing-file list; the guidance
        // line names all three files unconditionally.
        let named = error
            .split("is missing")
            .nth(1)
            .unwrap()
            .split('\n')
            .next()
            .unwrap();
        assert!(named.contains("tokenizer.json"), "got: {error}");
        assert!(named.contains("model.safetensors"), "got: {error}");
        assert!(
            !named.contains("config.json"),
            "config.json is present, so it must not be listed missing: {error}"
        );
    }
}
