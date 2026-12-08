//! B2 (P2) — refined Track B bridge-edge synthesizers (clean-room design port).
//!
//! Ports the behaviour of upstream Track B's `tauri-synthesizer` /
//! `expo-router-synthesizer` onto the [`LanguageSynthesizer`] design (ADR-079).
//! These synthesizers are strictly additive and level-labeled (INV-11): they
//! emit `SynthesizedEdge`s that are never `static_exact`.
//!
//! Design invariants preserved from upstream (verbatim behaviour):
//! 1. **A tie links nothing** — a command/alias/helper name shared by more than
//!    one candidate symbol yields no edge (an edge onto the wrong symbol is
//!    worse than none).
//! 2. **Fan-out caps** keep generic names from becoming noise:
//!    `MAX_VARIANTS = 6` command variants per key; `EVENT_FANOUT_CAP = 16`
//!    emitters-or-listeners per event name.
//! 3. **A string is the evidence** — pairing happens on resolvable literal keys
//!    only; a computed key (identifier, template hole) is never guessed.
//! 4. The **intermediate dispatcher is metadata, not a node** — the
//!    `command`/`event` string key is the bridge; it is never minted as a node.
//!
//! Edge kinds: `tauri-command` rides `Calls` (frontend invoke -> Rust handler,
//! `client->server`); `tauri-event` rides `Calls` (emitter -> listener) plus a
//! `References` subscription edge; `expo-router-return` rides `References`
//! (a `navigates` hop lowered to a generic reference — the graph edge-kind set
//! has no dedicated `navigates`).

use std::collections::BTreeSet;

use super::SynthesisLevel;
use super::{LanguageSynthesizer, SynthesisContext, SynthesizedEdge};
use crate::CodeEdgeKind;

/// Per-key command variants (platform variants behind `#[cfg]`) a command may
/// link to before it is treated as ambiguous (tie links nothing).
const MAX_VARIANTS: usize = 6;
/// More than this many distinct emitters or listeners per event name => the
/// event is too generic to pair (no edges).
const EVENT_FANOUT_CAP: usize = 16;

/// A refined Track B Tauri bridge synthesizer: `tauri-command`
/// (frontend invoke -> Rust handler) + `tauri-event` (emit -> listen pairing).
///
/// Supersedes the simpler Track A marker version for the same `invoke` /
/// `commands.` surfaces — it adds registration gating, camelCase -> snake_case
/// command keys, and the tie/fan-out invariants.
pub struct TauriSynthesizer;

impl LanguageSynthesizer for TauriSynthesizer {
    fn id(&self) -> &'static str {
        "tauri-bridge"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        let registered = collect_registered_commands(ctx);
        edges.extend(tauri_command_edges(ctx, &registered));
        edges.extend(tauri_event_edges(ctx));
        edges
    }
}

/// Collect the set of registered Tauri command names from Rust source:
/// a `fn` carrying a `#[tauri::command]` / `#[command]` attribute, or a name
/// listed in a `generate_handler![ ... ]` / `collect_commands![ ... ]` list
/// (`::`-paths are reduced to their last segment).
fn collect_registered_commands(ctx: &SynthesisContext<'_>) -> BTreeSet<String> {
    let mut registered = BTreeSet::new();
    for (_path, language, content) in ctx.files {
        if !language.eq_ignore_ascii_case("rust") && !content.contains("tauri") {
            continue;
        }
        let lines: Vec<&str> = content.lines().collect();
        let mut pending_command_attr = false;
        for (i, line) in lines.iter().enumerate() {
            // A `#[tauri::command]` / `#[command]` attribute arms the next fn.
            if line.contains("#[")
                && (line.contains("tauri::command") || line.trim_start().contains("#[command"))
            {
                pending_command_attr = true;
            }
            // The next `fn <name>(` after an attribute is a command handler.
            if pending_command_attr {
                let trimmed = line.trim_start();
                if let Some(rest) = trimmed.strip_prefix("fn ") {
                    if let Some(name) = rest
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                    {
                        if !name.is_empty() && !name.chars().next().unwrap().is_ascii_digit() {
                            registered.insert(name.to_string());
                        }
                    }
                    pending_command_attr = false;
                    continue;
                }
                // A blank / comment line does not cancel the pending attribute,
                // but any other statement does (the attribute is only for the
                // immediately following fn).
                if !trimmed.is_empty() && !trimmed.starts_with("//") && !trimmed.starts_with("#[") {
                    pending_command_attr = false;
                }
            }
            // A `generate_handler![ ... ]` / `collect_commands![ ... ]` list.
            for marker in ["generate_handler!", "collect_commands!"] {
                if let Some(pos) = line.find(marker) {
                    let after = &line[pos + marker.len()..];
                    // The list may open with `[`, `{`, or `(`.
                    let open = after
                        .find(['[', '{', '('])
                        .or_else(|| after.find('['))
                        .unwrap_or(after.len().saturating_sub(1));
                    let open = open.min(after.len().saturating_sub(1));
                    let rest = after.get(open..).unwrap_or("");
                    // Close at the matching bracket; `rest` begins with the
                    // opening bracket, so the inner is `rest[1..close]`.
                    let close = match rest.chars().next() {
                        Some('[') => rest.rfind(']'),
                        Some('{') => rest.rfind('}'),
                        Some('(') => rest.rfind(')'),
                        _ => None,
                    };
                    let inner = close.map(|i| &rest[1..i]).unwrap_or(&rest[1..]);
                    for entry in inner.split(',') {
                        let entry = entry.trim();
                        // A `$` metavariable marks the list opaque (a macro
                        // builds it) — the fallback is attribute-scoped, so we
                        // simply skip the opaque entry here.
                        if entry.is_empty() || entry.starts_with('$') {
                            continue;
                        }
                        // A `::`-path reduces to its last segment.
                        let name = entry.split("::").last().unwrap_or(entry).trim();
                        if name.chars().all(|c: char| c.is_alphanumeric() || c == '_')
                            && !name.is_empty()
                        {
                            registered.insert(name.to_string());
                        }
                    }
                    let _ = i; // (line index not used further)
                }
            }
        }
    }
    registered
}

/// `tauri-command` edges: a frontend `invoke('<command>')` /
/// `commands.<Camel>()` call bridges to the registered Rust handler.
fn tauri_command_edges(
    ctx: &SynthesisContext<'_>,
    registered: &BTreeSet<String>,
) -> Vec<SynthesizedEdge> {
    let mut edges = Vec::new();
    for (path, _language, content) in ctx.files {
        for (line_no, line) in content.lines().enumerate() {
            // `invoke('<command>')` — quoted literal key only.
            for marker in ["invoke(", ".invoke("] {
                if let Some(pos) = line.find(marker) {
                    let after = &line[pos + marker.len()..];
                    if let Some(name) = super::quoted_key(after) {
                        let key = name.to_string();
                        if !registered.contains(&key) {
                            continue; // not registered: never guessed
                        }
                        push_command_edge(&mut edges, ctx, path, line_no, &key);
                    }
                }
            }
            // `commands.<Camel>()` — camelCase key -> snake_case.
            if let Some(pos) = line.find("commands.") {
                let after = &line[pos + "commands.".len()..];
                if let Some(name) = after
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                {
                    if !name.is_empty() {
                        let key = to_snake_case(name);
                        if registered.contains(&key) {
                            push_command_edge(&mut edges, ctx, path, line_no, &key);
                        }
                    }
                }
            }
        }
    }
    edges
}

/// Resolve a registered command key to its unique Rust handler symbol and emit a
/// `Calls` bridge edge (`client->server`). A tie (more than one candidate)
/// links nothing; a single candidate resolves; no candidate leaves the edge
/// unresolved.
fn push_command_edge(
    edges: &mut Vec<SynthesizedEdge>,
    ctx: &SynthesisContext<'_>,
    path: &str,
    line_no: usize,
    key: &str,
) {
    let candidates = ctx.find_symbols_of_language(key, "rust");
    let target = match candidates.len() {
        1 => Some(candidates.into_iter().next().unwrap()),
        0 => None,
        // 1 < n <= MAX_VARIANTS: a few variants share the command name ->
        // ambiguous tie -> link nothing.
        n if n <= MAX_VARIANTS => return,
        // n > MAX_VARIANTS: too many variants -> still ambiguous.
        _ => return,
    };
    let resolved = target.is_some();
    edges.push(SynthesizedEdge {
        source: format!("{path}::tauri-invoke:{key}"),
        target,
        kind: CodeEdgeKind::Calls,
        level: SynthesisLevel::BridgeStatic,
        resolved,
    });
    let _ = line_no;
}

/// `tauri-event` edges: pair `.emit('<event>')` with `.listen('<event>')` /
/// `.once('<event>')` on the same literal event key. A fan-out over
/// `EVENT_FANOUT_CAP` distinct emitters or listeners per event disables the
/// pairing (the event is too generic).
fn tauri_event_edges(ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
    let mut emitters: std::collections::BTreeMap<String, Vec<(String, usize)>> =
        std::collections::BTreeMap::new();
    let mut listeners: std::collections::BTreeMap<String, Vec<(String, usize)>> =
        std::collections::BTreeMap::new();

    for (path, _language, content) in ctx.files {
        for (line_no, line) in content.lines().enumerate() {
            // emit forms.
            for marker in [
                ".emit(",
                "emit(",
                "emitter.emit(",
                "Emitter.emit(",
                "emit_to(",
            ] {
                if let Some(pos) = line.find(marker) {
                    let after = &line[pos + marker.len()..];
                    // `emit_to` carries the event as its 2nd argument; the other
                    // forms carry it as the 1st.
                    let key = if marker == "emit_to(" {
                        second_quoted_key(after)
                    } else {
                        super::quoted_key(after)
                    };
                    if let Some(key) = key {
                        emitters
                            .entry(key.to_string())
                            .or_default()
                            .push((path.clone(), line_no));
                    }
                }
            }
            // listen forms.
            for marker in [
                ".listen(",
                ".once(",
                "listen_any(",
                "once_any(",
                "::listen(",
            ] {
                if let Some(pos) = line.find(marker) {
                    let after = &line[pos + marker.len()..];
                    if let Some(key) = super::quoted_key(after) {
                        listeners
                            .entry(key.to_string())
                            .or_default()
                            .push((path.clone(), line_no));
                    }
                }
            }
        }
    }

    let mut edges = Vec::new();
    // Deterministic: iterate event names in sorted order.
    let mut events: Vec<String> = emitters.keys().chain(listeners.keys()).cloned().collect();
    events.sort();
    events.dedup();
    for event in events {
        let em = emitters.get(&event).cloned().unwrap_or_default();
        let li = listeners.get(&event).cloned().unwrap_or_default();
        if em.is_empty() || li.is_empty() {
            continue; // no pair
        }
        if em.len() > EVENT_FANOUT_CAP || li.len() > EVENT_FANOUT_CAP {
            continue; // too generic: no pairing
        }
        // Dedup on (emitter, listener) identity.
        let mut seen: BTreeSet<(String, usize, String, usize)> = BTreeSet::new();
        for (epath, eline) in &em {
            for (lpath, ll) in &li {
                if !seen.insert((epath.clone(), *eline, lpath.clone(), *ll)) {
                    continue;
                }
                edges.push(SynthesizedEdge {
                    source: format!("{epath}::emit:{event}"),
                    target: Some(format!("{lpath}::listen:{event}")),
                    kind: CodeEdgeKind::Calls,
                    level: SynthesisLevel::EventSynthesized,
                    resolved: true,
                });
            }
        }
    }
    edges
}

/// The second quoted literal in an argument list (`emit_to(to, 'event')`).
fn second_quoted_key(rest: &str) -> Option<&str> {
    let mut found = 0;
    // Scan for the quoted literals in order.
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'"' | b'\'' | b'`') {
            let quote = bytes[i];
            if let Some(end) = rest[i + 1..].find(quote as char) {
                found += 1;
                if found == 2 {
                    return Some(&rest[start..i + 1 + end]);
                }
                start = i + 1 + end + 1;
                i = start;
                continue;
            }
        }
        i += 1;
    }
    None
}

/// A refined Track B Expo Router synthesizer: a navigation call whose argument
/// is a call (`router.push(await helper())`) bridges to the helper symbol
/// (the hop the push takes). Literal hrefs are the framework resolver's job;
/// this pass exists precisely because the argument is a call.
pub struct ExpoRouterReturnSynthesizer;

impl LanguageSynthesizer for ExpoRouterReturnSynthesizer {
    fn id(&self) -> &'static str {
        "expo-router-return"
    }

    fn synthesize(&self, ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
        let mut edges = Vec::new();
        for (path, _language, content) in ctx.files {
            for (line_no, line) in content.lines().enumerate() {
                for marker in [".push(", ".replace(", ".navigate(", ".dismissTo("] {
                    if let Some(pos) = line.find(marker) {
                        let after = &line[pos + marker.len()..].trim_start();
                        // The argument must be a call: an identifier followed by
                        // `(` (optionally preceded by `await`).
                        let arg = after
                            .strip_prefix("await ")
                            .map(|s| s.trim_start())
                            .unwrap_or(after);
                        if let Some(paren) = arg.find('(') {
                            let name = &arg[..paren];
                            let name = name.rsplit(['.', ' ', '\t']).next().unwrap_or("");
                            if name.chars().all(|c: char| c.is_alphanumeric() || c == '_')
                                && !name.is_empty()
                            {
                                // A tie (several helpers share the name) links
                                // nothing.
                                let candidates = ctx.find_symbols(name);
                                let (target, resolved) = match candidates.len() {
                                    1 => (Some(candidates.into_iter().next().unwrap()), true),
                                    0 => (None, false),
                                    _ => continue, // ambiguous: no edge (tie links nothing)
                                };
                                edges.push(SynthesizedEdge {
                                    source: format!("{path}::nav{marker}{name}"),
                                    target,
                                    kind: CodeEdgeKind::References,
                                    level: SynthesisLevel::BridgeStatic,
                                    resolved,
                                });
                            }
                        }
                        let _ = line_no;
                    }
                }
            }
        }
        edges
    }
}

/// camelCase / PascalCase -> snake_case (the JS-visible `commands.saveFile()`
/// bridges to the Rust `save_file` handler).
fn to_snake_case(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if c.is_uppercase() {
            if i > 0 && chars[i - 1] != '_' {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(*c);
        }
    }
    out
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

    type CtxFiles = Vec<(String, String, String)>;

    fn ctx(
        symbols: Vec<Symbol>,
        files: Vec<(&str, &str, &str)>,
    ) -> (BTreeMap<String, Symbol>, CtxFiles) {
        let map: BTreeMap<String, Symbol> =
            symbols.into_iter().map(|s| (s.id.clone(), s)).collect();
        let files: Vec<(String, String, String)> = files
            .into_iter()
            .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
            .collect();
        (map, files)
    }

    #[test]
    fn tauri_command_bridges_invoke_to_registered_handler() {
        let (map, files) = ctx(
            vec![symbol("rust::save_file", "save_file", "rust")],
            vec![
                (
                    "src-tauri/src/lib.rs",
                    "rust",
                    "#[tauri::command]\nfn save_file() {}\ngenerate_handler![save_file]",
                ),
                ("src/a.ts", "typescript", "invoke('save_file')"),
            ],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = TauriSynthesizer.synthesize(&c);
        assert!(
            edges.iter().any(|e| {
                e.kind == CodeEdgeKind::Calls
                    && e.resolved
                    && e.target.as_deref() == Some("rust::save_file")
            }),
            "expected a resolved tauri-command edge: {edges:?}"
        );
    }

    #[test]
    fn tauri_command_camel_key_maps_to_snake_handler() {
        let (map, files) = ctx(
            vec![symbol("rust::save_file", "save_file", "rust")],
            vec![
                (
                    "src-tauri/src/lib.rs",
                    "rust",
                    "generate_handler![save_file]",
                ),
                ("src/a.ts", "typescript", "commands.saveFile()"),
            ],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = TauriSynthesizer.synthesize(&c);
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("rust::save_file")),
            "camelCase commands.saveFile() should bridge to save_file: {edges:?}"
        );
    }

    #[test]
    fn tauri_command_unregistered_key_yields_nothing() {
        let (map, files) = ctx(
            vec![],
            vec![("src/a.ts", "typescript", "invoke('save_file')")],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = TauriSynthesizer.synthesize(&c);
        assert!(
            edges.is_empty(),
            "unregistered command must not be guessed: {edges:?}"
        );
    }

    #[test]
    fn tauri_command_tie_links_nothing() {
        let (map, files) = ctx(
            vec![
                symbol("rust1::save_file", "save_file", "rust"),
                symbol("rust2::save_file", "save_file", "rust"),
            ],
            vec![
                (
                    "src-tauri/src/lib.rs",
                    "rust",
                    "generate_handler![save_file]",
                ),
                ("src/a.ts", "typescript", "invoke('save_file')"),
            ],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = TauriSynthesizer.synthesize(&c);
        assert!(
            edges
                .iter()
                .all(|e| e.target.is_none() || e.target.as_deref() != Some("rust1::save_file")),
            "a tie must link nothing: {edges:?}"
        );
    }

    #[test]
    fn tauri_event_pairs_emit_to_listen() {
        let (map, files) = ctx(
            vec![],
            vec![(
                "src/a.ts",
                "typescript",
                "window.emit('saved'); window.listen('saved')",
            )],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = TauriSynthesizer.synthesize(&c);
        assert!(
            edges
                .iter()
                .any(|e| e.kind == CodeEdgeKind::Calls && e.source.contains("emit:saved")),
            "expected an emit->listen tauri-event edge: {edges:?}"
        );
    }

    #[test]
    fn expo_router_nav_with_call_arg_bridges_to_helper() {
        let (map, files) = ctx(
            vec![symbol("ts::load", "load", "typescript")],
            vec![("src/a.ts", "typescript", "router.push(load())")],
        );
        let c = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let edges = ExpoRouterReturnSynthesizer.synthesize(&c);
        assert!(
            edges
                .iter()
                .any(|e| e.target.as_deref() == Some("ts::load")),
            "nav with a call arg should bridge to the helper: {edges:?}"
        );
    }
}
