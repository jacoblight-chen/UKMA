# UKMA for Visual Studio 2022 (the C-class extension)

A thin VS 2022 (17.x) extension that exposes the UKMA code-intelligence and
memory surfaces to C# / C++ developers. It is the **equivalent-surface** port:
it does **not** speak LSP (UKMA has no LSP endpoint), it spawns a long-lived
`ukma --mcp` child and speaks the same line-delimited JSON-RPC 2.0 protocol
the DSH plugin and the VS Code extension use, then renders the gateway's
envelope in an output pane.

## The three commands

| Command | Runs (named existing op) | Input (best-effort) |
|---|---|---|
| `UKMA: Explore` | `code.get_read_context` | the active document path + the word under the caret |
| `UKMA: Memory Search` | `memory.search` | the word under the caret (a fixed `ukma` query when empty) |
| `UKMA: Status` | `system.capabilities` | none |

No new operation is added: each command is one `tools/call` against an existing
registry operation. The tool name is derived as `ukma_` + the operation id with
dots replaced by underscores + `_v1` (e.g. `code.get_read_context` →
`ukma_code_get_read_context_v1`), the same mapping every other surface uses.

## Why a long-lived child

The code index is built **inside** the `ukma --mcp` child (by
`code.analyze_repository`) and persists across commands. A per-command spawn
would rebuild the index every time. The extension holds one child per project
directory, lazily started on first use.

## Honest boundary (what this machine could and could not verify)

- **Verified here (the Rust side):** the parity pin
  (`crates/code-intelligence/src/vs2022_surface.rs`) and its tests, the
  `rustfmt` / `cargo test` / `cargo clippy` gates, and `contract-check`
  (23047 / 0 — no registry/schema/fixture change).
- **Not verified here (the C# packaging):** this machine has no `dotnet`, no
  MSBuild from a VS 2022 install, and VS 2022 is not installed, so the
  `MSBuild → .vsix` packaging and the `F5` run-time behaviour could not be
  exercised. **The final `F5` verification is yours.** See Build below.
- The C# is written to be conservative (C# 7.3, `net472`) so it compiles under
  both the .NET SDK and a VS 2022 MSBuild.

## Prerequisites

- **Visual Studio 2022 Community/Pro** (17.6+) with the
  **Visual Studio extension development** workload.
- **UKMA installed** once (so `ukma` is on PATH or at
  `%USERPROFILE%\.local\UKMA\bin\ukma.exe`):
  ```powershell
  irm https://raw.githubusercontent.com/jacoblight-chen/UKMA/main/scripts/install.ps1 | iex
  ```
- A .NET SDK (any, for `dotnet build`) **or** MSBuild from a VS 2022 install.

## Build the .vsix

```powershell
# Option A: the .NET SDK
cd e:\memory\UKMA\vs2022-extension\UkmaVs2022
dotnet build -c Release
# Option B: MSBuild from a VS 2022 install
& "C:\Program Files\Microsoft Visual Studio\2022\Community\MSBuild\Current\Bin\MSBuild.exe" `
  "e:\memory\UKMA\vs2022-extension\UkmaVs2022\UkmaVs2022.csproj" /p:Configuration=Release
```

Output: `bin\Release\net472\UkmaVs2022.vsix`.

## Install + F5 verify (yours)

1. Double-click `UkmaVs2022.vsix` (or run `VSIXInstaller.exe UkmaVs2022.vsix`)
   in a running VS 2022.
2. Open a C#/C++ project; the extension auto-loads with the solution.
3. Run `UKMA: Status` — the output pane prints the capabilities envelope.
4. Put the caret on a symbol; run `UKMA: Explore` — the read-context envelope
   appears (or the gateway's own guidance line if the index is not yet built;
   run it once more to see the index build in the child).

## Design difference (not a gap)

The upstream `codegraph-ai/vs-extension` speaks **LSP** to `codegraph-server`;
UKMA exposes **MCP over stdio** (and HTTP/CLI/DSH/VS Code/JetBrains). This
extension mirrors the MCP transport. The upstream "Future" items (Copilot
`ICopilotChatParticipant`/`ICopilotTool`, the four tool windows) are **out of
scope** for this equivalent-surface port — they are preview-API / feature
surface, not a parity gap.
