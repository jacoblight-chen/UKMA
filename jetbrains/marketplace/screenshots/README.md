# Screenshots (Marketplace listing)

The JetBrains Marketplace requires at least one screenshot. These are
**placeholders** — capture real ones on a machine with the SDK before the
listing.

## Capture guide

1. Build and run the plugin in a sandbox IDE: `gradle runPlugin`
   (see `build-plugin.sh` / `build-plugin.ps1`).
2. Start a UKMA server so the tool window shows *reachable*.
3. Capture, at least:
   - `01-tool-window.png` — the UKMA tool window with the server-reachable
     status and the `ukma_*` tool list grouped by domain.
   - `02-per-tool-result.png` — a tool selected, JSON arguments entered, and a
     pretty-printed result in the result pane (the per-tool rendering).
   - `03-tools-menu.png` — the Tools-menu action entry point (optional).
4. Keep each image under the Marketplace size limits and use a consistent
   theme (the plugin follows the IDE theme; capture in both light and dark if
   possible).

## Naming

Place the final images in this directory with the names above; they are referenced
by the Marketplace listing. Until real captures exist, this directory holds only
this guide (a placeholder, not a listing asset).
