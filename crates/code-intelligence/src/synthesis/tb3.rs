//! B3 (P3, W-3.1) — framework navigation / link synthesizers (clean-room design
//! port of upstream Track B's router link passes: `nextLinkEdges`,
//! `reactRouterLinkEdges`, `tanstackLinkEdges`, `vueRouterLinkEdges`,
//! `svelteKitLinkEdges`).
//!
//! These synthesizers are strictly additive and level-labeled (INV-11): they
//! emit `SynthesizedEdge`s that are never `static_exact`. A navigation /
//! markup link (`<Link>`, `<a>`, `<router-link>`) lowers to a `References`
//! edge (a `navigates` hop — the graph edge-kind set has no dedicated
//! `navigates`), carrying the `BridgeStatic` level label.
//!
//! Design invariants preserved (verbatim behaviour from the existing Track B
//! bridge passes):
//! 1. **A tie links nothing** — a route path that resolves to more than one
//!    candidate symbol yields no edge (an edge onto the wrong page is worse
//!    than none); a single candidate resolves; no candidate leaves the edge
//!    `unresolved` (never guessed).
//! 2. **Only literal destinations** — a computed `href`/`to` (identifier,
//!    template hole, `?` query) is never read; only a quoted literal path is
//!    bridged.
//! 3. **Internal only** — an external link (`http://`, `https://`, `//`,
//!    `mailto:`) is not a navigation into the app graph; it is skipped.
//! 4. **Framework disambiguation by import** — `<Link to>` is shared by React
//!    Router and TanStack Router; the file's import names which one, and a
//!    file that imports neither leaves the link ambiguous (no edge).
//!
//! Gate: each synthesizer runs only on files whose language + framework import
//! (or SFC extension) indicates the framework, mirroring the upstream per-pass
//! `gate` (a pass whose input is provably empty is skipped).

use super::{LanguageSynthesizer, SynthesisContext, SynthesizedEdge, SynthesisLevel};
use crate::CodeEdgeKind;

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
fn tag_attr<'a>(
    line: &'a str,
    tags: &[&str],
    attrs: &[&str],
) -> Option<&'a str> {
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
            ) || path.contains("/app/") || path.contains("/pages/");
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                // `<Link href="...">` (next/link) and internal `<a href="...">`.
                if let Some(value) = tag_attr(line, &["<Link ", "<Link>", "<a ", "<a>"], &["href"]) {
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
            if uses_framework(
                content,
                &["@tanstack/react-router", "@tanstack/router"],
            ) {
                continue;
            }
            if !gate {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                if let Some(value) = tag_attr(line, &["<Link ", "<Link>", "<NavLink ", "<NavLink>"], &["to"]) {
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
            let gate = uses_framework(
                content,
                &["@tanstack/react-router", "@tanstack/router"],
            );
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
            // Router, not SvelteKit — leave them to that pass.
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

/// A client call site: `(verb, path)` — `verb` is `None` when the call does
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
                        let handler = match next.and_then(|n| n.split(|c: char| !c.is_alphanumeric() && c != '_').next()) {
                            Some(h) if !h.is_empty() && h.chars().next().unwrap().is_ascii_alphabetic() => h.to_string(),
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
        // `fetch('path')` / `$fetch('path')` / `ofetch('path')` — verb unknown.
        for marker in ["fetch(", "$fetch(", "ofetch(", "ky(", "got(", "useFetch(", "useSWR("] {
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
        // `<lib>.<verb>('path')` — the verb names the method. A route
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
                    || matches!(receiver, "app" | "router" | "route" | "server" | "http" | "express")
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
        let mut seen: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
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
                    let mut handlers: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
                    for route in &matched {
                        handlers.insert(route.handler.as_str());
                    }
                    if handlers.len() > 1 {
                        continue; // ambiguous route: tie links nothing
                    }
                    let handler = handlers.iter().next().copied();
                    let Some((target, resolved)) = handler.and_then(|h| resolve_handler(ctx, h)) else {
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
/// MockMvc (`perform(post("…"))`, `mockMvc.post("…")`,
/// `request(HttpMethod.GET, "…")`), WebTestClient (`.get().uri("…")`),
/// RestTemplate / RestAssured (`<recv>.<method>("…")`), and Laravel
/// (`$this->postJson("…")`, `->get("…")`). Only a literal path is read.
fn collect_test_sites(line: &str) -> Vec<(Option<&'static str>, String)> {
    let mut sites: Vec<(Option<&'static str>, String)> = Vec::new();
    let test_verbs = [
        "get", "post", "put", "patch", "delete", "head", "options",
    ];
    // MockMvc builder: `perform(post("…"))` / `perform(get("…"))`.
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
    // MockMvc / RestAssured / RestTemplate: `<recv>.<method>("…")`.
    for method in [
        "getForEntity", "getForObject", "postForEntity", "postForObject",
        "patchForObject", "exchange",
        "getJson", "postJson", "putJson", "patchJson", "deleteJson",
        "headJson", "optionsJson",
        "get", "post", "put", "patch", "delete", "head", "options",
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
    // MockMvc: `request(HttpMethod.GET, "…")`.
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
    // WebTestClient: `.get().uri("…")` / `.post().uri("…")`.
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
        let mut seen: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
        for (path, _language, content) in ctx.files {
            if !is_test_file(path) {
                continue;
            }
            for (line_no, line) in content.lines().enumerate() {
                for (verb, site_path) in collect_test_sites(line) {
                    let matched: Vec<&ServerRoute> = routes
                        .iter()
                        .filter(|r| {
                            r.path == site_path
                                && (verb.is_none() || verb == Some(r.verb))
                        })
                        .collect();
                    let mut handlers: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
                    for route in &matched {
                        handlers.insert(route.handler.as_str());
                    }
                    if handlers.len() > 1 {
                        continue; // route-level tie: link nothing
                    }
                    let handler = handlers.iter().next().copied();
                    let Some((target, resolved)) = handler.and_then(|h| resolve_handler(ctx, h)) else {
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
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link href=\"/users\">")],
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
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link href=\"https://example.com/x\">")],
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
            edges.iter().any(|e| e.target.as_deref() == Some("route:/dash") && e.resolved),
            "expected a resolved react-router navigation edge: {edges:?}"
        );
    }

    #[test]
    fn tanstack_wins_the_link_to_collision() {
        // The file imports TanStack Router: `<Link to>` belongs to TanStack,
        // not React Router — the React Router pass must stay silent.
        let content = "import { Link } from '@tanstack/react-router'\nimport { Link as RRL } from 'react-router-dom'\n<Link to=\"/t\">";
        let rr = run(
            &ReactRouterLinkSynthesizer,
            vec![symbol("route:/t", "/t", "typescript")],
            vec![("src/t.tsx", "typescript", content)],
        );
        assert!(rr.is_empty(), "react-router pass must yield to tanstack: {rr:?}");
        let ts = run(
            &TanstackLinkSynthesizer,
            vec![symbol("route:/t", "/t", "typescript")],
            vec![("src/t.tsx", "typescript", content)],
        );
        assert!(
            ts.iter().any(|e| e.target.as_deref() == Some("route:/t") && e.resolved),
            "tanstack pass must resolve the <Link to>: {ts:?}"
        );
    }

    #[test]
    fn vue_router_link_resolves() {
        let edges = run(
            &VueRouterLinkSynthesizer,
            vec![symbol("route:/home", "/home", "vue")],
            vec![("src/Home.vue", "vue", "<template>\n  <router-link to=\"/home\">home</router-link>\n</template>")],
        );
        assert!(
            edges.iter().any(|e| e.target.as_deref() == Some("route:/home") && e.resolved),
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
            edges.iter().any(|e| e.target.as_deref() == Some("route:/about") && e.resolved),
            "expected a resolved sveltekit navigation edge: {edges:?}"
        );
    }

    #[test]
    fn sveltekit_yields_to_react_router() {
        // A `.svelte` file that imports react-router is React Router's, not
        // SvelteKit's — the SvelteKit pass stays silent.
        let edges = run(
            &SvelteKitLinkSynthesizer,
            vec![symbol("route:/x", "/x", "svelte")],
            vec![("src/X.svelte", "svelte", "import { Link } from 'react-router-dom'\n<a href=\"/x\">")],
        );
        assert!(edges.is_empty(), "sveltekit pass must yield to react-router: {edges:?}");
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
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link href=\"/dup\">")],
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
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link href=\"/nowhere\">")],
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
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link :href=\"buildHref()\">")],
        );
        // `:href` with a non-literal (a call) — `quoted_attr` requires a quoted
        // literal; `buildHref()` is not one, so no edge.
        assert!(
            edges.is_empty(),
            "a computed destination must not be guessed: {edges:?}"
        );
    }

    #[test]
    fn inv11_synth_edges_are_never_static_exact() {
        // INV-11: a synthesized edge is never `static_exact` — a resolved
        // destination is `static_possible`, an unresolved one is `unresolved`.
        let edges = run(
            &NextLinkSynthesizer,
            vec![symbol("route:/x", "/x", "typescript")],
            vec![("app/page.tsx", "typescript", "import Link from 'next/link'\n<Link href=\"/x\">")],
        );
        assert!(
            edges.iter().all(|e| e.resolution() != crate::EdgeResolution::StaticExact),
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
                ("server.ts", "typescript", "app.post('/api/users', createUser)"),
                ("client.ts", "typescript", "axios.post('/api/users')"),
            ],
        );
        assert!(
            edges.iter().any(|e| e.target.as_deref() == Some("fn:createUser") && e.resolved),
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
                ("server.ts", "typescript", "app.get('/api/x', a)\nrouter.get('/api/x', b)"),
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
                ("OwnerController.java", "java", "app.post('/owners/new', createOwner)"),
                ("OwnerControllerTest.java", "java", "mockMvc.perform(post(\"/owners/new\"))"),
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
        // Laravel `$this->postJson('api/me', …)` onto `app.post('api/me', handler)`.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:me", "me", "php")],
            vec![
                ("routes.php", "php", "app.post('api/me', me)"),
                ("ApiTest.php", "php", "$this->postJson('api/me', [])"),
            ],
        );
        assert!(
            edges.iter().any(|e| e.target.as_deref() == Some("fn:me") && e.resolved),
            "expected a resolved laravel test-request edge: {edges:?}"
        );
    }

    #[test]
    fn test_request_resttemplate_get_for_entity_bridges() {
        // `restTemplate.getForEntity("/api/users", …)` onto `app.get("/api/users", …)`.
        let edges = run(
            &TestRequestSynthesizer,
            vec![symbol("fn:listUsers", "listUsers", "java")],
            vec![
                ("UserController.java", "java", "app.get('/api/users', listUsers)"),
                ("UserClientTest.java", "java", "restTemplate.getForEntity(\"/api/users\", String.class)"),
            ],
        );
        assert!(
            edges.iter().any(|e| e.target.as_deref() == Some("fn:listUsers") && e.resolved),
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
                ("OwnerController.java", "java", "app.post('/owners/new', createOwner)"),
                ("OwnerService.java", "java", "mockMvc.perform(post(\"/owners/new\"))"),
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
            vec![
                symbol("fn:a", "a", "java"),
                symbol("fn:b", "b", "java"),
            ],
            vec![
                ("Controller.java", "java", "app.get('/api/x', a)\nrouter.get('/api/x', b)"),
                ("ControllerTest.java", "java", "mockMvc.perform(get(\"/api/x\"))"),
            ],
        );
        assert!(
            edges.is_empty(),
            "a route shared by several handlers must link nothing: {edges:?}"
        );
    }
}
