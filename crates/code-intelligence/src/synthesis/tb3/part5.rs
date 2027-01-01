//! B3 synthesizer family, part 5 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

/// `@State @Prop @Link ...` — the reactive property decorators.
const ARKUI_REACTIVE_DECORATORS: &[&str] = &[
    "State",
    "Prop",
    "Link",
    "Provide",
    "Consume",
    "StorageLink",
    "StorageProp",
    "LocalStorageLink",
    "LocalStorageProp",
    "ObjectLink",
    "Local",
    "Provider",
    "Consumer",
];

pub struct ArkuiStateSynthesizer;

impl LanguageSynthesizer for ArkuiStateSynthesizer {
    fn id(&self) -> &'static str {
        "arkui-state-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.symbols.values().any(|s| s.language == "arkts") {
            return Vec::new();
        }
        let mut edges = Vec::new();
        for s in ctx.symbols.values() {
            if s.kind != SymbolKind::Struct || s.language != "arkts" {
                continue;
            }
            let Some(content) = file_content(ctx.files, &s.definition.file_id) else {
                continue;
            };
            let lines: Vec<&str> = content.lines().collect();
            let methods = children_of(ctx, s, &[SymbolKind::Method]);
            let Some(build) = methods.iter().find(|m| m.name == "build") else {
                continue;
            };
            let props: Vec<String> = children_of(ctx, s, &[SymbolKind::Field])
                .iter()
                .filter(|f| {
                    decorator_tokens(&lines, f.definition.line_start)
                        .iter()
                        .any(|d| ARKUI_REACTIVE_DECORATORS.contains(&d.as_str()))
                })
                .map(|f| regex::escape(&f.name))
                .collect();
            if props.is_empty() {
                continue;
            }
            let prop_alt = props.join("|");
            // `this.<prop> = x` — a bare `=` that must not be `==` (the
            // look-ahead is emulated with a manual byte check; the Rust regex
            // crate rejects look-arounds).
            let assign_re = regex::Regex::new(&format!(r"this\.(?:{prop_alt})\s*="))
                .expect("arkui assign regex");
            let mut_re = regex::Regex::new(&format!(
                r"this\.(?:{prop_alt})\s*(\+\+|--|[+\-*/%&|^]=|\.(push|pop|shift|unshift|splice|sort|reverse|fill)\s*\()"
            ))
            .expect("arkui mutation regex");
            let mut added = 0usize;
            for m in &methods {
                if m.id == build.id {
                    continue;
                }
                let start = m.definition.line_start as usize;
                let end = m.definition.line_end as usize;
                let Some(seg) = lines.get(start - 1..end) else {
                    continue;
                };
                let mut hit = false;
                for line in seg {
                    if mut_re.is_match(line) {
                        hit = true;
                        break;
                    }
                    for pm in assign_re.find_iter(line) {
                        let follows_eq = line
                            .chars()
                            .nth(pm.start() + pm.as_str().len())
                            .is_some_and(|c| c == '=');
                        if !follows_eq {
                            hit = true;
                            break;
                        }
                    }
                    if hit {
                        break;
                    }
                }
                if !hit {
                    continue;
                }
                if m.id <= build.id {
                    continue;
                }
                if added >= MAX_CALLBACKS_PER_CHANNEL {
                    break;
                }
                edges.push(SynthesizedEdge {
                    source: m.id.clone(),
                    target: Some(build.id.clone()),
                    kind: CodeEdgeKind::References,
                    level: SynthesisLevel::CallbackSynthesized,
                    resolved: true,
                });
                added += 1;
            }
        }
        edges
    }
}

const ARKUI_EMITTER_FANOUT_CAP: usize = 8;

pub struct ArkuiEmitterSynthesizer;

impl LanguageSynthesizer for ArkuiEmitterSynthesizer {
    fn id(&self) -> &'static str {
        "arkui-emitter-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(_, lang, _)| lang == "arkts")
            && !ctx.symbols.values().any(|s| s.language == "arkts")
        {
            return Vec::new();
        }
        let emitter_re = regex::Regex::new(
            r"emitter\s*\.\s*(emit|on|once)\s*\(\s*([A-Za-z_$][\w$.]*|\{[^)]{0,120}?\beventId\s*:\s*[^,}]+[^)]*?\})",
        )
        .expect("arkui emitter regex");
        let mut edges = Vec::new();
        let mut buckets: std::collections::BTreeMap<String, (Vec<String>, Vec<String>)> =
            std::collections::BTreeMap::new();
        for (path, _lang, content) in ctx.files {
            if !path.ends_with(".ets") || !content.contains("emitter.") {
                continue;
            }
            let stripped = strip_comments(content, "arkts");
            for pm in emitter_re.captures_iter(&stripped) {
                let kind = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                let token = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                // Key recovery: numeric keys scope to the file; named keys to the
                // project (no workspace-package table in our model); local vars
                // are chased one level (a `new EventsId(K)` or `= K` declaration).
                let key = if token.chars().all(|c| c.is_ascii_digit()) && !token.is_empty() {
                    Some(format!("num:{path}:{token}"))
                } else if token.starts_with("new EventsId(") {
                    let inner = token
                        .trim_start_matches("new EventsId(")
                        .trim_end()
                        .trim_end_matches(')');
                    if inner.chars().all(|c| c.is_ascii_digit()) && !inner.is_empty() {
                        Some(format!("num:{path}:{inner}"))
                    } else {
                        None
                    }
                } else if token.contains('.') {
                    Some(format!("name:::{token}"))
                } else {
                    let name_re = regex::Regex::new(&format!(
                        r"(?:(?:let|var|const)\s*)?{}\s*=\s*(new\s+EventsId\()?\s*(\w+)\s*",
                        regex::escape(token)
                    ))
                    .expect("arkui emitter local decl regex");
                    match name_re.captures(&stripped) {
                        Some(m) => {
                            let decl = m.get(2).map(|g| g.as_str()).unwrap_or("");
                            if m.get(1).is_some() {
                                // A `= new EventsId(...)` declaration — its value
                                // is a computed key; do not bridge.
                                None
                            } else if decl.chars().all(|c| c.is_ascii_digit()) && !decl.is_empty() {
                                Some(format!("num:{path}:{decl}"))
                            } else {
                                Some(format!("name:::{decl}"))
                            }
                        }
                        None => None,
                    }
                };
                let Some(key) = key else { continue };
                let pos = pm.get(0).map(|m| m.start()).unwrap_or(0);
                let line = line_of(&stripped, pos);
                let Some(enc) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                let b = buckets.entry(key).or_insert((Vec::new(), Vec::new()));
                if kind == "emit" {
                    b.0.push(enc.id.clone());
                } else {
                    b.1.push(enc.id.clone());
                }
            }
        }
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (_key, (emitters, handlers)) in buckets {
            let e = emitters
                .into_iter()
                .take(ARKUI_EMITTER_FANOUT_CAP)
                .collect::<Vec<_>>();
            let h = handlers
                .into_iter()
                .take(ARKUI_EMITTER_FANOUT_CAP)
                .collect::<Vec<_>>();
            for e_id in &e {
                for h_id in &h {
                    if e_id == h_id {
                        continue;
                    }
                    if !seen.insert((e_id.clone(), h_id.clone())) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: e_id.clone(),
                        target: Some(h_id.clone()),
                        kind: CodeEdgeKind::References,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved: true,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 5. ArkUI router: `router.pushUrl({ url: '...' })` navigates to the page
//    struct (must carry `@Entry`).
// ---------------------------------------------------------------------------

pub struct ArkuiRouteSynthesizer;

impl LanguageSynthesizer for ArkuiRouteSynthesizer {
    fn id(&self) -> &'static str {
        "arkui-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(_, lang, _)| lang == "arkts")
            && !ctx.symbols.values().any(|s| s.language == "arkts")
        {
            return Vec::new();
        }
        let route_re = regex::Regex::new(
            r#"router\s*\.\s*(?:pushUrl|replaceUrl)\s*\(\s*\{[^)]{0,200}?\burl\s*:\s*['"]([\w\-./]+)['"]"#,
        )
        .expect("arkui route regex");
        let mut edges = Vec::new();
        for (path, _lang, content) in ctx.files {
            if !path.ends_with(".ets") || !content.contains("router.") {
                continue;
            }
            let stripped = strip_comments(content, "arkts");
            for pm in route_re.captures_iter(&stripped) {
                let url = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                let target_path = format!("/src/main/ets/{url}.ets");
                let cands = ctx
                    .files
                    .iter()
                    .filter(|(p, _, _)| p.as_str() == target_path || p.ends_with(&target_path))
                    .count();
                if cands != 1 {
                    continue;
                }
                let Some(target) = ctx.symbols.values().find(|s| {
                    s.kind == SymbolKind::Struct
                        && s.language == "arkts"
                        && s.definition.file_id == target_path
                        && ctx
                            .files
                            .iter()
                            .find(|(p, _, _)| p == &target_path)
                            .map(|(_, _, c)| {
                                decorator_tokens(
                                    &c.lines().collect::<Vec<_>>(),
                                    s.definition.line_start,
                                )
                                .iter()
                                .any(|d| d == "Entry")
                            })
                            .unwrap_or(false)
                }) else {
                    continue;
                };
                let pos = pm.get(0).map(|m| m.start()).unwrap_or(0);
                let line = line_of(&stripped, pos);
                let Some(source) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                edges.push(SynthesizedEdge {
                    source: source.id.clone(),
                    target: Some(target.id.clone()),
                    kind: CodeEdgeKind::Calls,
                    level: SynthesisLevel::CallbackSynthesized,
                    resolved: true,
                });
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 6. C++ polymorphism by name: a subclass method overriding a base method.
//    Supertypes come from the declaration's base clause (`class X : Base`).
// ---------------------------------------------------------------------------

/// The base class names written in a C++ class/struct declaration region —
/// port of the upstream supertype read (base-clause parse; access
/// specifiers and template arguments skipped).
fn cpp_base_names(lines: &[&str], line_start: u32, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    // The declaration may start a couple of lines above (attributes).
    let lo = line_start.saturating_sub(4) as usize;
    let hi = (line_start as usize).min(lines.len());
    let region = lines
        .get(lo..hi)
        .map(|sl| sl.join("\n"))
        .unwrap_or_default();
    // Locate the head: `class Name` / `struct Name` / `union Name`.
    let re = regex::Regex::new(&format!(
        r"\b(?:class|struct|union)\s+{}\s*(<[^{{}};]*>)?",
        regex::escape(name)
    ))
    .expect("cpp class head regex");
    let Some(pm) = re.find(&region) else {
        return out;
    };
    // From after the head (and its template args) to the `{` / `;` / end.
    let rest = &region[pm.end()..];
    let cut = rest
        .find('{')
        .or_else(|| rest.find(';'))
        .unwrap_or(rest.len());
    let tail = rest[..cut].trim_start();
    if !tail.starts_with(':') {
        return out;
    }
    // Split the base list at top level (template args keep commas together).
    for part in split_top_level_sep(&tail[1..], ',') {
        let part = part.trim();
        let part = part
            .replace("public", " ")
            .replace("protected", " ")
            .replace("private", " ");
        // The base is the last identifier-like token (skip `template<...>`).
        let cleaned: String = part
            .chars()
            .filter(|c| !matches!(c, '<' | '>' | ',' | ':'))
            .collect();
        let tok = cleaned.split_whitespace().last().map(|t| {
            // Strip a leading qualified path down to the last segment.
            t.rsplit("::").next().unwrap_or(t)
        });
        if let Some(t) = tok {
            if is_plain_ident(t) {
                out.push(t.to_string());
            }
        }
    }
    out
}

pub struct CppOverrideSynthesizer;

impl LanguageSynthesizer for CppOverrideSynthesizer {
    fn id(&self) -> &'static str {
        "cpp-override-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.symbols.values().any(|s| s.language == "cpp") {
            return Vec::new();
        }
        let mut edges = Vec::new();
        for s in ctx.symbols.values() {
            if s.kind != SymbolKind::Class || s.language != "cpp" {
                continue;
            }
            let Some(content) = file_content(ctx.files, &s.definition.file_id) else {
                continue;
            };
            let lines: Vec<&str> = content.lines().collect();
            let methods = children_of(ctx, s, &[SymbolKind::Method]);
            if methods.is_empty() {
                continue;
            }
            let bases = cpp_base_names(&lines, s.definition.line_start, &s.name);
            for base_name in &bases {
                let base_cands: Vec<&Symbol> = ctx
                    .symbols
                    .values()
                    .filter(|b| b.name == *base_name && b.language == "cpp")
                    .collect();
                let Some(base) = base_cands.first() else {
                    continue;
                };
                if base.id == s.id {
                    continue;
                }
                let base_methods = children_of(ctx, base, &[SymbolKind::Method]);
                let mut added = 0usize;
                for bm in &base_methods {
                    for m in &methods {
                        if m.name != bm.name {
                            continue;
                        }
                        if m.id == bm.id {
                            continue;
                        }
                        if added >= MAX_CALLBACKS_PER_CHANNEL {
                            break;
                        }
                        edges.push(SynthesizedEdge {
                            source: bm.id.clone(),
                            target: Some(m.id.clone()),
                            kind: CodeEdgeKind::References,
                            level: SynthesisLevel::CallbackSynthesized,
                            resolved: true,
                        });
                        added += 1;
                    }
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 7. Kotlin multiplatform: an `actual` declaration implements its `expect`
//    twin (same qualified name, compatible kind, other file).
// ---------------------------------------------------------------------------

fn kmp_kind_compatible(a: &SymbolKind, b: &SymbolKind) -> bool {
    a == b
        || matches!(
            (a, b),
            (
                SymbolKind::Class
                    | SymbolKind::Interface
                    | SymbolKind::Struct
                    | SymbolKind::Enum
                    | SymbolKind::Other,
                SymbolKind::Class
                    | SymbolKind::Interface
                    | SymbolKind::Struct
                    | SymbolKind::Enum
                    | SymbolKind::Other
            )
        )
}

fn has_actual_keyword(content: &str, line_start: u32, line_end: u32) -> bool {
    let re = regex::Regex::new(r"\bactual\b").expect("kotlin actual regex");
    let lines: Vec<&str> = content.lines().collect();
    let lo = line_start.saturating_sub(1) as usize;
    let hi = (line_end as usize).min(lines.len());
    lines
        .get(lo..hi)
        .map(|sl| sl.join("\n"))
        .is_some_and(|seg| re.is_match(&seg))
}

pub struct KotlinExpectActualSynthesizer;

impl LanguageSynthesizer for KotlinExpectActualSynthesizer {
    fn id(&self) -> &'static str {
        "kotlin-expect-actual-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.symbols.values().any(|s| s.language == "kotlin") {
            return Vec::new();
        }
        let mut edges = Vec::new();
        for node in ctx.symbols.values() {
            if node.language != "kotlin" {
                continue;
            }
            let Some(content) = file_content(ctx.files, &node.definition.file_id) else {
                continue;
            };
            if !has_actual_keyword(
                content,
                node.definition.line_start,
                node.definition.line_end,
            ) {
                continue;
            }
            let candidates: Vec<&Symbol> = ctx
                .symbols
                .values()
                .filter(|c| {
                    c.language == "kotlin"
                        && c.id != node.id
                        && c.qualified_name == node.qualified_name
                        && c.definition.file_id != node.definition.file_id
                        && kmp_kind_compatible(&c.kind, &node.kind)
                })
                .collect();
            for cand in candidates.into_iter().take(MAX_CALLBACKS_PER_CHANNEL) {
                edges.push(SynthesizedEdge {
                    source: cand.id.clone(),
                    target: Some(node.id.clone()),
                    kind: CodeEdgeKind::Implements,
                    level: SynthesisLevel::CallbackSynthesized,
                    resolved: true,
                });
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 8. Interface overrides: a concrete type's method implements the interface's
//    (supertypes detected from source per language; Go by promotion).
// ---------------------------------------------------------------------------

const IFACE_OVERRIDE_LANGS: &[&str] = &[
    "java",
    "kotlin",
    "csharp",
    "typescript",
    "tsx",
    "javascript",
    "jsx",
    "swift",
    "scala",
    "go",
    "rust",
    "arkts",
];

/// The supertype names a class/struct declaration writes — port of the
/// upstream per-language supertype read (extends / implements / swift colon
/// list / go embedded fields).
fn supertype_names_of(lines: &[&str], line_start: u32, name: &str, language: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lo = line_start.saturating_sub(4) as usize;
    let hi = (line_start as usize).min(lines.len());
    let region = lines
        .get(lo..hi)
        .map(|sl| sl.join("\n"))
        .unwrap_or_default();
    let head_re = regex::Regex::new(&format!(
        r"\b(?:class|struct)\s+{}\s*(<[^{{}};]*>)?(?:\s*(?:final|open|abstract)\s*)*",
        regex::escape(name)
    ))
    .expect("supertype head regex");
    // Go: the embeddings are the struct body's field list — a lone
    // capitalized identifier on a field line is an embedded type. The body
    // follows the declaration's `{`, so scan from the declaration line on.
    if language == "go" {
        for l in lines
            .iter()
            .skip((line_start as usize).min(lines.len()))
            .take(40)
        {
            let t = l.trim();
            if t.is_empty() {
                continue;
            }
            if t == "}" {
                break;
            }
            // An inline body on the declaration line (`type X struct { A }`):
            // take the single capitalized identifiers before the `}` (skipping
            // X itself, which is the type being defined).
            if let Some(c) = t.find('}') {
                for w in t[..c].split_whitespace() {
                    let bare = w.trim().trim_end_matches(',');
                    if !bare.is_empty()
                        && bare != name
                        && is_plain_ident(bare)
                        && bare.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    {
                        out.push(bare.to_string());
                    }
                }
                break;
            }
            let ws: Vec<&str> = t.split_whitespace().collect();
            if ws.len() == 1
                && ws[0] != name
                && is_plain_ident(ws[0])
                && ws[0].chars().next().is_some_and(|c| c.is_ascii_uppercase())
            {
                out.push(ws[0].to_string());
            }
        }
        return out;
    }
    let Some(pm) = head_re.find(&region) else {
        return out;
    };
    let rest = &region[pm.end()..];
    let cut = rest
        .find('{')
        .or_else(|| rest.find(';'))
        .unwrap_or(rest.len());
    let tail: &str = &rest[..cut];
    let is_ts = matches!(
        language,
        "typescript" | "tsx" | "javascript" | "jsx" | "arkts"
    );
    // `implements A, B` / `extends C`
    for kw in ["implements", "extends"] {
        if let Some(i) = tail.find(kw) {
            let after = &tail[i + kw.len()..];
            let seg = after
                .find(|c| ['{', ';'].contains(&c))
                .map(|j| &after[..j])
                .unwrap_or(after);
            for part in split_top_level_sep(seg, ',') {
                let part = part.trim();
                // Skip a leading `<...>` (a TS extends clause starts with the
                // template args, which were already consumed by the head).
                let part = part.trim_start_matches(['<', '>', ',']);
                let tok = part
                    .split_whitespace()
                    .next()
                    .map(|t| {
                        let t = t.rsplit("::").next().unwrap_or(t);
                        t.rsplit('.').next().unwrap_or(t)
                    })
                    .unwrap_or("");
                if is_plain_ident(tok) {
                    out.push(tok.to_string());
                }
            }
        }
    }
    // swift / ts: a `: A, B` list after the head (ts uses `extends`/`implements`
    // above; swift uses a plain colon list).
    if language == "swift" || is_ts {
        // Only for swift does a bare `:` carry the supertype list.
        if language == "swift" {
            if let Some(i) = tail.find(':') {
                let after = &tail[i + 1..];
                let seg = after
                    .find(|c| ['{', ';'].contains(&c))
                    .map(|j| &after[..j])
                    .unwrap_or(after);
                for part in split_top_level_sep(seg, ',') {
                    let tok = part.split_whitespace().next().unwrap_or("");
                    if is_plain_ident(tok) {
                        out.push(tok.to_string());
                    }
                }
            }
        }
    }
    out
}

/// The parameter type list of a signature (`(...)` part), for the overloaded-
/// method filter of java/kotlin/csharp/scala — port of the upstream
/// `paramTypes`.
fn param_type_list(sig: &str) -> Vec<String> {
    let Some(open) = sig.find('(') else {
        return Vec::new();
    };
    let Some(close) = sig.rfind(')') else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    let inner = &sig[open + 1..close];
    let mut out = Vec::new();
    for part in split_top_level_sep(inner, ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let part = part.replace("final", "").trim().to_string();
        // A `Type name` pair: the type is everything but the last identifier.
        let ws: Vec<&str> = part.split_whitespace().collect();
        let ty = if ws.len() >= 2 {
            ws[..ws.len() - 1].join(" ")
        } else {
            part.clone()
        };
        let ty = ty.trim().trim_end_matches(['&', '*']).trim().to_string();
        if !ty.is_empty() {
            out.push(ty);
        }
    }
    out
}

/// The method keys of a Go interface/struct's methods: exported methods key
/// by name alone; unexported ones key by `{dir-of-the-method-file}\0{name}`
/// (port of the upstream `goMethodKey`).
fn go_method_key(m: &Symbol) -> String {
    let exported = m.name.chars().next().is_some_and(|c| c.is_uppercase());
    if exported {
        m.name.clone()
    } else {
        format!("{}\0{}", go_dir_of(&m.definition.file_id), m.name)
    }
}

/// The Go interface satisfaction: a struct implements the interface when its
/// own + promoted (embedding-BFS) method set covers every interface method
/// key, and no key is ambiguously promoted. Returns the per-interface-method
/// provider (shallowest unique provider) when satisfied.
fn go_implements<'a, 'b: 'a>(
    iface: &'a Symbol,
    st: &'a Symbol,
    ctx: &'b SynthesisContext<'a>,
    go_structs: &[&'a Symbol],
) -> Option<Vec<(&'a Symbol, String)>> {
    let iface_keys: Vec<(String, &Symbol)> = children_of(ctx, iface, &[SymbolKind::Method])
        .into_iter()
        .map(|m| (go_method_key(m), m))
        .collect();
    if iface_keys.is_empty() {
        return None;
    }
    // The structs reachable from `st` through embeddings, BFS (name ->
    // (depth, path)). An interface embedding counts as its whole method set;
    // a double path at the same depth is ambiguous (nothing).
    let mut visited: std::collections::BTreeMap<
        String,
        (usize, std::collections::BTreeSet<String>),
    > = std::collections::BTreeMap::new();
    visited.insert(
        st.name.clone(),
        (0, std::collections::BTreeSet::from([st.id.clone()])),
    );
    let mut queue: Vec<(&Symbol, usize)> = vec![(st, 0)];
    while let Some((cur, depth)) = queue.pop() {
        let Some(content) = file_content(ctx.files, &cur.definition.file_id) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        let embeds = supertype_names_of(&lines, cur.definition.line_start, &cur.name, "go");
        for name in embeds {
            if visited.contains_key(&name) {
                continue;
            }
            let cand: Vec<&Symbol> = go_structs
                .iter()
                .copied()
                .filter(|c| c.name == name)
                .collect();
            if cand.is_empty() {
                continue;
            }
            let c = cand[0];
            visited
                .entry(name.clone())
                .or_insert((depth + 1, std::collections::BTreeSet::new()))
                .1
                .insert(cur.id.clone());
            queue.push((c, depth + 1));
        }
    }
    // For each interface method key: the providers (own + promoted), the
    // shallowest single one wins; a tie at the shallowest depth = ambiguous.
    let mut links: Vec<(&Symbol, String)> = Vec::new();
    for (key, _im) in &iface_keys {
        let mut best: Option<(&Symbol, usize)> = None;
        let mut ambiguous = false;
        for (name, (depth, _path)) in &visited {
            let members: Vec<&Symbol> = go_structs
                .iter()
                .copied()
                .filter(|c| c.name == *name)
                .flat_map(|c| children_of(ctx, c, &[SymbolKind::Method]).into_iter())
                .collect();
            for m in members {
                if &go_method_key(m) == key {
                    match best {
                        Some((_, d)) if d == *depth => ambiguous = true,
                        Some((_, d)) if *depth < d => {
                            best = Some((m, *depth));
                        }
                        None => best = Some((m, *depth)),
                        _ => {}
                    }
                }
            }
        }
        if ambiguous || best.is_none() {
            return None;
        }
        links.push((best.unwrap().0, key.clone()));
    }
    Some(links)
}

pub struct IfaceOverrideSynthesizer;

impl LanguageSynthesizer for IfaceOverrideSynthesizer {
    fn id(&self) -> &'static str {
        "iface-override-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let lang_set: std::collections::BTreeSet<&str> =
            ctx.symbols.values().map(|s| s.language.as_str()).collect();
        let Some(lang) = IFACE_OVERRIDE_LANGS
            .iter()
            .find(|l| lang_set.contains(**l))
            .copied()
        else {
            return Vec::new();
        };
        let concrete_kinds: [SymbolKind; 2] = [SymbolKind::Class, SymbolKind::Struct];
        let concrete: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| {
                (concrete_kinds.contains(&s.kind) || s.kind == SymbolKind::Enum)
                    && lang_set.contains(s.language.as_str())
            })
            .collect();
        let interfaces: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| {
                (s.kind == SymbolKind::Interface || (lang == "rust" && s.kind == SymbolKind::Trait))
                    && lang_set.contains(s.language.as_str())
            })
            .collect();
        if concrete.is_empty() || interfaces.is_empty() {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        let mut linked: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        // (1) name links (a concrete type with the interface's name) +
        // (2a) supertype links (source-detected extends/implements).
        let mut sup_links: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for i in &interfaces {
            let mut cap = 0usize;
            // Name match.
            for c in &concrete {
                if c.name != i.name {
                    continue;
                }
                if cap >= MAX_CALLBACKS_PER_CHANNEL {
                    break;
                }
                if seen.insert((c.id.clone(), i.id.clone())) {
                    edges.push(SynthesizedEdge {
                        source: c.id.clone(),
                        target: Some(i.id.clone()),
                        kind: CodeEdgeKind::Implements,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved: true,
                    });
                    cap += 1;
                }
            }
            // Supertype match (per language; go structs' supertypes are
            // embeddings, not interfaces — skipped for go).
            if lang == "go" {
                continue;
            }
            for c in &concrete {
                let Some(content) = file_content(ctx.files, &c.definition.file_id) else {
                    continue;
                };
                let lines: Vec<&str> = content.lines().collect();
                let supers =
                    supertype_names_of(&lines, c.definition.line_start, &c.name, &c.language);
                for sup in &supers {
                    let i2 = match interfaces
                        .iter()
                        .find(|x| x.name == *sup && x.language == c.language)
                    {
                        Some(x) => x,
                        None => continue,
                    };
                    if !seen.insert((c.id.clone(), i2.id.clone())) {
                        continue;
                    }
                    sup_links
                        .entry(c.id.clone())
                        .or_default()
                        .push(i2.id.clone());
                    edges.push(SynthesizedEdge {
                        source: c.id.clone(),
                        target: Some(i2.id.clone()),
                        kind: CodeEdgeKind::Implements,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved: true,
                    });
                }
            }
        }
        // (2b) Go: heuristic implements via method-set promotion.
        let go_structs: Vec<&Symbol> = if lang == "go" {
            concrete.clone()
        } else {
            Vec::new()
        };
        let go_interfaces: Vec<&Symbol> = if lang == "go" {
            interfaces.clone()
        } else {
            Vec::new()
        };
        for i in &go_interfaces {
            for c in &go_structs {
                if c.name == i.name {
                    continue; // the name branch already linked it
                }
                if let Some(links) = go_implements(i, c, ctx, &go_structs) {
                    if seen.insert((c.id.clone(), i.id.clone())) {
                        edges.push(SynthesizedEdge {
                            source: c.id.clone(),
                            target: Some(i.id.clone()),
                            kind: CodeEdgeKind::Implements,
                            level: SynthesisLevel::CallbackSynthesized,
                            resolved: true,
                        });
                    }
                    linked.insert(c.id.clone());
                    // The promoted method links use the leftover budget.
                    let i_methods = children_of(ctx, i, &[SymbolKind::Method]);
                    for (provider, key) in &links {
                        let im = i_methods.iter().find(|m| go_method_key(m) == *key);
                        let Some(im) = im else {
                            continue;
                        };
                        if provider.id == c.id && im.name == c.name {
                            continue;
                        }
                        if seen.insert((provider.id.clone(), im.id.clone())) {
                            edges.push(SynthesizedEdge {
                                source: provider.id.clone(),
                                target: Some(im.id.clone()),
                                kind: CodeEdgeKind::Implements,
                                level: SynthesisLevel::CallbackSynthesized,
                                resolved: true,
                            });
                        }
                    }
                }
            }
        }
        // (3) method bridge links: for each interface method, the linked
        //     concrete type's same-named method implements it.
        let linked_concrete: Vec<&&Symbol> = if lang == "go" {
            go_structs
                .iter()
                .filter(|c| linked.contains(&c.id))
                .collect()
        } else {
            concrete
                .iter()
                .filter(|c| sup_links.contains_key(&c.id))
                .collect()
        };
        for i in &interfaces {
            let iface_methods = children_of(ctx, i, &[SymbolKind::Method]);
            for im in &iface_methods {
                for c in &linked_concrete {
                    let cmethods = children_of(ctx, c, &[SymbolKind::Method]);
                    let Some(sup) = cmethods.iter().find(|m| m.name == im.name) else {
                        continue;
                    };
                    // The overloaded-method filter (java/kotlin/csharp/scala):
                    // a same-named overload links only when the parameter type
                    // lists disagree.
                    if matches!(lang, "java" | "kotlin" | "csharp" | "scala") {
                        let a = sup
                            .signature
                            .as_deref()
                            .map(param_type_list)
                            .unwrap_or_default();
                        let b = im
                            .signature
                            .as_deref()
                            .map(param_type_list)
                            .unwrap_or_default();
                        if !a.is_empty()
                            && !b.is_empty()
                            && a.len() == b.len()
                            && a.len() > 1
                            && a != b
                        {
                            continue;
                        }
                    }
                    if sup.id == im.id {
                        continue;
                    }
                    if seen.insert((sup.id.clone(), im.id.clone())) {
                        edges.push(SynthesizedEdge {
                            source: sup.id.clone(),
                            target: Some(im.id.clone()),
                            kind: CodeEdgeKind::Implements,
                            level: SynthesisLevel::CallbackSynthesized,
                            resolved: true,
                        });
                    }
                }
            }
        }
        // (4) Rust: `impl Trait for Type` — the type implements the trait.
        if lang == "rust" {
            let impl_re = regex::Regex::new(
                r"\bimpl\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s+for\s+([A-Za-z_]\w*)",
            )
            .expect("rust impl for regex");
            for (_, _lang, content) in ctx.files {
                for line in content.lines() {
                    for pm in impl_re.captures_iter(line) {
                        let traits = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                        let ty = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                        for part in traits.split(',') {
                            let t = part.split_whitespace().next().unwrap_or("");
                            if !is_plain_ident(t) {
                                continue;
                            }
                            let Some(trait_node) = interfaces.iter().find(|x| x.name == t) else {
                                continue;
                            };
                            let Some(type_node) = ctx.symbols.values().find(|s| {
                                s.language == "rust"
                                    && s.name == ty
                                    && (s.kind == SymbolKind::Struct || s.kind == SymbolKind::Class)
                            }) else {
                                continue;
                            };
                            if seen.insert((type_node.id.clone(), trait_node.id.clone())) {
                                edges.push(SynthesizedEdge {
                                    source: type_node.id.clone(),
                                    target: Some(trait_node.id.clone()),
                                    kind: CodeEdgeKind::Implements,
                                    level: SynthesisLevel::CallbackSynthesized,
                                    resolved: true,
                                });
                            }
                        }
                    }
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Batch 8: HTTP route registration -> handler (router class). The route node
// is a virtual source id (`{path}::{id}:{METHOD} {url}`); the handler is
// resolved by name (same-file Function/Method first, dotted reference next,
// globally-unique fallback — a tie links nothing). A route dispatches to its
// handler (`Calls`); the registration goes through the framework's routing
// callback (`CallbackSynthesized`). An unreadable or ambiguous handler leaves
// the edge unresolved (honesty, INV-11: never guessed).
// ---------------------------------------------------------------------------

/// Express: `app.get('/users/:id', getUser)` / `router.post(...)`.
pub struct ExpressRouteSynthesizer;

impl LanguageSynthesizer for ExpressRouteSynthesizer {
    fn id(&self) -> &'static str {
        "express-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(app|router)\.(get|post|put|delete|patch|all)\s*\(\s*['"]([^'"]+)['"]\s*,\s*([A-Za-z_$][\w$]*)"#,
        )
        .expect("express route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            if !uses_framework(
                content,
                &[
                    "require('express')",
                    "require(\"express\")",
                    "from 'express'",
                    "from \"express\"",
                    "import express",
                ],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "express",
                        method.to_uppercase().as_str(),
                        url,
                        target,
                    );
                }
            }
        }
        edges
    }
}

/// Elysia (Bun): `app.get('/path', handler)` — chained on `new Elysia(...)`.
pub struct ElysiaRouteSynthesizer;

impl LanguageSynthesizer for ElysiaRouteSynthesizer {
    fn id(&self) -> &'static str {
        "elysia-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(app|server)\.(get|post|put|delete|patch)\s*\(\s*['"]([^'"]+)['"]\s*,\s*([A-Za-z_$][\w$]*)"#,
        )
        .expect("elysia route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            if !uses_framework(
                content,
                &["new Elysia(", "from 'elysia'", "from \"elysia\""],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "elysia",
                        method.to_uppercase().as_str(),
                        url,
                        target,
                    );
                }
            }
        }
        edges
    }
}

/// NestJS: `@Controller(...)` classes whose methods carry an HTTP
/// decorator (`@Get('sub')`, ...). The decorated method is the route handler.
pub struct NestjsControllerSynthesizer;

impl LanguageSynthesizer for NestjsControllerSynthesizer {
    fn id(&self) -> &'static str {
        "nestjs-controller-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        const HTTP_DECORATORS: &[&str] = &[
            "Get",
            "Post",
            "Put",
            "Delete",
            "Patch",
            "Head",
            "Options",
            "RequestMapping",
        ];
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            if !uses_framework(content, &["@nestjs/common", "@Controller("]) {
                continue;
            }
            let lines: Vec<&str> = content.lines().collect();
            for class in ctx.symbols.values() {
                if class.kind != SymbolKind::Class || class.definition.file_id != *path {
                    continue;
                }
                let class_decorators = decorator_tokens(&lines, class.definition.line_start);
                if !class_decorators.iter().any(|t| t == "Controller") {
                    continue;
                }
                let methods = children_of(ctx, class, &[SymbolKind::Method]);
                for m in methods {
                    let method_decorators = decorator_tokens(&lines, m.definition.line_start);
                    let decorator = method_decorators
                        .iter()
                        .find(|t| HTTP_DECORATORS.contains(&t.as_str()));
                    let Some(decorator) = decorator else {
                        continue;
                    };
                    let method = if decorator == "RequestMapping" {
                        "*".to_string()
                    } else {
                        decorator.to_uppercase()
                    };
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "nestjs",
                        &method,
                        m.name.as_str(),
                        Some(m.id.clone()),
                    );
                }
            }
        }
        edges
    }
}

/// Nuxt: `pages/**` screen files and `server/api/**` endpoint files are the
/// route (derived from the file path); the route links to the file's module
/// symbol (or, for an endpoint, its exported handler function).
pub struct NuxtPageSynthesizer;

impl LanguageSynthesizer for NuxtPageSynthesizer {
    fn id(&self) -> &'static str {
        "nuxt-page-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        const MARKERS: &[&str] = &[
            "from '#imports'",
            "defineNuxtComponent",
            "from 'nuxt'",
            "useNuxt(",
        ];
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            let norm0 = path.replace('\\', "/");
            // The route segment may be rooted (`pages/...`) or relative
            // (`pages/...` without a leading slash).
            let is_page = (norm0.contains("/pages/") || norm0.starts_with("pages/"))
                && path.ends_with(".vue");
            let is_api = (norm0.contains("/server/api/") || norm0.starts_with("server/api/"))
                && (path.ends_with(".ts") || path.ends_with(".js"));
            if !is_page && !is_api {
                continue;
            }
            if !matches!(language.as_str(), "vue" | "javascript" | "typescript") {
                continue;
            }
            // Gate: a page file needs a Nuxt marker; an endpoint file is
            // recognized by its path alone.
            if !is_api && !uses_framework(content, MARKERS) {
                continue;
            }
            // The route, derived from the file path.
            let norm = norm0;
            let url = if is_api {
                let rest = norm
                    .strip_prefix("server/api/")
                    .or_else(|| {
                        norm.find("server/api/")
                            .map(|i| &norm[i + "server/api/".len()..])
                    })
                    .unwrap_or(&norm);
                let rest = rest
                    .strip_suffix(".ts")
                    .or_else(|| rest.strip_suffix(".js"))
                    .unwrap_or(rest);
                format!("/api/{}", rest)
            } else {
                let rest = norm
                    .strip_prefix("pages/")
                    .or_else(|| norm.find("pages/").map(|i| &norm[i + "pages/".len()..]))
                    .unwrap_or(&norm);
                let rest = rest.strip_suffix(".vue").unwrap_or(rest);
                let rest = rest.strip_suffix("index").unwrap_or(rest);
                if rest.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", rest)
                }
            };
            // The handler: the file's module symbol, else its first
            // Function (an endpoint) / Class (a page component), by id order.
            let target = ctx
                .symbols
                .values()
                .filter(|s| s.definition.file_id == *path)
                .min_by(|a, b| a.id.cmp(&b.id))
                .filter(|s| {
                    s.kind == SymbolKind::Module
                        || s.kind == SymbolKind::Function
                        || s.kind == SymbolKind::Class
                })
                .map(|s| s.id.clone());
            route_edge(&mut edges, &mut seen, path, "nuxt", "*", &url, target);
        }
        edges
    }
}

/// Django: `path('users/', views.user_list)` / `re_path(...)` in a
/// `urls.py` — the view callable is the route handler.
pub struct DjangoRouteSynthesizer;

impl LanguageSynthesizer for DjangoRouteSynthesizer {
    fn id(&self) -> &'static str {
        "django-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(path|re_path)\s*\(\s*['"]([^'"]+)['"]\s*,\s*([A-Za-z_][\w.]*)"#,
        )
        .expect("django route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "python" {
                continue;
            }
            let gate = path.ends_with("urls.py")
                || uses_framework(
                    content,
                    &[
                        "from django.urls import",
                        "from django.conf.urls",
                        "django.urls",
                    ],
                );
            if !gate {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(&mut edges, &mut seen, path, "django", "*", url, target);
                }
            }
        }
        edges
    }
}

/// Shared shape for Flask / FastAPI: `@<recv>.route(<path>)` /
/// `@<recv>.<http>(<path>)` on a function — the decorated function (the next
/// `def` below the decorator line) is the route handler.
fn decorator_http_routes(
    ctx: &SynthesisContext<'_>,
    gate: &[&str],
    id: &str,
) -> Vec<SynthesizedEdge> {
    let re =
        regex::Regex::new(r#"@\w+\.(route|get|post|put|delete|patch)\s*\(\s*['"]([^'"]+)['"]"#)
            .expect("decorator http route regex");
    let mut edges = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (path, language, content) in ctx.files {
        if language != "python" {
            continue;
        }
        if !uses_framework(content, gate) {
            continue;
        }
        let lines: Vec<&str> = content.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let line_no = (index + 1) as u32;
            for pm in re.captures_iter(line) {
                let method = if pm.get(1).map(|m| m.as_str()) == Some("route") {
                    "*"
                } else {
                    pm.get(1).map(|m| m.as_str()).unwrap_or("")
                };
                let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                // The decorated function: the next Function/Method in the
                // same file below the decorator line (decorator stacks sit
                // directly above the `def`).
                let target = ctx
                    .symbols
                    .values()
                    .filter(|s| {
                        s.definition.file_id == *path
                            && (s.kind == SymbolKind::Function || s.kind == SymbolKind::Method)
                            && s.definition.line_start > line_no
                    })
                    .min_by_key(|s| s.definition.line_start)
                    .map(|s| s.id.clone());
                route_edge(
                    &mut edges,
                    &mut seen,
                    path,
                    id,
                    method.to_uppercase().as_str(),
                    url,
                    target,
                );
            }
        }
    }
    edges
}

/// Flask: `@app.route('/users', methods=['GET'])` / `@app.get(...)`.
pub struct FlaskRouteSynthesizer;

impl LanguageSynthesizer for FlaskRouteSynthesizer {
    fn id(&self) -> &'static str {
        "flask-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        decorator_http_routes(
            ctx,
            &["from flask import", "import flask", "Flask("],
            "flask",
        )
    }
}

/// FastAPI: `@app.get('/users')` / `@router.post(...)`.
pub struct FastapiRouteSynthesizer;

impl LanguageSynthesizer for FastapiRouteSynthesizer {
    fn id(&self) -> &'static str {
        "fastapi-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        decorator_http_routes(
            ctx,
            &["from fastapi import", "import fastapi", "FastAPI("],
            "fastapi",
        )
    }
}

/// Play: `GET /users => controllers.Application.index` in `conf/routes` —
/// one route per line; the trailing identifier is the controller action.
pub struct PlayRouteSynthesizer;

impl LanguageSynthesizer for PlayRouteSynthesizer {
    fn id(&self) -> &'static str {
        "play-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r"^\s*(GET|POST|PUT|DELETE|PATCH)\s+(\S+)\s+(?:=>\s+)?([A-Za-z_][\w.]*)",
        )
        .expect("play route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _language, content) in ctx.files {
            if !path.replace('\\', "/").contains("conf/routes") {
                continue;
            }
            for line in content.lines() {
                let trimmed = line.trim_start();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let Some(pm) = re.captures(line) else {
                    continue;
                };
                let method = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                let handler = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                let target = route_handler(ctx, path, handler);
                route_edge(&mut edges, &mut seen, path, "play", method, url, target);
            }
        }
        edges
    }
}

/// Vapor: `app.get("users", handler)` (a trailing-closure handler is not a
/// readable name — the route stays unresolved then).
pub struct VaporRouteSynthesizer;

impl LanguageSynthesizer for VaporRouteSynthesizer {
    fn id(&self) -> &'static str {
        "vapor-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let call_re = regex::Regex::new(
            r#"\b(app|routes)\.(get|post|put|delete|patch)\s*\(\s*["']([^"']*)["']"#,
        )
        .expect("vapor call regex");
        let handler_re = regex::Regex::new(r",\s*([A-Za-z_]\w*)").expect("vapor handler regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "swift" {
                continue;
            }
            if !uses_framework(content, &["import Vapor", "app.routes", "routes.get"]) {
                continue;
            }
            for line in content.lines() {
                for pm in call_re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    // A named second argument (`app.get("x", handler)`); a
                    // trailing closure has no readable handler name, and the
                    // route node stays unresolved (never guessed).
                    let rest = &line[pm.get(0).map(|m| m.end()).unwrap_or(0)..];
                    let target = handler_re
                        .captures(rest)
                        .map(|h| h.get(1).map(|m| m.as_str()).unwrap_or(""))
                        .filter(|name| !name.is_empty())
                        .and_then(|name| route_handler(ctx, path, name));
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "vapor",
                        method.to_uppercase().as_str(),
                        url,
                        target,
                    );
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Batch 9: router family (cont'd) — fastify, koa-router, next.js api
// routes, sinatra, chi, echo, gin route registration. Same conventions as
// batch 8: virtual route-node source ids, name-resolved handlers, honest
// unresolved edges for anonymous handlers (INV-11: never guessed).
// ---------------------------------------------------------------------------

/// Fastify: `app.get('/users', handler)` plus the object form
/// `app.route({ method, url, handler })`. An object-form handler that is a
/// closure (`(req, res) => ...`) has no readable name and stays unresolved.
pub struct FastifyRouteSynthesizer;
