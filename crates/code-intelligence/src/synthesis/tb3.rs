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
use crate::{CodeEdgeKind, SymbolKind};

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
}
