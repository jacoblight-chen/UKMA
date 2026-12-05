//! HTML / web-page parser golden test (S11-S08, ADR-096).
//!
//! Proves the block model, the script/style stripping, the table-cell
//! extraction, the link extraction, and the honest JS-only boundary (a page with
//! no extractable text is `partial`, not `complete`).

use document_intelligence::domain::{BlockKind, DocCompleteness, DocumentSource, ParseStatus};
use document_intelligence::parsers::{
    html::HtmlParser, DocumentParserPort, ParseLimits, ParseOutput,
};

fn source() -> DocumentSource {
    DocumentSource {
        source_uri: "https://example.com/spec".to_string(),
        media_type: "text/html".to_string(),
        content_hash: "sha256:placeholder".to_string(),
        revision: "rev-1".to_string(),
        language_hint: Some("en".to_string()),
        artifact_ref: "artifact:spec".to_string(),
    }
}

fn parse(html: &str) -> ParseOutput {
    HtmlParser::new()
        .parse(&source(), html.as_bytes(), &ParseLimits::default())
        .expect("html must parse")
}

/// The golden web page: a heading, a paragraph with a link, a style block, a
/// script block, and a table (header + body rows).
const WEB_PAGE: &str = r##"
<h1>Overview</h1>
<p>This is a paragraph with a <a href="https://example.com/docs">link</a>.</p>
<style>body { margin: 0; }</style>
<script>console.log('hi');</script>
<table>
<tr><th>Name</th><th>Value</th></tr>
<tr><td>alpha</td><td>1</td></tr>
</table>
"##;

#[test]
fn the_web_page_produces_the_expected_blocks() {
    let output = parse(WEB_PAGE);
    let rows: Vec<String> = output
        .document
        .blocks
        .iter()
        .map(|block| format!("{:?} {:?}", block.kind, block.parse_status))
        .collect();
    assert!(
        rows.contains(&"Heading Complete".to_string()),
        "a heading must be present; actual: {rows:?}"
    );
    let table_cells = output
        .document
        .blocks
        .iter()
        .filter(|block| block.kind == BlockKind::TableCell)
        .count();
    assert_eq!(
        table_cells, 4,
        "the table has four cells; actual blocks: {rows:?}"
    );
    // The paragraph contains the link text (the <a> is stripped, the text is kept).
    let paragraph = output
        .document
        .blocks
        .iter()
        .find(|block| block.kind == BlockKind::Paragraph)
        .expect("a paragraph must be present");
    assert!(
        paragraph.text.as_deref().unwrap_or("").contains("link"),
        "the paragraph must contain the link text: {:?}",
        paragraph.text
    );
    // The document is complete (no images, real text present).
    assert_eq!(
        output.document.completeness,
        DocCompleteness::Complete,
        "a page with extractable text and no images is complete"
    );
}

#[test]
fn script_and_style_content_is_never_emitted_as_text() {
    let output = parse(WEB_PAGE);
    for block in &output.document.blocks {
        let text = block.text.clone().unwrap_or_default();
        assert!(
            !text.contains("console.log"),
            "script content must not be emitted: {text}"
        );
        assert!(
            !text.contains("margin: 0"),
            "style content must not be emitted: {text}"
        );
    }
}

#[test]
fn the_link_is_recorded() {
    let output = parse(WEB_PAGE);
    assert!(
        output
            .links
            .iter()
            .any(|link| link.target == "https://example.com/docs"),
        "the <a href> link must be recorded; actual: {:?}",
        output.links
    );
    assert!(
        output.links.iter().any(|link| link.kind == "url"),
        "an external link is kind 'url'; actual: {:?}",
        output.links
    );
}

#[test]
fn table_cells_carry_their_text() {
    let output = parse(WEB_PAGE);
    let cell_texts: Vec<String> = output
        .document
        .blocks
        .iter()
        .filter(|block| block.kind == BlockKind::TableCell)
        .map(|block| block.text.clone().unwrap_or_default())
        .collect();
    assert!(
        cell_texts.contains(&"Name".to_string()),
        "cells: {cell_texts:?}"
    );
    assert!(
        cell_texts.contains(&"alpha".to_string()),
        "cells: {cell_texts:?}"
    );
    assert!(
        cell_texts.contains(&"1".to_string()),
        "cells: {cell_texts:?}"
    );
}

/// A JS-only page: no extractable text, only a script block. It is partial,
/// honestly marked (not complete), with a JS_ONLY_PAGE diagnostic.
#[test]
fn a_js_only_page_is_partial_and_honestly_marked() {
    let js_only = "<html><body><script>var x = 1;</script></body></html>";
    let output = parse(js_only);
    assert_eq!(
        output.document.completeness,
        DocCompleteness::Partial,
        "a JS-only page must be partial, not complete"
    );
    assert!(
        output
            .document
            .diagnostics
            .iter()
            .any(|diag| diag.code == "JS_ONLY_PAGE"),
        "a JS_ONLY_PAGE diagnostic must be present; actual: {:?}",
        output.document.diagnostics
    );
    // The script content is not emitted as a block.
    assert!(
        !output.document.blocks.iter().any(|block| block
            .text
            .as_deref()
            .unwrap_or("")
            .contains("var x")),
        "script content must not be emitted as a block"
    );
}

/// An image without OCR is an unparsed block (ADR-048 O-02) and drops the
/// document to partial, with an OCR_NOT_IMPLEMENTED diagnostic.
#[test]
fn an_image_is_unparsed_and_drops_the_document_to_partial() {
    let page = "<h1>Page</h1><p>Text</p><img src=\"pic.png\" alt=\"a picture\"/>";
    let output = parse(page);
    assert!(
        output.document.blocks.iter().any(|block| {
            block.kind == BlockKind::Image && block.parse_status == ParseStatus::Unparsed
        }),
        "the image must be an unparsed block; actual: {:?}",
        output.document.blocks
    );
    assert!(
        output
            .document
            .diagnostics
            .iter()
            .any(|diag| diag.code == "OCR_NOT_IMPLEMENTED"),
        "an OCR_NOT_IMPLEMENTED diagnostic must be present"
    );
    assert_eq!(
        output.document.completeness,
        DocCompleteness::Partial,
        "an unparsed image drops the document to partial"
    );
}
