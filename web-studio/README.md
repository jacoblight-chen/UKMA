# UKMA Studio

A browser surface over the UKMA gateway: browse memory, edit it under the
revision you read, compare revisions, and review extraction proposals — plus
the domain consoles (S12-A): ingested **documents**, registered **skills**,
the **job** index, the `ukma://` **namespace** console (ls / tree / grep),
the **identity** console (accounts, users and the directory mutations:
create account / user, freeze, issue / revoke key), the **ACL** console
(groups, memberships and grants), and the **workbench**: request **logs**
(ADR-103), **monitoring** (storage + metrics), resource **watches**
(ADR-084) and **context compilation** (MAPI-45: wiki / knowledge_graph /
daily_report).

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
# Serverless: the MCP process embeds the whole server — API + studio.
# The port is derived from the workspace path (FNV-1a); it is printed
# on the stderr line:  ukma: http=127.0.0.1:<port> (… operations, workspace …)
ukma --mcp --index-cwd .

# Then open http://127.0.0.1:<port>/studio
```

No separately-running `ukma-server` is required: the studio's API calls go
to the same origin that serves the page. A long-lived standalone server
remains a valid alternative for a durable profile:

```sh
UKMA_PROFILE=sqlite UKMA_DB_PATH=./ukma.db cargo run -p ukma-server -- serve
# Then open http://127.0.0.1:8080/studio
```

The page reads its identity from `GET /studio/config.json` (the already-
authenticated identity of the process that serves the page); query parameters
(`?tenant=…&project=…&scopes=memory:read,memory:write`) are the fallback for a
hand-opened page, and `window.UKMA_STUDIO` is a supported injection override
(for tests and embeds).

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
| MC-UI-05 capabilities follow the scopes | `test/permissions.test.js`, `test/admin.test.js` |
| MC-UI-06 no XSS | `test/escape.test.js`, `test/studio.test.js`, `test/render-domains.test.js` |

and the S12-A domain consoles (each view is offered only to a scope that can
back it, and the headless boot test asserts the boot's exact request set):

| Console | Operation(s) | Where |
|---|---|---|
| Documents | `document.list_doc_sources`, `document.get_document` | `test/domains.test.js`, `test/render-domains.test.js` |
| Skills | `memory.skill_list`, `memory.skill_get` | `test/domains.test.js`, `test/render-domains.test.js` |
| Jobs | `system.list_jobs` | `test/domains.test.js`, `test/render-domains.test.js` |
| Namespace | `system.namespace_ls` / `_tree` / `_grep` | `test/domains.test.js`, `test/render-domains.test.js` |
| Identity | `system.account_list` / `_create`, `user_list` / `_create` / `_freeze`, `key_issue` / `_revoke` | `test/admin.test.js`, `test/render-domains.test.js` |
| ACL | `system.group_list` / `_create` / `_delete` / `_members`, `acl_grant` / `_revoke` | `test/workbench.test.js`, `test/render-domains.test.js` |
| Logs | `gateway.logs` | `test/workbench.test.js`, `test/render-domains.test.js` |
| Monitoring | `system.metrics`, `system.storage_status` | `test/workbench.test.js`, `test/render-domains.test.js` |
| Watches | `document.watch` / `_list`, `document.unwatch` | `test/workbench.test.js`, `test/render-domains.test.js` |
| Compile | `memory.compile_context` | `test/workbench.test.js`, `test/render-domains.test.js` |
| Headless boot | the boot's request set | `test/dom.test.js` |

Two honesty rules for the mutation consoles: an issued API key is shown
**once** and then forgotten (it is never persisted), and the ACL grant
table shows only what **this console issued** — the server has no
grant-list operation, so the studio does not pretend to show more.

## Track C: the OpenViking-parity consoles

| Console | Operation(s) | Where |
|---|---|---|
| Connection | `gateway.key_list` / `key_issue` / `key_revoke`, `oauth.client_list` / `client_register` | `test/render-connection.test.js`, `test/state.test.js` |
| Chat (ADR-093) | `memory.chat` — one read-only turn against the scope's memory; a missing model is shown as `MODEL_UNAVAILABLE`, not faked | `test/render-connection.test.js` |
| Experiences | the session detail's **Copy session link** button and the `?session=…` deep link opened at boot | `test/render-connection.test.js` |
| OAuth (ADR-094) | `oauth.authorize` (consent: the console holds the PKCE verifier), `oauth.token` (exchange), `oauth.verify` — codes are 60s single-use, tokens 3600s, state is in-process | `test/render-connection.test.js`, `test/consent.test.js` |

The PKCE half lives in `src/consent.js`: the console generates the verifier
and the S256 challenge (BASE64URL(SHA256(verifier)) — the SHA-256 there is a
dependency-free implementation pinned to the NIST test vectors, so the
challenge is correct even on a page without `crypto.subtle`). The same
one-time-display rule applies: an issued client secret or access token is
rendered once and forgotten.
