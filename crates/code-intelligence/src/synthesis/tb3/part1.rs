//! B3 synthesizer family, part 1 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

/// The shared navigation-link bridge: given the framework `id`, the source
/// file, the line index, and the extracted route path, resolve the route to a
/// unique symbol and emit a `References` navigation edge. A tie links nothing;
/// a unique match resolves; no match leaves it unresolved.
fn push_nav_edge(
    edges: &mut Vec<SynthesizedEdge>,
    ctx: &SynthesisContext<'_>,
    id: &str,
    path: &str,
    line_no: usize,
    route: &str,
) {
    if !is_internal_route(route) {
        return;
    }
    let candidates = ctx.find_symbols(route);
    let (target, resolved) = match candidates.len() {
        1 => (Some(candidates.into_iter().next().unwrap()), true),
        0 => (None, false),
        // A tie (several symbols share the route) links nothing.
        _ => return,
    };
    edges.push(SynthesizedEdge {
        source: format!("{path}::{id}:{route}"),
        target,
        kind: CodeEdgeKind::References,
        level: SynthesisLevel::BridgeStatic,
        resolved,
    });
    let _ = line_no;
}

/// Scan a line for a tag of the given names carrying an attribute of the given
/// names, returning the quoted attribute value. `tag` forms like `<Link ` /
/// `<NavLink `; `attr` forms like `href` / `to`.
fn tag_attr<'a>(line: &'a str, tags: &[&str], attrs: &[&str]) -> Option<&'a str> {
    for tag in tags {
        if let Some(pos) = line.find(tag) {
            let after = &line[pos + tag.len()..];
            for attr in attrs {
                // The attribute may be bound with a `:` prefix (`:to`, `v-bind:href`).
                for needle in [format!("{attr}="), format!(":{attr}=")] {
                    if let Some(a) = after.rfind(&needle) {
                        let after_attr = &after[a + needle.len()..];
                        if let Some(value) = quoted_attr(after_attr) {
                            return Some(value);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Next.js navigation links: `<Link href="/x">` (from `next/link`) and an
/// internal `<a href="/x">`. External links are skipped.
pub struct NextLinkSynthesizer;

impl LanguageSynthesizer for NextLinkSynthesizer {
    fn id(&self) -> &'static str {
        "next-link"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            // Gate: a `next/link` import, or a `next` marker in the path.
            let gate = uses_framework(
                content,
                &["from 'next/link'", "from \"next/link\"", "import Link from"],
            ) || path.contains("/app/")
                || path.contains("/pages/");
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                // `<Link href="...">` (next/link) and internal `<a href="...">`.
                if let Some(value) = tag_attr(line, &["<Link ", "<Link>", "<a ", "<a>"], &["href"])
                {
                    push_nav_edge(&mut edges, ctx, "next-link", path, line_no, value);
                }
            }
        }
        edges
    }
}

/// React Router navigation links: `<Link to="/x">` / `<NavLink to="/x">`.
/// Disambiguated from TanStack by a `react-router` import.
pub struct ReactRouterLinkSynthesizer;

impl LanguageSynthesizer for ReactRouterLinkSynthesizer {
    fn id(&self) -> &'static str {
        "react-router-link"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            let gate = uses_framework(
                content,
                &[
                    "from 'react-router'",
                    "from \"react-router\"",
                    "from 'react-router-dom'",
                    "from \"react-router-dom\"",
                ],
            );
            // TanStack's `<Link to>` wins the collision when it is imported.
            if uses_framework(content, &["@tanstack/react-router", "@tanstack/router"]) {
                continue;
            }
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                if let Some(value) = tag_attr(
                    line,
                    &["<Link ", "<Link>", "<NavLink ", "<NavLink>"],
                    &["to"],
                ) {
                    push_nav_edge(&mut edges, ctx, "react-router-link", path, line_no, value);
                }
            }
        }
        edges
    }
}

/// TanStack Router navigation links: `<Link to="/x">` from `@tanstack/react-router`.
pub struct TanstackLinkSynthesizer;

impl LanguageSynthesizer for TanstackLinkSynthesizer {
    fn id(&self) -> &'static str {
        "tanstack-link"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            let gate = uses_framework(content, &["@tanstack/react-router", "@tanstack/router"]);
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                if let Some(value) = tag_attr(line, &["<Link ", "<Link>"], &["to"]) {
                    push_nav_edge(&mut edges, ctx, "tanstack-link", path, line_no, value);
                }
            }
        }
        edges
    }
}

/// Vue Router navigation links: `<router-link to="/x">` in `.vue` files.
pub struct VueRouterLinkSynthesizer;

impl LanguageSynthesizer for VueRouterLinkSynthesizer {
    fn id(&self) -> &'static str {
        "vue-router-link"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, language, content) in ctx.files {
            let gate = path.ends_with(".vue") || language.eq_ignore_ascii_case("vue");
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                if let Some(value) = tag_attr(line, &["<router-link ", "<router-link>"], &["to"]) {
                    push_nav_edge(&mut edges, ctx, "vue-router-link", path, line_no, value);
                }
            }
        }
        edges
    }
}

/// SvelteKit navigation links: an internal `<a href="/x">` in `.svelte` files.
/// (A `react-router` import is React Router's, not SvelteKit's, so those
/// files are left to the React Router pass.)
pub struct SvelteKitLinkSynthesizer;

impl LanguageSynthesizer for SvelteKitLinkSynthesizer {
    fn id(&self) -> &'static str {
        "sveltekit-link"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            let gate = path.ends_with(".svelte");
            // A `react-router` import means the `<a>`/`<Link>` belong to React
            // Router, not SvelteKit ??leave them to that pass.
            if uses_framework(
                content,
                &[
                    "from 'react-router'",
                    "from \"react-router\"",
                    "from 'react-router-dom'",
                    "from \"react-router-dom\"",
                ],
            ) {
                continue;
            }
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                if let Some(value) = tag_attr(line, &["<a ", "<a>"], &["href"]) {
                    push_nav_edge(&mut edges, ctx, "sveltekit-link", path, line_no, value);
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Cross-tier channel: a client's `fetch('/api/x')` onto its own server route
// (the `tierEdges` HTTP pass). Marker-driven, literal-only, tie-links-nothing.
// The target is the route's handler symbol; the edge rides `Calls`
// (`client->server`) at the `BridgeStatic` level.
// ---------------------------------------------------------------------------

/// HTTP verbs recognised in a `receiver.<verb>(path, handler)` route
/// declaration (the frameworks' `RouteShape::MethodCall` shape).
const HTTP_VERBS: &[&str] = &[
    "get", "post", "put", "patch", "delete", "head", "options", "all",
];

/// A server route declaration: `(verb, path, handler_name)`.
struct ServerRoute {
    verb: &'static str,
    path: String,
    handler: String,
}

/// A client call site: `(verb, path)` ??`verb` is `None` when the call does
/// not name one (e.g. a bare `fetch('/x')` matches any verb).
struct ClientSite {
    verb: Option<&'static str>,
    path: String,
}

/// Read a quoted literal, then the remaining argument (if any) from `rest`.
fn quoted_then_next(rest: &str) -> (Option<&str>, Option<&str>) {
    let value = quoted_attr(rest);
    let next = value.and_then(|v| {
        let idx = rest.find(v)?;
        let after = rest[idx + v.len()..].trim_start();
        // Skip the literal's closing quote.
        let after = match after.chars().next() {
            Some('"') | Some('\'') | Some('`') => &after[1..],
            _ => after,
        };
        after.trim_start().strip_prefix(',').map(|s| s.trim_start())
    });
    (value, next)
}

/// Collect server route declarations across the JS-family files:
/// `app.<verb>('path', handler)` / `router.<verb>('path', handler)` /
/// `-><verb>('path', handler)`. Only a **literal** path and a plain
/// identifier handler are read (a computed path / a non-identifier handler is
/// never guessed).
fn collect_server_routes(ctx: &SynthesisContext<'_>) -> Vec<ServerRoute> {
    let mut routes = Vec::new();
    for (_path, _language, content) in ctx.files {
        for line in content.lines() {
            for verb in HTTP_VERBS {
                for receiver in ["app.", "router.", "route.", "->"] {
                    let marker = format!("{receiver}{verb}(");
                    if let Some(pos) = line.find(&marker) {
                        let after = &line[pos + marker.len()..];
                        let (path, next) = quoted_then_next(after);
                        let path = match path {
                            Some(p) if !p.is_empty() => p.to_string(),
                            _ => continue,
                        };
                        // The handler is the 2nd argument: a plain identifier.
                        let handler = match next.and_then(|n| {
                            n.split(|c: char| !c.is_alphanumeric() && c != '_').next()
                        }) {
                            Some(h)
                                if !h.is_empty()
                                    && h.chars().next().unwrap().is_ascii_alphabetic() =>
                            {
                                h.to_string()
                            }
                            _ => continue,
                        };
                        routes.push(ServerRoute {
                            verb,
                            path,
                            handler,
                        });
                    }
                }
            }
        }
    }
    routes
}

/// A handler's candidates by name. Returns `None` for a tie (link nothing);
/// `Some((target, resolved))` otherwise (a unique match resolves; no match
/// leaves the edge unresolved).
fn resolve_handler(ctx: &SynthesisContext<'_>, name: &str) -> Option<(Option<String>, bool)> {
    let candidates = ctx.find_symbols(name);
    match candidates.len() {
        1 => Some((Some(candidates.into_iter().next().unwrap()), true)),
        0 => Some((None, false)),
        _ => None, // ambiguous: link nothing
    }
}

/// Collect client call sites: `fetch('path')` (verb unknown), `axios.<verb>
/// ('path')`, `$fetch('path')`, `ofetch('path')`, `.get('path')`, ...
fn collect_client_sites(content: &str) -> Vec<ClientSite> {
    let mut sites = Vec::new();
    for line in content.lines() {
        // `fetch('path')` / `$fetch('path')` / `ofetch('path')` ??verb unknown.
        for marker in [
            "fetch(",
            "$fetch(",
            "ofetch(",
            "ky(",
            "got(",
            "useFetch(",
            "useSWR(",
        ] {
            if let Some(pos) = line.find(marker) {
                if let Some(path) = quoted_attr(&line[pos + marker.len()..]) {
                    if !path.is_empty() {
                        sites.push(ClientSite {
                            verb: None,
                            path: path.to_string(),
                        });
                    }
                }
            }
        }
        // `<lib>.<verb>('path')` ??the verb names the method. A route
        // registration (`app.get`, `router.get`, `->get`, ...) is a server
        // route, not a client call, so its receiver is skipped.
        for verb in HTTP_VERBS {
            let marker = format!(".{verb}(");
            if let Some(pos) = line.find(&marker) {
                let before = &line[..pos];
                let receiver = before
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if before.ends_with("->")
                    || matches!(
                        receiver,
                        "app" | "router" | "route" | "server" | "http" | "express"
                    )
                {
                    continue; // a route registration, not a client call
                }
                if let Some(path) = quoted_attr(&line[pos + marker.len()..]) {
                    if !path.is_empty() {
                        sites.push(ClientSite {
                            verb: Some(verb),
                            path: path.to_string(),
                        });
                    }
                }
            }
        }
    }
    sites
}

/// The cross-tier HTTP channel: a client's `fetch('/api/x')` onto its own
/// server route. A client path matches a server route by exact path; when the
/// client names a verb it must equal the route's verb (a bare `fetch` matches
/// any). The target is the route's handler symbol (tie links nothing).
pub struct CrossTierSynthesizer;

impl LanguageSynthesizer for CrossTierSynthesizer {
    fn id(&self) -> &'static str {
        "cross-tier-http"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let routes = collect_server_routes(ctx);
        if routes.is_empty() {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, _language, content) in ctx.files {
            for (line_no, line) in content.lines().enumerate() {
                for site in collect_client_sites(line) {
                    // Match a server route by path; when the client names a
                    // verb it must equal the route's verb.
                    let matched: Vec<&ServerRoute> = routes
                        .iter()
                        .filter(|r| {
                            r.path == site.path
                                && (site.verb.is_none() || site.verb == Some(r.verb))
                        })
                        .collect();
                    // The distinct handlers the matched routes name. More than
                    // one is a route-level tie -> link nothing.
                    let mut handlers: std::collections::BTreeSet<&str> =
                        std::collections::BTreeSet::new();
                    for route in &matched {
                        handlers.insert(route.handler.as_str());
                    }
                    if handlers.len() > 1 {
                        continue; // ambiguous route: tie links nothing
                    }
                    let handler = handlers.iter().next().copied();
                    let Some((target, resolved)) = handler.and_then(|h| resolve_handler(ctx, h))
                    else {
                        continue; // no route, or a handler-symbol tie
                    };
                    let key = (site.path.clone(), target.clone().unwrap_or_default());
                    if !seen.insert(key) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: format!("{path}::http-client:{}:{}", site.path, matched[0].verb),
                        target,
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::BridgeStatic,
                        resolved,
                    });
                    let _ = line_no;
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Test-request channel: a Spring / Laravel test's request onto the route it
// reaches (the `testRequestEdges` pass). The source is the test method; the
// target is the route's handler. A test file is a `.java/.kt/.kts/.php` file
// whose path names a test/spec. Marker-driven, literal-only, tie-links-nothing.
// ---------------------------------------------------------------------------

/// Derive the HTTP verb from a request-client method name (RestTemplate /
/// Laravel `getJson` / a bare verb). `None` when the method names no verb.
fn derive_verb(method: &str) -> Option<&'static str> {
    let m = method.to_ascii_lowercase();
    if m.ends_with("json") {
        return match m.strip_suffix("json")? {
            "get" => Some("get"),
            "post" => Some("post"),
            "put" => Some("put"),
            "patch" => Some("patch"),
            "delete" => Some("delete"),
            "head" => Some("head"),
            "options" => Some("options"),
            _ => None,
        };
    }
    match m.as_str() {
        "get" | "getforentity" | "getobjectfor" | "getforlocation" => Some("get"),
        "post" | "postforentity" | "postforobject" | "postforlocation" => Some("post"),
        "put" => Some("put"),
        "delete" => Some("delete"),
        "patch" | "patchforobject" => Some("patch"),
        "head" => Some("head"),
        "options" => Some("options"),
        _ => None,
    }
}

/// A test file: a `.java/.kt/.kts/.php` file whose path names a test / spec.
fn is_test_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let ext = lower.ends_with(".java")
        || lower.ends_with(".kt")
        || lower.ends_with(".kts")
        || lower.ends_with(".php");
    ext && (lower.contains("test") || lower.contains("spec"))
}

/// Read the quoted literal argument at the call site `rest` (the text after
/// the method's `(`).
fn literal_arg(rest: &str) -> Option<&str> {
    quoted_attr(rest)
}

/// Collect test request sites from one line: `(verb, path)`. Covers
/// MockMvc (`perform(post("??))`, `mockMvc.post("??)`,
/// `request(HttpMethod.GET, "??)`), WebTestClient (`.get().uri("??)`),
/// RestTemplate / RestAssured (`<recv>.<method>("??)`), and Laravel
/// (`$this->postJson("??)`, `->get("??)`). Only a literal path is read.
fn collect_test_sites(line: &str) -> Vec<(Option<&'static str>, String)> {
    let mut sites: Vec<(Option<&'static str>, String)> = Vec::new();
    let test_verbs = ["get", "post", "put", "patch", "delete", "head", "options"];
    // MockMvc builder: `perform(post("??))` / `perform(get("??))`.
    if let Some(pos) = line.find("perform(") {
        let after = &line[pos + "perform(".len()..];
        for verb in &test_verbs {
            let marker = format!("{verb}(");
            if let Some(v) = after.find(&marker) {
                if let Some(path) = literal_arg(&after[v + marker.len()..]) {
                    if !path.is_empty() {
                        sites.push((Some(verb), path.to_string()));
                    }
                }
            }
        }
    }
    // MockMvc / RestAssured / RestTemplate: `<recv>.<method>("??)`.
    for method in [
        "getForEntity",
        "getForObject",
        "postForEntity",
        "postForObject",
        "patchForObject",
        "exchange",
        "getJson",
        "postJson",
        "putJson",
        "patchJson",
        "deleteJson",
        "headJson",
        "optionsJson",
        "get",
        "post",
        "put",
        "patch",
        "delete",
        "head",
        "options",
    ] {
        let marker = format!("{method}(");
        if let Some(pos) = line.rfind(&marker) {
            // The receiver (if any) must adjoin the method.
            let before = &line[..pos];
            let receiver = before
                .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            // A bare `get(` is a MockMvc builder only in a test (gated), so
            // accept it; a `->` (Laravel) or a `.` receiver both count.
            let is_call = receiver.is_empty()
                || before.ends_with('.')
                || before.ends_with("->")
                || before.ends_with("-> ");
            if is_call {
                if let Some(path) = literal_arg(&line[pos + marker.len()..]) {
                    if !path.is_empty() {
                        sites.push((derive_verb(method), path.to_string()));
                    }
                }
            }
        }
    }
    // MockMvc: `request(HttpMethod.GET, "??)`.
    for verb in &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
        let marker = format!("HttpMethod.{verb}");
        if let Some(pos) = line.find(&marker) {
            let after = &line[pos + marker.len()..];
            if let Some(comma) = after.find(',') {
                if let Some(path) = literal_arg(&after[comma + 1..]) {
                    if !path.is_empty() {
                        sites.push((
                            Some(match *verb {
                                "GET" => "get",
                                "POST" => "post",
                                "PUT" => "put",
                                "PATCH" => "patch",
                                "DELETE" => "delete",
                                "HEAD" => "head",
                                _ => "options",
                            }),
                            path.to_string(),
                        ));
                    }
                }
            }
        }
    }
    // WebTestClient: `.get().uri("??)` / `.post().uri("??)`.
    for verb in &test_verbs {
        let marker = format!("{verb}().uri(");
        if let Some(pos) = line.find(&marker) {
            if let Some(path) = literal_arg(&line[pos + marker.len()..]) {
                if !path.is_empty() {
                    sites.push((Some(verb), path.to_string()));
                }
            }
        }
    }
    sites
}

/// The test-request channel: a test's request onto the route it reaches. The
/// source is the test (the file, for a closure); the target is the route's
/// handler. Matched by path (+ verb when named); a route-level tie links
/// nothing; a handler-symbol tie links nothing.
pub struct TestRequestSynthesizer;

impl LanguageSynthesizer for TestRequestSynthesizer {
    fn id(&self) -> &'static str {
        "test-request"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let routes = collect_server_routes(ctx);
        if routes.is_empty() {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, _language, content) in ctx.files {
            if !is_test_file(path) {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                for (verb, site_path) in collect_test_sites(line) {
                    let matched: Vec<&ServerRoute> = routes
                        .iter()
                        .filter(|r| r.path == site_path && (verb.is_none() || verb == Some(r.verb)))
                        .collect();
                    let mut handlers: std::collections::BTreeSet<&str> =
                        std::collections::BTreeSet::new();
                    for route in &matched {
                        handlers.insert(route.handler.as_str());
                    }
                    if handlers.len() > 1 {
                        continue; // route-level tie: link nothing
                    }
                    let handler = handlers.iter().next().copied();
                    let Some((target, resolved)) = handler.and_then(|h| resolve_handler(ctx, h))
                    else {
                        continue;
                    };
                    let key = (site_path.clone(), target.clone().unwrap_or_default());
                    if !seen.insert(key) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: format!("{path}::test-request:{site_path}"),
                        target,
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::BridgeStatic,
                        resolved,
                    });
                }
                let _ = line_no;
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Batch 4 (W-3.1): JS/TS state & store family ??clean-room design port of the
// upstream state/store synthesis passes (redux-thunk, const-alias,
// object-registry, rtk-query, pinia-store, vuex-dispatch, jsx-render,
// closure-collection). Marker-driven, literal-only, tie-links-nothing.
// ---------------------------------------------------------------------------

pub struct ClosureCollectionSynthesizer;

impl LanguageSynthesizer for ClosureCollectionSynthesizer {
    fn id(&self) -> &'static str {
        "closure-collection"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        // field -> (file, line) dispatcher sites; field -> (file, line, arg)
        // registrar sites.
        let mut dispatchers: std::collections::BTreeMap<String, Vec<(String, usize)>> =
            std::collections::BTreeMap::new();
        let mut registrars: std::collections::BTreeMap<String, Vec<(String, usize, String)>> =
            std::collections::BTreeMap::new();
        for (path, language, content) in ctx.files {
            // Per-pass gate: the element-invocation is Swift/Kotlin
            // trailing-closure syntax, so only those languages contribute.
            if !matches!(language.as_str(), "swift" | "kotlin") {
                continue;
            }
            for (idx, line) in content.lines().enumerate() {
                // Dispatcher gate: `.forEach { $0( ` / `.forEach { it( `.
                for marker in [
                    "forEach { $0(",
                    "forEach { it(",
                    "forEach{$0(",
                    "forEach{it(",
                ] {
                    if let Some(pos) = line.find(marker) {
                        let head = line[..pos].trim_end_matches('.');
                        if let Some(field) = ident_before(head, head.len()) {
                            dispatchers
                                .entry(field.to_string())
                                .or_default()
                                .push((path.clone(), idx));
                        }
                    }
                }
                // Registrar: `<field>.append(<ident>)` / .add / .push / .insert.
                for verb in ["append(", "add(", "push(", "insert("] {
                    for pos in find_all_indices(line, verb) {
                        let before = &line[..pos];
                        if !before.ends_with('.') {
                            continue; // a keyword, not a method call
                        }
                        let head = &before[..before.len() - 1];
                        let Some(field) = ident_before(head, head.len()) else {
                            continue;
                        };
                        // The argument must be a plain identifier (literal-only:
                        // a computed value is never read).
                        let Some(arg) = ident_after(&line[pos + verb.len()..]) else {
                            continue;
                        };
                        registrars.entry(field.to_string()).or_default().push((
                            path.clone(),
                            idx,
                            arg.to_string(),
                        ));
                    }
                }
            }
        }
        // Gate: both sides must be present (a repo with no closure-collection
        // dispatch yields zero edges regardless of `.append` site count).
        if dispatchers.is_empty() || registrars.is_empty() {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (field, disps) in &dispatchers {
            let Some(regs) = registrars.get(field) else {
                continue;
            };
            if disps.len() > CC_FANOUT_CAP || regs.len() > CC_FANOUT_CAP {
                continue; // a too-generic field name
            }
            for (dfile, dline) in disps {
                for (rfile, _rline, arg) in regs {
                    // Self-skip: a dispatcher and its own registrar on the same
                    // site (a recursive append inside the iteration).
                    if dfile == rfile && dline == _rline {
                        continue;
                    }
                    let target = ctx.find_symbols(arg);
                    let (target, resolved) = match target.len() {
                        1 => (Some(target.into_iter().next().unwrap()), true),
                        0 => (None, false),
                        _ => continue, // a tie links nothing
                    };
                    let key = (
                        format!("{dfile}::closure-collection:{field}"),
                        target.clone().unwrap_or_default(),
                    );
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    edges.push(SynthesizedEdge {
                        source: key.0,
                        target,
                        kind: CodeEdgeKind::Calls,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Redux-thunk dispatch chain (upstream `thunkEdges`): a thunk constant is
// declared with `create(Async)Thunk(`; the `dispatch(Y(...))` calls inside it
// drive the chain forward. `Y` resolves preferring a thunk constant over an
// unrelated same-named function; a self-dispatch (a recursive thunk) is
// skipped; fan-out is capped per thunk.
// ---------------------------------------------------------------------------

const THUNK_FANOUT_CAP: usize = 24;

/// The declared name of a `const <name> = create(Async)Thunk(` line.
fn thunk_decl_name(line: &str) -> Option<&str> {
    for maker in ["createAsyncThunk(", "createThunk("] {
        if let Some(pos) = line.find(maker) {
            let before = line[..pos].trim_end();
            let Some(eq) = before.rfind('=') else {
                continue;
            };
            let head = before[..eq].trim_end();
            let Some(name) = ident_before(head, head.len()) else {
                continue;
            };
            let kw = head[..head.len() - name.len()].trim_end();
            if kw.ends_with("const") || kw.ends_with("let") || kw.ends_with("var") {
                return Some(name);
            }
        }
    }
    None
}

pub struct ReduxThunkSynthesizer;

impl LanguageSynthesizer for ReduxThunkSynthesizer {
    fn id(&self) -> &'static str {
        "redux-thunk"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        // Per-pass gate: collect thunk declarations across the JS family.
        let mut thunk_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (_path, language, content) in ctx.files {
            if !is_js_family(language) {
                continue;
            }
            for line in content.lines() {
                if let Some(name) = thunk_decl_name(line) {
                    thunk_names.insert(name.to_string());
                }
            }
        }
        if thunk_names.is_empty() {
            return Vec::new(); // a repo with no thunks yields zero edges
        }
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) {
                continue;
            }
            // Track the enclosing thunk (the nearest preceding declaration).
            let mut current: Option<&str> = None;
            let mut added = 0usize;
            for line in content.lines() {
                if let Some(name) = thunk_decl_name(line) {
                    current = Some(name);
                    added = 0;
                    continue;
                }
                for pos in find_all_indices(line, "dispatch(") {
                    let Some(y) = ident_after(&line[pos + "dispatch(".len()..]) else {
                        continue; // a computed dispatch is never read
                    };
                    if current == Some(y) {
                        continue; // self-dispatch (a recursive thunk)
                    }
                    if added >= THUNK_FANOUT_CAP {
                        continue;
                    }
                    let cands = ctx.find_symbols(y);
                    // Prefer a thunk constant over an unrelated same-named
                    // function; then a plain function/method.
                    let (target, resolved) = if thunk_names.contains(y) {
                        match cands.len() {
                            1 => (Some(cands.into_iter().next().unwrap()), true),
                            0 => (None, false),
                            _ => continue, // a tie links nothing
                        }
                    } else {
                        match resolve_by_kind(
                            ctx,
                            y,
                            &[
                                &[SymbolKind::Function],
                                &[SymbolKind::Method],
                                &[SymbolKind::Constant],
                            ],
                        ) {
                            Some(t) => t,
                            None => continue, // a tie links nothing
                        }
                    };
                    let key = (
                        format!("{path}::redux-thunk:{y}"),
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
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved,
                    });
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Const-alias hand-off (upstream `constAliasEdges`): a module-level value that
// hands a function on (`export const parse = marked;`, `const lexer =
// _Lexer.lex;`, `const x = a.f ?? b.g`). The initializer names the target(s);
// calling the value runs the named function, yet no call to it is written.
// Links the value to every function the initializer can hand on: a plain
// identifier, a dotted member, or each arm of a top-level `? :` / `??` / `||`
// chain. A call, an object/array/string/number opener, an arrow, and a
// not-a-binding word link nothing; the final segment must resolve to a
// function-shaped symbol (a name that ends on data links nothing); a tie
// links nothing.
// ---------------------------------------------------------------------------

/// How many arms a hand-off may have before it is no longer an alias a
/// person wrote.
const ALIAS_MAX_ARMS: usize = 8;

/// Push a non-empty trimmed arm.
fn push_arm(arms: &mut Vec<String>, cur: &[char]) {
    let s: String = cur.iter().collect();
    let s = s.trim();
    if !s.is_empty() {
        arms.push(s.to_string());
    }
}

/// The arms of an initializer: a plain name path, or the operands of a
/// top-level `??` / `||` chain / a `? :` conditional. None when the
/// initializer is a call, an arrow, or an object/array/string/number/new
/// opener (none of those is a name hand-off).
fn alias_arms(init: &str) -> Option<Vec<String>> {
    // Truncate an `as` / `satisfies` cast.
    let init = init
        .split(" as ")
        .next()
        .and_then(|s| s.split(" satisfies ").next())
        .unwrap_or(init)
        .trim();
    if init.is_empty() {
        return None;
    }
    if init.contains("=>") {
        return None; // an arrow hands on no name it writes
    }
    let first = init.chars().next().unwrap();
    if first.is_ascii_digit()
        || matches!(first, '{' | '[' | '"' | '\'' | '`')
        || init.starts_with("new ")
    {
        return None; // an object/array/string/number/new opener
    }
    if init.contains('(') || init.contains(')') {
        return None; // a call, not a name hand-off
    }
    // Split a top-level `??` / `||` chain and `? :` conditional arms
    // (not inside brackets).
    let chars: Vec<char> = init.chars().collect();
    let mut arms: Vec<String> = Vec::new();
    let mut cur: Vec<char> = Vec::new();
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '?' if depth == 0 && i + 1 < chars.len() && chars[i + 1] == '?' => {
                push_arm(&mut arms, &cur);
                cur.clear();
                i += 2;
                continue;
            }
            '?' if depth == 0 && i + 1 < chars.len() && chars[i + 1] != '.' => {
                // a `? :` conditional arm: find the top-level `:` that closes
                // the false arm.
                push_arm(&mut arms, &cur);
                cur.clear();
                let mut j = i + 1;
                let mut d = depth;
                let mut found = false;
                while j < chars.len() {
                    match chars[j] {
                        '(' | '[' | '{' => d += 1,
                        ')' | ']' | '}' => d -= 1,
                        ':' if d == 0 => {
                            found = true;
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if !found {
                    return None; // an unbalanced conditional is not an alias
                }
                cur.extend(chars[i + 1..j].iter());
                i = j + 1;
                continue;
            }
            '|' if depth == 0 && i + 1 < chars.len() && chars[i + 1] == '|' => {
                push_arm(&mut arms, &cur);
                cur.clear();
                i += 2;
                continue;
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    push_arm(&mut arms, &cur);
    if arms.is_empty() {
        return None;
    }
    Some(arms)
}

/// One dotted segment list of an arm; `None` when a segment is not a plain
/// identifier (a computed member is never read).
fn name_path_segments(arm: &str) -> Option<Vec<String>> {
    let segs: Vec<String> = arm
        .split(['.', '?'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if segs.len() > 3 || segs.is_empty() {
        return None;
    }
    for s in &segs {
        if !s.chars().all(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
    }
    Some(segs)
}

pub struct ConstAliasSynthesizer;

impl LanguageSynthesizer for ConstAliasSynthesizer {
    fn id(&self) -> &'static str {
        "const-alias"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !is_js_family(language) {
                continue;
            }
            for line in content.lines() {
                // `const <name> = <init>` (also let/var; an optional export).
                let body = match line.find('=') {
                    Some(eq) => {
                        let head = line[..eq].trim_end();
                        let Some(name) = ident_before(head, head.len()) else {
                            continue;
                        };
                        let kw = head[..head.len() - name.len()].trim();
                        let kw = kw.strip_prefix("export").unwrap_or(kw).trim();
                        if !matches!(kw, "const" | "let" | "var") {
                            continue;
                        }
                        (name, line[eq + 1..].trim_start())
                    }
                    None => continue,
                };
                let (name, init) = body;
                if NOT_A_BINDING.contains(&name) {
                    continue;
                }
                let Some(arms) = alias_arms(init) else {
                    continue;
                };
                let arms: Vec<String> = arms.into_iter().take(ALIAS_MAX_ARMS).collect();
                for arm in &arms {
                    let Some(segs) = name_path_segments(arm) else {
                        continue; // a computed member is never read
                    };
                    let last: &str = segs.last().unwrap().as_str();
                    if NOT_A_BINDING.contains(&last) {
                        continue;
                    }
                    if segs.len() == 1 {
                        // A bare name: it must be a unique, function-shaped
                        // binding (a name that is not a binding, or that
                        // ends on data, links nothing).
                        let cands = ctx.find_symbols(last);
                        if cands.len() != 1 {
                            continue; // a tie (or no binding) links nothing
                        }
                        let is_fn = ctx.symbols.values().any(|s| {
                            s.id == cands[0]
                                && matches!(s.kind, SymbolKind::Function | SymbolKind::Method)
                        });
                        if !is_fn {
                            continue; // a name that ends on data links nothing
                        }
                        let target = Some(cands[0].clone());
                        let resolved = true;
                        let key = (
                            format!("{path}::const-alias:{name}"),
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
                    } else {
                        // A dotted member: the receiver must be a real binding
                        // (unique; a tie links nothing; no binding -> the arm is
                        // not a hand-off) and the final segment must resolve to
                        // a function-shaped symbol (data links nothing).
                        let receiver: &str = segs[0].as_str();
                        if NOT_A_BINDING.contains(&receiver) {
                            continue;
                        }
                        let receiver_cands = ctx.find_symbols(receiver);
                        if receiver_cands.len() != 1 {
                            continue; // a tie (or no binding) links nothing
                        }
                        if last == receiver {
                            continue; // a self-member is not a hand-off
                        }
                        let cands = ctx.find_symbols(last);
                        if cands.len() != 1 {
                            continue; // a tie (or no binding) links nothing
                        }
                        let is_fn = ctx.symbols.values().any(|s| {
                            s.id == cands[0]
                                && matches!(s.kind, SymbolKind::Function | SymbolKind::Method)
                        });
                        if !is_fn {
                            continue; // a name that ends on data links nothing
                        }
                        let target = Some(cands[0].clone());
                        let resolved = true;
                        let key = (
                            format!("{path}::const-alias:{name}"),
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
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// Object-literal registry dispatch (upstream `registryEdges`): a registry maps
// string keys to handler symbols in an object literal (`commands = { [K]:
// Handler, ... }`), then dispatches by a runtime key (`new commands[key](...)`).
// Gated on a real object literal with >= REGISTRY_MIN_ENTRIES entries whose
// values are plain identifiers that resolve to callables (a `{ width: 5 }`
// literal resolves to nothing -> no edges); the same ref must be both a
// registry and a dispatch site; the target must be a callable (a function, or
// a class's execute-like entry method ??a data constant is never a target);
// fan-out is capped; minified bundles are skipped.
// ---------------------------------------------------------------------------

pub struct ObjectRegistrySynthesizer;
