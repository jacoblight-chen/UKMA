//! Integration tests for the document stage of `ukma init` (1C/2B/3B).
//!
//! Every test runs against its own scratch tree; the gate input (the
//! architecture port) is injected through [`DocumentStageOptions`], so the
//! gate branches are deterministic — no environment variables are read.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use document_intelligence::domain::DocumentError;
use document_intelligence::service::{ArchitectureFacts, ArchitectureFactsPort};
use ukma_adapter_sqlite::documents::SqliteDocumentCache;
use ukma_cli::setup::documents::{self, DocumentStageOptions};
use ukma_mcp::index::IndexOptions;

/// A stub architecture-facts port: one section, no code reading.
struct StubFacts;

impl ArchitectureFactsPort for StubFacts {
    fn facts(
        &self,
        _repository_id: &str,
        _revision: &str,
    ) -> Result<ArchitectureFacts, DocumentError> {
        Ok(ArchitectureFacts {
            section_titles: vec!["Modules".to_string()],
            sections: vec!["- `stub`: 1 file, 1 symbol\n".to_string()],
        })
    }
}

struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ukma-init-docs-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("docs")).expect("scratch docs");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn options(&self, port: bool) -> DocumentStageOptions {
        DocumentStageOptions {
            roots: vec![self.root.clone()],
            excludes: Vec::new(),
            max_files: None,
            architecture_port: port.then(|| {
                std::sync::Arc::new(StubFacts) as std::sync::Arc<dyn ArchitectureFactsPort>
            }),
            repository_id: "test-repo".to_string(),
            code_revision: "a".repeat(40),
        }
    }

    fn cache(&self) -> SqliteDocumentCache {
        SqliteDocumentCache::open(documents::documents_db_path(&self.root)).unwrap()
    }
}

const NORMATIVE_MD: &str = "# Spec\n\nThe system MUST record every parsed block.\n";

#[test]
fn an_absent_port_parses_and_records_blocks_only() {
    let scratch = Scratch::new("closed");
    scratch.write("docs/a.md", NORMATIVE_MD);
    let report = documents::run(&scratch.root, &scratch.options(false)).unwrap();
    assert_eq!(report.parsed, 1);
    assert_eq!(report.scanned, 1);
    assert_eq!(
        report.requirements, 0,
        "the closed gate records no candidates"
    );
    assert!(!report.architecture_doc);
    assert!(
        report.analysis.contains("skipped"),
        "the analysis line names the skip: {}",
        report.analysis
    );
    assert!(
        report.analysis.contains("architecture port"),
        "the skip names the missing port: {}",
        report.analysis
    );
    let record = scratch.cache().record("docs/a.md").unwrap().unwrap();
    let blocks: Vec<serde_json::Value> = serde_json::from_str(&record.blocks_json).unwrap();
    assert!(!blocks.is_empty(), "the parsed blocks are recorded");
    assert_eq!(record.requirements_json, "[]");
    assert_eq!(record.media_type, "text/markdown");
    assert_eq!(record.completeness, "complete");
}

#[test]
fn a_present_port_records_candidates_and_the_architecture_document() {
    let scratch = Scratch::new("open");
    scratch.write("docs/a.md", NORMATIVE_MD);
    let report = documents::run(&scratch.root, &scratch.options(true)).unwrap();
    assert_eq!(report.parsed, 1);
    assert!(report.architecture_doc, "the architecture doc ran");
    assert!(
        report.analysis.contains("ran"),
        "the analysis line says what ran: {}",
        report.analysis
    );
    assert!(
        report.requirements >= 1,
        "the normative sentence produced a candidate: {}",
        report.requirements
    );
    let cache = scratch.cache();
    let record = cache.record("docs/a.md").unwrap().unwrap();
    let candidates: Vec<serde_json::Value> =
        serde_json::from_str(&record.requirements_json).unwrap();
    assert!(!candidates.is_empty(), "candidates are persisted");
    let architecture = cache.meta("architecture_markdown").unwrap().unwrap();
    assert!(architecture.contains("Modules"), "the doc was persisted");
    assert_eq!(
        cache.meta("analysis_state").unwrap().as_deref(),
        Some("full")
    );
}

#[test]
fn an_unchanged_file_is_not_reparsed() {
    let scratch = Scratch::new("incremental");
    scratch.write("docs/a.md", NORMATIVE_MD);
    documents::run(&scratch.root, &scratch.options(false)).unwrap();
    let second = documents::run(&scratch.root, &scratch.options(false)).unwrap();
    assert_eq!(second.parsed, 0);
    assert_eq!(
        second.unchanged, 1,
        "the sha match short-circuits the parse"
    );
}

#[test]
fn a_changed_file_is_reparsed_and_a_deleted_file_loses_its_record() {
    let scratch = Scratch::new("delta");
    scratch.write("docs/a.md", NORMATIVE_MD);
    scratch.write("docs/b.md", "# Removed\n\ngone next run.\n");
    documents::run(&scratch.root, &scratch.options(false)).unwrap();
    scratch.write("docs/a.md", "# Spec v2\n\nThe system SHOULD stay honest.\n");
    fs::remove_file(scratch.root.join("docs/b.md")).unwrap();
    let report = documents::run(&scratch.root, &scratch.options(false)).unwrap();
    assert_eq!(report.parsed, 1, "only the changed file is re-parsed");
    assert_eq!(report.removed, 1, "the deleted file's record is tombstoned");
    assert!(scratch.cache().record("docs/b.md").unwrap().is_none());
    let record = scratch.cache().record("docs/a.md").unwrap().unwrap();
    let blocks: Vec<serde_json::Value> = serde_json::from_str(&record.blocks_json).unwrap();
    let text: String = blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("SHOULD"), "the new content was parsed");
}

#[test]
fn a_port_transition_reparses_everything() {
    let scratch = Scratch::new("gate-change");
    scratch.write("docs/a.md", NORMATIVE_MD);
    documents::run(&scratch.root, &scratch.options(false)).unwrap();
    // The gate opens: the record must not keep the closed shape (empty
    // candidates would be confusable with "the gate was open and found none").
    let report = documents::run(&scratch.root, &scratch.options(true)).unwrap();
    assert_eq!(report.parsed, 1, "the transition forced a re-parse");
    assert!(report.requirements >= 1);
    let record = scratch.cache().record("docs/a.md").unwrap().unwrap();
    assert_ne!(record.requirements_json, "[]");
}

#[test]
fn an_unparseable_pdf_is_reported_as_failed_not_fatal() {
    let scratch = Scratch::new("bad-pdf");
    scratch.write("docs/a.md", NORMATIVE_MD);
    fs::write(scratch.root.join("docs/broken.pdf"), b"not a pdf at all").unwrap();
    let report = documents::run(&scratch.root, &scratch.options(false)).unwrap();
    assert_eq!(report.parsed, 1, "the good document still parsed");
    assert_eq!(report.failed.len(), 1, "the broken pdf is named");
    assert_eq!(report.failed[0].0, "docs/broken.pdf");
    assert!(
        !report.failed[0].1.is_empty(),
        "the failure carries a reason"
    );
}

#[test]
fn an_oversized_document_is_counted_not_parsed() {
    let scratch = Scratch::new("huge");
    let path = scratch.root.join("docs/huge.md");
    // One byte past the domain's 16 MiB cap; the write is the test's cost.
    let mut bytes = vec![b'a'; 16 * 1024 * 1024 + 1];
    bytes[0] = b'#';
    fs::write(&path, &bytes).unwrap();
    let report = documents::run(&scratch.root, &scratch.options(false)).unwrap();
    assert_eq!(report.too_large, 1, "the cap is honoured before reading");
    assert_eq!(report.parsed, 0);
    assert!(scratch.cache().record("docs/huge.md").unwrap().is_none());
}

#[test]
fn excluded_paths_and_code_files_never_enter_the_stage() {
    let scratch = Scratch::new("scope");
    scratch.write("docs/a.md", NORMATIVE_MD);
    scratch.write("src/main.rs", "fn main() {}");
    scratch.write("docs/secret.md", "# Skipped\n\nexcluded.\n");
    let mut options = scratch.options(false);
    options.excludes = vec!["docs/secret.md".to_string()];
    let report = documents::run(&scratch.root, &options).unwrap();
    assert_eq!(report.scanned, 1, "the exclude and the .rs file stay out");
    assert!(scratch.cache().record("docs/secret.md").unwrap().is_none());
}

#[test]
fn the_index_wiring_runs_the_stage_and_reports_it() {
    let scratch = Scratch::new("wired");
    scratch.write("docs/a.md", NORMATIVE_MD);
    let report =
        ukma_cli::setup::project::init(&scratch.root, &[], &IndexOptions::default()).unwrap();
    // `init` builds the port unconditionally (the loosened 1C gate); the
    // assertion is the wiring: the stage ran (or failed loudly) and the
    // documents.db exists either way once it ran.
    let stage = report.documents.expect("the stage ran under init");
    let stage = stage.unwrap_or_else(|error| panic!("the stage failed: {error}"));
    assert_eq!(stage.parsed, 1, "init parsed the scratch document");
    assert!(documents::documents_db_path(&report.root).exists());
    // `--no-documents` skips the stage entirely.
    let skipped = ukma_cli::setup::project::init_with_documents(
        &scratch.root,
        &[],
        &IndexOptions::default(),
        false,
        false,
    )
    .unwrap();
    assert!(skipped.documents.is_none());
}

#[test]
fn a_missing_root_yields_no_candidates_and_no_error() {
    let scratch = Scratch::new("missing");
    let mut options = scratch.options(false);
    options.roots = vec![scratch.root.join("nope")];
    let report = documents::run(&scratch.root, &options).unwrap();
    assert_eq!(report.scanned, 0);
    assert_eq!(report.parsed, 0);
}
