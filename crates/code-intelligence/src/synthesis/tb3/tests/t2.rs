//! `tb3` unit tests, part 2 of 3.

use super::*;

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
            e.target.as_deref() == Some("m:save") && e.level == SynthesisLevel::CallbackSynthesized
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
        edges
            .iter()
            .any(|e| { e.source == "route:home" && e.target.as_deref() == Some("fn:middleware") }),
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
