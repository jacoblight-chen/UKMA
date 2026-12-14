# Memory evaluation benchmark

A rerunnable evaluation of what this build **retrieves**. It is not a claim about
end-to-end question answering: the harness has no reader model, and every report
says so in its `disclosure` block.

## Datasets

| Directory | Shape | Format flag |
|---|---|---|
| `locomo/sample.json` | conversations split into sessions, plus QA pairs whose `evidence` names the turn that answers them | `--format locomo` |
| `longmemeval/sample.json` | a question plus flat `haystack_sessions` | `--format longmemeval` |
| `tau2/sample.json` | a tool-agent task: a `description`, a `user_scenario` conversation, and a gold `answer` (the tool `actions` are read but not carried — the metric scores memory recall, not tool use) | `--format tau2` |

All files are **small, hand-written fixtures** that exercise the harness and the
adapter, not the published benchmarks. The published LoCoMo, LongMemEval, and
tau2-bench datasets are large third-party artefacts and are not vendored here;
point `--input` at a local copy to run against them.

## Running

```bash
cargo run -p ukma-memory-eval -- \
  --format locomo \
  --input benchmark/locomo/sample.json \
  --top-k 5 \
  --output benchmark/report-locomo.json
```

Without `--output` the report goes to stdout, so two runs can be diffed without a
temporary file:

```bash
cargo run -q -p ukma-memory-eval -- --format longmemeval --input benchmark/longmemeval/sample.json > /tmp/a.json
cargo run -q -p ukma-memory-eval -- --format longmemeval --input benchmark/longmemeval/sample.json > /tmp/b.json
diff /tmp/a.json /tmp/b.json && echo reproducible
```

`scripts/run_memory_eval.ps1` does both shapes and refuses to pass if the two runs
differ.

## What the numbers mean

| Field | Meaning |
|---|---|
| `hit@k` (`aggregate.hit_rate`) | fraction of samples where a top-k summary contained every token of the gold answer |
| `mrr` | mean of `1/rank` of the first summary that contained the gold answer |
| `answer_f1` | token-overlap F1 against the best summary — a **lower bound** on a reader's score, never an estimate of it |
| `sources` / `evidence` | the dataset's own evidence indices, carried through but not yet scored against |

## What it does not measure

- end-to-end question answering;
- reader-model quality;
- multi-hop reasoning across sessions;
- latency or cost.

Those need a reader in the loop. A report that inferred them from a retrieval
score would be the kind of claim `claim_level` exists to prevent.
