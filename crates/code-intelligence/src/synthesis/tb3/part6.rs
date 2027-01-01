//! B3 synthesizer family, part 6 of 6 (OP-D4 split of the former `tb3.rs`).
//!
//! Items keep the order they had in the single file; the module docs of the
//! family live in [`super`].

use super::common::*;
use super::*;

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
