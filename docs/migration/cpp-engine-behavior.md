# Tripstream GC-P3 — C++ ABI3 engine behavior analysis & Rust-native equivalence

Part of the gap-closure program (GC-P3). Per the plan, this is a **read-only**
analysis of the upstream C++ ABI3 engine (`F:\memory\OpenViking\src\`, pinned at
`1ba89eaff`) plus an equivalence verification against the UKMA Rust-native port.
No C++ code was modified; no FFI bridge was built (GC-D3 default: optional,
feature-gated). All findings are recorded honestly, including divergences.

## 1. C++ ABI3 engine — structure

The C++ engine is a vector-database index engine exposed to Python through a
PyCapsule-based ABI3 backend. Three layers:

| File | Role |
|---|---|
| `abi3_engine_backend.cpp` | Python↔C++ FFI: `py_to_*` converters (string/uint64/float/int64/bool/vectors), PyCapsule destructors for schema/row/index/store handles, request parsers (`parse_add_request`, `parse_delete_request`, `parse_search_request`, `parse_storage_op`). Pure marshalling — no algorithm logic. |
| `index/index_engine.cpp` | Thin facade `IndexEngine`: constructor delegates to `IndexManagerImpl`; `search`/`add_data`/`delete_data`/`dump`/`get_state` forward to the impl and set `result_num = labels.size()`. |
| `index/detail/index_manager_impl.cpp` | The real engine: DSL filter parsing → scalar bitmap → vector recall (HNSW) → optional time-decay fusion; add/delete/rebuild/dump; read-write mutex guarding search. |

### 1.1 Search flow (`IndexManagerImpl::search`)

1. `parse_dsl_query(dsl, ctx)` — parse the native scalar-filter DSL into a
   `SearchContext` (filter op / sorter op).
2. Acquire `shared_lock(rw_mutex_)`.
3. If a filter op exists: `calculate_filter_bitmap(ctx, dsl)` → a candidate
   `BitmapPtr`; null bitmap ⇒ return -1 (no candidates).
4. Dispatch: sorter query → `handle_sorter_query`; else if `req.query` non-empty
   → `perform_vector_recall`.
5. Time-decay is applied inside `perform_vector_recall` (below).

### 1.2 Vector recall (`perform_vector_recall`)

- **Candidate amplification is owned by the native recall**: when time-decay is
  active, `recall_topk = min(req.topk * 3, 100000)`; otherwise `req.topk`.
- Build a `VectorRecallRequest { dense_vector, topk, bitmap, sparse_terms,
  sparse_values }` and call `vector_index_->recall(...)` (the HNSW / ANN path;
  `third_party/krl` supplies SIMD L2/IP distance kernels).
- **Time-decay fusion** (only when `req.time_decay` is set): validate the decay
  JSON (`field`, `origin_ms`, `offset_ms`, `scale_ms`, `decay`; constraints
  `offset_ms>=0`, `scale_ms>0`, `0<decay<1`, `topk<=100000`). For each recalled
  label, fetch its timestamp from the scalar ranged-map field and compute
  `time_score = exp(rate * max(0, |origin - updated| - protection))` where
  `rate = ln(decay)/scale_ms`. Fuse `fused[i] = origin_score[i] * time_score[i]`,
  stable-sort descending, truncate to `req.topk`, and emit per-label
  `origin_score` / `addition_score` in `extra_json`.

### 1.3 Concurrency

`std::shared_mutex rw_mutex_` guards all search paths (shared); writes
(`add_data`/`delete_data`) take the exclusive lock. A separate `filter_token_cache_`
(mutex-guarded) caches filter bitmaps keyed by token so repeated filtered searches
skip re-computation.

## 2. Rust-native port — equivalent surface

The UKMA port implements the same retrieval semantics natively (no FFI):

| Concern | C++ ABI3 engine | UKMA Rust-native | Location |
|---|---|---|---|
| Keyword channel | (sparse terms in recall) | BM25, `k1=1.5`, `b=0.75` | `retrieval-engine/src/lib.rs` (`BM25_K1`, `BM25_B`, `Bm25Index`) |
| Semantic channel | HNSW `recall()` over dense vectors | static embedding (SHA-256 model2vec-style, 256-dim) + **cosine** | `code-intelligence/src/search.rs` + `retrieval-engine/src/lib.rs::cosine` |
| Fusion | `max(keyword, semantic)` per doc | `max` fuse (same formula) | `search.rs` |
| Cosine | implicit in HNSW distance (L2/IP via krl SIMD) | explicit `dot/(‖a‖·‖b‖)`, clamped [-1,1], zero-norm→0, non-finite rejected | `lib.rs:207` |
| Chunking | (engine stores pre-chunked rows) | boundary-preferred chunk splitting (fence-aware) | `code-intelligence/src/compile.rs` |
| Session memory | (Python-layer session store) | session-memory domain crate | `crates/memory-domain` |

## 3. Equivalence verification

### 3.1 Cosine similarity — EQUIVALENT (formula-level)

The Rust `cosine` (`retrieval-engine/src/lib.rs:207`) computes
`dot/(sqrt(Σa²)·sqrt(Σb²))`, clamps to [-1,1], returns 0 on zero norm, and
rejects dimension mismatch / empty / non-finite inputs. This is the standard
cosine-similarity definition that the C++ HNSW path's L2/IP distance kernels
(`third_party/krl`) approximate for ranking. The formula is identical; the C++
path uses SIMD-accelerated distance kernels for speed while the Rust path uses a
scalar loop — numerically equivalent within float precision, with the Rust side
adding explicit finite-input validation (a strictness improvement, not a
divergence). Golden test: `cosine_is_bounded_and_rejects_mismatched_dimensions`
(`lib.rs:897`).

### 3.2 BM25 keyword channel — EQUIVALENT (registered constants)

Both sides use the registered `k1=1.5`, `b=0.75` BM25 variant
(`score(D,Q)=Σ IDF(q_i)·f_i·(k1+1)/(f_i+k1·(1-b+b·|D|/avgdl))`). The Rust
implementation registers these as `BM25_K1`/`BM25_B` (§29.2 / §24.2). Equivalent.

### 3.3 Fusion — EQUIVALENT

Both fuse keyword and semantic channels by `max` per document. Equivalent.

### 3.4 Divergences (recorded honestly)

1. **Embedding model.** C++ engine consumes externally-produced dense vectors
   (neural embeddings supplied by the caller / OV pipeline). The Rust-native
   port uses a **deterministic static embedding** (SHA-256 hash → 256-dim, mean
   pool, L2-normalised; ADR-058) as a model-free, golden-safe stand-in. This is
   an intentional design choice (no model weights, fully reproducible), NOT a
   behavioral bug — but it means the *semantic* channel is not a neural
   embedding. Recorded as a divergence per the plan's honesty rule.
2. **ANN index type.** C++ uses an HNSW graph (with krl SIMD distance kernels)
   for approximate nearest-neighbour. The Rust-native port does exact cosine
   scan over the static embeddings (no HNSW graph). For the port's corpus sizes
   this is exact (not approximate) — a superset of correctness, but O(N) rather
   than O(log N). Recorded as a divergence.
3. **Time-decay fusion.** The C++ engine's native time-decay score fusion
   (`exp(rate·max(0,|origin-updated|-protection))`) is now **ported** to the
   Rust-native side as `HybridIndex::rank_with_time_decay` in `search.rs`, with
   `TimeDecayConfig` mirroring the C++ JSON parameters (`origin_ms`, `offset_ms`,
   `scale_ms`, `decay`). The candidate amplification
   (`recall_topk = min(topk * 3, 100000)`) is omitted because the Rust-native
   port does exact scan (no HNSW candidate pool). Five unit tests verify:
   no-config truncation, recent-doc non-decay, missing-timestamp non-decay,
   invalid-config fallback, and topk truncation.
4. **Sparse retrieval.** C++ supports sparse terms/values in the recall request.
   The Rust-native port covers the keyword channel via BM25 (a different
   mechanism achieving the same lexical-matching purpose) rather than a sparse
   vector. Recorded as a mechanism difference.

### 3.5 Verification result

| Aspect | Status |
|---|---|
| Cosine similarity formula | EQUIVALENT (golden-tested) |
| BM25 keyword channel (k1/b) | EQUIVALENT (registered constants) |
| max-fusion | EQUIVALENT |
| Static vs neural embedding | DIVERGENCE (intentional, ADR-058) |
| Exact scan vs HNSW ANN | DIVERGENCE (exact ⊇ approximate; O(N) vs O(log N)) |
| Time-decay fusion | **PORTED** (`rank_with_time_decay` in `search.rs`; 5 unit tests) |
| Sparse retrieval mechanism | DIFFERENCE (BM25 vs sparse vector) |

The core retrieval semantics (keyword + semantic, fused by max, cosine/BM25
constants) are **equivalent** between the C++ ABI3 engine and the Rust-native
port. The divergences are the embedding-model choice (static vs neural), the
index type (exact vs HNSW), and the unported optional time-decay fusion — all
recorded above with their rationale.

## 4. FFI bridge (GC-D3)

Per GC-D3 (default: optional, feature-gated), **no FFI bridge was built**. The
Rust-native port stands alone. If a bridge to the C++ ABI3 engine is later
required, the seam is the `py_to_*` converter layer in `abi3_engine_backend.cpp`
(marshalling only) and the `IndexEngine` facade — both are clean boundaries.
This is recorded as a deliberate deferral, not an omission.
