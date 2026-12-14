//! P3 (W-3.2) ??template-surface synthesis for SFC / template languages.
//!
//! The *script* surface of vue/svelte/astro/razor-blazor is folded by the
//! P1 pre-pass and parsed with the downstream grammar (JS/TS or C#); the
//! *template* surface is what this synthesizer covers: the bindings between
//! the markup and the script symbols (plus the template languages without
//! any script fold: liquid, cfml, and the declarative dfm / mybatis files).
//!
//! Per language, a bounded set of reference patterns scans the template
//! area (script / style / frontmatter regions masked first ??a match
//! inside the script is a script binding, not a template one) and emits
//! `References` edges to the symbols the parser minted.
//!
//! INV-11 (honesty): a reference edge resolves only when the name resolves
//! to exactly one symbol ??a same-file unique, a dotted unique, or a
//! global unique. A tie or a miss yields an *unresolved* edge
//! (`target: None`) ??a link to the wrong symbol is worse than no link.
//! The edges are `callback_synthesized`, never `static_exact`.

use std::collections::BTreeSet;

use regex::Regex;

use crate::Symbol;

use super::{CodeEdgeKind, LanguageSynthesizer, SynthesisContext, SynthesisLevel, SynthesizedEdge};

/// Template-surface synthesizer for the eight W-3.2 template languages.
pub struct SfcTemplateSynthesizer;

impl LanguageSynthesizer for SfcTemplateSynthesizer {
    fn id(&self) -> &'static str {
        "sfc-template-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut out: Vec<SynthesizedEdge> = Vec::new();
        for (path, language, content) in ctx.files {
            let mut seen = BTreeSet::new();
            match language.as_str() {
                "vue" => vue(ctx, path, content, &mut out, &mut seen),
                "svelte" => svelte(ctx, path, content, &mut out, &mut seen),
                "astro" => astro(ctx, path, content, &mut out, &mut seen),
                "razor-blazor" => razor(ctx, path, content, &mut out, &mut seen),
                "liquid" => liquid(ctx, path, content, &mut out, &mut seen),
                "cfml" => cfml(ctx, path, content, &mut out, &mut seen),
                "dfm" => dfm(ctx, path, content, &mut out, &mut seen),
                "mybatis" => mybatis(ctx, path, content, &mut out, &mut seen),
                _ => {}
            }
        }
        out
    }
}

/// Resolve a template reference name against the complete symbol map.
///
/// Conventions (parity with the W-3.1 passes): a bare name resolves to a
/// *same-file unique* symbol; a dotted name then tries the full dotted
/// name (a symbol named or qualified by it); otherwise a *globally
/// unique* match wins. A tie or a miss yields `None` (INV-11: never
/// guess).
fn ref_target(ctx: &SynthesisContext<'_>, file_id: &str, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let bare = name.rsplit('.').next().unwrap_or(name);
    let same_file: Vec<&Symbol> = ctx
        .symbols
        .values()
        .filter(|s| s.definition.file_id == file_id && s.name == bare)
        .collect();
    if let [only] = same_file.as_slice() {
        return Some(only.id.clone());
    }
    if name.contains('.') {
        let dotted: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.name == name || s.qualified_name == name)
            .collect();
        if let [only] = dotted.as_slice() {
            return Some(only.id.clone());
        }
    }
    let global: Vec<&Symbol> = ctx.symbols.values().filter(|s| s.name == bare).collect();
    match global.as_slice() {
        [only] => Some(only.id.clone()),
        _ => None,
    }
}

/// Emit one reference edge, deduped by the source identity
/// (`{path}::{id}:{method} {url}` ??parity with the W-3.1 route passes).
fn ref_edge(
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
    path: &str,
    id: &str,
    method: &str,
    url: &str,
    target: Option<String>,
) {
    let source = format!("{path}::{id}:{method} {url}");
    if !seen.insert(source.clone()) {
        return;
    }
    let resolved = target.is_some();
    edges.push(SynthesizedEdge {
        source,
        target,
        kind: CodeEdgeKind::References,
        level: SynthesisLevel::CallbackSynthesized,
        resolved,
    });
}

/// The first dotted identifier in an expression (`user.name`, `count`,
/// `items[0].length` -> `items`). `None` when the expression does not
/// start with an identifier.
fn first_ident<'a>(expr: &'a str, re: &Regex) -> Option<&'a str> {
    re.captures(expr).and_then(|m| m.get(1)).map(|m| m.as_str())
}

/// Replace every region matched by `re` with spaces (newlines preserved so
/// the line structure of the document is kept). A wrong mask is worse than
/// a missing one: the input is never modified in length.
fn mask_regions(source: &str, re: &Regex) -> String {
    let mut out = String::with_capacity(source.len());
    let mut last = 0usize;
    for m in re.find_iter(source) {
        out.push_str(&source[last..m.start()]);
        for c in source[m.start()..m.end()].chars() {
            out.push(if c == '\n' { '\n' } else { ' ' });
        }
        last = m.end();
    }
    out.push_str(&source[last..]);
    out
}

/// Mask a `<tag ...>...</tag>` region (lazy ??the first matching close
/// wins, parity with the P1 `extract_blocks` balancer).
fn mask_tag_region(source: &str, tag: &str) -> String {
    let re = Regex::new(&format!(r"(?s)<{tag}\b[^>]*>.*?</{tag}>")).expect("mask tag regex");
    mask_regions(source, &re)
}

/// Mask the leading frontmatter block (`---\n...\n---`).
fn mask_frontmatter(source: &str) -> String {
    if !source.starts_with("---") {
        return source.to_string();
    }
    let re = Regex::new(r"(?s)^---\n.*?\n---").expect("frontmatter regex");
    mask_regions(source, &re)
}

/// Mask the `@code { ... }` blocks of a razor file (balanced braces).
fn mask_code_blocks(source: &str) -> String {
    let mut out = source.to_string();
    let mut i = 0usize;
    while let Some(rel) = source[i..].find("@code") {
        let m = i + rel;
        let after = m + "@code".len();
        let boundary_ok = after >= source.len()
            || !{
                let c = source[after..].chars().next().unwrap_or(' ');
                c.is_ascii_alphanumeric() || c == '_'
            };
        if !boundary_ok {
            i = after;
            continue;
        }
        // The block starts at the first `{` after the marker.
        if let Some(brel) = source[m..].find('{') {
            let b = m + brel;
            // Balance the braces.
            let mut depth = 0usize;
            let mut j = b;
            let mut end = None;
            while j < source.len() {
                match source.as_bytes()[j] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if let Some(e) = end {
                for k in b..=e {
                    if source.as_bytes()[k] == b'\n' {
                        continue;
                    }
                    out.replace_range(k..k + 1, " ");
                }
                i = e + 1;
                continue;
            }
        }
        i = after;
    }
    out
}

// ---------------------------------------------------------------------------
// Per-language template scans.
// ---------------------------------------------------------------------------

/// Vue: `{{ expr }}` mustaches, `:attr="expr"` bindings, `@event="handler"`
/// handlers, and `v-*="expr"` attributes (`v-for="x in y"` -> both parts).
fn vue(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let masked = mask_tag_region(content, "style");
    let masked = mask_tag_region(&masked, "script");
    let first = Regex::new(r"\s*([A-Za-z_$][\w$]*(?:\.[\w$]+)*)").expect("vue first identifier");
    let mustache = Regex::new(r"\{\{\s*([A-Za-z_$][\w$]*(?:\.[\w$]+)*)").expect("vue mustache");
    let bind = Regex::new(r#":([A-Za-z][\w-]*)\s*=\s*["']([^"']+)["']"#).expect("vue binding");
    let on = Regex::new(r#"@([A-Za-z][\w.-]*)\s*=\s*["']([^"']+)["']"#).expect("vue handler");
    let vattr = Regex::new(r#"v-([A-Za-z]+)\s*=\s*["']([^"']+)["']"#).expect("vue v-attribute");
    let vfor = Regex::new(r"([\w$]+)\s+(?:in|of)\s+([\w$]+)").expect("vue v-for");
    for line in masked.lines() {
        for m in mustache.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "vue",
                "vue",
                name,
                ref_target(ctx, path, name),
            );
        }
        for m in bind.captures_iter(line) {
            if let Some(name) = first_ident(m.get(2).unwrap().as_str(), &first) {
                ref_edge(
                    edges,
                    seen,
                    path,
                    "vue",
                    "vue",
                    name,
                    ref_target(ctx, path, name),
                );
            }
        }
        for m in on.captures_iter(line) {
            if let Some(name) = first_ident(m.get(2).unwrap().as_str(), &first) {
                ref_edge(
                    edges,
                    seen,
                    path,
                    "vue",
                    "vue",
                    name,
                    ref_target(ctx, path, name),
                );
            }
        }
        for m in vattr.captures_iter(line) {
            let attr = m.get(1).unwrap().as_str();
            let value = m.get(2).unwrap().as_str();
            if attr == "for" {
                if let Some(f) = vfor.captures(value) {
                    for g in [1, 2] {
                        let name = f.get(g).unwrap().as_str();
                        ref_edge(
                            edges,
                            seen,
                            path,
                            "vue",
                            "vue",
                            name,
                            ref_target(ctx, path, name),
                        );
                    }
                }
            } else if let Some(name) = first_ident(value, &first) {
                ref_edge(
                    edges,
                    seen,
                    path,
                    "vue",
                    "vue",
                    name,
                    ref_target(ctx, path, name),
                );
            }
        }
    }
}

/// Svelte: a single (dotted) identifier in braces ??`{count}`,
/// `{user.name}`, `:attr={x}`, `on:click={x}`.
fn svelte(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let masked = mask_tag_region(content, "style");
    let masked = mask_tag_region(&masked, "script");
    let brace = Regex::new(r"\{([A-Za-z_$][\w$]*(?:\.[\w$]+)*)\}").expect("svelte brace");
    for line in masked.lines() {
        for m in brace.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "svelte",
                "svelte",
                name,
                ref_target(ctx, path, name),
            );
        }
    }
}

/// Astro: `{{ expr }}` mustaches and `set:*="expr"` / `set:*={expr}`
/// bindings.
fn astro(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let masked = mask_tag_region(content, "style");
    let masked = mask_tag_region(&masked, "script");
    let masked = mask_frontmatter(&masked);
    let mustache = Regex::new(r"\{\{\s*([A-Za-z_$][\w$]*(?:\.[\w$]+)*)").expect("astro mustache");
    let set = Regex::new(r#"set:[A-Za-z]+\s*=\s*["']?\{?([\w$]+(?:\.[\w$]+)*)\}?["']?"#)
        .expect("astro set binding");
    for line in masked.lines() {
        for m in mustache.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "astro",
                "astro",
                name,
                ref_target(ctx, path, name),
            );
        }
        for m in set.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "astro",
                "astro",
                name,
                ref_target(ctx, path, name),
            );
        }
    }
}

/// Razor / Blazor: `@Ident` references (directive keywords excluded),
/// `@Ident="handler"` event attributes, and `@await Ident` async handlers.
fn razor(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let masked = mask_code_blocks(content);
    // The directive / C# keywords that are not references.
    const SKIP: &[&str] = &[
        "code", "model", "inject", "page", "layout", "using", "section", "if", "else", "foreach",
        "for", "while", "switch", "case",
    ];
    let await_re = Regex::new(r"@await\s+([\w.]+)").expect("razor await");
    let at = Regex::new(r#"@([A-Za-z_]\w*)(?:\s*=\s*|\s+)?(?:"([\w.]+)"|'([\w.]+)')?"#)
        .expect("razor reference");
    for line in masked.lines() {
        for m in await_re.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "razor",
                "razor",
                name,
                ref_target(ctx, path, name),
            );
        }
        for m in at.captures_iter(line) {
            let kw = m.get(1).unwrap().as_str();
            if SKIP.contains(&kw) || kw == "await" {
                continue;
            }
            // `@Ident="handler"` -> the handler; a bare `@Ident` -> itself.
            let name = m.get(2).or(m.get(3)).map(|m| m.as_str()).unwrap_or(kw);
            ref_edge(
                edges,
                seen,
                path,
                "razor",
                "razor",
                name,
                ref_target(ctx, path, name),
            );
        }
    }
}

/// Liquid: the control-flow tags reference template variables ??
/// `{% if x %}` / `{% unless x %}` / `{% case x %}` / `{% assign x = ... %}`
/// / `{% capture x %}` (the first identifier after the tag keyword) and
/// `{% for x in items %}` (both the loop variable and the collection).
fn liquid(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let for_re = Regex::new(r"\{%\s*for\s+([\w.]+)\s+in\s+([\w.]+)").expect("liquid for");
    let tag = Regex::new(r"\{%\s*(if|unless|case|assign|capture)\s+([\w.]+)").expect("liquid tag");
    for line in content.lines() {
        for m in for_re.captures_iter(line) {
            for g in [1, 2] {
                let name = m.get(g).unwrap().as_str();
                ref_edge(
                    edges,
                    seen,
                    path,
                    "liquid",
                    "liquid",
                    name,
                    ref_target(ctx, path, name),
                );
            }
        }
        for m in tag.captures_iter(line) {
            let name = m.get(2).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "liquid",
                "liquid",
                name,
                ref_target(ctx, path, name),
            );
        }
    }
}

/// CFML: the `#expr#` expression interpolations reference cfscript
/// symbols. (The `##` numeric literal cannot match: it has no closing `#`
/// after a bare token.)
fn cfml(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let hash = Regex::new(r"#([\w.]+)#").expect("cfml interpolation");
    for line in content.lines() {
        for m in hash.captures_iter(line) {
            let name = m.get(1).unwrap().as_str();
            ref_edge(
                edges,
                seen,
                path,
                "cfml",
                "cfml",
                name,
                ref_target(ctx, path, name),
            );
        }
    }
}

/// DFM: `On<Event> = Handler` bindings on a form component reference the
/// event handler (which lives in the unit file). The enclosing component
/// is tracked with the same LIFO object walk as the DFM extractor.
fn dfm(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let obj = Regex::new(r"^\s*object\s+([A-Za-z_]\w*)\s*:").expect("dfm object");
    let on =
        Regex::new(r"\bOn([A-Za-z]\w*)\s*=\s*([A-Za-z_]\w*)(?:[\s;,]|$)").expect("dfm on-binding");
    let mut stack: Vec<String> = Vec::new();
    for line in content.lines() {
        if let Some(m) = obj.captures(line) {
            let name = m.get(1).unwrap().as_str();
            let comp = if stack.is_empty() {
                name.to_string()
            } else {
                format!("{}.{}", stack.last().unwrap(), name)
            };
            stack.push(comp);
        }
        if line.trim_start() == "end" && !stack.is_empty() {
            stack.pop();
        }
        if let Some(m) = on.captures(line) {
            let event = m.get(1).unwrap().as_str();
            let handler = m.get(2).unwrap().as_str();
            let comp = stack.last().map(|s| s.as_str()).unwrap_or("");
            ref_edge(
                edges,
                seen,
                path,
                "dfm",
                &format!("{comp}.On{event}"),
                handler,
                ref_target(ctx, path, handler),
            );
        }
    }
}

/// MyBatis: `<include refid="X"/>` inside a named statement references the
/// `X` fragment / statement (which may live in another mapper file).
fn mybatis(
    ctx: &SynthesisContext<'_>,
    path: &str,
    content: &str,
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut BTreeSet<String>,
) {
    let stmt =
        Regex::new(r#"<([a-zA-Z]+)\b[^>]*\bid\s*=\s*["']([^"']+)["']"#).expect("mybatis statement");
    let close = Regex::new(r"</(select|insert|update|delete)\b").expect("mybatis close");
    let include =
        Regex::new(r#"<include\b[^>]*\brefid\s*=\s*["']([^"']+)["']"#).expect("mybatis include");
    let mut current: Option<String> = None;
    for line in content.lines() {
        if close.is_match(line) {
            current = None;
        }
        if let Some(m) = stmt.captures(line) {
            let tag = m.get(1).unwrap().as_str();
            current = match tag {
                "select" | "insert" | "update" | "delete" => {
                    Some(m.get(2).unwrap().as_str().to_string())
                }
                _ => None,
            };
        }
        if let Some(stmt_id) = &current {
            for m in include.captures_iter(line) {
                let refid = m.get(1).unwrap().as_str();
                ref_edge(
                    edges,
                    seen,
                    path,
                    "mybatis",
                    stmt_id,
                    refid,
                    ref_target(ctx, path, refid),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodeLocation, Resolution, SymbolKind};
    use std::collections::BTreeMap;

    /// Build one symbol (parity with the tb3 `symk` helper).
    fn symk(
        id: &str,
        name: &str,
        language: &str,
        kind: SymbolKind,
        file: &str,
        start: u32,
        end: u32,
    ) -> Symbol {
        Symbol {
            id: id.to_string(),
            name: name.to_string(),
            qualified_name: format!("{file}::{name}"),
            kind,
            definition: CodeLocation {
                file_id: file.to_string(),
                revision: "r".to_string(),
                line_start: start,
                line_end: end,
                qualified_name: None,
            },
            language: language.to_string(),
            resolution: Resolution::Resolved,
            signature: None,
            visibility: None,
            evidence_ids: vec![],
        }
    }

    fn run(symbols: Vec<Symbol>, files: Vec<(&str, &str, &str)>) -> Vec<SynthesizedEdge> {
        let map: BTreeMap<String, Symbol> =
            symbols.into_iter().map(|s| (s.id.clone(), s)).collect();
        let files: Vec<(String, String, String)> = files
            .into_iter()
            .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
            .collect();
        let ctx = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        SfcTemplateSynthesizer.synthesize(&ctx)
    }

    fn edge_to(edges: &[SynthesizedEdge], source_suffix: &str, target: &str) -> bool {
        edges
            .iter()
            .any(|e| e.source.ends_with(source_suffix) && e.target.as_deref() == Some(target))
    }

    /// 1. Vue: mustache + `:binding` + `@event` + `v-for` all link to the
    ///    script symbols; a script-internal `{{ x }}` inside `<script>` is
    ///    not a template reference.
    #[test]
    fn vue_template_references_resolve() {
        let src = r#"<template>
  <div>
    <p>{{ count }}</p>
    <button @click="inc" :disabled="count > 3">Inc</button>
    <li v-for="item in items">{{ item }}</li>
    <p :title="user.name">x</p>
  </div>
</template>
<script>
export default {
  data() { return { count: 0, items: [], user: {} }; },
  methods: { inc() { this.count += 1; } },
};
</script>
"#;
        let edges = run(
            vec![
                symk(
                    "s:count",
                    "count",
                    "vue",
                    SymbolKind::Variable,
                    "src/Counter.vue",
                    10,
                    10,
                ),
                symk(
                    "s:inc",
                    "inc",
                    "vue",
                    SymbolKind::Method,
                    "src/Counter.vue",
                    12,
                    12,
                ),
                symk(
                    "s:items",
                    "items",
                    "vue",
                    SymbolKind::Variable,
                    "src/Counter.vue",
                    10,
                    10,
                ),
                symk(
                    "s:user",
                    "user",
                    "vue",
                    SymbolKind::Variable,
                    "src/Counter.vue",
                    10,
                    10,
                ),
            ],
            vec![("src/Counter.vue", "vue", src)],
        );
        assert!(edge_to(&edges, "vue count", "s:count"), "mustache -> count");
        assert!(edge_to(&edges, "vue inc", "s:inc"), "@click -> inc");
        assert!(
            edge_to(&edges, "vue items", "s:items"),
            "v-for collection -> items"
        );
        // `user.name` is a dotted reference: no same-file `name`, no
        // dotted symbol, no global unique `name` -> unresolved (honest).
        let dotted = edges.iter().find(|e| e.source.ends_with("vue user.name"));
        assert!(dotted.is_some(), "the dotted reference is emitted");
        assert!(
            dotted.unwrap().target.is_none(),
            "an unresolvable dotted reference stays unresolved"
        );
        assert!(
            edges.iter().all(|e| e.kind == CodeEdgeKind::References),
            "all template edges are References"
        );
    }

    /// 2. Svelte: `{count}` and `on:click={inc}` link to the script
    ///    symbols; the script body is masked.
    #[test]
    fn svelte_template_references_resolve() {
        let src = r#"<script>
  let count = 0;
  function inc() { count += 1; }
</script>
<button on:click={inc}>{count}</button>
"#;
        let edges = run(
            vec![
                symk(
                    "s:count",
                    "count",
                    "svelte",
                    SymbolKind::Variable,
                    "src/Counter.svelte",
                    2,
                    2,
                ),
                symk(
                    "s:inc",
                    "inc",
                    "svelte",
                    SymbolKind::Function,
                    "src/Counter.svelte",
                    3,
                    3,
                ),
            ],
            vec![("src/Counter.svelte", "svelte", src)],
        );
        assert!(
            edge_to(&edges, "svelte count", "s:count"),
            "brace count -> count"
        );
        assert!(
            edge_to(&edges, "svelte inc", "s:inc"),
            "on:click handler -> inc"
        );
        assert_eq!(edges.len(), 2, "no duplicate / script-internal edges");
    }

    /// 3. Astro: frontmatter symbols are linked from `{{ expr }}` and
    ///    `set:*` bindings.
    #[test]
    fn astro_template_references_resolve() {
        let src = "---\nexport const n = 5;\nexport function bump() { return n + 1; }\n---\n\n<template>\n  <p>{{ n }}</p>\n  <button set:text={bump}>bump</button>\n</template>\n";
        let edges = run(
            vec![
                symk(
                    "s:n",
                    "n",
                    "astro",
                    SymbolKind::Variable,
                    "src/Page.astro",
                    2,
                    2,
                ),
                symk(
                    "s:bump",
                    "bump",
                    "astro",
                    SymbolKind::Function,
                    "src/Page.astro",
                    3,
                    3,
                ),
            ],
            vec![("src/Page.astro", "astro", src)],
        );
        assert!(edge_to(&edges, "astro n", "s:n"), "mustache -> n");
        assert!(edge_to(&edges, "astro bump", "s:bump"), "set:text -> bump");
    }

    /// 4. Razor / Blazor: `@onclick` handler attributes, bare `@Ident`,
    ///    `@await`, and directive keywords are distinguished.
    #[test]
    fn razor_template_references_resolve() {
        let src = r#"@page "/counter"
@code {
    int n = 0;
    void Click() { n += 1; }
    async Task Awaited() { }
}
<button @onclick="Click">Click</button>
<span>@Title</span>
<p>@await Awaited</p>
"#;
        let edges = run(
            vec![
                symk(
                    "s:Click",
                    "Click",
                    "razor-blazor",
                    SymbolKind::Method,
                    "src/Counter.razor",
                    5,
                    5,
                ),
                symk(
                    "s:Title",
                    "Title",
                    "razor-blazor",
                    SymbolKind::Field,
                    "src/Counter.razor",
                    6,
                    6,
                ),
                symk(
                    "s:Awaited",
                    "Awaited",
                    "razor-blazor",
                    SymbolKind::Method,
                    "src/Counter.razor",
                    7,
                    7,
                ),
            ],
            vec![("src/Counter.razor", "razor-blazor", src)],
        );
        assert!(
            edge_to(&edges, "razor Click", "s:Click"),
            "@onclick=\"Click\" -> Click"
        );
        assert!(
            edge_to(&edges, "razor Title", "s:Title"),
            "bare @Title -> Title"
        );
        assert!(
            edge_to(&edges, "razor Awaited", "s:Awaited"),
            "@await Awaited -> Awaited"
        );
        assert!(
            !edges.iter().any(|e| e.source.ends_with("razor n")),
            "the masked @code block yields no reference"
        );
        assert!(
            !edges.iter().any(|e| e.source.ends_with("razor page")),
            "the @page directive keyword is skipped"
        );
    }

    /// 5. Liquid: `{% if x %}` / `{% for x in items %}` link to the
    ///    variable symbols the bespoke extractor mints from `{{ x }}`.
    #[test]
    fn liquid_template_references_resolve() {
        let src = r#"{{ user.name }}
{{ items }}
{% if user.active %}<p>hi</p>{% endif %}
{% for x in items %}{{ x }}{% endfor %}
"#;
        let edges = run(
            vec![
                symk(
                    "s:u",
                    "user.active",
                    "liquid",
                    SymbolKind::Variable,
                    "src/index.liquid",
                    3,
                    3,
                ),
                symk(
                    "s:i",
                    "items",
                    "liquid",
                    SymbolKind::Variable,
                    "src/index.liquid",
                    2,
                    2,
                ),
            ],
            vec![("src/index.liquid", "liquid", src)],
        );
        assert!(
            edge_to(&edges, "liquid user.active", "s:u"),
            "if tag -> the variable"
        );
        assert!(
            edge_to(&edges, "liquid items", "s:i"),
            "for tag ??the collection is a reference"
        );
        // The loop variable `x` has no symbol: an honest unresolved edge.
        let x = edges.iter().find(|e| e.source.ends_with("liquid x"));
        assert!(x.is_some(), "the loop variable is emitted");
        assert!(!x.unwrap().resolved, "the loop variable is unresolved");
    }

    /// 6. CFML: `#expr#` interpolations link to cfscript functions.
    #[test]
    fn cfml_template_references_resolve() {
        let src = "<cfscript>\nfunction greet() { return \"hi\"; }\n</cfscript>\n<p>#greet#</p>\n";
        let edges = run(
            vec![symk(
                "s:greet",
                "greet",
                "cfml",
                SymbolKind::Function,
                "src/greet.cfm",
                2,
                2,
            )],
            vec![("src/greet.cfm", "cfml", src)],
        );
        assert!(edge_to(&edges, "cfml greet", "s:greet"), "#greet# -> greet");
    }

    /// 7. DFM: `On<Event> = Handler` links the form component to the
    ///    handler symbol (in the unit file, via global resolution).
    #[test]
    fn dfm_template_references_resolve() {
        let dfm = "object Form1: TForm1\n  object btnOk: TButton\n    OnClick = DoOk\n  end\n  OnCreate = FormCreate\nend\n";
        let edges = run(
            vec![
                symk(
                    "s:do_ok",
                    "DoOk",
                    "pascal",
                    SymbolKind::Function,
                    "src/Form1.pas",
                    30,
                    32,
                ),
                symk(
                    "s:form_create",
                    "FormCreate",
                    "pascal",
                    SymbolKind::Function,
                    "src/Form1.pas",
                    40,
                    42,
                ),
            ],
            vec![("src/Form1.dfm", "dfm", dfm)],
        );
        assert!(
            edge_to(&edges, "Form1.btnOk.OnClick DoOk", "s:do_ok"),
            "btnOk.OnClick -> DoOk (cross-file, global unique)"
        );
        assert!(
            edge_to(&edges, "Form1.OnCreate FormCreate", "s:form_create"),
            "form-level OnCreate -> FormCreate"
        );
    }

    /// 8. MyBatis: `<include refid="X"/>` inside a statement links to the
    ///    fragment symbol. A same-file fragment wins; a global tie links
    ///    nothing (unresolved).
    #[test]
    fn mybatis_template_references_resolve() {
        let xml = "<mapper namespace=\"com.example.UserMapper\">\n  <sql id=\"userColumns\">id, name</sql>\n  <select id=\"findUser\">\n    SELECT <include refid=\"userColumns\"/> FROM user\n  </select>\n</mapper>\n";
        let own = symk(
            "s:cols1",
            "userColumns",
            "mybatis",
            SymbolKind::Other,
            "mappers/User.xml",
            2,
            2,
        );
        // Same-file unique wins (the local fragment).
        let edges = run(
            vec![own.clone()],
            vec![("mappers/User.xml", "mybatis", xml)],
        );
        assert!(
            edge_to(&edges, "findUser userColumns", "s:cols1"),
            "include -> the same-file fragment"
        );
        // A tie (two global fragments, none in this file) -> unresolved.
        let other = symk(
            "s:cols2",
            "userColumns",
            "mybatis",
            SymbolKind::Other,
            "mappers/Other.xml",
            3,
            3,
        );
        let edges2 = run(
            vec![own, other],
            vec![("mappers/Third.xml", "mybatis", xml)],
        );
        let tie = edges2
            .iter()
            .find(|e| e.source.ends_with("findUser userColumns"));
        assert!(tie.is_some(), "the include is emitted even on a tie");
        assert!(tie.unwrap().target.is_none(), "a tie links nothing");
    }

    /// Conservative: a name with no matching symbol yields an unresolved
    /// edge (never a guess), and non-template languages yield nothing.
    #[test]
    fn unresolved_and_out_of_scope_are_honest() {
        let src = "{% if missing %}{% endif %}\n{% if also_missing %}{% endif %}\n";
        let edges = run(vec![], vec![("src/index.liquid", "liquid", src)]);
        assert_eq!(edges.len(), 2, "both template references are emitted");
        assert!(
            edges.iter().all(|e| e.target.is_none() && !e.resolved),
            "no symbol -> every edge stays unresolved"
        );
        // A python file is out of scope for this synthesizer.
        let edges2 = run(
            vec![symk(
                "s:f",
                "f",
                "python",
                SymbolKind::Function,
                "a.py",
                1,
                1,
            )],
            vec![("a.py", "python", "def f(): ...\n")],
        );
        assert!(edges2.is_empty(), "non-template languages yield no edges");
    }
}
