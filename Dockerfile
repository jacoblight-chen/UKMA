# syntax=docker/dockerfile:1
#
# Phase 10 S10 / ADR-088 — self-hosted deployment artefact.
#
# This is a *self-hosted* artefact: the operator runs it on their own
# infrastructure. No hosted-SaaS operating claim is made (ADR-088) — no managed
# service is operated on the operator's behalf.
#
# The build is reproducible: the builder stage compiles the release
# `ukma-server` binary from the workspace; the runtime is a minimal Debian
# image carrying only the binary (no build toolchain). The container's startup
# contract (health probe + API-key login + namespace surface) is the same one
# the local `hosting_smoke` test and the G-110 CI job verify.

# ── Build stage ────────────────────────────────────────────────────────────────
FROM rust:1.99.1-slim AS builder

WORKDIR /src

# Copy the manifest first (layer caching), then the sources.
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
COPY apps/ ./apps/
COPY tools/ ./tools/

# Release build of the server binary only — the container runs the server.
RUN cargo build --release -p ukma-server

# ── Runtime stage ──────────────────────────────────────────────────────────────
FROM debian:bookworm-slim AS runtime

# Minimal runtime deps: ca-certificates (outbound TLS) and curl (the HEALTHCHECK
# hits the server's own health probe). No build toolchain.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /src/target/release/ukma-server /usr/local/bin/ukma-server

# Identity bootstrap: the server bootstraps its root identity from
# UKMA_ROOT_API_KEY (the operator sets a known key; see the runbook,
# "Authentication"). The default tenant is "default"; the operator can pin one.
ENV UKMA_TENANT_ID=default
EXPOSE 8080

# The health probe is the server's own GET /api/v1/health — the same one the
# G-110 gate pokes after `docker compose up`.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s \
    CMD curl -fsS http://127.0.0.1:8080/api/v1/health || exit 1

# Default: serve on all interfaces. The operator can override the command line
# (e.g. a loopback bind, or TLS via the `tls` feature + --tls-cert/--tls-key).
ENTRYPOINT ["ukma-server"]
CMD ["serve", "--addr", "0.0.0.0:8080"]
