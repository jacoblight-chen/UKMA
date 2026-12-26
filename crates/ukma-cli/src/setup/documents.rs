//! The document stage of `ukma init` (the 1C/2B/3B decision).
//!
//! `ukma init` gains a second scan besides the code snapshot: every file whose
//! extension maps to a format the document parsers consume (markdown, plain
//! text, HTML, PDF text layers, DOCX containers) is parsed and recorded into
//! `.ukma/documents.db` — a store **separate** from the code snapshot, because
//! the snapshot's `FileRow.content` is text and binary artifacts must never
//! enter it (3B: the document scan applies relaxed rules; the code snapshot
//! stays text-only by construction).
//!
//! The analysis half of the stage (requirement candidates + the architecture
//! document) runs when the architecture-facts port is offered (the 1C gate,
//! loosened): the analysis is deterministic — the requirement extraction is
//! the normative-keyword profile, the architecture document renders the
//! code-graph facts — so a wired LLM is not a precondition. When the port is
//! absent the stage still parses and records every document, and the report
//! names exactly what was skipped (ADR-022: a capability gap is reported,
//! never silently degraded). A repository whose snapshot has no parseable
//! code still records its requirement candidates; its architecture document
//! degrades to a named refusal, never failing the run.
//!
//! Incrementality: a file whose SHA-256 is unchanged since the last run is not
//! re-parsed. A gate transition (open → closed or back) re-parses everything,
//! so a record never sits in the store with a stale "analysis" shape — an
//! empty `requirements_json` then always means "the gate was open and there
//! were no candidates".

use std::path::{Path, PathBuf};
use std::sync::Arc;

use document_intelligence::domain::{
    DocumentError, DocumentIngest, DocumentSource, ExtractRequirements, GenerateArchitectureDoc,
    GetDocument, ListDocSources, PageRequest,
};
use document_intelligence::parsers::{DocumentParserPort, DocumentParsers};
use document_intelligence::service::{DocumentService, EXTRACTOR_PROFILE, MAX_PREVIEW_BYTES};
use document_intelligence::FileDocumentSourcePort;
use sha2::{Digest, Sha256};
use storage_ports::snapshot::CacheError;
use ukma_adapter_sqlite::documents::{DocRecord, SqliteDocumentCache};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

use super::{now_rfc3339, project::PROJECT_DIR, SetupError};

/// Largest artifact this stage will parse (the domain's own cap).
const MAX_DOC_BYTES: u64 = MAX_PREVIEW_BYTES;

/// One document file the relaxed scan found.
#[derive(Debug, Clone)]
struct Candidate {
    /// Repo-relative path with `/` separators (the record key).
    rel: String,
    /// Absolute path on disk (what the source port reads).
    abs: PathBuf,
    /// Media type mapped from the extension.
    media_type: &'static str,
    /// Artifact size in bytes.
    size: u64,
    /// SHA-256 of the artifact bytes (64 hex characters).
    sha256: String,
}

/// What the document stage needs from its caller.
pub struct DocumentStageOptions {
    /// The roots to scan (the project root plus `--workspace` additions).
    pub roots: Vec<PathBuf>,
    /// Repo-relative path globs to skip (`--exclude`, repeatable).
    pub excludes: Vec<String>,
    /// Cap on the number of documents scanned (`--max-files`).
    pub max_files: Option<usize>,
    /// The architecture-facts port (the 1C gate). `None` keeps the analysis
    /// closed: the stage records parsed blocks only and says so.
    pub architecture_port: Option<Arc<dyn document_intelligence::service::ArchitectureFactsPort>>,
    /// Repository id the architecture document is generated for.
    pub repository_id: String,
    /// The code snapshot revision the architecture facts are read from.
    pub code_revision: String,
}

/// What one document-stage run did.
#[derive(Debug)]
pub struct DocumentStageReport {
    /// Documents the scan considered (within size and cap limits).
    pub scanned: usize,
    /// Documents parsed and recorded this run.
    pub parsed: usize,
    /// Documents whose SHA-256 was unchanged (not re-parsed).
    pub unchanged: usize,
    /// Documents skipped for exceeding the size cap.
    pub too_large: usize,
    /// Documents whose parse or ingest failed, with the reason.
    pub failed: Vec<(String, String)>,
    /// Records deleted because their file is gone.
    pub removed: usize,
    /// The content-addressed revision of the record set (40 hex).
    pub revision: String,
    /// The honest analysis outcome: what ran, or what was skipped and why.
    pub analysis: String,
    /// Requirement candidates recorded (0 when the gate was closed).
    pub requirements: usize,
    /// Whether the architecture document was generated and recorded.
    pub architecture_doc: bool,
}

/// The document cache path of a project.
pub fn documents_db_path(root: &Path) -> PathBuf {
    root.join(PROJECT_DIR).join("documents.db")
}

/// Resolve the stage options from the code snapshot.
///
/// The 1C gate is the architecture port alone (loosened): the analysis is
/// deterministic — the requirement extraction is the normative-keyword
/// profile, the architecture document renders the code-graph facts — so the
/// port is built over the snapshot rows unconditionally (the code service is
/// cheap to construct; nothing parses until a fact is asked for). A
/// repository whose snapshot has no parseable code still gets its requirement
/// candidates; its architecture document degrades to a named refusal.
pub fn resolve_stage_options(
    roots: &[PathBuf],
    index_options: &ukma_mcp::index::IndexOptions,
    rows: &[storage_ports::snapshot::FileRow],
    code_revision: &str,
    repository_id: &str,
) -> DocumentStageOptions {
    let sources = Arc::new(
        code_intelligence::service::InMemorySources::new()
            .with_dirty_commit(code_revision, super::cache::source_files(rows)),
    );
    let code = Arc::new(code_intelligence::service::CodeIntelligenceService::new(
        Arc::new(code_intelligence::parsers::engine::UnifiedParser::new()),
        sources,
    ));
    let architecture_port = Some(
        Arc::new(ukma_mcp::handlers::ArchitectureFactsAdapter::new(code))
            as Arc<dyn document_intelligence::service::ArchitectureFactsPort>,
    );
    DocumentStageOptions {
        roots: roots.to_vec(),
        excludes: index_options.excludes.clone(),
        max_files: index_options.max_files,
        architecture_port,
        repository_id: repository_id.to_string(),
        code_revision: code_revision.to_string(),
    }
}

/// Map a file name to a media type by extension. `None` for every file the
/// document parsers do not consume (the code snapshot's territory).
fn media_type_of(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    let extension = lower.rsplit('.').next()?;
    match extension {
        "md" | "markdown" => Some("text/markdown"),
        "txt" => Some("text/plain"),
        "html" | "htm" => Some("text/html"),
        "pdf" => Some("application/pdf"),
        "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        _ => None,
    }
}

/// The document-stage entry point: scan, parse, record.
///
/// A cache that cannot be opened is a typed error — the stage never silently
/// degrades to "no documents".
pub fn run(root: &Path, options: &DocumentStageOptions) -> Result<DocumentStageReport, SetupError> {
    let db_path = documents_db_path(root);
    let cache = SqliteDocumentCache::open(&db_path).map_err(|error| SetupError::Documents {
        path: db_path.clone(),
        detail: error.to_string(),
    })?;

    // The analysis gate (1C, loosened): the architecture port alone. The
    // analysis is deterministic (keyword extraction + code-graph rendering),
    // so a wired LLM is not a precondition.
    let analysis_full = options.architecture_port.is_some();
    let analysis_state = if analysis_full { "full" } else { "blocks-only" };
    // A gate transition re-parses everything so no record keeps a stale
    // analysis shape (an empty candidates list must always mean "the gate was
    // open and there were none").
    let gate_changed = cache
        .meta("analysis_state")
        .map_err(|error| cache_error(&db_path, error))?
        .as_deref()
        != Some(analysis_state);

    // One service for the whole run: parsers + the local-file source port; the
    // architecture port joins only when the gate offers it.
    let mut service = DocumentService::new(
        Arc::new(DocumentParsers::new()),
        Arc::new(FileDocumentSourcePort::new()),
    );
    if let Some(port) = &options.architecture_port {
        service = service.with_architecture_port(port.clone());
    }
    let parser_version = DocumentParsers::new().parser_version();

    // 1. The relaxed scan (3B): document formats are in scope even though the
    //    code snapshot would never read their bytes.
    let (candidates, too_large) = collect_candidates(root, options)?;
    let revision = revision_of(&candidates);

    // 2. Parse and record, one file at a time.
    let mut parsed = 0usize;
    let mut unchanged = 0usize;
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut requirements = 0usize;
    for candidate in &candidates {
        let existing = cache
            .record(&candidate.rel)
            .map_err(|error| cache_error(&db_path, error))?;
        if !gate_changed
            && existing
                .as_ref()
                .is_some_and(|record| record.sha256 == candidate.sha256)
        {
            unchanged += 1;
            continue;
        }
        match ingest_one(
            &service,
            parser_version,
            candidate,
            &revision,
            analysis_full,
        ) {
            Ok(record) => {
                requirements += count_json_items(&record.requirements_json);
                cache
                    .upsert(&record)
                    .map_err(|error| cache_error(&db_path, error))?;
                parsed += 1;
            }
            Err(error) => failed.push((candidate.rel.clone(), error.to_string())),
        }
    }

    // 3. Tombstones: files that no longer exist lose their records.
    let keep: Vec<String> = candidates.iter().map(|c| c.rel.clone()).collect();
    let removed = cache
        .delete_except(&keep)
        .map_err(|error| cache_error(&db_path, error))?;

    // 4. The architecture document (gate: full analysis only).
    let mut architecture_doc = false;
    let analysis = if analysis_full {
        match service.generate_architecture_doc(
            &ctx(&["document:analyze"]),
            &GenerateArchitectureDoc {
                repository_id: options.repository_id.clone(),
                revision: options.code_revision.clone(),
                title: None,
            },
        ) {
            Ok(doc) => {
                cache
                    .set_meta("architecture_markdown", &doc.markdown)
                    .map_err(|error| cache_error(&db_path, error))?;
                architecture_doc = true;
                format!(
                    "ran ({} requirement candidates, architecture doc with {} sections)",
                    requirements,
                    doc.sections.len()
                )
            }
            Err(error) => format!(
                "architecture doc failed: {error} (documents recorded, analysis incomplete)"
            ),
        }
    } else {
        "skipped: architecture port unavailable — documents were parsed and \
         recorded; the requirement extraction and the architecture document \
         run when the code snapshot offers the architecture port"
            .to_string()
    };

    // 5. The record-set meta.
    cache
        .set_meta("revision", &revision)
        .map_err(|error| cache_error(&db_path, error))?;
    cache
        .set_meta("analysis_state", analysis_state)
        .map_err(|error| cache_error(&db_path, error))?;
    cache
        .set_meta("updated_at", &now_rfc3339())
        .map_err(|error| cache_error(&db_path, error))?;
    if !architecture_doc {
        // A closed (or failed) gate must not leave a stale document behind.
        let _ = cache.set_meta("architecture_markdown", "");
    }

    Ok(DocumentStageReport {
        scanned: candidates.len(),
        parsed,
        unchanged,
        too_large,
        failed,
        removed,
        revision,
        analysis,
        requirements,
        architecture_doc,
    })
}

/// Parse and record one candidate through the domain service.
fn ingest_one(
    service: &DocumentService,
    parser_version: &str,
    candidate: &Candidate,
    revision: &str,
    analysis_full: bool,
) -> Result<DocRecord, DocumentError> {
    // One context for the whole per-file pass: ingest needs `document:index`,
    // the read-backs need `document:read`, and the (gated) candidate
    // extraction needs `document:analyze` — declaring all three up front is
    // the same reduction the studio applies, and the in-process authorizer
    // checks membership, nothing else.
    let read_ctx = ctx(&["document:read", "document:index", "document:analyze"]);
    let artifact_ref = candidate.abs.to_string_lossy().to_string();
    service.ingest(
        &read_ctx,
        &DocumentIngest {
            source: DocumentSource {
                source_uri: candidate.rel.clone(),
                media_type: candidate.media_type.to_string(),
                content_hash: format!("sha256:{}", candidate.sha256),
                revision: revision.to_string(),
                language_hint: None,
                artifact_ref,
            },
            parser_profile: "document/1".to_string(),
            include_images: true,
            asynchronous: true,
            max_characters: None,
            media_capability: None,
        },
    )?;

    // The domain decides the document id; find it back by the source URI the
    // ingest recorded (the rel path is unique per run).
    let document_id = find_document_id(service, &read_ctx, &candidate.rel)?;

    // Every block, paginated (the domain caps a page at 200).
    let mut blocks: Vec<document_intelligence::domain::DocumentBlock> = Vec::new();
    let mut completeness = String::new();
    let mut cursor = None;
    loop {
        let view = service.get_document(
            &read_ctx,
            &GetDocument {
                document_id: document_id.clone(),
                include_blocks: true,
                page: PageRequest {
                    cursor: cursor.clone(),
                    limit: 200,
                },
            },
        )?;
        if completeness.is_empty() {
            completeness = view.completeness.clone();
        }
        blocks.extend(view.blocks.items);
        match view.blocks.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let block_count = blocks.len() as u32;
    let blocks_json =
        serde_json::to_string(&blocks).map_err(|error| DocumentError::InvalidArgument {
            field: "blocks",
            reason: error.to_string(),
        })?;
    let parser_id = find_summary(service, &read_ctx, &candidate.rel)?
        .map(|summary| summary.parser_id)
        .unwrap_or_else(|| "ukma-document".to_string());

    // Requirement candidates: recorded only under the open gate. The gate
    // transition forces a re-parse, so an empty list here always means "the
    // gate was open and there were none" — never "the gate was closed".
    let mut requirements_json = "[]".to_string();
    if analysis_full {
        let mut candidates_found: Vec<document_intelligence::domain::RequirementCandidate> =
            Vec::new();
        let mut cursor = None;
        loop {
            let page = service.extract_requirements(
                &read_ctx,
                &ExtractRequirements {
                    document_id: document_id.clone(),
                    section_refs: Vec::new(),
                    extractor_profile: EXTRACTOR_PROFILE.to_string(),
                    page: PageRequest {
                        cursor: cursor.clone(),
                        limit: 200,
                    },
                },
            )?;
            candidates_found.extend(page.items);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        requirements_json = serde_json::to_string(&candidates_found).map_err(|error| {
            DocumentError::InvalidArgument {
                field: "requirements",
                reason: error.to_string(),
            }
        })?;
    }

    Ok(DocRecord {
        path: candidate.rel.clone(),
        media_type: candidate.media_type.to_string(),
        size: candidate.size,
        sha256: candidate.sha256.clone(),
        revision: revision.to_string(),
        document_id,
        completeness,
        parser_id,
        parser_version: parser_version.to_string(),
        block_count,
        blocks_json,
        requirements_json,
        created_at: now_rfc3339(),
    })
}

/// Find the document id the ingest produced for one source URI.
fn find_document_id(
    service: &DocumentService,
    ctx: &RequestContext,
    rel: &str,
) -> Result<String, DocumentError> {
    let summary = find_summary(service, ctx, rel)?.ok_or_else(|| DocumentError::NotFound {
        resource: format!("document source {rel}"),
    })?;
    Ok(summary.document_id)
}

/// One page-walked source summary by URI.
fn find_summary(
    service: &DocumentService,
    ctx: &RequestContext,
    rel: &str,
) -> Result<Option<document_intelligence::domain::DocSourceSummary>, DocumentError> {
    let mut cursor = None;
    loop {
        let page = service.list_doc_sources(
            ctx,
            &ListDocSources {
                page: PageRequest {
                    cursor: cursor.clone(),
                    limit: 200,
                },
            },
        )?;
        if let Some(summary) = page.items.into_iter().find(|s| s.source_uri == rel) {
            return Ok(Some(summary));
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok(None),
        }
    }
}

/// The relaxed scan: walk every root, keep document-format files.
///
/// The skip rules are the code scanner's, minus the text assumption: dot-
/// prefixed and secret files stay out, build/cache trees stay out, but the
/// document formats (whose bytes the code snapshot never reads) are in scope.
fn collect_candidates(
    root: &Path,
    options: &DocumentStageOptions,
) -> Result<(Vec<Candidate>, usize), SetupError> {
    let mut candidates = Vec::new();
    let mut too_large = 0usize;
    let mut remaining = options.max_files.unwrap_or(usize::MAX);
    for base in &options.roots {
        walk_documents(
            base,
            root,
            &options.excludes,
            &mut remaining,
            &mut candidates,
            &mut too_large,
        )?;
    }
    candidates.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok((candidates, too_large))
}

/// One root of the relaxed walk (iterative; unreadable directories are
/// skipped, never fatal — a document stage must not fail the init).
#[allow(clippy::too_many_arguments)]
fn walk_documents(
    base: &Path,
    project_root: &Path,
    excludes: &[String],
    remaining: &mut usize,
    candidates: &mut Vec<Candidate>,
    too_large: &mut usize,
) -> Result<(), SetupError> {
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                // The code scanner's directory rules (dot prefixes, build and
                // cache trees) apply unchanged.
                if ukma_mcp::index::is_skipped_dir(&name) {
                    continue;
                }
                stack.push(path);
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            let Some(media_type) = media_type_of(&name) else {
                continue;
            };
            let rel = repo_relative(project_root, &path);
            if excludes
                .iter()
                .any(|glob| ukma_mcp::index::glob_match(glob, &rel))
            {
                continue;
            }
            if *remaining == 0 {
                continue;
            }
            let meta = match std::fs::metadata(&path) {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if !meta.is_file() {
                continue;
            }
            if meta.len() > MAX_DOC_BYTES {
                *too_large += 1;
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(_) => continue,
            };
            *remaining -= 1;
            candidates.push(Candidate {
                rel,
                abs: path,
                media_type,
                size: meta.len(),
                sha256: sha256_hex(&bytes),
            });
        }
    }
    Ok(())
}

/// The repo-relative path with `/` separators (the record key).
fn repo_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The content-addressed revision of the record set: the first 40 hex
/// characters of the SHA-256 over the sorted `(path, sha256)` pairs — the
/// same rule the code snapshot uses, over the document record set.
fn revision_of(candidates: &[Candidate]) -> String {
    // Sorted by path inside the function so the revision is order-insensitive
    // by construction: the same record set always hashes to the same
    // revision, whatever order the scan happened to produce.
    let mut sorted: Vec<&Candidate> = candidates.iter().collect();
    sorted.sort_by(|a, b| a.rel.cmp(&b.rel));
    let mut hasher = Sha256::new();
    for candidate in sorted {
        hasher.update(candidate.rel.as_bytes());
        hasher.update(b"|");
        hasher.update(candidate.sha256.as_bytes());
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    digest[..20]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Count the items of a JSON array (a bad payload counts as 0 — the record's
/// own honesty lives in the payload, not in this counter).
fn count_json_items(json: &str) -> usize {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|value| value.as_array().map(Vec::len))
        .unwrap_or(0)
}

fn cache_error(path: &Path, error: CacheError) -> SetupError {
    SetupError::Documents {
        path: path.to_path_buf(),
        detail: error.to_string(),
    }
}

/// A neutral request context for the setup pipeline: the local development
/// profile trusts the envelope, and the stage declares exactly the scopes it
/// needs (the gateway is not in the loop — this runs against the in-process
/// service).
fn ctx(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "ukma-init-documents".to_string(),
        trace_id: "ukma-init-documents".to_string(),
        scope: ScopeRef {
            tenant_id: "default".to_string(),
            project_id: "default".to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "ukma-init".to_string(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_map_covers_every_supported_format() {
        assert_eq!(media_type_of("README.md"), Some("text/markdown"));
        assert_eq!(media_type_of("notes.MARKDOWN"), Some("text/markdown"));
        assert_eq!(media_type_of("plain.txt"), Some("text/plain"));
        assert_eq!(media_type_of("page.html"), Some("text/html"));
        assert_eq!(media_type_of("page.htm"), Some("text/html"));
        assert_eq!(media_type_of("paper.pdf"), Some("application/pdf"));
        assert_eq!(
            media_type_of("letter.docx"),
            Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
        );
        // Code formats stay out of the document stage.
        assert_eq!(media_type_of("main.rs"), None);
        assert_eq!(media_type_of("app.js"), None);
        assert_eq!(media_type_of("archive.zip"), None);
        assert_eq!(media_type_of("noextension"), None);
    }

    #[test]
    fn the_revision_is_stable_and_content_addressed() {
        let candidate = |rel: &str, sha: &str| Candidate {
            rel: rel.to_string(),
            abs: PathBuf::from(rel),
            media_type: "text/markdown",
            size: 1,
            sha256: sha.to_string(),
        };
        let first = revision_of(&[candidate("a.md", "aa"), candidate("b.md", "bb")]);
        let same = revision_of(&[candidate("b.md", "bb"), candidate("a.md", "aa")]);
        assert_eq!(first, same, "the revision is order-insensitive");
        assert_eq!(first.len(), 40);
        let changed = revision_of(&[candidate("a.md", "cc"), candidate("b.md", "bb")]);
        assert_ne!(first, changed, "a content change moves the revision");
    }

    #[test]
    fn the_rel_path_uses_forward_slashes() {
        let rel = repo_relative(Path::new("/proj"), Path::new("/proj/docs/a.md"));
        assert!(rel.ends_with("docs/a.md"), "got {rel}");
        assert!(!rel.contains('\\') || cfg!(unix), "got {rel}");
    }

    #[test]
    fn the_json_item_counter_reads_arrays_and_refuses_junk() {
        assert_eq!(count_json_items("[]"), 0);
        assert_eq!(count_json_items("[{\"id\":\"a\"},{\"id\":\"b\"}]"), 2);
        // A corrupt payload counts as 0; the record's payload stays as written.
        assert_eq!(count_json_items("not json"), 0);
        assert_eq!(count_json_items("{\"a\":1}"), 0);
    }

    #[test]
    fn a_failed_read_directory_is_skipped_not_fatal() {
        // A path that is not a directory yields no candidates and no error:
        // the document stage must never fail the init over one bad root.
        let base = std::env::temp_dir();
        let missing = base.join("ukma-docs-stage-absent-root");
        let mut remaining = usize::MAX;
        let mut candidates = Vec::new();
        let mut too_large = 0usize;
        walk_documents(
            &missing,
            &base,
            &[],
            &mut remaining,
            &mut candidates,
            &mut too_large,
        )
        .unwrap();
        assert!(candidates.is_empty());
    }
}
