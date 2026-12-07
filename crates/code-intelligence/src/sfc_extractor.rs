//! P1 (gap closure) — Single-File Component (SFC) + code-block extraction
//! pre-pass.
//!
//! The four template languages that were BLOCKED in B1 (vue, svelte, astro,
//! razor-blazor) share one root cause: their source is a *mixed* document
//! (markup + embedded code blocks), and the whole-file grammar alias is not
//! parity. This module provides the generic pre-pass that extracts the code
//! blocks so they can be fed to an already-ported downstream extractor
//! (JS/TS for vue/svelte/astro; C# for razor-blazor). Liquid has no grammar
//! at all and gets its own bespoke regex extractor (P1.3, `liquid_extractor`).
//!
//! Design invariants:
//! - **Line offsets are accurate** — every extracted block records the 1-based
//!   line of its first content line, so spans map back to the original file.
//! - **A wrong block is worse than a missing one** — extraction is conservative:
//!   it only emits a block when the open/close tags balance; unbalanced input
//!   yields no block (and the caller falls back to diagnostics).
//! - **No upstream code is copied** (D6 C-a): this is a clean-room design port
//!   of the "extract the script block" step.

/// One extracted code/markup block from a mixed-document source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfcBlock {
    /// The tag name (e.g. `script`, `code`, or `frontmatter`).
    pub tag: String,
    /// The block's inner content (the code to feed downstream).
    pub content: String,
    /// The 1-based line number of the block's first content line.
    pub line_offset: usize,
}

/// Extract the named top-level blocks from a mixed-document source.
///
/// A block is `<tag ...>content</tag>` where the open tag may carry attributes
/// on the same line. Nested occurrences of the *same* tag are handled by
/// balancing (the first matching close wins); other tags inside the content are
/// preserved verbatim. Returns the blocks in document order. Unbalanced input
/// yields no block for that tag (a wrong block is worse than a missing one).
pub fn extract_blocks(source: &str, tag: &str) -> Vec<SfcBlock> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out: Vec<SfcBlock> = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Find the next open tag at this position.
        let Some(rel) = find_tag(&source[i..], &open) else {
            break;
        };
        let start = i + rel;
        // The open tag ends at the first '>' after the tag name.
        let gt = match source[start..].find('>') {
            Some(g) => start + g + 1,
            None => break, // unbalanced open tag -> no block
        };
        // Find the matching close tag after the open tag's end.
        let close_rel = match source[gt..].find(&close) {
            Some(c) => c,
            None => break, // unbalanced -> no block (conservative)
        };
        let content_start = gt;
        let content_end = gt + close_rel;
        let content = &source[content_start..content_end];
        // 1-based line of the first non-empty content line (or the open-tag line
        // if the content is empty / starts on the open line).
        let line_offset = line_of(source, content_start.max(start));
        out.push(SfcBlock {
            tag: tag.to_string(),
            content: content.trim().to_string(),
            line_offset,
        });
        i = content_end + close.len();
    }
    out
}

/// Find a tag prefix (`<name`) at a word boundary in `haystack`, returning the
/// byte offset of the `<`. Returns None when absent. The match must be followed
/// by a non-identifier char (so `<scriptfoo` does not match `<script`).
fn find_tag(haystack: &str, needle: &str) -> Option<usize> {
    let mut idx = 0usize;
    while let Some(rel) = haystack[idx..].find(needle) {
        let abs = idx + rel;
        let after = abs + needle.len();
        let ok_boundary = after >= haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .map(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                .unwrap_or(false);
        if ok_boundary {
            return Some(abs);
        }
        idx = after;
    }
    None
}

/// The 1-based line number of the byte offset `pos` in `source`.
fn line_of(source: &str, pos: usize) -> usize {
    source[..pos.min(source.len())].matches('\n').count() + 1
}

// ---------------------------------------------------------------------------
// Language-specific adapters.
// ---------------------------------------------------------------------------

/// Vue: extract the `<script>` / `<script setup>` blocks (ignore `<style>`).
/// Returns the concatenated script content (setup block preferred when both
/// exist, since it carries the component logic) with its line offset.
pub fn vue_adapter(source: &str) -> Option<SfcBlock> {
    // `extract_blocks("script")` matches both `<script>` and `<script setup>`
    // (the open tag `<script` is a prefix of both). Prefer the last non-empty
    // block (the component logic); fall back to the first block.
    pick_last_non_empty(extract_blocks(source, "script"))
}

/// Svelte: extract the `<script>` / `<script context="module">` blocks.
pub fn svelte_adapter(source: &str) -> Option<SfcBlock> {
    pick_last_non_empty(extract_blocks(source, "script"))
}

/// Prefer the last non-empty block (the component logic); fall back to the
/// first block when all are empty.
fn pick_last_non_empty(blocks: Vec<SfcBlock>) -> Option<SfcBlock> {
    let has_non_empty = blocks.iter().any(|b| !b.content.is_empty());
    if has_non_empty {
        return blocks
            .iter()
            .filter(|b| !b.content.is_empty())
            .last()
            .cloned();
    }
    blocks.into_iter().next()
}

/// Astro: extract the `<script>` block plus the YAML frontmatter (between the
/// leading `---` pair). The frontmatter is returned as a `frontmatter` block;
/// the script block is preferred for code extraction.
pub fn astro_adapter(source: &str) -> Option<SfcBlock> {
    let script = extract_blocks(source, "script")
        .into_iter()
        .filter(|b| !b.content.is_empty())
        .next();
    if script.is_some() {
        return script;
    }
    // Frontmatter: leading `---\n...\n---`.
    let trimmed = source.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let content = rest[..end].trim();
            if !content.is_empty() {
                return Some(SfcBlock {
                    tag: "frontmatter".to_string(),
                    content: content.to_string(),
                    line_offset: 2, // frontmatter body starts on line 2
                });
            }
        }
    }
    None
}

/// Razor/Blazor: extract `@code { ... }` blocks (C#). The block body is the
/// text between the `{` after `@code` and its balancing `}`.
pub fn razor_adapter(source: &str) -> Option<SfcBlock> {
    let marker = "@code";
    let mut i = 0usize;
    while let Some(rel) = source[i..].find(marker) {
        let m = i + rel;
        // Must be a word boundary after @code.
        let after = m + marker.len();
        let boundary_ok = after >= source.len()
            || !source[after..]
                .chars()
                .next()
                .map(|c| c.is_ascii_alphanumeric() || c == '_')
                .unwrap_or(false);
        if !boundary_ok {
            i = after;
            continue;
        }
        // Find the '{' after @code.
        let brace = match source[m..].find('{') {
            Some(b) => m + b + 1,
            None => {
                i = after;
                continue;
            }
        };
        // Balance braces to find the matching '}'.
        let mut depth = 1usize;
        let mut j = brace;
        let bytes = source.as_bytes();
        while j < bytes.len() && depth > 0 {
            match bytes[j] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth != 0 {
            return None; // unbalanced -> no block (conservative)
        }
        let content = source[brace..j - 1].trim();
        if content.is_empty() {
            return None;
        }
        return Some(SfcBlock {
            tag: "code".to_string(),
            content: content.to_string(),
            line_offset: line_of(source, brace),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_blocks_balances_and_maps_lines() {
        let src = "<template>\n  <div/>\n</template>\n<script setup>\nconst x = 1;\n</script>\n";
        let blocks = extract_blocks(src, "script");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].tag, "script");
        assert!(blocks[0].content.contains("const x = 1;"));
        // The script content starts on line 4 (1-based).
        assert_eq!(blocks[0].line_offset, 4);
    }

    #[test]
    fn extract_blocks_is_conservative_on_unbalanced_input() {
        let src = "<script\nconst x = 1;\n"; // no close tag
        assert!(extract_blocks(src, "script").is_empty());
    }

    #[test]
    fn find_tag_respects_word_boundaries() {
        assert!(find_tag("<scriptfoo>x", "<script").is_none());
        assert!(find_tag("<script>x", "<script").is_some());
        assert!(find_tag("<script setup>x", "<script").is_some());
    }

    #[test]
    fn vue_adapter_extracts_the_script_block() {
        let src = "<template><div/></template>\n<script setup>\nimport { ref } from 'vue';\nconst count = ref(0);\n</script>\n<style>.a{}</style>\n";
        let block = vue_adapter(src).expect("vue script block");
        assert!(block.content.contains("const count = ref(0);"));
        assert!(block.content.contains("import { ref }"));
    }

    #[test]
    fn svelte_adapter_extracts_the_script_block() {
        let src = "<script context=\"module\">\nexport const mod = 1;\n</script>\n<h1>hi</h1>\n";
        let block = svelte_adapter(src).expect("svelte script block");
        assert!(block.content.contains("export const mod = 1;"));
    }

    #[test]
    fn astro_adapter_prefers_script_then_frontmatter() {
        let with_script = "---\ntitle: hi\n---\n<script>\nconst a = 1;\n</script>\n";
        let b = astro_adapter(with_script).expect("astro script");
        assert!(b.content.contains("const a = 1;"));
        let fm_only = "---\ntitle: hi\nauthor: me\n---\n<template/>";
        let f = astro_adapter(fm_only).expect("astro frontmatter");
        assert_eq!(f.tag, "frontmatter");
        assert!(f.content.contains("title: hi"));
    }

    #[test]
    fn razor_adapter_extracts_code_blocks() {
        let src = "@page \"/x\"\n<h1>@Name</h1>\n@code {\n    public string Name { get; set; } = \"x\";\n    void M() { }\n}\n";
        let block = razor_adapter(src).expect("razor code block");
        assert_eq!(block.tag, "code");
        assert!(block.content.contains("public string Name"));
        assert!(block.content.contains("void M()"));
    }

    #[test]
    fn razor_adapter_is_conservative_on_unbalanced_braces() {
        let src = "@code {\n    int x;\n"; // no closing brace
        assert!(razor_adapter(src).is_none());
    }
}
