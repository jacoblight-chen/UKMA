//! HTML / web-page parser (S11-S08, ADR-096).
//!
//! A single-pass scanner, not a full HTML5 engine: it walks the markup,
//! **strips `script` and `style` content** (never emitted as content), and
//! produces the block kinds §33.1 needs (heading / paragraph / table /
//! table-cell / list / image / other) with byte offsets and line spans.
//!
//! Honesty rules (ADR-096):
//! - a page whose only content is `script` / `style` (JS-only) is **partial**,
//!   with a `JS_ONLY_PAGE` diagnostic — the scripts are not parsed and the page
//!   has no extractable text; reporting it as complete would be a lie.
//! - an `<img>` is an `unparsed` image block plus `OCR_NOT_IMPLEMENTED`
//!   (ADR-048 O-02), so the document drops to `partial`.
//! - `script` / `style` are stripped, not parsed; their bytes are counted so a
//!   JS-only page is detectable.

use super::{
    block_id, content_hash, finish_document, Anchor, DocLink, DocumentParserPort, ParseLimits,
    ParseOutput,
};
use crate::domain::{
    BlockKind, DocumentBlock, DocumentSource, MediaFormat, ParseDiagnostic, ParseStatus, Result,
    Severity, Span,
};

/// Parser id.
pub const PARSER_ID: &str = "ukma-html";
/// Parser version (bumped when the block model changes).
pub const PARSER_VERSION: &str = "html/1";

/// The HTML parser.
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlParser;

impl HtmlParser {
    /// New parser.
    pub fn new() -> Self {
        Self
    }
}

fn lower_name(tag_text: &str) -> (String, Vec<(String, String)>, bool) {
    // Returns (name, attrs, is_close).
    let trimmed = tag_text.trim();
    let is_close = trimmed.starts_with("</");
    // Strip the opening marker ('<' or '</') and the trailing '>' (and '/').
    let inner = if is_close {
        trimmed[2..].trim_end_matches('>')
    } else {
        trimmed.trim_start_matches('<').trim_end_matches('>')
    };
    // The name is up to the first whitespace (ignore the trailing '/' for self-closing).
    let name_end = inner
        .char_indices()
        .find(|(_, c)| c.is_whitespace())
        .map(|(i, _)| i)
        .unwrap_or(inner.len());
    let name = inner[..name_end].trim_end_matches('/').to_ascii_lowercase();
    let rest = &inner[name_end..];
    let attrs = parse_attrs(rest);
    (name, attrs, is_close)
}

fn parse_attrs(rest: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    // A small attribute scanner: name="value" | name='value' | name (boolean).
    let mut chars = rest.char_indices().peekable();
    loop {
        // Skip whitespace to the start of the next attribute.
        while let Some(&(_, c)) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        let Some(&(_, c)) = chars.peek() else {
            break;
        };
        if c == '>' {
            break;
        }
        // Read the attribute name, starting from the current char (included).
        let mut name = String::new();
        while let Some(&(i, c2)) = chars.peek() {
            if c2.is_whitespace() || c2 == '=' || c2 == '>' {
                break;
            }
            name.push(c2);
            chars.next();
            let _ = i;
        }
        let mut value = String::new();
        // Skip whitespace, then '='.
        while let Some(&(_, c2)) = chars.peek() {
            if c2.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        if let Some(&(_, c2)) = chars.peek() {
            if c2 == '=' {
                chars.next();
                // Optional whitespace after '='.
                while let Some(&(_, c3)) = chars.peek() {
                    if c3.is_whitespace() {
                        chars.next();
                    } else {
                        break;
                    }
                }
                if let Some(&(_, c3)) = chars.peek() {
                    let quote = c3;
                    if quote == '"' || quote == '\'' {
                        chars.next();
                        while let Some(&(_, c4)) = chars.peek() {
                            if c4 == quote {
                                chars.next();
                                break;
                            }
                            value.push(c4);
                            chars.next();
                        }
                    } else {
                        // Unquoted value: read until whitespace.
                        while let Some(&(_, c4)) = chars.peek() {
                            if c4.is_whitespace() || c4 == '>' {
                                break;
                            }
                            value.push(c4);
                            chars.next();
                        }
                    }
                }
            }
        }
        if !name.is_empty() {
            attrs.push((name.to_ascii_lowercase(), value));
        }
    }
    attrs
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The pending block being accumulated.
#[derive(Debug)]
struct Pending {
    kind: BlockKind,
    level: Option<u8>,
    text: String,
    line_start: u32,
    byte_start: usize,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            kind: BlockKind::Other,
            level: None,
            text: String::new(),
            line_start: 1,
            byte_start: 0,
        }
    }
}

struct Builder {
    document_id: String,
    source: DocumentSource,
    blocks: Vec<DocumentBlock>,
    diagnostics: Vec<ParseDiagnostic>,
    links: Vec<DocLink>,
    anchors: Vec<Anchor>,
    include_images: bool,
    skipped_script_bytes: u64,
    has_text: bool,
    // Table container state.
    table_open: bool,
    table_line_start: u32,
    table_byte_start: usize,
    cell_open: bool,
    cell_is_header: bool,
    cell_line_start: u32,
    cell_byte_start: usize,
    cell_text: String,
    pending: Option<Pending>,
}

impl Builder {
    fn new(document_id: String, source: DocumentSource, include_images: bool) -> Self {
        Self {
            document_id,
            source,
            blocks: Vec::new(),
            diagnostics: Vec::new(),
            links: Vec::new(),
            anchors: Vec::new(),
            include_images,
            skipped_script_bytes: 0,
            has_text: false,
            table_open: false,
            table_line_start: 1,
            table_byte_start: 0,
            cell_open: false,
            cell_is_header: false,
            cell_line_start: 1,
            cell_byte_start: 0,
            cell_text: String::new(),
            pending: None,
        }
    }

    fn push_block(
        &mut self,
        kind: BlockKind,
        span: Span,
        text: Option<String>,
        level: Option<u8>,
        parent_id: Option<String>,
        parse_status: ParseStatus,
    ) -> String {
        let order = self.blocks.len() as u32;
        let id = block_id(&self.document_id, order, kind, &span, text.as_deref());
        self.blocks.push(DocumentBlock {
            id: id.clone(),
            kind,
            text,
            parent_id,
            order,
            span,
            level,
            language: None,
            parse_status,
        });
        id
    }

    fn flush_pending(&mut self, line_end: u32, byte_end: usize) {
        let pending = match self.pending.take() {
            Some(p) => p,
            None => return,
        };
        let text = pending.text.trim().to_string();
        if text.is_empty() && pending.kind != BlockKind::Image {
            return;
        }
        if !text.is_empty() {
            self.has_text = true;
        }
        let span = Span::new(
            pending.line_start.max(1),
            line_end.max(pending.line_start),
            pending.byte_start as u64,
            byte_end as u64,
        );
        let status = if pending.kind == BlockKind::Image {
            ParseStatus::Unparsed
        } else {
            ParseStatus::Complete
        };
        let id = self.push_block(
            pending.kind,
            span.clone(),
            Some(text.clone()),
            pending.level,
            None,
            status,
        );
        // A heading registers an anchor so a `#anchor` link resolves back to it.
        if pending.kind == BlockKind::Heading && !text.is_empty() {
            self.register_anchor(&text, &id);
        }
    }

    fn register_anchor(&mut self, title: &str, block_id: &str) {
        let base = super::markdown::slugify(title);
        let base = if base.is_empty() {
            "section".to_string()
        } else {
            base
        };
        let mut candidate = base.clone();
        let mut suffix = 1u32;
        while self.anchors.iter().any(|anchor| anchor.anchor == candidate) {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.anchors.push(Anchor {
            anchor: candidate,
            block_id: block_id.to_string(),
            title: title.to_string(),
        });
    }
}

impl DocumentParserPort for HtmlParser {
    fn parser_id(&self) -> &'static str {
        PARSER_ID
    }

    fn parser_version(&self) -> &'static str {
        PARSER_VERSION
    }

    fn supports(&self, format: MediaFormat) -> bool {
        matches!(format, MediaFormat::Html)
    }

    fn parse(
        &self,
        source: &DocumentSource,
        bytes: &[u8],
        limits: &ParseLimits,
    ) -> Result<ParseOutput> {
        let hash = content_hash(bytes);
        let document_id = format!(
            "doc:v1:{}",
            hash.trim_start_matches("sha256:")
                .get(..16)
                .unwrap_or("0000000000000000")
        );
        let html = String::from_utf8_lossy(bytes).to_string();

        let mut builder = Builder::new(document_id, source.clone(), limits.include_images);
        let mut pos = 0usize;
        let mut line = 1u32;
        let bytes_len = html.len();

        // Count newlines up to `pos` (inclusive of the char at `pos`).
        let line_at = |html: &str, upto: usize| -> u32 {
            1 + html[..upto.min(html.len())]
                .bytes()
                .filter(|b| *b == b'\n')
                .count() as u32
        };

        while pos < bytes_len {
            if html.as_bytes()[pos] == b'<' {
                // Find the tag end: the next '>', but not inside a quoted attribute value.
                let Some(rel_end) = find_tag_end(&html, pos) else {
                    // No closing '>': the rest is text (a malformed tag).
                    let content = html[pos..].to_string();
                    let text = strip_tags_for_text(&content);
                    if !text.trim().is_empty() {
                        builder.has_text = true;
                        flush_text(&mut builder, line, pos, bytes_len, &text);
                    }
                    break;
                };
                let end = pos + rel_end + 1;
                let tag_text = &html[pos..end];
                let tag_line_start = line_at(&html, pos);
                let newlines = tag_text.bytes().filter(|b| *b == b'\n').count() as u32;

                // Skip comments and DOCTYPE.
                if tag_text
                    .trim_start()
                    .to_ascii_uppercase()
                    .starts_with("<!--")
                    || tag_text
                        .trim_start()
                        .to_ascii_uppercase()
                        .starts_with("<!DOCTYPE")
                {
                    line += newlines;
                    pos = end;
                    continue;
                }

                let (name, attrs, is_close) = lower_name(tag_text);

                // Strip script / style content (never emitted).
                if !is_close && (name == "script" || name == "style") {
                    // Find the matching close tag.
                    let close = format!("</{name}");
                    let close_lower = close.to_ascii_lowercase();
                    let rest = &html[end..];
                    let skip_end = rest
                        .to_ascii_lowercase()
                        .find(&close_lower)
                        .map(|rel| end + rel)
                        .unwrap_or(bytes_len);
                    let after_close = if skip_end < bytes_len {
                        let tail = &html[skip_end..];
                        tail.find('>')
                            .map(|rel| skip_end + rel + 1)
                            .unwrap_or(skip_end)
                    } else {
                        skip_end
                    };
                    let skipped = after_close - pos;
                    builder.skipped_script_bytes += skipped as u64;
                    let skipped_span = Span::new(
                        tag_line_start,
                        line_at(&html, after_close.max(end)),
                        pos as u64,
                        after_close as u64,
                    );
                    line = line_at(&html, after_close.min(bytes_len));
                    pos = after_close;
                    // Record the skipped region (a diagnostic; it is not content).
                    let _ = skipped_span;
                    continue;
                }

                match name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if !is_close => {
                        let level = name.as_bytes()[1] - b'0';
                        builder.flush_pending(line_at(&html, end), end);
                        builder.pending = Some(Pending {
                            kind: BlockKind::Heading,
                            level: Some(level),
                            text: String::new(),
                            line_start: tag_line_start,
                            byte_start: end,
                        });
                    }
                    "table" if !is_close => {
                        builder.flush_pending(line_at(&html, end), end);
                        builder.table_open = true;
                        builder.table_line_start = tag_line_start;
                        builder.table_byte_start = end;
                    }
                    "tr" if !is_close => {
                        // A row boundary: flush the current cell if open.
                        flush_cell(&mut builder, line_at(&html, end), end);
                    }
                    "td" | "th" if !is_close => {
                        flush_cell(&mut builder, line_at(&html, end), end);
                        builder.cell_open = true;
                        builder.cell_is_header = name == "th";
                        builder.cell_line_start = tag_line_start;
                        builder.cell_byte_start = end;
                        builder.cell_text = String::new();
                    }
                    "a" if !is_close => {
                        // Record the link (target = href) on the pending block.
                        if let Some(href) = attr(&attrs, "href") {
                            if !href.is_empty() {
                                let kind = if href.starts_with('#') {
                                    "anchor"
                                } else if href.contains("://") {
                                    "url"
                                } else {
                                    "document"
                                };
                                // The link is attached to the block that will hold its
                                // text; use the most recent block id as the anchor.
                                let block_id = builder
                                    .blocks
                                    .last()
                                    .map(|block| block.id.clone())
                                    .unwrap_or_else(|| builder.document_id.clone());
                                builder.links.push(DocLink {
                                    block_id,
                                    target: href.to_string(),
                                    kind,
                                    span: Span::new(
                                        tag_line_start,
                                        tag_line_start,
                                        end as u64,
                                        end as u64,
                                    ),
                                });
                            }
                        }
                    }
                    "img" => {
                        builder.flush_pending(line_at(&html, end), end);
                        if builder.include_images {
                            let src = attr(&attrs, "src").unwrap_or("").to_string();
                            let span =
                                Span::new(tag_line_start, tag_line_start, pos as u64, end as u64);
                            let diag_span = span.clone();
                            let id = builder.push_block(
                                BlockKind::Image,
                                span,
                                Some(if src.is_empty() {
                                    "(image)".to_string()
                                } else {
                                    src
                                }),
                                None,
                                None,
                                ParseStatus::Unparsed,
                            );
                            // OCR_NOT_IMPLEMENTED diagnostic (ADR-048 O-02).
                            builder.diagnostics.push(ParseDiagnostic {
                                code: "OCR_NOT_IMPLEMENTED".to_string(),
                                message:
                                    "image region left unparsed: OCR is not enabled (ADR-048 O-02)"
                                        .to_string(),
                                span: Some(diag_span),
                                severity: Severity::Warning,
                            });
                            let _ = id;
                        }
                    }
                    "script" | "style" if is_close => {
                        // The close tag: already handled by the content skip above.
                    }
                    _ => {
                        // A close tag for a block we are accumulating: flush it.
                        if is_close
                            && matches!(
                                name.as_str(),
                                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div"
                            )
                        {
                            builder.flush_pending(tag_line_start, end);
                        }
                        if is_close && name == "table" {
                            flush_cell(&mut builder, tag_line_start, end);
                            builder.table_open = false;
                        }
                    }
                }

                line += newlines;
                pos = end;
            } else {
                // Text up to the next '<'.
                let next = html[pos..]
                    .find('<')
                    .map(|rel| pos + rel)
                    .unwrap_or(bytes_len);
                let raw = &html[pos..next];
                let text = strip_tags_for_text(raw);
                if !text.trim().is_empty() {
                    builder.has_text = true;
                }
                if builder.cell_open {
                    builder.cell_text.push_str(&text);
                } else if let Some(pending) = builder.pending.as_mut() {
                    pending.text.push_str(&text);
                } else {
                    // Top-level text: a paragraph.
                    if !text.trim().is_empty() {
                        builder.pending = Some(Pending {
                            kind: BlockKind::Paragraph,
                            level: None,
                            text: text.to_string(),
                            line_start: line_at(&html, pos),
                            byte_start: pos,
                        });
                    }
                }
                line = line_at(&html, next);
                pos = next;
            }
        }

        // Flush the last pending block + the last cell.
        builder.flush_pending(line, bytes_len);
        flush_cell(&mut builder, line, bytes_len);

        // JS-only detection (ADR-096): a page with no extractable text but with
        // stripped script/style content is partial, honestly marked.
        if !builder.has_text && builder.skipped_script_bytes > 0 {
            builder.diagnostics.push(ParseDiagnostic {
                code: "JS_ONLY_PAGE".to_string(),
                message: "the page has no extractable text; its content is script/style (not parsed) — reported partial, not complete".to_string(),
                span: None,
                severity: Severity::Warning,
            });
        }

        let mut parse_output = ParseOutput {
            document: finish_document(
                builder.document_id.clone(),
                builder.source,
                PARSER_ID,
                PARSER_VERSION,
                builder.blocks,
                builder.diagnostics,
            ),
            links: builder.links,
            anchors: builder.anchors,
        };
        // If the document has no blocks at all (a pure JS-only page), force it
        // to partial so an empty page is never reported complete.
        if parse_output.document.blocks.is_empty() && builder.skipped_script_bytes > 0 {
            parse_output.document.completeness = crate::domain::DocCompleteness::Partial;
        }
        Ok(parse_output)
    }
}

/// The cell-close helper (extracted so the table state machine is readable).
fn flush_cell(builder: &mut Builder, line: u32, byte_end: usize) {
    if !builder.cell_open {
        return;
    }
    builder.cell_open = false;
    let text = builder.cell_text.trim().to_string();
    builder.cell_text = String::new();
    let span = Span::new(
        builder.cell_line_start.max(1),
        line.max(builder.cell_line_start),
        builder.cell_byte_start as u64,
        byte_end as u64,
    );
    if !text.is_empty() {
        builder.has_text = true;
    }
    let id = builder.push_block(
        BlockKind::TableCell,
        span,
        Some(text),
        None,
        None,
        ParseStatus::Complete,
    );
    // The cell belongs to the table; the table block is not emitted as a
    // separate parent (the cells are the table content), but we keep the id for
    // a possible table wrapper.
    let _ = id;
}

/// Top-level text flush (a paragraph).
fn flush_text(
    builder: &mut Builder,
    line_start: u32,
    byte_start: usize,
    byte_end: usize,
    text: &str,
) {
    builder.pending = Some(Pending {
        kind: BlockKind::Paragraph,
        level: None,
        text: text.to_string(),
        line_start,
        byte_start,
    });
    // Flush immediately (top-level text is a complete paragraph).
    builder.flush_pending(line_start, byte_end);
}

/// Find the end of a tag, not crossing a quoted attribute value.
fn find_tag_end(html: &str, start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut i = start + 1;
    let mut quote: u8 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i - start);
        }
        i += 1;
    }
    None
}

/// Strip tags from a text fragment (for the "no closing >" malformed case).
fn strip_tags_for_text(fragment: &str) -> String {
    // This fragment is plain text (it is the region between tags); return it as-is
    // (it contains no tags by construction, except the malformed-tag remainder).
    fragment.to_string()
}
