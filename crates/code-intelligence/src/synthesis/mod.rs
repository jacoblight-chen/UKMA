//! Phase 10 S10-S02: dynamic-dispatch / cross-language bridge synthesis
//! (ADR-079, INV-11).
//!
//! Synthesis runs **after** extraction: a set of per-language synthesizers
//! walk the fully-parsed symbol map + raw source and emit `SynthesizedEdge`s.
//! Synthesis is strictly additive — it never rewrites a static parse result.
//!
//! INV-11 (honesty): a synthesized edge is **never** `static_exact`. When the
//! destination resolves to a symbol it is `static_possible`; otherwise it is
//! `unresolved`. Every synthesized edge also carries a level label
//! (`bridge_static` / `event_synthesized` / `callback_synthesized`) so a
//! reader can always tell a synthesized link apart from a parsed one.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::{CodeEdge, CodeEdgeKind, EdgeResolution, Symbol};

/// B3 (P3, W-3.2): template-surface synthesizer for the eight template
/// languages (vue, svelte, astro, razor-blazor, liquid, cfml, dfm,
/// mybatis). See `sfc` module docs for the design invariants.
pub mod sfc;

/// B2 (P2): refined Track B bridge-edge synthesizers (Tauri command/event,
/// Expo Router return). See `tb2` module docs for the design invariants.
pub mod tb2;

/// B3 (P3, W-3.1): framework navigation / link synthesizers (Next.js, React
/// Router, TanStack Router, Vue Router, SvelteKit). See `tb3` module docs for
/// the design invariants.
pub mod tb3;

/// W-3.9 (ADR-INT-013, U5): the dynamic-boundary report — the
/// per-synthesizer honest enumeration of the dispatch mechanisms that do
/// not converge statically.
pub mod boundary;

pub use boundary::{
    dynamic_boundary_run, BoundaryRun, DynamicBoundaryReport, SynthesizerBoundary,
    UnconvergedDispatch,
};

/// The honesty level of a synthesized edge (ADR-079).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynthesisLevel {
    /// A static cross-language bridge (a declaration in one language bound to a
    /// declaration in another: iOS/RN, Expo/Tauri, interface->impl).
    BridgeStatic,
    /// An emit/subscribe pair over a static event key.
    EventSynthesized,
    /// A handler / func-field bound to a callback.
    CallbackSynthesized,
}

impl SynthesisLevel {
    /// Canonical name (audit/telemetry).
    pub fn as_str(self) -> &'static str {
        match self {
            SynthesisLevel::BridgeStatic => "bridge_static",
            SynthesisLevel::EventSynthesized => "event_synthesized",
            SynthesisLevel::CallbackSynthesized => "callback_synthesized",
        }
    }
}

/// A synthesized edge before it is lowered into a [`CodeEdge`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SynthesizedEdge {
    /// Source symbol id.
    pub source: String,
    /// Target symbol id, when the destination resolved.
    pub target: Option<String>,
    /// Edge kind.
    pub kind: CodeEdgeKind,
    /// Honesty level (ADR-079).
    pub level: SynthesisLevel,
    /// Whether the destination resolved to a symbol.
    pub resolved: bool,
}

impl SynthesizedEdge {
    /// INV-11: a synthesized edge is never `static_exact` — a resolved
    /// destination is `static_possible`, an unresolved one is `unresolved`.
    pub fn resolution(&self) -> EdgeResolution {
        if self.resolved {
            EdgeResolution::StaticPossible
        } else {
            EdgeResolution::Unresolved
        }
    }

    /// Lower into a [`CodeEdge`] (INV-11: never `static_exact`).
    pub fn to_code_edge(self) -> CodeEdge {
        let resolution = if self.resolved {
            EdgeResolution::StaticPossible
        } else {
            EdgeResolution::Unresolved
        };
        CodeEdge {
            source: self.source,
            target: self.target,
            kind: self.kind,
            resolution,
            confidence: Some(0.5),
            evidence_ids: vec![format!("synthesis:{}", self.level.as_str())],
            import_path: None,
        }
    }
}

/// The context handed to every synthesizer: the complete symbol map plus the
/// per-file raw source (path, language, content).
pub struct SynthesisContext<'a> {
    /// Complete symbol map (id -> symbol), so a handler defined in a later file
    /// still resolves.
    pub symbols: &'a BTreeMap<String, Symbol>,
    /// Per-file raw source: `(path, language, content)`.
    pub files: &'a [(String, String, String)],
}

impl SynthesisContext<'_> {
    /// Resolve a simple name to a symbol id across the complete map.
    pub fn find_symbol(&self, name: &str) -> Option<String> {
        self.symbols
            .values()
            .find(|symbol| symbol.name == name)
            .map(|symbol| symbol.id.clone())
    }

    /// All symbols whose simple name equals `name` (deterministic order by id).
    /// Track B (B2) needs the *set* of matches: a bridge edge is emitted only
    /// when the match is unique — a name shared by several symbols is a tie,
    /// and a tie links nothing (an edge onto the wrong symbol is worse than
    /// none).
    pub fn find_symbols(&self, name: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .symbols
            .values()
            .filter(|symbol| symbol.name == name)
            .map(|symbol| symbol.id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// All symbols named `name` whose language is `language` (by id).
    pub fn find_symbols_of_language(&self, name: &str, language: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .symbols
            .values()
            .filter(|symbol| symbol.name == name && symbol.language == language)
            .map(|symbol| symbol.id.clone())
            .collect();
        ids.sort();
        ids
    }
}

/// The result of running the synthesizer set within a time budget.
pub struct SynthesisResult {
    /// Synthesized edges (each carries a level; never `static_exact`).
    pub edges: Vec<SynthesizedEdge>,
    /// Wall-clock spent in milliseconds.
    pub elapsed_ms: u64,
    /// Whether the budget was hit (deferred work is marked stale).
    pub timed_out: bool,
    /// Number of edges deferred because the budget ran out.
    pub deferred: usize,
}

/// The default synthesizer set (deterministic order).
///
/// B2 (P2): the refined Track B [`tb2::TauriSynthesizer`] supersedes the
/// simpler Track A [`ExpoTauriSynthesizer`] for the shared `invoke` /
/// `commands.` surface (it adds registration gating, camelCase -> snake_case
/// keys, and the tie/fan-out invariants), and [`tb2::ExpoRouterReturnSynthesizer`]
/// adds the Expo Router `navigates` hop. The Track A [`ExpoTauriSynthesizer`]
/// remains exported for backward compatibility but is no longer in the default
/// set (to avoid near-duplicate `invoke` edges).
pub fn default_synthesizers() -> Vec<Box<dyn LanguageSynthesizer>> {
    vec![
        Box::new(CallbackSynthesizer),
        Box::new(EventEmitterSynthesizer),
        Box::new(IosRnBridgeSynthesizer),
        Box::new(tb2::TauriSynthesizer),
        Box::new(tb2::ExpoRouterReturnSynthesizer),
        Box::new(ReactReRenderSynthesizer),
        Box::new(InterfaceImplSynthesizer),
        // B3 (P3, W-3.1): framework navigation / link synthesizers.
        Box::new(tb3::NextLinkSynthesizer),
        Box::new(tb3::ReactRouterLinkSynthesizer),
        Box::new(tb3::TanstackLinkSynthesizer),
        Box::new(tb3::VueRouterLinkSynthesizer),
        Box::new(tb3::SvelteKitLinkSynthesizer),
        // B3 (P3, W-3.1) batch 2: cross-tier channel (client http -> server route).
        Box::new(tb3::CrossTierSynthesizer),
        // B3 (P3, W-3.1) batch 3: test-request channel (test -> server route).
        Box::new(tb3::TestRequestSynthesizer),
        // B3 (P3, W-3.1) batch 4: JS/TS state & store family (8 passes).
        Box::new(tb3::ClosureCollectionSynthesizer),
        Box::new(tb3::ReduxThunkSynthesizer),
        Box::new(tb3::ConstAliasSynthesizer),
        Box::new(tb3::ObjectRegistrySynthesizer),
        Box::new(tb3::RtkQuerySynthesizer),
        Box::new(tb3::PiniaStoreSynthesizer),
        Box::new(tb3::VuexDispatchSynthesizer),
        Box::new(tb3::ReactJsxSynthesizer),
        // B3 (P3, W-3.1) batch 5: field channels, Vue/SvelteKit/Angular
        // templates, Next.js proxy.
        Box::new(tb3::FieldChannelSynthesizer),
        Box::new(tb3::VueTemplateSynthesizer),
        Box::new(tb3::SvelteKitLoadSynthesizer),
        Box::new(tb3::SvelteKitPageSynthesizer),
        Box::new(tb3::AngularTemplateSynthesizer),
        Box::new(tb3::NextProxySynthesizer),
        // B3 (P3, W-3.1) batch 6: async job / event dispatch across
        // frameworks (celery, spring, mediatr, sidekiq, erlang, laravel)
        // and Go bridge families (go-grpc, gin, goframe, go func-field).
        Box::new(tb3::CeleryDispatchSynthesizer),
        Box::new(tb3::SpringEventSynthesizer),
        Box::new(tb3::MediatrDispatchSynthesizer),
        Box::new(tb3::SidekiqDispatchSynthesizer),
        Box::new(tb3::ErlangBehaviourSynthesizer),
        Box::new(tb3::LaravelEventSynthesizer),
        Box::new(tb3::GoGrpcStubImplSynthesizer),
        Box::new(tb3::GinMiddlewareChainSynthesizer),
        Box::new(tb3::GoframeRouteSynthesizer),
        Box::new(tb3::GoFuncFieldSynthesizer),
        // B3 (P3, W-3.1) batch 7: Delphi forms, Dart/Flutter state,
        // ArkUI state/emitter/route, C++ overrides, Kotlin expect/actual,
        // and the interface-override family (incl. Go + Rust).
        Box::new(tb3::PascalFormSynthesizer),
        Box::new(tb3::FlutterBuildSynthesizer),
        Box::new(tb3::ArkuiStateSynthesizer),
        Box::new(tb3::ArkuiEmitterSynthesizer),
        Box::new(tb3::ArkuiRouteSynthesizer),
        Box::new(tb3::CppOverrideSynthesizer),
        Box::new(tb3::KotlinExpectActualSynthesizer),
        Box::new(tb3::IfaceOverrideSynthesizer),
        // B3 (P3, W-3.1) batch 8: HTTP route registration -> handler
        // (router class): express, elysia, nestjs, nuxt, django, flask,
        // fastapi, play, vapor.
        Box::new(tb3::ExpressRouteSynthesizer),
        Box::new(tb3::ElysiaRouteSynthesizer),
        Box::new(tb3::NestjsControllerSynthesizer),
        Box::new(tb3::NuxtPageSynthesizer),
        Box::new(tb3::DjangoRouteSynthesizer),
        Box::new(tb3::FlaskRouteSynthesizer),
        Box::new(tb3::FastapiRouteSynthesizer),
        Box::new(tb3::PlayRouteSynthesizer),
        Box::new(tb3::VaporRouteSynthesizer),
        // B3 (P3, W-3.1) batch 9: router class (cont'd): fastify,
        // koa-router, next.js api routes, sinatra, chi, echo, gin routes.
        Box::new(tb3::FastifyRouteSynthesizer),
        Box::new(tb3::KoaRouterSynthesizer),
        Box::new(tb3::NextApiRouteSynthesizer),
        Box::new(tb3::SinatraRouteSynthesizer),
        Box::new(tb3::ChiRouteSynthesizer),
        Box::new(tb3::EchoRouteSynthesizer),
        Box::new(tb3::GinRouteSynthesizer),
        // B3 (P3, W-3.1) batch 10: router class (cont'd): actix-web,
        // rocket, laravel routes, spring-mvc, phoenix router.
        Box::new(tb3::ActixWebRouteSynthesizer),
        Box::new(tb3::RocketRouteSynthesizer),
        Box::new(tb3::LaravelRouteSynthesizer),
        Box::new(tb3::SpringMvcRouteSynthesizer),
        Box::new(tb3::PhoenixRouterSynthesizer),
        // B3 (P3, W-3.2): template-surface synthesizer — the markup
        // bindings of the eight template languages (vue, svelte, astro,
        // razor-blazor, liquid, cfml, dfm, mybatis).
        Box::new(sfc::SfcTemplateSynthesizer),
    ]
}

/// Min-interval guard (CodeGraph `SYNTH_MIN_INTERVAL_MS` parity): prevents
/// re-synthesizing too frequently on full rebuilds. A re-run within the
/// min-interval of the previous run is deferred — the caller keeps the
/// previous edges and marks them stale by age.
pub struct SynthesisGate {
    last_run: Option<Instant>,
    min_interval: Duration,
}

impl SynthesisGate {
    /// A guard that defers re-runs within `min_interval` of the last run.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            last_run: None,
            min_interval,
        }
    }
    /// `true` when a re-run may proceed (far enough from the last run, or
    /// never run).
    pub fn should_run(&self) -> bool {
        match self.last_run {
            Some(last) => last.elapsed() >= self.min_interval,
            None => true,
        }
    }
    /// Record that a run completed now.
    pub fn record_run(&mut self) {
        self.last_run = Some(Instant::now());
    }
}

/// A per-language synthesizer: marker-driven, additive, level-labeled.
pub trait LanguageSynthesizer {
    /// Stable synthesizer id (telemetry + feature flag).
    fn id(&self) -> &'static str;
    /// Produce synthesized edges for the context.
    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge>;
    /// W-3.9: territory annotation — the dispatch surface this synthesizer
    /// owns (defaults to the id; a synthesizer may refine it).
    fn territory(&self) -> String {
        self.id().to_string()
    }
    /// W-3.9: the dispatch mechanisms this synthesizer intentionally does
    /// not resolve statically (the honest unconverged boundary). Default:
    /// the literal-only invariant — a computed / runtime-constructed
    /// destination never converges statically and is never guessed
    /// (INV-11).
    fn unconverged(&self) -> Vec<UnconvergedDispatch> {
        vec![UnconvergedDispatch::new(
            "dynamic_destination",
            "marker-driven static matching: a computed or runtime-constructed \
             destination does not converge statically and is never guessed \
             (INV-11)",
        )]
    }
}

/// Run the synthesizer set within a wall-clock budget. When the budget is hit,
/// the work is cut off: the edges produced so far are returned and the remainder
/// is counted as `deferred` (the caller marks them stale).
pub fn run(
    synthesizers: &[Box<dyn LanguageSynthesizer>],
    ctx: &SynthesisContext<'_>,
    budget: Duration,
) -> SynthesisResult {
    let started = Instant::now();
    let mut edges: Vec<SynthesizedEdge> = Vec::new();
    let mut timed_out = false;
    let mut deferred = 0usize;
    for (index, synthesizer) in synthesizers.iter().enumerate() {
        if started.elapsed() > budget {
            timed_out = true;
            deferred = synthesizers.len() - index;
            break;
        }
        edges.extend(synthesizer.synthesize(ctx));
    }
    let elapsed_ms = started.elapsed().as_millis() as u64;
    SynthesisResult {
        edges,
        elapsed_ms,
        timed_out,
        deferred,
    }
}

// ---------------------------------------------------------------------------
// Marker helpers (literal-only destinations; a computed key stays unresolved).
// ---------------------------------------------------------------------------

/// Read a quoted literal key (`'x'`, `"x"`, `` `x` ``) from `rest`; a computed
/// key yields `None` (never guessed).
fn quoted_key(rest: &str) -> Option<&str> {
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

/// Split a call body into top-level arguments (trimmed), stopping at the
/// call's own closing `)`.
fn arguments(body: &str) -> Vec<&str> {
    let body = body.trim_start();
    let bytes = body.as_bytes();
    let mut out: Vec<&str> = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    if i > start {
                        out.push(body[start..i].trim());
                    }
                    break;
                }
                depth -= 1;
            }
            b',' if depth == 0 => {
                out.push(body[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if i == bytes.len() && start < bytes.len() {
        out.push(body[start..].trim());
    }
    out
}

/// The first argument token of a call body.
fn first_argument(body: &str) -> Option<&str> {
    arguments(body).into_iter().next()
}

/// The handler argument: the last identifier-like argument, rejecting keyword
/// arguments (`use:`, `to:`) that end in `:`.
fn handler_argument(body: &str) -> Option<String> {
    arguments(body)
        .into_iter()
        .rev()
        .find(|token| is_identifier_like(token) && !token.ends_with(':'))
        .map(|token| token.to_string())
}

fn is_identifier_like(token: &str) -> bool {
    !token.is_empty()
        && token.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || byte == b'_'
                || byte == b'.'
                || byte == b':'
                || byte == b'#'
        })
}

// ---------------------------------------------------------------------------
// 1. Callback synthesis (JS/TS event handlers, Go func fields).
// ---------------------------------------------------------------------------

pub struct CallbackSynthesizer;

impl LanguageSynthesizer for CallbackSynthesizer {
    fn id(&self) -> &'static str {
        "callback"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        // JS/TS: `addEventListener('<event>', handler)` / `.on('<event>', handler)`.
        for (path, _language, content) in ctx.files {
            for line in content.lines() {
                for marker in ["addEventListener(", ".on(", ".once(", ".subscribe("] {
                    if !line.contains(marker) {
                        continue;
                    }
                    let after = &line[line.find(marker).unwrap() + marker.len()..];
                    let Some(key) = quoted_key(after) else {
                        continue; // computed key: never guessed
                    };
                    // The handler is the second argument.
                    let after_key = &after[key.len() + 1..];
                    let Some(handler) = handler_argument(after_key) else {
                        continue;
                    };
                    let Some(target) = ctx.find_symbol(&handler) else {
                        continue;
                    };
                    let source = format!("{}::cb:{key}", path);
                    edges.push(SynthesizedEdge {
                        source,
                        target: Some(target),
                        kind: CodeEdgeKind::References,
                        level: SynthesisLevel::CallbackSynthesized,
                        resolved: true,
                    });
                }
            }
        }
        // Go: a func-typed field being assigned, `x.f = func(...)`.
        for (path, language, content) in ctx.files {
            if language != "go" {
                continue;
            }
            for line in content.lines() {
                if !line.contains("= func(") && !line.contains("= func )") {
                    continue;
                }
                if let Some(eq) = line.find("= ") {
                    let head = &line[..eq];
                    if let Some(dot) = head.rfind('.') {
                        let field = head[dot + 1..].trim();
                        if is_identifier_like(field) {
                            let source = format!("{path}::go_fn_field:{}", head.trim());
                            edges.push(SynthesizedEdge {
                                source,
                                target: None,
                                kind: CodeEdgeKind::References,
                                level: SynthesisLevel::CallbackSynthesized,
                                resolved: false,
                            });
                        }
                    }
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 2. Event emitter pairs (static event key emit -> subscribe).
// ---------------------------------------------------------------------------

pub struct EventEmitterSynthesizer;

impl LanguageSynthesizer for EventEmitterSynthesizer {
    fn id(&self) -> &'static str {
        "event-emitter"
    }

    fn unconverged(&self) -> Vec<UnconvergedDispatch> {
        vec![UnconvergedDispatch::new(
            "computed_event_key",
            "an event key that is computed (a call, a template literal, a \
             concatenation) does not converge statically and is never \
             guessed (INV-11)",
        )]
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut emit_keys: Vec<String> = Vec::new();
        for (_path, _language, content) in ctx.files {
            for line in content.lines() {
                for marker in [".emit(", ".emitTo(", "emitter.emit(", "Emitter.emit("] {
                    if !line.contains(marker) {
                        continue;
                    }
                    let after = &line[line.find(marker).unwrap() + marker.len()..];
                    if let Some(key) = quoted_key(after) {
                        emit_keys.push(key.to_string());
                    }
                }
            }
        }
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            for line in content.lines() {
                for marker in [".on(", ".once(", ".subscribe(", ".addListener("] {
                    if !line.contains(marker) {
                        continue;
                    }
                    let after = &line[line.find(marker).unwrap() + marker.len()..];
                    let Some(key) = quoted_key(after) else {
                        continue;
                    };
                    let Some(handler) = handler_argument(&after[key.len() + 1..]) else {
                        continue;
                    };
                    let Some(target) = ctx.find_symbol(&handler) else {
                        continue;
                    };
                    let known = emit_keys.iter().any(|k| k == key);
                    if !known {
                        continue; // no matching emit: not a pair
                    }
                    let source = format!("{path}::on:{key}");
                    edges.push(SynthesizedEdge {
                        source,
                        target: Some(target),
                        kind: CodeEdgeKind::References,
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
// 3. iOS/RN bridges (Swift<->ObjC, TurboModules, Fabric, Paper).
// ---------------------------------------------------------------------------

pub struct IosRnBridgeSynthesizer;

impl LanguageSynthesizer for IosRnBridgeSynthesizer {
    fn id(&self) -> &'static str {
        "ios-rn-bridge"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            // Paper: requireNativeComponent('<Native>') -> a native symbol.
            for line in content.lines() {
                if let Some(pos) = line.find("requireNativeComponent(") {
                    let after = &line[pos + "requireNativeComponent(".len()..];
                    if let Some(component) = quoted_key(after) {
                        if let Some(target) = ctx.find_symbol(component) {
                            edges.push(SynthesizedEdge {
                                source: format!("{path}::requireNativeComponent:{component}"),
                                target: Some(target),
                                kind: CodeEdgeKind::References,
                                level: SynthesisLevel::BridgeStatic,
                                resolved: true,
                            });
                        }
                    }
                }
                // TurboModules: @ReactProp / RCT_EXPORT_VIEW_PROPERTY / RCT_EXPORT_METHOD.
                for marker in [
                    "@ReactProp(",
                    "RCT_EXPORT_VIEW_PROPERTY(",
                    "RCT_EXPORT_METHOD(",
                ] {
                    if let Some(pos) = line.find(marker) {
                        let after = &line[pos + marker.len()..];
                        if let Some(name) = quoted_key(after) {
                            if let Some(target) = ctx.find_symbol(name) {
                                edges.push(SynthesizedEdge {
                                    source: format!("{path}::{marker}{name}"),
                                    target: Some(target),
                                    kind: CodeEdgeKind::References,
                                    level: SynthesisLevel::BridgeStatic,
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
// 4. Expo Modules + Tauri (invoke('x') <-> #[tauri::command] / commands.x()).
// ---------------------------------------------------------------------------

pub struct ExpoTauriSynthesizer;

impl LanguageSynthesizer for ExpoTauriSynthesizer {
    fn id(&self) -> &'static str {
        "expo-tauri"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        // JS side: `invoke('x')` and `commands.x()` bridge to the native command
        // `x`. A missing native command leaves the edge unresolved.
        for (path, _language, content) in ctx.files {
            for line in content.lines() {
                if let Some(pos) = line.find("invoke(") {
                    let after = &line[pos + "invoke(".len()..];
                    if let Some(name) = quoted_key(after) {
                        let target = ctx.find_symbol(name);
                        let resolved = target.is_some();
                        edges.push(SynthesizedEdge {
                            source: format!("{path}::invoke:{name}"),
                            target,
                            kind: CodeEdgeKind::References,
                            level: SynthesisLevel::BridgeStatic,
                            resolved,
                        });
                    }
                }
                if let Some(pos) = line.find("commands.") {
                    let after = &line[pos + "commands.".len()..];
                    let name = first_argument(after).unwrap_or("");
                    if !name.is_empty() && is_identifier_like(name) {
                        let target = ctx.find_symbol(name);
                        let resolved = target.is_some();
                        edges.push(SynthesizedEdge {
                            source: format!("{path}::commands.{name}"),
                            target,
                            kind: CodeEdgeKind::References,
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
// 5. React re-render hops (state -> build()/render; static keys only).
// ---------------------------------------------------------------------------

pub struct ReactReRenderSynthesizer;

impl LanguageSynthesizer for ReactReRenderSynthesizer {
    fn id(&self) -> &'static str {
        "react-rerender"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            for line in content.lines() {
                // A state setter call `set<Name>(value)`: a re-render hop to
                // the `build`/`render` symbol (static key only — the setter
                // name must be an identifier immediately followed by `(`).
                if let Some(pos) = line.find("set") {
                    let after = &line[pos + 3..];
                    let name = after
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or("");
                    if name.is_empty()
                        || !after.starts_with(name)
                        || !after[name.len()..].trim_start().starts_with('(')
                    {
                        continue;
                    }
                    for render_name in ["build", "render"] {
                        if let Some(target) = ctx.find_symbol(render_name) {
                            edges.push(SynthesizedEdge {
                                source: format!("{path}::set:{name}"),
                                target: Some(target),
                                kind: CodeEdgeKind::References,
                                level: SynthesisLevel::CallbackSynthesized,
                                resolved: true,
                            });
                            break;
                        }
                    }
                }
            }
        }
        edges
    }
}

// ---------------------------------------------------------------------------
// 6. interface -> impl resolution (type-alias / template instantiation;
//    a failure stays unresolved).
// ---------------------------------------------------------------------------

pub struct InterfaceImplSynthesizer;

impl LanguageSynthesizer for InterfaceImplSynthesizer {
    fn id(&self) -> &'static str {
        "interface-impl"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let interfaces: Vec<String> = ctx
            .symbols
            .values()
            .filter(|s| matches!(s.kind, crate::SymbolKind::Interface))
            .map(|s| s.id.clone())
            .collect();
        for (path, _language, content) in ctx.files {
            for line in content.lines() {
                // `impl Trait for Type` / `type X = ...<T>` alias resolution.
                if line.trim_start().starts_with("impl ") && line.contains(" for ") {
                    let rest = line.trim_start();
                    if let Some(trait_pos) = rest.find(' ') {
                        let trait_name = rest[trait_pos + 1..]
                            .split_whitespace()
                            .next()
                            .unwrap_or("");
                        if let Some(target) = ctx.find_symbol(trait_name) {
                            edges.push(SynthesizedEdge {
                                source: format!("{path}::impl"),
                                target: Some(target),
                                kind: CodeEdgeKind::Implements,
                                level: SynthesisLevel::BridgeStatic,
                                resolved: true,
                            });
                        } else if interfaces.iter().any(|i| i.contains(trait_name)) {
                            edges.push(SynthesizedEdge {
                                source: format!("{path}::impl:{trait_name}"),
                                target: None,
                                kind: CodeEdgeKind::Implements,
                                level: SynthesisLevel::BridgeStatic,
                                resolved: false,
                            });
                        }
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

    #[test]
    fn a_synthesized_edge_is_never_static_exact() {
        let resolved = SynthesizedEdge {
            source: "a".into(),
            target: Some("b".into()),
            kind: CodeEdgeKind::References,
            level: SynthesisLevel::BridgeStatic,
            resolved: true,
        };
        assert_eq!(resolved.resolution(), EdgeResolution::StaticPossible);
        let edge = resolved.to_code_edge();
        assert!(
            !edge.is_certain(),
            "a synthesized edge must never be certain"
        );
        assert_eq!(edge.resolution, EdgeResolution::StaticPossible);

        let unresolved = SynthesizedEdge {
            source: "a".into(),
            target: None,
            kind: CodeEdgeKind::References,
            level: SynthesisLevel::EventSynthesized,
            resolved: false,
        };
        assert_eq!(unresolved.resolution(), EdgeResolution::Unresolved);
    }

    #[test]
    fn every_synthesized_edge_carries_a_level() {
        for level in [
            SynthesisLevel::BridgeStatic,
            SynthesisLevel::EventSynthesized,
            SynthesisLevel::CallbackSynthesized,
        ] {
            assert!(!level.as_str().is_empty());
        }
        assert_eq!(SynthesisLevel::BridgeStatic.as_str(), "bridge_static");
        assert_eq!(
            SynthesisLevel::EventSynthesized.as_str(),
            "event_synthesized"
        );
        assert_eq!(
            SynthesisLevel::CallbackSynthesized.as_str(),
            "callback_synthesized"
        );
    }
}
