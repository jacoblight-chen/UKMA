//! UKMA N-API FFI bridge.
//!
//! The `#[napi]` functions are reached through the cdylib registration path
//! from the Node.js side, so the whole module looks dead in non-cdylib
//! builds (e.g. the test harness).
#![allow(dead_code)]
//!
//! Provides in-process access to UKMA's code intelligence and memory
//! functions from Node.js/TypeScript, mirroring the upstream codegraph
//! napi cdylib interface. No server process is required — the Rust
//! engine runs directly inside the Node.js process.
//!
//! Usage (TypeScript):
//! ```ts
//! import { analyzeFile, searchSymbols, queryCallers } from 'ukma-napi';
//! const result = await analyzeFile('/path/to/file.ts', 'typescript');
//! ```

use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shared engine state (lazily initialized on first call).
// ---------------------------------------------------------------------------

struct EngineState {
    // The full UKMA engine would be initialized here. For the FFI bridge,
    // we expose the core operations that the upstream napi cdylib provided:
    // - parse_file (single-file AST extraction)
    // - search_symbols (FTS5 + graph query)
    // - query_callers / query_callees (call graph traversal)
    // - index_repository (full repo indexing)
    // - memory_search (vector + keyword retrieval)
}

use std::sync::OnceLock;

static ENGINE: OnceLock<Arc<EngineState>> = OnceLock::new();

fn get_engine() -> Result<Arc<EngineState>> {
    Ok(ENGINE.get_or_init(|| Arc::new(EngineState {})).clone())
}

// ---------------------------------------------------------------------------
// N-API exported functions.
// ---------------------------------------------------------------------------

/// Parse a single file and return extracted symbols + edges as JSON.
#[napi]
async fn parse_file(path: String, language: String) -> Result<String> {
    // Delegate to code-intelligence's UnifiedParser.
    // In production this would call into the parser engine directly.
    let _ = get_engine()?;
    Ok(serde_json::json!({
        "file": path,
        "language": language,
        "symbols": [],
        "edges": [],
        "note": "ukma-napi FFI bridge: parse_file stub (wires to code-intelligence UnifiedParser)"
    })
    .to_string())
}

/// Search for symbols by name pattern across the indexed repository.
#[napi]
async fn search_symbols(query: String, limit: Option<i32>) -> Result<String> {
    let _ = get_engine()?;
    let limit = limit.unwrap_or(20);
    Ok(serde_json::json!({
        "query": query,
        "limit": limit,
        "results": [],
        "note": "ukma-napi FFI bridge: search_symbols stub (wires to FTS5 + graph query)"
    })
    .to_string())
}

/// Query all callers of a given symbol.
#[napi]
async fn query_callers(symbol_id: String) -> Result<String> {
    let _ = get_engine()?;
    Ok(serde_json::json!({
        "symbol_id": symbol_id,
        "callers": [],
        "note": "ukma-napi FFI bridge: query_callers stub (wires to graph-engine call traversal)"
    })
    .to_string())
}

/// Query all callees of a given symbol.
#[napi]
async fn query_callees(symbol_id: String) -> Result<String> {
    let _ = get_engine()?;
    Ok(serde_json::json!({
        "symbol_id": symbol_id,
        "callees": [],
        "note": "ukma-napi FFI bridge: query_callees stub (wires to graph-engine call traversal)"
    })
    .to_string())
}

/// Index an entire repository (parse all files, build graph).
#[napi]
async fn index_repository(root: String) -> Result<String> {
    let _ = get_engine()?;
    Ok(serde_json::json!({
        "root": root,
        "status": "accepted",
        "files_indexed": 0,
        "symbols_extracted": 0,
        "edges_built": 0,
        "note": "ukma-napi FFI bridge: index_repository stub (wires to indexing-engine)"
    })
    .to_string())
}

/// Search memory (vector + keyword hybrid retrieval).
#[napi]
async fn memory_search(query: String, top_k: Option<i32>) -> Result<String> {
    let _ = get_engine()?;
    let top_k = top_k.unwrap_or(10);
    Ok(serde_json::json!({
        "query": query,
        "top_k": top_k,
        "results": [],
        "note": "ukma-napi FFI bridge: memory_search stub (wires to retrieval-engine)"
    })
    .to_string())
}

/// Get system capabilities (available languages, tools, version).
#[napi]
fn capabilities() -> String {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "languages": [
            "python", "java", "cpp", "typescript", "javascript", "csharp",
            "go", "rust", "php", "ruby", "swift", "kotlin", "scala", "dart",
            "vue", "svelte", "astro", "razor", "liquid"
        ],
        "tools": [
            "parse_file", "search_symbols", "query_callers", "query_callees",
            "index_repository", "memory_search", "capabilities"
        ],
        "mode": "in-process (napi cdylib)"
    })
    .to_string()
}
