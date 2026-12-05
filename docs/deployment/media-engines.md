# UKMA media engines: OCR / transcription / VLM description (S11-S06)

> **Scope (ADR-095).** UKMA ships **no media engine in the default build**.
> OCR, transcription and VLM description are **optional, operator-supplied**
> capabilities. A deployment that has not configured an engine **fails
> closed**: asking for `document.describe_media` (or an ingest with
> `media_capability`) returns `CAPABILITY_UNAVAILABLE` — never an empty
> document, never a guessed result.

The default engine policy is wired in the server build
(`ukma-mcp::handlers::Services::with_media_from_env`, called from
`default_gateway`): at startup the deployment reads its environment and
installs whichever providers are **fully and validly configured**. Nothing
configured, nothing partially configured, and no engine binary present all
mean **no capability** — the policy degrades to `None` rather than guessing.

| Capability | What it does | Media types accepted |
| --- | --- | --- |
| `ocr` | Image / scanned-PDF text extraction | `image/png`, `image/jpeg`, `image/webp`, `image/tiff`, `application/pdf` |
| `transcription` | Speech-to-text | `audio/wav`, `audio/x-wav`, `audio/mpeg`, `audio/mp4` |
| `description` | Image / video description (VLM) | `image/png`, `image/jpeg`, `image/webp`, `video/mp4`, `video/webm` |

The derived text always becomes a `text/markdown` block with provenance
(provider, model, cost units), is indexed, and is searchable. Media payloads
are capped at **64 MiB** (`SOURCE_TOO_LARGE` above), and the operator's
cost ceiling is enforced server-side (`RESOURCE_LIMIT` above the ceiling).

## 1. OCR with tesseract (the `ocr-tesseract` feature)

Install the tesseract binary (any of these):

```bash
# Debian / Ubuntu
sudo apt-get install tesseract-ocr

# macOS (Homebrew)
brew install tesseract

# Windows (Chocolatey)
choco install tesseract

# From source: https://github.com/tesseract-ocr/tesseract
```

Configure the deployment:

```bash
# Default binary name is `tesseract`; set this only when the binary lives
# somewhere else (or under a different name).
export UKMA_TESSERACT_BIN=/usr/local/bin/tesseract
```

Build the server with the feature:

```bash
# The `media` feature enables both optional engines at once.
cargo build --release -p ukma-server --features media
# Or, just OCR:
cargo build --release -p ukma-server --features ocr-tesseract
```

**Capability detection is a real probe, not a guess.** At startup the binary
is probed with `tesseract --version`; a missing binary means **no capability**
(`TesseractOcr::from_env` returns `None`). When the probe succeeds, the
capability report is `ocr:tesseract-<version>` (the version the operator can
see is the version that actually ran); if the probe cannot run, the report
degrades to the bare `ocr:tesseract` rather than inventing a version. A
provider whose binary cannot run an extraction reports `CAPABILITY_UNAVAILABLE`
instead of an empty result. A media type outside the `ocr` allow-list is
`UNSUPPORTED_MEDIA_TYPE`; a payload over 64 MiB is refused
(`SOURCE_TOO_LARGE`) **before** the binary is ever launched.

## 2. Transcription / description via an HTTP media service (the `http-media` feature)

Any service that answers the wire contract below can be configured; UKMA
does not depend on a specific vendor:

- `POST {UKMA_MEDIA_BASE_URL}/v1/media/describe`
- `Authorization: Bearer {UKMA_MEDIA_API_KEY}`
- JSON request: `capability`, `media_type`, `language_hint`,
  `max_cost_units`, `model`, `data_base64` (standard base64 of the media
  bytes).
- JSON response: `text` (non-empty, markdown), `provider`, `model`,
  `cost_units`, `truncated`.

```bash
export UKMA_MEDIA_BASE_URL=https://media.example.internal
export UKMA_MEDIA_API_KEY=***        # operator's service credential
export UKMA_MEDIA_MODEL=transcribe-1

cargo build --release -p ukma-server --features media
# Or, just the HTTP port:
cargo build --release -p ukma-server --features http-media
```

A **partial** configuration (any one of the three variables missing) is `None`,
not a guess. An HTTP error or a 404 from the service is
`CAPABILITY_UNAVAILABLE`; a `cost_units` value above the request's
`max_cost_units` is `RESOURCE_LIMIT`; an empty `text` is
`SOURCE_PARSE_FAILED`.

## 3. Combining engines: the composite policy

When more than one provider is configured (e.g. tesseract **and** an HTTP
service), they are composed into a `CompositeMediaProvider`: each capability
routes to the first provider that offers it, in configuration order. A
capability offered by no configured provider is `CAPABILITY_UNAVAILABLE` —
the composite never falls back to a provider that does not offer the
capability, and never returns empty text.

## 4. Verifying the wiring (the G-106 gate)

```bash
# The gate suite (capability detection, the capability report, the default
# engine policy, the honest partial->full transition, and the five test
# classes):
cargo test -p ukma-integration --test media_engine

# The http-media e2e arm (a loopback media service serves transcription and
# description end to end, and a 404 fails closed through the pipeline):
cargo test -p ukma-integration --test media_engine --features http-media

# The tesseract capability-detection arm (version probing is asserted here;
# the positive version test runs in CI, where the binary is installed):
cargo test -p document-intelligence --features ocr-tesseract
```

The operator-facing question "which engine is available, at which version?"
is answered by the provider's capability report (e.g.
`ocr:tesseract-5.3.4`, `ocr:scripted-1.0`, or the bare capability name when
no version can be probed) — see the `media_engine` gate for the end-to-end
assertions.
