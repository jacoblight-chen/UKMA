//! Shared helpers of the B3 synthesizer family (OP-D4): the free functions
//! and caps that more than one `part*` module calls. Visibility is `pub(super)`
//! so they stay private to `tb3`.

use super::*;

/// Extract a quoted literal attribute value (`href="..."` / `to="..."` /
/// `:to="..."`) from a line beginning (after the tag name) at `pos`.
/// Returns `None` for a computed value (identifier / template hole).
pub(super) fn quoted_attr(rest: &str) -> Option<&str> {
    let rest = rest.trim_start();
    let bytes = rest.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    match bytes[0] {
        b'"' | b'\'' | b'`' => {
            let quote = bytes[0];
            if let Some(end) = rest[1..].find(quote as char) {
                Some(&rest[1..1 + end])
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A navigation destination is an internal app route only when it is a
/// literal path that does not name an external scheme.
pub(super) fn is_internal_route(path: &str) -> bool {
    let p = path.trim();
    if p.is_empty() {
        return false;
    }
    let lower = p.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
        || lower.starts_with("data:")
        || p.starts_with("//")
    {
        return false;
    }
    // An internal route is a path (starts with `/`) or a file-based route
    // segment (e.g. `@/pages/x`); a bare query/fragment is not a destination.
    p.starts_with('/') || p.starts_with("@/")
}

/// Does the file import / reference the given framework (import-based gate)?
pub(super) fn uses_framework(content: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| content.contains(m))
}

/// JS-family language gate (per-pass gate).
pub(super) fn is_js_family(language: &str) -> bool {
    matches!(
        language,
        "javascript" | "typescript" | "jsx" | "tsx" | "mjs" | "cjs"
    )
}

/// A Vue SFC participates in the vue store/template passes.
pub(super) fn is_vue_file(path: &str) -> bool {
    path.to_lowercase().ends_with(".vue")
}

/// Minified / generated bundle skip: an average line length above 200 is a
/// minified tell (pervasive `h[x](...)` + single-letter literals are a
/// false-positive minefield).
pub(super) fn is_minified(content: &str) -> bool {
    let newlines = content.lines().count().max(1);
    content.len() / newlines > 200
}

/// The plain identifier immediately before position `pos` (None if absent or
/// digit-headed).
pub(super) fn ident_before(line: &str, pos: usize) -> Option<&str> {
    let head = &line[..pos];
    let start = head
        .rfind(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|i| i + 1)
        .unwrap_or(0);
    let id = &head[start..];
    (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit())).then_some(id)
}

/// The plain identifier immediately after `rest` (skipping whitespace); None
/// when the next token is not a plain identifier (a computed value is never
/// read).
pub(super) fn ident_after(rest: &str) -> Option<&str> {
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let id = &rest[..end];
    (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit())).then_some(id)
}

/// All zero-based indices of `needle` in `line`.
pub(super) fn find_all_indices(line: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(rel) = line[start..].find(needle) {
        out.push(start + rel);
        start += rel + needle.len();
    }
    out
}

/// Resolve a name with a deterministic kind preference. Candidate tiers are
/// tried in order; the first tier with candidates decides: exactly one
/// candidate resolves; a tie within the deciding tier links nothing; an empty
/// tier falls through. No candidate at all yields `Some((None, false))`
/// (the call is real but the destination is not in the map -> unresolved).
pub(super) fn resolve_by_kind(
    ctx: &SynthesisContext<'_>,
    name: &str,
    tiers: &[&[SymbolKind]],
) -> Option<(Option<String>, bool)> {
    let all: Vec<&crate::Symbol> = ctx.symbols.values().filter(|s| s.name == name).collect();
    for tier in tiers {
        let in_tier: Vec<&crate::Symbol> = all
            .iter()
            .copied()
            .filter(|s| tier.contains(&s.kind))
            .collect();
        if !in_tier.is_empty() {
            if in_tier.len() > 1 {
                return None; // a tie links nothing
            }
            return Some((Some(in_tier[0].id.clone()), true));
        }
    }
    Some((None, false))
}

/// Words shaped like a name that bind nothing a value could hand on.
pub(super) const NOT_A_BINDING: &[&str] = &[
    "true",
    "false",
    "null",
    "undefined",
    "this",
    "super",
    "NaN",
    "Infinity",
];

// ---------------------------------------------------------------------------
// Closure-collection dispatch (upstream `closureCollEdges`): a dispatcher
// iterates a closure-collection property invoking each element
// (`field.forEach { $0( `); a registrar appends a closure to the same-named
// property (`field.append(closure)`). Paired globally by field name, the
// element-invocation is the dispatcher gate, and a field with more than
// CC_FANOUT_CAP dispatchers/registrars is too generic to pair confidently.
// The appended argument must be a plain identifier (computed -> no edge).
// ---------------------------------------------------------------------------

/// A field name with more than this many dispatchers/registrars is too
/// generic to pair confidently (upstream `CC_FANOUT_CAP`).
pub(super) const CC_FANOUT_CAP: usize = 8;

pub(super) const REGISTRY_MIN_ENTRIES: usize = 2;
pub(super) const REGISTRY_FANOUT_CAP: usize = 40;
/// The class entry methods a registry dispatch may land on (upstream
/// `REGISTRY_CLASS_ENTRY`).
pub(super) const REGISTRY_CLASS_ENTRY: &[&str] = &[
    "execute", "run", "handle", "perform", "process", "call", "apply", "dispatch",
];

/// A registry dispatch site: `(ref, chained)`.
pub(super) struct RegistryDispatch {
    pub(super) ref_name: String,
    pub(super) chained: Option<String>,
}

/// Collect dispatch sites: `(new )?ref[ident](` / `ref[ident].method`.
pub(super) fn collect_registry_dispatches(content: &str) -> Vec<RegistryDispatch> {
    let mut sites = Vec::new();
    for line in content.lines() {
        for pos in find_all_indices(line, "]") {
            let after = &line[pos + 1..];
            let chained = if let Some(rest) = after.strip_prefix('.') {
                ident_after(rest).map(|m| m.to_string())
            } else if after.starts_with('(') {
                None
            } else {
                continue; // neither a call nor a chained method
            };
            // The bracketed key must be a plain identifier (a quoted key is a
            // static access, not a dispatch).
            let before = &line[..pos];
            let Some(bracket) = before.rfind('[') else {
                continue;
            };
            let key = before[bracket + 1..pos].trim();
            if key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let Some(ref_name) = ident_before(before, bracket) else {
                continue;
            };
            // Normalize a leading `this.`.
            let ref_name = ref_name.strip_prefix("this.").unwrap_or(ref_name);
            if ref_name.is_empty() {
                continue;
            }
            sites.push(RegistryDispatch {
                ref_name: ref_name.to_string(),
                chained,
            });
        }
    }
    sites
}

/// A registry literal: `(ref, entries)` ??the depth-0 `key: Identifier`
/// entries of the brace-balanced body assigned to `ref`.
pub(super) fn collect_registry_literals(content: &str) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        // `<ref> = {` (optionally `const`/`let`/`var` / `this.`).
        for pos in find_all_indices(line, " = {") {
            let Some(ref_name) = ident_before(line, pos) else {
                continue;
            };
            let ref_name = ref_name.strip_prefix("this.").unwrap_or(ref_name);
            if ref_name.is_empty() {
                continue;
            }
            // Brace-balance the body across following lines.
            // Brace-balance the body across the current line and the
            // following lines.
            let mut depth = 1i32;
            let mut body: Vec<String> = Vec::new();
            for c in line[pos + " = {".len()..].chars() {
                match c {
                    '{' | '(' | '[' => depth += 1,
                    '}' | ')' | ']' => depth -= 1,
                    _ => {}
                }
            }
            if depth > 0 {
                body.push(line[pos + " = {".len()..].to_string());
                for l in &lines[idx + 1..] {
                    for c in l.chars() {
                        match c {
                            '{' | '(' | '[' => depth += 1,
                            '}' | ')' | ']' => depth -= 1,
                            _ => {}
                        }
                    }
                    if depth <= 0 {
                        break;
                    }
                    body.push(l.to_string());
                }
            }
            if depth != 0 {
                continue; // unbalanced (the literal does not close)
            }
            // Depth-0 `key: Identifier` entries only (a data value, a call,
            // an arrow, or a nested object fails to match).
            let mut entries: Vec<String> = Vec::new();
            let joined = body.join("\n");
            let segs: Vec<String> = joined
                .split(',')
                .filter(|s| !s.trim_start().starts_with('{') && !s.trim_start().starts_with('('))
                .map(|s| s.trim().to_string())
                .collect();
            for seg in segs {
                // A top-level `key: Value` where Value is a plain identifier
                // (not nested-deep: no inner newlines/brackets in the value).
                let Some(colon) = seg.find(':') else {
                    continue;
                };
                let value = seg[colon + 1..].trim();
                if value.is_empty()
                    || value.contains('\n')
                    || value.contains('{')
                    || value.contains('(')
                    || value.contains(')')
                    || value.contains('[')
                    || value.len() < 3
                    || value.starts_with(|c: char| c.is_ascii_digit())
                {
                    continue;
                }
                if value.chars().all(|c| c.is_alphanumeric() || c == '_')
                    && !NOT_A_BINDING.contains(&value)
                {
                    entries.push(value.to_string());
                }
            }
            entries.dedup();
            if entries.len() >= REGISTRY_MIN_ENTRIES {
                out.push((ref_name.to_string(), entries));
            }
        }
    }
    out
}

/// The file name of a path (no directory part).
pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A bare identifier (a binding name), nothing more.
pub(super) fn is_plain_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !s.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// The proxy role of a file name: `middleware` / `proxy`, else nothing.
pub(super) fn proxy_base(name: &str) -> Option<&'static str> {
    for ext in ["tsx", "ts", "jsx", "js", "mjs", "cjs"] {
        if let Some(stem) = name.strip_suffix(&format!(".{ext}")) {
            return match stem {
                "proxy" => Some("proxy"),
                "middleware" => Some("middleware"),
                _ => None,
            };
        }
    }
    None
}

/// The proxy sits beside the app's `pages` / `app` tree (directly, or under
/// `src/`); elsewhere it is an ordinary module.
pub(super) fn proxy_is_app_proxy(proxy_path: &str, files: &[(String, String, String)]) -> bool {
    // The immediate parent directory's name ("app" for "src/app/x.ts");
    // the root proxy has none.
    let proxy_dir = proxy_path
        .rsplit_once('/')
        .map(|(d, _)| d.split('/').next_back().unwrap_or(""))
        .unwrap_or("");
    for (p, _, _) in files {
        for (marker, lead) in [("/pages/", "pages/"), ("/app/", "app/")] {
            let prefix = if let Some(idx) = p.find(marker) {
                Some(&p[..idx])
            } else if p.starts_with(lead) {
                Some("")
            } else {
                None
            };
            if let Some(prefix) = prefix {
                if prefix == proxy_dir
                    || prefix == format!("{proxy_dir}/src")
                    || (prefix.is_empty() && (proxy_dir.is_empty() || proxy_dir == "src"))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// `export const config = { matcher: … }` in the proxy file: the matcher
/// entries, or `all` when the config (or the matcher key) is absent.
/// Unreadable forms — a shorthand without a value (`{ matcher }`), a string
/// or array element with a hole, an unresolvable `{ source }` — link nothing.
pub(super) enum ProxyMatcher {
    All,
    Entries(Vec<String>),
    Invalid,
}

/// The balanced-brace span starting at `{` (strings respected).
pub(super) fn read_brace_span(s: &str, at: usize) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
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
        if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&s[at..=i]);
            }
        }
        i += 1;
    }
    None
}

pub(super) const LARAVEL_PER_FILE: usize = 200;
pub(super) const ERLANG_FANOUT_CAP: usize = 24;
pub(super) const GIN_TOTAL_CAP: usize = 40;
pub(super) const GO_GRPC_CAP: usize = 40;
pub(super) const GOFRAME_CAP: usize = 2000;
pub(super) const GO_FUNC_FIELD_CAP: usize = 40;

/// Filenames that look tool-generated (port of `generated-detection.ts`).
pub(super) fn is_generated_file(path: &str) -> bool {
    const P: &[&str] = &[
        r"\.pb\.go$",
        r"\.pulsar\.go$",
        r"_grpc\.pb\.go$",
        r"_mock\.go$",
        r"_mocks\.go$",
        r"^mock_[^/]+\.go$",
        r"\.generated\.[jt]sx?$",
        r"\.gen\.[jt]sx?$",
        r"\.pb\.[jt]s$",
        r"_pb\.[jt]s$",
        r"_grpc_pb\.[jt]s$",
        r"[.-]min\.m?js$",
        r"_pb2(_grpc)?\.py$",
        r"_pb2\.pyi$",
        r"\.pb\.(cc|h)$",
        r"\.g\.cs$",
        r"Grpc\.cs$",
        r"OuterClass\.java$",
        r"Grpc\.java$",
        r"\.pb\.swift$",
        r"\.g\.dart$",
        r"\.freezed\.dart$",
        r"\.pb\.dart$",
        r"\.pbgrpc\.dart$",
        r"\.chopper\.dart$",
        r"\.generated\.rs$",
    ];
    P.iter().any(|p| {
        regex::Regex::new(p)
            .map(|re| re.is_match(path))
            .unwrap_or(false)
    })
}

/// goframe: pick one handler method for a route (controller / addon tiebreak).
pub(super) fn goframe_select_handler<'a>(
    cands: &[&'a Symbol],
    file_of: &std::collections::HashMap<&str, &str>,
    controller_re: &regex::Regex,
    addon_re: &regex::Regex,
    route_file: &str,
) -> Option<&'a Symbol> {
    if cands.len() == 1 {
        return Some(cands[0]);
    }
    let ctrl: Vec<&'a Symbol> = cands
        .iter()
        .filter(|s| {
            file_of
                .get(s.id.as_str())
                .is_some_and(|p| controller_re.is_match(p))
        })
        .copied()
        .collect();
    if ctrl.len() == 1 {
        return Some(ctrl[0]);
    }
    let route_addon: Option<String> = addon_re.captures(route_file).map(|m| m[1].to_string());
    let same: Vec<&'a Symbol> = cands
        .iter()
        .filter(|s| {
            file_of
                .get(s.id.as_str())
                .and_then(|p| addon_re.captures(p).map(|m| m[1].to_string()))
                == route_addon
        })
        .copied()
        .collect();
    if same.len() == 1 {
        Some(same[0])
    } else {
        None
    }
}

pub(super) fn at_line_start(out: &[u8], i: usize) -> bool {
    i == 0 || out.get(i.saturating_sub(1)) == Some(&b'\n')
}

pub(super) fn line_starts_with(out: &[u8], i: usize, prefix: &[u8]) -> bool {
    if !at_line_start(out, i) {
        return false;
    }
    prefix
        .iter()
        .enumerate()
        .all(|(k, b)| out.get(i + k) == Some(b))
}

pub(super) fn blank_range(out: &mut [u8], start: usize, end: usize) {
    let end = end.min(out.len());
    if start < end {
        for b in &mut out[start..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
}

pub(super) fn blank_to_eol(out: &mut [u8], i: &mut usize) {
    let n = out.len();
    while *i < n && out[*i] != b'\n' {
        out[*i] = b' ';
        *i += 1;
    }
}

pub(super) fn skip_string(out: &mut [u8], i: &mut usize, quote: u8, multi_line: bool) {
    let n = out.len();
    *i += 1;
    while *i < n {
        let c = out[*i];
        if c == b'\\' {
            *i += 2;
            continue;
        }
        if c == quote {
            *i += 1;
            return;
        }
        if !multi_line && c == b'\n' {
            return;
        }
        *i += 1;
    }
}

/// Offset-preserving comment/string blanking (port of `stripCommentsForRegex`):
/// blanked spans become spaces (newlines kept) so regex matches map back onto
/// the original source.
pub(super) fn strip_comments(content: &str, lang: &str) -> String {
    let mut out: Vec<u8> = content.as_bytes().to_vec();
    let n = out.len();
    let mut i = 0usize;
    match lang {
        "python" => {
            while i < n {
                let c = out[i];
                if (c == b'"' || c == b'\'')
                    && out.get(i + 1) == Some(&c)
                    && out.get(i + 2) == Some(&c)
                {
                    i += 3;
                    while i < n {
                        if out[i] == c && out.get(i + 1) == Some(&c) && out.get(i + 2) == Some(&c) {
                            i += 3;
                            break;
                        }
                        if out[i] != b'\n' {
                            out[i] = b' ';
                        }
                        i += 1;
                    }
                } else if c == b'"' || c == b'\'' {
                    let start = i;
                    skip_string(&mut out, &mut i, c, false);
                    blank_range(&mut out, start, i);
                } else if c == b'#' {
                    blank_to_eol(&mut out, &mut i);
                } else {
                    i += 1;
                }
            }
        }
        "ruby" => {
            let mut in_block = false;
            while i < n {
                if at_line_start(&out, i) {
                    let is_end = line_starts_with(&out, i, b"=end");
                    let is_begin = line_starts_with(&out, i, b"=begin");
                    if in_block || is_begin {
                        while i < n && out[i] != b'\n' {
                            out[i] = b' ';
                            i += 1;
                        }
                        if is_end {
                            in_block = false;
                        }
                        if is_begin {
                            in_block = true;
                        }
                        continue;
                    }
                }
                let c = out[i];
                if c == b'"' || c == b'\'' {
                    let start = i;
                    skip_string(&mut out, &mut i, c, false);
                    blank_range(&mut out, start, i);
                } else if c == b'#' {
                    blank_to_eol(&mut out, &mut i);
                } else {
                    i += 1;
                }
            }
        }
        "erlang" => {
            // Strings and atoms are kept intact (skipped, not blanked); only
            // `%` line comments are blanked. `$x` char literals are skipped.
            while i < n {
                let c = out[i];
                if c == b'"' || c == b'\'' {
                    let quote = c;
                    i += 1;
                    while i < n && out[i] != quote {
                        i += 1;
                    }
                    i += 1;
                } else if c == b'$' {
                    i += 2;
                } else if c == b'%' {
                    blank_to_eol(&mut out, &mut i);
                } else {
                    i += 1;
                }
            }
        }
        _ => {
            // C-style: javascript, typescript, java, csharp, swift, go, php.
            let go = lang == "go";
            let php = lang == "php";
            let single_quote = matches!(
                lang,
                "javascript" | "typescript" | "java" | "csharp" | "swift" | "go" | "php"
            );
            while i < n {
                let c = out[i];
                if c == b'/' && out.get(i + 1) == Some(&b'*') {
                    let start = i;
                    i += 2;
                    if lang == "rust" {
                        // nested block comments
                        let mut depth = 1usize;
                        while i < n && depth > 0 {
                            if out[i] == b'/' && out.get(i + 1) == Some(&b'*') {
                                depth += 1;
                                i += 2;
                            } else if out[i] == b'*' && out.get(i + 1) == Some(&b'/') {
                                depth -= 1;
                                i += 2;
                            } else {
                                i += 1;
                            }
                        }
                    } else {
                        while i < n && !(out[i] == b'*' && out.get(i + 1) == Some(&b'/')) {
                            i += 1;
                        }
                        i += 2;
                    }
                    blank_range(&mut out, start, i);
                } else if (c == b'/' && out.get(i + 1) == Some(&b'/')) || (php && c == b'#') {
                    blank_to_eol(&mut out, &mut i);
                } else if c == b'"' {
                    let start = i;
                    skip_string(&mut out, &mut i, b'"', false);
                    blank_range(&mut out, start, i);
                } else if single_quote && c == b'\'' {
                    let start = i;
                    skip_string(&mut out, &mut i, b'\'', false);
                    blank_range(&mut out, start, i);
                } else if c == b'`' {
                    let start = i;
                    if go {
                        // raw strings: no escapes, may span lines
                        i += 1;
                        while i < n && out[i] != b'`' {
                            i += 1;
                        }
                        i += 1;
                    } else {
                        skip_string(&mut out, &mut i, b'`', true);
                    }
                    blank_range(&mut out, start, i);
                } else {
                    i += 1;
                }
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| content.to_string())
}

pub(super) fn line_of(s: &str, idx: usize) -> usize {
    s[..idx.min(s.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

/// The innermost function/method whose range contains `line` (1-based) —
/// port of `synth-utils.enclosingFn`.
pub(super) fn enclosing_fn<'a>(
    ctx: &'a SynthesisContext<'_>,
    file: &str,
    line: usize,
) -> Option<&'a Symbol> {
    let mut best: Option<&Symbol> = None;
    for s in ctx.symbols.values() {
        if s.definition.file_id != file {
            continue;
        }
        if !matches!(s.kind, SymbolKind::Function | SymbolKind::Method) {
            continue;
        }
        let start = s.definition.line_start as usize;
        let end = s.definition.line_end as usize;
        if start <= line
            && line <= end
            && best.is_none_or(|b: &Symbol| start >= b.definition.line_start as usize)
        {
            best = Some(s);
        }
    }
    best
}

/// The index of the bracket matching the `(`/`[`/`{` at `open`; `None` when unbalanced.
pub(super) fn balanced_end(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    b.get(open)?;
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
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

/// Top-level (depth-0) items of a bracket body, split on `,` — port of `goSplitArgs`.
pub(super) fn split_top_level(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

/// The argument count of an erlang `fn(...)` spec/declaration at `open` —
/// port of `erlangArityAt` (balanced, skipping strings/atoms/`$c`/`<<>>`).
pub(super) fn erlang_arity_at(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    if b.get(open) != Some(&b'(') {
        return None;
    }
    // Top-level commas + 1, `()` → 0, unbalanced/oversized → `None`. Nested
    // `()`/`[]`/`{}`/`<<>>`, `"strings"`, `'atoms'`, and `$c` char literals
    // are inert.
    let mut depth = 1usize;
    let mut bin_depth = 0usize;
    let mut commas = 0usize;
    let mut saw_arg = false;
    let limit = b.len().min(open + 4000);
    let mut i = open + 1;
    while i < limit {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < limit && b[i] != c {
                if b[i] == b'\\' {
                    if i + 1 >= limit {
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            if i < limit {
                i += 1;
            }
            saw_arg = true;
            continue;
        }
        if c == b'$' {
            i += 1;
            if i < limit && b[i] == b'\\' {
                i += 1;
            }
            saw_arg = true;
            continue;
        }
        if c == b'<' && b.get(i + 1) == Some(&b'<') {
            bin_depth += 1;
            i += 2;
            saw_arg = true;
            continue;
        }
        if c == b'>' && b.get(i + 1) == Some(&b'>') && bin_depth > 0 {
            bin_depth -= 1;
            i += 2;
            continue;
        }
        if c == b'(' || c == b'[' || c == b'{' {
            depth += 1;
            saw_arg = true;
            i += 1;
            continue;
        }
        if c == b')' || c == b']' || c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(if saw_arg { commas + 1 } else { 0 });
            }
            i += 1;
            continue;
        }
        if c == b',' && depth == 1 && bin_depth == 0 {
            commas += 1;
            i += 1;
            continue;
        }
        if !c.is_ascii_whitespace() {
            saw_arg = true;
        }
        i += 1;
    }
    None
}

pub(super) fn file_content<'a>(
    files: &'a [(String, String, String)],
    path: &str,
) -> Option<&'a str> {
    files
        .iter()
        .find(|(p, _, _)| p == path)
        .map(|(_, _, c)| c.as_str())
}

// ---------------------------------------------------------------------------
// celery: `<name>.delay(…)` / `<name>.apply_async(…)` → the `@task`-decorated
// function the name declares.
// ---------------------------------------------------------------------------

pub(super) fn go_dir_of(path: &str) -> String {
    let norm = path.replace('\\', "/");
    match norm.rfind('/') {
        Some(i) => norm[..i].to_string(),
        None => String::new(),
    }
}

/// Generic top-level split on `sep` (port of the upstream `splitTopLevel`
/// with a configurable separator; the fixed `,` version above stays for
//  existing callers).
pub(super) fn split_top_level_sep(s: &str, sep: char) -> Vec<&str> {
    let b = s.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            c if c == sep as u8 && depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

/// The children of `parent` (same file, line-range containment) of the given
/// kinds — port of the upstream `childrenOf`.
pub(super) fn children_of<'a>(
    ctx: &'a SynthesisContext<'_>,
    parent: &'a Symbol,
    want: &[SymbolKind],
) -> Vec<&'a Symbol> {
    let file = &parent.definition.file_id;
    let start = parent.definition.line_start as usize;
    let end = parent.definition.line_end as usize;
    ctx.symbols
        .values()
        .filter(|s| {
            s.definition.file_id == *file
                && want.contains(&s.kind)
                && s.definition.line_start as usize >= start
                && s.definition.line_end as usize <= end
        })
        .collect()
}

/// The `@Name` tokens on the single line preceding `line_start` (1-based) —
/// port of the upstream `decoratorList` (decorator lines).
pub(super) fn decorator_tokens(lines: &[&str], line_start: u32) -> Vec<String> {
    let idx = line_start.saturating_sub(2) as usize;
    let line = lines.get(idx).copied().unwrap_or("");
    line.split_whitespace()
        .filter(|t| t.starts_with('@'))
        .map(|t| {
            // `@Get(':id')` -> `Get`: the argument list is not part of the
            // decorator name.
            t[1..].split('(').next().unwrap_or("").to_string()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 1. Pascal/Delphi form units: the `.pas` unit references its `.dfm`/`.fmx`
//    form file. (The upstream pass links the file nodes; our model links the
//    module symbols of the two files.)
// ---------------------------------------------------------------------------

pub(super) const MAX_CALLBACKS_PER_CHANNEL: usize = 40;

/// Resolve a handler name to a symbol id. Order: same-file Function/Method,
/// then a dotted full-name reference, then a globally-unique Function/Method.
/// A tie at any level links nothing.
pub(super) fn route_handler(
    ctx: &SynthesisContext<'_>,
    file_id: &str,
    name: &str,
) -> Option<String> {
    let bare = name.split('.').next_back().unwrap_or(name);
    if bare.is_empty() || name.is_empty() {
        return None;
    }
    let fn_or_method = |s: &Symbol| s.kind == SymbolKind::Function || s.kind == SymbolKind::Method;
    let same_file: Vec<&Symbol> = ctx
        .symbols
        .values()
        .filter(|s| s.definition.file_id == file_id && s.name == bare && fn_or_method(s))
        .collect();
    if let [only] = same_file.as_slice() {
        return Some(only.id.clone());
    }
    if name.contains('.') {
        let dotted: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.name == name && fn_or_method(s))
            .collect();
        if let [only] = dotted.as_slice() {
            return Some(only.id.clone());
        }
    }
    let global: Vec<&Symbol> = ctx
        .symbols
        .values()
        .filter(|s| s.name == bare && fn_or_method(s))
        .collect();
    match global.as_slice() {
        [only] => Some(only.id.clone()),
        _ => None,
    }
}

/// Push a route-node -> handler edge (the route node is virtual).
pub(super) fn route_edge(
    edges: &mut Vec<SynthesizedEdge>,
    seen: &mut std::collections::BTreeSet<String>,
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
        kind: CodeEdgeKind::Calls,
        level: SynthesisLevel::CallbackSynthesized,
        resolved,
    });
}
