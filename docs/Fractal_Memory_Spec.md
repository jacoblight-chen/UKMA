# Fractal Memory 規格書（Fractal Memory Domain Specification）

| 項目         | 內容                                                                                                                                                                       |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫，含 FC-C1/C2/C3/D1 檢索品質與語言分片實作；2026-12-27 程式碼實作掃描為基線；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`） |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                                                                       |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                                                                          |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格）；設計背景：`docs/fractal-memory-architecture.md`（FMA v3.0 詳細設計提案）                                                    |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為 Fractal Memory 網域的系統性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。設計提案文件（FMA v3.0）描述設計意圖，**實作是其權威**。

---

## 1. 系統說明

**Fractal Memory** 是 UKMA 的分形記憶網域，由**一個網域、兩個 crate**組成（上位文件架構圖版面說明）：

- `crates/memory-domain`：網域核心，**零 LLM**——四層記憶、FSRS/TTL、折疊、淘汰、分頁、agent scopes、刪除、session、namespace（`ukma://`）、ACL、skill/rule。
- `crates/memory-extraction`：LLM 能力持有者——記憶抽取、merge engine、chat agent、consolidation port、compile author。

核心隱喻（FMA v3.0）：**碎形自我相似**——每個 agent（含子代理）擁有獨立的同構記憶堆疊（Working／Episodic／Semantic／Procedural），僅容量與 TTL 隨嵌套深度等比縮放；子代理僅回傳折疊後的最終結果。

### 1.1 核心能力

- **四層記憶**：Working（block 級、可 page out/in）・Episodic（episode＋key_facts、TTL）・Semantic（fact、propose→verify lifecycle）・Procedural（procedure candidate→review→outcome）。
- **排程與衰減**：FSRS 排程（S・D）＋ TTL 衰減（72h/2^d）；`memory-domain/src/{fsrs,entropy,reconsolidation}.rs`。
- **折疊與 budget**：三級折疊（PRESERVE／SUMMARIZE／FOLD）＋ safety preserve gate（`memory.fold`・`memory:fold` scope）；折疊決策的 `model_score` 槽接受啟發式基線（`BaselineScorer`・§22.2 之 22 維特徵；權重為文件化的設計選擇、**永不作為學習證據引用**）或已接線的訓練模型（`MlpScorer`・folding-MLP 22 維輸入，FC-C1）；context budget（`get_budget`・`compile_context`）由 `context-engine`（B_eff=min(C_usable,131072)）承載。
- **檢索品質鏈（FC-C2/C3/C4）**：兩段式 Matryoshka 向量召回——256d 粗排（`COARSE_OVERFETCH=4` 擴張）→ 全維重打分，**截斷段永不作為最終分數出廠**；多通道融合後可選 cross-encoder rerank（`RerankerPort`・`RealOnnxReranker` sequence-classification session・頭部 ≤`MAX_RERANK_CANDIDATES=32`；部署以 `UKMA_RERANKER_MODEL` env opt-in，set-but-unloadable 為啟動錯誤）；CJK 分析器（`attach_cjk_analyzer`；2027-01-01 ML-B1：`[language] analyzer` 設定、預設 `jieba` 詞典分詞（`cjk-jieba`/`v1`），`UKMA_CJK_ANALYZER` env 保留為覆寫）取代單字元粒度；diacritic fold（`storage_ports::fold`，ML-B7，預設 **off**）啟用時索引與查詢兩側同折——保守表、fold≠transliteration。任何品質組件不可執行時為**誠實跳過而非錯誤**——search report 的 `executed`／`skipped`／`defaults` 如實記錄。
- **折疊品質度量與晉升閘（FC-C1）**：`measure_quality`（同一標註樣本集上 baseline vs model 的 recall@k「被後續引用項」；training／product 雙域宣告）＋ `promotion_decision`（training 域、少於 `PRODUCT_DOMAIN_MIN_SAMPLES=200` 樣本、平手或劣於基線，皆具名拒絕——**拒絕是誠實預設**，基線留任）。
- **使用者訊號與譯本**：`memory.user_signal_record`（MAPI-54）append-only 記錄明確回饋，作為晉升審查的排序輸入（不改寫內容、驗證或 ACL）；`review_extraction` 核准的 translations 進入索引正文——以譯本語言的查詢可命中原記錄；翻譯快取（`InMemoryTranslationCache`，ML-A6）已接進 composition root——derived projection、`put` 拒絕不\_fail review、`translation_cache_warm` 以已核准譯本預熱（不呼叫 LLM）。
- **語言分片（FC-D1；2027-01-01 ML-C2 生產者落地）**：`ukma.language` metadata → FNV-1a 穩定路由（`DEFAULT_LANGUAGE_SHARD_COUNT=4`；無語言訊號 → shard 0）；**生產者**：`namespace_write` 在有 vector port attachment 時 best-effort 讀 artifact 內容，只在 **decided 偵測**（vocabulary 或 script-unique：kana→ja、Hangul→ko）時寫入 `ukma.language`；`und-*`／undetermined → 誠實 absence（無 key → shard 0、永不猜）；move／copy 承載 source 的語言（不重偵測）。`ShardedVectorStore` 為物理分割（寫入落單分片、讀取 fan-out 合併——分割改變位元組位置，永不改變可見性）；`VectorPort::shard_count()` 為物理事實探針，storage-router fail-closed 驗證（宣告 > 實體 = InvalidArgument）。
- **九階段 consolidation**：`memory.consolidate`（job）＋ begin/commit_reconsolidation 交易；`merge_gate` 閘門。
- **bi-temporal 有效性**：`validity.rs`——transaction time（revision 鏈）與 valid time（historical/current/index 三維）兩個獨立維度；validity 不進入 FSRS。
- **Session**：不可變 turns（`session_append` idempotent）→ `session_commit` 封存 → archive；`session_delete` = tombstone；retention/auto-commit policy。
- **Namespace 與 ACL**：`ukma://` scheme（foreign scheme 以 INVALID_ARGUMENT 拒絕）；ACL（READ/WRITE/MANAGE）；skill/rule 資產。
- **隱私與刪除**：`privacy_upsert/get/activate/scan`（ukma-privacy）；`forget`（policy 授權刪除＋deletion receipt）；`code_link`/`code_unlink`（記憶↔程式碼連結）。
- **LLM 抽取（memory-extraction）**：`extraction_service`・`merge_engine`（Insert/Update/Merge/Skip，相似度閾值 0.92/0.80）・`chat_agent`・`react_extractor`・`reader_model`・`map_reduce_author`／`compile_author`（skill 驅動 LLM 編譯）・`in_place_consolidation`。（**生產路徑誠實註記（OP-C2，2026-12-31）**：in-process pipeline（`ExtractionService`／`ProposalQueue`／`SessionCommitHook`／`BatchMerger`）為 **test-only**；生產抽取唯一路徑為 caller 提交的 `memory.extract`（gateway handler 綁定 `store_extraction`）；`on_session_end` 只 commit session、不抽取——測試鎖定）

### 1.2 規模快照（2026-12-27 實測）

| 量       | 值                                                                                                                                                       |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 註冊操作 | **61**（`memory.*`；全 registry 337 操作中最多的網域；次多為 system 55）                                                                                 |
| Scope    | **11**：`memory:read`・`write`・`review`・`fold`・`consolidate`・`delegate`・`forget`・`session_manage`・`manage`・`procedure_write`・`procedure_review` |
| 註冊事件 | **30**（`memory.*` 封閉集：working/episode/fact/procedure/consolidation/reconsolidation/session/privacy/extraction/history/chat/user_signal 家族）       |
| 記憶層   | 4（Working・Episodic・Semantic・Procedural）                                                                                                             |
| 依賴下游 | `traceability-engine`（L3 內唯一「記憶→追溯」依賴）                                                                                                      |
| 測試     | `crates/memory-domain/tests/` 30 檔（mapi_matrix、w2x 系列 contract tests、golden/）                                                                     |

### 1.3 設計原則

1. **domain 零 LLM**：`memory-domain` 不依賴 LLM；LLM 抽取/合併/編譯全部在 `memory-extraction`，經 port（`ConsolidationPort` 等）由 composition 層接線——未接線時如實降級（lexical／skip），不幻覺。
2. **知識不受 TTL 約束**：domain knowledge（semantic/procedural 中經審核的知識）不參與 memory TTL 或折疊淘汰（repo 指令：Domain knowledge must not be subject to memory TTL or folding）。
3. **沙箱隔離**：Episodic 記錄以 `(tenant, project, session, agent)` 四元組隔離；查詢 ctx 身分必須與 Stored 記錄完全相符（無比對時誠實回空集合，不報錯）。
4. **誠實刪除**：`forget` 為 policy 授權刪除並發 deletion receipt；session delete = tombstone（可審計）。
5. **租戶/專案隔離＋樂觀併發**：所有寫入經 etag CAS 與 idempotency；Outbox 事件審計。
6. **品質組件誠實降級**：rerank／粗排不可執行＝品質退步而非錯誤；search report 如實區分「reranked」「fused」「single-stage」，呼叫者無需猜測。
7. **物理分割≠可見性邊界**：分片只改變位元組位置；fan-out 讀取保證分片 store 與未分片結果一致；語言範圍可見性須顯式過濾，不免費獲得、也不靜默遺失跨分片命中。
8. **晉升 fail-closed**：訓練模型經產品域 ≥200 樣本的具名晉升閘才可替換基線；training 域數字永不作為證據。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Fractal Memory 位於 **L3 網域服務層**（兩個 crate），`Cargo.toml` 實測 `memory-domain` 依賴：

| 依賴                                                            | 用途                                                       |
| --------------------------------------------------------------- | ---------------------------------------------------------- |
| `context-engine`                                                | budget・折疊・eviction/paging・gateway loop（L2-pre）      |
| `embedding-engine`（vector-space・`RerankerPort`・`MlpScorer`） | 重 embed、向量同步、cross-encoder rerank、folding-MLP 打分 |
| `retrieval-engine`                                              | 混合檢索（vector/lexical/graph・RRF）                      |
| `traceability-engine`                                           | DerivationProvenance・追溯銜接（**下游**）                 |
| `storage-ports`                                                 | Metadata/Vector/FullText/Artifact/Outbox ports             |
| `ukma-privacy`・`ukma-crypto`                                   | 隱私政策與 PII・sha256/etag 原語                           |
| `ukma-types`・`ukma-contracts`                                  | 共用 wire 型別與生成契約                                   |
| `flate2`・`ureq`                                                | 壓縮與 HTTP（import_history／遠端來源）                    |

`memory-extraction` 持有 LLM 能力（openai provider feature 由 composition/tools 統一開啟；`LlmRuntime::from_env()` 讀 `~/.ukma/llm.json`）。

### 2.2 架構結構圖

```mermaid
flowchart TB
    GW["ukma-mcp gateway<br/>（驗證鏈後 dispatch 至 handlers）"]

    subgraph MD["memory-domain（L3・零 LLM）"]
        direction TB
        DOM["domain/・fsrs.rs・validity.rs・entropy.rs<br/>MemoryKind・FSRS/TTL・bi-temporal"] --> SVC["service/<br/>lifecycle・knowledge・sessions・namespaces・skills・governance・maintenance…"]
        SVC --> FOLD["fold/page：三級折疊・eviction・分頁"]
        SVC --> SESS["session.rs：不可變 turns・retention"]
        SVC --> NS["namespaces.rs：ukma://・ACL"]
        SVC --> DELE["deletion.rs・poisoning.rs・trust.rs・source_guard.rs"]
        SVC --> COARSE["index.rs：CoarseSpace 256d Matryoshka 粗排（FC-C2）"]
    end

    subgraph ME["memory-extraction（L3・LLM）"]
        direction LR
        EX["extraction_service・react_extractor"] --> MG["merge_engine（0.92/0.80 閾值）"]
        CHAT["chat_agent・reader_model"]
        CONS["consolidation_port・in_place_consolidation"]
        CA["map_reduce_author・compile_author"]
    end

    GW --> SVC
    SVC --> RETR["retrieval-engine（L2b）"]
    SVC --> CTX["context-engine（L2-pre・BaselineScorer・promotion 閘）"]
    SVC --> EE["embedding-engine（L2b・RerankerPort・MlpScorer）"]
    SVC --> TR["traceability-engine（L3・下游）"]
    CONS -.->|LLM port 接線| GW
    SVC --> PORTS["storage-ports（ShardedVectorStore・語言分片 FC-D1）→ storage-router（fail-closed）→ adapters"]
    PORTS --> STORE[("Metadata・Vector・FTS・Artifact・Outbox")]
```

### 2.3 關鍵架構決策

- **一個網域、兩個 crate**：domain 零 LLM（可獨立測試、可無 LLM 部署）；extraction 經 port 注入（`attach_llm_ports`）——這使「有無 LLM」是部署屬性而非代碼分支。
- **折疊 safety gate**：`memory.fold` 需要獨立 `memory:fold` scope（不能由 write 觸及），PRESERVE 層不可折疊。
- **session 敏感性分級**：raw conversation 比衍生記憶更敏感，故 session 管理獨立 `memory:session_manage` scope（不被 `memory:write` 覆蓋）。
- **快取索引與 watcher**：索引 gateway 支援 `--watch` 熱替換；`memory-domain` 的 namespace vector 同步規則：write 重 embed、move 改 uri、remove 刪、copy 兩階段。

---

## 3. 工作流程

### 3.1 活動圖：記憶寫入與召回

```mermaid
flowchart TD
    START(["agent 發起 memory 操作"]) --> VALID["gateway：schema 驗證 → scope（11 個 memory scopes・deny-by-default）→ idempotency → etag CAS"]
    VALID -->|失敗| ERR["錯誤 envelope（封閉錯誤碼集）"]
    VALID -->|寫入| WRITE["領域寫入：append MemoryRevision（revision 鏈）→ embed → vector 同步 → metadata commit"]
    WRITE --> EMIT["emit memory.revision.committed / episode.committed / fact.proposed…"]
    VALID -->|讀取| RETR["混合檢索：embed(query) → vector（兩段式 Matryoshka：256d 粗排 ×4 → 全維重打分，FC-C2）+ lexical + graph proximity"]
    RETR --> RANK["FSRS/TTL 排序加權 → validity 過濾 → budget 截斷 → 多通道融合"]
    RANK --> RR{"reranker 已接線且 rerank≠off？"}
    RR -->|是| RRD["cross-encoder 重排頭部 ≤32（FC-C3）；不可執行＝誠實 skip・融合序保留"]
    RR -->|否| MODE{"embedder 已接線？"}
    RRD --> MODE
    MODE -->|是| SEM["mode: semantic"]
    MODE -->|否| LEX["mode: lexical（誠實標註・不混淆）"]
    EMIT --> RESP["response envelope（data・etag・revision）"]
    SEM --> RESP
    LEX --> RESP
    RESP --> END(["回傳呼叫者"])
```

### 3.2 循序圖：episode 寫入與抽取

```mermaid
sequenceDiagram
    autonumber
    participant AG as Agent（MCP client）
    participant GW as Gateway（ukma-mcp）
    participant MD as memory-domain
    participant EE as embedding-engine
    participant VS as Vector/FTS Index
    participant ME as memory-extraction
    participant OB as Outbox

    AG->>GW: tools/call memory.store_episode（scope: memory:write）
    GW->>MD: store_episode(payload, key_facts)
    MD->>MD: append MemoryRevision（revision 鏈・沙箱四元組）
    MD->>EE: embed(summary + content)
    EE-->>MD: 向量（model stamping）
    MD->>VS: upsert（write 重 embed・同步）
    MD->>OB: emit memory.episode.committed
    MD-->>AG: MemoryRef（id・revision・etag）

    Note over AG,OB: 抽取路徑 — memory.extract（LLM）
    AG->>GW: memory.extract（scope: memory:write）
    GW->>ME: extraction_service（react_extractor・未接線時誠實拒絕）
    ME->>ME: merge_engine：Insert/Update/Merge/Skip（閾值 0.92/0.80）
    ME->>OB: emit memory.extraction.proposed → review 後 memory.extraction.reviewed
    ME-->>AG: 抽取提案（review 經 memory.review_extraction）
```

### 3.3 補充流程

1. **鞏固**：`memory.consolidate`（job・`memory:consolidate` scope）→ 九階段流水線；`begin/commit_reconsolidation` 提供交易式再鞏固；`merge_gate` 是合併閘門。
2. **Session 生命週期**：`session_create`（open_agent_scope 語境）→ 不可變 turns `session_append`（idempotent）→ `session_commit`（封存）→ archive；`session_delete` = tombstone；retention policy 控管 body 可見性。
3. **折疊與分頁**：`memory.fold`（PRESERVE/SUMMARIZE/FOLD 三級）→ `page_out`（emit paged_out）→ `page_in`（emit paged_in）；`evaluate_eviction`（`memory:manage`）產 eviction 計畫。
4. **品質度量與晉升（FC-C1）**：`BaselineScorer` 與 `MlpScorer` 在同一標註樣本集上跑 `measure_quality`（recall@k of referenced items）→ `promotion_decision` 具名閘決定是否替換基線；folding-MLP 以 sha256 digest 釘入 `models/manifest.json`（kind `scorer`・離線 `--from` 安裝・fail-closed）。
5. **語言分片（FC-D1）**：寫入按 `ukma.language` FNV-1a 路由至單一物理分片；查詢 fan-out 合併（結果與未分片一致）；router 對聲明的 shard 數做 fail-closed 驗證（大於實體 `shard_count()` → InvalidArgument）。

---

## 4. 資料模型

### 4.1 核心實體 ERD

```mermaid
erDiagram
    SESSION ||--o{ TURN : "contains（不可變 turns）"
    SESSION ||--o{ MEMORY_ITEM : "working scope"
    MEMORY_ITEM ||--|{ MEMORY_REVISION : "append-only revision 鏈"
    MEMORY_ITEM ||--o| EPISODE : "episodic 載荷"
    MEMORY_ITEM ||--o{ DERIVATION_PROVENANCE : "produced target"

    SESSION {
        string session_id PK
        string state "active・archived・deleted(tombstone)"
        u32 turn_count
        u32 archived_through
        string etag
    }
    TURN {
        u32 index PK
        string role
        string text "retention 控管・可 redacted"
    }
    MEMORY_ITEM {
        string id PK
        string kind "working・episodic・semantic・procedural"
        string scope "tenant/project/session/agent 沙箱"
        bool tombstoned
        u32 fold_level
        string verification_state
        string fsrs "S・D・TTL（72h/2^d）"
        array translations "review 核准譯本・入索引"
        array user_signals "MAPI-54 append-only 回饋"
    }
    MEMORY_REVISION {
        string etag PK
        string summary
        string content
        u32 revision
        string created_at "transaction time"
        string superseded_at
    }
    EPISODE {
        string episode_id PK
        array key_facts
        string ts
    }
    DERIVATION_PROVENANCE {
        string derivation_id PK
        string method "extract・compile・derive・merge"
        float confidence
        string source_hash
        string producer
    }
```

### 4.2 關鍵模型規則

- **記憶沙箱**：Episodic 記錄以 `(tenant, project, session, agent)` 四元組隔離；search ctx 的 `session_id`/`agent_id` 必須與 Stored 記錄**完全相符**——`None`-identity ctx 找不到 `Some("s1")` 的記錄（靜默回空集合，不是錯誤）。
- **租戶/專案 scope 隔離（RM-B1..B5，2026-12-31）**：idempotency key 統一於單一投影點 `OpContext::to_request_context()` 投出 `tenant␟project␟key`；儲存隔離經 `storage_ports::scope_key` 的**正規 6 段鍵** `tenant␟project␟repo␟workspace␟agent␟session`（U+1F 分隔符，單一契約函式），legacy 2/3 段舊行於 open 時 rekey（sqlite `UPDATE OR IGNORE`；postgres `INSERT…ON CONFLICT DO NOTHING`＋`DELETE`；mysql `INSERT IGNORE`＋`DELETE`）；`begin_turn`／token 計數以 `(tenant, project)` 為界（簽名 `(ctx, session_id, agent_id)`）。
- **key_facts 寫入遮罩（RM-B4）**：`store_episode` 的 `key_facts` 與 summary 同一 `mask_on_write` 遮罩；遮罩失敗 → 整筆記錄拒絕（不半寫）；遮罩後值進入 fingerprint/revision。Fact 讀取 scope 限定（`scoped_facts`）：foreign tenant id 回 `NOT_FOUND`（不洩漏存在性）；`verify_fact` 跨 scope 回 `CROSS_SCOPE_DENIED`（handler 映射為 `NOT_FOUND`）。
- **Revision 鏈**：`MemoryRevision` append-only；bi-temporal：transaction time（`created_at`→`superseded_at`）與 valid time（`ValidityVector`：historical/current/index）為獨立維度；validity 不進入 FSRS。
- **etag**：所有寫入操作 etag CAS（`ETAG_MISMATCH` 拒絕）；`recall_policy_set` 的 etag 為可選守衛（registry 宣告 `not_applicable`——fresh deployment 上初始 etag 不可發現，宣告與服務語意以 pinned tests 為準）。
- **Namespace**：自有 `ukma://` scheme；foreign scheme（如 `viking://`）INVALID_ARGUMENT 拒絕（golden test 鎖定）；vector 同步四規則（write/move/remove/copy）。
- **兩段式檢索不變量（FC-C2）**：粗排（256d）只產候選短名單，最終分數一律全維重打分；粗空間僅在較小的已註冊 Matryoshka 維度存在時建立，退化（零前綴）向量留在 fine-only（誠實，不強湊粗排）。
- **譯本與訊號**：translation 經 `review_extraction` 核准後才可被檢索，永不取代原文；`user_signals` append-only，永不改寫內容、驗證或 ACL。
- **分片路由（FC-D1）**：`ukma.language` → FNV-1a mod `shard_count`；無語言訊號 → shard 0（確定性落位，非隨機、非全分片）；`shard_count()` 是物理事實，宣告超過即拒。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（61 操作）

每操作在 `contracts/api/operation-registry.yaml` 攜帶 15 欄位；fixtures 為 `contracts/fixtures/v1/memory.<op>/`。

**Working／Episodic（write/read）**：`open_agent_scope`・`close_agent_scope`（`memory:delegate`）・`put_working_block`・`list_working_blocks`・`remove_working_block`・`store_episode`・`remember`・`page_out`・`page_in`。

**檢索與視圖（`memory:read`）**：`search`・`retrieve`・`context`・`list`・`stats`・`diff`・`find_conflicts`・`get_budget`・`chat`・`compile_context`・`layers`・`session_get`・`session_list`。`search` 的 `MemoryQuery` wire 可選欄位含 `rerank`（`auto`／`off`——`off` 同時跳過向量通道與 rerank，ADR-071）、`tenant_wide`（MAPI-31 顯式放寬沙箱至 tenant/project）、`plan`、`namespaces`、`language`、`min_trust`、`after`／`before`。

**Revision 與回饋**：`update_revision`（write——append-only revision・etag 鏈）・`user_signal_record`（write——MAPI-54 §3.5 明確使用者回饋；emit `memory.user_signal.recorded` 審計事件，封閉 payload `{operation_id, memory_id, signal}`——自由文本 note 留在 item 上，永不進 outbox）。

**Semantic facts**：`propose_fact`（write）→ `verify_fact`（`memory:review`）・`validity_set`（review）・`find_conflicts`・`forget`（`memory:forget`）。

**Procedural／skill／rule**：`register_procedure_candidate`・`record_procedure_outcome`・`skill_register`（`memory:procedure_write`）・`review_procedure`（`memory:procedure_review`）・`skill_list/get/find/validate/audit`（read）・`rule_compile`（`memory:manage`）・`rule_search`（read）。

**折疊／淘汰／鞏固**：`fold`（`memory:fold`）・`evaluate_eviction`・`recall_policy_set`・`rule_compile`（`memory:manage`）・`merge_gate`・`consolidate`（`memory:consolidate`）・`get_consolidation_job`・`begin_reconsolidation`・`commit_reconsolidation`（write）。

**Session**：`session_append`・`session_commit`（write）・`session_delete`・`session_auto_commit_policy_set`（`memory:session_manage`）・`import_history`（write）。

**隱私與連結**：`privacy_upsert/activate`（write）・`privacy_get/scan`（read）・`code_link`（write）・`code_unlink`（`memory:forget`）・`extract`・`review_extraction`・`refresh_summary`（write）。（`code_link`／`code_unlink` 屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`；2026-12-31 wire 語意已核准）

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證 → scope 授權（11 scopes・deny-by-default）→ precondition → idempotency（寫入 required）→ etag CAS → handler。

### 5.3 錯誤契約

適用碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`IDEMPOTENCY_CONFLICT`・`RESOURCE_LIMIT`・`CAPABILITY_UNAVAILABLE`（LLM/embedder 未接線・PENDING op）・`INTERNAL`。

**鎖中毒恢復（OP-A1..A3，2026-12-31）**：`memory-domain` 的鎖取得一律經 `ukma_types::lock::lock_recover`（recover-and-count 語意；`MemoryService::recovered_lock_count()` 供查詢）；gateway `dispatch` 比對 `poison_recovered_count()` 差額並推送 `POISON_RECOVERED` 至 response `warnings`（不新增 wire 欄位）。

### 5.4 事件契約（30 個封閉事件）

家族：`memory.working.{updated,removed}`・`memory.episode.committed`・`memory.fact.{proposed,reviewed}`・`memory.procedure.{candidate,reviewed,outcome}`・`memory.{folded,paged_out,paged_in,eviction.planned,revision.committed,deleted}`・`memory.consolidation.accepted`・`memory.reconsolidation.{opened,committed}`・`memory.scope.{opened,closed}`・`memory.session.{committed,archived,deleted}`・`memory.{extraction.proposed,extraction.reviewed,summary.refreshed,privacy.updated,history.imported,chat.turn,derivation.recorded}`・`memory.user_signal.recorded`。投遞：at-least-once・OutboxPort・封閉 payload schema；`outbox_failure` 測試鎖定失敗路徑。

**讀取路徑不寫 outbox（經測試鎖定的網域慣例）**：read-only 操作（registry `events: []`）不產生事件——審計軌跡只來自狀態變更，永不來自讀取本身（`w26_memory_diff_audit` 測試鎖定：prospective 讀取 enqueue 為零）。因此上位規格 §3.2 時序圖中的 `memory.searched`／`memory.stored` 為早期設計名義：封閉集以 registry 為準（寫入路徑的對應事件為 `memory.episode.committed` 等；檢索無事件）；曾存在的 `contracts/events/memory.searched/` 未註冊目錄已於 2026-12-27 移除（never-registered 草稿，與讀取路徑慣例矛盾，零引用）。

### 5.5 版本與閘門

`api_major: 1`・`SCHEMA_CLOSED`；`mapi_matrix` 測試為操作矩陣 ratchet；contract-check 鎖定 counts 與投影；新增操作須走完整註冊流程。

### 5.6 部署基線（out-of-the-box defaults）

出廠部署的默認立場（皆為部署決策、非代碼分支）：

- **向量儲存**：默認單一 store（`shard_count=1` 物理事實）；`ShardedVectorStore` 為可用適配器，router 對超過實體的宣告 fail-closed（InvalidArgument）。分片不改變默認部署——需要多分片時由部署方顯式組裝。
- **Reranker**：默認不接線（融合序即終序）；`UKMA_RERANKER_MODEL` 顯式 opt-in，set-but-unloadable 為啟動錯誤而非靜默降級。
- **折疊評分**：默認 `BaselineScorer`（啟發式基線）；訓練模型（`MlpScorer`）只有通過產品域 ≥200 樣本的 `promotion_decision` 具名閘才可替換——基線留任是誠實預設。
- **LLM 抽取**：未接線時如實降級／具名拒絕（`CAPABILITY_UNAVAILABLE`），不幻覺。

---

## 6. 使用者介面（User Interface）

- **VS Code 擴充**：唯讀查詢面板的「記憶」分頁（`memory.*` 唯讀 op 白名單成員）；交叉搜尋的 memory 扇面（`memory.search`，wire 必需欄位 detail/kinds/max_results/max_tokens/query）。
- **Web Studio**：記憶瀏覽、etag 編輯、revision diff、extraction review 表單（`review_extraction`）、generic op panel。
- **CLI**：`ukma call memory.<op>`（逃逸閘）；`llm-setup` 精靈寫 `~/.ukma/llm.json`（抽取/編譯的 LLM 來源）。
- **bootstrap inject**：`service/bootstrap.rs`＋`w215_bootstrap_inject` 測試——session 開始時注視 budget 內的記憶摘要進 agent context。

---

## 7. 應用程式介面（Application Interface）

| 表面  | 進入點                   | memory 網域投影                                                          |
| ----- | ------------------------ | ------------------------------------------------------------------------ |
| MCP   | `ukma --mcp`             | 61 tools 之 1:1 投影                                                     |
| HTTP  | `apps/ukma-server`       | `POST /api/v1/memory/<op>`；`/api/v1/llm/chat/stream`（SSE，chat_agent） |
| CLI   | `ukma call`・`llm-setup` | 逃逸閘＋LLM 設定                                                         |
| N-API | `ukma-napi`              | 宿主內嵌記憶操作（plain fns 薄包装）                                     |
| SDK   | go/python/typescript     | 與 registry 同步生成的 client                                            |

不變量：所有表面共用 gateway 驗證鏈；`memory.chat` 為讀取面操作但觸發 LLM（未接線時 `CAPABILITY_UNAVAILABLE` 誠實拒絕）。

---

## 8. 元件與功能清單

### 8.1 `crates/memory-domain/src/`

| 模組                                                                          | 職責                                                                                                                                                                              |
| ----------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `domain/`・`fsrs.rs`・`validity.rs`・`entropy.rs`                             | 型別・FSRS・bi-temporal・熵觸發                                                                                                                                                   |
| `episodic.rs`・`semantic.rs`・`procedures.rs`・`facts.rs`                     | 四層載荷                                                                                                                                                                          |
| `session.rs`・`time.rs`                                                       | session/turn・時間模型                                                                                                                                                            |
| `consolidation.rs`・`reconsolidation.rs`・`jobs.rs`                           | 九階段鞏固・再鞏固・job                                                                                                                                                           |
| `search.rs`・`query_plan.rs`・`index.rs`・`summary.rs`                        | 檢索・查詢規劃・索引（含 CoarseSpace 兩段式粗排，FC-C2）・摘要                                                                                                                    |
| `deletion.rs`・`poisoning.rs`・`trust.rs`・`source_guard.rs`・`extraction.rs` | 刪除/中毒/信任/來源守衛                                                                                                                                                           |
| `language.rs`・`scope.rs`・`compile.rs`・`code_link_bridge.rs`                | 語言（含 shard 路由，FC-D1）・scope・compile・程式碼連結                                                                                                                          |
| `skill.rs`・`skill_source.rs`・`persistence.rs`・`domain_privacy.rs`          | skill 資產・持久化・隱私                                                                                                                                                          |
| `service/`（16 檔）                                                           | `bootstrap`・`gateway`・`governance`・`import_history`・`knowledge`・`lifecycle`・`live`・`maintenance`・`namespaces`・`peers`・`search_ops`・`sessions`・`skills`・`snapshot` 等 |

### 8.2 `crates/memory-extraction/src/`

| 模組                                                                                      | 職責                                       |
| ----------------------------------------------------------------------------------------- | ------------------------------------------ |
| `extraction_service.rs`・`react_extractor.rs`・`planner.rs`・`proposal_queue.rs`          | LLM 抽取管線                               |
| `merge_engine.rs`・`batch_merger.rs`                                                      | Insert/Update/Merge/Skip（0.92/0.80 閾值） |
| `chat_agent.rs`・`reader_model.rs`                                                        | chat／閱讀模型                             |
| `consolidation_port.rs`・`consolidation_bridge.rs`・`in_place_consolidation.rs`           | 鞏固 port（composition 接線點）            |
| `map_reduce_author.rs`・`compile_author.rs`・`compile_llm_policy.rs`・`model_compiler.rs` | skill 驅動編譯                             |
| `agent_hook.rs`・`session_hook.rs`・`memory_schema.rs`                                    | hook 接線・schema                          |

### 8.3 測試（`crates/memory-domain/tests/`，30 檔）

`mapi_matrix`・`p5_contracts`・`p6_matrix`・`architecture`・`compile_context`・`episode_lifecycle_e2e`・`extraction`・`gap_closure`・`golden/`・`layers_contract`・`maintenance`・`outbox_failure`・`retrieval_v2`・`retrieve_plan`・`scale_contract`・`skills`・`summaries`・`tenant_wide`・`w23_bitemporal_validity`・`w25_semantic_processor`・`w26_memory_diff_audit`・`w27_merge_gate`・`w28_recall_policy`・`w29_remember`・`w210_session_auto_commit_policy`・`w211_acl`・`w212_render_path_vars`・`w213_glob`・`w214_rule_search`・`w215_bootstrap_inject`。

---

## 9. 目錄結構

```
crates/
├── memory-domain/
│   ├── Cargo.toml            # 零 LLM；依賴 context/embedding/retrieval/traceability/privacy/crypto
│   ├── src/
│   │   ├── lib.rs・domain/・fsrs.rs・validity.rs・entropy.rs・consolidation.rs…
│   │   └── service/          # 16 個服務模組
│   └── tests/                # 30 個 contract/e2e 測試檔
└── memory-extraction/
    ├── src/                  # LLM 抽取・merge・chat・compile（18 個模組）
    └── （測試經 memory-domain tests 與 gateway 測試覆蓋）
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                            | 說明                                                               |
| --------------------------------------------------------------------- | ------------------------------------------------------------------ |
| `contracts/api/operation-registry.yaml`（`memory.*` 61 條）           | 操作契約權威                                                       |
| `contracts/api/scope-registry.yaml`（11 個 memory scopes）            | scope 定義                                                         |
| `contracts/events/memory.*/`                                          | 29 個事件的 payload schema                                         |
| `crates/memory-domain/src/fsrs.rs`・`consolidation.rs`・`validity.rs` | FSRS・九階段鞏固・bi-temporal                                      |
| `crates/memory-domain/src/service/namespaces.rs`                      | `ukma://` namespace 服務（ACL・vector 同步）                       |
| `crates/memory-domain/src/domain/sessions.rs`                         | Session/Turn wire 型                                               |
| `crates/memory-extraction/src/merge_engine.rs`                        | 合併引擎（閾值 0.92/0.80）                                         |
| `crates/memory-extraction/src/consolidation_port.rs`                  | LLM 鞏固 port（composition 接線點）                                |
| `crates/context-engine/src/gateway_loop.rs`                           | budget／折疊／gateway 編排（下游共用）                             |
| `crates/context-engine/src/scorer.rs`                                 | `BaselineScorer`・`measure_quality`・`promotion_decision`（FC-C1） |
| `crates/embedding-engine/src/mlp_scorer.rs`                           | `MlpScorer`（folding-MLP 22 維，FC-C1）                            |
| `crates/embedding-engine/src/onnx_runtime/cross_encoder.rs`           | `RealOnnxReranker`（FC-C3）                                        |
| `crates/storage-ports/src/sharding.rs`                                | `language_shard` 路由契約・`ShardedVectorStore`（FC-D1）           |
| `docs/fractal-memory-architecture.md`                                 | FMA v3.0 設計提案（設計背景・非權威）                              |

---

## 11. 網域專章：碎形隔離、信任與多語言

FMA v3.0（`docs/fractal-memory-architecture.md`）的設計要點與其間實作對應：

1. **碎形隔離（P1）**：`open/close_agent_scope`（`memory:delegate`）開啟衰減的 sub-agent scope；子代理僅回傳折疊結果（`fold` 三級）；容量/TTL 隨深度縮放（`B(d)`・`TTL(d)` 公式為設計目標，實作以 scope＋TTL 參數承載）。
2. **信任隨深度衰減（P4）**：`trust.rs`＋`poisoning.rs`——來源可信度與中毒防護；`source_guard.rs` 復用 code 域的遠端來源守衛（D6）。
3. **多語言記憶**：`language.rs` 語言感知（2027-01-01 ML-A1／A2：查詢語言偵測接進搜尋路徑——`decided_query_language`；標籤正規化只做浅正規化、無前綴匹配）；BGE-M3 統一向量空間由 embedding-engine profiles 承載（4 個 embedder profiles）；per-language shard 有路由契約、物理分割與**生產者實作**（`storage-ports::sharding`：FNV-1a 路由・`ShardedVectorStore`・`DEFAULT_LANGUAGE_SHARD_COUNT=4`，FC-D1；ML-C2：`ukma.language` 只在 decided 偵測時寫入、undetermined → 無 key → shard 0）。
4. **檢索驅動儲存（P3）與 context 防爆（#3）**：eviction 計畫（`evaluate_eviction`）與 budget 組裝（`get_budget`・`compile_context`）為目前實作面；RL 淘汰等 FMA 提案屬設計背景。
5. **實作 vs 提案的界線**：FMA 文件的 MLP 重要性評分已實作——啟發式基線（`BaselineScorer`）與訓練模型槽（`MlpScorer`）＋產品域晉升閘（`measure_quality`・`promotion_decision`，FC-C1）；RL 淘汰、PPO 回饋仍未實作。本文件以 operation registry 與 `memory-domain` 源碼為準。

---

## 附錄：權威與過時聲明

- 本文件的數字為 2026-12-27 實測（operation registry `memory.*` 61 條、scope registry 11 個 memory scopes、event registry 30 個 memory 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- `docs/fractal-memory-architecture.md`（FMA v3.0）是**詳細設計提案**（狀態：提案），其演算法選型與參數表非現行契約；實作以其引用的 operation registry 為準。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；通用契約（驗證鏈、錯誤集、事件投遞）不在本文件重複。
