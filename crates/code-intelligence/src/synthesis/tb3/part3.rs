//! B3 synthesizer family, part 3 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

fn read_proxy_matcher(content: &str) -> ProxyMatcher {
    let Some(config_at) = content.find("export const config") else {
        return ProxyMatcher::All; // no config: runs on every route
    };
    let region = &content[config_at..(config_at + 600).min(content.len())];
    let Some(matcher_at) = region.find("matcher") else {
        return ProxyMatcher::All; // the key is absent: runs on every route
    };
    // The colon must follow the key directly; `matcher [...]` (a shorthand
    // in an object literal) reads nothing.
    let after = &region[matcher_at..];
    let Some(rest) = after.strip_prefix("matcher:") else {
        return ProxyMatcher::Invalid;
    };
    let rest = rest.trim_start();
    if matches!(
        rest.as_bytes().first(),
        Some(b'"') | Some(b'\'') | Some(b'`')
    ) {
        // A single string entry.
        let rest = &rest[1..];
        if rest.contains("${") {
            return ProxyMatcher::Invalid; // a hole in a string reads nothing
        }
        let end = rest
            .find(|c: char| ['"', '\'', '`'].contains(&c))
            .unwrap_or(rest.len());
        let s = rest[..end].trim();
        if s.is_empty() {
            ProxyMatcher::Invalid
        } else {
            ProxyMatcher::Entries(vec![s.to_string()])
        }
    } else if let Some(arr) = rest.strip_prefix('[') {
        // An array of string / `{ source: "…" }` entries, scanned
        // char-by-char (no `new RegExp` over untrusted text).
        let mut out: Vec<String> = Vec::new();
        let mut i = 0usize;
        let bytes = arr.as_bytes();
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' || b == b'\'' || b == b'`' {
                let quote = b;
                i += 1;
                let start = i;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == quote {
                        break;
                    }
                    i += 1;
                }
                let s = &arr[start..i.min(bytes.len())];
                if s.contains("${") {
                    return ProxyMatcher::Invalid; // a hole in a string
                }
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else if b == b'{' {
                // An object element: only `{ source: "…" }` is readable.
                let Some(seg) = read_brace_span(arr, i) else {
                    return ProxyMatcher::Invalid;
                };
                let src = seg.strip_prefix("source").and_then(|s| {
                    let s = s.trim_start();
                    let s = s.strip_prefix(':')?;
                    let s = s.trim_start();
                    let s = s.strip_prefix('"').or_else(|| s.strip_prefix('\''))?;
                    let end = s
                        .find(|c: char| ['"', '\''].contains(&c))
                        .unwrap_or(s.len());
                    Some(&s[..end])
                });
                let Some(src) = src else {
                    return ProxyMatcher::Invalid; // an unreadable element
                };
                if src.contains("${") {
                    return ProxyMatcher::Invalid;
                }
                if !src.trim().is_empty() {
                    out.push(src.trim().to_string());
                }
                i += seg.len();
            } else if b == b']' {
                break;
            } else if b != b',' && !(b as char).is_whitespace() {
                return ProxyMatcher::Invalid; // a stray character
            } else {
                i += 1;
            }
        }
        if out.is_empty() {
            ProxyMatcher::Invalid
        } else {
            ProxyMatcher::Entries(out)
        }
    } else {
        ProxyMatcher::Invalid
    }
}

/// The matching `)` for the `(` at `at` (brackets and strings respected).
fn find_closing_paren(s: &str, at: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut i = at;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' || c == b'`' {
            let q = c;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    break;
                }
                i += 1;
            }
        }
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// A group body: a `.*`/`.+` wildcard, a `(?!…)` exclusion, or a literal
/// option list `a|b` (word characters only) — else `None`.
fn read_proxy_group(s: &str, at: usize) -> Option<String> {
    if s[at..].starts_with(".*") || s[at..].starts_with(".+") {
        return Some(s[at..at + 2].to_string());
    }
    if s[at..].starts_with("(?!") {
        // An exclusion list; the tail must be a wildcard.
        let close = find_closing_paren(s, at)?;
        let inner = &s[at + 4..close];
        let tail = s[close + 1..].trim_start();
        if !(tail.starts_with(".*") || tail.starts_with(".+")) {
            return None;
        }
        normalize_exclusion(inner)
    } else {
        let close = find_closing_paren(s, at)?;
        let inner = &s[at + 1..close];
        if inner.is_empty() {
            return None;
        }
        let options: Vec<&str> = inner
            .split('|')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .collect();
        for o in &options {
            if !o
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
            {
                return None; // a non-word option is not a literal list
            }
        }
        Some(options.join("|"))
    }
}

/// A `(?!x.ts|y.js)` exclusion: extension patterns collapse to a file-suffix
/// pattern, plain names become an option list.
fn normalize_exclusion(inner: &str) -> Option<String> {
    const EXT_PREFIXES: &[&str] = &[r"[^?]*\.", r".*", r".+", r"[^]]*\]\."];
    let mut options: Vec<String> = Vec::new();
    let mut extension = false;
    for part in inner.split('|') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut handled = false;
        for prefix in EXT_PREFIXES {
            if let Some(name) = part.strip_prefix(prefix) {
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '-') {
                    extension = true;
                }
                handled = true;
                break;
            }
        }
        if !handled
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        {
            options.push(part.to_string());
        }
    }
    if extension {
        Some(".*\\.[^/]*$".to_string())
    } else if options.is_empty() {
        None
    } else {
        let escaped: Vec<String> = options.iter().map(|o| o.replace('.', r"\.")).collect();
        Some(format!("(?:{})", escaped.join("|")))
    }
}

/// A matcher entry in Next.js path-to-regexp semantics: anchored `^…/?$`;
/// `:param` / `:param(...)` / `:param(...)?`; bare groups. Unbounded (more
/// than 2 wildcards) and unreadable forms yield `None`.
fn compile_proxy_matcher(entry: &str) -> Option<String> {
    if !entry.starts_with('/') || entry.len() > 2048 {
        return None;
    }
    let mut out = String::new();
    let mut unbounded = 0usize;
    let chars: Vec<char> = entry.chars().collect();
    let s = entry.to_string();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == ':' {
            let mut name = String::new();
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                name.push(chars[j]);
                j += 1;
            }
            if name.is_empty() {
                return None;
            }
            // A quantifier directly after the name (a shorthand, no group
            // body): `:path*` spans any tail, `:path+` a non-empty one,
            // `:path?` an optional single segment (the slash stays
            // required — a documented approximation).
            match chars.get(j).copied() {
                Some('*') => {
                    unbounded += 1;
                    out.push_str(".*");
                    i = j + 1;
                    continue;
                }
                Some('+') => {
                    unbounded += 1;
                    out.push_str(".+");
                    i = j + 1;
                    continue;
                }
                Some('?') => {
                    out.push_str("(?:[^/]*)");
                    i = j + 1;
                    continue;
                }
                _ => {}
            }
            out.push_str("/[^/]+");
            if j < chars.len() && chars[j] == '(' {
                let body = read_proxy_group(&s, j)?;
                let blen = body.chars().count();
                let after = j + 1 + blen;
                let mod_c = chars.get(after).copied();
                if body.starts_with(".*") || body.starts_with(".+") {
                    // `:path*` -> repeatable; `:path?` -> optional.
                    out.push_str(match mod_c {
                        Some('*') => {
                            unbounded += 1;
                            "(?:/[^/]+)*"
                        }
                        Some('?') => "(?:/[^/]+)?",
                        Some('+') => {
                            unbounded += 1;
                            "(?:/[^/]+)+"
                        }
                        _ => "(?:/[^/]+)",
                    });
                } else if body.starts_with("(?!") {
                    // An exclusion on the wildcard: not modeled (a documented
                    // approximation); a trailing modifier is not allowed.
                    if mod_c.is_some() {
                        return None;
                    }
                } else {
                    // A literal group: one segment with these options.
                    if mod_c.is_some() {
                        return None;
                    }
                    out.push_str("/(?:");
                    out.push_str(&body.replace('.', r"\."));
                    out.push(')');
                }
                i = after;
                continue;
            }
            i = j;
            continue;
        }
        if c == '(' {
            let body = read_proxy_group(&s, i)?;
            let blen = body.chars().count();
            let after = i + 1 + blen;
            // A modifier after a bare group is not allowed.
            if after < chars.len() && matches!(chars[after], '*' | '+' | '?') {
                return None;
            }
            if body.starts_with(".*") || body.starts_with(".+") {
                unbounded += 1;
                out.push_str(body.as_str());
            } else if body.starts_with("(?!") {
                out.push_str("[^/]*"); // the exclusion is not modeled
            } else {
                out.push_str(&format!("(?:{})", body.replace('.', r"\.")));
            }
            i = after;
            continue;
        }
        if c == '*' {
            unbounded += 1;
            out.push_str(".*");
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    if unbounded > 2 {
        return None;
    }
    Some(format!("^{out}/?$"))
}

/// The routes a proxy matcher covers: the route itself, plus its prefix
/// without the last segment when that segment is optional (`:x?` / `[[x]]`).
fn proxy_addresses(route: &str) -> Vec<String> {
    let mut out = vec![route.to_string()];
    let trimmed = route.trim_end_matches('/');
    if let Some(slash) = trimmed.rfind('/') {
        let last = &trimmed[slash + 1..];
        if !last.is_empty() && (last.ends_with('?') || last.starts_with("[[")) {
            out.push(trimmed[..slash].to_string());
        }
    }
    out
}

/// A Next.js proxy and the routes it guards: a `middleware.ts` / `proxy.ts`
/// beside the `pages` / `app` tree, plus its `matcher` config (absent = all
/// routes). The proxy entry function is the unique same-named symbol of the
/// file (a tie links nothing; `middleware` wins over `proxy`); each covered
/// route symbol gets a `calls` edge.
pub struct NextProxySynthesizer;

impl LanguageSynthesizer for NextProxySynthesizer {
    fn id(&self) -> &'static str {
        "next-proxy"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let candidates: Vec<&(String, String, String)> = ctx
            .files
            .iter()
            .filter(|(_, l, _)| is_js_family(l))
            .filter(|(p, _, _)| {
                proxy_base(file_name(p)).is_some() && proxy_is_app_proxy(p, ctx.files)
            })
            .collect();
        if candidates.is_empty() {
            return edges;
        }
        // `middleware` wins over `proxy`.
        let Some(chosen) = candidates.iter().min_by_key(|p| {
            let p = *p;
            if proxy_base(file_name(&p.0)) == Some("middleware") {
                0
            } else {
                1
            }
        }) else {
            return edges;
        };
        let proxy_path = chosen.0.as_str();
        let proxy_content = chosen.2.as_str();
        // The entry: the unique same-named function/const of the proxy file.
        let base = proxy_base(file_name(proxy_path)).unwrap();
        let mut entry: Vec<String> = Vec::new();
        for (id, s) in ctx.symbols {
            if matches!(
                s.kind,
                SymbolKind::Function
                    | SymbolKind::Method
                    | SymbolKind::Constant
                    | SymbolKind::Variable
            ) && s.definition.file_id == proxy_path
                && s.name == base
            {
                entry.push(id.clone());
            }
        }
        entry.sort();
        if entry.len() != 1 {
            return edges; // no entry (or a tie) -> nothing
        }
        let entry = entry.into_iter().next().unwrap();
        match read_proxy_matcher(proxy_content) {
            ProxyMatcher::All => {
                // Runs on every internal route.
                for (id, s) in ctx.symbols.iter() {
                    let name = &s.name;
                    if !name.starts_with('/') || !is_internal_route(name) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: id.clone(),
                        target: Some(entry.clone()),
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::BridgeStatic,
                        resolved: true,
                    });
                }
            }
            ProxyMatcher::Entries(entries) => {
                let mut patterns: Vec<String> = Vec::new();
                for e in &entries {
                    if let Some(p) = compile_proxy_matcher(e) {
                        patterns.push(p);
                    }
                }
                if patterns.is_empty() {
                    return edges; // an unreadable matcher links nothing
                }
                for (id, s) in ctx.symbols.iter() {
                    let name = &s.name;
                    if !name.starts_with('/') || !is_internal_route(name) {
                        continue;
                    }
                    let addresses = proxy_addresses(name);
                    let covered = addresses.iter().any(|addr| {
                        patterns.iter().any(|p| {
                            regex::Regex::new(p)
                                .map(|re| re.is_match(addr))
                                .unwrap_or(false)
                        })
                    });
                    if covered {
                        edges.push(SynthesizedEdge {
                            source: id.clone(),
                            target: Some(entry.clone()),
                            kind: CodeEdgeKind::Calls,
                            level: SynthesisLevel::BridgeStatic,
                            resolved: true,
                        });
                    }
                }
            }
            ProxyMatcher::Invalid => {} // an unreadable matcher links nothing
        }
        edges
    }
}

// ============================================================================
// W-3.1 batch 6 — cross-language callback / queue / event-bus / func-field
// synthesis (TS `callback-synthesizer.ts` + `go-func-field` + `goframe`)
//
// Ports: celeryDispatch, springEvent, mediatrDispatch, sidekiqDispatch,
// erlangBehaviour, laravelEvent, goGrpcStubImpl, ginMiddlewareChain,
// goframeRoute, goFuncField. Where the upstream reads resolver edges
// (`implements`, `instantiates`, `references`, import mappings), the port
// uses the equivalent static facts available here: `-behaviour` directives,
// `-export` lists, on-site `type{` literals, in-function declarations, and
// repo-unique-name resolution.
// ============================================================================

const MAX_PER_FILE: usize = 80;
/// mediatr: register a handler symbol under its argument type (id-deduped).
fn mediatr_add_handler<'a>(
    map: &mut std::collections::BTreeMap<String, Vec<&'a Symbol>>,
    typ: &str,
    h: &'a Symbol,
) {
    let v = map.entry(typ.to_string()).or_default();
    if !v.iter().any(|x| x.id == h.id) {
        v.push(h);
    }
}

fn is_celery_task(ctx: &SynthesisContext<'_>, s: &Symbol) -> bool {
    let re = regex::Regex::new(r"@\s*(?:[A-Za-z_][\w.]*\.)?(?:shared_task|task)\b")
        .expect("celery task decorator regex");
    let Some(content) = file_content(ctx.files, &s.definition.file_id) else {
        return false;
    };
    let lines: Vec<&str> = content.split('\n').collect();
    let def = s.definition.line_start as usize;
    if def == 0 || def > lines.len() {
        return false;
    }
    // The `def` line is 1-based; walk the lines ABOVE it (0-based `def - 2`),
    // stopping at the previous declaration so a non-task def can never inherit
    // the prior def's decorator.
    let decl_re = regex::Regex::new(r"^(?:async\s+def|def|class)\b").expect("celery decl regex");
    let stop = (def - 1).saturating_sub(12);
    let mut i = def.saturating_sub(2);
    while i >= stop {
        let Some(l) = lines.get(i) else {
            break;
        };
        let t = l.trim();
        if decl_re.is_match(t) {
            break;
        }
        if re.is_match(t) {
            return true;
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    false
}

pub struct CeleryDispatchSynthesizer;

impl LanguageSynthesizer for CeleryDispatchSynthesizer {
    fn id(&self) -> &'static str {
        "celeryDispatchEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".py")) {
            return vec![];
        }
        let dispatch_re = regex::Regex::new(r"\b([A-Za-z_]\w*)\s*\.\s*(?:delay|apply_async)\s*\(")
            .expect("celery dispatch regex");
        let tasks: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.language == "python" && s.kind == SymbolKind::Function)
            .filter(|s| is_celery_task(ctx, s))
            .collect();
        if tasks.is_empty() {
            return vec![];
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".py")
                || !(content.contains(".delay(") || content.contains(".apply_async("))
            {
                continue;
            }
            let safe = strip_comments(content, "python");
            let mut added = 0usize;
            for m in dispatch_re.captures_iter(&safe) {
                let name = &m[1];
                let cands: Vec<&Symbol> =
                    tasks.iter().filter(|t| t.name == name).copied().collect();
                let target = if cands.len() == 1 {
                    Some(cands[0].id.clone())
                } else if cands.is_empty() {
                    None
                } else {
                    cands
                        .iter()
                        .find(|t| t.definition.file_id == *path)
                        .map(|t| t.id.clone())
                };
                let Some(target) = target else {
                    continue;
                };
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                if disp.id == target {
                    continue;
                }
                let key = (disp.id.clone(), target.clone());
                if !seen.insert(key) {
                    continue;
                }
                if added >= MAX_PER_FILE {
                    continue;
                }
                added += 1;
                edges.push(SynthesizedEdge {
                    source: disp.id.clone(),
                    target: Some(target),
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
// spring: `publishEvent(new T(…))` → the `@EventListener` / `onApplicationEvent`
// method whose first parameter is `T`.
// ---------------------------------------------------------------------------

fn spring_first_param_type(sig: &str) -> Option<String> {
    let inner = sig.strip_prefix('(')?.trim();
    let inner = inner.strip_suffix(')')?;
    let first = inner.split(',').next()?.trim();
    let toks: Vec<&str> = first
        .split_whitespace()
        .filter(|t| !t.starts_with('@'))
        .filter(|t| *t != "final")
        .collect();
    let typ = toks.first()?;
    let typ = typ.split('<').next().unwrap_or(typ).trim();
    let re = regex::Regex::new(r"\[\d*\]?$").expect("spring array suffix regex");
    Some(re.replace(typ, "").to_string())
}

pub struct SpringEventSynthesizer;

impl LanguageSynthesizer for SpringEventSynthesizer {
    fn id(&self) -> &'static str {
        "springEventEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".java")) {
            return vec![];
        }
        let anno_type_re = regex::Regex::new(
            r"@(?:EventListener|TransactionalEventListener)\s*\(\s*([A-Z][A-Za-z0-9_]*)\.class",
        )
        .expect("spring annotation type regex");
        let publish_re = regex::Regex::new(r"\.publishEvent\s*\(\s*new\s+([A-Z][A-Za-z0-9_]*)")
            .expect("spring publish regex");
        // listeners: event type → handler methods
        let mut listeners: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".java")
                || !(content.contains("@EventListener")
                    || content.contains("@TransactionalEventListener")
                    || content.contains("ApplicationListener<"))
            {
                continue;
            }
            let lines: Vec<&str> = content.split('\n').collect();
            for s in ctx.symbols.values() {
                if s.kind != SymbolKind::Method || s.definition.file_id != *path {
                    continue;
                }
                // The annotation block is scanned downward from the symbol's
                // startLine (a Java method node includes its leading `@` lines).
                let mut anno = String::new();
                let mut i = s.definition.line_start as usize;
                let top = s.definition.line_start as usize + 8;
                while i < top && i <= lines.len() {
                    let t = lines.get(i - 1).map(|l| l.trim_start()).unwrap_or("");
                    if t.starts_with('@') {
                        anno.push_str(lines[i - 1]);
                        anno.push(' ');
                        i += 1;
                    } else {
                        break;
                    }
                }
                let is_anno =
                    anno.contains("@EventListener") || anno.contains("@TransactionalEventListener");
                if !is_anno && s.name != "onApplicationEvent" {
                    continue;
                }
                let typ = s
                    .signature
                    .as_deref()
                    .and_then(spring_first_param_type)
                    .filter(|t| !t.is_empty())
                    .or_else(|| anno_type_re.captures(&anno).map(|m| m[1].to_string()));
                if let Some(t) = typ {
                    listeners.entry(t).or_default().push(s);
                }
            }
        }
        if listeners.is_empty() {
            return vec![];
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".java") || !content.contains(".publishEvent(") {
                continue;
            }
            let safe = strip_comments(content, "java");
            let mut added = 0usize;
            for m in publish_re.captures_iter(&safe) {
                let Some(targets) = listeners.get(&m[1]) else {
                    continue;
                };
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                if added >= MAX_PER_FILE {
                    continue;
                }
                for t in targets {
                    if disp.id == t.id {
                        continue;
                    }
                    let key = (disp.id.as_str(), t.id.as_str());
                    if !seen.insert(key) {
                        continue;
                    }
                    added += 1;
                    edges.push(SynthesizedEdge {
                        source: disp.id.clone(),
                        target: Some(t.id.clone()),
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::EventSynthesized,
                        resolved: true,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// mediatr: `_mediator.Send(new T(…))` / `Publish` → the handler class for `T`
// (a base-clause `IRequestHandler<T, …>` or `Handle(T …)`).
// ---------------------------------------------------------------------------

fn mediatr_base_list_types(lines: &[&str], start: usize) -> Vec<String> {
    let mut head = String::new();
    for i in 0..16 {
        match lines.get(start - 1 + i) {
            Some(l) => {
                head.push_str(l);
                head.push(' ');
            }
            None => break,
        }
    }
    let mut s = String::new();
    let mut depth = 0usize;
    for ch in head.chars() {
        if ch == '(' {
            depth += 1;
        }
        if depth > 0 {
            if ch == ')' {
                depth -= 1;
            }
            continue;
        }
        if ch == ')' {
            depth = 0;
        }
        s.push(ch);
    }
    let mut out = Vec::new();
    if let Some(idx) = s.find(':') {
        let after = &s[idx + 1..];
        let re = regex::Regex::new(r"([A-Z][A-Za-z0-9_]*)\s*(?:<[^>]*>)?")
            .expect("mediatr base list regex");
        for m in re.captures_iter(after) {
            out.push(m[1].to_string());
        }
    }
    out
}

fn mediatr_handled_type(lines: &[&str], start: usize) -> Option<String> {
    let re =
        regex::Regex::new(r"\bHandle\s*\(\s*(?:\[[^\]]*\]\s*)?(?:[A-Za-z_]\w*\.)*([A-Za-z_]\w*)")
            .expect("mediatr handle first param regex");
    let mut head = String::new();
    for i in 0..3 {
        match lines.get(start - 1 + i) {
            Some(l) => head.push_str(l),
            None => break,
        }
        head.push(' ');
    }
    re.captures(&head).map(|m| m[1].to_string())
}

fn mediatr_resolve_arg_type(
    arg: &str,
    lines: &[&str],
    start: usize,
    line: usize,
) -> Option<String> {
    if let Some(t) = arg.strip_prefix("new ") {
        let t = t.trim();
        return if t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            Some(t.to_string())
        } else {
            None
        };
    }
    let mapped_re =
        regex::Regex::new(r"\bmap<\s*([A-Za-z_]\w*)\s*>\s*\(|\badapt<\s*([A-Za-z_]\w*)\s*>\s*\(")
            .expect("mediatr mapped regex");
    let escaped = regex::escape(arg);
    let assign_re = regex::Regex::new(&format!(r"(?:^|[\s;]){escaped}(\s*)=\s*new\s+([A-Z]\w*)\b"))
        .expect("mediatr assign regex");
    let decl_re = regex::Regex::new(&format!(r"(?:^|[\s;]){escaped}\s+[A-Z][A-Za-z0-9_]*"))
        .expect("mediatr decl regex");
    let mut assigned: Option<String> = None;
    let mut decl: Option<String> = None;
    let end = line.min(lines.len());
    for l in &lines[(start - 1).min(end)..end] {
        if assigned.is_some() {
            break;
        }
        if l.trim_start().starts_with("case ") {
            continue;
        }
        if let Some(m) = assign_re.captures(l) {
            assigned = Some(m[2].to_string());
            break;
        }
        if decl.is_none() {
            let m = mapped_re.captures(l);
            if l.split_whitespace().any(|w| w == arg) {
                if let Some(m) = m {
                    let t: &str = if m.get(1).map(|g| !g.as_str().is_empty()).unwrap_or(false) {
                        &m[1]
                    } else {
                        &m[2]
                    };
                    return Some(t.to_string());
                }
            }
            if let Some(m) = decl_re.captures(l) {
                // the type token after the name
                let after = &l[m.get(0).unwrap().end() - 1..];
                let t = after
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(|c: char| c.is_ascii_digit() || c == '[' || c == ']');
                if let Some(f) = t.chars().next() {
                    if f.is_ascii_uppercase() {
                        decl = Some(t.to_string());
                    }
                }
            }
        }
    }
    assigned.or(decl)
}

fn mediatr_shared_folders(s: &Symbol, files: &[(String, String, String)]) -> usize {
    let Some(path) = file_content(files, &s.definition.file_id) else {
        return 0;
    };
    let norm = path.replace('\\', "/");
    let parts: Vec<String> = norm
        .split('/')
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();
    let mut shared = 0usize;
    let mut i = 0usize;
    while i + 2 <= parts.len() {
        shared += 1;
        i += 1;
    }
    shared
}

fn mediatr_reachable<'a>(
    targets: &[&'a Symbol],
    verb: &str,
    files: &[(String, String, String)],
) -> Vec<&'a Symbol> {
    if targets.len() < 2 {
        return targets.to_vec();
    }
    let shared: Vec<usize> = targets
        .iter()
        .map(|t| mediatr_shared_folders(t, files))
        .collect();
    let best = shared.iter().max().copied().unwrap_or(0);
    if verb == "Send" {
        targets
            .iter()
            .enumerate()
            .filter(|(i, _)| shared[*i] == best)
            .map(|(_, t)| *t)
            .collect()
    } else {
        if best > 0 {
            targets
                .iter()
                .enumerate()
                .filter(|(i, _)| shared[*i] > 0)
                .map(|(_, t)| *t)
                .collect()
        } else {
            targets.to_vec()
        }
    }
}

pub struct MediatrDispatchSynthesizer;

impl LanguageSynthesizer for MediatrDispatchSynthesizer {
    fn id(&self) -> &'static str {
        "mediatrDispatchEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".cs")) {
            return vec![];
        }
        let dispatch_re = regex::Regex::new(
            r"([A-Za-z_][\w.]*)\s*\.\s*(Send|Publish)\s*\(\s*(new\s+[A-Z]\w*|[A-Za-z_]\w*)",
        )
        .expect("mediatr dispatch regex");
        let receiver_re = regex::Regex::new(r"(?i)(?:mediator|sender|publisher)")
            .expect("mediatr receiver regex");
        let handler_base_re =
            regex::Regex::new(r"(?:IRequestHandler|INotificationHandler)\s*<\s*([A-Za-z_]\w*)")
                .expect("mediatr handler base regex");
        let mut handlers: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".cs") || !content.contains("Handle(") {
                continue;
            }
            let lines: Vec<&str> = content.split('\n').collect();
            for cls in ctx.symbols.values() {
                if cls.kind != SymbolKind::Class || cls.definition.file_id != *path {
                    continue;
                }
                let handles: Vec<&Symbol> = ctx
                    .symbols
                    .values()
                    .filter(|s| {
                        s.kind == SymbolKind::Method
                            && s.name == "Handle"
                            && s.definition.file_id == *path
                            && s.definition.line_start >= cls.definition.line_start
                            && s.definition.line_start <= cls.definition.line_end
                    })
                    .collect();
                if handles.is_empty() {
                    continue;
                }
                // lookahead: up to 4 lines from the class start, to the first `{`
                let mut decl = String::new();
                for i in 0..4 {
                    match lines.get(cls.definition.line_start as usize - 1 + i) {
                        Some(l) => {
                            decl.push_str(l);
                            if l.contains('{') {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                if let Some(m) = handler_base_re.captures(&decl) {
                    mediatr_add_handler(&mut handlers, &m[1], handles[0]);
                }
                let base = mediatr_base_list_types(&lines, cls.definition.line_start as usize);
                for h in &handles {
                    if let Some(t) = mediatr_handled_type(&lines, h.definition.line_start as usize)
                    {
                        if base.contains(&t) {
                            mediatr_add_handler(&mut handlers, &t, h);
                        }
                    }
                }
            }
        }
        if handlers.is_empty() {
            return vec![];
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".cs")
                || !(content.contains(".Send(") || content.contains(".Publish("))
            {
                continue;
            }
            let lines: Vec<&str> = content.split('\n').collect();
            let safe = strip_comments(content, "csharp");
            let mut added = 0usize;
            for m in dispatch_re.captures_iter(&safe) {
                if !receiver_re.is_match(&m[1]) {
                    continue;
                }
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                let Some(typ) = mediatr_resolve_arg_type(
                    &m[3],
                    &lines,
                    disp.definition.line_start as usize,
                    line,
                ) else {
                    continue;
                };
                let Some(set) = handlers.get(&typ) else {
                    continue;
                };
                if added >= MAX_PER_FILE {
                    continue;
                }
                let targets: Vec<&Symbol> = set.to_vec();
                let reach = mediatr_reachable(&targets, &m[2], ctx.files);
                for t in reach {
                    if disp.id == t.id {
                        continue;
                    }
                    let key = (disp.id.as_str(), t.id.as_str());
                    if !seen.insert(key) {
                        continue;
                    }
                    added += 1;
                    edges.push(SynthesizedEdge {
                        source: disp.id.clone(),
                        target: Some(t.id.clone()),
                        kind: CodeEdgeKind::Calls,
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
// sidekiq: `X.perform_async/in/at` → the `perform` method of the Sidekiq
// worker class `X` names.
// ---------------------------------------------------------------------------

pub struct SidekiqDispatchSynthesizer;

impl LanguageSynthesizer for SidekiqDispatchSynthesizer {
    fn id(&self) -> &'static str {
        "sidekiqDispatchEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".rb")) {
            return vec![];
        }
        let dispatch_re = regex::Regex::new(
            r"([A-Z][A-Za-z0-9_]*(?:::[A-Z][A-Za-z0-9_]*)*)\s*\.\s*perform_(?:async|in|at)\b",
        )
        .expect("sidekiq dispatch regex");
        let worker_re = regex::Regex::new(r"\binclude\s+Sidekiq::(?:Job|Worker)\b")
            .expect("sidekiq worker regex");
        let classes: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.language == "ruby" && s.kind == SymbolKind::Class)
            .collect();
        // class id → its `perform` method (the Sidekiq worker gate)
        let mut perform_of: std::collections::HashMap<&str, Option<&Symbol>> =
            std::collections::HashMap::new();
        for cls in &classes {
            let Some(content) = file_content(ctx.files, &cls.definition.file_id) else {
                continue;
            };
            let lines: Vec<&str> = content.split('\n').collect();
            let mut body = String::new();
            for i in cls.definition.line_start as usize..=cls.definition.line_end as usize {
                if i <= lines.len() {
                    body.push_str(lines[i - 1]);
                    body.push('\n');
                }
            }
            if !worker_re.is_match(&body) {
                continue;
            }
            let perform = ctx.symbols.values().find(|s| {
                s.kind == SymbolKind::Method
                    && s.name == "perform"
                    && s.definition.file_id == cls.definition.file_id
                    && s.definition.line_start >= cls.definition.line_start
                    && s.definition.line_start <= cls.definition.line_end
            });
            perform_of.insert(cls.id.as_str(), perform);
        }
        if perform_of.values().all(Option::is_none) {
            return vec![];
        }
        let resolve = |ref_name: &str| -> Option<&Symbol> {
            let found = if ref_name.contains("::") {
                classes
                    .iter()
                    .find(|c| c.qualified_name == ref_name)
                    .copied()
            } else {
                let seg = ref_name.rsplit("::").next().unwrap_or(ref_name);
                let workers: Vec<&Symbol> =
                    classes.iter().filter(|c| c.name == seg).copied().collect();
                if workers.len() == 1 {
                    Some(workers[0])
                } else {
                    None
                }
            };
            found.and_then(|c| perform_of.get(c.id.as_str()).copied().flatten())
        };
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".rb") || !dispatch_re.is_match(&strip_comments(content, "ruby")) {
                continue;
            }
            let safe = strip_comments(content, "ruby");
            let mut added = 0usize;
            for m in dispatch_re.captures_iter(&safe) {
                let Some(target) = resolve(&m[1]) else {
                    continue;
                };
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                if disp.id == target.id {
                    continue;
                }
                let key = (disp.id.as_str(), target.id.as_str());
                if !seen.insert(key) {
                    continue;
                }
                if added >= MAX_PER_FILE {
                    continue;
                }
                added += 1;
                edges.push(SynthesizedEdge {
                    source: disp.id.clone(),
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
// erlang behaviour: `Mod:fn/Arity` at a `-callback` site → the modules that
// `-behaviour` the declaring behaviour and export `fn/Arity`.
// ---------------------------------------------------------------------------

pub struct ErlangBehaviourSynthesizer;
