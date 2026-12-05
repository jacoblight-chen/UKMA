# Benchmark corpus licensing — M9-S16-T8 / S11-S07

**Decision date: 2026-12-05.** This file is the license evidence referenced by
the CI switch (the repo variable `UKMA_CORPUS_LICENSE_FILE` points here). It
records, per corpus, whether the published data is licensed for use, the pin,
and the unblock conditions. The corpora are never vendored or committed
(ADR-087 / INV-14); they are fetched only by the license-gated, SHA-256-pinned
`scripts/fetch_benchmark_corpus.py` into a git-ignored local cache.

## Context

- **UKMA license:** Apache-2.0 (permissive; commercial use allowed with the
  attribution notice).
- **M9-S16-T8 / S11-S07:** run the published LoCoMo / LongMemEval corpora in CI.
  Deferred since Phase 9 on the licensing decision. The infrastructure is
  complete (the harness, the CI gate, the `corpus: sample` CI path, and the
  license-gated, SHA-256-pinned fetch script). The decision below unblocks the
  **LongMemEval** arm; **LoCoMo remains deferred**.

## LongMemEval — GRANT RECORDED (unblocked)

- **License:** MIT (permissive; commercial use allowed with the attribution
  notice). Verified two ways:
  - the official repository `xiaowu0162/LongMemEval` is MIT-licensed
    (GitHub API `license.spdx_id = MIT`, retrieved 2026-12-05);
  - the Hugging Face dataset `xiaowu0162/longmemeval-cleaned` carries the tag
    `license:mit` (HF API, retrieved 2026-12-05).
- **Attribution (required by MIT):** keep the dataset attribution
  `xiaowu0162/longmemeval-cleaned` / `xiaowu0162/LongMemEval` and the MIT
  license notice with any use of the data.
- **CI pin (the file CI fetches):** `longmemeval_oracle.json`
  - URL: `https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/resolve/main/longmemeval_oracle.json`
  - SHA-256: `821a2034d219ab45846873dd14c14f12cfe7776e73527a483f9dac095d38620c`
  - size: 14.68 MB; 500 instances (the oracle split — CI-viable).
- **Why the oracle, not S/M:** the dataset also publishes
  `longmemeval_s_cleaned.json` (264.5 MB, 500 instances, larger haystacks) and
  `longmemeval_m_cleaned.json` (2610 MB). Both are published under the same MIT
  license but are not viable for per-PR CI; CI pins the oracle. The S/M files
  remain available for a one-off full-corpus run.
- **Verification (2026-12-05):** the harness
  (`ukma-memory-eval`, v0.1.0, retrieval-only caliber, judge arm not enabled)
  ran the full 500-instance oracle corpus end-to-end after the adapter fix that
  accepts a plain integer as the gold answer (32 of 500 records; numeric
  questions). Result: `hit_rate 0.49, mrr 0.367333, mean_answer_f1 0.082324`.
  These are retrieval-level numbers, not an end-to-end estimate (ADR-087).

## LoCoMo — DEFERRED (no grant)

- **License:** CC BY-NC 4.0 (per the `LICENSE.txt` in the
  `snap-research/locomo` repository). The **NC (non-commercial)** restriction is
  incompatible with UKMA's Apache-2.0 use, so **no grant is recorded** and the
  full LoCoMo corpus is **not** fetched or run in CI.
- **Unblock conditions (all required):**
  1. An explicit license grant from the rights holder that permits the intended
     use (or confirmation of a license-free substitute corpus in equivalent
     format);
  2. Fill `CORPUS_MANIFEST["locomo"]` (URL + SHA-256) in
     `scripts/fetch_benchmark_corpus.py`;
  3. Verify the LoCoMo adapter against the published `locomo10.json` — the
     adapter reads `answer: String`; if the published data carries a non-string
     answer, apply the same normalization as the T8 LongMemEval fix.
- **Until then:** the committed sample fixture (`benchmark/locomo/sample.json`,
  3 hand-written samples) runs in CI labeled `corpus: sample`.

## State of the switch

- **LongMemEval:** full corpus in CI (the manifest is filled; the fetch is
  license-gated and SHA-256-pinned). A fetch refusal degrades to `corpus:
  sample` with the refusal recorded — it is never silent.
- **LoCoMo:** sample in CI (the manifest entry stays `None`; the fetch is a
  named refusal that the CI driver degrades to `corpus: sample`).
- **No workflow change is required for either switch**; the switch is
  variable-driven (`UKMA_CORPUS_LICENSE_FILE`).
