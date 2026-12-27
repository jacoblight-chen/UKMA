# -*- coding: utf-8 -*-
"""FC-C1 training pipeline for the folding-importance MLP.

Trains the 20K-parameter MLP (22-dim input, [128, 128] hidden layers,
sigmoid output) that fills the `model_score` slot of
`context_engine::folding::decide` when a deployment provisions a trained
model (see `crates/context-engine/src/scorer.rs`).

Label source (the only real one in this environment)
----------------------------------------------------
`benchmark/synthetic/synthetic-locomo.json` carries explicit `evidence`
indices: the conversation entries a QA item depends on. A turn inside a
cited conversation was *needed later* — the "was referenced" fact that
FC-C1 names as the label. `synthetic-longmemeval.json` carries no
explicit evidence indices, so its labels are derived by a declared weak
proxy: a haystack session whose turns contain the QA `answer` string and
share question tokens with the question is the session the QA depends on.
Both label rules are deterministic and documented below; neither is a
user-studied importance annotation.

Honesty constraints (non-negotiable, mirrored from the completion plan)
----------------------------------------------------------------------
* The training domain is SYNTHETIC. The trained weights carry NO
  retrieval-quality claim; per the plan, quality comparison must be
  measured on the product domain (real session traffic), never on the
  training samples.
* Held-out metrics printed here are reported with the sample count they
  rest on. With ~hundreds of labeled turns they certify the pipeline, not
  the model's value.
* Features that the corpora cannot supply (tool calls, reference counts,
  timestamps, inter-message gaps) are set to declared constants, not
  invented values. A constant feature simply learns nothing.

Usage
-----
    python tools/mlp-train/train_folding_mlp.py [--out DIR] [--seed 20261227]

Outputs (under `--out`, default `target/mlp-train`):
    folding_mlp.onnx          single-file ONNX (opset 17)
    folding_mlp_state.json    architecture, digest, label rules, metrics
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]

# --------------------------------------------------------------------------
# The 22 canonical features, in the fixed order of
# `context_engine::folding::Feature::ALL` (folding.rs). The order IS the
# contract: index i of the input vector is Feature::ALL[i].
# --------------------------------------------------------------------------
FEATURES = [
    # semantic (0-4)
    "message_length",
    "token_count",
    "tfidf_rarity",
    "semantic_density",
    "query_cosine",
    # structural (5-10)
    "role_type",
    "session_position",
    "contains_code",
    "tool_call_count",
    "file_path_count",
    "url_count",
    # temporal (11-15)
    "timestamp_age",
    "elapsed_since_session_start",
    "inter_message_gap",
    "expected_session_length",
    "remaining_turns",
    # interaction (16-21)
    "previously_referenced",
    "reference_count",
    "sentiment_polarity",
    "has_question",
    "has_instruction_keyword",
    "error_indicator",
]
assert len(FEATURES) == 22

CLIP = lambda x: max(0.0, min(1.0, x))  # noqa: E731

_CODE_RE = re.compile(r"```|`[^`]+`|\bfn \w+\(|\bdef \w+\(|=>|\bconst \w+")
_PATH_RE = re.compile(r"(?:[A-Za-z]:[\\/]|/)[\w./\\-]{2,}")
_URL_RE = re.compile(r"https?://\S+")
_INSTRUCTION_RE = re.compile(
    r"\b(remember|always|never|must|please|don't forget|make sure)\b", re.I
)
_ERROR_RE = re.compile(r"\b(error|failed?|failure|bug|exception|crash|broken)\b", re.I)
_POSITIVE_RE = re.compile(r"\b(good|thanks|great|love|happy|fixed|works?|success)\b", re.I)
_NEGATIVE_RE = re.compile(r"\b(bad|wrong|hate|angry|broken|lost|failed?)\b", re.I)
_QUESTION_WORDS = {"what", "which", "who", "whom", "when", "where", "why", "how"}
# Minimal English stopword set for density/rarity proxies.
_STOPWORDS = {
    "the", "a", "an", "and", "or", "but", "of", "to", "in", "on", "at", "for",
    "with", "is", "are", "was", "were", "be", "been", "it", "its", "this",
    "that", "these", "those", "i", "you", "he", "she", "we", "they", "his",
    "her", "their", "my", "your", "not", "no", "so", "as", "do", "does", "did",
}


def _tokens(text: str) -> list[str]:
    return re.findall(r"[\w']+", text.lower())


def _content_tokens(text: str) -> list[str]:
    return [t for t in _tokens(text) if t not in _STOPWORDS]


class Corpus:
    """Loads both synthetic corpora into a flat list of turn records.

    Each record: {corpus, sample_id, session_idx, session_count, turn_idx,
    turn_count, speaker, text, label} where label is 1.0 (the QA depends on
    this conversation), 0.0, or None (undecidable — excluded from training).
    """

    def __init__(self) -> None:
        self.records: list[dict] = []
        self.label_rules: dict[str, str] = {}
        self._load()

    def _load(self) -> None:
        locomo = json.loads(
            (REPO / "benchmark/synthetic/synthetic-locomo.json").read_text("utf-8")
        )
        longmemeval = json.loads(
            (REPO / "benchmark/synthetic/synthetic-longmemeval.json").read_text("utf-8")
        )
        self.label_rules["locomo"] = (
            "explicit: a conversation entry cited by any QA `evidence` index is "
            "label 1; every turn of that entry is label 1; other entries label 0"
        )
        self.label_rules["longmemeval"] = (
            "weak proxy (declared): a haystack session whose turns contain the QA "
            "`answer` string AND share >= 2 content tokens with the question is "
            "label 1; sessions in a sample with no such match are label 0; a "
            "sample where zero or >1 sessions match contributes no labels"
        )
        for sample in locomo:
            conv = sample["conversation"]
            cited = set()
            for qa in sample.get("qa", []):
                for idx in qa.get("evidence", []):
                    cited.add(idx)
            for si, entry in enumerate(conv):
                turns = entry.get("turns", [])
                for ti, turn in enumerate(turns):
                    self.records.append(
                        {
                            "corpus": "locomo",
                            "sample_id": sample["sample_id"],
                            "session_idx": si,
                            "session_count": len(conv),
                            "turn_idx": ti,
                            "turn_count": len(turns),
                            "speaker": turn.get("speaker", ""),
                            "text": turn.get("text", ""),
                            "label": 1.0 if si in cited else 0.0,
                        }
                    )
        for sample in longmemeval:
            sessions = sample["haystack_sessions"]
            answer = (sample.get("answer") or "").strip()
            q_tokens = set(_content_tokens(sample.get("question", "")))
            matched = []
            for si, turns in enumerate(sessions):
                joined = " ".join(t.get("content", "") for t in turns)
                has_answer = bool(answer) and answer.lower() in joined.lower()
                overlap = len(q_tokens & set(_content_tokens(joined)))
                if has_answer and overlap >= 2:
                    matched.append(si)
            label = 1.0 if len(matched) == 1 else (0.0 if not matched else None)
            for si, turns in enumerate(sessions):
                for ti, turn in enumerate(turns):
                    if label is None:
                        rec_label = None
                    elif si in matched:
                        rec_label = 1.0
                    else:
                        rec_label = 0.0
                    self.records.append(
                        {
                            "corpus": "longmemeval",
                            "sample_id": sample["question_id"],
                            "session_idx": si,
                            "session_count": len(sessions),
                            "turn_idx": ti,
                            "turn_count": len(turns),
                            "speaker": turn.get("role", ""),
                            "text": turn.get("content", ""),
                            "label": rec_label,
                        }
                    )

    def labeled(self) -> list[dict]:
        return [r for r in self.records if r["label"] is not None]


def build_features(corpus: Corpus, records: list[dict]) -> list[list[float]]:
    """Compute the 22-dim vector per record, in `FEATURES` order.

    Corpus-level statistics (IDF, question text) are computed once over ALL
    loaded turns so the feature function is deterministic.
    """
    # IDF over the whole corpus (deterministic).
    df: dict[str, int] = {}
    n_docs = 0
    for r in corpus.records:
        n_docs += 1
        for t in set(_content_tokens(r["text"])):
            df[t] = df.get(t, 0) + 1
    # Question text per sample (for the query-overlap proxy).
    questions: dict[str, str] = {}
    for r in corpus.records:
        questions.setdefault(r["sample_id"], "")
    locomo = json.loads(
        (REPO / "benchmark/synthetic/synthetic-locomo.json").read_text("utf-8")
    )
    for s in locomo:
        qs = " ".join(qa.get("question", "") for qa in s.get("qa", []))
        questions[s["sample_id"]] = qs
    lme = json.loads(
        (REPO / "benchmark/synthetic/synthetic-longmemeval.json").read_text("utf-8")
    )
    for s in lme:
        questions[s["question_id"]] = s.get("question", "")

    rows: list[list[float]] = []
    for r in records:
        text = r["text"]
        toks = _tokens(text)
        content = _content_tokens(text)
        q_tokens = set(_content_tokens(questions.get(r["sample_id"], "")))
        # TF-IDF rarity: mean inverse document frequency of content tokens.
        if content:
            idf = sum(math.log((n_docs + 1) / (df.get(t, 0) + 1)) for t in content)
            tfidf = CLIP(idf / (len(content) * math.log(n_docs + 1)))
        else:
            tfidf = 0.0
        # Query overlap: fraction of question content tokens present here.
        overlap = CLIP(len(q_tokens & set(content)) / max(1, len(q_tokens)))
        pos = r["turn_idx"] / max(1, r["turn_count"] - 1)
        sent = len(_POSITIVE_RE.findall(text)) - len(_NEGATIVE_RE.findall(text))
        sent = max(-1.0, min(1.0, sent / 2.0))
        vec = [
            CLIP(len(text) / 4096.0),                       # message_length
            CLIP(len(toks) / 512.0),                        # token_count
            tfidf,                                          # tfidf_rarity
            CLIP(len(set(content)) / max(1, len(content))),  # semantic_density
            overlap,                                        # query_cosine
            1.0 if r["speaker"].lower() == "user" else 0.0,  # role_type
            pos,                                            # session_position
            1.0 if _CODE_RE.search(text) else 0.0,          # contains_code
            0.0,                                            # tool_call_count (constant: corpora carry no tool calls)
            CLIP(len(_PATH_RE.findall(text)) / 8.0),        # file_path_count
            CLIP(len(_URL_RE.findall(text)) / 4.0),         # url_count
            1.0 - pos,                                      # timestamp_age (recency proxy from position; corpora carry no timestamps)
            pos,                                            # elapsed_since_session_start
            0.5,                                            # inter_message_gap (constant: unknown, declared, not invented)
            CLIP(r["turn_count"] / 20.0),                   # expected_session_length
            1.0 - pos,                                      # remaining_turns
            0.0,                                            # previously_referenced (constant: no reference graph in corpora)
            0.0,                                            # reference_count (constant)
            sent,                                           # sentiment_polarity
            1.0 if ("?" in text or any(w in text.lower().split() for w in _QUESTION_WORDS)) else 0.0,  # has_question
            1.0 if _INSTRUCTION_RE.search(text) else 0.0,   # has_instruction_keyword
            1.0 if _ERROR_RE.search(text) else 0.0,         # error_indicator
        ]
        assert len(vec) == 22
        rows.append(vec)
    return rows


def train(out_dir: Path, seed: int) -> dict:
    import torch
    import torch.nn as nn

    torch.manual_seed(seed)
    corpus = Corpus()
    records = corpus.labeled()
    X = torch.tensor(build_features(corpus, records), dtype=torch.float32)
    y = torch.tensor([r["label"] for r in records], dtype=torch.float32).unsqueeze(1)

    # Stratified 80/20 split, deterministic.
    g = torch.Generator().manual_seed(seed)
    pos_idx = (y.squeeze(1) == 1).nonzero(as_tuple=True)[0]
    neg_idx = (y.squeeze(1) == 0).nonzero(as_tuple=True)[0]
    test_idx = torch.cat(
        [
            pos_idx[torch.randperm(len(pos_idx), generator=g)[: max(1, len(pos_idx) // 5)]],
            neg_idx[torch.randperm(len(neg_idx), generator=g)[: max(1, len(neg_idx) // 5)]],
        ]
    )
    mask = torch.ones(len(y), dtype=torch.bool)
    mask[test_idx] = False
    train_idx = mask.nonzero(as_tuple=True)[0]

    class FoldingMLP(nn.Module):
        def __init__(self) -> None:
            super().__init__()
            self.net = nn.Sequential(
                nn.Linear(22, 128), nn.ReLU(),
                nn.Linear(128, 128), nn.ReLU(),
                nn.Linear(128, 1), nn.Sigmoid(),
            )

        def forward(self, x):  # noqa: ANN001
            return self.net(x)

    model = FoldingMLP()
    n_params = sum(p.numel() for p in model.parameters())
    opt = torch.optim.Adam(model.parameters(), lr=1e-2, weight_decay=1e-3)
    loss_fn = nn.BCELoss()
    for epoch in range(400):
        opt.zero_grad()
        loss = loss_fn(model(X[train_idx]), y[train_idx])
        loss.backward()
        opt.step()

    with torch.no_grad():
        pred = model(X).squeeze(1)
        correct = ((pred >= 0.5).float() == y.squeeze(1)).float().mean().item()
        te_pred, te_y = pred[test_idx], y[test_idx].squeeze(1)
        te_acc = ((te_pred >= 0.5).float() == te_y).float().mean().item()
        # AUC on the held-out split.
        pairs = sorted(zip(te_y.tolist(), te_pred.tolist()))
        rank_sum = 0.0
        for rank, (label, _) in enumerate(pairs, start=1):
            if label == 1.0:
                rank_sum += rank
        n_pos = sum(1 for l, _ in pairs if l == 1.0)
        n_neg = len(pairs) - n_pos
        auc = (
            (rank_sum - n_pos * (n_pos + 1) / 2) / (n_pos * n_neg)
            if n_pos and n_neg
            else float("nan")
        )

    model.eval()
    out_dir.mkdir(parents=True, exist_ok=True)
    onnx_path = out_dir / "folding_mlp.onnx"
    dummy = torch.zeros(1, 22, dtype=torch.float32)
    torch.onnx.export(
        model,
        dummy,
        str(onnx_path),
        input_names=["features"],
        output_names=["importance"],
        dynamic_axes={"features": {0: "batch"}, "importance": {0: "batch"}},
        opset_version=17,
        dynamo=False,
    )

    # Parity check: torch vs onnxruntime on random inputs.
    import numpy as np
    import onnxruntime as ort

    session = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])
    rng = np.random.default_rng(seed)
    sample_rows = X[torch.randperm(len(X), generator=g)[:32]].numpy()
    ort_out = session.run(None, {"features": sample_rows})[0].reshape(-1)
    with torch.no_grad():
        torch_out = model(torch.tensor(sample_rows)).squeeze(1).numpy()
    max_diff = float(np.max(np.abs(ort_out - torch_out)))

    digest = hashlib.sha256(onnx_path.read_bytes()).hexdigest()
    report = {
        "architecture": "22 -> [128 relu, 128 relu] -> 1 sigmoid",
        "parameters": n_params,
        "training": {
            "epochs": 400,
            "optimizer": "adam lr=1e-2 weight_decay=1e-3",
            "loss": "bce",
            "seed": seed,
            "split": "stratified 80/20",
        },
        "data": {
            "corpora": ["benchmark/synthetic/synthetic-locomo.json",
                        "benchmark/synthetic/synthetic-longmemeval.json"],
            "labeled_turns": len(records),
            "positives": int((y == 1).sum().item()),
            "train": len(train_idx.tolist()),
            "held_out": len(test_idx.tolist()),
            "label_rules": corpus.label_rules,
        },
        "metrics": {
            "train_accuracy": round(correct, 4),
            "held_out_accuracy": round(te_acc, 4),
            "held_out_auc": round(auc, 4) if not math.isnan(auc) else None,
            "onnx_parity_max_abs_diff": max_diff,
        },
        "artifact": {
            "path": str(onnx_path),
            "sha256": digest,
            "bytes": onnx_path.stat().st_size,
        },
        "honesty": [
            "training domain is SYNTHETIC; these metrics certify the pipeline, "
            "not the model's retrieval value",
            "the held-out AUC near 1.0 is a LABEL-LEAKAGE ARTEFACT, not evidence: "
            "the longmemeval weak-proxy label selects sessions by content-token "
            "overlap with the question, and `query_cosine` measures exactly that "
            "overlap — the label rule is reconstructible from one feature. "
            "Real-domain labels must come from product traffic, not text overlap",
            "per the completion plan, quality comparison must be measured on the "
            "product domain (real session traffic), never on training samples",
            "constant features (tool_call_count, previously_referenced, "
            "reference_count, inter_message_gap) declare missing context as a "
            "constant, never an invented value",
        ],
    }
    (out_dir / "folding_mlp_state.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", "utf-8"
    )
    return report


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(REPO / "target/mlp-train"))
    ap.add_argument("--seed", type=int, default=20261227)
    args = ap.parse_args()
    report = train(Path(args.out), args.seed)
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()