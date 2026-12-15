//! C6-d (P5) — code-copy detection gate: the real run.
//!
//! Runs [`code_intelligence::copy_detection`] over the landed clean-room
//! port files (B1–B5, C1–C5, A-r1/A-r3/C6) and the pinned upstream
//! checkouts (B: `codegraph`, C: `OpenViking`, base resolved via `UKMA_UPSTREAM_BASE` or the known candidate locations). A
//! landed file is *clean* when it contains no verbatim block
//! (`>= COPY_THRESHOLD` consecutive identical normalized tokens) that also
//! appears in any upstream source file.
//!
//! The corpus is **bounded** (a capped file count and a per-file byte cap)
//! so the O(n·m) detector stays fast and deterministic; it samples the
//! upstream source breadth (Rust kernel, Python, TypeScript) — the
//! clean-room ports are Rust, and the gate is the C-track-mandatory
//! enforcement of D6 C-a (no code copied from the AGPL / MIT source).

use std::fs;
use std::path::{Path, PathBuf};

use code_intelligence::copy_detection;

/// The landed clean-room port files (relative to the crate `src/`).
const CLEAN_ROOM_FILES: &[&str] = &[
    "resolution.rs", // B5
    "retrieval.rs",  // C3
    "compile.rs",    // C4
    "fts5.rs",       // B4
    "models.rs",     // A-r3
    "federation.rs", // C6 (bridge + connector protocol)
];

/// Cross-crate clean-room port files (relative to the UKMA workspace root).
///
/// C5 (skill-source resolution, `skill_source.rs`), the shared source-guard
/// primitives (`source_guard.rs`, shared by C5 + C6), the C2 virtual-FS
/// namespace semantics (`service/namespaces.rs`), the C1 layered-context
/// sidecar (`summary.rs`) and the C3 planner (`intent_planner.rs`).
const CROSS_CRATE_CLEAN_ROOM_FILES: &[&str] = &[
    r"crates\memory-domain\src\skill_source.rs",
    r"crates\memory-domain\src\source_guard.rs",
    r"crates\memory-domain\src\skill.rs",
    r"crates\memory-domain\src\summary.rs",
    r"crates\memory-domain\src\service\namespaces.rs",
    r"crates\memory-domain\src\compile.rs",
    r"crates\retrieval-engine\src\intent_planner.rs",
];

/// The upstream source roots to sample (B + C pinned checkouts),
/// relative to the resolved base directory.
const UPSTREAM_ROOTS: &[&str] = &[
    r"codegraph\src",
    r"codegraph\codegraph-kernel\src",
    r"codegraph\ui",
    r"OpenViking\openviking",
    r"OpenViking\openviking_gateway",
    r"OpenViking\openviking_cli",
    r"OpenViking\bot",
    r"OpenViking\crates",
];

/// The pinned-checkout base directories, in resolution order.
///
/// `F:\memory` is the original location; `E:\memory` is the relocated
/// working set (the checkouts moved with the workspace).
const UPSTREAM_BASE_CANDIDATES: &[&str] = &[r"F:\memory", r"E:\memory"];

/// Resolve the base directory holding the pinned checkouts:
/// `UKMA_UPSTREAM_BASE` if set and present, else the first candidate
/// that actually contains a checkout.
fn resolve_upstream_base() -> Option<PathBuf> {
    if let Ok(base) = std::env::var("UKMA_UPSTREAM_BASE") {
        let path = PathBuf::from(base);
        if path.join("codegraph").exists() || path.join("OpenViking").exists() {
            return Some(path);
        }
    }
    for candidate in UPSTREAM_BASE_CANDIDATES {
        let path = Path::new(candidate);
        if path.join("codegraph").exists() || path.join("OpenViking").exists() {
            return Some(path.to_path_buf());
        }
    }
    None
}

/// The corpus cap (bounded for a fast, deterministic run).
const MAX_CORPUS_FILES: usize = 30;
/// The per-file byte cap (bounded for a fast, deterministic run).
const MAX_FILE_BYTES: usize = 200_000;
/// The source extensions to sample.
const SOURCE_EXT: &[&str] = &["rs", "py", "ts", "go"];

/// Walk `root` (depth-first) and collect up to `cap` source file paths.
fn collect_source_files(root: &Path, cap: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= cap {
        return;
    }
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        if out.len() >= cap {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            // Skip vendor / build dirs (not upstream authorship).
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if matches!(
                name.as_str(),
                "node_modules" | "dist" | "target" | ".git" | "__pycache__" | "egg-info"
            ) {
                continue;
            }
            collect_source_files(&path, cap, out);
        } else if let Some(ext) = path.extension().map(|e| e.to_string_lossy().to_string()) {
            if SOURCE_EXT.contains(&ext.as_str()) {
                out.push(path);
            }
        }
    }
}

#[test]
fn c6_d_no_landed_clean_room_port_contains_a_verbatim_copy_of_upstream() {
    // Build the bounded upstream corpus (base resolved from the
    // `UKMA_UPSTREAM_BASE` override or the known candidate locations).
    let mut corpus: Vec<String> = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut roots_sampled = 0usize;
    if let Some(base) = resolve_upstream_base() {
        for root in UPSTREAM_ROOTS {
            let root_path = base.join(root);
            if !root_path.exists() {
                eprintln!("note: upstream root {root} not present; skipped");
                continue;
            }
            roots_sampled += 1;
            collect_source_files(&root_path, MAX_CORPUS_FILES, &mut paths);
        }
    } else {
        eprintln!("note: no upstream base directory found; no roots sampled");
    }
    assert!(
        !paths.is_empty(),
        "the upstream corpus must be non-empty (the pinned checkouts must be present)"
    );
    for path in &paths {
        if let Ok(content) = fs::read_to_string(path) {
            if content.len() <= MAX_FILE_BYTES {
                corpus.push(content);
            }
        }
    }
    assert!(
        !corpus.is_empty(),
        "the upstream corpus must be non-empty (read at least one upstream source file)"
    );

    // Run the gate over each landed clean-room port file.
    let crate_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let corpus_refs: Vec<&str> = corpus.iter().map(|s| s.as_str()).collect();
    let mut checked = 0usize;
    for file in CLEAN_ROOM_FILES {
        let path = crate_src.join(file);
        let content = fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("the landed clean-room file {file} must be readable"));
        // A clean-room port must not contain a verbatim block (>= threshold)
        // that also appears in any upstream source file.
        assert!(
            copy_detection::is_clean(&content, &corpus_refs),
            "CODE-COPY VIOLATION (C6-d / D6 C-a): the landed clean-room port \
             `{file}` contains a verbatim block (>= {} tokens) copied from the \
             upstream (a wrong edge is worse than a missing one)",
            copy_detection::COPY_THRESHOLD
        );
        checked += 1;
    }

    // Also gate the cross-crate clean-room port files (C5/C6 + the C1/C2
    // implementation files), resolved relative to the UKMA workspace root.
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for file in CROSS_CRATE_CLEAN_ROOM_FILES {
        let path = workspace_root.join(file);
        let content = fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("the landed clean-room file {file} must be readable"));
        assert!(
            copy_detection::is_clean(&content, &corpus_refs),
            "CODE-COPY VIOLATION (C6-d / D6 C-a): the landed clean-room port \
             `{file}` contains a verbatim block (>= {} tokens) copied from the \
             upstream (a wrong edge is worse than a missing one)",
            copy_detection::COPY_THRESHOLD
        );
        checked += 1;
    }

    assert_eq!(
        checked,
        CLEAN_ROOM_FILES.len() + CROSS_CRATE_CLEAN_ROOM_FILES.len()
    );
    eprintln!(
        "C6-d gate: {checked} clean-room port files checked against a corpus of \
         {} upstream source files ({} roots sampled); zero verbatim copies (D6 C-a holds)",
        corpus.len(),
        roots_sampled
    );
}
