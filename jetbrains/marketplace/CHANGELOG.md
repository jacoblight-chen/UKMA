# UKMA JetBrains plugin — changelog

The Marketplace upload UI requires a changelog entry per release. Keep one entry
per version, newest first.

## 0.1.0

- Initial release.
- UKMA tool window: server reachability, the registered `ukma_*` tool list
  grouped by domain, and per-tool result rendering (argument editor + result
  pane, **Run** action).
- Tools-menu action as an alternate entry point.
- Thin REST client over the UKMA server (`/health`, `/tools`, `/call`); no
  analysis, indexing, or model logic in the plugin.
