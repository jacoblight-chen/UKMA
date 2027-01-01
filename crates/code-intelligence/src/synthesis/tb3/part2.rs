//! B3 synthesizer family, part 2 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

impl LanguageSynthesizer for ObjectRegistrySynthesizer {
    fn id(&self) -> &'static str {
        "object-registry"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) {
                continue;
            }
            // Minified / generated bundle skip.
            if is_minified(content) {
                continue;
            }
            // Cheap pre-filter: a computed member access `ident[ident` ??the
            // dispatch shape.
            let mut has_dispatch_shape = false;
            for line in content.lines() {
                for (i, c) in line.char_indices() {
                    if c == '['
                        && i > 0
                        && line[..i]
                            .chars()
                            .last()
                            .is_some_and(|p| p.is_alphanumeric() || p == '_')
                    {
                        // an identifier char right after the bracket
                        if let Some(nxt) = line[i + 1..].chars().next() {
                            if nxt.is_alphanumeric() || nxt == '_' {
                                has_dispatch_shape = true;
                                break;
                            }
                        }
                    }
                }
                if has_dispatch_shape {
                    break;
                }
            }
            if !has_dispatch_shape {
                continue;
            }
            let dispatches = collect_registry_dispatches(content);
            if dispatches.is_empty() {
                continue;
            }
            let refs: std::collections::BTreeSet<String> =
                dispatches.iter().map(|d| d.ref_name.clone()).collect();
            // Only registries whose ref is also a dispatch ref.
            let registries: Vec<(String, Vec<String>)> = collect_registry_literals(content)
                .into_iter()
                .filter(|(ref_name, _)| refs.contains(ref_name))
                .collect();
            if registries.is_empty() {
                continue;
            }
            for d in &dispatches {
                let Some((_, entries)) = registries.iter().find(|(r, _)| r == &d.ref_name) else {
                    continue;
                };
                let mut added = 0usize;
                for name in entries {
                    if added >= REGISTRY_FANOUT_CAP {
                        break;
                    }
                    // The target must be a callable: a function, or a class's
                    // execute-like entry method (preferring the method chained
                    // at the dispatch site). A data constant is never a target.
                    let candidates: Vec<&crate::Symbol> = ctx
                        .symbols
                        .values()
                        .filter(|s| s.name == name.as_str())
                        .collect();
                    if candidates.is_empty() {
                        continue; // no binding: not a callable
                    }
                    let fns: Vec<&crate::Symbol> = candidates
                        .iter()
                        .copied()
                        .filter(|s| s.kind == SymbolKind::Function)
                        .collect();
                    let target = if fns.len() == 1 {
                        Some(fns[0].id.clone())
                    } else if fns.len() > 1 {
                        None // a tie links nothing
                    } else {
                        // No unique function: a class's entry method.
                        let cls: Vec<&crate::Symbol> = candidates
                            .iter()
                            .copied()
                            .filter(|s| s.kind == SymbolKind::Class || s.kind == SymbolKind::Struct)
                            .collect();
                        if cls.len() == 1 {
                            // Prefer the chained method, else the first
                            // entry-method candidate, else the class itself.
                            let want = d
                                .chained
                                .as_deref()
                                .filter(|c| REGISTRY_CLASS_ENTRY.contains(c));
                            let mut found: Option<String> = None;
                            for entry in std::iter::once(want)
                                .chain(REGISTRY_CLASS_ENTRY.iter().map(|e| Some(*e)))
                                .flatten()
                            {
                                let methods: Vec<&crate::Symbol> = ctx
                                    .symbols
                                    .values()
                                    .filter(|s| s.name == entry && s.kind == SymbolKind::Method)
                                    .collect();
                                if methods.len() == 1 {
                                    found = Some(methods[0].id.clone());
                                    break;
                                }
                            }
                            if found.is_none() {
                                found = Some(cls[0].id.clone());
                            }
                            found
                        } else if cls.len() > 1 {
                            None // a tie links nothing
                        } else {
                            // No function, no class: a method is the only
                            // remaining callable shape.
                            let methods: Vec<&crate::Symbol> = candidates
                                .iter()
                                .copied()
                                .filter(|s| s.kind == SymbolKind::Method)
                                .collect();
                            match methods.len() {
                                1 => Some(methods[0].id.clone()),
                                0 => continue, // a data constant: never a target
                                _ => None,     // a tie links nothing
                            }
                        }
                    };
                    let Some(target) = target else {
                        continue;
                    };
                    let key = (format!("{path}::object-registry:{name}"), target.clone());
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    added += 1;
                    edges.push(SynthesizedEdge {
                        source: key.0,
                        target: Some(target),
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
// RTK Query generated-hook -> endpoint (upstream `rtkEdges`): RTK Query
// generates one `useGetXQuery` / `useUpdateYMutation` hook per endpoint. The
// hook -> endpoint link is a pure naming convention: strip `use`, the
// optional `Lazy`, the `Query|Mutation` suffix, and lowercase the head.
// Gated on a `createApi(` declaration so it never fires on non-RTK repos.
// ---------------------------------------------------------------------------

/// The endpoint key derived from a generated-hook name
/// (`useLazyGetRecordsQuery` -> `getRecords`), or None when it does not fit
/// the convention.
fn rtk_endpoint_name_from_hook(hook: &str) -> Option<String> {
    let rest = hook.strip_prefix("use")?;
    let rest = rest
        .strip_suffix("Query")
        .or_else(|| rest.strip_suffix("Mutation"))?;
    let rest = rest.strip_prefix("Lazy").unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    let mut chars = rest.chars();
    let head = chars.next().unwrap().to_ascii_lowercase().to_string();
    Some(head + chars.as_str())
}

pub struct RtkQuerySynthesizer;

impl LanguageSynthesizer for RtkQuerySynthesizer {
    fn id(&self) -> &'static str {
        "rtk-query"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        // Per-pass gate: a `createApi(` declaration must exist.
        let has_api = ctx
            .files
            .iter()
            .any(|(_p, l, c)| is_js_family(l) && c.contains("createApi("));
        if !has_api {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) || !content.contains("createApi(") {
                continue;
            }
            for line in content.lines() {
                // `const <useXQuery> = <api>.<useXQuery>(` ??the binding names
                // its hook on the api (the generated-hook shape).
                let Some(eq) = line.find('=') else {
                    continue;
                };
                let head = line[..eq].trim_end();
                let Some(name) = ident_before(head, head.len()) else {
                    continue;
                };
                let kw = head[..head.len() - name.len()]
                    .strip_prefix("export")
                    .unwrap_or(&head[..head.len() - name.len()])
                    .trim_end();
                if !matches!(kw, "const" | "let" | "var") {
                    continue;
                }
                // The right-hand side must call the same name on a receiver
                // (`api.useXQuery()`).
                let rhs = line[eq + 1..].trim_start();
                let Some(dot) = rhs.find('.') else {
                    continue;
                };
                let receiver = &rhs[..dot];
                if receiver.is_empty() || !receiver.chars().all(|c| c.is_alphanumeric() || c == '_')
                {
                    continue;
                }
                let after_dot = &rhs[dot + 1..];
                if !after_dot.starts_with(name) {
                    continue; // the binding does not call its own name
                }
                let Some(endpoint) = rtk_endpoint_name_from_hook(name) else {
                    continue; // not a generated-hook convention
                };
                let target = ctx.find_symbols(&endpoint);
                let (target, resolved) = match target.len() {
                    1 => (Some(target.into_iter().next().unwrap()), true),
                    0 => (None, false),
                    _ => continue, // a tie links nothing
                };
                let key = (
                    format!("{path}::rtk-query:{name}"),
                    target.clone().unwrap_or_default(),
                );
                if !seen.insert(key.clone()) {
                    continue;
                }
                edges.push(SynthesizedEdge {
                    source: key.0,
                    target,
                    kind: CodeEdgeKind::Calls,
                    level: SynthesisLevel::BridgeStatic,
                    resolved,
                });
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Pinia store var -> action (upstream `piniaEdges`): a store factory is a
// `const <factory> = defineStore(` in a store file; a consumer binds
// `const <var> = <factory>(...)`; the consumer's `<var>.<method>(` calls the
// store's action named `method`. A factory must be a known `defineStore`
// binding (never a same-named helper); a tie links nothing; fan-out is
// capped per file.
// ---------------------------------------------------------------------------

const PINIA_FANOUT_CAP: usize = 80;

pub struct PiniaStoreSynthesizer;

impl LanguageSynthesizer for PiniaStoreSynthesizer {
    fn id(&self) -> &'static str {
        "pinia-store"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        // 1. Bind store factories across the JS family + .vue files (the
        // per-pass gate: at least one `defineStore(` factory must exist).
        let mut factories: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (_path, language, content) in ctx.files {
            if !is_js_family(language) && !is_vue_file(_path) {
                continue;
            }
            for line in content.lines() {
                for marker in ["= defineStore(", "= export defineStore("] {
                    if let Some(pos) = line.find(marker) {
                        let head = line[..pos].trim_end();
                        let Some(name) = ident_before(head, head.len()) else {
                            continue;
                        };
                        let kw = head[..head.len() - name.len()].trim_end();
                        let kw = kw.strip_prefix("export").unwrap_or(kw).trim_end();
                        if matches!(kw, "const" | "let" | "var") {
                            factories.insert(name.to_string());
                        }
                    }
                }
            }
        }
        if factories.is_empty() {
            return Vec::new(); // a repo with no pinia stores yields zero edges
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) && !is_vue_file(path) {
                continue;
            }
            if !content.contains("Store") && !content.contains("store") {
                continue; // cheap pre-filter (a store name always carries it)
            }
            // 2. Bind store vars in this file: `const <var> = <factory>(`.
            let mut var_store: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for line in content.lines() {
                let Some(eq) = line.find('=') else {
                    continue;
                };
                let head = line[..eq].trim_end();
                let Some(var) = ident_before(head, head.len()) else {
                    continue;
                };
                let kw = head[..head.len() - var.len()].trim_end();
                let kw = kw.strip_prefix("export").unwrap_or(kw).trim_end();
                if !matches!(kw, "const" | "let" | "var") {
                    continue;
                }
                let rhs = line[eq + 1..].trim_start();
                let rhs = rhs.strip_prefix("await ").unwrap_or(rhs);
                let Some(factory) = ident_after(rhs) else {
                    continue;
                };
                if factories.contains(factory) {
                    var_store.insert(var.to_string());
                }
            }
            if var_store.is_empty() {
                continue;
            }
            // 3. Link `<var>.<method>(` -> the action function named `method`.
            let mut added = 0usize;
            for line in content.lines() {
                // `<var>.<method>(`
                for pos in find_all_indices(line, ".") {
                    if added >= PINIA_FANOUT_CAP {
                        break;
                    }
                    let after = &line[pos + 1..];
                    let Some(method) = ident_after(after) else {
                        continue;
                    };
                    let after_method = &after[after.find(method).unwrap() + method.len()..];
                    if !after_method.starts_with('(') {
                        continue; // not a call
                    };
                    let before = &line[..pos];
                    let Some(var) = ident_before(before, before.len()) else {
                        continue;
                    };
                    if !var_store.contains(var) {
                        continue;
                    }
                    let target = ctx.find_symbols(method);
                    let (target, resolved) = match target.len() {
                        1 => (Some(target.into_iter().next().unwrap()), true),
                        0 => (None, false),
                        _ => continue, // a tie links nothing
                    };
                    let key = (
                        format!("{path}::pinia-store:{method}"),
                        target.clone().unwrap_or_default(),
                    );
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    added += 1;
                    edges.push(SynthesizedEdge {
                        source: key.0,
                        target,
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::BridgeStatic,
                        resolved,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Vuex string-keyed dispatch / commit (upstream `vuexEdges`): Vuex dispatches
// actions / mutations by a runtime STRING key (`dispatch('user/login')`,
// `commit('SET_TOKEN')`). The last `/` segment is the action / mutation
// name; resolve it to a unique symbol (a tie links nothing; a name known to
// be in another collection is excluded by the tie gate). The file must carry
// a Vuex signal (a store marker or a collection import); fan-out is capped
// per file.
// ---------------------------------------------------------------------------

const VUEX_FANOUT_CAP: usize = 120;

/// A Vuex store signal in a file (a store marker or a collection import).
fn vuex_signal(content: &str) -> bool {
    const SIGNALS: &[&str] = &[
        "defineStore",
        "createStore",
        "Vuex",
        "mutations:",
        "actions:",
        "getters:",
        "namespaced",
        "import actions from",
        "import mutations from",
        "import getters from",
    ];
    SIGNALS.iter().any(|s| content.contains(s))
}

pub struct VuexDispatchSynthesizer;

impl LanguageSynthesizer for VuexDispatchSynthesizer {
    fn id(&self) -> &'static str {
        "vuex-dispatch"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) && !is_vue_file(path) {
                continue;
            }
            // Per-pass gate: the file must carry a Vuex signal.
            if !vuex_signal(content) {
                continue;
            }
            let mut added = 0usize;
            for line in content.lines() {
                for verb in ["dispatch(", "commit("] {
                    if let Some(pos) = line.find(verb) {
                        if added >= VUEX_FANOUT_CAP {
                            continue;
                        }
                        // A quoted literal key only (a computed key is never
                        // read).
                        let after = &line[pos + verb.len()..];
                        let Some(key) = quoted_attr(after) else {
                            continue;
                        };
                        if key.is_empty() {
                            continue;
                        }
                        // The last `/` segment is the action / mutation name.
                        let name = key.rsplit('/').next().unwrap_or(key);
                        if name.is_empty() {
                            continue;
                        }
                        let target = ctx.find_symbols(name);
                        let (target, resolved) = match target.len() {
                            1 => (Some(target.into_iter().next().unwrap()), true),
                            0 => (None, false),
                            _ => continue, // a tie links nothing
                        };
                        let key2 = (
                            format!("{path}::vuex-dispatch:{key}"),
                            target.clone().unwrap_or_default(),
                        );
                        if !seen.insert(key2.clone()) {
                            continue;
                        }
                        added += 1;
                        edges.push(SynthesizedEdge {
                            source: key2.0,
                            target,
                            kind: CodeEdgeKind::Calls,
                            level: SynthesisLevel::EventSynthesized,
                            resolved,
                        });
                    }
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// React JSX render (upstream `jsxEdges`): a parent's JSX child tag
// (`<ChildComponent>`) is a render hop onto the child; a wrapper component
// (`const W = memo(X)` / `styled(X)`) renders the component it wraps. Only a
// capitalized tag (a component, not an HTML element) is bridged; a tie links
// nothing; a tag that resolves to no symbol is external / unknown -> skipped.
// ---------------------------------------------------------------------------

pub struct ReactJsxSynthesizer;

impl LanguageSynthesizer for ReactJsxSynthesizer {
    fn id(&self) -> &'static str {
        "jsx-render"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) {
                continue;
            }
            let lower = path.to_lowercase();
            let is_tag_capable = lower.ends_with(".tsx")
                || lower.ends_with(".jsx")
                || lower.ends_with(".js")
                || language == "javascript"
                || language == "jsx";
            // Wrapper components render the component they wrap, with no tag
            // to read (any JS-family file: a styles `.ts` declares wrappers).
            for line in content.lines() {
                for wrapper in ["memo(", "styled(", "forwardRef(", "lazy("] {
                    if let Some(pos) = line.find(wrapper) {
                        let after = &line[pos + wrapper.len()..];
                        let Some(child) = ident_after(after) else {
                            continue;
                        };
                        if !child.starts_with(|c: char| c.is_ascii_uppercase()) {
                            continue; // a lowercase call, not a component wrap
                        };
                        // The binding must be a `const <W> = <wrapper>(<X>`
                        // (a wrapper declaration, not a bare call).
                        let before = &line[..pos];
                        let Some(_) = before.find('=') else {
                            continue;
                        };
                        let target = ctx.find_symbols(child);
                        match target.len() {
                            1 => {
                                let target = target.into_iter().next().unwrap();
                                let key = (format!("{path}::jsx-render:{child}"), target.clone());
                                if !seen.insert(key.clone()) {
                                    continue;
                                }
                                edges.push(SynthesizedEdge {
                                    source: key.0,
                                    target: Some(target),
                                    kind: CodeEdgeKind::Calls,
                                    level: SynthesisLevel::BridgeStatic,
                                    resolved: true,
                                });
                            }
                            0 => {} // external / unknown: skipped
                            _ => {} // a tie links nothing
                        }
                    }
                }
            }
            // JSX file gate: a tag must be present.
            if !is_tag_capable || (!content.contains("</") && !content.contains("/>")) {
                continue;
            }
            // Tag shape: `<Name ` / `<Name/>` / `<Name>` (capitalized).
            for line in content.lines() {
                for pos in find_all_indices(line, "<") {
                    let after = &line[pos + 1..];
                    let after = after.trim_start();
                    let Some(name) = ident_after(after) else {
                        continue;
                    };
                    if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                        continue; // an HTML element or a type assertion
                    }
                    // A closing tag (`</Name`) is not a render site.
                    if line[..pos + 1].ends_with("</") {
                        continue;
                    }
                    // The name must be followed by a boundary (space, `/`, `>`)
                    // or end-of-line (not a longer identifier run).
                    let after_name = &after[name.len()..];
                    let boundary_ok = after_name.is_empty()
                        || after_name.starts_with(' ')
                        || after_name.starts_with('/')
                        || after_name.starts_with('>');
                    if !boundary_ok {
                        continue;
                    }
                    let target = ctx.find_symbols(name);
                    match target.len() {
                        1 => {
                            let target = target.into_iter().next().unwrap();
                            let key = (format!("{path}::jsx-render:{name}"), target.clone());
                            if !seen.insert(key.clone()) {
                                continue;
                            }
                            edges.push(SynthesizedEdge {
                                source: key.0,
                                target: Some(target),
                                kind: CodeEdgeKind::Calls,
                                level: SynthesisLevel::BridgeStatic,
                                resolved: true,
                            });
                        }
                        0 => {} // external / unknown: skipped
                        _ => {} // a tie links nothing
                    }
                }
            }
        }
        edges
    }
}

// ============================================================================
// Batch 5 (W-3.1): field channels, Vue templates, SvelteKit page/loader,
// Angular templates, Next.js proxy.
//
// Ported from the upstream codegraph synthesizers (pin 2571b3d). Port notes:
// the SynthesisContext model (symbol map + raw files, no node graph) replaces
// the node-based original; file/symbol association uses the symbol's
// `definition.file_id` where it equals a file path (the production model).
// ============================================================================

/// The channel field written `this.<field>.add|push|set(` (registrar side).
fn channel_fields(content: &str) -> Vec<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"this\.(\w+)\.(?:add|push|set)\(").unwrap());
    let mut out = Vec::new();
    for cap in re.captures_iter(content) {
        let f = cap[1].to_string();
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// A name written like a channel registrar (`on<X>…`, `subscribe`, …).
fn is_registrar_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "subscribe",
        "addListener",
        "addEventListener",
        "register",
        "watch",
        "listen",
        "addCallback",
    ];
    EXACT.contains(&name)
        || (name.len() >= 3
            && name.starts_with("on")
            && name.chars().nth(2).is_some_and(|c| c.is_ascii_uppercase()))
}

/// A name written like a channel dispatcher (`emit`, `trigger`, …).
fn is_dispatcher_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "emit", "trigger", "notify", "dispatch", "fire", "publish", "flush",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// The first argument of a call site: `this.<x>` resolves to `x`; a bare
/// identifier resolves to itself; a computed first argument binds nothing.
fn first_call_arg(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    if let Some(inner) = rest.strip_prefix("this.") {
        let end = inner
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(inner.len());
        let id = &inner[..end];
        (!id.is_empty()).then(|| id.to_string())
    } else {
        ident_after(rest).map(str::to_string)
    }
}

/// A field channel: a registrar (`this.<field>.add|push|set(`) is paired with
/// a dispatcher (`of this.<field>(` / `this.<field>.forEach(`) in the same
/// file, and registration sites (`registrarName(arg)`) bind the callback.
/// A dispatcher without a registrar yields nothing, and vice versa; a tied
/// dispatcher links nothing; the fan-out is capped (a channel with more is
/// a bus, not a channel); a dispatcher never calls itself.
pub struct FieldChannelSynthesizer;

impl LanguageSynthesizer for FieldChannelSynthesizer {
    fn id(&self) -> &'static str {
        "field-channel"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        let has_fn = ctx
            .symbols
            .values()
            .any(|s| matches!(s.kind, SymbolKind::Function | SymbolKind::Method));
        if !has_fn || ctx.files.is_empty() {
            return edges;
        }
        for (_path, _language, content) in ctx.files {
            for field in channel_fields(content) {
                let disp = format!("of this\\.{}\\(", regex::escape(&field));
                let fe = format!("this\\.{}\\.forEach\\(", regex::escape(&field));
                let (disp_re, fe_re) = match (regex::Regex::new(&disp), regex::Regex::new(&fe)) {
                    (Ok(a), Ok(b)) => (a, b),
                    _ => continue,
                };
                let mut candidates: Vec<String> = Vec::new();
                for (id, s) in ctx.symbols {
                    if !matches!(s.kind, SymbolKind::Function | SymbolKind::Method) {
                        continue;
                    }
                    if !is_dispatcher_name(&s.name) {
                        continue;
                    }
                    if content
                        .lines()
                        .any(|l| disp_re.is_match(l) || fe_re.is_match(l))
                    {
                        candidates.push(id.clone());
                    }
                }
                candidates.sort();
                if candidates.len() != 1 {
                    continue; // a tie links nothing; none -> skip
                }
                let dispatcher = candidates.into_iter().next().unwrap();
                let mut bound: Vec<String> = Vec::new();
                for line in content.lines() {
                    for s in ctx.symbols.values() {
                        if !matches!(s.kind, SymbolKind::Function | SymbolKind::Method) {
                            continue;
                        }
                        if !is_registrar_name(&s.name) {
                            continue;
                        }
                        let needle = format!("{}(", s.name);
                        for pos in find_all_indices(line, &needle) {
                            let Some(arg) = first_call_arg(&line[pos + needle.len()..]) else {
                                continue; // a computed first argument binds nothing
                            };
                            let mut targets = ctx.find_symbols(&arg);
                            targets.retain(|id| {
                                ctx.symbols.get(id.as_str()).is_some_and(|t| {
                                    matches!(t.kind, SymbolKind::Function | SymbolKind::Method)
                                })
                            });
                            if targets.len() != 1 {
                                continue; // none -> skip; a tie links nothing
                            }
                            let target = targets.into_iter().next().unwrap();
                            if target == dispatcher || bound.contains(&target) {
                                continue; // a dispatcher never calls itself
                            }
                            bound.push(target);
                        }
                    }
                }
                // A channel with more bound callbacks is a bus, not a channel.
                for target in bound.iter().take(40) {
                    if seen.insert((dispatcher.clone(), target.clone())) {
                        edges.push(SynthesizedEdge {
                            source: dispatcher.clone(),
                            target: Some(target.clone()),
                            kind: CodeEdgeKind::Calls,
                            level: SynthesisLevel::CallbackSynthesized,
                            resolved: true,
                        });
                    }
                }
            }
        }
        edges
    }
}

/// `media-card` -> `MediaCard` (a Vue component's canonical name).
fn kebab_to_pascal(name: &str) -> String {
    name.split('-')
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// A Vue SFC template: the components it renders and the handlers its
/// bindings call. Only the `<template>` block counts; a handler expression
/// that is not a bare identifier (an inline arrow, a `$`-prefixed event) is
/// never read; a composable destructure (`const { close: x } = useY()`)
/// resolves `x` through the composable's own `close`.
pub struct VueTemplateSynthesizer;

impl LanguageSynthesizer for VueTemplateSynthesizer {
    fn id(&self) -> &'static str {
        "vue-template"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        static KEBAB: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static PASCAL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static HANDLER: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static DESTRUCTURE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let kebab = KEBAB.get_or_init(|| {
            regex::Regex::new(r#"<([a-z][a-z0-9]*(?:-[a-z0-9]+)+)[\s/>]"#).unwrap()
        });
        let pascal =
            PASCAL.get_or_init(|| regex::Regex::new(r#"<([A-Z][A-Za-z0-9]*)[\s/>]"#).unwrap());
        let handler = HANDLER.get_or_init(|| {
            regex::Regex::new(r#"(?:@|v-on:)([a-zA-Z][\w-]*)(?:\.[\w]+)*\s*=\s*"([^"]*)""#).unwrap()
        });
        let destructure = DESTRUCTURE.get_or_init(|| {
            regex::Regex::new(
                r#"(?:const|let|var)\s*\{([^}]*)\}\s*=\s*(use[A-Z][A-Za-z0-9]*)\s*\("#,
            )
            .unwrap()
        });
        for (path, _language, content) in ctx.files {
            if !is_vue_file(path) {
                continue;
            }
            // Only the `<template>` block is markup.
            let Some(tstart) = content.find("<template") else {
                continue;
            };
            let Some(tend_rel) = content[tstart..].find("</template>") else {
                continue;
            };
            let block = &content[tstart..tstart + tend_rel];
            // Composable destructure map: alias -> (key, composable).
            let mut destructured: std::collections::BTreeMap<String, (String, String)> =
                std::collections::BTreeMap::new();
            for cap in destructure.captures_iter(content) {
                let comp = cap[2].to_string();
                for entry in cap[1].split(',') {
                    let entry = entry.trim();
                    if entry.is_empty() {
                        continue;
                    }
                    let mut parts = entry.splitn(2, ':');
                    let key = parts.next().unwrap_or("").trim();
                    let alias = parts.next().map(str::trim).unwrap_or(key);
                    if !key.is_empty() && !alias.is_empty() {
                        destructured.insert(alias.to_string(), (key.to_string(), comp.clone()));
                    }
                }
            }
            // The SFC's own component (so a tag never links back to itself).
            let mut own: Vec<String> = Vec::new();
            for (id, s) in ctx.symbols {
                if matches!(s.kind, SymbolKind::Class | SymbolKind::Struct)
                    && s.definition.file_id == path.as_str()
                {
                    own.push(id.clone());
                }
            }
            own.sort();
            let own = (own.len() == 1).then(|| own.pop().unwrap());
            // Rendered components: kebab and Pascal tags, at most 30 per SFC.
            let mut tags: Vec<String> = Vec::new();
            for cap in kebab.captures_iter(block) {
                let name = kebab_to_pascal(&cap[1]);
                if tags.len() < 30 && !tags.contains(&name) {
                    tags.push(name);
                }
            }
            for cap in pascal.captures_iter(block) {
                let name = cap[1].to_string();
                if tags.len() < 30 && !tags.contains(&name) {
                    tags.push(name);
                }
            }
            for tag in &tags {
                if let Some((Some(target), true)) = resolve_by_kind(
                    ctx,
                    tag,
                    &[&[SymbolKind::Class, SymbolKind::Struct, SymbolKind::Function]],
                ) {
                    if own.as_deref() == Some(&target) {
                        continue; // a tag never links back to its own SFC
                    }
                    let source = format!("{path}::vue-template:{tag}");
                    if seen.insert((source.clone(), target.clone())) {
                        edges.push(SynthesizedEdge {
                            source,
                            target: Some(target),
                            kind: CodeEdgeKind::Calls,
                            level: SynthesisLevel::BridgeStatic,
                            resolved: true,
                        });
                    }
                } // external / a tie: skipped
            }
            // Handler bindings: a bare identifier only.
            for cap in handler.captures_iter(block) {
                let expr = &cap[2];
                if expr.contains("=>") || expr.starts_with('$') {
                    continue; // an inline arrow / an event object is never read
                }
                let expr = expr.trim();
                if !is_plain_ident(expr) {
                    continue;
                }
                let target: Option<String> = if let Some((key, comp)) = destructured.get(expr) {
                    // Resolve the alias through the composable's own function.
                    let comp_ids: Vec<String> = ctx
                        .find_symbols(comp)
                        .into_iter()
                        .filter(|id| {
                            ctx.symbols
                                .get(id.as_str())
                                .is_some_and(|s| s.kind == SymbolKind::Function)
                        })
                        .collect();
                    let key_ids: Vec<String> = ctx
                        .find_symbols(key)
                        .into_iter()
                        .filter(|id| {
                            ctx.symbols
                                .get(id.as_str())
                                .is_some_and(|s| s.kind == SymbolKind::Function)
                        })
                        .collect();
                    (comp_ids.len() == 1 && key_ids.len() == 1)
                        .then(|| key_ids.into_iter().next().unwrap())
                } else {
                    match resolve_by_kind(ctx, expr, &[&[SymbolKind::Method, SymbolKind::Function]])
                    {
                        Some((Some(t), true)) => Some(t),
                        _ => None,
                    }
                };
                let Some(target) = target else {
                    continue;
                };
                if own.as_deref() == Some(&target) {
                    continue;
                }
                let source = format!("{path}::vue-handler:{expr}");
                if seen.insert((source.clone(), target.clone())) {
                    edges.push(SynthesizedEdge {
                        source,
                        target: Some(target),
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

/// `src/routes/a/+page.svelte` -> (`src/routes/a/`, `+page`); likewise
/// `+layout.svelte`.
fn page_layout_split(path: &str) -> Option<(String, String)> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"^(?P<dir>.*/)?(?P<name>\+(?:page|layout))\.svelte$").unwrap()
    });
    let cap = re.captures(path)?;
    Some((cap["dir"].to_string(), cap["name"].to_string()))
}

/// A SvelteKit page/layout and the loader beside it: `+page.svelte` and
/// `+page.server.ts` are two halves of one route joined by the filesystem.
/// Every declared `load`/`actions` hook — and every function the loader
/// declares (a form action is an arrow inside `actions`) — is a target; a
/// plain variable that is not a hook is not.
pub struct SvelteKitLoadSynthesizer;

impl LanguageSynthesizer for SvelteKitLoadSynthesizer {
    fn id(&self) -> &'static str {
        "sveltekit-load"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, _language, _content) in ctx.files {
            let Some((dir, name)) = page_layout_split(path) else {
                continue;
            };
            // The page component: the unique class/struct/function of the file.
            let mut comps: Vec<String> = Vec::new();
            for (id, s) in ctx.symbols {
                if matches!(
                    s.kind,
                    SymbolKind::Class | SymbolKind::Struct | SymbolKind::Function
                ) && s.definition.file_id == path.as_str()
                {
                    comps.push(id.clone());
                }
            }
            comps.sort();
            if comps.len() != 1 {
                continue; // no component (or a tie) -> nothing
            }
            let source = comps.into_iter().next().unwrap();
            for ext in [".server.ts", ".server.js", ".ts", ".js"] {
                let loader = format!("{dir}{name}{ext}");
                if !ctx.files.iter().any(|(p, _, _)| *p == loader) {
                    continue;
                }
                for (id, s) in ctx.symbols {
                    if s.definition.file_id != loader {
                        continue;
                    }
                    if !matches!(
                        s.kind,
                        SymbolKind::Function
                            | SymbolKind::Method
                            | SymbolKind::Constant
                            | SymbolKind::Variable
                    ) {
                        continue;
                    }
                    let hook = matches!(s.name.as_str(), "load" | "actions");
                    let fn_like = matches!(s.kind, SymbolKind::Function | SymbolKind::Method);
                    if !(hook || fn_like) {
                        continue;
                    }
                    if !seen.insert((source.clone(), id.clone())) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: source.clone(),
                        target: Some(id.clone()),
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

/// `src/routes/article/[slug]/+page.svelte` -> `/article/:slug`
/// (`[...rest]` -> `*rest`, `[[optional]]` -> `:optional?`).
fn sveltekit_route_path(page_path: &str) -> Option<String> {
    let (idx, len) = page_path
        .rfind("routes/")
        .map(|i| (i, "routes/".len()))
        .or_else(|| page_path.rfind("app/").map(|i| (i, "app/".len())))?;
    let after = &page_path[idx + len..];
    let mut segs: Vec<String> = Vec::new();
    for seg in after.split('/') {
        if seg.is_empty() || seg == "+page.svelte" {
            continue;
        }
        let inner = seg.trim_matches(|c: char| c == '[' || c == ']');
        if inner.is_empty() {
            continue;
        }
        if seg.starts_with("[[") {
            segs.push(format!(":{inner}?"));
        } else if seg.starts_with("[...") {
            segs.push(format!("*{inner}"));
        } else if seg.starts_with('[') {
            segs.push(format!(":{inner}"));
        } else {
            segs.push(seg.to_string());
        }
    }
    if segs.is_empty() {
        None
    } else {
        Some(format!("/{}", segs.join("/")))
    }
}

/// A SvelteKit route and the `+page.svelte` that serves it: the route
/// symbol and the page component are in the same file but nothing joins
/// them. One `calls` edge from the route to the page component.
pub struct SvelteKitPageSynthesizer;

impl LanguageSynthesizer for SvelteKitPageSynthesizer {
    fn id(&self) -> &'static str {
        "sveltekit-page"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, _language, _content) in ctx.files {
            let Some(route) = sveltekit_route_path(path) else {
                continue;
            };
            // The route symbol: the unique symbol named after the route path.
            let routes = ctx.find_symbols(&route);
            if routes.len() != 1 {
                continue; // none -> skip; a tie links nothing
            }
            let source = routes.into_iter().next().unwrap();
            // The page component: the unique class/struct/function of the file.
            let mut comps: Vec<String> = Vec::new();
            for (id, s) in ctx.symbols {
                if matches!(
                    s.kind,
                    SymbolKind::Class | SymbolKind::Struct | SymbolKind::Function
                ) && s.definition.file_id == path.as_str()
                {
                    comps.push(id.clone());
                }
            }
            comps.sort();
            if comps.len() != 1 {
                continue;
            }
            let target = comps.into_iter().next().unwrap();
            if !seen.insert((source.clone(), target.clone())) {
                continue;
            }
            edges.push(SynthesizedEdge {
                source,
                target: Some(target),
                kind: CodeEdgeKind::Calls,
                level: SynthesisLevel::BridgeStatic,
                resolved: true,
            });
        }
        edges
    }
}

/// A string literal starting at the quote at `at`: its body (backslash
/// escapes respected); `None` when the quote never closes.
fn quoted_string_from(content: &str, at: usize) -> Option<String> {
    let bytes = content.as_bytes();
    let q = *bytes.get(at)?;
    if !matches!(q, b'"' | b'\'' | b'`') {
        return None;
    }
    let mut i = at + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == q {
            return Some(content[at + 1..i].to_string());
        }
        i += 1;
    }
    None
}

/// `./home.component.html` relative to the class file.
fn join_path(file: &str, rel: &str) -> String {
    // The directory of `file`: the path minus its last segment.
    let dir = file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let rel = rel.trim_start_matches("./");
    if dir.is_empty() {
        rel.to_string()
    } else {
        format!("{dir}/{rel}")
    }
}

/// `{{ hole }}` is not a literal: stripped (the port cannot match `:param`
/// routes without a route table; the remaining literal must be checked).
fn strip_interpolation(value: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\{\{[\s\S]*?\}\}").unwrap());
    re.replace_all(value, "").trim().to_string()
}

/// A bound `[routerLink]="constName"` whose constant holds a route literal.
fn route_constant_path(ctx: &SynthesisContext<'_>, name: &str) -> Option<String> {
    if !is_plain_ident(name) {
        return None;
    }
    let candidates = ctx.find_symbols(name);
    if candidates.len() != 1 {
        return None; // a tie links nothing; none -> skip
    }
    let id = candidates.into_iter().next().unwrap();
    let s = ctx.symbols.get(&id)?;
    if !matches!(
        s.kind,
        SymbolKind::Constant | SymbolKind::Variable | SymbolKind::Field
    ) {
        return None;
    }
    let (_, _, content) = ctx
        .files
        .iter()
        .find(|(p, _, _)| *p == s.definition.file_id)?;
    let start = s.definition.line_start;
    let end = s.definition.line_end.max(start);
    let quoted = regex::Regex::new(r#"["'`]([^"'`]*)["'`]"#).unwrap();
    for (i, line) in content.lines().enumerate() {
        let ln = i as u32 + 1;
        if ln < start || ln > end {
            continue;
        }
        let Some(pos) = line.find(name) else {
            continue;
        };
        let after = &line[pos + name.len()..];
        let Some(q_at) = after.find(|c: char| ['"', '\'', '`'].contains(&c)) else {
            continue;
        };
        if let Some(q) = quoted.captures(&after[q_at..]) {
            let v = &q[1];
            if v.starts_with('/') {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// An Angular component's template: the components it renders, the handlers
/// its event bindings call, and the routes its `routerLink` names. The
/// template is read from a `templateUrl` file or an inline `template`
/// string in the `@Component` decorator.
pub struct AngularTemplateSynthesizer;

struct AngularComponent {
    id: String,
    file: String,
    selectors: Vec<String>,
    template: String,
}

impl LanguageSynthesizer for AngularTemplateSynthesizer {
    fn id(&self) -> &'static str {
        "angular-template"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String, String)> =
            std::collections::BTreeSet::new();
        static CLASS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static QUOTED: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static EVENT: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static CALL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        static ROUTER: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let class_re =
            CLASS.get_or_init(|| regex::Regex::new(r"\bclass\s+([A-Za-z_$][\w$]*)").unwrap());
        let quoted = QUOTED.get_or_init(|| regex::Regex::new(r#"["'`]([^"'`]*)["'`]"#).unwrap());
        let tag_re =
            TAG.get_or_init(|| regex::Regex::new(r#"<([a-zA-Z][\w-]*)(?:[\s/>])"#).unwrap());
        let event_re =
            EVENT.get_or_init(|| regex::Regex::new(r#"\((\w+)\)\s*=\s*"([^"]*)""#).unwrap());
        let call_re = CALL.get_or_init(|| regex::Regex::new(r"([A-Za-z_$][\w$]*)\s*\(").unwrap());
        let router_re = ROUTER.get_or_init(|| {
            regex::Regex::new(r#"(?:\[routerLink\]|routerLink)\s*=\s*"([^"]*)""#).unwrap()
        });
        // The project's @Component classes, with selectors and template.
        let mut components: Vec<AngularComponent> = Vec::new();
        for (path, _language, content) in ctx.files {
            let lower = path.to_lowercase();
            if !(lower.ends_with(".ts") || lower.ends_with(".tsx")) || lower.ends_with(".d.ts") {
                continue;
            }
            if !content.contains("@Component") {
                continue;
            }
            for start in find_all_indices(content, "@Component") {
                let Some(paren) = content[start..].find('(') else {
                    continue;
                };
                let region_end = (start + paren + 2000).min(content.len());
                let region = &content[start + paren..region_end];
                let Some(cls) = class_re.captures(region) else {
                    continue;
                };
                let class_name = &cls[1];
                let mut class_ids: Vec<String> = Vec::new();
                for (id, s) in ctx.symbols {
                    if s.kind == SymbolKind::Class && s.name == class_name {
                        class_ids.push(id.clone());
                    }
                }
                class_ids.sort();
                if class_ids.len() != 1 {
                    continue; // no class (or a tie) -> skip
                }
                let id = class_ids.into_iter().next().unwrap();
                // Selectors: `selector: 'a,b'` in the decorator region.
                let mut selectors: Vec<String> = Vec::new();
                if let Some(sel_at) = region.find("selector") {
                    let after = &region[sel_at + "selector".len()..];
                    if let Some(q_at) = after.find(|c: char| ['"', '\'', '`'].contains(&c)) {
                        if let Some(q) = quoted.captures(&after[q_at..]) {
                            for part in q[1].split(',') {
                                let part = part.trim();
                                if !part.is_empty()
                                    && part.chars().all(|c| c.is_alphanumeric() || c == '-')
                                {
                                    selectors.push(part.to_string());
                                }
                            }
                        }
                    }
                }
                // The template: a `templateUrl` file, or an inline string.
                let template: Option<String> = {
                    let mut tpl: Option<String> = None;
                    if let Some(url_at) = region.find("templateUrl") {
                        let after = &region[url_at + "templateUrl".len()..];
                        if let Some(q_at) = after.find(|c: char| ['"', '\'', '`'].contains(&c)) {
                            if let Some(q) = quoted.captures(&after[q_at..]) {
                                let candidate = join_path(path, q[1].trim());
                                tpl = ctx
                                    .files
                                    .iter()
                                    .find(|(p, _, _)| *p == candidate)
                                    .map(|(_, _, c)| c.to_string());
                            }
                        }
                    } else if let Some(tpl_at) = region.find("template:") {
                        let after = &region[tpl_at + "template:".len()..];
                        if let Some(q_at) = after.find(|c: char| ['"', '\'', '`'].contains(&c)) {
                            tpl = quoted_string_from(after, q_at);
                        }
                    }
                    tpl
                };
                let Some(template) = template else {
                    continue;
                };
                components.push(AngularComponent {
                    id,
                    file: path.to_string(),
                    selectors,
                    template,
                });
            }
        }
        if components.is_empty() {
            return edges;
        }
        // Element selector -> the components that answer to it.
        let mut by_selector: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for c in &components {
            for sel in &c.selectors {
                by_selector
                    .entry(sel.clone())
                    .or_default()
                    .push(c.id.clone());
            }
        }
        for component in &components {
            // Rendered children: tags whose selector is answered by exactly one
            // component (a shared selector is left unmatched); capped at 40.
            let mut children = 0usize;
            for cap in tag_re.captures_iter(&component.template) {
                if children >= 40 {
                    break;
                }
                let tag = &cap[1];
                let mut ids = by_selector.get(tag).cloned().unwrap_or_default();
                ids.sort();
                if ids.len() != 1 {
                    continue; // a shared selector (or none) is left unmatched
                }
                let child = ids.into_iter().next().unwrap();
                if child == component.id {
                    continue;
                }
                if !seen.insert((component.id.clone(), child.clone(), "child".to_string())) {
                    continue;
                }
                children += 1;
                edges.push(SynthesizedEdge {
                    source: component.id.clone(),
                    target: Some(child),
                    kind: CodeEdgeKind::Calls,
                    level: SynthesisLevel::BridgeStatic,
                    resolved: true,
                });
            }
            // Event bindings: the component's own methods (same file, methods).
            let mut members: std::collections::BTreeMap<String, String> =
                std::collections::BTreeMap::new();
            for (id, s) in ctx.symbols {
                if s.kind == SymbolKind::Method && s.definition.file_id == component.file {
                    members.insert(s.name.clone(), id.clone());
                }
            }
            for cap in event_re.captures_iter(&component.template) {
                let event = format!("({})", &cap[1]);
                for c in call_re.captures_iter(&cap[2]) {
                    let Some(method) = members.get(&c[1]).cloned() else {
                        continue;
                    };
                    let key = (component.id.clone(), method.clone(), event.clone());
                    if !seen.insert(key) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: component.id.clone(),
                        target: Some(method),
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved: true,
                    });
                }
            }
            // routerLink: a literal path, a holey literal, or a route constant.
            let mut links = 0usize;
            for cap in router_re.captures_iter(&component.template) {
                if links >= 24 {
                    break;
                }
                let value = &cap[1];
                let route: Option<String> = if value.contains("{{") {
                    let stripped = strip_interpolation(value);
                    (stripped.starts_with('/')).then_some(stripped)
                } else if value.starts_with('/') {
                    Some(value.to_string())
                } else if value.starts_with('[') {
                    // `["/article", slug]`: the first literal arm.
                    quoted
                        .captures(value)
                        .filter(|q| q[1].starts_with('/'))
                        .map(|q| q[1].to_string())
                } else {
                    route_constant_path(ctx, value)
                };
                let Some(route) = route else {
                    continue;
                };
                if !is_internal_route(&route) {
                    continue;
                }
                let candidates = ctx.find_symbols(&route);
                if candidates.len() == 1 {
                    let target = candidates.into_iter().next().unwrap();
                    if seen.insert((component.id.clone(), target.clone(), "nav".to_string())) {
                        links += 1;
                        edges.push(SynthesizedEdge {
                            source: component.id.clone(),
                            target: Some(target),
                            kind: CodeEdgeKind::References,
                            level: SynthesisLevel::BridgeStatic,
                            resolved: true,
                        });
                    }
                } else if candidates.is_empty() {
                    // Unresolved: the destination is real but unknown.
                    if seen.insert((
                        component.id.clone(),
                        format!("unresolved:{route}"),
                        "nav".to_string(),
                    )) {
                        links += 1;
                        edges.push(SynthesizedEdge {
                            source: component.id.clone(),
                            target: None,
                            kind: CodeEdgeKind::References,
                            level: SynthesisLevel::BridgeStatic,
                            resolved: false,
                        });
                    }
                } // a tie links nothing
            }
        }
        edges
    }
}
