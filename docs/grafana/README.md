# UKMA usage dashboard (Grafana example)

An importable Grafana dashboard that visualises UKMA **LLM usage** — token
spend, call volume, and latency — for a single UKMA instance.

## Source of truth

The authoritative usage record is the append-only JSONL audit written by
`ukma_composition::usage::UsageRecorder` (see
[`crates/ukma-composition/src/usage.rs`](../../crates/ukma-composition/src/usage.rs)).
Each line is one model call:

```json
{"ts_ms":1712345678901,"operation":"extraction","provider":"openai","model":"gpt-4o-mini","prompt_tokens":120,"completion_tokens":340,"total_tokens":460,"latency_ms":250}
```

The audit is active when a log path resolves (`UKMA_USAGE_LOG`, or the default
`~/.ukma/usage.jsonl`) and `UKMA_USAGE_AUDIT` is not set to `0`/`off`/
`false`/`no`. The record structurally carries **no credential**.

## From JSONL to Prometheus

Grafana queries a Prometheus data source, so the JSONL audit is bridged to
Prometheus by a thin, out-of-band exporter (not part of the operation
registry). The exporter tails the JSONL file and exposes exactly these
families — the dashboard is written against them:

| Metric | Type | Labels | Meaning |
| --- | --- | --- | --- |
| `ukma_llm_calls_total` | counter | `operation`, `provider`, `model` | model calls made |
| `ukma_llm_tokens_total` | counter | `operation`, `provider`, `model`, `kind` | tokens, where `kind` is `prompt` / `completion` / `total` |
| `ukma_llm_latency_seconds` | histogram | `operation`, `provider`, `model` | wall time per call |

A minimal exporter is a tail loop that, for each new JSONL line, increments
`ukma_llm_calls_total` and `ukma_llm_tokens_total{kind=...}` and observes
`ukma_llm_latency_seconds`. Point it at the same file the recorder writes.

## Importing

1. In Grafana, **Dashboards → New → Import**.
2. Paste the contents of [`usage-dashboard.json`](./usage-dashboard.json)
   (or upload the file).
3. On the import screen, select the Prometheus data source that scrapes the
   exporter.
4. Import. All panels key off the three families above, so no per-panel
   query edits are needed once the data source is chosen.

## Panels

- **Tokens / min (by kind)** — stacked prompt vs completion vs total.
- **Top models by tokens** — bar, `topk(10, ...)`.
- **Calls / 5m (by operation)** — stacked column.
- **p95 latency** — `histogram_quantile(0.95, ...)`.
- **Tokens by provider & model** — table with `sum by (provider, model)`.

## Tuning

- All queries use `$__range` and `rate(... [5m])`, so they adapt to the
  selected time range.
- To focus on one operation, add `and operation="extraction"` to any query.
- If a label is absent on a record (e.g. `model`), the exporter should emit
  it as `unknown` so the panel grouping stays stable.
