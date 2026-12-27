# FC-C1 folding-MLP training pipeline

Trains the 20K-parameter importance MLP (22-dim input, `[128, 128]` hidden
layers, sigmoid output) that fills the `model_score` slot of
`context_engine::folding::decide`.

## Run

```powershell
python tools/mlp-train/train_folding_mlp.py            # deterministic, seed 20261227
python tools/mlp-train/train_folding_mlp.py --out DIR --seed N
```

Requires `torch`, `onnx`, `onnxruntime` in the active Python. Output goes to
`target/mlp-train/` (gitignored): `folding_mlp.onnx` +
`folding_mlp_state.json` (architecture, sha256, label rules, metrics,
honesty list).

## What the weights are — and are not

- **Label source**: `benchmark/synthetic/synthetic-locomo.json` explicit
  `evidence` indices (the conversation entries a QA item depends on) plus a
  *declared weak proxy* on `synthetic-longmemeval.json` (answer-string
  containment + question content-token overlap). Both rules are documented
  in the state JSON.
- **The training domain is synthetic.** The metrics in the state JSON certify
  the *pipeline*, not retrieval value. The held-out AUC near 1.0 is a
  label-leakage artefact (the label rule is reconstructible from
  `query_cosine`) and must never be quoted as model quality.
- Per the completion plan, the acceptance gate is a **product-domain**
  comparison (real session traffic), which this environment cannot run.
- Features the corpora cannot supply (tool calls, reference counts,
  timestamps, gaps) are **declared constants**, never invented values.

## Wiring status (named deviation)

No Rust-side ONNX consumer exists yet. `context_engine::scorer::BaselineScorer`
is the linear heuristic slot; `BaselineScorer::new(weights, bias)` accepts
explicit linear weights, not an MLP graph. Consuming `folding_mlp.onnx`
requires an ORT-gated scorer in `context-engine` (or the composition layer)
plus a provisioning path — a follow-up, tracked in
`docs/Fractal_Memory_Completion_Plan.md` (§5 FC-C1).