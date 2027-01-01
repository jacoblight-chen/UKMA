//! `tb3` unit tests, part 1 of 3.

use super::*;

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
                .any(|e| e.source == "m:sleep_base" && e.target.as_deref() == Some("m:sleep_dog")),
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
