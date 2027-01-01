//! B3 synthesizer family, part 4 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

impl LanguageSynthesizer for ErlangBehaviourSynthesizer {
    fn id(&self) -> &'static str {
        "erlangBehaviourEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".erl")) {
            return vec![];
        }
        let callback_re =
            regex::Regex::new(r"(?m)^\s*-callback\s+('[^'\n]+'|[a-z][A-Za-z0-9_@]*)\s*\(")
                .expect("erlang callback declaration regex");
        let dispatch_re = regex::Regex::new(r"([A-Z][A-Za-z0-9_@]*):([a-z][A-Za-z0-9_@]*)\(")
            .expect("erlang dispatch regex");
        let mut declaring: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        let mut callback_names = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".erl") || !content.contains("-callback") {
                continue;
            }
            let Some(behaviour) = ctx
                .symbols
                .values()
                .find(|s| s.kind == SymbolKind::Module && s.definition.file_id == *path)
            else {
                continue;
            };
            let safe = strip_comments(content, "erlang");
            for m in callback_re.captures_iter(&safe) {
                let raw = &m[1];
                let name = raw.trim_matches('\'').to_string();
                let Some(arity) = erlang_arity_at(&safe, m.get(0).unwrap().end() - 1) else {
                    continue;
                };
                callback_names.insert(name.clone());
                let key = format!("{name}/{arity}");
                let v = declaring.entry(key).or_default();
                if !v.iter().any(|b| b.id == behaviour.id) {
                    v.push(behaviour);
                }
            }
        }
        if declaring.is_empty() {
            return vec![];
        }
        // implementers: `behaviour:fn/arity` → modules that `-behaviour` the
        // behaviour and export `fn/arity` (port of the `implements` edge).
        // Port decision: upstream `targetsOf` reads resolved `implements` edges;
        // here an implementer is a module that `-behaviour` the behaviour, has
        // `-export`, and exports `fn/arity` (qn ends `/{arity}` or the file
        // carries `fn/arity`). The edge target is the exported `fn` node.
        let mut implementers: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".erl") {
                continue;
            }
            let fns: Vec<&Symbol> = ctx
                .symbols
                .values()
                .filter(|s| s.kind == SymbolKind::Function && s.definition.file_id == *path)
                .collect();
            if fns.is_empty() {
                continue;
            }
            for (key, decls) in &declaring {
                if decls.len() != 1 {
                    continue;
                }
                let behaviour = decls[0];
                let behaviour_re = regex::Regex::new(&format!(
                    r"-behaviour[^\n]*\b{}\b",
                    regex::escape(&behaviour.name)
                ))
                .expect("erlang behaviour directive regex");
                if !behaviour_re.is_match(content) {
                    continue;
                }
                let Some((fn_name, arity)) = key.split_once('/') else {
                    continue;
                };
                let v = implementers
                    .entry(format!("{}:{key}", behaviour.name))
                    .or_default();
                for f in fns.iter() {
                    let matches = f.name == fn_name
                        && (f.qualified_name.ends_with(&format!("/{arity}"))
                            || content.contains(&format!("{fn_name}/{arity}")));
                    if matches && content.contains("-export") && !v.iter().any(|x| x.id == f.id) {
                        v.push(f);
                    }
                }
            }
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".erl") {
                continue;
            }
            let safe = strip_comments(content, "erlang");
            for m in dispatch_re.captures_iter(&safe) {
                // `(?<!...)` stand-in: reject a preceding `?`/word/`@`/`'`.
                let pb = safe
                    .as_bytes()
                    .get(m.get(0).unwrap().start().saturating_sub(1))
                    .copied();
                if let Some(b) = pb {
                    if b == b'?'
                        || b.is_ascii_alphanumeric()
                        || b == b'_'
                        || b == b'@'
                        || b == b'\''
                    {
                        continue;
                    }
                }
                let fn_name = &m[2];
                if !callback_names.contains(fn_name) {
                    continue;
                }
                let Some(arity) = erlang_arity_at(&safe, m.get(0).unwrap().end() - 1) else {
                    continue;
                };
                let key = format!("{fn_name}/{arity}");
                let Some(decls) = declaring.get(&key) else {
                    continue;
                };
                if decls.len() != 1 {
                    continue;
                }
                let Some(impls) = implementers.get(&format!("{}:{}", decls[0].name, key)) else {
                    continue;
                };
                if impls.is_empty() || impls.len() > ERLANG_FANOUT_CAP {
                    continue;
                }
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                for t in impls.iter() {
                    if disp.id == t.id {
                        continue;
                    }
                    let key = (disp.id.as_str(), t.id.as_str());
                    if !seen.insert(key) {
                        continue;
                    }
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
// laravel: `event(new T(…))` → the `handle` methods typed for `T` (a declared
// parameter or the `$listen` map's entry).
// ---------------------------------------------------------------------------

fn php_simple_name(s: &str) -> String {
    let s = s.trim().trim_matches('\\');
    let seg = s.rsplit('\\').next().unwrap_or(s);
    seg.split("::").last().unwrap_or(seg).trim().to_string()
}

pub struct LaravelEventSynthesizer;

impl LanguageSynthesizer for LaravelEventSynthesizer {
    fn id(&self) -> &'static str {
        "laravelEventEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".php")) {
            return vec![];
        }
        let handle_event_re = regex::Regex::new(
            r"function\s+handle\s*\(\s*(?:\.\.\.\s*)?(\??[A-Za-z_\\][\w\\|]*)\s+&?\s*(?:\.\.\.\s*)?\$",
        )
        .expect("laravel handle event regex");
        let dispatch_re = regex::Regex::new(r"\bevent\s*\(\s*new\s+\\?([A-Za-z_][\w\\]*)")
            .expect("laravel dispatch regex");
        let listen_entry_re = regex::Regex::new(
            r#"(?:([A-Za-z_\\][\w\\]*)::class|'([^']+)'|\"([^\"]*))\s*=>\s*\[([^\]]*)\]"#,
        )
        .expect("laravel listen entry regex");
        let listen_class_re =
            regex::Regex::new(r#"([A-Za-z_\\][\w\\]*)::class|'([^']+)'|\"([^\"]*)\""#)
                .expect("laravel listen class regex");
        // listeners: event type → handler method ids
        let mut listeners: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".php") {
                continue;
            }
            let lines: Vec<&str> = content.split('\n').collect();
            if content.contains("function handle") {
                for m in ctx.symbols.values() {
                    if m.kind != SymbolKind::Method
                        || m.name != "handle"
                        || m.definition.file_id != *path
                    {
                        continue;
                    }
                    let mut decl = String::new();
                    for i in 0..3 {
                        match lines.get(m.definition.line_start as usize - 1 + i) {
                            Some(l) => decl.push_str(l),
                            None => break,
                        }
                        decl.push(' ');
                    }
                    let Some(m2) = handle_event_re.captures(&decl) else {
                        continue;
                    };
                    for part in m2[1].split('|') {
                        let stripped: String =
                            part.chars().filter(|c| *c != '\\' && *c != ':').collect();
                        let t = stripped.trim().trim_start_matches('?').trim().to_string();
                        if let Some(f) = t.chars().next() {
                            if f.is_ascii_uppercase() {
                                listeners.entry(t).or_default().push(m);
                            }
                        }
                    }
                }
            }
            if content.contains("$listen") {
                let safe = strip_comments(content, "php");
                let Some(idx) = safe.find("$listen = [") else {
                    continue;
                };
                let Some(close) = balanced_end(&safe, idx + "$listen = ".len()) else {
                    continue;
                };
                let body = &safe[idx + "$listen = ".len()..close];
                for m in listen_entry_re.captures_iter(body) {
                    let event = if !m[1].is_empty() {
                        php_simple_name(&m[1])
                    } else if !m[2].is_empty() {
                        php_simple_name(&m[2])
                    } else {
                        php_simple_name(&m[3])
                    };
                    for cm in listen_class_re.captures_iter(&m[4]) {
                        let ln = if !cm[1].is_empty() {
                            php_simple_name(&cm[1])
                        } else if !cm[2].is_empty() {
                            php_simple_name(&cm[2])
                        } else {
                            php_simple_name(&cm[3])
                        };
                        let Some(cls) = ctx.symbols.values().find(|s| {
                            s.kind == SymbolKind::Class
                                && s.name == ln
                                && s.definition.file_id == *path
                        }) else {
                            continue;
                        };
                        let handle = ctx.symbols.values().find(|s| {
                            s.kind == SymbolKind::Method
                                && s.name == "handle"
                                && s.definition.file_id == *path
                                && s.definition.line_start >= cls.definition.line_start
                                && s.definition.line_start <= cls.definition.line_end
                        });
                        if let Some(h) = handle {
                            listeners.entry(event.clone()).or_default().push(h);
                        }
                    }
                }
            }
        }
        if listeners.is_empty() {
            return vec![];
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".php") || !content.contains("event(") {
                continue;
            }
            let safe = strip_comments(content, "php");
            let mut added = 0usize;
            for m in dispatch_re.captures_iter(&safe) {
                let event = php_simple_name(&m[1]);
                let Some(targets) = listeners.get(&event) else {
                    continue;
                };
                let line = line_of(&safe, m.get(0).unwrap().start());
                let Some(disp) = enclosing_fn(ctx, path, line) else {
                    continue;
                };
                for t in targets {
                    if disp.id == t.id {
                        continue;
                    }
                    let key = (disp.id.as_str(), t.id.as_str());
                    if !seen.insert(key) {
                        continue;
                    }
                    if added >= LARAVEL_PER_FILE {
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
// go-grpc: `UnimplementedXServer` stub methods (generated file) → the matching
// methods of the implementing `XServer` struct (hand-written file).
// ---------------------------------------------------------------------------

pub struct GoGrpcStubImplSynthesizer;

impl LanguageSynthesizer for GoGrpcStubImplSynthesizer {
    fn id(&self) -> &'static str {
        "goGrpcStubImplEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".go")) {
            return vec![];
        }
        let stub_re = regex::Regex::new(r"^Unimplemented.*Server$").expect("grpc stub regex");
        let go_structs: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.language == "go" && s.kind == SymbolKind::Struct)
            .collect();
        let mut methods_by_struct: std::collections::HashMap<String, Vec<&Symbol>> =
            std::collections::HashMap::new();
        for s in &go_structs {
            let list: Vec<&Symbol> = ctx
                .symbols
                .values()
                .filter(|m| {
                    m.kind == SymbolKind::Method
                        && m.definition.file_id == s.definition.file_id
                        && m.qualified_name.starts_with(&format!("{}::", s.name))
                })
                .collect();
            methods_by_struct.insert(s.name.clone(), list);
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut added = 0usize;
        'stubs: for stub in &go_structs {
            if !stub_re.is_match(&stub.name) {
                continue;
            }
            if !is_generated_file(&stub.definition.file_id) {
                continue;
            }
            let stub_list = methods_by_struct
                .get(&stub.name)
                .cloned()
                .unwrap_or_default();
            let stub_names: std::collections::BTreeSet<String> = stub_list
                .iter()
                .filter(|m| {
                    !m.name.starts_with("mustEmbed") && !m.name.starts_with("testEmbeddedByValue")
                })
                .map(|m| m.name.clone())
                .collect();
            if stub_names.is_empty() {
                continue;
            }
            for cand in &go_structs {
                if is_generated_file(&cand.definition.file_id) {
                    continue;
                }
                let cand_list = methods_by_struct
                    .get(&cand.name)
                    .cloned()
                    .unwrap_or_default();
                let cand_names: std::collections::BTreeSet<String> =
                    cand_list.iter().map(|m| m.name.clone()).collect();
                if !stub_names.is_subset(&cand_names) {
                    continue;
                }
                for sm in stub_list
                    .iter()
                    .filter(|m| stub_names.contains(&m.name.clone()))
                {
                    if added >= GO_GRPC_CAP {
                        break 'stubs;
                    }
                    let Some(cm) = cand_list.iter().find(|m| m.name == sm.name) else {
                        continue;
                    };
                    let key = (sm.id.as_str(), cm.id.as_str());
                    if !seen.insert(key) {
                        continue;
                    }
                    added += 1;
                    edges.push(SynthesizedEdge {
                        source: sm.id.clone(),
                        target: Some(cm.id.clone()),
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::BridgeStatic,
                        resolved: true,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// gin: `c.handlers[...](c)` dispatch methods → the handlers registered with
// `r.GET/POST/Use/...` — the name at the registration site.
// ---------------------------------------------------------------------------

fn go_handler_ident(arg: &str) -> Option<String> {
    let a = arg.trim();
    let a = a.strip_suffix("()").unwrap_or(a);
    if a.is_empty() || a.contains('"') || a.contains('`') || a.starts_with("func ") {
        return None;
    }
    let tail_start = a.rfind('.').map(|i| i + 1).unwrap_or(0);
    let tail = &a[tail_start..];
    let ok = !tail.is_empty()
        && tail
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return None;
    }
    Some(tail.to_string())
}

pub struct GinMiddlewareChainSynthesizer;

impl LanguageSynthesizer for GinMiddlewareChainSynthesizer {
    fn id(&self) -> &'static str {
        "ginMiddlewareChainEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".go")) {
            return vec![];
        }
        let dispatch_re =
            regex::Regex::new(r"\.handlers\s*\[[^\]]*\]\s*\(").expect("gin dispatch regex");
        let reg_re =
            regex::Regex::new(r"\.(?:Use|GET|POST|PUT|PATCH|DELETE|OPTIONS|HEAD|Any|Handle)\s*\(")
                .expect("gin registration regex");
        // dispatcher methods
        let mut dispatchers: Vec<&Symbol> = Vec::new();
        for m in ctx
            .symbols
            .values()
            .filter(|s| s.kind == SymbolKind::Method && s.language == "go")
        {
            let Some(content) = file_content(ctx.files, &m.definition.file_id) else {
                continue;
            };
            let lines: Vec<&str> = content.split('\n').collect();
            let mut src = String::new();
            for i in m.definition.line_start as usize..=m.definition.line_end as usize {
                if i <= lines.len() {
                    src.push_str(lines[i - 1]);
                    src.push('\n');
                }
            }
            if dispatch_re.is_match(&src) {
                dispatchers.push(m);
            }
        }
        if dispatchers.is_empty() {
            return vec![];
        }
        // registered handlers: name → the function/method it names (first wins)
        let find_fn = |name: &str| -> Option<&Symbol> {
            ctx.symbols.values().find(|s| {
                (s.kind == SymbolKind::Function || s.kind == SymbolKind::Method)
                    && s.language == "go"
                    && s.name == name
            })
        };
        let mut registered: std::collections::BTreeMap<String, &Symbol> =
            std::collections::BTreeMap::new();
        for (path, _, content) in ctx.files {
            if !path.ends_with(".go") {
                continue;
            }
            let safe = strip_comments(content, "go");
            if !reg_re.is_match(&safe) {
                continue;
            }
            for m in reg_re.find_iter(&safe) {
                let Some(close) = balanced_end(&safe, m.end() - 1) else {
                    continue;
                };
                let args = &safe[m.end()..close];
                for a in split_top_level(args) {
                    if let Some(name) = go_handler_ident(a) {
                        if let Some(fn_sym) = find_fn(&name) {
                            registered.entry(name).or_insert(fn_sym);
                        }
                    }
                }
            }
        }
        if registered.is_empty() {
            return vec![];
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut added = 0usize;
        for d in &dispatchers {
            for h in registered.values() {
                if h.id == d.id {
                    continue;
                }
                if added >= GIN_TOTAL_CAP {
                    break;
                }
                let key = (d.id.as_str(), h.id.as_str());
                if !seen.insert(key) {
                    continue;
                }
                added += 1;
                edges.push(SynthesizedEdge {
                    source: d.id.clone(),
                    target: Some(h.id.clone()),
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
// goframe: `::goframe-route:`-marked route symbols → the controller method
// whose pointer parameter carries the route's request type (reflection route
// table — a no-op until the resolver marks routes).
// ---------------------------------------------------------------------------

pub struct GoframeRouteSynthesizer;

impl LanguageSynthesizer for GoframeRouteSynthesizer {
    fn id(&self) -> &'static str {
        "goframeRouteEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        const MARKER: &str = "::goframe-route:";
        let routes: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.language == "go" && s.qualified_name.contains(MARKER))
            .collect();
        if routes.is_empty() {
            return vec![];
        }
        let pointer_re = regex::Regex::new(r"\*\s*(?:(\w+)\.)?([A-Z]\w*)\b")
            .expect("goframe pointer param regex");
        let controller_re =
            regex::Regex::new(r"/\/controller(s)?\//").expect("goframe controller regex");
        let addon_re = regex::Regex::new(r"(?:^|/)addons/([^/]+)/").expect("goframe addon regex");
        let mut file_of = std::collections::HashMap::new();
        for s in ctx.symbols.values() {
            file_of.insert(s.id.as_str(), s.definition.file_id.as_str());
        }
        // handlers: pointer-parameter type → methods
        let mut by_qualified: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        let mut by_bare: std::collections::BTreeMap<String, Vec<&Symbol>> =
            std::collections::BTreeMap::new();
        for m in ctx
            .symbols
            .values()
            .filter(|s| s.kind == SymbolKind::Method && s.language == "go" && s.signature.is_some())
        {
            let sig = m.signature.as_ref().unwrap();
            for pm in pointer_re.captures_iter(sig) {
                let qual = match pm.get(1) {
                    Some(g1) => format!("{}.{}", g1.as_str(), &pm[2]),
                    None => pm[2].to_string(),
                };
                by_qualified.entry(qual).or_default().push(m);
                by_bare.entry(pm[2].to_string()).or_default().push(m);
            }
        }
        let mut keys: Vec<String> = by_qualified.keys().cloned().collect();
        for k in by_bare.keys() {
            if !by_qualified.contains_key(k) {
                keys.push(k.clone());
            }
        }
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for key in &keys {
            let cands = by_qualified
                .get(key)
                .cloned()
                .or_else(|| by_bare.get(key).cloned());
            let Some(cands) = cands else {
                continue;
            };
            if cands.len() > GOFRAME_CAP {
                continue;
            }
            for route in &routes {
                let marker = route.qualified_name.find(MARKER).unwrap();
                let join_key = &route.qualified_name[marker + MARKER.len()..];
                let bare = join_key.rsplit('.').next().unwrap_or(join_key);
                let wanted: Vec<String> = vec![join_key.to_string()]
                    .into_iter()
                    .chain([bare.to_string()])
                    .collect();
                let mut hit = false;
                for w in &wanted {
                    if let Some(c) = by_qualified
                        .get(w)
                        .cloned()
                        .or_else(|| by_bare.get(w).cloned())
                    {
                        if let Some(h) = goframe_select_handler(
                            &c,
                            &file_of,
                            &controller_re,
                            &addon_re,
                            &route.definition.file_id,
                        ) {
                            hit = true;
                            if h.id == route.id {
                                continue;
                            }
                            let key = (route.id.as_str(), h.id.as_str());
                            if seen.insert(key) {
                                edges.push(SynthesizedEdge {
                                    source: route.id.clone(),
                                    target: Some(h.id.clone()),
                                    kind: CodeEdgeKind::Calls,
                                    level: SynthesisLevel::BridgeStatic,
                                    resolved: true,
                                });
                            }
                        }
                    }
                }
                if !hit {
                    continue;
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// go-func-field: `opts.RefreshF` — function-typed struct fields. Links call
// sites to the functions/method values the field is given (composite
// literals, `x.F = v` assignments, one level of field-to-field copies).
//
// Port decisions (documented): the upstream resolves through resolver edges
// (`instantiates`, `references`, import maps, result typing). The port uses
// the equivalent static facts: on-site `Type{` literals, in-function
// declarations (receiver/param/local), and same-dir-or-repo-unique name
// resolution. `pkg.F` values and multi-assignment rhs typing are dropped;
// interface method values link to the interface method declaration.
// ---------------------------------------------------------------------------

const GO_PREDECLARED: &[&str] = &[
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
    "float32",
    "float64",
    "complex64",
    "complex128",
    "byte",
    "rune",
    "string",
    "bool",
    "error",
    "comparable",
    "any",
    "interface{}",
];

fn go_type_like(tok: &str) -> bool {
    match tok.chars().next() {
        Some('*') => true,
        Some(c) => c.is_ascii_alphabetic() || c == '_',
        None => false,
    }
}

/// The bare (unqualified, unstarred, non-array) type name of a type token.
fn go_bare_type(t: &str) -> Option<String> {
    let t = t.trim().trim_start_matches('*').trim();
    let t = t.split('[').next().unwrap_or("").trim();
    let bare = t.rsplit('.').next().unwrap_or(t).trim();
    if go_type_like(bare) {
        Some(bare.to_string())
    } else {
        None
    }
}

/// A resolved Go type name for this port.
enum GoTypeRef<'a> {
    Struct(&'a Symbol),
    Iface(&'a Symbol),
    Func,
}

struct GoFieldVal {
    target: String,
    test: bool,
}

struct GoCopy {
    from: String,
}

enum GoValueOutcome {
    Direct {
        target: String,
        test: bool,
    },
    Copy {
        holder_dir: String,
        holder_name: String,
        field: String,
    },
}

/// Same-dir-first, else repo-unique; ambiguous → `None`.
fn pick_unique<'a>(all: Vec<&'a Symbol>, dir: &str) -> Option<&'a Symbol> {
    let in_dir: Vec<&'a Symbol> = all
        .iter()
        .filter(|s| go_dir_of(&s.definition.file_id) == dir)
        .copied()
        .collect();
    if in_dir.len() == 1 {
        return Some(in_dir[0]);
    }
    if in_dir.is_empty() && all.len() == 1 {
        return Some(all[0]);
    }
    None
}

/// The `(name, type)` fields of the `struct {` block at `line_start` (1-based).
fn go_read_fields(content: &str, line_start: usize) -> Option<Vec<(String, String)>> {
    let named_type_re = regex::Regex::new(
        r"^[*&\s]*([A-Za-z_]\w*)(?:\s*\.\s*([A-Za-z_]\w*)?)\s*(?:\[[\s\S]*\])?\s*$",
    )
    .expect("go named type regex");
    let lines: Vec<&str> = content.split('\n').collect();
    let mut open: Option<usize> = None;
    for i in 0..4 {
        let idx = line_start - 1 + i;
        if let Some(l) = lines.get(idx) {
            if let Some(p) = l.find("struct") {
                if let Some(b) = l[p + "struct".len()..].find('{') {
                    let mut abs = 0usize;
                    for (j, line) in lines.iter().enumerate() {
                        if j == idx {
                            abs = p + "struct".len() + b;
                            break;
                        }
                        abs += line.len() + 1;
                    }
                    open = Some(abs);
                    break;
                }
            }
        }
    }
    let open = open?;
    let close = balanced_end(content, open)?;
    let body = &content[open + 1..close];
    let mut fields: Vec<(String, String)> = Vec::new();
    for item in body.split(['\n', ';']).map(str::trim) {
        let item = item.split('`').next().unwrap_or(item).trim();
        if item.is_empty() {
            continue;
        }
        if let Some(m) = named_type_re.captures(item) {
            // embedded field
            fields.push((m[1].to_string(), m[1].to_string()));
            continue;
        }
        let ws: Vec<&str> = item.split_whitespace().collect();
        if ws.len() < 2 {
            continue;
        }
        let mut names = Vec::new();
        for w in &ws {
            let is_ident = w
                .chars()
                .next()
                .map(|c| c.is_ascii_alphabetic() || c == '_')
                .unwrap_or(false)
                && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if is_ident {
                names.push(*w);
            } else {
                break;
            }
        }
        if names.is_empty() || ws.len() <= names.len() {
            continue;
        }
        let typ = ws[names.len()..].join(" ");
        for nm in &names {
            fields.push((nm.to_string(), typ.clone()));
        }
    }
    Some(fields)
}

/// Note what a value put in a func field is (direct value or a copy).
fn go_record(
    direct: &mut std::collections::BTreeMap<String, Vec<GoFieldVal>>,
    copies: &mut std::collections::BTreeMap<String, Vec<GoCopy>>,
    channel: &str,
    outcome: Option<GoValueOutcome>,
) {
    let Some(outcome) = outcome else {
        return;
    };
    match outcome {
        GoValueOutcome::Copy {
            holder_dir,
            holder_name,
            field,
        } => {
            let from = format!("{holder_dir}\0{holder_name}\0{field}");
            if from == channel {
                return;
            }
            let list = copies.entry(channel.to_string()).or_default();
            if !list.iter().any(|c| c.from == from) {
                list.push(GoCopy { from });
            }
        }
        GoValueOutcome::Direct { target, test } => {
            let list = direct.entry(channel.to_string()).or_default();
            if !list.iter().any(|v| v.target == target) {
                list.push(GoFieldVal { target, test });
            }
        }
    }
}

/// go-func-field: (struct symbol, all fields, func field names).
type GoStructInfo<'a> = (&'a Symbol, Vec<(String, String)>, Vec<String>);
/// go-func-field: field-owner result
/// (holder name, holder file, fields, func fields, field name).
type GoFieldOwnerResult = (String, String, Vec<(String, String)>, Vec<String>, String);

pub struct GoFuncFieldSynthesizer;

impl LanguageSynthesizer for GoFuncFieldSynthesizer {
    fn id(&self) -> &'static str {
        "goFuncFieldEdges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.files.iter().any(|(p, _, _)| p.ends_with(".go")) {
            return vec![];
        }
        // named func types: `type Name func(…)` / `type Name = func(…)`
        let mut func_types = std::collections::BTreeSet::new();
        let named_ft_re = regex::Regex::new(r"type\s+([A-Za-z_]\w*)\s*(?:=\s*)?func\(")
            .expect("go named func type regex");
        for (path, _, content) in ctx.files {
            if path.ends_with(".go") {
                for m in named_ft_re.captures_iter(content) {
                    func_types.insert(m[1].to_string());
                }
            }
        }
        let is_func_typed = |typ: &str| -> bool {
            let t = typ.trim();
            if t.starts_with("func(") {
                return true;
            }
            let core = t
                .trim_start_matches(|c: char| c == '*' || c.is_whitespace())
                .split('[')
                .next()
                .unwrap_or("")
                .trim();
            let bare = core.rsplit('.').next().unwrap_or(core).trim();
            func_types.contains(bare)
        };
        // structs with func fields
        let go_structs: Vec<&Symbol> = ctx
            .symbols
            .values()
            .filter(|s| s.language == "go" && s.kind == SymbolKind::Struct)
            .collect();
        let mut struct_infos: Vec<GoStructInfo> = Vec::new();
        for s in &go_structs {
            let Some(content) = file_content(ctx.files, &s.definition.file_id) else {
                continue;
            };
            let Some(fields) = go_read_fields(content, s.definition.line_start as usize) else {
                continue;
            };
            let func_fields: Vec<String> = fields
                .iter()
                .filter(|(_, t)| is_func_typed(t))
                .map(|(f, _)| f.clone())
                .collect();
            if func_fields.is_empty() {
                continue;
            }
            struct_infos.push((s, fields, func_fields));
        }
        if struct_infos.is_empty() {
            return vec![];
        }
        // name resolution: same-dir-first, else repo-unique
        let struct_by_name = |name: &str, dir: &str| -> Option<&Symbol> {
            pick_unique(
                ctx.symbols
                    .values()
                    .filter(|s| {
                        s.language == "go" && s.kind == SymbolKind::Struct && s.name == name
                    })
                    .collect(),
                dir,
            )
        };
        let iface_by_name = |name: &str, dir: &str| -> Option<&Symbol> {
            pick_unique(
                ctx.symbols
                    .values()
                    .filter(|s| {
                        s.language == "go" && s.kind == SymbolKind::Interface && s.name == name
                    })
                    .collect(),
                dir,
            )
        };
        // type resolution: struct / interface / named func type (alias 1 level)
        let resolve_type = |name: &str, dir: &str, depth: usize| -> Option<GoTypeRef> {
            let check = |nm: &str| -> Option<GoTypeRef> {
                if GO_PREDECLARED.contains(&nm) {
                    return None;
                }
                if func_types.contains(nm) {
                    return Some(GoTypeRef::Func);
                }
                if let Some(s) = struct_by_name(nm, dir) {
                    return Some(GoTypeRef::Struct(s));
                }
                if let Some(i) = iface_by_name(nm, dir) {
                    return Some(GoTypeRef::Iface(i));
                }
                None
            };
            if let Some(r) = check(name) {
                return Some(r);
            }
            if depth >= 1 {
                return None;
            }
            // `type Name T` / `type Name = T`
            let re = regex::Regex::new(&format!(
                r"type\s+{}\s*[=]?\s*([A-Za-z_][\w.]*)",
                regex::escape(name)
            ))
            .expect("go type alias regex");
            for (_, _, content) in ctx.files {
                if let Some(m) = re.captures(content) {
                    let t = m[1].trim_start_matches('*').trim();
                    if t.starts_with("func(") {
                        return Some(GoTypeRef::Func);
                    }
                    let bare = t.rsplit('.').next().unwrap_or(t);
                    return check(bare);
                }
            }
            None
        };
        // in-function name → type (receiver / param / local declaration)
        let lookup_name = |fn_sym: Option<&Symbol>, file: &str, name: &str| -> Option<GoTypeRef> {
            let f = fn_sym?;
            let content = file_content(ctx.files, file)?;
            let lines: Vec<&str> = content.split('\n').collect();
            let mut sig = String::new();
            for i in 0..16 {
                match lines.get(f.definition.line_start as usize - 1 + i) {
                    Some(l) => {
                        sig.push_str(l);
                        sig.push(' ');
                        if l.contains('{') {
                            break;
                        }
                    }
                    None => break,
                }
            }
            let dir = go_dir_of(file);
            let escaped = regex::escape(name);
            // receiver: `(name Type)`
            let recv_re = regex::Regex::new(&format!(
                r"\(\s*{escaped}\s+(\*?\s*[A-Za-z_][\w.]*(?:\s*\[[^\]]*\])?)"
            ))
            .expect("go receiver regex");
            if let Some(m) = recv_re.captures(&sig) {
                if let Some(b) = go_bare_type(&m[1]) {
                    let r = resolve_type(&b, &dir, 0);
                    if r.is_some() {
                        return r;
                    }
                }
            }
            // param: `name Type`
            let param_re = regex::Regex::new(&format!(
                r"\b{escaped}\s+([*A-Za-z_][\w.]*\s*(?:\[[^\]]*\])?)"
            ))
            .expect("go param regex");
            if let Some(m) = param_re.captures(&sig) {
                if let Some(b) = go_bare_type(&m[1]) {
                    let r = resolve_type(&b, &dir, 0);
                    if r.is_some() {
                        return r;
                    }
                }
            }
            // local: `name := &?T{` / `name = &?T{` / `var name T`
            let local_re = regex::Regex::new(&format!(
                    r"(?:\bvar\s+)?{escaped}\s*(?::=|=)\s*&?\s*([A-Za-z_][\w.]*)(?:\s*\{{|\([^)]*\)|\s*$)"
                ))
                .expect("go local regex");
            let start = f.definition.line_start as usize - 1;
            let end = (f.definition.line_end as usize - 1).min(lines.len().saturating_sub(1));
            for l in &lines[start..=end] {
                if let Some(m) = local_re.captures(l) {
                    let t = m[1].trim();
                    if t.is_empty() {
                        continue;
                    }
                    if let Some(b) = go_bare_type(t) {
                        let r = resolve_type(&b, &dir, 0);
                        if r.is_some() {
                            return r;
                        }
                    }
                }
            }
            None
        };
        // the struct holding the func field (own / embedded one level)
        // returns (holder name, holder file, fields, func fields, field name)
        let field_owner = |holder: &GoStructInfo, field: &str| -> Option<GoFieldOwnerResult> {
            let (s, fields, func_fields) = holder;
            if func_fields.iter().any(|f| f == field) {
                return Some((
                    s.name.clone(),
                    s.definition.file_id.clone(),
                    fields.clone(),
                    func_fields.clone(),
                    field.to_string(),
                ));
            }
            let named = fields.iter().any(|(f, _)| f == field);
            let has_method = ctx.symbols.values().any(|m| {
                m.kind == SymbolKind::Method
                    && m.language == "go"
                    && m.qualified_name == format!("{}::{}", s.name, field)
            });
            if named || has_method {
                return None;
            }
            // embedded one level
            let mut count = 0usize;
            let mut single: Option<GoFieldOwnerResult> = None;
            for (fname, ftyp) in fields.iter() {
                if fname != ftyp {
                    continue; // not embedded
                }
                let Some(bare) = go_bare_type(ftyp.as_str()) else {
                    continue;
                };
                let Some(es) = struct_by_name(&bare, go_dir_of(&s.definition.file_id).as_str())
                else {
                    continue;
                };
                let Some(ec) = file_content(ctx.files, &es.definition.file_id) else {
                    continue;
                };
                let Some(efields) = go_read_fields(ec, es.definition.line_start as usize) else {
                    continue;
                };
                let efunc: Vec<String> = efields
                    .iter()
                    .filter(|(_, t)| is_func_typed(t))
                    .map(|(f, _)| f.clone())
                    .collect();
                if efunc.iter().any(|f| f == field) {
                    count += 1;
                    if count == 1 {
                        single = Some((
                            es.name.clone(),
                            es.definition.file_id.clone(),
                            efields,
                            efunc,
                            field.to_string(),
                        ));
                    }
                }
            }
            if count == 1 {
                single
            } else {
                None
            }
        };
        // the value a given expression denotes
        let value_of = |fn_sym: Option<&Symbol>,
                        file: &str,
                        dir: &str,
                        value: &str|
         -> Option<GoValueOutcome> {
            let test = file.ends_with("_test.go");
            let mut v = value.trim();
            // `NamedFuncType(…)` conversion — unwrap the wrapper
            let conv_re = regex::Regex::new(r"^([A-Za-z_]\w*)\s*\(").expect("go conversion regex");
            if let Some(m) = conv_re.captures(v) {
                if func_types.contains(&m[1]) {
                    let end = m.get(0).unwrap().end();
                    if let Some(close) = balanced_end(v, end - 1) {
                        if close == v.len() - 1 {
                            v = v[end..close].trim();
                        }
                    }
                }
            }
            let plain_re =
                regex::Regex::new(r"^([A-Za-z_]\w*|\*?[A-Za-z_][\w.]*)(?:\.\s*([A-Za-z_]\w*))?$")
                    .expect("go plain value regex");
            let m = plain_re.captures(v)?;
            let base = &m[1];
            let member = m.get(2).map(|s| s.as_str().trim());
            if let Some(mem) = member {
                let t = lookup_name(fn_sym, file, base)?;
                match t {
                    GoTypeRef::Struct(s) => {
                        let si = struct_infos.iter().find(|si| si.0.id == s.id)?;
                        if let Some((hs_name, hs_file, _hf, _ff, f)) = field_owner(si, mem) {
                            return Some(GoValueOutcome::Copy {
                                holder_dir: go_dir_of(&hs_file),
                                holder_name: hs_name.clone(),
                                field: f,
                            });
                        }
                        let mt = pick_unique(
                            ctx.symbols
                                .values()
                                .filter(|x| {
                                    x.kind == SymbolKind::Method
                                        && x.language == "go"
                                        && x.qualified_name == format!("{}::{}", s.name, mem)
                                })
                                .collect(),
                            dir,
                        )?;
                        Some(GoValueOutcome::Direct {
                            target: mt.id.clone(),
                            test,
                        })
                    }
                    GoTypeRef::Iface(i) => {
                        let mt = pick_unique(
                            ctx.symbols
                                .values()
                                .filter(|x| {
                                    x.kind == SymbolKind::Method
                                        && x.language == "go"
                                        && x.qualified_name == format!("{}::{}", i.name, mem)
                                })
                                .collect(),
                            dir,
                        )?;
                        Some(GoValueOutcome::Direct {
                            target: mt.id.clone(),
                            test,
                        })
                    }
                    GoTypeRef::Func => None,
                }
            } else {
                if base.contains('.') {
                    return None; // `pkg.F` — no import map in this port
                }
                // a local in scope holds a function, not a package function
                if lookup_name(fn_sym, file, base).is_some() {
                    return None;
                }
                let f = pick_unique(
                    ctx.symbols
                        .values()
                        .filter(|x| {
                            x.kind == SymbolKind::Function && x.language == "go" && x.name == base
                        })
                        .collect(),
                    dir,
                )?;
                Some(GoValueOutcome::Direct {
                    target: f.id.clone(),
                    test,
                })
            }
        };
        let mut direct: std::collections::BTreeMap<String, Vec<GoFieldVal>> =
            std::collections::BTreeMap::new();
        let mut copies: std::collections::BTreeMap<String, Vec<GoCopy>> =
            std::collections::BTreeMap::new();
        let mut dispatches: Vec<(String, String, bool)> = Vec::new(); // (fn id, channel, test)
        let assign_re = regex::Regex::new(
            r"([A-Za-z_]\w*(?:\s*\.\s*[A-Za-z_]\w*)?)\s*\.\s*([A-Z][A-Za-z0-9_]*)\s*=",
        )
        .expect("go assignment regex");
        let dispatch_re = regex::Regex::new(
            r"([A-Za-z_]\w*(?:\s*\.\s*[A-Za-z_]\w*)?)\s*\.\s*([A-Za-z_]\w*)\s*\(",
        )
        .expect("go dispatch regex");
        for (path, _, content) in ctx.files.iter() {
            if !path.ends_with(".go") || is_generated_file(path) {
                continue;
            }
            let dir = go_dir_of(path);
            let safe = strip_comments(content, "go");
            let lines: Vec<&str> = safe.split('\n').collect();
            // 1) composite literals
            for (s, _fields, func_fields) in &struct_infos {
                let lit_re = regex::Regex::new(&format!(
                    r"(?:[A-Za-z_]\w*\s*\.\s*)?{}(?:\s*\[[^\]]*\])?\s*\{{",
                    regex::escape(&s.name)
                ))
                .expect("go literal regex");
                for m in lit_re.find_iter(&safe) {
                    let idx = m.end() - 1; // the `{`
                    let pb = safe.as_bytes().get(m.start().saturating_sub(1)).copied();
                    if let Some(b) = pb {
                        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                            continue;
                        }
                    }
                    let Some(close) = balanced_end(&safe, idx) else {
                        continue;
                    };
                    let args = &safe[idx + 1..close];
                    let parts: Vec<&str> = split_top_level(args);
                    let named: Vec<Option<(String, String)>> = parts
                        .iter()
                        .map(|p| {
                            let p = p.trim();
                            if p.contains(':') {
                                let (k, vv) = p.split_once(':').unwrap();
                                let k = k.trim();
                                if go_type_like(k) {
                                    Some((k.to_string(), vv.trim().to_string()))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        })
                        .collect();
                    let n_named = named.iter().filter(|o| o.is_some()).count();
                    let all_named = !parts.is_empty() && n_named == parts.len();
                    let field_count = struct_infos
                        .iter()
                        .find(|si| si.0.id == s.id)
                        .map(|si| si.1.len())
                        .unwrap_or(0);
                    let positional = !all_named && n_named == 0 && parts.len() == field_count;
                    let line = line_of(&safe, m.start());
                    let disp = enclosing_fn(ctx, path, line);
                    for (pi, p) in parts.iter().enumerate() {
                        let (field, value) = if all_named {
                            match &named[pi] {
                                Some(kv) => (kv.0.clone(), kv.1.clone()),
                                None => continue,
                            }
                        } else if positional {
                            let si = struct_infos.iter().find(|si| si.0.id == s.id).unwrap();
                            if pi >= si.1.len() {
                                continue;
                            }
                            (si.1[pi].0.clone(), p.trim().to_string())
                        } else {
                            continue;
                        };
                        if !func_fields.iter().any(|f| f == &field) {
                            continue;
                        }
                        let channel = format!("{dir}\0{}\0{}", s.name, field);
                        let outcome = value_of(disp, path, &dir, &value);
                        go_record(&mut direct, &mut copies, &channel, outcome);
                    }
                }
            }
            // 2) assignments `x.F = v` / 3) dispatches `x.F(` — first match per line
            for (li, line) in lines.iter().enumerate() {
                let line_no = li + 1;
                let fn_sym = enclosing_fn(ctx, path, line_no);
                if let Some(m) = assign_re.captures(line) {
                    let end = m.get(0).unwrap().end();
                    let is_cmp = line.get(end..end + 1) == Some("=");
                    if !is_cmp {
                        let recv = &m[1];
                        let field = &m[2];
                        let stmt = &line[end..];
                        let stmt = stmt.split(';').next().unwrap_or(stmt).trim();
                        if let Some(GoTypeRef::Struct(s)) = lookup_name(fn_sym, path, recv) {
                            if let Some(si) = struct_infos.iter().find(|si| si.0.id == s.id) {
                                if let Some((hs_name, _hs_file, _hf, _ff, f)) =
                                    field_owner(si, field)
                                {
                                    let channel = format!("{dir}\0{}\0{}", hs_name, f);
                                    let outcome = value_of(fn_sym, path, &dir, stmt);
                                    go_record(&mut direct, &mut copies, &channel, outcome);
                                }
                            }
                        }
                    }
                }
                if let Some(m) = dispatch_re.captures(line) {
                    let pb = line
                        .as_bytes()
                        .get(m.get(0).unwrap().start().saturating_sub(1))
                        .copied();
                    if let Some(b) = pb {
                        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                            continue;
                        }
                    }
                    let recv = &m[1];
                    let field = &m[2];
                    let Some(GoTypeRef::Struct(s)) = lookup_name(fn_sym, path, recv) else {
                        continue;
                    };
                    let Some(si) = struct_infos.iter().find(|si| si.0.id == s.id) else {
                        continue;
                    };
                    let Some((hs_name, _hs_file, _hf, _ff, f)) = field_owner(si, field) else {
                        continue;
                    };
                    let Some(d) = fn_sym else {
                        continue;
                    };
                    dispatches.push((
                        d.id.clone(),
                        format!("{dir}\0{}\0{}", hs_name, f),
                        path.ends_with("_test.go"),
                    ));
                }
            }
        }
        // edges: dispatch → each value of its channel (copies labeled, capped)
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (fn_id, channel, test_call) in dispatches.iter() {
            let test_call = *test_call;
            let mut vals: Vec<(String, bool)> = Vec::new();
            if let Some(list) = direct.get(channel) {
                for v in list {
                    vals.push((v.target.clone(), v.test));
                }
            }
            if let Some(list) = copies.get(channel) {
                for c in list {
                    if let Some(fl) = direct.get(&c.from) {
                        for v in fl {
                            vals.push((v.target.clone(), v.test));
                        }
                    }
                }
            }
            let mut vseen = std::collections::BTreeSet::new();
            vals.retain(|v| vseen.insert(v.0.clone()));
            vals.truncate(GO_FUNC_FIELD_CAP);
            for (target, vtest) in vals {
                if target == *fn_id {
                    continue;
                }
                if test_call && !vtest {
                    continue;
                }
                let key = (fn_id.clone(), target.clone());
                if !seen.insert(key) {
                    continue;
                }
                edges.push(SynthesizedEdge {
                    source: fn_id.clone(),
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

// ===========================================================================
// B3 (P3, W-3.1) batch 7: cross-framework channel family (15 passes).
// Ports of the upstream callback synthesizer: pascal, flutter, arkui x3,
// cpp, iface, kotlin-expect-actual, rn-event, fabric-native, expo-xplat,
// rn-xplat, c-fnptr, cpp-template, nix-option.
// ===========================================================================

pub struct PascalFormSynthesizer;

impl LanguageSynthesizer for PascalFormSynthesizer {
    fn id(&self) -> &'static str {
        "pascal-form-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (dfm_path, _lang, _content) in ctx.files {
            if !dfm_path.ends_with(".dfm") && !dfm_path.ends_with(".fmx") {
                continue;
            }
            let norm = dfm_path.replace('\\', "/");
            let base = if let Some(i) = norm.rfind('/') {
                norm[..i + 1].to_string()
            } else {
                String::new()
            };
            let stem = norm.rsplit('/').next().unwrap_or("");
            let stem = stem
                .strip_suffix(".dfm")
                .or_else(|| stem.strip_suffix(".fmx"))
                .unwrap_or(stem);
            let pas = format!("{base}{stem}.pas");
            if file_content(ctx.files, &pas).is_none() {
                continue;
            }
            let source = ctx
                .symbols
                .values()
                .find(|s| s.kind == SymbolKind::Module && s.definition.file_id == pas);
            let target = ctx.symbols.values().find(|s| {
                s.kind == SymbolKind::Module && s.definition.file_id == dfm_path.as_str()
            });
            if let (Some(src), Some(tgt)) = (source, target) {
                edges.push(SynthesizedEdge {
                    source: src.id.clone(),
                    target: Some(tgt.id.clone()),
                    kind: CodeEdgeKind::References,
                    level: SynthesisLevel::CallbackSynthesized,
                    resolved: true,
                });
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 2. Flutter: a stateful widget's `setState(...)` re-runs `build` — every
//    method that mutates state links to `build`.
// ---------------------------------------------------------------------------

pub struct FlutterBuildSynthesizer;

impl LanguageSynthesizer for FlutterBuildSynthesizer {
    fn id(&self) -> &'static str {
        "flutter-build-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        if !ctx.symbols.values().any(|s| s.language == "dart") {
            return Vec::new();
        }
        let set_re = regex::Regex::new(r"\bsetState\s*\(").expect("flutter setState regex");
        let mut edges = Vec::new();
        for s in ctx.symbols.values() {
            if s.kind != SymbolKind::Class || s.language != "dart" {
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
            let mut added = 0usize;
            for m in &methods {
                if m.id == build.id {
                    continue;
                }
                let start = m.definition.line_start as usize;
                let end = m.definition.line_end as usize;
                let body = lines.get(start - 1..end).map(|sl| sl.join("\n"));
                let Some(body) = body else { continue };
                if !set_re.is_match(&body) {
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

// ---------------------------------------------------------------------------
// 3-4. ArkUI (HarmonyOS ArkTS): state mutation re-runs `build`; the
//    `emitter` pub/sub channel links emitters to listeners.
// ---------------------------------------------------------------------------
