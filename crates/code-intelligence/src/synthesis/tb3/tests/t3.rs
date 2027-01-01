//! `tb3` unit tests, part 3 of 3.

use super::*;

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
            e.source == "app.py::flask:* /" && e.target.as_deref() == Some("fn:index") && e.resolved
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
            e.source == "api.py::fastapi:POST /items" && e.target.as_deref() == Some("fn:create")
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
        edges
            .iter()
            .any(|e| { e.source == "app/api/users/route.ts::next-api:POST users" && !e.resolved }),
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
