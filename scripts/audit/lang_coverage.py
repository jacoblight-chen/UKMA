# 來源：2027-01-01 多語言檢索盤點（docs/UKMA_L0-L5_Multilingual_Plan.md ML-00）
# 用法：python scripts/audit/lang_coverage.py
# 唯讀；五張表：T1 語言符號呼叫點、T2 wire 語言欄位 × 讀取點、
# T3 analyzer 宣告、T4 語言相關設定、T5 摘要。
# 切法沿用 find_callers.py（OP-C4 修正）：只切掉**檔尾**的 `#[cfg(test)] mod`。
import io
import json
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

# T1：語言訊號符號（定義檔之外的出現才算呼叫點）
SYMBOLS = [
    "detect_language",
    "is_mixed_script",
    "candidate_tags",
    "cross_lingual_gate",
    "shard_of",
    "language_shard",
    "LANGUAGE_METADATA_KEY",
    "preferred_language",
    "confident_preferred_language",
    "normalize_language_tag",
]

# T3：analyzer 宣告點 → 實際 tokenizer（人工維護的對照；見計畫 ML-B2）
ANALYZER_TRUTH = {
    "unicode-lower-v1": "Unicode lowercasing + alphanumeric splitting "
    "(storage_ports::testing::InMemoryFullText::tokenize) — honest id (ML-B2)",
    "cjk-bigram-v1": "CJK character bigrams + whole run; NOT jieba "
    "(storage_ports::testing::InMemoryFullText::tokenize) — honest id (ML-B2)",
    "icu-v1": "no longer declared (ML-B2 renamed it to unicode-lower-v1); "
    "survives only as a caller-chosen test namespace label",
    "cjk-jieba-v1": "no longer declared (ML-B2 renamed it to cjk-bigram-v1); "
    "the shipped runtime never ran jieba — survives only as a caller-chosen "
    "test namespace label",
    "postgres-simple": "server `simple` configuration; does NOT segment CJK (RM-E11)",
    "postgres-simple-cjk-bigram-v1": "adapter-side CJK bigram segmentation (ML-B5): "
    "`segment_cjk` at index time + segmented query; the server's `simple` config "
    "still does not segment CJK — the segmentation runs in the adapter, declared",
    "ngram-v1": "MySQL native `WITH PARSER ngram` (2-gram; CJK-capable; Latin "
    "splits into 2-char fragments — high recall, lower precision; queries "
    "shorter than the n-gram size cannot match) (ML-B6 note)",
}


def read(path):
    return io.open(path, encoding="utf-8", errors="replace").read()


def production_text(text):
    """Cut at the **trailing** `#[cfg(test)] mod` (OP-C4 correction)."""
    mods = list(re.finditer(r"(?m)^#\[cfg\(test\)\]\r?\n(?:pub )?mod ", text))
    return text[: mods[-1].start()] if mods else text


def rust_files():
    for base in ("crates", "apps"):
        root = os.path.join(ROOT, base)
        for dp, dn, fn in os.walk(root):
            dn[:] = [d for d in dn if d not in SKIP and d != "target"]
            for n in fn:
                if n.endswith(".rs"):
                    yield os.path.join(dp, n)


def strip_line_comment(line):
    """Cut a Rust line at the first `//` outside a string literal (A.6).

    T1 counts call sites, not prose: a doc comment that *names* a symbol
    (`[`crate::language::detect_language`]`) is not a call.
    """
    in_string = False
    escaped = False
    for i, c in enumerate(line):
        if in_string:
            if escaped:
                escaped = False
            elif c == "\\":
                escaped = True
            elif c == '"':
                in_string = False
            continue
        if c == '"':
            in_string = True
        elif c == "/" and line[i + 1 : i + 2] == "/":
            return line[:i]
    return line


def t1_symbol_calls():
    print("== T1 language-signal call sites (production code only) ==")
    files = {p: production_text(read(p)) for p in rust_files()}
    counts = {}
    for symbol in SYMBOLS:
        sites = []
        for path, text in files.items():
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            for i, line in enumerate(text.split("\n"), 1):
                code = strip_line_comment(line)
                if symbol in code:
                    # Skip the definition line itself (`pub fn`/`pub const`).
                    if re.search(
                        r"(pub fn |pub const |fn |const )" + re.escape(symbol), code
                    ):
                        continue
                    sites.append(f"{rel}:{i}")
        counts[symbol] = len(sites)
        shown = ", ".join(sites[:6]) + (" …" if len(sites) > 6 else "")
        print(f"  {symbol}: {len(sites)} {shown}")
    return counts


def t2_wire_language_fields():
    print("== T2 wire language fields × implementation readers ==")
    rows = []
    schema_dirs = [
        os.path.join(ROOT, "contracts", "schema", "v1"),
        os.path.join(ROOT, "contracts", "mcp", "tools"),
    ]
    for directory in schema_dirs:
        if not os.path.isdir(directory):
            continue
        for name in sorted(os.listdir(directory)):
            if not name.endswith(".json"):
                continue
            try:
                data = json.loads(read(os.path.join(directory, name)))
            except ValueError:
                continue
            text = json.dumps(data, ensure_ascii=False)
            for field in ("language", "languages", "language_hint"):
                if f'"{field}"' in text:
                    rows.append((name, field))
                    break
    # Reader heuristic: the field name appears in production Rust outside the
    # schema/contracts tree (serde structs count as readers only if they also
    # appear in a service/handler file; keep the table honest as "declared").
    readers = {}
    for path, _ in [(p, None) for p in rust_files()]:
        rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
        text = production_text(read(path))
        for field in ("language", "languages", "language_hint"):
            if re.search(r"\b" + field + r"\b", text):
                readers.setdefault(field, []).append(rel)
    for name, field in rows:
        n = len(readers.get(field, []))
        print(f"  {name}: {field} (files referencing the name in prod code: {n})")
    print(f"  total schema files declaring a language field: {len(rows)}")
    return {"declared": len(rows)}


def t3_analyzer_declarations():
    print("== T3 fulltext analyzer declarations ==")
    files = list(rust_files())
    declared = {}
    for path in files:
        rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
        text = production_text(read(path))
        for m in re.finditer(r'fulltext_analyzers:\s*vec!\[([^\]]*)\]', text):
            inner = m.group(1)
            ids = re.findall(r'"([^"]+)"', inner)
            # Resolve string constants declared in the same file (ML-B5's
            # `CJK_ANALYZER_ID`): the declaration is the declared id too.
            for ident in re.findall(r'\b[A-Z][A-Z0-9_]*\b', inner):
                const = re.search(
                    r'(?:pub\s+)?const\s+'
                    + re.escape(ident)
                    + r'\s*:\s*&str\s*=\s*"([^"]+)"',
                    text,
                )
                if const and const.group(1) not in ids:
                    ids.append(const.group(1))
            if ids:
                declared[rel] = ids
    for rel, ids in sorted(declared.items()):
        print(f"  {rel}: {ids}")
        for analyzer in ids:
            truth = ANALYZER_TRUTH.get(analyzer)
            if truth:
                print(f"      -> {truth}")
    return {"files": len(declared)}


def t4_language_settings():
    print("== T4 language-related settings ==")
    config = read(os.path.join(ROOT, "crates", "ukma-config", "src", "lib.rs"))
    env_names = [
        "UKMA_CJK_ANALYZER",
        "UKMA_EMBED_MODEL",
        "UKMA_EMBED_BASE_URL",
        "UKMA_RERANKER_MODEL",
        "UKMA_RERANKER_MODEL_DIR",
        "UKMA_ONNX_MODELS_DIR",
    ]
    for name in env_names:
        in_config = name in config
        print(f"  {name}: in ukma-config env table: {in_config}")
    sections = re.findall(r"pub (\w+): Option<(\w+)>", config)
    has_language_section = any(sec.lower().startswith("language") for sec, _ in sections)
    print(f"  UkmaConfigFile has a `language` section: {has_language_section}")
    return {"language_section": has_language_section}


def t5_summary(counts, t2, t3, t4):
    print("== T5 summary ==")
    unwired = [s for s, n in counts.items() if n == 0]
    print(f"  symbols with ZERO production call sites: {unwired}")
    print(f"  schemas declaring a language field: {t2['declared']}")
    print(f"  files declaring fulltext analyzers: {t3['files']}")
    print(f"  `[language]` config section present: {t4['language_section']}")
    return unwired


def main():
    counts = t1_symbol_calls()
    t2 = t2_wire_language_fields()
    t3 = t3_analyzer_declarations()
    t4 = t4_language_settings()
    t5_summary(counts, t2, t3, t4)


if __name__ == "__main__":
    main()
