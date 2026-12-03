#!/usr/bin/env bash
# Prove the memory-evaluation reports are reproducible (M9-S16, gate G-MC11).
#
# Two properties, both cheap and both easy to lose:
#   - the harness runs at all;
#   - the same dataset produces the same report twice, because the report carries
#     no timestamp or wall-clock value.
set -euo pipefail

cd "$(dirname "$0")/.."
out="${1:-target/memory-eval}"
mkdir -p "$out"

run_case() {
  local format="$1"
  local input="$2"
  local first="$out/${format}-run-a.json"
  local second="$out/${format}-run-b.json"

  cargo run -q -p ukma-memory-eval -- --format "$format" --input "$input" --output "$first"
  cargo run -q -p ukma-memory-eval -- --format "$format" --input "$input" --output "$second"

  if ! diff -u "$first" "$second" > /dev/null; then
    echo "$format: the report is not reproducible" >&2
    diff -u "$first" "$second" >&2 || true
    return 1
  fi

  "${PYTHON:-$(command -v python3 || command -v python)}" - "$first" <<'PY'
import json, sys
report = json.load(open(sys.argv[1]))
assert report["disclosure"]["reader"] == "none (retrieval-only)", report["disclosure"]
assert report["aggregate"]["samples"] > 0, report["aggregate"]
print(
    "%s: %d samples, hit_rate %s, mrr %s, reproducible"
    % (
        report["dataset"]["format"],
        report["aggregate"]["samples"],
        report["aggregate"]["hit_rate"],
        report["aggregate"]["mrr"],
    )
)
PY
}

run_case locomo benchmark/locomo/sample.json
run_case longmemeval benchmark/longmemeval/sample.json
echo "memory evaluation: OK"
