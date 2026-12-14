//! B3 (P3, W-3.1) ??framework navigation / link synthesizers (clean-room design
//! port of upstream Track B's router link passes: `nextLinkEdges`,
//! `reactRouterLinkEdges`, `tanstackLinkEdges`, `vueRouterLinkEdges`,
//! `svelteKitLinkEdges`).
//!
//! These synthesizers are strictly additive and level-labeled (INV-11): they
//! emit `SynthesizedEdge`s that are never `static_exact`. A navigation /
//! markup link (`<Link>`, `<a>`, `<router-link>`) lowers to a `References`
//! edge (a `navigates` hop ??the graph edge-kind set has no dedicated
//! `navigates`), carrying the `BridgeStatic` level label.
//!
//! Design invariants preserved (verbatim behaviour from the existing Track B
//! bridge passes):
//! 1. **A tie links nothing** ??a route path that resolves to more than one
//!    candidate symbol yields no edge (an edge onto the wrong page is worse
//!    than none); a single candidate resolves; no candidate leaves the edge
//!    `unresolved` (never guessed).
//! 2. **Only literal destinations** ??a computed `href`/`to` (identifier,
//!    template hole, `?` query) is never read; only a quoted literal path is
//!    bridged.
//! 3. **Internal only** ??an external link (`http://`, `https://`, `//`,
//!    `mailto:`) is not a navigation into the app graph; it is skipped.
//! 4. **Framework disambiguation by import** ??`<Link to>` is shared by React
//!    Router and TanStack Router; the file's import names which one, and a
//!    file that imports neither leaves the link ambiguous (no edge).
//!
//! Gate: each synthesizer runs only on files whose language + framework import
//! (or SFC extension) indicates the framework, mirroring the upstream per-pass
//! `gate` (a pass whose input is provably empty is skipped).

use super::{LanguageSynthesizer, SynthesisContext, SynthesisLevel, SynthesizedEdge};
use crate::{CodeEdgeKind, Symbol, SymbolKind};

/// Extract a quoted literal attribute value (`href="..."` / `to="..."` /
/// `:to="..."`) from a line beginning (after the tag name) at `pos`.
/// Returns `None` for a computed value (identifier / template hole).
fn quoted_attr(rest: &str) -> Option<&str> {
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
fn is_internal_route(path: &str) -> bool {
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

/// Does the file import / reference the given framework (import-based gate)?
fn uses_framework(content: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| content.contains(m))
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

/// JS-family language gate (per-pass gate).
fn is_js_family(language: &str) -> bool {
    matches!(
        language,
        "javascript" | "typescript" | "jsx" | "tsx" | "mjs" | "cjs"
    )
}

/// A Vue SFC participates in the vue store/template passes.
fn is_vue_file(path: &str) -> bool {
    path.to_lowercase().ends_with(".vue")
}

/// Minified / generated bundle skip: an average line length above 200 is a
/// minified tell (pervasive `h[x](...)` + single-letter literals are a
/// false-positive minefield).
fn is_minified(content: &str) -> bool {
    let newlines = content.lines().count().max(1);
    content.len() / newlines > 200
}

/// The plain identifier immediately before position `pos` (None if absent or
/// digit-headed).
fn ident_before(line: &str, pos: usize) -> Option<&str> {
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
fn ident_after(rest: &str) -> Option<&str> {
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let id = &rest[..end];
    (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit())).then_some(id)
}

/// All zero-based indices of `needle` in `line`.
fn find_all_indices(line: &str, needle: &str) -> Vec<usize> {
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
fn resolve_by_kind(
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
const NOT_A_BINDING: &[&str] = &[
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
const CC_FANOUT_CAP: usize = 8;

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

const REGISTRY_MIN_ENTRIES: usize = 2;
const REGISTRY_FANOUT_CAP: usize = 40;
/// The class entry methods a registry dispatch may land on (upstream
/// `REGISTRY_CLASS_ENTRY`).
const REGISTRY_CLASS_ENTRY: &[&str] = &[
    "execute", "run", "handle", "perform", "process", "call", "apply", "dispatch",
];

/// A registry dispatch site: `(ref, chained)`.
struct RegistryDispatch {
    ref_name: String,
    chained: Option<String>,
}

/// Collect dispatch sites: `(new )?ref[ident](` / `ref[ident].method`.
fn collect_registry_dispatches(content: &str) -> Vec<RegistryDispatch> {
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
fn collect_registry_literals(content: &str) -> Vec<(String, Vec<String>)> {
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

pub struct ObjectRegistrySynthesizer;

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

/// The file name of a path (no directory part).
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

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

/// A bare identifier (a binding name), nothing more.
fn is_plain_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !s.chars().next().is_some_and(|c| c.is_ascii_digit())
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

/// The proxy role of a file name: `middleware` / `proxy`, else nothing.
fn proxy_base(name: &str) -> Option<&'static str> {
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
fn proxy_is_app_proxy(proxy_path: &str, files: &[(String, String, String)]) -> bool {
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
enum ProxyMatcher {
    All,
    Entries(Vec<String>),
    Invalid,
}

/// The balanced-brace span starting at `{` (strings respected).
fn read_brace_span(s: &str, at: usize) -> Option<&str> {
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
const LARAVEL_PER_FILE: usize = 200;
const ERLANG_FANOUT_CAP: usize = 24;
const GIN_TOTAL_CAP: usize = 40;
const GO_GRPC_CAP: usize = 40;
const GOFRAME_CAP: usize = 2000;
const GO_FUNC_FIELD_CAP: usize = 40;

/// Filenames that look tool-generated (port of `generated-detection.ts`).
fn is_generated_file(path: &str) -> bool {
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

/// goframe: pick one handler method for a route (controller / addon tiebreak).
fn goframe_select_handler<'a>(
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

fn at_line_start(out: &[u8], i: usize) -> bool {
    i == 0 || out.get(i.saturating_sub(1)) == Some(&b'\n')
}

fn line_starts_with(out: &[u8], i: usize, prefix: &[u8]) -> bool {
    if !at_line_start(out, i) {
        return false;
    }
    prefix
        .iter()
        .enumerate()
        .all(|(k, b)| out.get(i + k) == Some(b))
}

fn blank_range(out: &mut [u8], start: usize, end: usize) {
    let end = end.min(out.len());
    if start < end {
        for b in &mut out[start..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
}

fn blank_to_eol(out: &mut [u8], i: &mut usize) {
    let n = out.len();
    while *i < n && out[*i] != b'\n' {
        out[*i] = b' ';
        *i += 1;
    }
}

fn skip_string(out: &mut [u8], i: &mut usize, quote: u8, multi_line: bool) {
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
fn strip_comments(content: &str, lang: &str) -> String {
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

fn line_of(s: &str, idx: usize) -> usize {
    s[..idx.min(s.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

/// The innermost function/method whose range contains `line` (1-based) —
/// port of `synth-utils.enclosingFn`.
fn enclosing_fn<'a>(ctx: &'a SynthesisContext<'_>, file: &str, line: usize) -> Option<&'a Symbol> {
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
fn balanced_end(s: &str, open: usize) -> Option<usize> {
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
fn split_top_level(s: &str) -> Vec<&str> {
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
fn erlang_arity_at(s: &str, open: usize) -> Option<usize> {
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

fn file_content<'a>(files: &'a [(String, String, String)], path: &str) -> Option<&'a str> {
    files
        .iter()
        .find(|(p, _, _)| p == path)
        .map(|(_, _, c)| c.as_str())
}

// ---------------------------------------------------------------------------
// celery: `<name>.delay(…)` / `<name>.apply_async(…)` → the `@task`-decorated
// function the name declares.
// ---------------------------------------------------------------------------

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
                let targets: Vec<&Symbol> = set.as_slice().to_vec();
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

fn go_dir_of(path: &str) -> String {
    let norm = path.replace('\\', "/");
    match norm.rfind('/') {
        Some(i) => norm[..i].to_string(),
        None => String::new(),
    }
}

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

/// Generic top-level split on `sep` (port of the upstream `splitTopLevel`
/// with a configurable separator; the fixed `,` version above stays for
//  existing callers).
fn split_top_level_sep(s: &str, sep: char) -> Vec<&str> {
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
fn children_of<'a>(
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
fn decorator_tokens(lines: &[&str], line_start: u32) -> Vec<String> {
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

const MAX_CALLBACKS_PER_CHANNEL: usize = 40;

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

/// Resolve a handler name to a symbol id. Order: same-file Function/Method,
/// then a dotted full-name reference, then a globally-unique Function/Method.
/// A tie at any level links nothing.
fn route_handler(ctx: &SynthesisContext<'_>, file_id: &str, name: &str) -> Option<String> {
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
fn route_edge(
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

impl LanguageSynthesizer for FastifyRouteSynthesizer {
    fn id(&self) -> &'static str {
        "fastify-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let chain_re = regex::Regex::new(
            r#"\b(app|fastify|server)\.(get|post|put|delete|patch)\s*\(\s*['"]([^'"]+)['"]\s*,\s*([A-Za-z_$][\w$]*)"#,
        )
        .expect("fastify chain regex");
        let method_re =
            regex::Regex::new(r#"\bmethod:\s*['"](\w+)['"]"#).expect("fastify method regex");
        let url_re = regex::Regex::new(r#"\burl:\s*['"]([^'"]+)['"]"#).expect("fastify url regex");
        // A leading `(`/closure never names a readable handler; `[` and
        // `{` forms may still name one (`handler: [fn]`).
        let handler_re = regex::Regex::new(r#"\bhandler:\s*(?:\[\s*|\{\s*)?([A-Za-z_$][\w$]*)"#)
            .expect("fastify handler regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            if !uses_framework(
                content,
                &[
                    "require('fastify')",
                    "require(\"fastify\")",
                    "from 'fastify'",
                    "from \"fastify\"",
                    "fastify(",
                ],
            ) {
                continue;
            }
            let mut block: Option<(String, String, String)> = None;
            for line in content.lines() {
                for pm in chain_re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "fastify",
                        method.to_uppercase().as_str(),
                        url,
                        target,
                    );
                }
                if line.contains(".route(") && line.contains('{') {
                    block = Some((String::new(), String::new(), String::new()));
                }
                if let Some(b) = block.as_mut() {
                    if let Some(m) = method_re.captures(line) {
                        b.0 = m.get(1).map(|x| x.as_str()).unwrap_or("").to_string();
                    }
                    if let Some(u) = url_re.captures(line) {
                        b.1 = u.get(1).map(|x| x.as_str()).unwrap_or("").to_string();
                    }
                    if let Some(h) = handler_re.captures(line) {
                        b.2 = h.get(1).map(|x| x.as_str()).unwrap_or("").to_string();
                    }
                    // The block closes on a line ending in `}` or `})`
                    // (a bare closure body line finalizes it early with
                    // an empty handler, which is the correct unresolved
                    // outcome).
                    let trimmed = line.trim_end();
                    if (trimmed.ends_with('}')
                        || trimmed.ends_with("})")
                        || trimmed.ends_with("};"))
                        && !line.contains(".route(")
                    {
                        let (m, u, h) = block.take().unwrap();
                        if !u.is_empty() {
                            let target = if h.is_empty() {
                                None
                            } else {
                                route_handler(ctx, path, &h)
                            };
                            let method = m.to_uppercase();
                            route_edge(
                                &mut edges,
                                &mut seen,
                                path,
                                "fastify",
                                if method.is_empty() { "*" } else { &method },
                                &u,
                                target,
                            );
                        }
                    }
                }
            }
        }
        edges
    }
}

/// Koa (via koa-router): `router.get('/users', handler)`.
pub struct KoaRouterSynthesizer;

impl LanguageSynthesizer for KoaRouterSynthesizer {
    fn id(&self) -> &'static str {
        "koa-router-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(router|routes|app)\.(get|post|put|delete|patch)\s*\(\s*['"]([^'"]+)['"]\s*,\s*([A-Za-z_$][\w$]*)"#,
        )
        .expect("koa router regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            if !uses_framework(
                content,
                &[
                    "require('koa-router')",
                    "require(\"koa-router\")",
                    "from 'koa-router'",
                    "from \"koa-router\"",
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
                        "koa",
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

/// Next.js API routes: `app/api/<...>/route.ts` exports the HTTP verbs
/// (`export async function GET` / `export const POST = ...`). The route
/// node comes from the file path; an arrow-function export is anonymous
/// and stays unresolved.
pub struct NextApiRouteSynthesizer;

impl LanguageSynthesizer for NextApiRouteSynthesizer {
    fn id(&self) -> &'static str {
        "next-api-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let fn_re =
            regex::Regex::new(r"\bexport\s+(?:async\s+)?function\s+(GET|POST|PUT|DELETE|PATCH)\b")
                .expect("next api function regex");
        let const_re =
            regex::Regex::new(r"\bexport\s+(?:async\s+)?const\s+(GET|POST|PUT|DELETE|PATCH)\s*=")
                .expect("next api const regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            let norm = path.replace('\\', "/");
            let file = norm.rsplit('/').next().unwrap_or("");
            if !matches!(file, "route.ts" | "route.tsx" | "route.js" | "route.jsx") {
                continue;
            }
            if !norm.contains("/api/") && !norm.ends_with("/api") {
                continue;
            }
            if !matches!(language.as_str(), "javascript" | "typescript") {
                continue;
            }
            let mut url = norm.rsplit("/api/").next().unwrap_or("");
            for suffix in ["/route.ts", "/route.tsx", "/route.js", "/route.jsx"] {
                if let Some(stripped) = url.strip_suffix(suffix) {
                    url = stripped;
                }
            }
            for line in content.lines() {
                for pm in fn_re.captures_iter(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, method);
                    route_edge(&mut edges, &mut seen, path, "next-api", method, url, target);
                }
                for pm in const_re.captures_iter(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                    // `export const POST = (req) => ...` is anonymous: no
                    // readable handler name (never guessed).
                    route_edge(&mut edges, &mut seen, path, "next-api", method, url, None);
                }
            }
        }
        edges
    }
}

/// Sinatra: `get '/users' => 'Users#show'` (dotted) or
/// `get '/users' do ... end` (inline block — an anonymous handler, so the
/// route node stays unresolved).
pub struct SinatraRouteSynthesizer;

impl LanguageSynthesizer for SinatraRouteSynthesizer {
    fn id(&self) -> &'static str {
        "sinatra-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(get|post|put|delete|patch)\s+['"]([^'"]+)['"](?:\s*=>\s*['"]([A-Za-z_][\w.#]*)['"])?"#,
        )
        .expect("sinatra route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "ruby" {
                continue;
            }
            if !uses_framework(
                content,
                &[
                    "require 'sinatra'",
                    "require \"sinatra\"",
                    "require 'sinatra/base'",
                    "Sinatra::Base",
                ],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    // `Users#show` -> `Users.show` (dotted reference).
                    let target = pm.get(3).and_then(|d| {
                        let name = d.as_str().replace('#', ".");
                        route_handler(ctx, path, &name)
                    });
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "sinatra",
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

/// Chi (Go): `r.Get("/users", handler)` /
/// `r.Method(http.MethodGet, "/users", handler)`.
pub struct ChiRouteSynthesizer;

impl LanguageSynthesizer for ChiRouteSynthesizer {
    fn id(&self) -> &'static str {
        "chi-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let chain_re = regex::Regex::new(
            r#"\b(r|router|mux)\.(Get|Post|Put|Delete|Patch)\s*\(\s*["']([^"']*)["']\s*,\s*(\w+)\b"#,
        )
        .expect("chi chain regex");
        let method_re = regex::Regex::new(
            r#"\b(r|router|mux)\.Method\(\s*http\.Method(Get|Post|Put|Delete|Patch)\s*,\s*["']([^"']*)["']\s*,\s*(\w+)\b"#,
        )
        .expect("chi method regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "go" {
                continue;
            }
            if !uses_framework(
                content,
                &["github.com/go-chi/chi", "chi.NewRouter()", "chi.NewMux()"],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in chain_re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    let method = method.to_uppercase();
                    route_edge(&mut edges, &mut seen, path, "chi", &method, url, target);
                }
                for pm in method_re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    let method = method.to_uppercase();
                    route_edge(&mut edges, &mut seen, path, "chi", &method, url, target);
                }
            }
        }
        edges
    }
}

/// Echo (Go): `e.GET("/users", handler)`.
pub struct EchoRouteSynthesizer;

impl LanguageSynthesizer for EchoRouteSynthesizer {
    fn id(&self) -> &'static str {
        "echo-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(e|app|router|echo)\.(GET|POST|PUT|DELETE|PATCH)\s*\(\s*["']([^"']*)["']\s*,\s*(\w+)\b"#,
        )
        .expect("echo route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "go" {
                continue;
            }
            if !uses_framework(
                content,
                &["github.com/labstack/echo", "echo.New()", "echo.Start("],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(&mut edges, &mut seen, path, "echo", method, url, target);
                }
            }
        }
        edges
    }
}

/// Gin (Go) route registration: `r.GET("/users", handler)` — the
/// middleware-chain pass (batch 6) covers `r.Use(...)`; this pass covers
/// the route table.
pub struct GinRouteSynthesizer;

impl LanguageSynthesizer for GinRouteSynthesizer {
    fn id(&self) -> &'static str {
        "gin-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(r|c|router)\.(GET|POST|PUT|DELETE|PATCH)\s*\(\s*["']([^"']*)["']\s*,\s*(\w+)\b"#,
        )
        .expect("gin route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "go" {
                continue;
            }
            if !uses_framework(
                content,
                &["github.com/gin-gonic/gin", "gin.Default()", "gin.New()"],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let url = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let handler = pm.get(4).map(|m| m.as_str()).unwrap_or("");
                    let target = route_handler(ctx, path, handler);
                    route_edge(&mut edges, &mut seen, path, "gin", method, url, target);
                }
            }
        }
        edges
    }
}

/// Actix Web (Rust): `web::scope("/api").route("/users", web::post().to(users::create))`
/// — the `scope` and `resource` forms share the `.route(...)` shape. The
/// handler path's `::` is normalized to `.` for `route_handler`.
pub struct ActixWebRouteSynthesizer;

impl LanguageSynthesizer for ActixWebRouteSynthesizer {
    fn id(&self) -> &'static str {
        "actix-web-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let scope_re = regex::Regex::new(r#"web::scope\(\s*["']([^"']*)["']\s*\)"#)
            .expect("actix scope regex");
        let resource_re = regex::Regex::new(r#"web::resource\(\s*["']([^"']*)["']\s*\)"#)
            .expect("actix resource regex");
        let url_route_re = regex::Regex::new(
            r#"\.route\(\s*["']([^"']*)["']\s*,\s*web::(get|post|put|delete|patch)\(\)\s*\.to\(\s*([\w:]+)"#,
        )
        .expect("actix url route regex");
        let verb_route_re = regex::Regex::new(
            r#"\.route\(\s*web::(get|post|put|delete|patch)\(\)\s*\.to\(\s*([\w:]+)"#,
        )
        .expect("actix verb route regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "rust" {
                continue;
            }
            if !uses_framework(content, &["actix_web", "actix-web"]) {
                continue;
            }
            for line in content.lines() {
                let scope = scope_re
                    .captures(line)
                    .and_then(|m| m.get(1))
                    .map(|m| m.as_str().to_string());
                let resource = resource_re
                    .captures(line)
                    .and_then(|m| m.get(1))
                    .map(|m| m.as_str().to_string());
                if let Some(pm) = url_route_re.captures(line) {
                    let mut url = String::new();
                    if let Some(s) = &scope {
                        url.push_str(s);
                    }
                    url.push_str(pm.get(1).unwrap().as_str());
                    let method = pm.get(2).unwrap().as_str().to_uppercase();
                    let handler = pm.get(3).unwrap().as_str().replace("::", ".");
                    let target = route_handler(ctx, path, &handler);
                    route_edge(&mut edges, &mut seen, path, "actix", &method, &url, target);
                } else if let Some(pm) = verb_route_re.captures(line) {
                    // `web::resource("/x").route(web::post().to(h))` — the URL
                    // comes from the resource registration on the same line.
                    let url = resource.unwrap_or_default();
                    if url.is_empty() {
                        continue;
                    }
                    let method = pm.get(1).unwrap().as_str().to_uppercase();
                    let handler = pm.get(2).unwrap().as_str().replace("::", ".");
                    let target = route_handler(ctx, path, &handler);
                    route_edge(&mut edges, &mut seen, path, "actix", &method, &url, target);
                }
            }
        }
        edges
    }
}

/// Rocket (Rust): `#[get("/users")]` above `fn list_users(...)`. The route
/// node comes from the attribute; the handler is the function on the next
/// significant line if that is a function, otherwise the route stays
/// unresolved (never guessed).
pub struct RocketRouteSynthesizer;

impl LanguageSynthesizer for RocketRouteSynthesizer {
    fn id(&self) -> &'static str {
        "rocket-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"#\[(get|post|put|patch|delete|link|options|head)\(\s*["']([^"']*)["']\s*\)\]"#,
        )
        .expect("rocket route regex");
        let fn_re = regex::Regex::new(r"^\s*(?:pub\s+)?fn\s+(\w+)").expect("rocket fn regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "rust" {
                continue;
            }
            if !uses_framework(content, &["use rocket", "rocket::"]) {
                continue;
            }
            let lines: Vec<&str> = content.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if let Some(pm) = re.captures(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("").to_uppercase();
                    let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let mut target = None;
                    for next in lines.iter().skip(i + 1) {
                        let trimmed = next.trim();
                        if trimmed.is_empty() || trimmed.starts_with('#') {
                            continue;
                        }
                        if let Some(fm) = fn_re.captures(trimmed) {
                            let handler = fm.get(1).unwrap().as_str();
                            target = route_handler(ctx, path, handler);
                        }
                        break;
                    }
                    route_edge(&mut edges, &mut seen, path, "rocket", &method, url, target);
                }
            }
        }
        edges
    }
}

/// Laravel (PHP) route registration: `Route::get('/users', [UserController::class, 'show'])`
/// and the string form `Route::get('/users', 'UserController@show')`. A
/// `function ()` closure is an anonymous handler — the route stays
/// unresolved (never guessed).
pub struct LaravelRouteSynthesizer;

impl LanguageSynthesizer for LaravelRouteSynthesizer {
    fn id(&self) -> &'static str {
        "laravel-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"Route::(get|post|put|delete|patch)\(\s*["']([^"']*)["']\s*,\s*(\[[^\]]*\]|["'][^"']*["']|function\b)"#,
        )
        .expect("laravel route regex");
        let array_re = regex::Regex::new(r#"["']?([\w\\]+)::class["']?\s*,\s*["'](\w+)["']"#)
            .expect("laravel array handler regex");
        let string_re =
            regex::Regex::new(r#"["']([\w\\]+)@(\w+)["']"#).expect("laravel string handler regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "php" {
                continue;
            }
            if !uses_framework(
                content,
                &[
                    "Illuminate\\",
                    "Route::get(",
                    "Route::post(",
                    "Route::put(",
                    "Route::delete(",
                    "Route::patch(",
                ],
            ) {
                continue;
            }
            for line in content.lines() {
                for pm in re.captures_iter(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("").to_uppercase();
                    let url = pm.get(2).map(|m| m.as_str()).unwrap_or("");
                    let handler_arg = pm.get(3).map(|m| m.as_str()).unwrap_or("");
                    let target = if handler_arg.starts_with('[') {
                        array_re.captures(handler_arg).and_then(|m| {
                            let name = format!("{}.{}", m.get(1)?.as_str(), m.get(2)?.as_str());
                            route_handler(ctx, path, &name)
                        })
                    } else if handler_arg.starts_with("function") {
                        // anonymous closure
                        None
                    } else {
                        string_re.captures(handler_arg).and_then(|m| {
                            let name = format!("{}.{}", m.get(1)?.as_str(), m.get(2)?.as_str());
                            route_handler(ctx, path, &name)
                        })
                    };
                    route_edge(&mut edges, &mut seen, path, "laravel", &method, url, target);
                }
            }
        }
        edges
    }
}

/// Spring MVC (Java): `@Controller`/`@RestController` classes whose methods
/// carry `@GetMapping`/`@PostMapping`/`@PutMapping`/`@DeleteMapping`/
/// `@PatchMapping`/`@RequestMapping`. As with the NestJS pass, the route
/// node's URL is the handler method name and the route links to the
/// method symbol itself.
pub struct SpringMvcRouteSynthesizer;

impl LanguageSynthesizer for SpringMvcRouteSynthesizer {
    fn id(&self) -> &'static str {
        "spring-mvc-route-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        const HTTP_DECORATORS: &[&str] = &[
            "GetMapping",
            "PostMapping",
            "PutMapping",
            "DeleteMapping",
            "PatchMapping",
            "RequestMapping",
        ];
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "java" {
                continue;
            }
            if !uses_framework(
                content,
                &["@RestController", "@Controller", "org.springframework"],
            ) {
                continue;
            }
            let lines: Vec<&str> = content.lines().collect();
            for class in ctx.symbols.values() {
                if class.kind != SymbolKind::Class || class.definition.file_id != *path {
                    continue;
                }
                let class_decorators = decorator_tokens(&lines, class.definition.line_start);
                let is_controller = class_decorators
                    .iter()
                    .any(|t| t == "Controller" || t == "RestController");
                if !is_controller {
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
                        decorator.trim_end_matches("Mapping").to_uppercase()
                    };
                    route_edge(
                        &mut edges,
                        &mut seen,
                        path,
                        "spring-mvc",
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

/// Phoenix (Elixir) router: `get "/users", UserController, :index`,
/// optionally inside `scope "/api" do ... end`. `resources "/users", X`
/// (and `resource`) expand to many routes with no single readable
/// handler — the node stays unresolved (never guessed).
pub struct PhoenixRouterSynthesizer;

impl LanguageSynthesizer for PhoenixRouterSynthesizer {
    fn id(&self) -> &'static str {
        "phoenix-router-edges"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let re = regex::Regex::new(
            r#"\b(get|post|put|delete|patch|options|head)\s+["']([^"']*)["']\s*,\s*(\w+)\s*,\s*:(\w+)"#,
        )
        .expect("phoenix route regex");
        let resources_re = regex::Regex::new(r#"\bresources?\s+["']([^"']*)["']\s*,\s*(\w+)"#)
            .expect("phoenix resources regex");
        let scope_re =
            regex::Regex::new(r#"\bscope\s+["']([^"']*)["']\s+do\b"#).expect("phoenix scope regex");
        let mut edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, language, content) in ctx.files {
            if language != "elixir" {
                continue;
            }
            if !uses_framework(content, &["use Phoenix.Router", "Phoenix.Router"]) {
                continue;
            }
            let mut scopes: Vec<String> = Vec::new();
            for line in content.lines() {
                if let Some(sm) = scope_re.captures(line) {
                    scopes.push(sm.get(1).map(|m| m.as_str()).unwrap_or("").to_string());
                    continue;
                }
                if line.trim() == "end" {
                    scopes.pop();
                    continue;
                }
                let prefix: String = scopes.concat();
                for pm in re.captures_iter(line) {
                    let method = pm.get(1).map(|m| m.as_str()).unwrap_or("").to_uppercase();
                    let url = format!("{}{}", prefix, pm.get(2).map(|m| m.as_str()).unwrap_or(""));
                    let handler = format!(
                        "{}.{}",
                        pm.get(3).map(|m| m.as_str()).unwrap_or(""),
                        pm.get(4).map(|m| m.as_str()).unwrap_or("")
                    );
                    let target = route_handler(ctx, path, &handler);
                    route_edge(
                        &mut edges, &mut seen, path, "phoenix", &method, &url, target,
                    );
                }
                for pm in resources_re.captures_iter(line) {
                    let url = format!("{}{}", prefix, pm.get(1).map(|m| m.as_str()).unwrap_or(""));
                    route_edge(&mut edges, &mut seen, path, "phoenix", "*", &url, None);
                }
            }
        }
        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodeLocation, Resolution, Symbol, SymbolKind};
    use std::collections::BTreeMap;

    fn symbol(id: &str, name: &str, language: &str) -> Symbol {
        Symbol {
            id: id.to_string(),
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            definition: CodeLocation {
                file_id: "f".to_string(),
                revision: "r".to_string(),
                line_start: 1,
                line_end: 1,
                qualified_name: None,
            },
            language: language.to_string(),
            resolution: Resolution::Resolved,
            signature: None,
            visibility: None,
            evidence_ids: vec![],
        }
    }

    fn run(
        synthesizer: &dyn LanguageSynthesizer,
        symbols: Vec<Symbol>,
        files: Vec<(&str, &str, &str)>,
    ) -> Vec<SynthesizedEdge> {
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
        synthesizer.synthesize(&ctx)
    }

    #[test]
    fn next_link_internal_resolves_to_route() {
        let edges = run(
            &NextLinkSynthesizer,
            vec![symbol("route:/users", "/users", "typescript")],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link href=\"/users\">",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::References
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("route:/users")
            }),
            "expected a resolved next-link navigation edge: {edges:?}"
        );
    }

    #[test]
    fn next_link_external_is_skipped() {
        let edges = run(
            &NextLinkSynthesizer,
            vec![symbol("route:/x", "/x", "typescript")],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link href=\"https://example.com/x\">",
            )],
        );
        assert!(
            edges.is_empty(),
            "an external link must not bridge into the app graph: {edges:?}"
        );
    }

    #[test]
    fn react_router_link_resolves() {
        let edges = run(
            &ReactRouterLinkSynthesizer,
            vec![symbol("route:/dash", "/dash", "typescript")],
            vec![(
                "src/nav.tsx",
                "typescript",
                "import { Link } from 'react-router-dom'\n<Link to=\"/dash\">",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("route:/dash") && e.resolved),
            "expected a resolved react-router navigation edge: {edges:?}"
        );
    }

    #[test]
    fn tanstack_wins_the_link_to_collision() {
        // The file imports TanStack Router: `<Link to>` belongs to TanStack,
        // not React Router ??the React Router pass must stay silent.
        let content = "import { Link } from '@tanstack/react-router'\nimport { Link as RRL } from 'react-router-dom'\n<Link to=\"/t\">";
        let rr = run(
            &ReactRouterLinkSynthesizer,
            vec![symbol("route:/t", "/t", "typescript")],
            vec![("src/t.tsx", "typescript", content)],
        );
        assert!(
            rr.is_empty(),
            "react-router pass must yield to tanstack: {rr:?}"
        );
        let ts = run(
            &TanstackLinkSynthesizer,
            vec![symbol("route:/t", "/t", "typescript")],
            vec![("src/t.tsx", "typescript", content)],
        );
        assert!(
            ts.iter()
                .any(|e| e.target.as_deref() == Some("route:/t") && e.resolved),
            "tanstack pass must resolve the <Link to>: {ts:?}"
        );
    }

    #[test]
    fn vue_router_link_resolves() {
        let edges = run(
            &VueRouterLinkSynthesizer,
            vec![symbol("route:/home", "/home", "vue")],
            vec![(
                "src/Home.vue",
                "vue",
                "<template>\n  <router-link to=\"/home\">home</router-link>\n</template>",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("route:/home") && e.resolved),
            "expected a resolved vue-router navigation edge: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_internal_a_resolves() {
        let edges = run(
            &SvelteKitLinkSynthesizer,
            vec![symbol("route:/about", "/about", "svelte")],
            vec![("src/Nav.svelte", "svelte", "<a href=\"/about\">About</a>")],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("route:/about") && e.resolved),
            "expected a resolved sveltekit navigation edge: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_yields_to_react_router() {
        // A `.svelte` file that imports react-router is React Router's, not
        // SvelteKit's ??the SvelteKit pass stays silent.
        let edges = run(
            &SvelteKitLinkSynthesizer,
            vec![symbol("route:/x", "/x", "svelte")],
            vec![(
                "src/X.svelte",
                "svelte",
                "import { Link } from 'react-router-dom'\n<a href=\"/x\">",
            )],
        );
        assert!(
            edges.is_empty(),
            "sveltekit pass must yield to react-router: {edges:?}"
        );
    }

    #[test]
    fn a_tie_links_nothing() {
        // Two symbols share the route path -> ambiguous -> no edge (never
        // guessed; an edge onto the wrong page is worse than none).
        let edges = run(
            &NextLinkSynthesizer,
            vec![
                symbol("route:/dup", "/dup", "typescript"),
                symbol("route:/dup2", "/dup", "typescript"),
            ],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link href=\"/dup\">",
            )],
        );
        assert!(
            edges.is_empty(),
            "a route shared by several symbols must link nothing: {edges:?}"
        );
    }

    #[test]
    fn an_unmatched_route_is_unresolved_not_guessed() {
        let edges = run(
            &NextLinkSynthesizer,
            vec![],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link href=\"/nowhere\">",
            )],
        );
        // No candidate symbol: the edge is emitted but unresolved (never a
        // guess at a target).
        assert!(
            edges.iter().all(|e| !e.resolved && e.target.is_none()),
            "an unmatched route must stay unresolved: {edges:?}"
        );
    }

    #[test]
    fn a_computed_destination_is_never_read() {
        let edges = run(
            &NextLinkSynthesizer,
            vec![symbol("route:/x", "/x", "typescript")],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link :href=\"buildHref()\">",
            )],
        );
        // `:href` with a non-literal (a call) ??`quoted_attr` requires a quoted
        // literal; `buildHref()` is not one, so no edge.
        assert!(
            edges.is_empty(),
            "a computed destination must not be guessed: {edges:?}"
        );
    }

    #[test]
    fn inv11_synth_edges_are_never_static_exact() {
        // INV-11: a synthesized edge is never `static_exact` ??a resolved
        // destination is `static_possible`, an unresolved one is `unresolved`.
        let edges = run(
            &NextLinkSynthesizer,
            vec![symbol("route:/x", "/x", "typescript")],
            vec![(
                "app/page.tsx",
                "typescript",
                "import Link from 'next/link'\n<Link href=\"/x\">",
            )],
        );
        assert!(
            edges
                .iter()
                .all(|e| e.resolution() != crate::EdgeResolution::StaticExact),
            "a synthesized edge must never be static_exact: {edges:?}"
        );
    }

    #[test]
    fn cross_tier_client_fetch_bridges_to_server_route_handler() {
        // `fetch('/api/users')` (client) onto `app.get('/api/users', getUser)`
        // (server) -> a `Calls` edge (client->server) to the handler symbol.
        let edges = run(
            &CrossTierSynthesizer,
            vec![symbol("fn:getUser", "getUser", "typescript")],
            vec![
                ("server.ts", "typescript", "app.get('/api/users', getUser)"),
                ("client.ts", "typescript", "fetch('/api/users')"),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:getUser")
            }),
            "expected a resolved cross-tier http edge: {edges:?}"
        );
    }

    #[test]
    fn cross_tier_verb_must_match() {
        // A client `axios.post('/api/users')` must not bridge to a route
        // registered as `app.get('/api/users', ...)`.
        let edges = run(
            &CrossTierSynthesizer,
            vec![symbol("fn:getUser", "getUser", "typescript")],
            vec![
                ("server.ts", "typescript", "app.get('/api/users', getUser)"),
                ("client.ts", "typescript", "axios.post('/api/users')"),
            ],
        );
        assert!(
            edges.is_empty(),
            "a client verb must match the route verb: {edges:?}"
        );
    }

    #[test]
    fn cross_tier_axios_post_bridges_to_post_route() {
        let edges = run(
            &CrossTierSynthesizer,
            vec![symbol("fn:createUser", "createUser", "typescript")],
            vec![
                (
                    "server.ts",
                    "typescript",
                    "app.post('/api/users', createUser)",
                ),
                ("client.ts", "typescript", "axios.post('/api/users')"),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:createUser") && e.resolved),
            "a matching-verb client call should bridge: {edges:?}"
        );
    }

    #[test]
    fn cross_tier_no_route_yields_nothing() {
        // A client call with no matching server route is never guessed.
        let edges = run(
            &CrossTierSynthesizer,
            vec![symbol("fn:other", "other", "typescript")],
            vec![
                ("server.ts", "typescript", "app.get('/api/other', other)"),
                ("client.ts", "typescript", "fetch('/api/missing')"),
            ],
        );
        assert!(
            edges.is_empty(),
            "no matching route must not be guessed: {edges:?}"
        );
    }

    #[test]
    fn cross_tier_route_tie_links_nothing() {
        // Two distinct handlers for the same path -> route-level tie -> no edge.
        let edges = run(
            &CrossTierSynthesizer,
            vec![
                symbol("fn:a", "a", "typescript"),
                symbol("fn:b", "b", "typescript"),
            ],
            vec![
                (
                    "server.ts",
                    "typescript",
                    "app.get('/api/x', a)\nrouter.get('/api/x', b)",
                ),
                ("client.ts", "typescript", "fetch('/api/x')"),
            ],
        );
        assert!(
            edges.is_empty(),
            "a route shared by several handlers must link nothing: {edges:?}"
        );
    }

    #[test]
    fn test_request_mockmvc_perform_bridges_to_route() {
        // Spring MockMvc `mockMvc.perform(post("/owners/new"))` onto the route
        // `app.post("/owners/new", createOwner)` -> a `Calls` edge to the handler.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:createOwner", "createOwner", "java")],
            vec![
                (
                    "OwnerController.java",
                    "java",
                    "app.post('/owners/new', createOwner)",
                ),
                (
                    "OwnerControllerTest.java",
                    "java",
                    "mockMvc.perform(post(\"/owners/new\"))",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:createOwner")
            }),
            "expected a resolved test-request edge: {edges:?}"
        );
    }

    #[test]
    fn test_request_laravel_post_json_bridges() {
        // Laravel `$this->postJson('api/me', ??` onto `app.post('api/me', handler)`.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:me", "me", "php")],
            vec![
                ("routes.php", "php", "app.post('api/me', me)"),
                ("ApiTest.php", "php", "$this->postJson('api/me', [])"),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:me") && e.resolved),
            "expected a resolved laravel test-request edge: {edges:?}"
        );
    }

    #[test]
    fn test_request_resttemplate_get_for_entity_bridges() {
        // `restTemplate.getForEntity("/api/users", ??` onto `app.get("/api/users", ??`.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:listUsers", "listUsers", "java")],
            vec![
                (
                    "UserController.java",
                    "java",
                    "app.get('/api/users', listUsers)",
                ),
                (
                    "UserClientTest.java",
                    "java",
                    "restTemplate.getForEntity(\"/api/users\", String.class)",
                ),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:listUsers") && e.resolved),
            "expected a resolved rest-template test-request edge: {edges:?}"
        );
    }

    #[test]
    fn test_request_non_test_file_is_ignored() {
        // A non-test `.java` file (no test/spec in the path) is not scanned.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:createOwner", "createOwner", "java")],
            vec![
                (
                    "OwnerController.java",
                    "java",
                    "app.post('/owners/new', createOwner)",
                ),
                (
                    "OwnerService.java",
                    "java",
                    "mockMvc.perform(post(\"/owners/new\"))",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a non-test file must not be scanned: {edges:?}"
        );
    }

    #[test]
    fn test_request_route_tie_links_nothing() {
        // Two distinct handlers for the path the test reaches -> tie -> no edge.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:a", "a", "java"), symbol("fn:b", "b", "java")],
            vec![
                (
                    "Controller.java",
                    "java",
                    "app.get('/api/x', a)\nrouter.get('/api/x', b)",
                ),
                (
                    "ControllerTest.java",
                    "java",
                    "mockMvc.perform(get(\"/api/x\"))",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a route shared by several handlers must link nothing: {edges:?}"
        );
    }
    /// A symbol with an explicit kind (the plain `symbol` helper is Function).
    fn symbol_kind(id: &str, name: &str, language: &str, kind: SymbolKind) -> Symbol {
        let mut s = symbol(id, name, language);
        s.kind = kind;
        s
    }

    fn symbol_in(id: &str, name: &str, language: &str, kind: SymbolKind, file_id: &str) -> Symbol {
        let mut s = symbol_kind(id, name, language, kind);
        s.definition.file_id = file_id.to_string();
        s
    }

    /// A symbol with explicit 1-based line span (the plain helpers use 1/1).
    fn symbol_at(
        id: &str,
        name: &str,
        language: &str,
        kind: SymbolKind,
        file_id: &str,
        line_start: u32,
        line_end: u32,
    ) -> Symbol {
        let mut s = symbol_in(id, name, language, kind, file_id);
        s.definition.line_start = line_start;
        s.definition.line_end = line_end;
        s
    }

    fn with_qn(mut s: Symbol, qn: &str) -> Symbol {
        s.qualified_name = qn.to_string();
        s
    }

    fn with_sig(mut s: Symbol, sig: &str) -> Symbol {
        s.signature = Some(sig.to_string());
        s
    }

    // ---- W-3.1 batch 4: JS/TS state & store family ---------------------

    #[test]
    fn closure_collection_links_dispatcher_to_registrar_arg() {
        let edges = run(
            &ClosureCollectionSynthesizer,
            vec![symbol("fn:onClick", "onClick", "swift")],
            vec![(
                "handlers.swift",
                "swift",
                "handlers.forEach { $0(req) }\nhandlers.append(onClick)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.target.as_deref() == Some("fn:onClick")
            }),
            "expected a closure-collection edge: {edges:?}"
        );
    }

    #[test]
    fn closure_collection_gate_requires_both_sides() {
        let edges = run(
            &ClosureCollectionSynthesizer,
            vec![symbol("fn:onClick", "onClick", "swift")],
            vec![("handlers.swift", "swift", "handlers.append(onClick)")],
        );
        assert!(
            edges.is_empty(),
            "a registrar without a dispatcher yields nothing: {edges:?}"
        );
    }

    #[test]
    fn closure_collection_only_swift_kotlin_contribute() {
        let edges = run(
            &ClosureCollectionSynthesizer,
            vec![symbol("fn:onClick", "onClick", "javascript")],
            vec![(
                "handlers.js",
                "javascript",
                "handlers.forEach { $0(req) }\nhandlers.append(onClick)",
            )],
        );
        assert!(
            edges.is_empty(),
            "the element-invocation gate is Swift/Kotlin syntax: {edges:?}"
        );
    }

    #[test]
    fn closure_collection_tie_links_nothing() {
        let edges = run(
            &ClosureCollectionSynthesizer,
            vec![
                symbol("fn:onClick", "onClick", "swift"),
                symbol("fn:onClick2", "onClick", "swift"),
            ],
            vec![(
                "handlers.swift",
                "swift",
                "handlers.forEach { $0(req) }\nhandlers.append(onClick)",
            )],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn closure_collection_unbound_arg_stays_unresolved() {
        let edges = run(
            &ClosureCollectionSynthesizer,
            Vec::new(),
            vec![(
                "handlers.swift",
                "swift",
                "handlers.forEach { $0(req) }\nhandlers.append(ghost)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                !e.resolved && e.target.is_none() && e.level == SynthesisLevel::CallbackSynthesized
            }),
            "an unbound registrar arg must stay an unresolved edge: {edges:?}"
        );
    }

    #[test]
    fn redux_thunk_links_dispatch_chain() {
        let edges = run(
            &ReduxThunkSynthesizer,
            vec![symbol("fn:loadUser", "loadUser", "javascript")],
            vec![(
                "thunks.js",
                "javascript",
                "const fetchUser = createAsyncThunk(\n  dispatch(loadUser())\n)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.target.as_deref() == Some("fn:loadUser")
            }),
            "expected a redux-thunk chain edge: {edges:?}"
        );
    }

    #[test]
    fn redux_thunk_gate_requires_a_declaration() {
        let edges = run(
            &ReduxThunkSynthesizer,
            vec![symbol("fn:loadUser", "loadUser", "javascript")],
            vec![("x.js", "javascript", "dispatch(loadUser())")],
        );
        assert!(
            edges.is_empty(),
            "no thunk declaration: no edges: {edges:?}"
        );
    }

    #[test]
    fn redux_thunk_self_dispatch_is_skipped() {
        let edges = run(
            &ReduxThunkSynthesizer,
            Vec::new(),
            vec![(
                "x.js",
                "javascript",
                "const retry = createAsyncThunk(\n  dispatch(retry())\n)",
            )],
        );
        assert!(
            edges.is_empty(),
            "a self-dispatch (a recursive thunk) is skipped: {edges:?}"
        );
    }

    #[test]
    fn redux_thunk_unbound_name_stays_unresolved() {
        let edges = run(
            &ReduxThunkSynthesizer,
            Vec::new(),
            vec![(
                "x.js",
                "javascript",
                "const t = createAsyncThunk(\n  dispatch(ghost())\n)",
            )],
        );
        assert!(
            edges.iter().any(|e| !e.resolved && e.target.is_none()),
            "a call to an unknown name must stay unresolved: {edges:?}"
        );
    }

    #[test]
    fn redux_thunk_tie_links_nothing() {
        let edges = run(
            &ReduxThunkSynthesizer,
            vec![
                symbol("fn:loadUser", "loadUser", "javascript"),
                symbol("fn:loadUser2", "loadUser", "javascript"),
            ],
            vec![(
                "x.js",
                "javascript",
                "const t = createAsyncThunk(\n  dispatch(loadUser())\n)",
            )],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn const_alias_bare_name_links_function() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![symbol("fn:marked", "marked", "javascript")],
            vec![("api.js", "javascript", "export const parse = marked")],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:marked")
            }),
            "expected a const-alias hand-off edge: {edges:?}"
        );
    }

    #[test]
    fn const_alias_dotted_member_links_method() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![
                symbol("fn:lexer", "_lexer", "javascript"),
                symbol("fn:lex", "lex", "javascript"),
            ],
            vec![("api.js", "javascript", "const lex = _lexer.lex")],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.resolved && e.target.as_deref() == Some("fn:lex")),
            "a dotted member hands on its final segment: {edges:?}"
        );
    }

    #[test]
    fn const_alias_nullish_chain_links_each_arm() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![
                symbol("fn:a", "a", "javascript"),
                symbol("fn:b", "b", "javascript"),
                symbol("fn:g", "g", "javascript"),
            ],
            vec![("api.js", "javascript", "const x = a ?? b.g")],
        );
        assert_eq!(edges.len(), 2, "each arm of the chain is linked: {edges:?}");
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:a") && e.resolved)
                && edges
                    .iter()
                    .any(|e| e.target.as_deref() == Some("fn:g") && e.resolved),
            "expected edges onto both arms: {edges:?}"
        );
    }

    #[test]
    fn const_alias_data_name_links_nothing() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![symbol_kind(
                "c:data",
                "data",
                "javascript",
                SymbolKind::Constant,
            )],
            vec![("api.js", "javascript", "const x = data")],
        );
        assert!(
            edges.is_empty(),
            "a name that ends on data links nothing: {edges:?}"
        );
    }

    #[test]
    fn const_alias_arrow_links_nothing() {
        let edges = run(
            &ConstAliasSynthesizer,
            Vec::new(),
            vec![("api.js", "javascript", "const x = () => {}")],
        );
        assert!(
            edges.is_empty(),
            "an arrow hands on no name it writes: {edges:?}"
        );
    }

    #[test]
    fn const_alias_call_opener_links_nothing() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![symbol("fn:make", "make", "javascript")],
            vec![("api.js", "javascript", "const x = make()")],
        );
        assert!(edges.is_empty(), "a call is not a name hand-off: {edges:?}");
    }

    #[test]
    fn const_alias_tie_links_nothing() {
        let edges = run(
            &ConstAliasSynthesizer,
            vec![
                symbol("fn:marked", "marked", "javascript"),
                symbol("fn:marked2", "marked", "javascript"),
            ],
            vec![("api.js", "javascript", "const parse = marked")],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn object_registry_links_dispatch_to_literal_values() {
        let edges = run(
            &ObjectRegistrySynthesizer,
            vec![
                symbol("fn:createOrder", "createOrder", "javascript"),
                symbol("fn:cancelOrder", "cancelOrder", "javascript"),
            ],
            vec![(
                "commands.js",
                "javascript",
                "const handlers = {\n  create: createOrder,\n  cancel: cancelOrder,\n};\nhandlers[create](order)\nhandlers[cancel](id)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.target.as_deref() == Some("fn:createOrder")
            }) && edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:cancelOrder")),
            "expected registry dispatch edges onto both literal values: {edges:?}"
        );
    }

    #[test]
    fn object_registry_data_constant_value_is_skipped() {
        let edges = run(
            &ObjectRegistrySynthesizer,
            vec![
                symbol_kind("c:dataA", "dataA", "javascript", SymbolKind::Constant),
                symbol("fn:realB", "realB", "javascript"),
            ],
            vec![(
                "commands.js",
                "javascript",
                "const reg = {\n  a: dataA,\n  b: realB,\n};\nreg[a]()",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:realB"))
                && !edges.iter().any(|e| e.target.as_deref() == Some("c:dataA")),
            "a data constant is never a target: {edges:?}"
        );
    }

    #[test]
    fn object_registry_class_entry_method_resolves() {
        let edges = run(
            &ObjectRegistrySynthesizer,
            vec![
                symbol_kind(
                    "cls:MyHandler",
                    "MyHandler",
                    "javascript",
                    SymbolKind::Class,
                ),
                symbol("fn:realFn", "realFn", "javascript"),
                symbol_kind("m:execute", "execute", "javascript", SymbolKind::Method),
            ],
            vec![(
                "commands.js",
                "javascript",
                "const reg = {\n  a: MyHandler,\n  b: realFn,\n};\nreg[a].execute()",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.resolved && e.target.as_deref() == Some("m:execute")),
            "a class's entry method is the dispatch target: {edges:?}"
        );
    }

    #[test]
    fn object_registry_minified_bundle_is_skipped() {
        let mut line = String::from("const h = { aa: X, bb: Y }; h[aa](x); ");
        while line.len() < 250 {
            line.push_str("/* pad */");
        }
        let edges = run(
            &ObjectRegistrySynthesizer,
            vec![
                symbol("fn:X", "X", "javascript"),
                symbol("fn:Y", "Y", "javascript"),
            ],
            vec![("bundle.js", "javascript", line.as_str())],
        );
        assert!(
            edges.is_empty(),
            "a minified bundle (avg line > 200) is skipped: {edges:?}"
        );
    }

    #[test]
    fn object_registry_gate_requires_a_dispatch_site() {
        let edges = run(
            &ObjectRegistrySynthesizer,
            vec![symbol("fn:handler", "handler", "javascript")],
            vec![(
                "commands.js",
                "javascript",
                "const handlers = {\n  create: handler,\n  cancel: handler,\n};",
            )],
        );
        assert!(
            edges.is_empty(),
            "a registry with no dispatch site yields nothing: {edges:?}"
        );
    }

    #[test]
    fn rtk_query_links_hook_to_endpoint() {
        let edges = run(
            &RtkQuerySynthesizer,
            vec![symbol("fn:getRecords", "getRecords", "typescript")],
            vec![(
                "api.ts",
                "typescript",
                "const api = createApi({})\nconst useGetRecordsQuery = api.useGetRecordsQuery()",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:getRecords")
            }),
            "expected a hook -> endpoint naming-convention edge: {edges:?}"
        );
    }

    #[test]
    fn rtk_query_lazy_mutation_hook_resolves() {
        let edges = run(
            &RtkQuerySynthesizer,
            vec![symbol("fn:updateItem", "updateItem", "typescript")],
            vec![(
                "api.ts",
                "typescript",
                "const api = createApi({})\nconst useLazyUpdateItemMutation = api.useLazyUpdateItemMutation()",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:updateItem")),
            "Lazy + Mutation suffixes strip to the endpoint key: {edges:?}"
        );
    }

    #[test]
    fn rtk_query_gate_requires_create_api() {
        let edges = run(
            &RtkQuerySynthesizer,
            vec![symbol("fn:getRecords", "getRecords", "typescript")],
            vec![(
                "api.ts",
                "typescript",
                "const useGetRecordsQuery = api.useGetRecordsQuery()",
            )],
        );
        assert!(
            edges.is_empty(),
            "without a createApi( declaration the pass stays silent: {edges:?}"
        );
    }

    #[test]
    fn rtk_query_tie_links_nothing() {
        let edges = run(
            &RtkQuerySynthesizer,
            vec![
                symbol("fn:getRecords", "getRecords", "typescript"),
                symbol("fn:getRecords2", "getRecords", "typescript"),
            ],
            vec![(
                "api.ts",
                "typescript",
                "const api = createApi({})\nconst useGetRecordsQuery = api.useGetRecordsQuery()",
            )],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn pinia_store_links_action_call() {
        let edges = run(
            &PiniaStoreSynthesizer,
            vec![symbol("fn:add", "add", "javascript")],
            vec![(
                "cart.js",
                "javascript",
                "import { defineStore } from 'pinia'\nconst useCartStore = defineStore('cart', {})\nconst cart = useCartStore()\ncart.add()",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:add")
            }),
            "expected a store action edge: {edges:?}"
        );
    }

    #[test]
    fn pinia_gate_requires_a_define_store() {
        let edges = run(
            &PiniaStoreSynthesizer,
            vec![symbol("fn:add", "add", "javascript")],
            vec![(
                "cart.js",
                "javascript",
                "const cart = useCartStore()\ncart.add()",
            )],
        );
        assert!(
            edges.is_empty(),
            "no defineStore( factory: no edges: {edges:?}"
        );
    }

    #[test]
    fn pinia_tie_links_nothing() {
        let edges = run(
            &PiniaStoreSynthesizer,
            vec![
                symbol("fn:add", "add", "javascript"),
                symbol("fn:add2", "add", "javascript"),
            ],
            vec![(
                "cart.js",
                "javascript",
                "const useCartStore = defineStore('cart', {})\nconst cart = useCartStore()\ncart.add()",
            )],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn pinia_unbound_action_stays_unresolved() {
        let edges = run(
            &PiniaStoreSynthesizer,
            Vec::new(),
            vec![(
                "cart.js",
                "javascript",
                "const useCartStore = defineStore('cart', {})\nconst cart = useCartStore()\ncart.ghost()",
            )],
        );
        assert!(
            edges.iter().any(|e| !e.resolved && e.target.is_none()),
            "a call to an unknown action must stay unresolved: {edges:?}"
        );
    }

    #[test]
    fn vuex_dispatch_links_action_key() {
        let edges = run(
            &VuexDispatchSynthesizer,
            vec![symbol("fn:removeItem", "removeItem", "javascript")],
            vec![(
                "store.js",
                "javascript",
                "import { createStore } from 'vuex'\nexport default createStore({\n  actions: {\n    removeItem(state, payload) {},\n  },\n})\nstore.dispatch('removeItem', id)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::EventSynthesized
                    && e.resolved
                    && e.target.as_deref() == Some("fn:removeItem")
            }),
            "expected a vuex dispatch edge: {edges:?}"
        );
    }

    #[test]
    fn vuex_namespaced_key_uses_last_segment() {
        let edges = run(
            &VuexDispatchSynthesizer,
            vec![symbol("fn:logout", "logout", "javascript")],
            vec![(
                "store.js",
                "javascript",
                "const store = createStore({})\nstore.dispatch('auth/logout')",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:logout")),
            "the last / segment is the action name: {edges:?}"
        );
    }

    #[test]
    fn vuex_gate_requires_a_store_signal() {
        let edges = run(
            &VuexDispatchSynthesizer,
            vec![symbol("fn:removeItem", "removeItem", "javascript")],
            vec![("x.js", "javascript", "store.dispatch('removeItem', id)")],
        );
        assert!(edges.is_empty(), "no vuex signal: no edges: {edges:?}");
    }

    #[allow(clippy::too_many_arguments)]
    fn symk(
        id: &str,
        name: &str,
        language: &str,
        kind: SymbolKind,
        file: &str,
        start: u32,
        end: u32,
        signature: Option<&str>,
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
            signature: signature.map(|s| s.to_string()),
            visibility: None,
            evidence_ids: vec![],
        }
    }

    #[test]
    fn pascal_form_links_unit_to_form_file() {
        let edges = run(
            &PascalFormSynthesizer,
            vec![
                symk(
                    "mod:pas",
                    "Form1",
                    "pascal",
                    SymbolKind::Module,
                    "Form1.pas",
                    1,
                    1,
                    None,
                ),
                symk(
                    "mod:dfm",
                    "Form1Dfm",
                    "pascal",
                    SymbolKind::Module,
                    "Form1.dfm",
                    1,
                    1,
                    None,
                ),
            ],
            vec![
                ("Form1.dfm", "pascal", "object Form1\n  Left = 0\nend"),
                ("Form1.pas", "pascal", "unit Form1;\n"),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::References
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "mod:pas"
                    && e.target.as_deref() == Some("mod:dfm")
            }),
            "expected a .pas -> .dfm form link: {edges:?}"
        );
    }

    #[test]
    fn flutter_setstate_method_links_build() {
        let edges = run(
            &FlutterBuildSynthesizer,
            vec![
                symk("cls:home", "Home", "dart", SymbolKind::Class, "home.dart", 1, 6, None),
                symk("m:build", "build", "dart", SymbolKind::Method, "home.dart", 2, 2, None),
                symk("m:tap", "tap", "dart", SymbolKind::Method, "home.dart", 3, 5, None),
            ],
            vec![(
                "home.dart",
                "dart",
                "class Home extends StatefulWidget {\n  Widget build() => Container();\n  void tap() {\n    setState(() {});\n  }\n}",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::References
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "m:tap"
                    && e.target.as_deref() == Some("m:build")
            }),
            "a setState mutator must link to build: {edges:?}"
        );
    }

    #[test]
    fn arkui_state_mutation_links_build() {
        let edges = run(
            &ArkuiStateSynthesizer,
            vec![
                symk(
                    "st:index",
                    "Index",
                    "arkts",
                    SymbolKind::Struct,
                    "pages/index.ets",
                    2,
                    7,
                    None,
                ),
                symk(
                    "f:count",
                    "count",
                    "arkts",
                    SymbolKind::Field,
                    "pages/index.ets",
                    3,
                    3,
                    None,
                ),
                symk(
                    "m:build",
                    "build",
                    "arkts",
                    SymbolKind::Method,
                    "pages/index.ets",
                    4,
                    4,
                    None,
                ),
                symk(
                    "m:inc",
                    "inc",
                    "arkts",
                    SymbolKind::Method,
                    "pages/index.ets",
                    5,
                    6,
                    None,
                ),
            ],
            vec![(
                "pages/index.ets",
                "arkts",
                "@Entry\n@State\ncount: number = 0\nbuild() {}\ninc() {\n  this.count++\n}",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::References
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "m:inc"
                    && e.target.as_deref() == Some("m:build")
            }),
            "a reactive property mutator must link to build: {edges:?}"
        );
    }

    #[test]
    fn arkui_emitter_links_emit_to_on() {
        let edges = run(
            &ArkuiEmitterSynthesizer,
            vec![
                symk("fn:tap", "onTap", "arkts", SymbolKind::Function, "pages/index.ets", 3, 5, None),
                symk("fn:send", "send", "arkts", SymbolKind::Function, "pages/index.ets", 6, 8, None),
            ],
            vec![(
                "pages/index.ets",
                "arkts",
                "import { emitter } from '@ohos.events.emitter'\nconst ID = 101\nfunction onTap() {\n  emitter.on(ID)\n}\nfunction send() {\n  emitter.emit(ID)\n}",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::References
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "fn:send"
                    && e.target.as_deref() == Some("fn:tap")
            }),
            "the emitter channel must link the emit site to the on listener: {edges:?}"
        );
    }

    #[test]
    fn arkui_route_links_pushurl_to_entry_page() {
        let edges = run(
            &ArkuiRouteSynthesizer,
            vec![
                symk(
                    "fn:open",
                    "open",
                    "arkts",
                    SymbolKind::Function,
                    "pages/index.ets",
                    1,
                    3,
                    None,
                ),
                symk(
                    "st:detail",
                    "Detail",
                    "arkts",
                    SymbolKind::Struct,
                    "/src/main/ets/detail.ets",
                    2,
                    2,
                    None,
                ),
            ],
            vec![
                (
                    "pages/index.ets",
                    "arkts",
                    "function open() {\n  router.pushUrl({ url: 'detail' })\n}",
                ),
                (
                    "/src/main/ets/detail.ets",
                    "arkts",
                    "@Entry\nstruct Detail {}",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "fn:open"
                    && e.target.as_deref() == Some("st:detail")
            }),
            "router.pushUrl must navigate to the @Entry page: {edges:?}"
        );
    }

    #[test]
    fn cpp_subclass_method_overrides_base() {
        let edges = run(
            &CppOverrideSynthesizer,
            vec![
                symk("cls:animal", "Animal", "cpp", SymbolKind::Class, "animal.cpp", 1, 4, None),
                symk("m:bark_base", "bark", "cpp", SymbolKind::Method, "animal.cpp", 2, 2, None),
                symk("m:sleep_base", "sleep", "cpp", SymbolKind::Method, "animal.cpp", 3, 3, None),
                symk("cls:dog", "Dog", "cpp", SymbolKind::Class, "dog.cpp", 1, 4, None),
                symk("m:bark_dog", "bark", "cpp", SymbolKind::Method, "dog.cpp", 2, 2, None),
                symk("m:sleep_dog", "sleep", "cpp", SymbolKind::Method, "dog.cpp", 3, 3, None),
            ],
            vec![
                ("animal.cpp", "cpp", "class Animal {\n  virtual void bark();\n  virtual void sleep();\n};"),
                ("dog.cpp", "cpp", "class Dog : public Animal {\n  virtual void bark() override;\n  virtual void sleep() override;\n};"),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "m:bark_base" && e.target.as_deref() == Some("m:bark_dog"))
                && edges
                    .iter()
                    .any(|e| e.source == "m:sleep_base"
                        && e.target.as_deref() == Some("m:sleep_dog")),
            "the base methods must link to the overriding subclass methods: {edges:?}"
        );
    }

    #[test]
    fn kotlin_actual_implements_expect_twin() {
        let mut expect = symk(
            "cls:expect_net",
            "Network",
            "kotlin",
            SymbolKind::Class,
            "common.kt",
            1,
            1,
            None,
        );
        let mut actual = symk(
            "cls:actual_net",
            "Network",
            "kotlin",
            SymbolKind::Class,
            "jvm.kt",
            1,
            1,
            None,
        );
        // KMP twins share the qualified name across source sets.
        expect.qualified_name = "Network".to_string();
        actual.qualified_name = "Network".to_string();
        let edges = run(
            &KotlinExpectActualSynthesizer,
            vec![expect, actual],
            vec![
                (
                    "common.kt",
                    "kotlin",
                    "expect class Network { fun fetch(): String = \"\" }",
                ),
                (
                    "jvm.kt",
                    "kotlin",
                    "actual class Network { actual fun fetch(): String = \"jvm\" }",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Implements
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "cls:expect_net"
                    && e.target.as_deref() == Some("cls:actual_net")
            }),
            "the actual declaration must implement its expect twin: {edges:?}"
        );
    }

    #[test]
    fn java_implements_links_interface_and_methods() {
        let edges = run(
            &IfaceOverrideSynthesizer,
            vec![
                symk("if:orderable", "Orderable", "java", SymbolKind::Interface, "Order.java", 1, 4, None),
                symk("m:pay_i", "pay", "java", SymbolKind::Method, "Order.java", 2, 2, Some("void pay(int amount, String currency)")),
                symk("m:cancel_i", "cancel", "java", SymbolKind::Method, "Order.java", 3, 3, Some("void cancel()")),
                symk("cls:card", "CardOrder", "java", SymbolKind::Class, "CardOrder.java", 1, 5, None),
                symk("m:pay1", "pay", "java", SymbolKind::Method, "CardOrder.java", 2, 2, Some("void pay(int amount, String currency)")),
                symk("m:cancel1", "cancel", "java", SymbolKind::Method, "CardOrder.java", 3, 3, Some("void cancel()")),
                symk("m:pay2", "pay", "java", SymbolKind::Method, "CardOrder.java", 4, 4, Some("void pay(long amount, double rate)")),
            ],
            vec![
                ("Order.java", "java", "interface Orderable {\n  void pay(int amount, String currency);\n  void cancel();\n}"),
                ("CardOrder.java", "java", "class CardOrder implements Orderable {\n  public void pay(int amount, String currency) {}\n  public void cancel() {}\n  public void pay(long amount, double rate) {}\n}"),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "cls:card" && e.target.as_deref() == Some("if:orderable")),
            "the supertype clause must link the class to the interface: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "m:pay1" && e.target.as_deref() == Some("m:pay_i"))
                && edges
                    .iter()
                    .any(|e| e.source == "m:cancel1" && e.target.as_deref() == Some("m:cancel_i")),
            "same-signature methods must bridge to the interface methods: {edges:?}"
        );
        assert!(
            !edges.iter().any(|e| e.source == "m:pay2"),
            "the 2-arg overload with different param types must not bridge: {edges:?}"
        );
    }

    #[test]
    fn go_embedding_satisfies_interface() {
        let content = "type Service struct {\n  Repo\n}\nfunc (s *Service) Create() {}\ntype Repo struct {\n}\nfunc (r *Repo) Save() {}\ntype Creator interface {\n  Create()\n}";
        let edges = run(
            &IfaceOverrideSynthesizer,
            vec![
                symk(
                    "st:service",
                    "Service",
                    "go",
                    SymbolKind::Struct,
                    "orders.go",
                    1,
                    4,
                    None,
                ),
                symk(
                    "st:repo",
                    "Repo",
                    "go",
                    SymbolKind::Struct,
                    "orders.go",
                    5,
                    7,
                    None,
                ),
                symk(
                    "if:creator",
                    "Creator",
                    "go",
                    SymbolKind::Interface,
                    "orders.go",
                    8,
                    10,
                    None,
                ),
                symk(
                    "m:create_svc",
                    "Create",
                    "go",
                    SymbolKind::Method,
                    "orders.go",
                    4,
                    4,
                    None,
                ),
                symk(
                    "m:save_repo",
                    "Save",
                    "go",
                    SymbolKind::Method,
                    "orders.go",
                    7,
                    7,
                    None,
                ),
                symk(
                    "m:create_if",
                    "Create",
                    "go",
                    SymbolKind::Method,
                    "orders.go",
                    9,
                    9,
                    None,
                ),
            ],
            vec![("orders.go", "go", content)],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "st:service" && e.target.as_deref() == Some("if:creator")),
            "the promoted method set must satisfy the interface: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "m:create_svc" && e.target.as_deref() == Some("m:create_if")),
            "the interface method must link to its provider: {edges:?}"
        );
    }

    #[test]
    fn rust_impl_for_links_type_to_trait() {
        let edges = run(
            &IfaceOverrideSynthesizer,
            vec![
                symk(
                    "tr:greet",
                    "Greet",
                    "rust",
                    SymbolKind::Trait,
                    "lib.rs",
                    1,
                    1,
                    None,
                ),
                symk(
                    "st:bot",
                    "Bot",
                    "rust",
                    SymbolKind::Struct,
                    "lib.rs",
                    2,
                    2,
                    None,
                ),
            ],
            vec![(
                "lib.rs",
                "rust",
                "trait Greet { fn hello(&self); }\nstruct Bot;\nimpl Greet for Bot {}",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Implements
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
                    && e.source == "st:bot"
                    && e.target.as_deref() == Some("tr:greet")
            }),
            "impl Trait for Type must link the type to the trait: {edges:?}"
        );
    }

    #[test]
    fn vuex_computed_key_is_skipped() {
        let edges = run(
            &VuexDispatchSynthesizer,
            vec![symbol("fn:removeItem", "removeItem", "javascript")],
            vec![(
                "store.js",
                "javascript",
                "const store = createStore({})\nstore.dispatch(key)",
            )],
        );
        assert!(
            edges.is_empty(),
            "a computed (unquoted) key is never read: {edges:?}"
        );
    }

    #[test]
    fn vuex_tie_links_nothing() {
        let edges = run(
            &VuexDispatchSynthesizer,
            vec![
                symbol("fn:removeItem", "removeItem", "javascript"),
                symbol("fn:removeItem2", "removeItem", "javascript"),
            ],
            vec![(
                "store.js",
                "javascript",
                "const store = createStore({})\nstore.dispatch('removeItem', id)",
            )],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn jsx_tag_links_parent_to_child() {
        let edges = run(
            &ReactJsxSynthesizer,
            vec![symbol("fn:Child", "Child", "tsx")],
            vec![(
                "app.tsx",
                "typescript",
                "function Parent() {\n  return <Child />\n}",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
                    && e.target.as_deref() == Some("fn:Child")
            }),
            "expected a jsx render edge: {edges:?}"
        );
    }

    #[test]
    fn jsx_lower_tag_is_skipped() {
        let edges = run(
            &ReactJsxSynthesizer,
            Vec::new(),
            vec![("app.tsx", "typescript", "return <div />")],
        );
        assert!(
            edges.is_empty(),
            "an HTML element is not a component hop: {edges:?}"
        );
    }

    #[test]
    fn jsx_closing_tag_is_not_a_render_site() {
        let edges = run(
            &ReactJsxSynthesizer,
            vec![symbol("fn:Child", "Child", "tsx")],
            vec![("app.tsx", "typescript", "x = 1\n</Child>")],
        );
        assert!(
            edges.is_empty(),
            "a closing tag is not a render site: {edges:?}"
        );
    }

    #[test]
    fn jsx_unknown_tag_is_skipped() {
        let edges = run(
            &ReactJsxSynthesizer,
            Vec::new(),
            vec![("app.tsx", "typescript", "return <Ghost />")],
        );
        assert!(
            edges.is_empty(),
            "an external / unknown tag is skipped: {edges:?}"
        );
    }

    #[test]
    fn jsx_tie_links_nothing() {
        let edges = run(
            &ReactJsxSynthesizer,
            vec![
                symbol("fn:Child", "Child", "tsx"),
                symbol("fn:Child2", "Child", "tsx"),
            ],
            vec![("app.tsx", "typescript", "return <Child />")],
        );
        assert!(edges.is_empty(), "a tie links nothing: {edges:?}");
    }

    #[test]
    fn jsx_wrapper_links_wrapped_component() {
        let edges = run(
            &ReactJsxSynthesizer,
            vec![symbol("fn:Inner", "Inner", "typescript")],
            vec![("style.ts", "typescript", "const W = memo(Inner)")],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.resolved && e.target.as_deref() == Some("fn:Inner")),
            "a wrapper renders the component it wraps: {edges:?}"
        );
    }

    #[test]
    fn jsx_gate_requires_a_tag_or_wrapper() {
        let edges = run(
            &ReactJsxSynthesizer,
            vec![symbol("fn:Child", "Child", "tsx")],
            vec![("app.tsx", "typescript", "const a = 1")],
        );
        assert!(edges.is_empty(), "no tag, no wrapper: no edges: {edges:?}");
    }

    // ---- W-3.1 batch 5: field channels, Vue, SvelteKit, Angular, proxy ---

    #[test]
    fn field_channel_binds_registrar_arg_to_dispatcher() {
        let edges = run(
            &FieldChannelSynthesizer,
            vec![
                symbol_kind(
                    "m:register",
                    "register",
                    "typescript",
                    SymbolKind::Method,
                ),
                symbol_kind("m:emit", "emit", "typescript", SymbolKind::Method),
                symbol("fn:onLogin", "onLogin", "typescript"),
            ],
            vec![(
                "bus.ts",
                "typescript",
                "class Bus {\n  register(name) { this.bus.add(name) }\n  emit() { this.bus.forEach((cb) => cb()) }\n}\nregister(onLogin)",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "m:emit"
                    && e.target.as_deref() == Some("fn:onLogin")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a field-channel edge: {edges:?}"
        );
    }

    #[test]
    fn field_channel_gate_requires_dispatcher() {
        let edges = run(
            &FieldChannelSynthesizer,
            vec![
                symbol_kind("m:register", "register", "typescript", SymbolKind::Method),
                symbol("fn:onLogin", "onLogin", "typescript"),
            ],
            vec![(
                "bus.ts",
                "typescript",
                "register(name) { this.bus.add(name) }\nregister(onLogin)",
            )],
        );
        assert!(
            edges.is_empty(),
            "a registrar without a dispatcher yields nothing: {edges:?}"
        );
    }

    #[test]
    fn field_channel_tie_links_nothing() {
        let edges = run(
            &FieldChannelSynthesizer,
            vec![
                symbol_kind(
                    "m:register",
                    "register",
                    "typescript",
                    SymbolKind::Method,
                ),
                symbol_kind("m:emit", "emit", "typescript", SymbolKind::Method),
                symbol_kind(
                    "m:dispatch",
                    "dispatch",
                    "typescript",
                    SymbolKind::Method,
                ),
                symbol("fn:onLogin", "onLogin", "typescript"),
            ],
            vec![(
                "bus.ts",
                "typescript",
                "register(name) { this.bus.add(name) }\nemit() { this.bus.forEach((cb) => cb()) }\nregister(onLogin)",
            )],
        );
        assert!(
            edges.is_empty(),
            "two dispatchers on one field is a tie: {edges:?}"
        );
    }

    #[test]
    fn vue_template_links_tags_and_handlers() {
        let edges = run(
            &VueTemplateSynthesizer,
            vec![
                symbol_kind(
                    "cls:MediaCard",
                    "MediaCard",
                    "typescript",
                    SymbolKind::Class,
                ),
                symbol_kind("m:save", "save", "typescript", SymbolKind::Method),
                symbol("fn:useSidebarControl", "useSidebarControl", "typescript"),
                symbol("fn:close", "close", "typescript"),
            ],
            vec![(
                "app.vue",
                "vue",
                "<template>\n  <MediaCard />\n  <media-card />\n  <el-button @click=\"save\" @click=\"closeSidebar\" @click=\"() => x\" @click=\"$event\"></el-button>\n</template>\n<script>\nconst { close: closeSidebar } = useSidebarControl()\n</script>",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.target.as_deref() == Some("cls:MediaCard")
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
            }),
            "a rendered component: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.target.as_deref() == Some("m:save")
                    && e.level == SynthesisLevel::CallbackSynthesized
            }),
            "a bare handler binding: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:close")),
            "a composable-alias binding: {edges:?}"
        );
    }

    #[test]
    fn vue_template_gate_requires_vue_files() {
        let edges = run(
            &VueTemplateSynthesizer,
            vec![symbol_kind(
                "cls:MediaCard",
                "MediaCard",
                "typescript",
                SymbolKind::Class,
            )],
            vec![("app.ts", "typescript", "<MediaCard />")],
        );
        assert!(edges.is_empty(), "no .vue file -> nothing: {edges:?}");
    }

    #[test]
    fn vue_template_tie_links_nothing() {
        let edges = run(
            &VueTemplateSynthesizer,
            vec![
                symbol_kind(
                    "cls:MediaCard",
                    "MediaCard",
                    "typescript",
                    SymbolKind::Class,
                ),
                symbol_kind(
                    "cls2:MediaCard",
                    "MediaCard",
                    "typescript",
                    SymbolKind::Class,
                ),
            ],
            vec![("app.vue", "vue", "<template>\n  <MediaCard />\n</template>")],
        );
        assert!(
            edges.is_empty(),
            "a shared component name is a tie: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_load_links_page_to_loader_hooks() {
        let edges = run(
            &SvelteKitLoadSynthesizer,
            vec![
                symbol_in(
                    "cls:Page",
                    "Page",
                    "svelte",
                    SymbolKind::Class,
                    "routes/+page.svelte",
                ),
                symbol_in(
                    "fn:load",
                    "load",
                    "typescript",
                    SymbolKind::Function,
                    "routes/+page.server.ts",
                ),
                symbol_in(
                    "fn:actions",
                    "actions",
                    "typescript",
                    SymbolKind::Function,
                    "routes/+page.server.ts",
                ),
                symbol_in(
                    "v:meta",
                    "meta",
                    "typescript",
                    SymbolKind::Variable,
                    "routes/+page.server.ts",
                ),
            ],
            vec![
                ("routes/+page.svelte", "svelte", "<script></script>"),
                (
                    "routes/+page.server.ts",
                    "typescript",
                    "export const load = () => {};\nexport const actions = { set: () => {} };\nexport const meta = { title: 'x' };",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "cls:Page"
                    && e.target.as_deref() == Some("fn:load")
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "the load hook: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("fn:actions")),
            "the actions hook: {edges:?}"
        );
        assert!(
            !edges.iter().any(|e| e.target.as_deref() == Some("v:meta")),
            "a plain non-hook variable is not a target: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_load_gate_requires_page_files() {
        let edges = run(
            &SvelteKitLoadSynthesizer,
            vec![symbol_in(
                "fn:load",
                "load",
                "typescript",
                SymbolKind::Function,
                "x.ts",
            )],
            vec![("x.ts", "typescript", "export const load = () => {};")],
        );
        assert!(edges.is_empty(), "no +page file -> nothing: {edges:?}");
    }

    #[test]
    fn sveltekit_page_links_route_to_page_component() {
        let edges = run(
            &SvelteKitPageSynthesizer,
            vec![
                symbol("route:article", "/article/:slug", "svelte"),
                symbol_in(
                    "cls:Article",
                    "Article",
                    "svelte",
                    SymbolKind::Class,
                    "routes/article/[slug]/+page.svelte",
                ),
            ],
            vec![(
                "routes/article/[slug]/+page.svelte",
                "svelte",
                "<script></script>",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "route:article"
                    && e.target.as_deref() == Some("cls:Article")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
            }),
            "route -> page component: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_page_tie_links_nothing() {
        let edges = run(
            &SvelteKitPageSynthesizer,
            vec![
                symbol("route:article", "/article/:slug", "svelte"),
                symbol("route2:article", "/article/:slug", "svelte"),
                symbol_in(
                    "cls:Article",
                    "Article",
                    "svelte",
                    SymbolKind::Class,
                    "routes/article/[slug]/+page.svelte",
                ),
            ],
            vec![(
                "routes/article/[slug]/+page.svelte",
                "svelte",
                "<script></script>",
            )],
        );
        assert!(edges.is_empty(), "a shared route name is a tie: {edges:?}");
    }

    #[test]
    fn angular_template_links_children_events_and_links() {
        let home = "app/home/home.component.ts";
        let fav = "app/fav/fav.component.ts";
        let edges = run(
            &AngularTemplateSynthesizer,
            vec![
                symbol_in(
                    "cls:Home",
                    "HomeComponent",
                    "typescript",
                    SymbolKind::Class,
                    home,
                ),
                symbol_in(
                    "cls:Fav",
                    "FavComponent",
                    "typescript",
                    SymbolKind::Class,
                    fav,
                ),
                symbol_in(
                    "m:toggle",
                    "toggleFavorite",
                    "typescript",
                    SymbolKind::Method,
                    home,
                ),
                symbol("route:login", "/login", "typescript"),
            ],
            vec![
                (
                    home,
                    "typescript",
                    "@Component({\n  selector: 'app-home',\n  templateUrl: './home.component.html'\n})\nexport class HomeComponent {\n  toggleFavorite() {}\n}\n",
                ),
                (
                    fav,
                    "typescript",
                    "@Component({\n  selector: 'app-fav',\n  template: '<div></div>'\n})\nexport class FavComponent {}\n",
                ),
                (
                    "app/home/home.component.html",
                    "html",
                    "<app-fav (click)=\"toggleFavorite()\"></app-fav>\n<a routerLink=\"/login\">go</a>\n",
                ),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| { e.source == "cls:Home" && e.target.as_deref() == Some("cls:Fav") }),
            "a rendered child: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "cls:Home"
                    && e.target.as_deref() == Some("m:toggle")
                    && e.level == SynthesisLevel::CallbackSynthesized
            }),
            "an event binding: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "cls:Home"
                    && e.target.as_deref() == Some("route:login")
                    && e.kind == CodeEdgeKind::References
            }),
            "a routerLink: {edges:?}"
        );
    }

    #[test]
    fn angular_template_gate_requires_components() {
        let edges = run(
            &AngularTemplateSynthesizer,
            vec![],
            vec![("app.ts", "typescript", "export class NoDecorator {}\n")],
        );
        assert!(edges.is_empty(), "no @Component -> nothing: {edges:?}");
    }

    #[test]
    fn angular_template_shared_selector_links_nothing() {
        let a = "app/a/a.component.ts";
        let b = "app/b/b.component.ts";
        let edges = run(
            &AngularTemplateSynthesizer,
            vec![
                symbol_in(
                    "cls:A",
                    "AComponent",
                    "typescript",
                    SymbolKind::Class,
                    a,
                ),
                symbol_in(
                    "cls:B",
                    "BComponent",
                    "typescript",
                    SymbolKind::Class,
                    b,
                ),
                symbol_in(
                    "cls:C",
                    "CComponent",
                    "typescript",
                    SymbolKind::Class,
                    "app/c/c.component.ts",
                ),
            ],
            vec![
                (
                    a,
                    "typescript",
                    "@Component({ selector: 'app-shared', template: '<app-shared></app-shared>' })\nexport class AComponent {}\n",
                ),
                (
                    b,
                    "typescript",
                    "@Component({ selector: 'app-shared', template: '<div></div>' })\nexport class BComponent {}\n",
                ),
                (
                    "app/c/c.component.ts",
                    "typescript",
                    "@Component({ selector: 'app-c', template: '<app-shared></app-shared>' })\nexport class CComponent {}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a selector two components share is left unmatched: {edges:?}"
        );
    }

    #[test]
    fn next_proxy_links_routes_its_matcher_accepts() {
        let edges = run(
            &NextProxySynthesizer,
            vec![
                symbol_in(
                    "fn:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "app/middleware.ts",
                ),
                symbol("route:orders", "/api/orders", "typescript"),
                symbol("route:home", "/home", "typescript"),
            ],
            vec![
                (
                    "app/middleware.ts",
                    "typescript",
                    "export const config = { matcher: ['/api/:path*'] }\nexport function middleware(req) {}\n",
                ),
                (
                    "app/pages/home/page.ts",
                    "typescript",
                    "export default function Page() {}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "route:orders"
                    && e.target.as_deref() == Some("fn:middleware")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
            }),
            "a matcher-covered route: {edges:?}"
        );
        assert!(
            !edges.iter().any(|e| e.source == "route:home"),
            "an uncovered route links nothing: {edges:?}"
        );
    }

    #[test]
    fn next_proxy_without_config_runs_on_every_route() {
        let edges = run(
            &NextProxySynthesizer,
            vec![
                symbol_in(
                    "fn:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "app/middleware.ts",
                ),
                symbol("route:home", "/home", "typescript"),
            ],
            vec![
                (
                    "app/middleware.ts",
                    "typescript",
                    "export function middleware(req) {}\n",
                ),
                (
                    "app/pages/home/page.ts",
                    "typescript",
                    "export default function Page() {}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "route:home" && e.target.as_deref() == Some("fn:middleware")
            }),
            "no config -> runs on every route: {edges:?}"
        );
    }

    #[test]
    fn next_proxy_gate_requires_app_tree() {
        let edges = run(
            &NextProxySynthesizer,
            vec![
                symbol_in(
                    "fn:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "middleware.ts",
                ),
                symbol("route:home", "/home", "typescript"),
            ],
            vec![
                (
                    "middleware.ts",
                    "typescript",
                    "export function middleware(req) {}\n",
                ),
                ("other.ts", "typescript", "export const x = 1;\n"),
            ],
        );
        assert!(
            edges.is_empty(),
            "a proxy file with no pages/app tree is an ordinary module: {edges:?}"
        );
    }

    #[test]
    fn next_proxy_unreadable_matcher_links_nothing() {
        let edges = run(
            &NextProxySynthesizer,
            vec![
                symbol_in(
                    "fn:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "app/middleware.ts",
                ),
                symbol("route:orders", "/api/orders", "typescript"),
            ],
            vec![
                (
                    "app/middleware.ts",
                    "typescript",
                    "export const config = { matcher: ['/api/${x}'] }\nexport function middleware(req) {}\n",
                ),
                (
                    "app/pages/home/page.ts",
                    "typescript",
                    "export default function Page() {}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a holey matcher entry is unreadable: {edges:?}"
        );
    }

    #[test]
    fn next_proxy_entry_tie_links_nothing() {
        let edges = run(
            &NextProxySynthesizer,
            vec![
                symbol_in(
                    "fn:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "app/middleware.ts",
                ),
                symbol_in(
                    "fn2:middleware",
                    "middleware",
                    "typescript",
                    SymbolKind::Function,
                    "app/middleware.ts",
                ),
                symbol("route:home", "/home", "typescript"),
            ],
            vec![
                (
                    "app/middleware.ts",
                    "typescript",
                    "export function middleware(req) {}\n",
                ),
                (
                    "app/pages/home/page.ts",
                    "typescript",
                    "export default function Page() {}\n",
                ),
            ],
        );
        assert!(edges.is_empty(), "a shared entry name is a tie: {edges:?}");
    }

    // ---- W-3.1 batch 6: async / event / framework bridges --------------

    #[test]
    fn celery_delay_resolves_to_task() {
        let edges = run(
            &CeleryDispatchSynthesizer,
            vec![
                symbol_at(
                    "task:send",
                    "send_mail",
                    "python",
                    SymbolKind::Function,
                    "t.py",
                    3,
                    4,
                ),
                symbol_at(
                    "fn:notify",
                    "notify",
                    "python",
                    SymbolKind::Function,
                    "app.py",
                    1,
                    2,
                ),
            ],
            vec![
                (
                    "t.py",
                    "python",
                    "from celery import shared_task\n@shared_task\ndef send_mail(x):\n    pass",
                ),
                ("app.py", "python", "def notify():\n    send_mail.delay(1)"),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "fn:notify"
                    && e.target.as_deref() == Some("task:send")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a celery delay edge: {edges:?}"
        );
    }

    #[test]
    fn celery_undecorated_function_is_not_a_task() {
        let edges = run(
            &CeleryDispatchSynthesizer,
            vec![
                symbol_at(
                    "fn:send",
                    "send_mail",
                    "python",
                    SymbolKind::Function,
                    "t.py",
                    1,
                    2,
                ),
                symbol_at(
                    "fn:notify",
                    "notify",
                    "python",
                    SymbolKind::Function,
                    "app.py",
                    1,
                    2,
                ),
            ],
            vec![
                ("t.py", "python", "def send_mail(x):\n    pass"),
                ("app.py", "python", "def notify():\n    send_mail.delay(1)"),
            ],
        );
        assert!(
            edges.is_empty(),
            "a def without a task decorator is not a task: {edges:?}"
        );
    }

    #[test]
    fn spring_event_listener_resolves() {
        let edges = run(
            &SpringEventSynthesizer,
            vec![
                with_sig(
                    symbol_at(
                        "m:listen",
                        "onSaved",
                        "java",
                        SymbolKind::Method,
                        "h.java",
                        1,
                        3,
                    ),
                    "(Invoice inv)",
                ),
                symbol_at("m:fire", "fire", "java", SymbolKind::Method, "a.java", 1, 3),
            ],
            vec![
                (
                    "h.java",
                    "java",
                    "@EventListener\nvoid onSaved(Invoice inv) {\n}\n",
                ),
                (
                    "a.java",
                    "java",
                    "void fire() {\n    app.publishEvent(new Invoice());\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "m:fire"
                    && e.target.as_deref() == Some("m:listen")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::EventSynthesized
                    && e.resolved
            }),
            "expected a spring event edge: {edges:?}"
        );
    }

    #[test]
    fn spring_plain_method_is_not_a_listener() {
        let edges = run(
            &SpringEventSynthesizer,
            vec![
                with_sig(
                    symbol_at(
                        "m:plain",
                        "onSaved",
                        "java",
                        SymbolKind::Method,
                        "h.java",
                        1,
                        3,
                    ),
                    "(Invoice inv)",
                ),
                symbol_at("m:fire", "fire", "java", SymbolKind::Method, "a.java", 1, 3),
            ],
            vec![
                (
                    "h.java",
                    "java",
                    "@Deprecated\nvoid onSaved(Invoice inv) {\n}\n",
                ),
                (
                    "a.java",
                    "java",
                    "void fire() {\n    app.publishEvent(new Invoice());\n}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "without @EventListener the method is not a listener: {edges:?}"
        );
    }

    #[test]
    fn mediatr_send_resolves_to_handler() {
        let edges = run(
            &MediatrDispatchSynthesizer,
            vec![
                symbol_at(
                    "cls",
                    "FooHandler",
                    "csharp",
                    SymbolKind::Class,
                    "h.cs",
                    1,
                    4,
                ),
                symbol_at(
                    "handle",
                    "Handle",
                    "csharp",
                    SymbolKind::Method,
                    "h.cs",
                    3,
                    3,
                ),
                symbol_at(
                    "go",
                    "go",
                    "csharp",
                    SymbolKind::Function,
                    "a.cs",
                    1,
                    3,
                ),
            ],
            vec![
                (
                    "h.cs",
                    "csharp",
                    "class FooHandler : IRequestHandler<Foo, Unit>\n{\n    void Handle(Foo req) { }\n}\n",
                ),
                (
                    "a.cs",
                    "csharp",
                    "void go()\n{\n    mediator.Send(new Foo());\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "go"
                    && e.target.as_deref() == Some("handle")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a mediatr send edge: {edges:?}"
        );
    }

    #[test]
    fn mediatr_send_without_handler_is_silent() {
        let edges = run(
            &MediatrDispatchSynthesizer,
            vec![symbol_at(
                "go",
                "go",
                "csharp",
                SymbolKind::Function,
                "a.cs",
                1,
                3,
            )],
            vec![(
                "a.cs",
                "csharp",
                "void go()\n{\n    mediator.Send(new Bar());\n}\n",
            )],
        );
        assert!(edges.is_empty(), "no handler registered for Bar: {edges:?}");
    }

    #[test]
    fn sidekiq_perform_async_resolves_to_worker() {
        let edges = run(
            &SidekiqDispatchSynthesizer,
            vec![
                symbol_at(
                    "cls:worker",
                    "BillingWorker",
                    "ruby",
                    SymbolKind::Class,
                    "w.rb",
                    1,
                    5,
                ),
                symbol_at(
                    "m:perform",
                    "perform",
                    "ruby",
                    SymbolKind::Method,
                    "w.rb",
                    3,
                    4,
                ),
                symbol_at(
                    "fn:kick",
                    "kick",
                    "ruby",
                    SymbolKind::Function,
                    "c.rb",
                    1,
                    3,
                ),
            ],
            vec![
                (
                    "w.rb",
                    "ruby",
                    "class BillingWorker\n  include Sidekiq::Job\n  def perform\n  end\nend",
                ),
                (
                    "c.rb",
                    "ruby",
                    "def kick\n  BillingWorker.perform_async(1)\nend",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "fn:kick"
                    && e.target.as_deref() == Some("m:perform")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a sidekiq enqueue edge: {edges:?}"
        );
    }

    #[test]
    fn sidekiq_class_without_mixin_is_not_a_worker() {
        let edges = run(
            &SidekiqDispatchSynthesizer,
            vec![
                symbol_at(
                    "cls:plain",
                    "BillingWorker",
                    "ruby",
                    SymbolKind::Class,
                    "w.rb",
                    1,
                    5,
                ),
                symbol_at(
                    "m:perform",
                    "perform",
                    "ruby",
                    SymbolKind::Method,
                    "w.rb",
                    3,
                    4,
                ),
                symbol_at(
                    "fn:kick",
                    "kick",
                    "ruby",
                    SymbolKind::Function,
                    "c.rb",
                    1,
                    3,
                ),
            ],
            vec![
                (
                    "w.rb",
                    "ruby",
                    "class BillingWorker\n  def perform\n  end\nend",
                ),
                (
                    "c.rb",
                    "ruby",
                    "def kick\n  BillingWorker.perform_async(1)\nend",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "no `include Sidekiq::Job` → not a worker: {edges:?}"
        );
    }

    #[test]
    fn erlang_behaviour_dispatch_resolves_to_implementer() {
        let edges = run(
            &ErlangBehaviourSynthesizer,
            vec![
                symbol_at(
                    "mod:beh",
                    "my_beh",
                    "erlang",
                    SymbolKind::Module,
                    "beh.erl",
                    1,
                    2,
                ),
                symbol_at(
                    "mod:impl",
                    "my_impl",
                    "erlang",
                    SymbolKind::Module,
                    "impl.erl",
                    1,
                    4,
                ),
                with_qn(
                    symbol_at(
                        "fn:greet",
                        "greet",
                        "erlang",
                        SymbolKind::Function,
                        "impl.erl",
                        4,
                        4,
                    ),
                    "my_impl::greet/1",
                ),
                symbol_at(
                    "mod:app",
                    "app",
                    "erlang",
                    SymbolKind::Module,
                    "app.erl",
                    1,
                    3,
                ),
                symbol_at(
                    "fn:start",
                    "start",
                    "erlang",
                    SymbolKind::Function,
                    "app.erl",
                    2,
                    3,
                ),
            ],
            vec![
                (
                    "beh.erl",
                    "erlang",
                    "-module(my_beh).\n-callback greet(X) -> ok.",
                ),
                (
                    "impl.erl",
                    "erlang",
                    "-module(my_impl).\n-behaviour(my_beh)\n-export([greet/1]).\ngreet(X) -> ok.",
                ),
                (
                    "app.erl",
                    "erlang",
                    "-module(app).\nstart() ->\n    Handler:greet(a).",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "fn:start"
                    && e.target.as_deref() == Some("fn:greet")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected an erlang behaviour edge: {edges:?}"
        );
    }

    #[test]
    fn erlang_non_callback_dispatch_is_silent() {
        let edges = run(
            &ErlangBehaviourSynthesizer,
            vec![
                symbol_at(
                    "mod:beh",
                    "my_beh",
                    "erlang",
                    SymbolKind::Module,
                    "beh.erl",
                    1,
                    2,
                ),
                symbol_at(
                    "fn:start",
                    "start",
                    "erlang",
                    SymbolKind::Function,
                    "app.erl",
                    2,
                    3,
                ),
            ],
            vec![
                (
                    "beh.erl",
                    "erlang",
                    "-module(my_beh).\n-callback greet(X) -> ok.",
                ),
                ("app.erl", "erlang", "start() ->\n    Handler:other(a)."),
            ],
        );
        assert!(
            edges.is_empty(),
            "`other` is not a declared callback: {edges:?}"
        );
    }

    #[test]
    fn laravel_event_resolves_to_listener() {
        let edges = run(
            &LaravelEventSynthesizer,
            vec![
                symbol_at(
                    "m:handle",
                    "handle",
                    "php",
                    SymbolKind::Method,
                    "h.php",
                    2,
                    2,
                ),
                symbol_at(
                    "fn:fire",
                    "fire_it",
                    "php",
                    SymbolKind::Function,
                    "a.php",
                    1,
                    3,
                ),
            ],
            vec![
                (
                    "h.php",
                    "php",
                    "class H {\n    public function handle(Ping $e) {}\n}\n",
                ),
                (
                    "a.php",
                    "php",
                    "function fire_it() {\n    event(new Ping());\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "fn:fire"
                    && e.target.as_deref() == Some("m:handle")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::EventSynthesized
                    && e.resolved
            }),
            "expected a laravel event edge: {edges:?}"
        );
    }

    #[test]
    fn laravel_event_without_listener_is_silent() {
        let edges = run(
            &LaravelEventSynthesizer,
            vec![symbol_at(
                "fn:fire",
                "fire_it",
                "php",
                SymbolKind::Function,
                "a.php",
                1,
                3,
            )],
            vec![(
                "a.php",
                "php",
                "function fire_it() {\n    event(new Unknown());\n}\n",
            )],
        );
        assert!(
            edges.is_empty(),
            "no listener declared for Unknown: {edges:?}"
        );
    }

    #[test]
    fn go_grpc_stub_resolves_to_impl() {
        let edges = run(
            &GoGrpcStubImplSynthesizer,
            vec![
                symbol_at(
                    "st:unimpl",
                    "UnimplementedFooServer",
                    "go",
                    SymbolKind::Struct,
                    "x_grpc.pb.go",
                    2,
                    2,
                ),
                with_qn(
                    symbol_at(
                        "m:stubSayHi",
                        "SayHi",
                        "go",
                        SymbolKind::Method,
                        "x_grpc.pb.go",
                        3,
                        5,
                    ),
                    "UnimplementedFooServer::SayHi",
                ),
                symbol_at(
                    "st:foo",
                    "FooServer",
                    "go",
                    SymbolKind::Struct,
                    "impl.go",
                    2,
                    4,
                ),
                with_qn(
                    symbol_at(
                        "m:implSayHi",
                        "SayHi",
                        "go",
                        SymbolKind::Method,
                        "impl.go",
                        5,
                        7,
                    ),
                    "FooServer::SayHi",
                ),
            ],
            vec![
                (
                    "x_grpc.pb.go",
                    "go",
                    "package x\n\ntype UnimplementedFooServer struct{}\n\nfunc (U *UnimplementedFooServer) SayHi() {}\n",
                ),
                (
                    "impl.go",
                    "go",
                    "package x\n\ntype FooServer struct {\n    UnimplementedFooServer\n}\n\nfunc (s *FooServer) SayHi() {}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "m:stubSayHi"
                    && e.target.as_deref() == Some("m:implSayHi")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
            }),
            "expected a go-grpc stub→impl edge: {edges:?}"
        );
    }

    #[test]
    fn go_grpc_stub_in_handwritten_file_is_silent() {
        let edges = run(
            &GoGrpcStubImplSynthesizer,
            vec![
                symbol_at(
                    "st:unimpl",
                    "UnimplementedFooServer",
                    "go",
                    SymbolKind::Struct,
                    "foo.go",
                    2,
                    2,
                ),
                with_qn(
                    symbol_at(
                        "m:stubSayHi",
                        "SayHi",
                        "go",
                        SymbolKind::Method,
                        "foo.go",
                        3,
                        4,
                    ),
                    "UnimplementedFooServer::SayHi",
                ),
                symbol_at(
                    "st:foo",
                    "FooServer",
                    "go",
                    SymbolKind::Struct,
                    "impl.go",
                    2,
                    4,
                ),
                with_qn(
                    symbol_at(
                        "m:implSayHi",
                        "SayHi",
                        "go",
                        SymbolKind::Method,
                        "impl.go",
                    5,
                        7,
                    ),
                    "FooServer::SayHi",
                ),
            ],
            vec![
                (
                    "foo.go",
                    "go",
                    "package x\n\ntype UnimplementedFooServer struct{}\n\nfunc (U *UnimplementedFooServer) SayHi() {}\n",
                ),
                (
                    "impl.go",
                    "go",
                    "package x\n\ntype FooServer struct {\n    UnimplementedFooServer\n}\n\nfunc (s *FooServer) SayHi() {}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "only generated stub files bridge: {edges:?}"
        );
    }

    #[test]
    fn gin_dispatcher_links_registered_handlers() {
        let edges = run(
            &GinMiddlewareChainSynthesizer,
            vec![
                symbol_at(
                    "m:serve",
                    "ServeHTTP",
                    "go",
                    SymbolKind::Method,
                    "d.go",
                    2,
                    4,
                ),
                symbol_at(
                    "fn:hello",
                    "hello",
                    "go",
                    SymbolKind::Function,
                    "r.go",
                    2,
                    2,
                ),
            ],
            vec![
                (
                    "d.go",
                    "go",
                    "package p\n\nfunc (g *Gate) ServeHTTP() {\n    g.handlers[0](r)\n}\n",
                ),
                (
                    "r.go",
                    "go",
                    "package p\n\nfunc hello() {}\n\nfunc main() {\n    r.GET(\"/hello\", hello)\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "m:serve"
                    && e.target.as_deref() == Some("fn:hello")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a gin dispatch edge: {edges:?}"
        );
    }

    #[test]
    fn gin_registration_without_handler_is_silent() {
        let edges = run(
            &GinMiddlewareChainSynthesizer,
            vec![symbol_at(
                "m:serve",
                "ServeHTTP",
                "go",
                SymbolKind::Method,
                "d.go",
                2,
                4,
            )],
            vec![
                (
                    "d.go",
                    "go",
                    "package p\n\nfunc (g *Gate) ServeHTTP() {\n    g.handlers[0](r)\n}\n",
                ),
                (
                    "r.go",
                    "go",
                    "package p\n\nfunc main() {\n    r.GET(\"/hello\")\n}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a route with no handler argument registers nothing: {edges:?}"
        );
    }

    #[test]
    fn goframe_route_links_pointer_param_handler() {
        let edges = run(
            &GoframeRouteSynthesizer,
            vec![
                with_qn(
                    symbol_at(
                        "route:home",
                        "route:home",
                        "go",
                        SymbolKind::Function,
                        "g/routes.go",
                        1,
                        1,
                    ),
                    "x::goframe-route:Req",
                ),
                with_sig(
                    symbol_at("m:get", "Get", "go", SymbolKind::Method, "g/ctrl.go", 2, 3),
                    "func (c *Ctrl) Get(req *Req)",
                ),
            ],
            vec![
                ("g/routes.go", "go", "package g\n"),
                (
                    "g/ctrl.go",
                    "go",
                    "package g\n\nfunc (c *Ctrl) Get(req *Req) {\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "route:home"
                    && e.target.as_deref() == Some("m:get")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::BridgeStatic
                    && e.resolved
            }),
            "expected a goframe route edge: {edges:?}"
        );
    }

    #[test]
    fn goframe_without_route_marker_is_silent() {
        let edges = run(
            &GoframeRouteSynthesizer,
            vec![
                symbol_at(
                    "route:home",
                    "home",
                    "go",
                    SymbolKind::Function,
                    "g/routes.go",
                    1,
                    1,
                ),
                with_sig(
                    symbol_at("m:get", "Get", "go", SymbolKind::Method, "g/ctrl.go", 2, 3),
                    "func (c *Ctrl) Get(req *Req)",
                ),
            ],
            vec![
                ("g/routes.go", "go", "package g\n"),
                (
                    "g/ctrl.go",
                    "go",
                    "package g\n\nfunc (c *Ctrl) Get(req *Req) {\n}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "no `::goframe-route:` marker → the pass is a no-op: {edges:?}"
        );
    }

    #[test]
    fn go_func_field_links_dispatch_to_value() {
        let edges = run(
            &GoFuncFieldSynthesizer,
            vec![
                symbol_at(
                    "st:disc",
                    "Discovery",
                    "go",
                    SymbolKind::Struct,
                    "a/disc.go",
                    1,
                    3,
                ),
                symbol_at(
                    "fn:refresh",
                    "refresh",
                    "go",
                    SymbolKind::Function,
                    "a/run.go",
                    3,
                    3,
                ),
                symbol_at(
                    "fn:run",
                    "run",
                    "go",
                    SymbolKind::Function,
                    "a/run.go",
                    5,
                    8,
                ),
            ],
            vec![
                (
                    "a/disc.go",
                    "go",
                    "package a\n\ntype Discovery struct {\n    RefreshF func()\n}\n",
                ),
                (
                    "a/run.go",
                    "go",
                    "package a\n\nfunc refresh() {}\n\nfunc run() {\n    d := Discovery{RefreshF: refresh}\n    d.RefreshF()\n}\n",
                ),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "fn:run"
                    && e.target.as_deref() == Some("fn:refresh")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a go func-field edge: {edges:?}"
        );
    }

    #[test]
    fn go_non_func_field_is_silent() {
        let edges = run(
            &GoFuncFieldSynthesizer,
            vec![
                symbol_at(
                    "st:plain",
                    "Plain",
                    "go",
                    SymbolKind::Struct,
                    "a/p.go",
                    1,
                    3,
                ),
                symbol_at("fn:go", "go", "go", SymbolKind::Function, "a/run.go", 1, 3),
            ],
            vec![
                (
                    "a/p.go",
                    "go",
                    "package a\n\ntype Plain struct {\n    X string\n}\n",
                ),
                (
                    "a/run.go",
                    "go",
                    "package a\n\nfunc go() {\n    d := Plain{}\n}\n",
                ),
            ],
        );
        assert!(
            edges.is_empty(),
            "a non-func field is never a callback: {edges:?}"
        );
    }

    // -- batch 8: HTTP route registration -> handler ----------------------

    #[test]
    fn express_route_links_to_handler() {
        let edges = run(
            &ExpressRouteSynthesizer,
            vec![
                symk("fn:getUser", "getUser", "typescript", SymbolKind::Function, "routes.ts", 5, 9, None),
                symk("fn:unknown", "unknown", "typescript", SymbolKind::Function, "other.ts", 1, 2, None),
            ],
            vec![(
                "routes.ts",
                "typescript",
                "import express from 'express'\nconst app = express()\n\nfunction getUser() {}\napp.get('/users/:id', getUser)\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.ts::express:GET /users/:id"
                    && e.target.as_deref() == Some("fn:getUser")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected an express route edge: {edges:?}"
        );
    }

    #[test]
    fn express_route_without_import_is_silent() {
        let edges = run(
            &ExpressRouteSynthesizer,
            vec![symk(
                "fn:getUser",
                "getUser",
                "typescript",
                SymbolKind::Function,
                "x.ts",
                1,
                2,
                None,
            )],
            vec![(
                "x.ts",
                "typescript",
                "const app = something()\napp.get('/users', getUser)\n",
            )],
        );
        assert!(
            edges.is_empty(),
            "no express import -> no express routes: {edges:?}"
        );
    }

    #[test]
    fn elysia_route_links_to_handler() {
        let edges = run(
            &ElysiaRouteSynthesizer,
            vec![symk(
                "fn:list",
                "list",
                "typescript",
                SymbolKind::Function,
                "app.ts",
                3,
                4,
                None,
            )],
            vec![(
                "app.ts",
                "typescript",
                "import { Elysia } from 'elysia'\nconst app = new Elysia()\nfunction list() {}\napp.get('/items', list)\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "app.ts::elysia:GET /items"
                    && e.target.as_deref() == Some("fn:list")
                    && e.resolved
            }),
            "expected an elysia route edge: {edges:?}"
        );
    }

    #[test]
    fn nestjs_decorated_method_is_a_route() {
        let edges = run(
            &NestjsControllerSynthesizer,
            vec![
                symk("cls:ctrl", "UserCtrl", "typescript", SymbolKind::Class, "c.ts", 3, 7, None),
                symk("m:find", "find", "typescript", SymbolKind::Method, "c.ts", 5, 5, None),
                symk("m:plain", "plain", "typescript", SymbolKind::Method, "c.ts", 6, 6, None),
            ],
            vec![(
                "c.ts",
                "typescript",
                "import { Controller, Get } from '@nestjs/common'\n@Controller('users')\nclass UserCtrl {\n  @Get(':id')\n  find() {}\n  plain() {}\n}\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "c.ts::nestjs:GET find"
                    && e.target.as_deref() == Some("m:find")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a nestjs route edge: {edges:?}"
        );
        assert!(
            !edges.iter().any(|e| e.target.as_deref() == Some("m:plain")),
            "a method without an http decorator is not a route: {edges:?}"
        );
    }

    #[test]
    fn nuxt_page_and_api_are_routes() {
        let edges = run(
            &NuxtPageSynthesizer,
            vec![
                symk("mod:page", "index", "vue", SymbolKind::Module, "pages/index.vue", 1, 1, None),
                symk("fn:handler", "handler", "typescript", SymbolKind::Function, "server/api/items.ts", 2, 3, None),
            ],
            vec![
                ("pages/index.vue", "vue", "<template><div/></template>\n<script>import { defineNuxtComponent } from '#imports'\n</script>"),
                ("server/api/items.ts", "typescript", "export default async function handler() {}\n"),
            ],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "pages/index.vue::nuxt:* /"),
            "the pages/index.vue file is the root route: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "server/api/items.ts::nuxt:* /api/items"
                    && e.target.as_deref() == Some("fn:handler")
            }),
            "the server/api file is an endpoint: {edges:?}"
        );
    }

    #[test]
    fn django_urls_link_to_view() {
        let edges = run(
            &DjangoRouteSynthesizer,
            vec![symk(
                "fn:user_list",
                "user_list",
                "python",
                SymbolKind::Function,
                "views.py",
                1,
                2,
                None,
            )],
            vec![(
                "urls.py",
                "python",
                "from django.urls import path\nurlpatterns = [path('users/', views.user_list)]\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "urls.py::django:* users/"
                    && e.target.as_deref() == Some("fn:user_list")
                    && e.resolved
            }),
            "expected a django route edge: {edges:?}"
        );
    }

    #[test]
    fn flask_route_links_decorated_function() {
        let edges = run(
            &FlaskRouteSynthesizer,
            vec![symk(
                "fn:index",
                "index",
                "python",
                SymbolKind::Function,
                "app.py",
                4,
                5,
                None,
            )],
            vec![(
                "app.py",
                "python",
                "from flask import Flask\napp = Flask(__name__)\n@app.route('/')\ndef index():\n    pass\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "app.py::flask:* /"
                    && e.target.as_deref() == Some("fn:index")
                    && e.resolved
            }),
            "expected a flask route edge: {edges:?}"
        );
    }

    #[test]
    fn flask_http_method_decorator_keeps_method() {
        let edges = run(
            &FastapiRouteSynthesizer,
            vec![symk(
                "fn:create",
                "create",
                "python",
                SymbolKind::Function,
                "api.py",
                4,
                5,
                None,
            )],
            vec![(
                "api.py",
                "python",
                "from fastapi import FastAPI\napp = FastAPI()\n@app.post('/items')\ndef create():\n    pass\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "api.py::fastapi:POST /items"
                    && e.target.as_deref() == Some("fn:create")
            }),
            "expected a fastapi route edge: {edges:?}"
        );
    }

    #[test]
    fn play_routes_file_links_to_action() {
        let edges = run(
            &PlayRouteSynthesizer,
            vec![symk(
                "m:index",
                "index",
                "java",
                SymbolKind::Method,
                "Application.java",
                2,
                3,
                None,
            )],
            vec![(
                "conf/routes",
                "scala",
                "GET     /            controllers.Application.index\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "conf/routes::play:GET /"
                    && e.target.as_deref() == Some("m:index")
                    && e.resolved
            }),
            "expected a play route edge: {edges:?}"
        );
    }

    #[test]
    fn vapor_named_handler_resolves_and_closure_is_unresolved() {
        let edges = run(
            &VaporRouteSynthesizer,
            vec![symk(
                "fn:list",
                "list",
                "swift",
                SymbolKind::Function,
                "routes.swift",
                2,
                3,
                None,
            )],
            vec![(
                "routes.swift",
                "swift",
                "import Vapor\nfunc list() {}\napp.get(\"items\", list)\napp.get(\"home\") { _ in } // closure: no readable handler\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.swift::vapor:GET items"
                    && e.target.as_deref() == Some("fn:list")
                    && e.resolved
            }),
            "expected a resolved vapor route edge: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| { e.source == "routes.swift::vapor:GET home" && !e.resolved }),
            "a closure handler leaves the route unresolved: {edges:?}"
        );
    }

    #[test]
    fn fastify_chain_and_object_routes_link_to_handlers() {
        let edges = run(
            &FastifyRouteSynthesizer,
            vec![
                symk(
                    "fn:list",
                    "list",
                    "typescript",
                    SymbolKind::Function,
                    "routes.ts",
                    3,
                    4,
                    None,
                ),
                symk(
                    "fn:create",
                    "create",
                    "typescript",
                    SymbolKind::Function,
                    "routes.ts",
                    5,
                    6,
                    None,
                ),
            ],
            vec![(
                "routes.ts",
                "typescript",
                "import fastify from 'fastify'\nconst app = fastify()\nfunction list() {}\nfunction create() {}\napp.get('/users', list)\napp.route({\n  method: 'POST',\n  url: '/users',\n  handler: create\n})\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.ts::fastify:GET /users"
                    && e.target.as_deref() == Some("fn:list")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved fastify chain route edge: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.ts::fastify:POST /users"
                    && e.target.as_deref() == Some("fn:create")
                    && e.resolved
            }),
            "expected a resolved fastify object route edge: {edges:?}"
        );
    }

    #[test]
    fn fastify_object_closure_handler_is_unresolved() {
        let edges = run(
            &FastifyRouteSynthesizer,
            vec![],
            vec![(
                "routes.ts",
                "typescript",
                "import fastify from 'fastify'\nconst app = fastify()\napp.route({\n  method: 'GET',\n  url: '/anon',\n  handler: (request, reply) => {\n    reply.send()\n  }\n})\n",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| { e.source == "routes.ts::fastify:GET /anon" && !e.resolved }),
            "an arrow-function handler leaves the route unresolved: {edges:?}"
        );
    }

    #[test]
    fn fastify_without_import_is_silent() {
        let edges = run(
            &FastifyRouteSynthesizer,
            vec![symk(
                "fn:list",
                "list",
                "typescript",
                SymbolKind::Function,
                "x.ts",
                1,
                2,
                None,
            )],
            vec![(
                "x.ts",
                "typescript",
                "const app = something()\napp.get('/users', list)\n",
            )],
        );
        assert!(
            edges.is_empty(),
            "no fastify import -> no fastify routes: {edges:?}"
        );
    }

    #[test]
    fn koa_router_links_to_handler() {
        let edges = run(
            &KoaRouterSynthesizer,
            vec![symk(
                "fn:show",
                "show",
                "typescript",
                SymbolKind::Function,
                "routes.ts",
                3,
                4,
                None,
            )],
            vec![(
                "routes.ts",
                "typescript",
                "import Router from 'koa-router'\nconst router = new Router()\nfunction show() {}\nrouter.get('/users', show)\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.ts::koa:GET /users"
                    && e.target.as_deref() == Some("fn:show")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved koa route edge: {edges:?}"
        );
    }

    #[test]
    fn next_api_route_links_to_exported_handler() {
        let edges = run(
            &NextApiRouteSynthesizer,
            vec![symk(
                "fn:GET",
                "GET",
                "typescript",
                SymbolKind::Function,
                "app/api/users/route.ts",
                1,
                3,
                None,
            )],
            vec![(
                "app/api/users/route.ts",
                "typescript",
                "export async function GET(request: Request) {\n  return Response.json([])\n}\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "app/api/users/route.ts::next-api:GET users"
                    && e.target.as_deref() == Some("fn:GET")
                    && e.resolved
            }),
            "expected a resolved next-api route edge: {edges:?}"
        );
    }

    #[test]
    fn next_api_const_export_is_unresolved_and_non_api_is_silent() {
        let edges = run(
            &NextApiRouteSynthesizer,
            vec![],
            vec![
                (
                    "app/api/users/route.ts",
                    "typescript",
                    "export const POST = (req: Request) => {\n  return Response.json({})\n}\n",
                ),
                ("app/page.tsx", "typescript", "export function GET() {}\n"),
            ],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "app/api/users/route.ts::next-api:POST users" && !e.resolved
            }),
            "an arrow-function export leaves the route unresolved: {edges:?}"
        );
        assert!(
            !edges.iter().any(|e| e.source.contains("page.tsx")),
            "a non-api route file produces no edges: {edges:?}"
        );
    }

    #[test]
    fn sinatra_dotted_route_links_to_handler() {
        let edges = run(
            &SinatraRouteSynthesizer,
            vec![symk(
                "fn:show",
                "show",
                "ruby",
                SymbolKind::Method,
                "app.rb",
                3,
                4,
                None,
            )],
            vec![(
                "app.rb",
                "ruby",
                "require 'sinatra'\nclass Users\n  def show; end\nend\nget '/users' => 'Users#show'\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "app.rb::sinatra:GET /users"
                    && e.target.as_deref() == Some("fn:show")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved sinatra dotted route edge: {edges:?}"
        );
    }

    #[test]
    fn sinatra_inline_block_is_unresolved() {
        let edges = run(
            &SinatraRouteSynthesizer,
            vec![],
            vec![(
                "app.rb",
                "ruby",
                "require 'sinatra'\nget '/users' do\n  'hi'\nend\n",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| { e.source == "app.rb::sinatra:GET /users" && !e.resolved }),
            "an inline block handler leaves the route unresolved: {edges:?}"
        );
    }

    #[test]
    fn chi_routes_link_to_handlers() {
        let edges = run(
            &ChiRouteSynthesizer,
            vec![symk(
                "fn:listUsers",
                "listUsers",
                "go",
                SymbolKind::Function,
                "main.go",
                3,
                4,
                None,
            )],
            vec![(
                "main.go",
                "go",
                "package main\nimport \"github.com/go-chi/chi\"\nfunc listUsers() {}\nr.Get(\"/users\", listUsers)\nr.Method(http.MethodGet, \"/users\", listUsers)\n",
            )],
        );
        // Both forms name the same route node; the `seen` set dedups.
        let matching: Vec<&SynthesizedEdge> = edges
            .iter()
            .filter(|e| e.source == "main.go::chi:GET /users")
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "the chain and Method forms share one route node: {edges:?}"
        );
        assert!(
            matching[0].target.as_deref() == Some("fn:listUsers")
                && matching[0].resolved
                && matching[0].kind == CodeEdgeKind::Calls
                && matching[0].level == SynthesisLevel::CallbackSynthesized,
            "expected a resolved chi route edge: {edges:?}"
        );
    }

    #[test]
    fn echo_route_links_to_handler() {
        let edges = run(
            &EchoRouteSynthesizer,
            vec![symk(
                "fn:listUsers",
                "listUsers",
                "go",
                SymbolKind::Function,
                "main.go",
                3,
                4,
                None,
            )],
            vec![(
                "main.go",
                "go",
                "package main\nimport \"github.com/labstack/echo\"\nfunc listUsers() {}\ne.GET(\"/users\", listUsers)\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "main.go::echo:GET /users"
                    && e.target.as_deref() == Some("fn:listUsers")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved echo route edge: {edges:?}"
        );
    }

    #[test]
    fn gin_route_links_to_handler() {
        let edges = run(
            &GinRouteSynthesizer,
            vec![symk(
                "fn:listUsers",
                "listUsers",
                "go",
                SymbolKind::Function,
                "main.go",
                3,
                4,
                None,
            )],
            vec![(
                "main.go",
                "go",
                "package main\nimport \"github.com/gin-gonic/gin\"\nfunc listUsers() {}\nr.GET(\"/users\", listUsers)\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "main.go::gin:GET /users"
                    && e.target.as_deref() == Some("fn:listUsers")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved gin route edge: {edges:?}"
        );
    }

    #[test]
    fn actix_web_routes_link_to_handlers() {
        let edges = run(
            &ActixWebRouteSynthesizer,
            vec![
                symk("fn:create", "create", "rust", SymbolKind::Function, "main.rs", 3, 4, None),
                symk("fn:list", "list", "rust", SymbolKind::Function, "main.rs", 5, 6, None),
            ],
            vec![(
                "main.rs",
                "rust",
                "use actix_web::{App, web};\nasync fn main() {\n  let app = App::new().service(\n    web::scope(\"/api\").route(\"/users\", web::get().to(list))\n  ).service(\n    web::resource(\"/users\").route(web::post().to(users::create))\n  );\n}\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "main.rs::actix:GET /api/users"
                    && e.target.as_deref() == Some("fn:list")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved actix scope route edge: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "main.rs::actix:POST /users"
                    && e.target.as_deref() == Some("fn:create")
                    && e.resolved
            }),
            "expected a resolved actix resource route edge: {edges:?}"
        );
    }

    #[test]
    fn rocket_attribute_routes_link_to_functions() {
        let edges = run(
            &RocketRouteSynthesizer,
            vec![symk(
                "fn:listUsers",
                "listUsers",
                "rust",
                SymbolKind::Function,
                "main.rs",
                3,
                4,
                None,
            )],
            vec![(
                "main.rs",
                "rust",
                "use rocket::Request;\n#[get(\"/users\")]\npub fn listUsers(req: &Request) -> &'static str { \"ok\" }\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "main.rs::rocket:GET /users"
                    && e.target.as_deref() == Some("fn:listUsers")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved rocket route edge: {edges:?}"
        );
    }

    #[test]
    fn rocket_attribute_without_function_is_unresolved() {
        let edges = run(
            &RocketRouteSynthesizer,
            vec![],
            vec![(
                "main.rs",
                "rust",
                "use rocket::Request;\n#[delete(\"/users\")]\nstruct DeleteMarker;\n",
            )],
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "main.rs::rocket:DELETE /users" && !e.resolved),
            "a route attribute not followed by a function stays unresolved: {edges:?}"
        );
    }

    #[test]
    fn laravel_routes_link_to_controller_methods() {
        let edges = run(
            &LaravelRouteSynthesizer,
            vec![
                symk(
                    "m:show",
                    "show",
                    "php",
                    SymbolKind::Method,
                    "routes.php",
                    3,
                    4,
                    None,
                ),
                symk(
                    "m:store",
                    "store",
                    "php",
                    SymbolKind::Method,
                    "routes.php",
                    5,
                    6,
                    None,
                ),
            ],
            vec![(
                "routes.php",
                "php",
                "<?php\nuse Illuminate\\Support\\Facades\\Route;\nRoute::get('/users', [UserController::class, 'show']);\nRoute::post('/users', 'UserController@store');\nRoute::delete('/users/{id}', function ($request) { return $request; });\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.php::laravel:GET /users"
                    && e.target.as_deref() == Some("m:show")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved laravel array-form route edge: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "routes.php::laravel:POST /users"
                    && e.target.as_deref() == Some("m:store")
                    && e.resolved
            }),
            "expected a resolved laravel string-form route edge: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| { e.source == "routes.php::laravel:DELETE /users/{id}" && !e.resolved }),
            "a closure handler leaves the route unresolved: {edges:?}"
        );
    }

    #[test]
    fn spring_mvc_controller_methods_are_routes() {
        let edges = run(
            &SpringMvcRouteSynthesizer,
            vec![
                symk(
                    "cls:ctrl",
                    "UserController",
                    "java",
                    SymbolKind::Class,
                    "c.java",
                    3,
                    8,
                    None,
                ),
                symk("m:list", "list", "java", SymbolKind::Method, "c.java", 5, 5, None),
                symk(
                    "m:remove",
                    "remove",
                    "java",
                    SymbolKind::Method,
                    "c.java",
                    7,
                    7,
                    None,
                ),
            ],
            vec![(
                "c.java",
                "java",
                "import org.springframework.web.bind.annotation.*;\n@RestController\nclass UserController {\n  @GetMapping\n  public void list() {}\n  @DeleteMapping\n  public void remove() {}\n}\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "c.java::spring-mvc:GET list"
                    && e.target.as_deref() == Some("m:list")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved spring-mvc route edge: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "c.java::spring-mvc:DELETE remove"
                    && e.target.as_deref() == Some("m:remove")
                    && e.resolved
            }),
            "expected a resolved spring-mvc delete route edge: {edges:?}"
        );
    }

    #[test]
    fn phoenix_router_routes_link_to_actions() {
        let edges = run(
            &PhoenixRouterSynthesizer,
            vec![symk(
                "fn:index",
                "index",
                "elixir",
                SymbolKind::Function,
                "router.ex",
                4,
                4,
                None,
            )],
            vec![(
                "router.ex",
                "elixir",
                "defmodule Web.Router do\n  use Phoenix.Router\n  scope \"/api\" do\n    get \"/users\", UserController, :index\n    resources \"/users\", UserController\n  end\nend\n",
            )],
        );
        assert!(
            edges.iter().any(|e| {
                e.source == "router.ex::phoenix:GET /api/users"
                    && e.target.as_deref() == Some("fn:index")
                    && e.kind == CodeEdgeKind::Calls
                    && e.level == SynthesisLevel::CallbackSynthesized
                    && e.resolved
            }),
            "expected a resolved phoenix route edge with scope prefix: {edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.source == "router.ex::phoenix:* /api/users" && !e.resolved),
            "resources expansion has no single readable handler: {edges:?}"
        );
    }
}
