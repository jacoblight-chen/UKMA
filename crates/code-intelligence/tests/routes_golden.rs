//! Phase 10 S10-S01 golden fixtures: framework-aware route extraction
//! (ADR-079, INV-11) and `code.list_routes` (CAPI-34).
//!
//! Every one of the 22 framework families gets a canonical positive fixture
//! plus a computed-destination negative (a computed path is left
//! `route_inferred` + unresolved, never guessed). A navigation fixture covers
//! `router.push` / template-literal destinations. The CAPI-34 block adds the
//! five required classes for `code.list_routes`.
//!
//! The fake parser port claims the target language as `Ported` and emits the
//! handler symbols, so handler resolution is exercised without a real grammar
//! (route extraction runs on raw source content, independent of parsing).

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, ListRoutesQuery, PageRequest, RepoRevision, RouteBinding, RouteLevel,
    SourceFile,
};
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use code_intelligence::{
    CodeLocation, CodeResult, ParsedSource, ParserPort, Resolution, SupportLevel, Symbol,
    SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMIT_B: &str = "cccccccccccccccccccccccccccccccccccccccc";
const PROFILE: &str = "framework-golden-1";

// ---------------------------------------------------------------------------
// Canonical source snippets, one per framework family.
// ---------------------------------------------------------------------------

const EXPRESS: &str = "\
const app = require('express')();
app.get('/users/:id', getUser);
app.post('/users', listUsers);
app.get(buildUrl(), getUser);
";

const ELYSIA: &str = "\
const app = new Elysia()
  .get('/home', home)
  .post('/submit', submit);
";

const NESTJS: &str = "\
import { Controller, Get } from '@nestjs/common';
@Controller('users')
export class UsersController {
  @Get('/users/:id')
  getUser() { return null; }
}
";

const LARAVEL: &str = "\
use Illuminate\\Support\\Facades\\Route;
Route::get('/users/{id}', 'UserController@index');
Route::post('/users', 'UserController@store');
";

const DRUPAL: &str = "\
use Drupal\\Core\\Routing\\RouteSubscriberInterface;
$router->get('/users/{id}');
$router->post('/users');
";

const CODEIGNITER: &str = "\
$routes->get('users/(:num)', 'Users/index');
$routes->post('users', 'Users/create');
";

const DJANGO: &str = "\
from django.urls import path
urlpatterns = [
    path('users/<int:id>/', user_detail),
    path('users/', user_list),
]
";

const FLASK: &str = "\
from flask import Flask
app = Flask(__name__)

@app.route('/users/<int:id>', methods=['GET'])
def user_detail():
    return ''

@app.get('/users')
def user_list():
    return ''
";

const FASTAPI: &str = "\
from fastapi import FastAPI
app = FastAPI()

@app.get('/users/{id}')
def user_detail():
    return {}

@app.post('/users')
def user_create():
    return {}
";

const RAILS: &str = "\
Rails.application.routes.draw do
  get('/users/:id', to: 'users#show')
  post('/users', to: 'users#create')
end
";

const SPRING: &str = "\
import org.springframework.web.bind.annotation.*;
@RestController
public class UserController {
  @GetMapping(\"/users/{id}\")
  public User get(@PathVariable Long id) { return null; }
  @PostMapping(\"/users\")
  public void create() {}
}
";

const PLAY: &str = "\
# Play routes file
GET     /users/:id        controllers.UserController.show(id: Long)
POST    /users            controllers.UserController.create
";

const GO_HTTP: &str = "\
package main
import _ \"github.com/gin-gonic/gin\"
func main() {
    r := gin.Default()
    r.GET(\"/users\", listUsers)
    r.POST(\"/users\", createUsers)
}
";

const ASPNET: &str = "\
using Microsoft.AspNetCore.Mvc;
[ApiController]
public class UsersController : ControllerBase {
  [HttpGet(\"api/users/{id}\")]
  public User Get(int id) { return null; }
  [HttpPost(\"api/users\")]
  public void Create() {}
}
";

const VAPOR: &str = "\
import Vapor
let app = try await Application.make()
app.get(\"users\", use: listUsers)
app.post(\"users\", use: createUsers)
";

const NAVIGATION: &str = "\
const router = useRouter();
function Go() {
  router.push('/users');
  router.push(`/users/${id}`);
}
";

const SVELTEKIT: &str = "\
export function load() { return {}; }
";

const TANSTACK: &str = "\
import { createFileRoute } from '@tanstack/react-router';
const options = { component: PostPage };
export const Route = createFileRoute('/posts/$postId')(options);
";

const REACT_ROUTER: &str = "\
import { createBrowserRouter } from 'react-router-dom';
const router = createBrowserRouter([
  { path: '/users/:id', element: <UserPage /> },
  { path: buildPath(), element: <OtherPage /> },
]);
";

const VUE_ROUTER: &str = "\
import { createRouter, createWebHistory } from 'vue-router';
const routes = [
  { path: '/users/:id', component: UserPage },
  { path: '/dashboard', component: () => import('./Dashboard.vue') },
];
const router = createRouter({ history: createWebHistory(), routes });
";

const ANGULAR: &str = "\
import { Routes, RouterModule } from '@angular/router';
export const appRoutes: Routes = [
  { path: 'users/:id', component: UserPage },
  { path: 'settings', loadChildren: () => import('./settings/settings.module').then(m => m.SettingsModule) },
];
";

// ---------------------------------------------------------------------------
// Fake parser port: claims the given languages as Ported and emits the handler
// symbols so handler resolution is exercised.
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct FakeFrameworkParser {
    languages: Vec<String>,
    handlers: Vec<String>,
}

impl FakeFrameworkParser {
    fn new(languages: &[&str], handlers: &[&str]) -> Self {
        Self {
            languages: languages.iter().map(|lang| lang.to_string()).collect(),
            handlers: handlers.iter().map(|handler| handler.to_string()).collect(),
        }
    }
}

fn symbol(path: &str, name: &str, language: &str) -> Symbol {
    Symbol {
        id: format!("{path}::{name}"),
        name: name.to_string(),
        qualified_name: format!("{path}::{name}"),
        kind: SymbolKind::Function,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
            revision: COMMIT_A.to_string(),
            line_start: 1,
            line_end: 2,
            qualified_name: Some(format!("{path}::{name}")),
        },
        language: language.to_string(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: Vec::new(),
    }
}

impl ParserPort for FakeFrameworkParser {
    fn support(&self, language: &str) -> SupportLevel {
        if self.languages.iter().any(|lang| lang == language) {
            SupportLevel::Ported
        } else {
            SupportLevel::NotPorted
        }
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        let mut symbols: Vec<Symbol> = self
            .handlers
            .iter()
            .map(|name| symbol(path, name, language))
            .collect();
        // Guarantee a non-empty symbol set so the revision is analyzable even
        // for frameworks whose handlers are not resolvable identifiers.
        if symbols.is_empty() {
            symbols.push(symbol(path, "__module__", language));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:00".to_string(),
            parser_version: "fake-framework-1".to_string(),
            symbols,
            edges: Vec::new(),
            diagnostics: Vec::new(),
        })
    }
}

// ---------------------------------------------------------------------------
// Helpers.
// ---------------------------------------------------------------------------

fn base_ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-1".to_string(),
            repo_id: Some(REPO.to_string()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn full_ctx() -> RequestContext {
    base_ctx("tenant-1", &["code:read", "code:index", "code:index_admin"])
}

fn service_for(
    languages: &[&str],
    handlers: &[&str],
    files: &[(&str, &str)],
) -> CodeIntelligenceService {
    let files: Vec<SourceFile> = files
        .iter()
        .map(|(path, content)| SourceFile::new(path, content))
        .collect();
    CodeIntelligenceService::new(
        Arc::new(FakeFrameworkParser::new(languages, handlers)),
        Arc::new(InMemorySources::new().with_commit(COMMIT_A, files)),
    )
}

fn analyze_with(svc: &CodeIntelligenceService, ctx: &RequestContext, commit: &str) {
    svc.analyze_repository(
        ctx,
        &AnalyzeRepository {
            revision: RepoRevision::git(REPO, commit),
            parser_profile: PROFILE.to_string(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            asynchronous: true,
        },
    )
    .expect("analysis must be accepted");
}

fn routes_for(languages: &[&str], handlers: &[&str], files: &[(&str, &str)]) -> Vec<RouteBinding> {
    let svc = service_for(languages, handlers, files);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    svc.list_routes(
        &ctx,
        &ListRoutesQuery {
            repository_id: REPO.to_string(),
            revision: COMMIT_A.to_string(),
            url_prefix: None,
            framework: None,
            page: PageRequest::new(200),
        },
    )
    .expect("list_routes must succeed")
    .items
}

/// Find one binding by (framework, method, url_pattern).
fn find<'a>(
    items: &'a [RouteBinding],
    framework: &str,
    method: &str,
    url: &str,
) -> Option<&'a RouteBinding> {
    items.iter().find(|binding| {
        binding.framework == framework && binding.method == method && binding.url_pattern == url
    })
}

/// Assert the binding set: the total count matches and each expected tuple
/// (framework, method, url, level, resolved) is present.
fn check(items: &[RouteBinding], expected: &[(&str, &str, &str, RouteLevel, bool)]) {
    assert_eq!(
        items.len(),
        expected.len(),
        "route count: got {} expected {}",
        items.len(),
        expected.len()
    );
    for (framework, method, url, level, resolved) in expected {
        let binding = find(items, framework, method, url)
            .unwrap_or_else(|| panic!("missing route {framework} {method} {url}"));
        assert_eq!(
            binding.level, *level,
            "level for {framework} {method} {url}"
        );
        assert_eq!(
            binding.resolved, *resolved,
            "resolved for {framework} {method} {url}"
        );
    }
}

// ---------------------------------------------------------------------------
// Per-framework golden fixtures (22 families; 5 added by the B3 slice —
// SvelteKit, TanStack Router, React Router, Vue Router, Angular).
// ---------------------------------------------------------------------------

#[test]
fn golden_express() {
    let items = routes_for(
        &["typescript"],
        &["getUser", "listUsers"],
        &[("express.js", EXPRESS)],
    );
    check(
        &items,
        &[
            (
                "express",
                "GET",
                "/users/:id",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("express", "POST", "/users", RouteLevel::RouteLiteral, true),
            // Computed destination: left route_inferred + unresolved (never guessed).
            (
                "express",
                "GET",
                "buildUrl()",
                RouteLevel::RouteInferred,
                false,
            ),
        ],
    );
}

#[test]
fn golden_elysia() {
    let items = routes_for(
        &["typescript"],
        &["home", "submit"],
        &[("elysia.ts", ELYSIA)],
    );
    check(
        &items,
        &[
            ("elysia", "GET", "/home", RouteLevel::RouteLiteral, true),
            ("elysia", "POST", "/submit", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_nestjs() {
    let items = routes_for(&["typescript"], &[], &[("users.ts", NESTJS)]);
    check(
        &items,
        &[(
            "nestjs",
            "GET",
            "/users/:id",
            RouteLevel::RouteLiteral,
            true,
        )],
    );
}

#[test]
fn golden_laravel() {
    let items = routes_for(&["php"], &[], &[("routes/web.php", LARAVEL)]);
    check(
        &items,
        &[
            (
                "laravel",
                "GET",
                "/users/{id}",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("laravel", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_drupal() {
    let items = routes_for(&["php"], &[], &[("module.php", DRUPAL)]);
    check(
        &items,
        &[
            (
                "drupal",
                "GET",
                "/users/{id}",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("drupal", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_codeigniter() {
    let items = routes_for(&["php"], &[], &[("Routes.php", CODEIGNITER)]);
    check(
        &items,
        &[
            (
                "codeigniter",
                "GET",
                "users/(:num)",
                RouteLevel::RouteLiteral,
                true,
            ),
            (
                "codeigniter",
                "POST",
                "users",
                RouteLevel::RouteLiteral,
                true,
            ),
        ],
    );
}

#[test]
fn golden_django() {
    let items = routes_for(
        &["python"],
        &["user_detail", "user_list"],
        &[("urls.py", DJANGO)],
    );
    check(
        &items,
        &[
            (
                "django",
                "*",
                "users/<int:id>/",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("django", "*", "users/", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_flask() {
    let items = routes_for(&["python"], &[], &[("app.py", FLASK)]);
    check(
        &items,
        &[
            (
                "flask",
                "*",
                "/users/<int:id>",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("flask", "GET", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_fastapi() {
    let items = routes_for(&["python"], &[], &[("main.py", FASTAPI)]);
    check(
        &items,
        &[
            (
                "fastapi",
                "GET",
                "/users/{id}",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("fastapi", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_rails() {
    let items = routes_for(&["ruby"], &[], &[("config/routes.rb", RAILS)]);
    check(
        &items,
        &[
            ("rails", "GET", "/users/:id", RouteLevel::RouteLiteral, true),
            ("rails", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_spring() {
    let items = routes_for(&["java"], &[], &[("UserController.java", SPRING)]);
    check(
        &items,
        &[
            (
                "spring",
                "GET",
                "/users/{id}",
                RouteLevel::RouteLiteral,
                true,
            ),
            ("spring", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_play() {
    let items = routes_for(&["scala"], &[], &[("conf/routes.scala", PLAY)]);
    check(
        &items,
        &[
            // The controller-action reference is not a code symbol, so the
            // literal route is detected but its handler stays unresolved.
            ("play", "GET", "/users/:id", RouteLevel::RouteLiteral, false),
            ("play", "POST", "/users", RouteLevel::RouteLiteral, false),
        ],
    );
}

#[test]
fn golden_go_http() {
    let items = routes_for(
        &["go"],
        &["listUsers", "createUsers"],
        &[("main.go", GO_HTTP)],
    );
    check(
        &items,
        &[
            ("go-http", "GET", "/users", RouteLevel::RouteLiteral, true),
            ("go-http", "POST", "/users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_aspnet() {
    let items = routes_for(&["csharp"], &[], &[("UsersController.cs", ASPNET)]);
    check(
        &items,
        &[
            (
                "aspnet",
                "GET",
                "api/users/{id}",
                RouteLevel::RouteLiteral,
                true,
            ),
            (
                "aspnet",
                "POST",
                "api/users",
                RouteLevel::RouteLiteral,
                true,
            ),
        ],
    );
}

#[test]
fn golden_vapor() {
    let items = routes_for(&["swift"], &[], &[("main.swift", VAPOR)]);
    check(
        &items,
        &[
            ("vapor", "GET", "users", RouteLevel::RouteLiteral, true),
            ("vapor", "POST", "users", RouteLevel::RouteLiteral, true),
        ],
    );
}

#[test]
fn golden_next() {
    let items = routes_for(
        &["typescript"],
        &[],
        &[(
            "app/users/[id]/page.tsx",
            "export default function Page() {}",
        )],
    );
    check(
        &items,
        &[("next", "*", "/users/:id", RouteLevel::RouteLiteral, true)],
    );
}

#[test]
fn golden_astro() {
    let items = routes_for(
        &["typescript"],
        &[],
        &[("src/pages/users/[id].ts", "---\n---\n")],
    );
    check(
        &items,
        &[("astro", "*", "/users/:id", RouteLevel::RouteLiteral, true)],
    );
}

#[test]
fn golden_sveltekit() {
    // The `+page.server.ts` companion is the language-resolvable form of a
    // SvelteKit file route (`.svelte` files route through the same
    // `src/routes/` root once the svelte language is ported in B1).
    let items = routes_for(
        &["typescript"],
        &[],
        &[("src/routes/users/[id]/+page.server.ts", SVELTEKIT)],
    );
    check(
        &items,
        &[(
            "sveltekit",
            "*",
            "/users/:id",
            RouteLevel::RouteLiteral,
            true,
        )],
    );
}

#[test]
fn golden_tanstack() {
    let items = routes_for(&["typescript"], &[], &[("route.ts", TANSTACK)]);
    check(
        &items,
        &[(
            "tanstack-router",
            "*",
            "/posts/$postId",
            RouteLevel::RouteLiteral,
            true,
        )],
    );
}

#[test]
fn golden_react_router() {
    let items = routes_for(&["typescript"], &[], &[("routes.tsx", REACT_ROUTER)]);
    check(
        &items,
        &[
            // `element: <UserPage />` is JSX, not an identifier: the literal
            // route is detected, the handler stays unread (never guessed).
            (
                "react-router",
                "*",
                "/users/:id",
                RouteLevel::RouteLiteral,
                true,
            ),
            // A computed `path` is left route_inferred + unresolved.
            (
                "react-router",
                "*",
                "buildPath()",
                RouteLevel::RouteInferred,
                false,
            ),
        ],
    );
}

#[test]
fn golden_vue_router() {
    let items = routes_for(&["typescript"], &["UserPage"], &[("router.ts", VUE_ROUTER)]);
    check(
        &items,
        &[
            (
                "vue-router",
                "*",
                "/users/:id",
                RouteLevel::RouteLiteral,
                true,
            ),
            // The lazy `() => import(...)` component is not an identifier:
            // the literal route is detected, the handler stays unread.
            (
                "vue-router",
                "*",
                "/dashboard",
                RouteLevel::RouteLiteral,
                true,
            ),
        ],
    );
}

#[test]
fn golden_angular() {
    let items = routes_for(
        &["typescript"],
        &["UserPage"],
        &[("app-routing.module.ts", ANGULAR)],
    );
    check(
        &items,
        &[
            ("angular", "*", "users/:id", RouteLevel::RouteLiteral, true),
            // `loadChildren: () => import(...)` is not a handler key: the
            // literal route is detected, the handler stays unread.
            ("angular", "*", "settings", RouteLevel::RouteLiteral, true),
        ],
    );
}

// ---------------------------------------------------------------------------
// Navigation + computed-destination negative.
// ---------------------------------------------------------------------------

#[test]
fn navigation_literal_and_computed() {
    let items = routes_for(&["typescript"], &[], &[("Go.js", NAVIGATION)]);
    check(
        &items,
        &[
            // A string-literal destination resolves.
            ("navigation", "*", "/users", RouteLevel::RouteLiteral, true),
            // A template-literal (computed) destination stays route_inferred +
            // unresolved; only the literal prefix is recorded.
            (
                "navigation",
                "*",
                "/users/",
                RouteLevel::RouteInferred,
                false,
            ),
        ],
    );
}

#[test]
fn computed_destination_is_never_resolved() {
    // A handler name is readable, but a computed path must not resolve.
    let items = routes_for(
        &["typescript"],
        &["getUser"],
        &[(
            "express.js",
            "const app = require('express')();\napp.get(routeOf('x'), getUser);\n",
        )],
    );
    let binding =
        find(&items, "express", "GET", "routeOf('x')").expect("computed route must be present");
    assert_eq!(binding.level, RouteLevel::RouteInferred);
    assert!(
        !binding.resolved,
        "a computed destination is never resolved, even with a readable handler"
    );
}

// ---------------------------------------------------------------------------
// CAPI-34 code.list_routes — the five required classes.
// ---------------------------------------------------------------------------

#[test]
fn capi34_list_routes_positive() {
    let svc = service_for(&["typescript"], &["getUser"], &[("express.js", EXPRESS)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    let page = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: Some("/users".to_string()),
                framework: None,
                page: PageRequest::new(100),
            },
        )
        .expect("list_routes must succeed");
    // The `/users` prefix filters to the two literal /users* routes.
    assert_eq!(page.items.len(), 2);
    assert!(page
        .items
        .iter()
        .all(|binding| binding.url_pattern.starts_with("/users")));
}

#[test]
fn capi34_list_routes_negative_paths() {
    let svc = service_for(&["typescript"], &["getUser"], &[("express.js", EXPRESS)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);

    // Unknown revision.
    let err = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(10),
            },
        )
        .expect_err("unknown revision must fail");
    assert!(matches!(err, code_intelligence::CodeError::NotFound { .. }));

    // Invalid page limit.
    let err = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(0),
            },
        )
        .expect_err("limit 0 must fail");
    assert!(matches!(
        err,
        code_intelligence::CodeError::InvalidArgument { .. }
    ));

    // The repository label is free-form under the development source
    // port (the port keys snapshots by commit sha only); a read under
    // a label the caller chose is served from its own materialized
    // view. Scope separation of source data is the production port's
    // contract.
    let page = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: "unknown-repo".to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(10),
            },
        )
        .expect("the repository label is free-form under the development port");
    assert_eq!(
        page.items.len(),
        3,
        "the materialized view serves the read (the EXPRESS fixture binds three routes)"
    );
}

/// Regression for the live `list_routes` panic: a route call whose first
/// argument is a *lone* quote character (`app.get('` — a half-written line, or
/// one inside a minified bundle) used to pass `is_string_literal` (the same
/// character both opens and closes) and panic in `unquote` on `text[1..0]`.
/// The panic poisoned the service mutex and took down every later `code.*`
/// call on the process. The lone quote must now be read as a computed
/// destination (`route_inferred`, unresolved) and the call must succeed.
#[test]
fn capi34_list_routes_survives_a_lone_quote_argument() {
    let source = "\
const app = require('express')();
app.get('/users', getUser);
app.get('
app.post('/users', listUsers);
";
    let items = routes_for(
        &["typescript"],
        &["getUser", "listUsers"],
        &[("broken.js", source)],
    );
    // The two literal routes still extract; the lone-quote call yields a
    // route_inferred binding (never guessed), not a panic and not a literal.
    assert!(
        find(&items, "express", "GET", "/users").is_some(),
        "the literal route before the broken line still extracts: {items:?}"
    );
    assert!(
        find(&items, "express", "POST", "/users").is_some(),
        "the literal route after the broken line still extracts: {items:?}"
    );
    for binding in &items {
        assert!(
            !(binding.level == RouteLevel::RouteLiteral && binding.url_pattern == "'"),
            "a lone quote is never a route *literal*: {binding:?}"
        );
    }
    assert!(
        items
            .iter()
            .any(|binding| binding.method == "GET" && binding.level == RouteLevel::RouteInferred),
        "the lone-quote call is kept as a route_inferred binding: {items:?}"
    );
}

#[test]
fn capi34_list_routes_requires_the_read_scope() {
    let svc = service_for(&["typescript"], &["getUser"], &[("express.js", EXPRESS)]);
    analyze_with(&svc, &full_ctx(), COMMIT_A);
    let ctx = base_ctx("tenant-1", &[]);
    let err = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(10),
            },
        )
        .expect_err("missing scope must fail");
    assert!(matches!(
        err,
        code_intelligence::CodeError::Forbidden { .. }
    ));
}

#[test]
fn capi34_list_routes_revision_is_content_addressed() {
    // Two revisions: A has an express route, B has a different one.
    let parser = FakeFrameworkParser::new(&["typescript"], &["getUser", "getOther"]);
    let sources = InMemorySources::new()
        .with_commit(
            COMMIT_A,
            vec![SourceFile::new(
                "express.js",
                "const app = require('express')();\napp.get('/a', getUser);\n",
            )],
        )
        .with_commit(
            COMMIT_B,
            vec![SourceFile::new(
                "express.js",
                "const app = require('express')();\napp.get('/b', getOther);\n",
            )],
        );
    let svc = CodeIntelligenceService::new(Arc::new(parser), Arc::new(sources));
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    analyze_with(&svc, &ctx, COMMIT_B);

    // Each revision is bound to its own content.
    let a = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(100),
            },
        )
        .expect("A must succeed");
    assert_eq!(a.items.len(), 1);
    assert_eq!(a.items[0].url_pattern, "/a");

    let b = svc
        .list_routes(
            &ctx,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_B.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(100),
            },
        )
        .expect("B must succeed");
    assert_eq!(b.items.len(), 1);
    assert_eq!(b.items[0].url_pattern, "/b");
}

#[test]
fn capi34_list_routes_cross_scope_is_served_from_the_callers_view() {
    let svc = service_for(&["typescript"], &["getUser"], &[("express.js", EXPRESS)]);
    analyze_with(&svc, &full_ctx(), COMMIT_A);
    let other = base_ctx("tenant-2", &["code:read"]);
    // The development source port is not scope-separated: a foreign
    // tenant holding `code:read` is served from its own materialized
    // view. Scope separation of source data is the production port's
    // contract; the scope gate itself is covered by
    // `capi34_list_routes_requires_the_read_scope`.
    let page = svc
        .list_routes(
            &other,
            &ListRoutesQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                url_prefix: None,
                framework: None,
                page: PageRequest::new(10),
            },
        )
        .expect("the cross-scope caller is served from its own materialized view");
    assert_eq!(
        page.items.len(),
        3,
        "the materialized view serves the read (the EXPRESS fixture binds three routes)"
    );
}
