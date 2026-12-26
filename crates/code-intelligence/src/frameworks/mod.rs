//! Framework-aware route recognition (Phase 10, ADR-079).
//!
//! Adding a framework is a **data change, not new logic** (the `LanguageSpec`
//! contract, see `parsers/spec.rs` header): each framework is a `pub static`
//! [`FrameworkRouteSpec`] describing the shape of its route declarations, and
//! [`detect_framework`] is the single lookup (mirroring `grammar_for`).
//!
//! Honesty (INV-11 / ADR-079): only **literal** destinations are read from a
//! framework declaration. A computed path, or a destination with no matching
//! route/handler, is recorded as [`RouteLevel::RouteInferred`] and left
//! **unresolved** — never guessed. Navigation / markup links (`router.push`,
//! `href`, `Link`) are likewise `route_inferred`.

use crate::domain::{RouteBinding, RouteLevel};

/// The shape of a framework's route declarations.
#[derive(Debug, Clone, Copy)]
pub enum RouteShape {
    /// `receiver.method(path, handler)` — match `.method(` / `->method(` /
    /// `method(` on any receiver (Express, Elysia, Laravel, CodeIgniter,
    /// Drupal, the Go routers, Axum/actix/Rocket).
    MethodCall {
        /// Router method name -> HTTP method.
        methods: &'static [(&'static str, &'static str)],
    },
    /// `helper(path, handler)` — a bare `helper(` (Django `path`/`re_path`,
    /// Rails `get`/`post`, ...).
    HelperCall {
        /// Helper name -> HTTP method.
        helpers: &'static [(&'static str, &'static str)],
    },
    /// `@decorator(path)` / `@decorator(path, ...)` — `@decorator(` (Flask,
    /// FastAPI, NestJS, Spring).
    Decorator {
        /// Decorator name (without `@`) -> HTTP method.
        decorators: &'static [(&'static str, &'static str)],
    },
    /// One route per line: `METHOD /path handler` (a routes file, Play).
    RoutesFile {
        /// The file that hosts the routes.
        file: &'static str,
    },
    /// The route is derived from the file path (file-based routing: Next.js,
    /// Astro, Expo Router, SvelteKit).
    FileBased {
        /// Directory prefix that hosts the routes (`app`, `pages`, ...).
        root: &'static str,
    },
    /// One route per object-literal entry in a route table:
    /// `{ path: '/x', <handler key>: ... }` (React Router's
    /// `createBrowserRouter`, Vue Router's `routes`, Angular's `Routes`).
    /// Only a **literal** `path` value is `route_literal`; a computed `path`
    /// is recorded best-effort and left `route_inferred` (never guessed).
    /// The handler is read only when it is a plain identifier (a lazy
    /// `() => import(...)` or `element: <X/>` stays unresolved — never
    /// guessed).
    RouteTable {
        /// The key naming the URL pattern in an entry.
        path_key: &'static str,
        /// The keys naming the handler (component / element).
        handler_keys: &'static [&'static str],
    },
}

/// Declarative data for one framework's route recognition.
#[derive(Debug, Clone, Copy)]
pub struct FrameworkRouteSpec {
    /// Framework id (e.g. `express`, `django`, `next`).
    pub id: &'static str,
    /// Languages this framework's routes are written in.
    pub languages: &'static [&'static str],
    /// A file is this framework when any marker appears in its source.
    pub detect: &'static [&'static str],
    /// Optional file-path fragment that also triggers detection.
    pub path_marker: Option<&'static str>,
    /// How the route declarations are shaped.
    pub shape: RouteShape,
}

// ---------------------------------------------------------------------------
// The 24 framework specs (data, not logic)
// ---------------------------------------------------------------------------

/// Express (Node.js). `app.get('/users/:id', getUser)`.
pub static EXPRESS: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "express",
    languages: &["javascript", "typescript"],
    detect: &[
        "require('express')",
        "require(\"express\")",
        "import express",
        "from 'express'",
        "from \"express\"",
    ],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
            ("all", "*"),
        ],
    },
};

/// Elysia (TypeScript). `app.get('/path', handler)`.
pub static ELYSIA: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "elysia",
    languages: &["typescript", "javascript"],
    detect: &["Elysia", "from 'elysia'", "from \"elysia\""],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
            ("all", "*"),
        ],
    },
};

/// NestJS (TypeScript). `@Get('users')` on a controller.
pub static NESTJS: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "nestjs",
    languages: &["typescript", "javascript"],
    detect: &["@nestjs/common", "@Controller", "@RestController"],
    path_marker: None,
    shape: RouteShape::Decorator {
        decorators: &[
            ("Get", "GET"),
            ("Post", "POST"),
            ("Put", "PUT"),
            ("Delete", "DELETE"),
            ("Patch", "PATCH"),
            ("RequestMapping", "*"),
        ],
    },
};

/// Laravel (PHP). `Route::get('/users', [UserController::class, 'index'])`.
pub static LARAVEL: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "laravel",
    languages: &["php"],
    detect: &[
        "Illuminate\\Support\\Facades\\Route",
        "Route::get",
        "Route::post",
    ],
    path_marker: Some("routes/"),
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
        ],
    },
};

/// Drupal (PHP). `$router->get('path', ['controller' => ...])`.
pub static DRUPAL: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "drupal",
    languages: &["php"],
    detect: &["RouteSubscriberInterface", "$router->get(", "_routes"],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
        ],
    },
};

/// CodeIgniter (PHP). `$routes->get('users', 'Users/index')`.
pub static CODEIGNITER: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "codeigniter",
    languages: &["php"],
    detect: &["$routes->get", "config/Routes.php", "CI\\Routing"],
    path_marker: Some("Routes.php"),
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
        ],
    },
};

/// Django (Python). `path('users/', views.user_list)` in `urls.py`.
pub static DJANGO: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "django",
    languages: &["python"],
    detect: &[
        "from django.urls import",
        "from django.conf.urls",
        "django.urls",
    ],
    path_marker: Some("urls.py"),
    shape: RouteShape::HelperCall {
        helpers: &[("path", "*"), ("re_path", "*"), ("path(", "*")],
    },
};

/// Flask (Python). `@app.route('/users', methods=['GET'])` / `@app.get(...)`.
pub static FLASK: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "flask",
    languages: &["python"],
    detect: &["from flask import", "import flask", "@app.route", "Flask("],
    path_marker: None,
    shape: RouteShape::Decorator {
        decorators: &[
            ("app.route", "*"),
            ("app.get", "GET"),
            ("app.post", "POST"),
            ("app.put", "PUT"),
            ("app.delete", "DELETE"),
            ("app.patch", "PATCH"),
        ],
    },
};

/// FastAPI (Python). `@app.get('/users')`.
pub static FASTAPI: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "fastapi",
    languages: &["python"],
    detect: &["from fastapi import", "import fastapi", "FastAPI("],
    path_marker: None,
    shape: RouteShape::Decorator {
        decorators: &[
            ("app.get", "GET"),
            ("app.post", "POST"),
            ("app.put", "PUT"),
            ("app.delete", "DELETE"),
            ("app.patch", "PATCH"),
        ],
    },
};

/// Rails (Ruby). `get '/users', to: 'users#index'` in `routes.rb`.
pub static RAILS: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "rails",
    languages: &["ruby"],
    detect: &[
        "config/routes.rb",
        "Rails.application.routes.draw",
        "resources :",
    ],
    path_marker: Some("routes.rb"),
    shape: RouteShape::HelperCall {
        helpers: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
            ("resources", "*"),
        ],
    },
};

/// Spring (Java). `@GetMapping("/users")`.
pub static SPRING: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "spring",
    languages: &["java"],
    detect: &[
        "org.springframework",
        "@RestController",
        "@Controller",
        "@RequestMapping",
    ],
    path_marker: None,
    shape: RouteShape::Decorator {
        decorators: &[
            ("GetMapping", "GET"),
            ("PostMapping", "POST"),
            ("PutMapping", "PUT"),
            ("DeleteMapping", "DELETE"),
            ("PatchMapping", "PATCH"),
            ("RequestMapping", "*"),
        ],
    },
};

/// Play (Scala). `GET /users controllers.Application.index` in `conf/routes`.
pub static PLAY: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "play",
    languages: &["scala"],
    detect: &["GET /", "POST /"],
    path_marker: Some("conf/routes"),
    shape: RouteShape::RoutesFile {
        file: "conf/routes",
    },
};

/// Go: Gin / chi / gorilla/mux / httprouter — `r.GET("/users", handler)`.
pub static GO_HTTP: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "go-http",
    languages: &["go"],
    detect: &[
        "gin-gonic/gin",
        "go-chi/chi",
        "gorilla/mux",
        "julienschmidt/httprouter",
        ".GET(",
        ".POST(",
    ],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("GET", "GET"),
            ("POST", "POST"),
            ("PUT", "PUT"),
            ("DELETE", "DELETE"),
            ("PATCH", "PATCH"),
            ("HandleFunc", "*"),
        ],
    },
};

/// Go: Axum / actix / Rocket — `Route::get("/users", handler)` /
/// `get("/users")` in a router.
pub static GO_AXUM: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "go-axum",
    languages: &["go", "rust"],
    detect: &["axum::", "actix", "rocket", "routing::get", ".route("],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
        ],
    },
};

/// ASP.NET (C#). `[HttpGet("/users")]` / `[Route("api/[controller]")]`.
pub static ASPNET: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "aspnet",
    languages: &["csharp"],
    detect: &[
        "[HttpGet",
        "[HttpPost",
        "[Route(",
        "[ApiController]",
        "Microsoft.AspNetCore",
    ],
    path_marker: None,
    shape: RouteShape::Decorator {
        decorators: &[
            ("HttpGet", "GET"),
            ("HttpPost", "POST"),
            ("HttpPut", "PUT"),
            ("HttpDelete", "DELETE"),
            ("HttpPatch", "PATCH"),
            ("Route", "*"),
        ],
    },
};

/// Vapor (Swift). `app.routes.get("users") { ... }`.
pub static VAPOR: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "vapor",
    languages: &["swift"],
    detect: &["import Vapor", "app.routes", "routes.get"],
    path_marker: None,
    shape: RouteShape::MethodCall {
        methods: &[
            ("get", "GET"),
            ("post", "POST"),
            ("put", "PUT"),
            ("delete", "DELETE"),
            ("patch", "PATCH"),
        ],
    },
};

/// Next.js (JavaScript/TypeScript). File-based: `app/<segments>/page.tsx`.
pub static NEXT: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "next",
    languages: &["javascript", "typescript"],
    detect: &[
        "next/router",
        "next/navigation",
        "next/link",
        "app/",
        "pages/",
    ],
    path_marker: Some("app/"),
    shape: RouteShape::FileBased { root: "app" },
};

/// Astro (TypeScript). File-based: `src/pages/<path>.astro`.
pub static ASTRO: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "astro",
    languages: &["typescript", "javascript"],
    detect: &[".astro", "src/pages/", "astro:"],
    path_marker: Some("pages/"),
    shape: RouteShape::FileBased { root: "pages" },
};

/// Expo Router (TypeScript). File-based: `app/<segments>/index.tsx` +
/// `router.push/replace/navigate`.
pub static EXPO: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "expo",
    languages: &["typescript", "javascript"],
    // Only the `expo-router` import is a signature; a bare `router.push` is
    // navigation (handled separately), not an Expo declaration.
    detect: &["expo-router"],
    path_marker: Some("app/"),
    shape: RouteShape::FileBased { root: "app" },
};

/// SvelteKit (Svelte). File-based: `src/routes/<segments>/+page.svelte`
/// (`[slug]` -> `:slug`); the `+page.server.ts` companion is the
/// language-resolvable form.
pub static SVELTEKIT: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "sveltekit",
    languages: &["svelte", "typescript", "javascript"],
    detect: &["sveltekit", "$app/", "+page.server"],
    path_marker: Some("src/routes/"),
    shape: RouteShape::FileBased { root: "routes" },
};

/// TanStack Router (TypeScript). `createFileRoute('/posts/$postId')(options)`
/// — the route pattern is the helper's first argument.
pub static TANSTACK: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "tanstack-router",
    languages: &["typescript", "javascript"],
    detect: &["@tanstack/react-router", "createFileRoute"],
    path_marker: None,
    shape: RouteShape::HelperCall {
        helpers: &[("createFileRoute", "*")],
    },
};

/// React Router (TypeScript/JavaScript). Route tables:
/// `createBrowserRouter([{ path, element }])` / `{ path, component }`.
pub static REACT_ROUTER: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "react-router",
    languages: &["typescript", "javascript"],
    detect: &["react-router-dom", "react-router", "createBrowserRouter"],
    path_marker: None,
    shape: RouteShape::RouteTable {
        path_key: "path",
        handler_keys: &["element", "component"],
    },
};

/// Vue Router / Nuxt (TypeScript/JavaScript). Route tables given to
/// `createRouter({ routes })` or declared as `export const <name> = [...]`.
pub static VUE_ROUTER: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "vue-router",
    languages: &["typescript", "javascript"],
    detect: &[
        "vue-router",
        "createRouter",
        "createWebHistory",
        "from 'nuxt'",
    ],
    path_marker: None,
    shape: RouteShape::RouteTable {
        path_key: "path",
        handler_keys: &["component", "components"],
    },
};

/// Angular (TypeScript). `Routes` arrays (`RouterModule.forRoot` /
/// `forChild` / `provideRouter`), `{ path, component }` / `loadComponent`.
pub static ANGULAR: FrameworkRouteSpec = FrameworkRouteSpec {
    id: "angular",
    languages: &["typescript"],
    detect: &[
        "@angular/router",
        "RouterModule",
        "provideRouter",
        "Routes =",
    ],
    path_marker: Some("routing"),
    shape: RouteShape::RouteTable {
        path_key: "path",
        handler_keys: &["component", "loadComponent"],
    },
};

/// All framework specs, in detection priority order.
pub static ALL: &[FrameworkRouteSpec] = &[
    EXPRESS,
    ELYSIA,
    NESTJS,
    LARAVEL,
    DRUPAL,
    CODEIGNITER,
    DJANGO,
    FLASK,
    FASTAPI,
    RAILS,
    SPRING,
    PLAY,
    GO_HTTP,
    GO_AXUM,
    ASPNET,
    VAPOR,
    NEXT,
    ASTRO,
    EXPO,
    SVELTEKIT,
    // TanStack before React Router: `@tanstack/react-router` contains the
    // `react-router` marker, so the more specific import wins.
    TANSTACK,
    REACT_ROUTER,
    VUE_ROUTER,
    ANGULAR,
];

/// The single framework lookup (mirrors `grammar_for`): the first spec whose
/// `languages` include `language` and whose `detect` marker (or `path_marker`)
/// matches the file.
pub fn detect_framework(
    language: &str,
    path: &str,
    source: &str,
) -> Option<&'static FrameworkRouteSpec> {
    for spec in ALL {
        if !spec.languages.contains(&language) {
            continue;
        }
        let by_path = spec.path_marker.is_some_and(|marker| path.contains(marker));
        let by_source = spec.detect.iter().any(|marker| source.contains(marker));
        if by_path || by_source {
            return Some(spec);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Route extraction (marker-driven, literal-only destinations)
// ---------------------------------------------------------------------------

/// One route detected in a source file, before handler resolution.
pub struct RouteDraft {
    /// Framework id.
    pub framework: String,
    /// HTTP method, or `*`.
    pub method: String,
    /// URL pattern (a literal, or the best-effort text of a computed path).
    pub url_pattern: String,
    /// The handler name, when one could be read (for resolution).
    pub handler_name: Option<String>,
    /// Honesty level (INV-11).
    pub level: RouteLevel,
    /// Repository-relative path of the declaration.
    pub file: String,
    /// 1-based line of the declaration.
    pub line: u32,
}

/// Extract the route declarations from one source file for the detected
/// framework, as unresolved [`RouteDraft`]s (the service resolves them against
/// the complete symbol map, so a handler defined in a later file still
/// resolves).
pub fn extract_route_drafts(
    path: &str,
    language: &str,
    source: &str,
    framework: &FrameworkRouteSpec,
) -> Vec<RouteDraft> {
    let drafts = match framework.shape {
        RouteShape::MethodCall { methods } => extract_method_call(path, source, methods),
        RouteShape::HelperCall { helpers } => extract_helper_call(path, source, helpers),
        RouteShape::Decorator { decorators } => extract_decorator(path, source, decorators),
        RouteShape::RoutesFile { .. } => extract_routes_file(path, source),
        RouteShape::FileBased { root } => extract_file_based(path, language, root),
        RouteShape::RouteTable {
            path_key,
            handler_keys,
        } => extract_route_table(path, source, path_key, handler_keys),
    };
    // Stamp the detected framework id onto every draft (navigation drafts carry
    // their own "navigation" id and are produced separately).
    drafts
        .into_iter()
        .map(|mut draft| {
            draft.framework = framework.id.to_string();
            draft
        })
        .collect()
}

/// Resolve a draft's handler name to a symbol id (or leave it unresolved).
///
/// `resolved` (ADR-079 / INV-11): the destination is fully determined — the
/// pattern is a **literal** (`RouteLiteral`) and, when a handler was read, it
/// resolved to a symbol. A computed path (`RouteInferred`) is never resolved,
/// even when a handler name is readable (never guessed).
pub fn resolve(draft: RouteDraft, symbol_lookup: &dyn Fn(&str) -> Option<String>) -> RouteBinding {
    let handler_id = draft.handler_name.as_deref().and_then(symbol_lookup);
    let resolved = matches!(draft.level, RouteLevel::RouteLiteral)
        && (draft.handler_name.is_none() || handler_id.is_some());
    RouteBinding {
        framework: draft.framework,
        method: draft.method,
        url_pattern: draft.url_pattern,
        handler_id,
        level: draft.level,
        resolved,
        file: draft.file,
        line: draft.line,
    }
}

/// `receiver.method(path, handler)` — `.method(` / `->method(` / `method(`.
fn extract_method_call(
    path: &str,
    source: &str,
    methods: &[(&'static str, &'static str)],
) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line_no = (index + 1) as u32;
        for (name, method) in methods {
            // Match `.name(`, `->name(`, or a bare `name(`.
            let mut search_from = 0usize;
            while let Some(pos) = line[search_from..]
                .find(&format!("{name}("))
                .map(|p| p + search_from)
            {
                // The char before `name` must be `.`, `>`, or a boundary (not a
                // letter/digit, so `myget(` does not match `get(`).
                let prefix_ok = match line[..pos].chars().last() {
                    Some(c) => matches!(c, '.' | '>') || !c.is_alphanumeric() && c != '_',
                    None => true,
                };
                if prefix_ok {
                    let args_start = pos + name.len() + 1;
                    if args_start < line.len() {
                        let (url_pattern, level, handler_name) = split_args(line, args_start, name);
                        out.push(RouteDraft {
                            framework: String::new(),
                            method: (*method).to_string(),
                            url_pattern,
                            handler_name,
                            level,
                            file: path.to_string(),
                            line: line_no,
                        });
                    }
                }
                search_from = pos + 1;
            }
        }
    }
    out
}

/// `helper(path, handler)` — a bare `helper(`.
fn extract_helper_call(
    path: &str,
    source: &str,
    helpers: &[(&'static str, &'static str)],
) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line_no = (index + 1) as u32;
        for (name, method) in helpers {
            let needle = format!("{name}(");
            let mut search_from = 0usize;
            while let Some(pos) = line[search_from..].find(&needle).map(|p| p + search_from) {
                let prefix_ok = match line[..pos].chars().last() {
                    Some(c) => !c.is_alphanumeric() && c != '_',
                    None => true,
                };
                if prefix_ok {
                    let args_start = pos + name.len() + 1;
                    if args_start < line.len() {
                        let (url_pattern, level, handler_name) = split_args(line, args_start, name);
                        out.push(RouteDraft {
                            framework: String::new(),
                            method: (*method).to_string(),
                            url_pattern,
                            handler_name,
                            level,
                            file: path.to_string(),
                            line: line_no,
                        });
                    }
                }
                search_from = pos + 1;
            }
        }
    }
    out
}

/// `@decorator(path)` / `[Attribute(path)]` (C#-style).
fn extract_decorator(
    path: &str,
    source: &str,
    decorators: &[(&'static str, &'static str)],
) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line_no = (index + 1) as u32;
        for (name, method) in decorators {
            for prefix in ["@", "["] {
                let needle = format!("{prefix}{name}(");
                let mut search_from = 0usize;
                while let Some(pos) = line[search_from..].find(&needle).map(|p| p + search_from) {
                    let args_start = pos + name.len() + prefix.len() + 1; // prefix + `(`
                    if args_start < line.len() {
                        let (url_pattern, level, _handler_name) =
                            split_args(line, args_start, name);
                        // A decorator's destination is the decorated function, which
                        // is not on this line; leave the handler unresolved here.
                        out.push(RouteDraft {
                            framework: String::new(),
                            method: (*method).to_string(),
                            url_pattern,
                            handler_name: None,
                            level,
                            file: path.to_string(),
                            line: line_no,
                        });
                    }
                    search_from = pos + 1;
                }
            }
        }
    }
    out
}

/// `METHOD /path handler` — one route per line (a routes file).
fn extract_routes_file(path: &str, source: &str) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let mut tokens = trimmed.split_whitespace();
        let Some(method) = tokens.next() else {
            continue;
        };
        let is_method = matches!(
            method,
            "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "OPTIONS" | "HEAD"
        );
        if !is_method {
            continue;
        }
        let Some(raw_path) = tokens.next() else {
            continue;
        };
        let url_pattern = raw_path.to_string();
        let handler_name = tokens.next().map(str::to_string);
        let is_literal = url_pattern.starts_with('/') || url_pattern.starts_with('"');
        out.push(RouteDraft {
            framework: String::new(),
            method: method.to_string(),
            url_pattern,
            handler_name,
            level: if is_literal {
                RouteLevel::RouteLiteral
            } else {
                RouteLevel::RouteInferred
            },
            file: path.to_string(),
            line: (index + 1) as u32,
        });
    }
    out
}

/// File-based routing: the route is derived from the file path.
fn extract_file_based(path: &str, _language: &str, root: &str) -> Vec<RouteDraft> {
    // Strip the router root directory and the extension, then map
    // `[slug]` -> `:slug` and drop well-known file names (SvelteKit's
    // `+page.svelte` / `+layout.svelte` ... files are `+`-prefixed and are
    // the directory's route, not a path segment).
    let normalized = path.replace('\\', "/");
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|segment| {
            let segment = *segment;
            !segment.is_empty()
                && segment != "app"
                && segment != "pages"
                && segment != "src"
                && segment != root
        })
        .collect();
    let mut parts: Vec<String> = Vec::new();
    for segment in segments {
        let (stem, _) = segment.split_once('.').unwrap_or((segment, ""));
        if stem.is_empty() || stem.starts_with('+') {
            continue;
        }
        let converted = stem
            .split('[')
            .enumerate()
            .fold(String::new(), |acc, (i, piece)| {
                if i == 0 {
                    acc + piece
                } else {
                    // `[slug]` -> `:slug` (strip trailing `]`).
                    let cleaned = piece.trim_end_matches(']');
                    format!("{acc}:{cleaned}")
                }
            });
        parts.push(converted);
    }
    if parts.is_empty() {
        return Vec::new();
    }
    // `index` / `page` are the file for the directory's route.
    let is_index = parts
        .last()
        .is_some_and(|part| part == "index" || part == "page");
    let mut final_parts = parts;
    if is_index {
        final_parts.pop();
    }
    let final_pattern = if final_parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", final_parts.join("/"))
    };
    vec![RouteDraft {
        framework: String::new(),
        method: "*".to_string(),
        url_pattern: final_pattern,
        handler_name: None,
        level: RouteLevel::RouteLiteral,
        file: path.to_string(),
        line: 1,
    }]
}

/// `{ path: '/x', <handler key>: ... }` — one route per object-literal entry
/// in a route table (React Router / Vue Router / Angular). The `path` value
/// is `route_literal` only when it is a string literal; a computed `path`
/// (identifier, call, template) is recorded best-effort and left
/// `route_inferred` (never guessed). The handler is the value of one of
/// `handler_keys` on the same line, read only when it is a plain identifier
/// (a lazy `() => import(...)` or `element: <X/>` is not an identifier and
/// stays `None`).
fn extract_route_table(
    path: &str,
    source: &str,
    path_key: &'static str,
    handler_keys: &[&'static str],
) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    let needle = format!("{path_key}:");
    for (index, line) in source.lines().enumerate() {
        let line_no = (index + 1) as u32;
        let mut search_from = 0usize;
        while let Some(pos) = line[search_from..].find(&needle).map(|p| p + search_from) {
            // The char before `path_key` must be a boundary (so `my_path:`
            // does not match `path:`).
            let prefix_ok = match line[..pos].chars().last() {
                Some(c) => !c.is_alphanumeric() && c != '_',
                None => true,
            };
            if prefix_ok {
                let value = line[pos + needle.len()..].trim_start();
                let (url_pattern, level) = if value.starts_with('"') || value.starts_with('\'') {
                    (read_quoted(value), RouteLevel::RouteLiteral)
                } else {
                    // Computed: best-effort text up to the first
                    // top-level separator (a `)` that closes a `(`
                    // inside the token is part of the token), left
                    // unresolved.
                    let mut depth = 0usize;
                    let mut cut = value.len();
                    for (i, ch) in value.char_indices() {
                        match ch {
                            '(' | '[' | '{' => depth += 1,
                            ')' | ']' | '}' => {
                                if depth == 0 {
                                    cut = i;
                                    break;
                                }
                                depth -= 1;
                            }
                            ',' if depth == 0 => {
                                cut = i;
                                break;
                            }
                            _ => {}
                        }
                    }
                    (value[..cut].trim().to_string(), RouteLevel::RouteInferred)
                };
                let handler_name = table_handler(line, handler_keys);
                out.push(RouteDraft {
                    framework: String::new(),
                    method: "*".to_string(),
                    url_pattern,
                    handler_name,
                    level,
                    file: path.to_string(),
                    line: line_no,
                });
            }
            search_from = pos + 1;
        }
    }
    out
}

/// A quoted string literal, read up to its closing quote.
fn read_quoted(text: &str) -> String {
    let quote = text.chars().next().expect("checked quote");
    match text[1..].find(quote) {
        Some(end) => text[1..end + 1].to_string(),
        None => text[1..].to_string(),
    }
}

/// The handler value of one of `handler_keys` on the line, when it is a
/// plain identifier (never guessed: `() => import(...)` / `<X/>` stay `None`).
fn table_handler(line: &str, handler_keys: &[&'static str]) -> Option<String> {
    for key in handler_keys {
        let needle = format!("{key}:");
        let Some(pos) = line.find(&needle) else {
            continue;
        };
        // The char before the key must be a boundary.
        if let Some(c) = line[..pos].chars().last() {
            if c.is_alphanumeric() || c == '_' {
                continue;
            }
        }
        let candidate = take_token(&line[pos + needle.len()..]);
        if candidate
            .as_deref()
            .is_some_and(|token| is_identifier_like(token) && !token.ends_with(':'))
        {
            return candidate;
        }
    }
    None
}

/// Split the argument list of a call into (path, level, handler name). The
/// path is the first argument; it is `route_literal` only when it is a string
/// literal, otherwise `route_inferred` (computed — left unresolved). The handler
/// is the next argument, read only when it is a plain identifier (a computed
/// handler is not guessed).
fn split_args(line: &str, args_start: usize, _name: &str) -> (String, RouteLevel, Option<String>) {
    let rest = line[args_start..].trim_start();
    // Drop a leading `(` if the call is `name ( ...` with a space.
    let rest = rest.strip_prefix('(').map(str::trim_start).unwrap_or(rest);
    if rest.is_empty() {
        return (String::new(), RouteLevel::RouteInferred, None);
    }
    // First argument: up to the first `,` or `)`.
    let first = first_argument(rest);
    let (url_pattern, level) = match first {
        Some(text) if is_string_literal(text) => (unquote(text), RouteLevel::RouteLiteral),
        Some(text) if !text.trim().is_empty() => {
            (text.trim().to_string(), RouteLevel::RouteInferred)
        }
        _ => (String::new(), RouteLevel::RouteInferred),
    };
    // Handler: the argument after the path (if any), read only when it is a
    // plain identifier or an `A::b` / `A#b` / `[A, 'b']` reference.
    let handler = first.and_then(|_| handler_argument(rest));
    (url_pattern, level, handler)
}

/// The first argument of a call body: up to the first top-level `,` or `)`.
fn first_argument(body: &str) -> Option<&str> {
    let mut depth = 0i32;
    for (i, ch) in body.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                if depth == 0 && ch == ')' {
                    return Some(body[..i].trim());
                }
                depth -= 1;
            }
            ',' if depth == 0 => return Some(body[..i].trim()),
            _ => {}
        }
    }
    Some(body.trim())
}

/// The handler argument (the second argument), when it is a plain identifier.
fn handler_argument(body: &str) -> Option<String> {
    // Find the first top-level `,`.
    let mut depth = 0i32;
    let mut comma = None;
    for (i, ch) in body.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                if depth == 0 && ch == ')' {
                    return None;
                }
                depth -= 1;
            }
            ',' if depth == 0 => {
                comma = Some(i);
                break;
            }
            _ => {}
        }
    }
    let comma = comma?;
    let second = body[comma + 1..].trim_start();
    let second = second
        .strip_prefix('[')
        .map(str::trim_start)
        .unwrap_or(second);
    // A plain identifier, `A::b`, or `A#b`. A token ending in `:` is a keyword
    // argument (`use:`, `to:`, …), not a handler — reject it (never guess).
    let candidate = take_token(second);
    match candidate {
        Some(token) if is_identifier_like(&token) && !token.ends_with(':') => Some(token),
        _ => None,
    }
}

/// Take a leading token (up to whitespace / `,` / `)` / `]`).
fn take_token(text: &str) -> Option<String> {
    let token: String = text
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != ',' && *c != ')' && *c != ']')
        .collect();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

/// Whether a token is a plain identifier or a dotted/`#`/`::` reference.
fn is_identifier_like(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    token
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == ':' || c == '#')
}

/// Whether the text is a quoted string literal. A single quote character is
/// **not** a literal: there is no closing quote to strip, and treating it as
/// one made `unquote` slice `text[1..0]` — a panic ("byte range starts at 1
/// but ends at 0") that poisoned the code service's state mutex and took down
/// every later `code.*` call on the process (the live `list_routes` finding).
/// A literal needs both an opening and a closing quote (`len >= 2`).
fn is_string_literal(text: &str) -> bool {
    let text = text.trim();
    text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
}

/// Strip a single layer of surrounding quotes. Defence in depth: the length
/// guard mirrors [`is_string_literal`], so a caller that reaches this without
/// the check still gets the text back instead of a panicking slice.
fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        text[1..text.len() - 1].to_string()
    } else {
        text.to_string()
    }
}

// ---------------------------------------------------------------------------
// Navigation / markup links (`navigates`): literal destinations only
// ---------------------------------------------------------------------------

/// Navigation / markup link markers, in detection order. The value is the token
/// that carries the destination (a string literal or a template expression).
const NAV_MARKERS: &[(&str, &str)] = &[
    ("router.push(", "push"),
    ("router.replace(", "replace"),
    ("router.navigate(", "navigate"),
    ("navigate(", "navigate"),
    ("href=\"", "href"),
    ("href='", "href"),
    ("to=\"", "to"),
    ("to='", "to"),
];

/// Extract navigation / markup destinations from a source file, as unresolved
/// [`RouteDraft`]s. Each is a `route_inferred` binding: `resolved` only when a
/// string-literal destination could be read (a computed destination is left
/// unresolved, never guessed).
pub fn extract_navigation_drafts(path: &str, source: &str) -> Vec<RouteDraft> {
    let mut out = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line_no = (index + 1) as u32;
        for (marker, _kind) in NAV_MARKERS {
            let mut search_from = 0usize;
            while let Some(pos) = line[search_from..].find(marker).map(|p| p + search_from) {
                let after = pos + marker.len();
                if after < line.len() {
                    let (url_pattern, level) = read_destination(&line[after..]);
                    if !url_pattern.is_empty() {
                        out.push(RouteDraft {
                            framework: "navigation".to_string(),
                            method: "*".to_string(),
                            url_pattern,
                            handler_name: None,
                            level,
                            file: path.to_string(),
                            line: line_no,
                        });
                    }
                }
                search_from = pos + 1;
            }
        }
    }
    out
}

/// Read a navigation destination: a string literal (or a template literal).
/// A computed destination yields an empty pattern + `RouteInferred` (unresolved).
fn read_destination(text: &str) -> (String, RouteLevel) {
    let text = text.trim_start();
    let Some(first) = text.chars().next() else {
        return (String::new(), RouteLevel::RouteInferred);
    };
    if first == '"' || first == '\'' {
        // A quoted string literal: read up to the matching closing quote (the
        // rest of the line, e.g. a trailing `)`, is not part of the value).
        let rest = &text[1..];
        match rest.find(first) {
            Some(end) => (rest[..end].to_string(), RouteLevel::RouteLiteral),
            None => (String::new(), RouteLevel::RouteInferred),
        }
    } else if first == '`' {
        // A template literal: read the literal portion up to the first `${`.
        let body = &text[1..];
        let literal = body.split("${").next().unwrap_or("").trim();
        if literal.is_empty() {
            (String::new(), RouteLevel::RouteInferred)
        } else {
            (literal.to_string(), RouteLevel::RouteInferred)
        }
    } else {
        (String::new(), RouteLevel::RouteInferred)
    }
}
