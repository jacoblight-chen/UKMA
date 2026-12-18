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
daily_report) — and the **knowledge-asset admin console** (Track D): one
section per asset family (memory records, sessions, documents, skills,
working blocks, privacy rules, rules & recall policy, procedures,
consolidation & budget, requirements, namespace entries, jobs, templates,
snapshots, kanban and gateway resources) with two-step ("armed")
destructive confirms, idempotency-keyed writes and etag-guarded edits.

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

## Track D: the knowledge-asset admin console

The admin console is the CRUD surface for the knowledge assets. Each asset
family gets one section following the established four-part pattern
(**list → detail → action forms → the audit line**). A destructive
operation is confirmed in two steps (the **"armed" pattern**: the first
click arms, the second within 30 s commits); every write carries an
**idempotency key**; an etag-gated write sends `expected_etag`, so a
concurrent edit surfaces as a visible conflict (reload, or re-base) — never
a silent overwrite.

**Navigation is anchors, not a router.** The console is a single long
page. `<nav class="asset-nav">` (below the topbar) offers one
`<a href="#asset-<family>">` per family, shown or hidden by scope. A family
the principal cannot use at all is a **"not offered" placeholder** (I-4), and
a loader that needs a scope the principal lacks is **not issued** — the
boot's request set grows only for the scopes the identity actually has (the
headless `test/dom.test.js` contract asserts the exact set). A deep link
(`?asset=<family>&id=…`) reuses the existing `?session=…` mechanism.

**Zero new API.** The console reuses the gateway operations the CLI and MCP
already call — no private endpoint, no new route. A one-time secret (an
issued key, a client secret, a gateway upstream key) is shown **once** and
then forgotten, never persisted.

**One logic module, split by family at the seam (D2).** The pure logic for
every family (validators, `apply` reducers, capability gates,
idempotency-key builders) lives in `src/assets.js`, one section per family
— the precedent being `workbench.js` (five concerns in one file). It is
split into `assets_memory.js` / `assets_documents.js` / `assets_skills.js` /
`assets_system.js` **only** once it passes ~1000 lines; the split never
breaks the API because `app.js` imports only the exported functions.

The per-family console/operation table below **doubles as the MC-UI-05
comparison** (the "Offer gate" column is the design §9 table): a family is
rendered in full only to a scope set that can back it, and the headless
three-profile acceptance (read-only / editor / admin) asserts the nav and
section display set matches these gates.

| Console | Operation(s) | Offer gate | Where |
|---|---|---|---|
| Memory assets | `memory.list` + search; `store_episode`, `propose_fact` (into the review queue), `update_revision` (etag), `validity_set`, `code_link` / `code_unlink`, `forget` (armed) | `memory:write ∧ read` (forms) / `memory:review` (validity) / `memory:forget` (delete) | `test/render-assets.test.js`, `test/dom-assets.test.js` |
| Sessions | `session_append`, `session_commit`, `session_delete` (armed) | `memory:write ∧ read` / `memory:session_manage` (delete) | `test/dom-assets.test.js` |
| Documents | `ingest`, `get_ingest_job`, `reindex`, `set_tags`, `batch_set_tags`, `set_attrs`, `remove_source` (armed) | `document:index` (mutations) / `document:index_admin` (remove) / `document:analyze` (parse) | `test/dom-assets.test.js`, `test/domains.test.js` |
| Skills | `skill.create` (direct store); `skill_validate`, `skill_audit`, `skill_find`; `skill_register` (procedure pipeline). **No update/remove** — the API's single-mutation-entry strategy rejects them (shown honestly, not as a dead button) | `skill:write` (create) / `memory:read` (validate/audit/find) / `memory:procedure_write` (register) | `test/dom-assets.test.js`, `test/domains.test.js` |
| Working blocks | `list_working_blocks`, `evaluate_eviction`, `put_working_block`, `remove_working_block` (armed) | `memory:write ∧ read` | `test/dom-assets.test.js` |
| Privacy rules | `privacy_get`, `privacy_scan`, `privacy_upsert`, `privacy_activate` (no delete — the API has none) | `memory:read` / `memory:write` | `test/dom-assets.test.js` |
| Rules & recall policy | `rule_search`, `rule_compile`, `recall_policy_set` | `memory:read` / `memory:manage` (section) | `test/dom-assets.test.js` |
| Procedures | `register_procedure_candidate`, `review_procedure`, `record_procedure_outcome` | `memory:procedure_write` / `memory:procedure_review` | `test/dom-assets.test.js` |
| Consolidation & budget | `get_consolidation_job`, `consolidate`, `begin_reconsolidation` / `commit_reconsolidation`, `get_budget` | `memory:consolidate` / `memory:write` | `test/dom-assets.test.js` |
| Requirements | `list_requirements`, `extract_requirements`, `review_requirement` | `document:read` / `document:analyze` / `document:review` | `test/dom-assets.test.js` |
| Namespace entries | `namespace_ls` / `_tree` / `_grep`; `write`, `mkdir`, `edit` (etag), `set_attrs`, `move`, `copy`, `remove` (armed) | `namespace:write ∧ read` | `test/dom-assets.test.js`, `test/domains.test.js` |
| Jobs | `list_jobs`; `run_job`, `cancel_job` (armed) | `system:manage ∧ read` | `test/dom-assets.test.js`, `test/domains.test.js` |
| Templates | `template_list`, `template_get`, `template_publish`, `template_delete` (armed) | `system:key_admin` (section) | `test/dom-assets.test.js` |
| Snapshots | `snapshot_versions`, `snapshot_log`, `snapshot_show`, `snapshot_diff` (+ `_diff_paths`), `snapshot_commit`, `snapshot_restore`, `snapshot_ignore_rules` | `system:snapshot` (section) | `test/dom-assets.test.js` |
| Kanban | `board_list`, `card_get`, `board_create`, `card_create`, `card_transition` (no delete — the API has none) | `kanban:read ∧ kanban:write` (whole section; no → "unavailable" placeholder — the implementation deviates from the design, which split read from write) | `test/kanban.test.js`, `test/dom-assets.test.js` |
| Gateway resources | `overview`, `upstream_list` / `_create` / `_update` (idem) / `_test` / `_delete` (armed), `profile_list` / `_upsert` / `_delete` (armed), `key_list` / `_issue` (secret once) / `_revoke` (armed), `data_purge` (danger zone) | `gateway:read` / `gateway:write ∧ read` / `gateway:admin` (purge) | `test/dom-gateway.test.js` |

The **extractions review queue** and **Watches** are folded into their
existing consoles (the review console gains a pending-count badge on the
nav; Watches gains a nav entry) — no new logic, so they are not separate
rows above.

The **test contract** grows with three new files:

| Test file | Covers |
|---|---|
| `test/assets.test.js` | per-family `validateX` (valid / empty / invalid), `applyX` (normal / corrupt page → empty), `canUseX` (scope truth table incl. composite scopes), idempotency-key builders |
| `test/render-assets.test.js` | an asset name containing `<script>` / `onerror=` is escaped (the output carries no raw tag); a missing scope renders "not offered", not a form; the armed button label |
| `test/dom-assets.test.js` | mock client: form submit → the envelope (operation id, idempotency key, `expected_etag` present); an un-armed delete click → zero requests; `ETAG_MISMATCH` → the conflict UI appears |

plus the family-specific `test/kanban.test.js` and `test/dom-gateway.test.js`,
and the updated `test/dom.test.js` (the boot's exact request set — a new
loader is issued only when its scope is held).
