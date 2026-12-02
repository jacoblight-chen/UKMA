# UKMA 記憶管理系統 — 完整實作計畫

> **狀態：SUPERSEDED（保留為歷史草稿）**
> 本文件已被 [`docs/PHASE9_MEMORY_COMPLETENESS_PLAN.md`](./PHASE9_MEMORY_COMPLETENESS_PLAN.md) 與其機器可讀追蹤檔 [`docs/memory-completeness/plan.yaml`](./memory-completeness/plan.yaml) 取代。
> 已知過時處：「EmbeddingPort 未實作」實際上已實作（static / ONNX / OpenAI 相容）；「LLM 抽取完全缺失」實際上程式碼已存在於 `intelligence-core`，缺的是接線與分層修正。請勿依本文件排程施工。

> **版本：** v1.0  
> **日期：** 2026-12-02  
> **基底專案：** UKMA (Unified Knowledge & Memory Architecture)  
> **參照專案：** OpenViking（LLM 抽取層）、CodeGraph（代碼智能 parity）  
> **總工期估算：** 90 天（7 個 Phase，可並行部分 Phase）

---

## 執行摘要

本計畫以 UKMA 的 Fractal Memory domain 為核心骨架，補足以下六大缺失能力：

| # | 缺失能力 | 對應 Phase | 來源參照 |
|---|---------|-----------|---------|
| 1 | 持久化儲存（當前 in-memory BTreeMap） | P1 | UKMA storage-ports + adapters |
| 2 | Embedding + 向量檢索（EmbeddingPort 未實作） | P2 | UKMA retrieval-engine + OpenViking vectordb |
| 3 | LLM-driven 記憶抽取（完全缺失） | P3 | OpenViking session/memory/ |
| 4 | P6 操作啟用 + Consolidation LLM 整合 | P4 | UKMA memory-domain 現有理論 |
| 5 | Host 集成（MCP/Agent Hook/HTTP） | P5 | UKMA ukma-mcp + OpenViking agent-plugins |
| 6 | Observability + Benchmark + CI | P6, P7 | 業界標準 |

---

## Phase 1：Storage Port 適配器落地（14 天）

**目標：** 將 `MemoryService` 從 in-memory 參考實現升級為可持久化的生產級服務。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P1-T1 | 定義 StorageAdapter trait 與 AdapterFactory | High | 3d | — |
| P1-T2 | SQLite 嵌入式適配器（Metadata + FTS5 + Artifact） | High | 3d | P1-T1 |
| P1-T3 | PostgreSQL 適配器（Metadata + tsvector + Outbox） | High | 3d | P1-T1 |
| P1-T4 | Qdrant 向量適配器（HNSW CRUD） | High | 3d | P1-T1 |
| P1-T5 | Neo4j 圖譜適配器（Node/Relationship CRUD） | Medium | 2d | P1-T1 |
| P1-T6 | MemoryService 接上 StorageRouter（async 化） | High | 4d | P1-T1, P1-T2 |
| P1-T7 | Outbox 事件持久化與 crash recovery | High | 3d | P1-T3 |

### 驗收標準

- [ ] `AdapterFactory::from_profile("embedded")` → SQLite 全套 adapter
- [ ] `AdapterFactory::from_profile("postgres")` → Postgres + Qdrant 全套
- [ ] `MemoryService` 所有 MAPI 操作走 async StorageRouter
- [ ] Kill -9 後重啟，outbox 事件不丟失、不重複
- [ ] 現有 unit test（mock adapter）全部通過
- [ ] 新增 integration test（sqlite + postgres）全部通過

### 關鍵設計決策

1. **Async 化策略：** `MemoryService` 方法簽名改為 `async fn`，內部透過 `StorageRouter`（持有 `Arc<dyn XxxPort>`）調用。`FractalMemoryPort` trait 已是 async，無需變動。
2. **Transaction 邊界：** 每個 MAPI 操作 = 一個 transaction。Outbox event 在 same tx 中 append。
3. **Idempotency：** 保留現有 `IdempotentOutcome` 邏輯，但持久化到 outbox 表。

---

## Phase 2：EmbeddingPort 實作與向量檢索強化（10 天）

**目標：** 讓 semantic search 真正運作，支援跨語言檢索。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P2-T1 | EmbeddingProvider trait + OpenAI-compatible + NullProvider | High | 3d | — |
| P2-T2 | HNSW Index build/persist/load/search | High | 4d | — |
| P2-T3 | VectorSpaceManager（per-kind collection） | Medium | 2d | P2-T2 |
| P2-T4 | SearchPipeline（BM25 ∪ Vector → RRF → re-rank） | High | 3d | P2-T1, P2-T2 |
| P2-T5 | Cross-lingual weighting + translation cache | Medium | 2d | P2-T4 |

### 驗收標準

- [ ] OpenAI-compatible provider 可 embed 文本（batch ≤ 100）
- [ ] HNSW 10K vector search < 100ms（ef_search=64）
- [ ] HNSW save/load round-trip 結果一致
- [ ] 中文 query 搜英文 memory 可召回 top-5 相關結果
- [ ] Hybrid search（BM25 + vector）分數 monotonicity 驗證通過
- [ ] Translation cache hit 時 latency < 5ms（跳過 re-embed）

### 關鍵設計決策

1. **Embedding 維度：** 預設 1536（text-embedding-3-small 相容）。Per-profile 可配。
2. **HNSW 參數：** M=16, ef_construction=200, ef_search=64（可配）。
3. **RRF k 參數：** k=60（標準值）。Trust/importance 作為 post-fusion multiplier。

---

## Phase 3：LLM-driven 記憶抽取層（21 天）

**目標：** 實現 session → memory 的自動抽取 pipeline，這是整個系統最核心的「感官」層。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P3-T1 | LlmProvider trait + OpenAI-compatible client（tool use） | High | 4d | — |
| P3-T2 | Memory Type Schema 系統（YAML registry） | High | 3d | — |
| P3-T3 | ReAct Extraction Loop（多輪 tool call） | High | 7d | P3-T1, P3-T2 |
| P3-T4 | Merge Operation 引擎（PatchOp fuzzy + LinkMerge） | High | 5d | — |
| P3-T5 | Streaming Batch Merge（window buffer） | Medium | 3d | P3-T4 |
| P3-T6 | Session Commit Hook（三階段 extraction pipeline） | High | 5d | P3-T3, P3-T4 |

### 驗收標準

- [ ] LlmProvider 可發送 chat completion + 解析 tool_call response
- [ ] 7 種內建 memory type schema 可從 YAML 載入
- [ ] ExtractLoop 對 mock session 產生正確 MemoryOperations（create/update/delete/link）
- [ ] PatchOp fuzzy matching threshold 0.8 運作正常
- [ ] 多 commit streaming merge 不丟失 facts
- [ ] Session commit → 自動產生 trajectory + experience + general memories
- [ ] 端到端：session 對話 → 3+ memories 被抽取並可搜索

### 關鍵設計決策

1. **LLM 選擇：** 預設 OpenAI-compatible API（可指向任何 endpoint）。Tool use 格式遵循 OpenAI function calling spec。
2. **Extraction prompt 架構：** 參照 OpenViking 的 system prompt 結構（MEMORY_MERGE_POLICY + type-specific instructions），但改為 Rust 模板引擎（minijinja）。
3. **Max iterations：** 10 輪 tool call / 次 extraction。Timeout 120s。
4. **Language detection：** 使用 language.rs 的 script identification 決定 output language。

---

## Phase 4：P6 操作啟用與 Consolidation 強化（14 天）

**目標：** 所有 25 個 MAPI 操作可用，consolidation pipeline 具備真實 LLM 能力。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P4-T1 | 解除 MAPI-10..12（propose/verify/find_conflicts） | High | 3d | P1-T6 |
| P4-T2 | Consolidation Pipeline 接上 LLM（ExtractFacts + Align） | High | 5d | P3-T1 |
| P4-T3 | Procedure 生命週期完整啟用（MAPI-20..22） | High | 3d | P1-T6 |
| P4-T4 | Poisoning Defence 整合到 ingestion path | Medium | 3d | P4-T1 |
| P4-T5 | Background Jobs 排程器（9 種 job） | High | 5d | P1-T7 |

### 驗收標準

- [ ] 25 個 MAPI 操作全部可調用（無 CAPABILITY_UNAVAILABLE）
- [ ] Promotion gate：2 groups → reject, 3 groups + confidence ≥ 0.65 → accept
- [ ] Consolidation 9 階段依序完成，Promote 為 commit point
- [ ] Procedure：learn → consolidate（≥3 runs, ≥0.65 success）→ activate → apply → refine
- [ ] Abnormal write rate 觸發 quarantine；quarantined source 無法 promote
- [ ] JobScheduler 可排程所有 9 種 job；crash 後 checkpoint resume

### 關鍵設計決策

1. **Consolidation LLM 调用：** ExtractFacts 階段用 structured output（JSON schema constrained）確保輸出符合 SemanticFact。Align 階段用 embedding similarity（THETA_ALIGN=0.85）+ LLM 確認。
2. **Job 排程間隔：** TTL_Sweep 每 1h、FSRS_Refresh 每 6h、Consolidation 每 24h、EntropyScan 每 12h、IndexRebuild 每週。

---

## Phase 5：Host 集成層與 Agent Hook（14 天）

**目標：** 至少一個 IDE agent 端到端運作（session → memory → context injection）。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P5-T1 | MCP Server 完整化（25 MAPI + code intelligence） | High | 5d | P1-T6 |
| P5-T2 | Claude Code / Copilot Agent Hook Plugin | High | 5d | P3-T6 |
| P5-T3 | HTTP API Server（RESTful + OpenAPI） | Medium | 4d | P1-T6 |
| P5-T4 | VS Code Extension 更新 | Medium | 3d | P5-T3 |
| P5-T5 | GitHub Action 集成 | Low | 2d | P5-T3 |

### 驗收標準

- [ ] MCP server 暴露 25+ tools，MCP client 可調用
- [ ] Agent hook plugin 在 Claude Code 中載入成功
- [ ] Session start → 相關 memories 注入 context
- [ ] Turn end → extraction 觸發
- [ ] Session end → commit + archive
- [ ] HTTP API curl 可調用所有 endpoint
- [ ] VS Code extension 顯示 memory browser

### 關鍵設計決策

1. **Agent Hook 格式：** 遵循 OpenViking agent-plugins/plugin.json 格式（name、version、hooks、mcp.json）。
2. **Context injection 策略：** session_start 時 search top-5 相關 memories（by project path + recent episodes），注入為 system message 附加段。
3. **MCP streaming：** consolidation job 使用 MCP progress notification（long-running operation pattern）。

---

## Phase 6：Observability 與健康監控（7 天）

**目標：** 運維可觀測、問題可追蹤。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P6-T1 | Prometheus Metrics Export | Medium | 3d | P1-T6 |
| P6-T2 | 記憶健康統計 API 擴展 | Medium | 2d | P1-T6 |
| P6-T3 | Structured Logging + Tracing | Low | 2d | — |

### 驗收標準

- [ ] `/metrics` 返回 Prometheus text format
- [ ] Stats API 返回 FSRS histogram + hotness 分類 + trust 分布
- [ ] Tracing span 覆蓋所有 MAPI 操作
- [ ] JSON log 可被 Loki 解析

---

## Phase 7：整合測試與 Benchmark（10 天）

**目標：** CI 可跑的完整測試套件 + 性能 regression gate。

### 任務清單

| ID | 任務 | 優先級 | 工時 | 依賴 |
|----|------|--------|------|------|
| P7-T1 | 端到端測試套件（4 場景） | High | 5d | P4-T2, P3-T6 |
| P7-T2 | 性能基準測試（criterion） | Medium | 3d | P2-T4 |
| P7-T3 | CI Pipeline 完善 | High | 3d | P7-T1 |

### 驗收標準

- [ ] 4 個 e2e 場景通過（< 5min）
- [ ] memory-domain crate coverage > 80%
- [ ] Benchmark baseline 記錄在 docs/benchmarks/
- [ ] Regression gate：>20% degradation = CI fail
- [ ] CI 全綠（clippy + test + integration + contract-check + release）

---

## 里程碑時間線

```
Week 1-2:  P1 (Storage)     ████████████████
Week 2-3:  P2 (Embedding)       ████████████
Week 3-6:  P3 (LLM Extract)       ████████████████████████
Week 5-7:  P4 (P6 Enable)           ████████████████
Week 6-8:  P5 (Host Integration)      ████████████████
Week 8:    P6 (Observability)         ████████
Week 9-10: P7 (Test + CI)              ████████████
```

> P2 和 P3 可並行（不同 crate）。P4 需等 P3-T1 完成。P5 需等 P3-T6 + P1-T6。

---

## 風險與緩解

| 風險 | 概率 | 影響 | 緩解 |
|------|------|------|------|
| LLM tool-use 格式各 provider 不一致 | 高 | P3 延期 | 抽象 LlmProvider trait，先支援 OpenAI-compatible 一種 |
| HNSW 在 Rust 中效能不達標 | 中 | P2 延期 | fallback 到 brute-force（< 10K vectors）；或改用 usearch crate |
| Async 化引入 deadlock | 中 | P1 延期 | 嚴格 single-owner lock 策略；tokio::spawn 隔離 |
| OpenViking 合併邏輯 port 複雜度高 | 中 | P3 延期 | 先實作 exact match，fuzzy 作為 v1.1 |
| 90 天工期不夠 | 中 | 整體延期 | P5-T4/T5 可延後；P6 可壓縮到 3 天 |

---

## 稽核追蹤

本計畫的所有任務已錄入 session database（`plan_phases`、`plan_tasks`、`plan_deps` 表）。

**狀態流轉：** `pending` → `in_progress` → `done` / `blocked`

**追蹤命令：**
```sql
-- 查看某 phase 進度
SELECT t.id, t.title, t.status, t.priority 
FROM plan_tasks t WHERE t.phase_id = 'P1' ORDER BY t.task_number;

-- 查看 ready 任務（所有依賴已完成）
SELECT t.* FROM plan_tasks t 
WHERE t.status = 'pending' 
AND NOT EXISTS (
    SELECT 1 FROM plan_deps d JOIN plan_tasks dep ON d.depends_on = dep.id
    WHERE d.task_id = t.id AND dep.status != 'done'
);

-- 查看 blocked 任務
SELECT t.*, d.depends_on FROM plan_tasks t 
JOIN plan_deps d ON t.id = d.task_id 
JOIN plan_tasks dep ON d.depends_on = dep.id 
WHERE t.status = 'pending' AND dep.status = 'blocked';
```

---

## 成功定義（Definition of Done）

當以下全部滿足時，記憶管理系統視為「完整」：

1. ✅ 25 個 MAPI 操作全部可用（無 CAPABILITY_UNAVAILABLE）
2. ✅ Session commit → 自動抽取 memories（≥ 3 types）
3. ✅ Semantic search 可跨語言召回相關記憶
4. ✅ FSRS + TTL 背景 job 自動運行
5. ✅ Consolidation 9 階段 pipeline 可端到端運行
6. ✅ Procedure 全生命週期可運作
7. ✅ Poisoning defence 可偵測並隔離異常來源
8. ✅ 至少一個 IDE agent 端到端運作（context injection + extraction）
9. ✅ 數據持久化（kill -9 不丟失）
10. ✅ CI 全綠 + benchmark regression gate 生效
