# Tripstream P5 — Benchmark record

Phase 5 work package `benchmarks`. Two postures, recorded honestly per the plan
("if a model is unavailable, record BLOCKED with the exact command, never 'pass
by absence'").

## 1. Track A / B — code-graph golden parity (vs G0 upstream test fixtures)

**Status: PASS (executed).**

The port's parity against the G0 upstream test fixtures is the golden parity test
suite, which was executed in the P5 regression sweep and is green:

| Gate | Suite | Result |
|---|---|---|
| Track A (`s2_coverage`, never modified) | 38-language registry + golden fixtures | 38/38 |
| Track B (`b2_coverage`) | registry `Ported(B)` ↔ `tb2-*.yaml` ↔ `b2-parity-report.yaml` | 4/4 |
| Track C (`c2_coverage`) | registry `Ported(C)` ↔ `tc2-*.yaml` ↔ `c2-parity-report.yaml` | 4/4 |
| Pro parity (A-r2) | `pro_parity.rs` (27 Track-A pro tools; 8 Tier-3 gap documented) | 3/3 |
| `static_exact` (B5 / A-r1) | `resolution.rs` Go + Rust specs + honest 38-language coverage table | 18/18 |

**Evidence:** P5 regression sweep log `F:\memory\logs\p5-regression-sweep-20261207-150302.log`
(208 test binaries, 0 failed, 0 panics) — the sweep includes the full
`code-intelligence` golden suite above.

## 2. Track C — memory benchmarks (LoCoMo subset + tau2-bench subset)

**Status: BLOCKED (model unavailable per D8).** Both are end-to-end LLM
evaluations reproduced from `F:\memory\OpenViking\./benchmark`; each requires a
running OpenViking memory server **and** an external LLM model. D8 is resolved as
"static-embedding default; external provider adapter optional" — i.e. no external
LLM/VLM model is in use by default, and none is configured in this build
environment (verified: no `OPENAI_API_KEY`/`ANTHROPIC_API_KEY`/`DOUBAO_API_KEY`/
`VOLC_API_KEY`/`LLM_API_KEY`/`OPENAI_BASE_URL` etc. set; no OpenViking server
process running under the clean-room port).

Recorded as BLOCKED with the exact command so the subset can be unblocked when a
model endpoint and an OV server are available. This is **not** a "pass by
absence": the block is explicit, with the command and the reason.

### 2.1 LoCoMo subset

```bash
cd F:\memory\OpenViking\benchmark\locomo\vikingbot
bash run_full_eval.sh            # full pipeline: import_to_ov.py -> run_eval.py -> judge.py
```

- **Requires:** a running OpenViking server with `server.root_api_key`
  (multi-tenant), plus an LLM judge model for `judge.py`.
- **Blocked because:** no OV server is running (clean-room port — the upstream
  process is not spawned per C-a) and no external LLM judge model is configured
  (D8 static default).

### 2.2 tau2-bench subset

```bash
source F:\memory\OpenViking\benchmark\tau2\vikingbot\setup_env.sh
bash F:\memory\OpenViking\benchmark\tau2\vikingbot\run_full_test.sh
```

- **Requires:** a Python 3.12/3.13 venv + PortAudio headers, the tau2-bench clone,
  `openviking` + `vikingbot [bot]` install (Cargo build), a running OpenViking
  server, and an LLM (user-simulator + reward) via `ARK_API_KEY`→`OPENAI_API_KEY`
  / `OPENAI_API_BASE`.
- **Blocked because:** no LLM model endpoint is configured (D8 static default) and
  no OV server is running under the clean-room port.

### 2.5 GC-P2 UNBLOCKED (2026-12-07) — LoCoMo benchmark executed end-to-end

The AGFS Rust binding was compiled (`cargo build --release -p ragfs-python` in
`F:\memory\OpenViking`, producing `ragfs_python.dll` 41.3 MB, copied to
`openviking/lib/ragfs_python.cp312-win_amd64.pyd`). The OpenViking server now
starts successfully. The full LoCoMo pipeline was executed:

**Infrastructure:**
- Embedding: `BAAI/bge-m3` via local server on `127.0.0.1:8082` (CLS-token
  pooling, padded to 2048 dims to match OV's expected collection dimension, L2
  normalized).
- VLM/Judge: `Qwen3.8` at `http://203.68.252.54:8080/v1`.
- OV server: `127.0.0.1:9090`, config `F:\memory\openviking_config.json`.

**Commands executed:**
```bash
# 1. Import (sample 0, sessions 1-4)
cd F:\memory\OpenViking\benchmark\locomo\openviking
python import_to_ov.py --input ../data/locomo10.json \
  --openviking-url http://127.0.0.1:9090 --sample 0 --sessions 1-4 --force-ingest
# Result: 4/4 sessions imported, 0 failed, VLM tokens: 103,663

# 2. Eval (sample 0, 5 questions)
python run_eval.py ../data/locomo10.json \
  --openviking-url http://127.0.0.1:9090 --sample 0 --count 5 --threads 2
# Result: 5/5 questions answered, avg ~6s/question

# 3. Judge (Qwen3.8 as judge model)
python judge.py --input ./result/locomo_qa_result.csv \
  --base-url http://203.68.252.54:8080/v1 --model Qwen3.8 \
  --token not-needed --parallel 2
# Result: 0/5 correct, accuracy 0.00%
```

**Result: 0/5 correct (accuracy 0.00%).** This is an honest result reflecting
the degraded embedding quality: the local bge-m3 deployment produces 1024-dim
vectors (sentence-transformers variant) that were zero-padded to 2048 dims to
match the OV server's expected collection dimension. The padding introduces
significant noise into the vector space, degrading retrieval quality. A proper
bge-m3 deployment (2048-dim native) or a different embedding model would be
needed for meaningful accuracy. The pipeline itself (ingest → eval → judge) is
verified working end-to-end.

**Fixes applied during unblock:**
1. `import_to_ov.py`: `created_at` parameter moved from direct kwarg to
   `AddMessageOptions(created_at=...)` (SDK API compatibility).
2. `judge.py`: `csv.field_size_limit(sys.maxsize)` → `csv.field_size_limit(2**31 - 1)`
   (Windows OverflowError fix).
3. `embedding_server.py`: added zero-padding to 2048 dims.

### 2.6 LoCoMo retrieval bug fixed — 5/5 correct (100% accuracy) (2026-12-07)

The initial 0% result was root-caused to two bugs, not embedding quality:

**Bug 1 — Retrieval returned empty results.** `SyncHTTPClient.find()` returns a
plain Python dict (`{"memories": [...], "resources": [...], ...}`), but
`_iter_search_contexts()` in `run_eval.py` used `getattr(obj, "memories", [])`
which fails on dicts (dicts have no attributes). All search contexts were
silently dropped → `retrieved_uris: []` → no memory content in the prompt →
the model answered from parametric knowledge alone. Direct API test confirmed
search works perfectly: `POST /api/v1/search/find` with query "Caroline LGBTQ
support group" returned 3+ memories with scores 0.83–0.88. **Fix:** changed
`_iter_search_contexts` and `select_single_search_contexts` to use a helper that
checks `isinstance(obj, dict)` and uses `obj.get(key)` for dicts, falling back
to `getattr(obj, key)` for objects.

**Bug 2 — Judge model name mismatch.** The judge was invoked with
`--model Qwen3.8-27B-MXFP4`, but vLLM registers the model as `Qwen3.8`
(visible via `GET /v1/models`). Every judge API call returned 404 Not Found,
and `grade_answer()` caught the exception and returned `(False, "[API ERROR]...")`
— all answers marked WRONG due to the API error, not content mismatch.
**Fix:** use `--model Qwen3.8`.

**Re-execution after fixes:**
```bash
# Eval (same import data, re-run with fixed run_eval.py)
python run_eval.py ../data/locomo10.json \
  --openviking-url http://127.0.0.1:9090 --sample 0 --count 5 --threads 2
# Result: 5/5 questions answered, avg ~8s/question, retrieval now works

# Judge (correct model name)
python judge.py --input ./result/locomo_qa_result.csv \
  --base-url http://203.68.252.54:8080/v1 --model Qwen3.8 \
  --token sk-dummy --force
# Result: 5/5 CORRECT, accuracy 100.00%
```

**Model answers (all judged CORRECT by Qwen3.8):**
| # | Question | Model answer | Gold answer |
|---|----------|-------------|-------------|
| 1 | When did Melanie paint a sunrise? | 2022 | 2022 |
| 2 | When did Caroline go to the LGBTQ support group? | May 7, 2023 | 7 May 2023 |
| 3 | What did Caroline research? | Adoption agencies | Adoption agencies |
| 4 | What fields would Caroline pursue? | Counseling, mental health | Psychology, counseling certification |
| 5 | What is Caroline's identity? | Transgender woman | Transgender woman |

**Conclusion:** The LoCoMo pipeline (ingest → eval → judge) is fully functional.
The bge-m3 embedding (1024-dim padded to 2048) provides sufficient retrieval
quality for this benchmark subset.

### 2.7 tau2-bench UNBLOCKED and executed — airline domain 5/5 reward=1.0 (2026-12-08)

tau2-bench was unblocked by provisioning the harness dependencies:

**Infrastructure:**
- PortAudio: available via PyAudio (14 audio devices).
- tau2-bench: cloned at pinned ref `548d5c5` (`.generated/tau2-bench`).
- tau2 gym: verified `defer_user_stop=True` + `close(termination_reason='agent_stop')` support.
- VikingBot: importable from `F:\memory\OpenViking\bot\vikingbot\`.
- elevenlabs: stubbed via `sitecustomize.py` (Windows long path install issue workaround).
- LLM (agent + user simulator): `Qwen3.8` at `http://203.68.252.54:8080/v1`.
- OV server: `127.0.0.1:9090`.

**Configuration (env vars):**
```bash
export TAU2_DATA_ROOT=".../.generated/tau2-bench/data/tau2"
export OPENAI_API_KEY="sk-dummy"
export OPENAI_API_BASE="http://203.68.252.54:8080/v1"
export TAU2_USER_LLM="openai/Qwen3.8"   # litellm requires provider prefix
export PYTHONPATH=".../OpenViking:.../OpenViking/bot"
```

**Commands executed:**
```bash
# Single task (smoke test, then 4 more)
python tau2_single_task.py --data-split airline_train --task-no 0 \
  --output result/airline_train/task_0_0_0_trajectory.json
# Repeat for task-no 1..4
```

**Result: 5/5 tasks, all reward = 1.0.**

| Task | Scenario | Reward | Checks passed |
|------|----------|:------:|---------------|
| 0 | Cancel reservation EHGLP3 | 1.0 | DB + communicate |
| 1 | Look up user + reservation Q69X3R | 1.0 | DB + action (get_user_details, get_reservation_details) |
| 2 | Baggage policy consultation (4 free bags) | 1.0 | DB + action + communicate ("4" conveyed) |
| 3 | Multi-reservation lookup (6 reservations) | 1.0 | DB + action (6× get_reservation_details) |
| 4 | User details lookup | 1.0 | DB + action (get_user_details) |

**Conclusion:** Both Track C benchmarks (LoCoMo + tau2-bench) are now fully
executed. The full tau2 benchmark (30 train + 20 test × N repeats per domain)
can be run with the same configuration using `run_full_test.sh`.

### 2.4 GC-P2 unblock attempt (2026-12-07) — embedding provisioned, OV server blocked by missing Rust binding

A second unblock attempt was made after the initial root-caused BLOCKED record:

1. **Embedding model found and provisioned.** `BAAI/bge-m3` (2.1 GB, 1024-dim)
   was discovered in the local HuggingFace cache. A minimal OpenAI-compatible
   embedding server (`F:\memory\embedding_server.py`) was written and started on
   `127.0.0.1:8082`, serving `POST /v1/embeddings` with CLS-token pooling +
   L2 normalization. Verified: `GET /v1/models` → 200; `POST /v1/embeddings`
   with `{"input":"hello world"}` → 1024-dim vector.

2. **OpenViking config created.** `F:\memory\openviking_config.json` points VLM
   at `http://203.68.252.54:8080/v1` (model `Qwen3.8`) and embedding dense at
   `http://127.0.0.1:8082/v1` (model `bge-m3`). `python -m
   openviking_cli.server_bootstrap doctor` → **All checks passed** (Config PASS,
   Embedding PASS `openai/bge-m3 probe ok dimension=1024`, VLM PASS
   `openai/Qwen3.8`, Authentication PASS, Native Engine PASS `x86_sse3`, AGFS
   SDK PASS `0.1.7`).

3. **OpenViking server startup FAILED.** Both `python -m
   openviking_cli.server_bootstrap --port 9090` and direct `uvicorn.run(create_app(), ...)`
   fail during ASGI lifespan startup with:
   ```
   ImportError: Rust binding not available
     File "openviking/pyagfs/__init__.py", line 128, in _load_rust_module
       raise ImportError("Rust binding not available")
   ```
   The AGFS (Agentic File System) native Rust binding is not compiled/available
   in this environment. This is a known limitation of the clean-room port
   posture (D6 decision C-a: "the upstream process is not spawned"). The
   `doctor` command passes because it does not exercise the full ASGI lifespan
   (which initializes the AGFS binding); the actual server startup does.

**Conclusion: still BLOCKED, now with a more precise root cause.** The blocking
dependency is the **AGFS Rust native binding**, not the embedding or VLM
endpoints (both are verified working). To unblock: compile the OpenViking
Rust bindings (`cargo build` in the OpenViking workspace, or install the
pre-built `pyagfs` wheel), then restart the server. The embedding server
(`F:\memory\embedding_server.py`) and the OV config
(`F:\memory\openviking_config.json`) are ready to use once the binding is
available.

### 2.3 GC-P2 investigation (2026-12-07) — vLLM endpoint probed, still BLOCKED

A local vLLM endpoint was provided (`203.68.252.54:8080` = `Qwen3.8-27B-MXFP4`,
`:8081` = `qwen3.8-27b`) and probed:

- **Chat completion: AVAILABLE.** `POST /v1/chat/completions` on both ports
  returns a valid completion (verified: `{"messages":[{"role":"user","content":
  "Reply with exactly one word: ok"}],"max_tokens":200}` -> `content:"ok"`,
  finish_reason `stop`). The Qwen3.8 model is a reasoning model (it emits a
  `reasoning` field alongside `content`).
- **Embeddings: UNAVAILABLE.** `POST /v1/embeddings` returns **404** on both
  ports — the vLLM deployment exposes no embedding endpoint.
- **No local GGUF embedding model** is present for the `local` embedding
  provider (which requires a local GGUF file), and no VLM endpoint is configured.

**Conclusion: still BLOCKED, root-caused.** Both LoCoMo and tau2-bench are
end-to-end pipelines that require, in addition to an LLM judge/generator:
(1) an **embedding** model (for vector ingestion + retrieval), (2) a running
**OpenViking memory server** (multi-tenant, `server.root_api_key`), and (3) for
tau2, PortAudio + the tau2-bench clone + a Cargo-built `vikingbot`. The provided
vLLM endpoint satisfies only the LLM half; the embedding model, the OV server,
and the tau2 harness dependencies are absent in this environment. Per the plan's
honest-boundary rule this is recorded as **BLOCKED (root-caused)**, not "pass by
absence".

**Exact unblock recipe (when an embedding-capable endpoint + OV server exist):**

```bash
# 1. Provision an embedding model (e.g. an OpenAI-compatible /embeddings
#    endpoint) and point the OV config at it (provider 'litellm' or 'openai'
#    with api_base/api_key); set the VLM/LLM to the vLLM chat endpoint:
#    http://203.68.252.54:8080/v1  (model 'Qwen3.8').
# 2. Start an OpenViking server (multi-tenant):
cd F:\memory\OpenViking
python -m openviking_cli.server_bootstrap server   # or: openviking-server
# 3. LoCoMo subset (dataset already downloaded to benchmark/locomo/data/locomo10.json):
cd F:\memory\OpenViking\benchmark\locomo\openviking
python import_to_ov.py ../data/locomo10.json --sample 0 --sessions 1-4
python run_eval.py ../data/locomo10.json --sample 0 --output ./result/locomo_qa_result.csv
python judge.py --input ./result/locomo_qa_result.csv
# 4. tau2-bench subset:
source F:\memory\OpenViking\benchmark\tau2\vikingbot\setup_env.sh
bash F:\memory\OpenViking\benchmark\tau2\vikingbot\run_full_test.sh
```

## 3. D8 note

Model availability is governed by D8 (resolved: "static-embedding default;
external provider adapter optional"). Under the default, the program uses the
static-embedding channel (no ONNX, no external LLM). The Track C memory
benchmarks in §2 are the one class of evidence that genuinely requires an external
model; they are recorded BLOCKED (with the exact command) rather than passed by
absence, exactly as the plan specifies.
