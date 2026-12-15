//! JetBrains plugin surface pins (ADR-099).
//!
//! The plugin is a thin IDE shell: no analysis, no indexing, no model logic —
//! every contract it shares with the gateway comes from the registry itself
//! (`ukma manifest` for the tool list, `POST /api/v1/{domain}/{operation}` for
//! calls). This machine has no IntelliJ SDK, so the Kotlin cannot be compiled
//! here; what *can* be pinned is the plugin's share of the contract, read
//! straight from its sources against the registry — a descriptor pointing at a
//! moved class, a client route that drifted from the registry shape, or a
//! default scope the registry no longer declares is caught here.

use std::path::Path;

use ukma_contracts::generated::OPERATIONS;

const PLUGIN_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../jetbrains");

fn read(relative: &str) -> String {
    std::fs::read_to_string(Path::new(PLUGIN_ROOT).join(relative))
        .unwrap_or_else(|e| panic!("read jetbrains/{relative}: {e}"))
}

fn plugin_xml() -> String {
    read("src/main/resources/META-INF/plugin.xml")
}

fn client_kt() -> String {
    read("src/main/kotlin/com/ukma/plugin/client/UkmaClient.kt")
}

// ---------------------------------------------------------------------------
// Descriptor ↔ sources
// ---------------------------------------------------------------------------

#[test]
fn the_descriptor_only_references_classes_that_exist() {
    let xml = plugin_xml();
    // Every implementation class the descriptor names must exist as a Kotlin
    // source under the declared package root.
    let mut referenced = 0;
    for attribute in [
        "serviceImplementation",
        "implementation",
        "factoryClass",
        "class",
    ] {
        let mut rest = xml.as_str();
        while let Some(position) = rest.find(&format!("{attribute}=\"")) {
            // Skip past `{attribute}="` to the value.
            rest = &rest[position + attribute.len() + 2..];
            let end = rest.find('"').expect("a closed attribute value");
            let class = &rest[..end];
            // `com.ukma.plugin.action.UkmaToolsAction` →
            // `src/main/kotlin/com/ukma/plugin/action/UkmaToolsAction.kt`
            let relative = format!("src/main/kotlin/{}.kt", class.replace('.', "/"));
            assert!(
                Path::new(PLUGIN_ROOT).join(&relative).exists(),
                "the descriptor names `{class}` but {relative} does not exist"
            );
            referenced += 1;
        }
    }
    assert!(
        referenced >= 4,
        "the descriptor pins at least the four entry classes"
    );
}

#[test]
fn the_plugin_version_matches_the_gradle_archive_version() {
    // gradle.properties names the buildPlugin archive and is patched into
    // plugin.xml by patchPluginXml — the two must stay equal.
    let properties = read("gradle.properties");
    let gradle_version = properties
        .lines()
        .find_map(|line| line.strip_prefix("version="))
        .expect("gradle.properties names a version")
        .trim()
        .to_string();
    let xml = plugin_xml();
    let descriptor_version = xml
        .lines()
        .find_map(|line| {
            line.trim().strip_prefix('<').and_then(|rest| {
                rest.strip_prefix("version>")
                    .map(|value| value.trim_end_matches("</version>").to_string())
            })
        })
        .expect("plugin.xml declares a version");
    assert_eq!(descriptor_version, gradle_version);
    assert_eq!(descriptor_version, "0.2.0");
}

#[test]
fn the_target_platform_matches_the_gradle_ide_version() {
    // plugin.xml's since-build is the 2024.1 platform (build 241), which is
    // what build.gradle.kts pins via `version.set("2024.1")`.
    let xml = plugin_xml();
    assert!(xml.contains("since-build=\"241\""), "{xml}");
    let gradle = read("build.gradle.kts");
    assert!(
        gradle.contains("version.set(\"2024.1\")"),
        "the IDE version pin moved with the descriptor"
    );
}

// ---------------------------------------------------------------------------
// Client ↔ registry
// ---------------------------------------------------------------------------

#[test]
fn the_client_route_construction_matches_every_registry_route() {
    // The client builds one route shape for all operations:
    //   "/api/v1/" + operation.replace(".", "/")
    let client = client_kt();
    assert!(
        client.contains("\"/api/v1/\" + operation.replace(\".\", \"/\")"),
        "the client still builds the registry route shape"
    );
    assert!(
        client.contains("\"GET\", \"/api/v1/health\""),
        "the health probe is the registry's GET route"
    );

    // Every registry operation's declared route must equal the shape the
    // client constructs — a renamed route on one side breaks the plugin.
    for spec in OPERATIONS {
        let (_, route) = spec
            .server_method
            .split_once(' ')
            .unwrap_or_else(|| panic!("{} has no server_method", spec.operation_id));
        let expected = format!("/api/v1/{}", spec.operation_id.replace('.', "/"));
        assert_eq!(
            route, expected,
            "{}: the registry route drifted from the client's construction",
            spec.operation_id
        );
    }
}

#[test]
fn the_default_scopes_are_registry_members() {
    // The dev-mode envelope grants a fixed scope list; every entry must be a
    // scope the registry actually declares (a typo would silently FORBIDDEN).
    let client = client_kt();
    assert!(
        client.contains("UKMA_SCOPES"),
        "the client reads UKMA_SCOPES"
    );
    // Collect the default list from the `?: "..."` fallback. The Kotlin spans
    // lines, so search the whole source for the fallback after UKMA_SCOPES.
    let after_env = &client[client.find("UKMA_SCOPES").expect("UKMA_SCOPES read")..];
    let start = after_env.find("?: \"").expect("a default scope list") + 4;
    let rest = &after_env[start..];
    let end = rest.find('"').expect("a closed default");
    let defaults: Vec<&str> = rest[..end].split(',').map(str::trim).collect();
    assert!(defaults.len() >= 5, "defaults: {defaults:?}");

    let declared: Vec<&str> = OPERATIONS
        .iter()
        .flat_map(|spec| spec.required_scopes.iter().copied())
        .collect();
    for scope in &defaults {
        assert!(
            declared.contains(scope),
            "the client's default scope `{scope}` is not declared by the registry"
        );
    }
}

#[test]
fn the_client_names_the_registry_operations_it_slow_paths() {
    // The 300 s slow path exists because the reference deployment runs
    // `code.analyze_repository` synchronously; the operation must still exist.
    let client = client_kt();
    assert!(client.contains("code.analyze_repository"));
    assert!(
        OPERATIONS
            .iter()
            .any(|spec| spec.operation_id == "code.analyze_repository"),
        "the slow-path operation left the registry"
    );
}
