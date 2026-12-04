# UKMA Profile C multi-node runbook (one writer, many readers)

> **Scope (ADR-093).** This is a **self-hosted, multi-node Profile C
> deployment**. One node acts as the **writer daemon**; the remaining nodes
> are **read-only reader** nodes. All nodes connect to the **same canonical
> PostgreSQL store** (metadata + outbox), with the vector projection in
> Qdrant and the graph in Neo4j. **No hosted-SaaS operating claim is made** —
> every node, key, and the three backends are the operator's responsibility.

A Profile C deployment is durable by construction: the canonical store is the
single source of truth, and every node is a stateless projection of it. That
is what lets you scale the read side horizontally and restart the writer
without losing data — and what the G-104 end-to-end test
(`crates/ukma-integration/tests/profile_c_bridge.rs`) exercises: node A
commits, A exits, and fresh nodes B and C restore and read A's write.

## Topology

| Node | Role | Writes? | Holds the writer lease? |
| --- | --- | --- | --- |
| `ukma-writer` (daemon) | The only node that mutates the scope | Yes | Yes (exactly one, per aggregate) |
| `ukma-reader-1..n` | Restore + read (search, read-your-writes) | No | No |

Every node runs the same `ukma-server` image and the same Profile C
configuration; the **only** thing that separates a writer from a reader is
whether it acquires the writer lease. There is no special "reader build": a
reader is simply a node that never writes.

```bash
# Common to every node (the three backends, pinned to
# tools/profile-c/versions.json: PostgreSQL 16.4, Qdrant 1.20.0, Neo4j 5.26.0).
export UKMA_PROFILE=postgres
export UKMA_POSTGRES_DSN="host=<postgres> port=5432 user=ukma password=***** dbname=ukma"
export UKMA_QDRANT_URL=http://<qdrant>:6333
export UKMA_NEO4J_URL=http://<neo4j>:7474
export UKMA_NEO4J_PASSWORD=******
# Reader nodes do not set any writer-lease variables; they only restore + read.
```

A node that cannot reach **any** of the three services **fails closed** at
startup with `CAPABILITY_UNAVAILABLE: <service> — <reason>` (naming the first
missing service). It never starts half-wired and never serves a partial,
un-durable view. This is the INV-06 fail-closed contract the capability probe
enforces.

## Fencing: the single-writer lease

Writes are fenced by a **single-writer lease** per aggregate
(`MetadataPort::acquire_writer`, §40.5). The rules:

- **Exactly one** live writer token per `(scope, aggregate)`. A second,
  different token for the same aggregate **is rejected** — this is what makes
  split-brain (two daemons writing the same aggregate) impossible, not merely
  unlikely.
- The writer daemon acquires the lease before it mutates, and **renews it on
  a heartbeat**. If the daemon dies without renewing, the lease is no longer
  "live"; a replacement daemon can then acquire it. There is no orphaned write:
  a stale writer's writes are fenced out because its token is no longer the
  live one.
- Reader nodes **never** call `acquire_writer`. They restore and read only.

```
writer:  acquire_writer(scope, "episodes", token=W1)   -> Ok
writer:  put_cas(...) ... (writes fenced by W1)
writer dies (no renewal)
new-writer: acquire_writer(scope, "episodes", token=W2) -> Ok (W1 is no longer live)
reader:  acquire_writer(...)  -> never called
```

## etag CAS: no lost updates

Durable metadata writes go through a **compare-and-swap**
(`MetadataPort::put_cas`):

- `expected_revision = Some(n)` requires the current revision to be exactly
  `n`; otherwise the write is refused with `ETAG_MISMATCH` (including when the
  key does not exist). This is the etag/CAS guard against a writer that
  overwrote a value it has not read at the current revision.
- `expected_revision = None` is a "no precondition" write: it creates the key
  at revision 1 or bumps an existing key by one.

Because every mutation is a CAS against a revision the writer read, a concurrent
or stale write cannot silently clobber a newer value — it fails and the writer
re-reads and retries. Combined with the fencing lease, a scope has at most one
writer and no lost update.

## Outbox replay: no lost or duplicated events

The **durable outbox** (ADR-066) is the scope's append-only event log, owned by
the same canonical store. On restart, a node **replays the outbox**:

- **No loss.** Events are durable in the outbox before they are considered
  committed; a crash after a commit cannot drop the event.
- **No duplication.** Re-apply is idempotent (keyed by the event identity), so
  replaying an already-applied event is a no-op.
- **Readers never write the outbox.** A reader node only reads the canonical
  state; it does not append to the outbox, so it cannot corrupt the log or
  double-apply.

This is what makes "restart the writer, keep the readers running" safe: the
writer resumes by replaying its outbox (idempotently), and the readers keep
serving reads from the same canonical store throughout.

## Operating the deployment

**Start the writers and readers** (the backends first, then the nodes):

```bash
# 1. Bring up the three pinned backends (docker-compose profile-c, or managed).
# 2. Start the reader nodes (they restore + read immediately).
docker compose up -d ukma-reader-1 ukma-reader-2
# 3. Start the writer daemon last (it acquires the lease, then serves writes).
docker compose up -d ukma-writer
```

**Restart the writer (no data loss, readers keep serving):**

```bash
# Stop the writer; its lease stops being renewed (fencing).
docker compose stop ukma-writer
# Readers keep serving reads from the canonical store the whole time.
# Bring up a replacement; it replays the outbox, re-acquires the lease, resumes.
docker compose up -d ukma-writer
```

**Scale the read side horizontally:** add more reader nodes
(`ukma-reader-3`, …). Each is a stateless projection of the canonical store —
adding a reader neither writes nor takes the lease, so it is always safe.

**Fail-closed behaviour to expect:** if any backend is unreachable, a node
refuses to start (`CAPABILITY_UNAVAILABLE: <service>`). A node that is already
serving and loses a backend does not silently fall back to a partial,
in-durable view — it reports the capability gap. Never treat a degraded node as
healthy; restore the backend and restart the node.

## Invariants (what must never be true)

1. **Never two live writers** for the same `(scope, aggregate)` — fencing
   rejects a second live token.
2. **Never a write without a CAS precondition** — `put_cas` with `Some(n)`;
   a mismatch is `ETAG_MISMATCH`, never a silent overwrite.
3. **Never a reader that writes** — reader nodes do not acquire the lease and
   do not append to the outbox.
4. **Never a half-wired node** — a node that cannot reach all three backends
   fails closed at startup (INV-06).

## Honest boundary

- **Self-hosted only.** The operator owns the nodes, the keys, and the three
  backends. No managed service is operated.
- **No uptime/scaling/support claim.** Horizontal read scaling and writer
  restart are possible by construction; availability is the operator's.
- **The claim level** for a Profile C deployment is `production_ready` only
  with the profile-C parity evidence (G-112) and a signed SBOM (ADR-074);
  otherwise it is `implementation_compliant`.
