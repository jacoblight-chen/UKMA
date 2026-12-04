# UKMA self-hosted deployment runbook

> **Scope (ADR-088).** These are **self-hosted deployment artefacts**. The
> operator runs them on their own infrastructure. **No hosted-SaaS operating
> claim is made** — no managed service is operated on the operator's behalf.
> Everything below is the operator's responsibility.

This runbook covers the three shipped artefacts:

| Artefact | Purpose |
| --- | --- |
| `Dockerfile` | A reproducible, multi-stage build of the release `ukma-server` binary (builder: `rust:1.99.1-slim`; runtime: `debian:bookworm-slim`). |
| `docker-compose.yml` | The server, plus the optional **Profile C** backends (PostgreSQL 16.4, Qdrant 1.20.0, Neo4j 5.26.0) behind a `profile-c` opt-in. |
| This runbook | Authentication, TLS, multi-tenant defaults, health checks, and rollback. |

The server's startup contract (health probe + API-key login + namespace
surface) is verified three ways: the in-process `hosting_smoke` test (no
Docker), the `Dockerfile` build + `docker compose` health (G-110, CI), and the
runbook quick-start below.

## Quick start

```bash
# 1. Build the image.
docker build -t ukma-server:local .

# 2. Set a known root key (the server bootstraps its identity from it).
export UKMA_ROOT_API_KEY=ukma_sk_<choose-a-long-random-key>

# 3. Start the server (base profile A, in-memory).
docker compose up -d ukma-server

# 4. Wait for it to be healthy.
until curl -fsS http://127.0.0.1:8080/api/v1/health >/dev/null; do sleep 2; done

# 5. Log in with the root key (an API-key login).
curl -fsS -X POST http://127.0.0.1:8080/api/v1/system/capabilities \
  -H "Authorization: Bearer $UKMA_ROOT_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{"api_version":"1.2.3","operation":"system.capabilities","context":{"request_id":"r1","trace_id":"t1","scope":{"tenant_id":"default","project_id":"default","repo_id":null,"workspace_id":null,"agent_id":null,"session_id":null},"principal_id":"p","scopes":["system:read"],"deadline_at":null,"consistency":"eventual","required_generation":null,"snapshot_id":null,"idempotency_key":null,"expected_etag":null,"delegation_token":null},"input":{}}'
```

`system.capabilities` reports the served surface (per-domain operation counts,
including the `namespace` domain — write / move / remove). A wrong key is
refused at admission with a `401` before it reaches the gateway.

## Authentication

- **Bootstrap.** On first start the server's identity directory bootstraps a
  single root identity from `UKMA_ROOT_API_KEY` (tenant `UKMA_TENANT_ID`,
  default `default`). The root key carries `scopes: ["*"]`.
- **Presenting a key.** A client authenticates with
  `Authorization: Bearer <key>`. The server digests the key, resolves the
  identity, and applies the principal to the request. A **bad key is refused
  with a `401` at admission** — it never reaches an operation.
- **Rotation.** Change `UKMA_ROOT_API_KEY` and re-deploy
  (`docker compose up -d --force-recreate ukma-server`); the identity directory
  re-bootstraps from the new key. The previous key is no longer valid.

## TLS

TLS termination is optional and off by default (a deployment behind a
terminating proxy does not need it). When you want the server to terminate TLS
itself:

```bash
# Build with the `tls` feature, then serve with a cert/key pair.
docker build --build-arg FEATURE_FLAGS=tls -t ukma-server:tls .   # see ADR note
ukma-server serve --addr 0.0.0.0:8443 \
  --tls-cert /path/to/cert.pem \
  --tls-key /path/to/key.pem
```

A self-signed default is *worse* than no TLS, so the artefact does not bake in
one: either the operator supplies a cert, or a terminating proxy in front does.

## Multi-tenant defaults

- `UKMA_TENANT_ID` (default `default`) and `UKMA_PROJECT_ID` (default
  `default`) name the default scope. Requests may override the scope via the
  `X-UKMA-Tenant` / `X-UKMA-Project` headers, gated by the principal's
  scopes. The root key (`scopes: ["*"]`) can act in any tenant it names.

## Health checks

- **The probe.** `GET /api/v1/health` returns `200` with the spec version and
  the registry health. This is the single source of truth for "is the server
  up".
- **Docker.** The `Dockerfile` carries a `HEALTHCHECK` that hits
  `http://127.0.0.1:8080/api/v1/health` every 10 s (3 s timeout, 10 s start
  period). `docker compose up` waits on it before reporting the container
  healthy — the same check the G-110 gate performs.

## Profile C (optional durable backends)

Profile C is PostgreSQL + Qdrant + Neo4j (three servers). It is **opt-in**:
the base `ukma-server` runs profile A (in-memory) alone; the three backends
start only with the `profile-c` compose profile.

```bash
# Start the server and the three backends together.
docker compose --profile profile-c up -d

# Point the server at them (the defaults in docker-compose.yml already do).
export UKMA_PROFILE=postgres
export UKMA_PG_URL=postgres://ukma:<pass>@ukma-postgres:5432/ukma
export UKMA_QDRANT_URL=http://ukma-qdrant:6333
export UKMA_NEO4J_URL=bolt://ukma-neo4j:7687
```

The versions are pinned to `tools/profile-c/versions.json`
(PostgreSQL 16.4, Qdrant 1.20.0, Neo4j 5.26.0), so a CI or local run is
reproducible.

## Rollback

Rollback is by **image tag** — no data loss, no schema migration:

```bash
# 1. Re-tag or pull the previous good image.
docker pull <registry>/ukma-server:<previous-tag>

# 2. Force-recreate the server with the previous image.
docker compose up -d --force-recreate ukma-server
```

Because the durable state (profile B on-disk file, or the profile-C databases)
lives in named volumes / external storage, re-deploying an older server image
does not discard it. A failed deploy is recoverable: recreate the previous
image tag and the server serves the existing state.

## Honest boundary

- **Self-hosted only.** No managed service is operated. The operator owns the
  host, the keys, the TLS, and the durable storage.
- **No hosted-SaaS claim.** This artefact does not promise uptime, scaling, or
  support — those are the operator's.
- **The claim level** for a given deployment is derived from its evidence
  (ADR-074): a self-hosted profile-A deployment is `implementation_compliant`;
  `production_ready` additionally requires the profile-C parity evidence and a
  signed SBOM.
