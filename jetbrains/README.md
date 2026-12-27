# UKMA JetBrains Plugin

**Status: complete and locally built (`ukma-jetbrains-0.2.0.zip` produced,
`smoke.sh` OK); CI-gated (ADR-099).** This is a Kotlin/Gradle project that
mirrors CodeGraph's JetBrains integration so UKMA exposes the same IDE
surface. The sources form a coherent, buildable plugin (project service that
spawns the embedded `ukma --mcp` gateway, startup activity, tool window with
per-tool result rendering, action, and a thin REST client are all present and
registered in `plugin.xml`). `build-plugin.ps1` / `build-plugin.sh` produce
the distributable `.zip` (SDK-gated), and `DISTRIBUTING.md` + `marketplace/`
stage the self-distribution and Marketplace materials. See the "Build
record" under _Building_ for the executed local build result.

The build runs in CI (`jetbrains-ci.yml`, gate G-111) **only when the
IntelliJ Platform SDK is available on the runner** (the SDK download is
gated by `UKMA_JETBRAINS_SDK`). Without the SDK the CI job reports
`sdk: skipped` and makes **no parity claim**; the distributable `.zip`
claim holds **only while a green runner exists**. Produce the
distributable `.zip` on a machine with the SDK (see "Building" below).

## What this plugin provides

- A Gradle project layout for the IntelliJ Platform Gradle Plugin
  (`build.gradle.kts`, `settings.gradle.kts`, `gradle.properties`).
- `plugin.xml` (the plugin descriptor: id, name, version, the `projectService`,
  the `postStartupActivity`, the `toolWindow`, the `notificationGroup`, and the
  action).
- A project-scoped service (`UkmaPluginService`) that spawns
  `ukma --mcp --index-cwd <project root> --watch` (Tier 2 auto-index, with
  auto-follow: the CLI re-indexes on change and hot-swaps the live session)
  once per project — the child embeds the gateway on a workspace-derived port
  (`port_for_workspace`), so **no separately-running server process is
  required**; `UKMA_BASE_URL` overrides the target (e.g. a long-lived
  `ukma daemon`).
- A plugin startup activity (`UkmaPlugin`) that starts the service and reports
  the gateway's reachability.
- A **tool window** (`UkmaToolWindowFactory`) that shows gateway reachability,
  the registered `ukma_*` tools grouped by domain, and **per-tool result
  rendering** (a tool selector, a JSON argument editor, a **Run** action, and a
  pretty-printed result pane for each `ukma_*` operation).
- A lightweight **REST client** (`UkmaClient`) that talks to the embedded
  `ukma --mcp` gateway (`GET /api/v1/health`, `POST /api/v1/{domain}/{operation}`;
  the tool list comes from a one-shot `ukma manifest`), so the plugin is a
  _client_ — no business logic lives in the plugin (parity with the CodeGraph
  plugin, which is a thin IDE shell over the CodeGraph server).
- An IDE action (`UkmaToolsAction`) as an alternate entry point (Tools menu).

## Honest boundary

- The client sends requests over HTTP to the embedded `ukma --mcp` gateway
  (or a `UKMA_BASE_URL` target); it does **not** embed any analysis,
  indexing, or model logic.
- The tool surface is wired to the server's `system.capabilities` / `ukma_*`
  tools. The tool window shows reachability and the tool list, and renders
  per-tool results (an argument editor and a result pane for each `ukma_*`
  operation, invoked via the **Run** action).
- The client auto-fills the envelope requirements the gateway enforces:
  a unique `idempotency_key` for the `Idempotency::Required` operations
  (flagged per tool by the manifest), and an `expected_etag` (captured
  from successful responses of this session; user-supplied values pass
  through) for the `expected_etag_required` operations. A stale etag is
  rejected by the server with a 409 Conflict — optimistic concurrency,
  never silent corruption.
- The Gradle/IntelliJ build is gated by the availability of the IntelliJ
  Platform SDK on the CI runner (ADR-099). Without the SDK the CI job
  reports `sdk: skipped` and makes no parity claim; the distributable `.zip`
  claim holds only while a green runner exists. Run the build on a machine
  with the SDK via `build-plugin.ps1` / `build-plugin.sh` (they run
  `gradle buildPlugin`, then `bash smoke.sh` — plugin load / REST client
  loopback / tool window check).
- A **JetBrains Marketplace listing** is a business/brand decision (JetBrains
  account, review, naming, versioning policy), **not** a code gap. The
  code-side materials are staged in `marketplace/` (description page,
  changelog, screenshot capture guide) and documented in `DISTRIBUTING.md`.

## Layout

```
jetbrains/
├── build.gradle.kts
├── settings.gradle.kts
├── gradle.properties
├── README.md
├── build-plugin.ps1 / build-plugin.sh  # SDK-gated build -> .zip -> smoke
├── DISTRIBUTING.md                    # self-distribution + Marketplace guide
├── marketplace/
│   ├── README.md                      # Marketplace description page
│   ├── CHANGELOG.md                   # per-release notes (required)
│   └── screenshots/README.md          # screenshot capture guide (placeholders)
└── src/main/
    ├── kotlin/com/ukma/plugin/
    │   ├── UkmaPlugin.kt                # startup activity (postStartupActivity)
    │   ├── UkmaPluginService.kt         # project service (spawns `ukma --mcp`)
    │   ├── UkmaToolWindowFactory.kt     # tool window (per-tool result rendering)
    │   ├── action/UkmaToolsAction.kt    # IDE action entry point (Tools menu)
    │   └── client/UkmaClient.kt         # thin REST client over the embedded gateway
    └── resources/META-INF/plugin.xml   # plugin descriptor (id, since-build 241)
```

## Building (on a machine with the IntelliJ SDK)

```
export UKMA_JETBRAINS_SDK=1     # PowerShell: $env:UKMA_JETBRAINS_SDK=1
bash build-plugin.sh           # reports the pinned platform, runs `gradle
                              # buildPlugin` -> .zip, then `bash smoke.sh`
gradle runPlugin               # runs a sandbox IDE with the plugin
```

`build-plugin.sh` / `build-plugin.ps1` report the pinned IntelliJ Platform
version (`build.gradle.kts`: `2024.1` IC), then build the `.zip` and run
`smoke.sh` (plugin load / REST client loopback / tool window check). They
require the IntelliJ Platform SDK and the Gradle toolchain; in CI they run
only on a runner with the SDK (gate `UKMA_JETBRAINS_SDK`, ADR-099) —
otherwise the job reports `sdk: skipped` with no parity claim. See
`DISTRIBUTING.md` for publishing the `.zip` (GitHub Releases) and the
Marketplace materials.

### Build record (local, 2026-12-11)

The build was **executed on this machine** (not just scaffolded) with the
provisioned toolchain — JDK 17.0.21.1, Gradle 8.10.2, `ideaIC-2024.1`
SDK — and succeeded:

- `gradle buildPlugin` → **BUILD SUCCESSFUL**; produced
  `build/distributions/ukma-jetbrains-0.2.0.zip` (**1.64 MB**).
- `smoke.sh` → **OK**: the descriptor (`META-INF/plugin.xml`) and all
  plugin classes (`UkmaPlugin`, `UkmaPluginService`,
  `UkmaToolWindowFactory`, `UkmaClient`, `UkmaToolsAction`) are present in
  the packaged `lib/instrumented-ukma-jetbrains-0.2.0.jar`, with
  dependencies (`kotlin-stdlib`, `json`) alongside.
- The REST-client loopback check in `smoke.sh` is **optional** (skipped when
  `UKMA_SERVER_URL` is unset) — this run reported _build parity only_.
- Tool-window **rendering** is verified by `gradle runPlugin` in an
  interactive sandbox, which is **not** part of the non-interactive smoke;
  the smoke confirms only that the factory class is packaged.

This is a green local run; the ADR-099 CI boundary (the `.zip` claim holds
only while a green _CI_ runner exists) is unchanged.
