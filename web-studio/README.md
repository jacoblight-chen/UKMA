# UKMA Studio

A browser surface over the UKMA gateway: browse memory, edit it under the
revision you read, compare revisions, and review extraction proposals.

It is plain ES modules with no build step and no framework. The server embeds
these files (`apps/ukma-server/src/studio.rs`) and serves them at `/studio`, so
there is no second deployment and no second origin to configure.

## Why it is built this way

- **One protocol.** The studio builds the same request envelope as the CLI, MCP
  and every other client (`src/api.js`). It has no private endpoint.
- **One place that writes markup.** `src/render.js` is the only module that
  produces HTML, and every value it interpolates goes through `escapeHtml`
  (`src/escape.js`). A memory summary is user-controlled text; it must never be
  able to introduce an element. The page also carries a
  `Content-Security-Policy` that forbids inline script, so an escaping mistake
  still cannot execute.
- **Editing is optimistic-concurrency, not last-write-wins.** The studio keeps
  the etag it read and sends it as `expected_etag`. A mismatch becomes a visible
  conflict with two explicit choices — reload, or keep your text re-based on the
  new revision. The draft is never discarded silently (`src/state.js`).
- **Permissions are shown, not assumed.** `src/permissions.js` reduces the
  scope list to what the principal can actually do, so an operator never sees a
  button that would fail. The gateway remains the authority; hiding a control is
  honesty, not access control.

## Running it

```sh
# Serve the API (and the studio) with a durable profile:
UKMA_PROFILE=sqlite UKMA_DB_PATH=./ukma.db cargo run -p ukma-server -- serve

# Then open http://127.0.0.1:8080/studio
```

The page reads its identity from `window.UKMA_STUDIO` when the server injects it,
or from query parameters (`?tenant=…&project=…&scopes=memory:read,memory:write`).

## Tests

```sh
npm test          # node --test "test/*.test.js"
```

The suite covers the six UI acceptance criteria:

| Criterion | Where |
|---|---|
| MC-UI-01 browse a page of records | `test/studio.test.js` |
| MC-UI-02 edit is guarded by the etag | `test/state.test.js` |
| MC-UI-03 a diff shows what changed | `test/diff.test.js` |
| MC-UI-04 a review decision is explicit | `test/review.test.js` |
| MC-UI-05 capabilities follow the scopes | `test/permissions.test.js` |
| MC-UI-06 no XSS | `test/escape.test.js`, `test/studio.test.js` |
