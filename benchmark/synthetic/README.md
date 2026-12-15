# Synthetic evaluation corpora

Deterministic, **synthetic** QA corpora for `ukma-memory-eval`. The committed
`benchmark/<corpus>/sample.json` fixtures carry three samples each — enough to
exercise the harness, too few for the aggregate to mean anything. These
corpora grow the *shape* of the same adapter formats (40 samples each by
default) without touching license-gated upstream data.

> **Labelling rule:** a number measured on these corpora is a *synthetic
> corpus* number. It never claims a published-benchmark (LoCoMo /
> LongMemEval) result. The eval report's `dataset.digest` pins the exact
> bytes; `generate.mjs` is seeded, so the same invocation reproduces them.

## Generating

```sh
node generate.mjs --format locomo --samples 40 --out synthetic-locomo.json
node generate.mjs --format longmemeval --samples 40 --out synthetic-longmemeval.json
```

Requires Node (no Python dependency). Default seed `20261215`; re-running with
the same arguments produces byte-identical output (verified by SHA-256).

## Evaluating

```sh
ukma-memory-eval --format locomo --input synthetic-locomo.json --top-k 5 --output report.json
# judge arm (real LLM):
#   UKMA_LLM_BASE_URL / UKMA_LLM_API_KEY / UKMA_LLM_MODEL / UKMA_LLM_TIMEOUT_SECS
ukma-memory-eval --format locomo --input synthetic-locomo.json --top-k 5 --judge --output report.json
# vector channel (model2vec static; refuses by name when no model is provisioned):
ukma-memory-eval --format locomo --input synthetic-locomo.json --top-k 5 --embedding static [--embedding-dir DIR] --output report.json
# exercise the vector channel end-to-end with the repository's toy fixture model
# (4 dimensions) — proves the channel executes; NOT a semantic-quality claim:
ukma-memory-eval --format locomo --input synthetic-locomo.json --top-k 5 \
  --embedding static --embedding-dir ../../crates/embedding-engine/tests/fixtures/static_bpe \
  --output report.json
```

A report's `config.embedding` block is present only when the vector channel
actually ran, so a lexical-only report can never be mistaken for a vector
run. The lexical tokenizer applies a conservative stemmer
(`memory-domain::search::tokenize`), so morphological variants
("migrate"/"migrated"/"migrating", "car"/"cars") match; the stemmer's known
gaps ("move"≠"moved", "city"≠"cities") are pinned by tests. Re-running these
40-sample corpora through the stemmed tokenizer is unchanged
(hit_rate 1.0, MRR 1.0, mean answer_f1 0.3277 both formats) — the stemmer's
value is on real corpora with morphological variation, not on these
token-consistent fixtures. The vector channel refuses by name (exit 1, no
report written) when the model is missing; it was verified fail-closed with
no model provisioned, so no semantic-retrieval number is claimed here.

## Design notes (lessons recorded the hard way)

- The harness's default `MemoryService::new()` runs **lexical-only**
  retrieval (`embedder: None`, `vector: None`). An early corpus revision
  replied `The answer is X.` in the haystack; the evidence turn then shared
  no content tokens with the question, and "hits" came only from accidental
  stopword overlap (`the`, `is`). Four of ten question families scored 0/4 —
  an artifact of the template, not of the retriever. The current `reply`
  templates carry the answer *and* the question's content words, so retrieval
  tests the fact rather than stopword luck.- An early corpus revision also stored the **question verbatim** as a
  haystack turn. The lexical retriever ranked that near-duplicate at rank 1
  and the evidence turn at rank 2, capping MRR at 0.5 by construction. In
  real deployment (and in the published LongMemEval shape) the question is
  asked at recall time, never stored. The haystack now holds only the
  fact-bearing user statement; MRR went 0.5 → 1.0 with no harness change.
- `answer_f1` stays ≈ 0.33 **by design**: it is token overlap between a
  1–3-token gold answer and a full retrieved summary sentence, so precision
  is structurally ≈ 1/8. `scoring.rs` discloses it as a lower bound on a
  reader's score; a meaningful F1 needs a reader model, which is explicitly
  in `does_not_measure`. The judge arm covers end-to-end answer quality.- The CLI probe path (`ukma call memory.search` over the sqlite profile) does
  **not** reproduce harness behaviour without an index pass; measure through
  `ukma-memory-eval`, not by hand-driving the CLI.
- `ukma call` passes the JSON body through as the wire `input` and validates
  it against the operation's wire schema: `memory.store_episode` takes
  `{"input": {...}}` (the `StoreEpisode` shape) while `memory.search` takes
  `{"query": {...}}` (the `SearchMemory` shape). The CLI also fixes one
  idempotency key per operation, so two different episodes cannot be stored
  through it in one database.