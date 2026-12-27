# Fractal Memory 規格書（Fractal Memory Domain Specification）

| 項目         | 內容                                                                                                                    |
| ------------ | ----------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-27 依程式碼實作掃描撰寫；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`）                               |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                    |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                       |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格）；設計背景：`docs/fractal-memory-architecture.md`（FMA v3.0 詳細設計提案） |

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
- **折疊與 budget**：三級折疊（PRESERVE／SUMMARIZE／FOLD）＋ safety preserve gate（`memory.fold`・`memory:fold` scope）；context budget（`get_budget`・`compile_context`）由 `context-engine`（B_eff=min(C_usable,131072)）承載。
- **九階段 consolidation**：`memory.consolidate`（job）＋ begin/commit_reconsolidation 交易；`merge_gate` 閘門。
- **bi-temporal 有效性**：`validity.rs`——transaction time（revision 鏈）與 valid time（historical/current/index 三維）兩個獨立維度；validity 不進入 FSRS。
- **Session**：不可變 turns（`session_append` idempotent）→ `session_commit` 封存 → archive；`session_delete` = tombstone；retention/auto-commit policy。
- **Namespace 與 ACL**：`ukma://` scheme（foreign scheme 以 INVALID_ARGUMENT 拒絕）；ACL（READ/WRITE/MANAGE）；skill/rule 資產。
- **隱私與刪除**：`privacy_upsert/get/activate/scan`（ukma-privacy）；`forget`（policy 授權刪除＋deletion receipt）；`code_link`/`code_unlink`（記憶↔程式碼連結）。
- **LLM 抽取（memory-extraction）**：`extraction_service`・`merge_engine`（Insert/Update/Merge/Skip，相似度閾值 0.92/0.80）・`chat_agent`・`react_extractor`・`reader_model`・`map_reduce_author`／`compile_author`（skill 驅動 LLM 編譯）・`in_place_consolidation`。

### 1.2 規模快照（2026-12-27 實測）

| 量       | 值                                                                                                                                                       |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 註冊操作 | **60**（`memory.*`；17 網域中操作數第二）                                                                                                                |
| Scope    | **11**：`memory:read`・`write`・`review`・`fold`・`consolidate`・`delegate`・`forget`・`session_manage`・`manage`・`procedure_write`・`procedure_review` |
| 註冊事件 | **29**（`memory.*` 封閉集：working/episode/fact/procedure/consolidation/reconsolidation/session/privacy/extraction/history/chat 家族）                   |
| 記憶層   | 4（Working・Episodic・Semantic・Procedural）                                                                                                             |
| 依賴下游 | `traceability-engine`（L3 內唯一「記憶→追溯」依賴）                                                                                                      |
| 測試     | `crates/memory-domain/tests/` 30 檔（mapi_matrix、w2x 系列 contract tests、golden/）                                                                     |

### 1.3 設計原則

1. **domain 零 LLM**：`memory-domain` 不依賴 LLM；LLM 抽取/合併/編譯全部在 `memory-extraction`，經 port（`ConsolidationPort` 等）由 composition 層接線——未接線時如實降級（lexical／skip），不幻覺。
2. **知識不受 TTL 約束**：domain knowledge（semantic/procedural 中經審核的知識）不參與 memory TTL 或折疊淘汰（repo 指令：Domain knowledge must not be subject to memory TTL or folding）。
3. **沙箱隔離**：Episodic 記錄以 `(tenant, project, session, agent)` 四元組隔離；查詢 ctx 身分必須與Stored 記錄完全相符（無比對時誠實回空集合，不報錯）。
4. **誠實刪除**：`forget` 為 policy 授權刪除並發 deletion receipt；session delete = tombstone（可審計）。
5. **租戶/專案隔離＋樂觀併發**：所有寫入經 etag CAS 與 idempotency；Outbox 事件審計。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Fractal Memory 位於 **L3 網域服務層**（兩個 crate），`Cargo.toml` 實測 `memory-domain` 依賴：

| 依賴                               | 用途                                                  |
| ---------------------------------- | ----------------------------------------------------- |
| `context-engine`                   | budget・折疊・eviction/paging・gateway loop（L2-pre） |
| `embedding-engine`（vector-space） | 重 embed 與向量同步                                   |
| `retrieval-engine`                 | 混合檢索（vector/lexical/graph・RRF）                 |
| `traceability-engine`              | DerivationProvenance・追溯銜接（**下游**）            |
| `storage-ports`                    | Metadata/Vector/FullText/Artifact/Outbox ports        |
| `ukma-privacy`・`ukma-crypto`      | 隱私政策與 PII・sha256/etag 原語                      |
| `ukma-types`・`ukma-contracts`     | 共用 wire 型別與生成契約                              |
| `flate2`・`ureq`                   | 壓縮與 HTTP（import_history／遠端來源）               |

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
    SVC --> CTX["context-engine（L2-pre）"]
    SVC --> EE["embedding-engine（L2b）"]
    SVC --> TR["traceability-engine（L3・下游）"]
    CONS -.->|LLM port 接線| GW
    SVC --> PORTS["storage-ports → storage-router（fail-closed）→ adapters"]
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
    VALID -->|讀取| RETR["混合檢索：embed(query) → vector + lexical + graph proximity"]
    RETR --> RANK["FSRS/TTL 排序加權 → validity 過濾 → budget 截斷"]
    RANK --> MODE{"embedder 已接線？"}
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

- **記憶沙箱**：Episodic 記錄以 `(tenant, project, session, agent)` 四元組隔離；search ctx 的 `session_id`/`agent_id` 必須與Stored 記錄**完全相符**——`None`-identity ctx 找不到 `Some("s1")` 的記錄（靜默回空集合，不是錯誤）。
- **Revision 鏈**：`MemoryRevision` append-only；bi-temporal：transaction time（`created_at`→`superseded_at`）與 valid time（`ValidityVector`：historical/current/index）為獨立維度；validity 不進入 FSRS。
- **etag**：所有寫入操作 etag CAS（`ETAG_MISMATCH` 拒絕）；`recall_policy_set` 的 etag 為可選守衛（registry 宣告 `not_applicable`——fresh deployment 上初始 etag 不可發現，宣告與服務語意以 pinned tests 為準）。
- **Namespace**：自有 `ukma://` scheme；foreign scheme（如 `viking://`）INVALID_ARGUMENT 拒絕（golden test 鎖定）；vector 同步四規則（write/move/remove/copy）。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（60 操作）

每操作在 `contracts/api/operation-registry.yaml` 携带 15 欄位；fixtures 為 `contracts/fixtures/v1/memory.<op>/`。

**Working／Episodic（write/read）**：`open_agent_scope`・`close_agent_scope`（`memory:delegate`）・`put_working_block`・`list_working_blocks`・`remove_working_block`・`store_episode`・`remember`・`page_out`・`page_in`。

**檢索與視圖（`memory:read`）**：`search`・`retrieve`・`context`・`list`・`stats`・`diff`・`find_conflicts`・`get_budget`・`chat`・`compile_context`・`layers`・`session_get`・`session_list`。

**Semantic facts**：`propose_fact`（write）→ `verify_fact`（`memory:review`）・`validity_set`（review）・`find_conflicts`・`forget`（`memory:forget`）。

**Procedural／skill／rule**：`register_procedure_candidate`・`record_procedure_outcome`・`skill_register`（`memory:procedure_write`）・`review_procedure`（`memory:procedure_review`）・`skill_list/get/find/validate/audit`（read）・`rule_compile`（`memory:manage`）・`rule_search`（read）。

**折疊／淘汰／鞏固**：`fold`（`memory:fold`）・`evaluate_eviction`・`recall_policy_set`・`rule_compile`（`memory:manage`）・`merge_gate`・`consolidate`（`memory:consolidate`）・`get_consolidation_job`・`begin_reconsolidation`・`commit_reconsolidation`（write）。

**Session**：`session_append`・`session_commit`（write）・`session_delete`・`session_auto_commit_policy_set`（`memory:session_manage`）・`import_history`（write）。

**隱私與連結**：`privacy_upsert/activate`（write）・`privacy_get/scan`（read）・`code_link`（write）・`code_unlink`（`memory:forget`）・`extract`・`review_extraction`・`refresh_summary`（write）。

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證 → scope 授權（11 scopes・deny-by-default）→ precondition → idempotency（寫入 required）→ etag CAS → handler。

### 5.3 錯誤契約

適用碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`IDEMPOTENCY_CONFLICT`・`RESOURCE_LIMIT`・`CAPABILITY_UNAVAILABLE`（LLM/embedder 未接線）・`INTERNAL`。

### 5.4 事件契約（29 個封閉事件）

家族：`memory.working.{updated,removed}`・`memory.episode.committed`・`memory.fact.{proposed,reviewed}`・`memory.procedure.{candidate,reviewed,outcome}`・`memory.{folded,paged_out,paged_in,eviction.planned,revision.committed,deleted}`・`memory.consolidation.accepted`・`memory.reconsolidation.{opened,committed}`・`memory.scope.{opened,closed}`・`memory.session.{committed,archived,deleted}`・`memory.{extraction.proposed,extraction.reviewed,summary.refreshed,privacy.updated,history.imported,chat.turn,derivation.recorded}`。投遞：at-least-once・OutboxPort・封閉 payload schema；`outbox_failure` 測試鎖定失敗路徑。

### 5.5 版本與闸門

`api_major: 1`・`SCHEMA_CLOSED`；`mapi_matrix` 測試為操作矩陣 ratchet；contract-check 锁定 counts 與投影；新增操作須走完整註冊流程。

---

## 6. 使用者介面（User Interface）

- **VS Code 擴充**：唯讀查詢面板的「記憶」分頁（`memory.*` 唯讀 op 白名單成員）；交叉搜尋的 memory 扇面（`memory.search`，wire 必需欄位 detail/kinds/max_results/max_tokens/query）。
- **Web Studio**：記憶浏览、etag 編輯、revision diff、extraction review 表單（`review_extraction`）、generic op panel。
- **CLI**：`ukma call memory.<op>`（逃逸閘）；`llm-setup` 精靈寫 `~/.ukma/llm.json`（抽取/編譯的 LLM 來源）。
- **bootstrap inject**：`service/bootstrap.rs`＋`w215_bootstrap_inject` 測試——session 開始時注視 budget 內的記憶摘要進 agent context。

---

## 7. 應用程式介面（Application Interface）

| 表面  | 進入點                   | memory 網域投影                                                          |
| ----- | ------------------------ | ------------------------------------------------------------------------ |
| MCP   | `ukma --mcp`             | 60 tools 之 1:1 投影                                                     |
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
| `search.rs`・`query_plan.rs`・`index.rs`・`summary.rs`                        | 檢索・查詢規劃・索引・摘要                                                                                                                                                        |
| `deletion.rs`・`poisoning.rs`・`trust.rs`・`source_guard.rs`・`extraction.rs` | 刪除/中毒/信任/來源守衛                                                                                                                                                           |
| `language.rs`・`scope.rs`・`compile.rs`・`code_link_bridge.rs`                | 語言・scope・compile・程式碼連結                                                                                                                                                  |
| `skill.rs`・`skill_source.rs`・`persistence.rs`・`domain_privacy.rs`          | skill 資產・持久化・隱私                                                                                                                                                          |
| `service/`（16 檔）                                                           | `bootstrap`・`gateway`・`governance`・`import_history`・`knowledge`・`lifecycle`・`live`・`maintenance`・`namespaces`・`peers`・`search_ops`・`sessions`・`skills`・`snapshot` 等 |

### 8.2 `crates/memory-extraction/src/`

| 模組                                                                                      | 職責                                       |
| ----------------------------------------------------------------------------------------- | ------------------------------------------ |
| `extraction_service.rs`・`react_extractor.rs`・`planner.rs`・`proposal_queue.rs`          | LLM 抽取管線                               |
| `merge_engine.rs`・`batch_merger.rs`                                                      | Insert/Update/Merge/Skip（0.92/0.80 閾值） |
| `chat_agent.rs`・`reader_model.rs`                                                        | chat／阅读模型                             |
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

| 檔案／路徑                                                            | 說明                                         |
| --------------------------------------------------------------------- | -------------------------------------------- |
| `contracts/api/operation-registry.yaml`（`memory.*` 60 條）           | 操作契約权威                                 |
| `contracts/api/scope-registry.yaml`（11 個 memory scopes）            | scope 定义                                   |
| `contracts/events/memory.*/`                                          | 29 個事件的 payload schema                   |
| `crates/memory-domain/src/fsrs.rs`・`consolidation.rs`・`validity.rs` | FSRS・九階段鞏固・bi-temporal                |
| `crates/memory-domain/src/service/namespaces.rs`                      | `ukma://` namespace 服務（ACL・vector 同步） |
| `crates/memory-domain/src/domain/sessions.rs`                         | Session/Turn wire 型                         |
| `crates/memory-extraction/src/merge_engine.rs`                        | 合併引擎（閾值 0.92/0.80）                   |
| `crates/memory-extraction/src/consolidation_port.rs`                  | LLM 鞏固 port（composition 接線點）          |
| `crates/context-engine/src/gateway_loop.rs`                           | budget／折疊／gateway 編排（下游共用）       |
| `docs/fractal-memory-architecture.md`                                 | FMA v3.0 設計提案（設計背景・非權威）        |

---

## 11. 網域專章：碎形隔離、信任與多語言

FMA v3.0（`docs/fractal-memory-architecture.md`）的設計要點與其間實作對應：

1. **碎形隔離（P1）**：`open/close_agent_scope`（`memory:delegate`）開啟衰減的 sub-agent scope；子代理僅回傳折疊結果（`fold` 三級）；容量/TTL 隨深度縮放（`B(d)`・`TTL(d)` 公式為設計目標，實作以 scope＋TTL 參數承載）。
2. **信任隨深度衰減（P4）**：`trust.rs`＋`poisoning.rs`——來源可信度與中毒防護；`source_guard.rs` 复用 code 域的遠端來源守衛（D6）。
3. **多語言記憶**：`language.rs` 語言感知；BGE-M3 統一向量空間與 per-language shard 為 FMA 設計目標，實作以 embedding-engine profiles 承載（4 個 embedder profiles）。
4. **檢索驅動儲存（P3）與 context 防爆（#3）**：eviction 計畫（`evaluate_eviction`）與 budget 組裝（`get_budget`・`compile_context`）為目前實作面；RL 淘汰等 FMA 提案屬設計背景。
5. **實作 vs 提案的界線**：FMA 文件中的 RL 淘汰、MLP 重要性評分、PPO 回饋等未實作；本文件以 operation registry 與 `memory-domain` 源码為準。

---

## 附錄：權威與過時声明

- 本文件的數字為 2026-12-27 實測（operation registry `memory.*` 60 條、scope registry 11 個 memory scopes、event registry 29 個 memory 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- `docs/fractal-memory-architecture.md`（FMA v3.0）是**詳細設計提案**（狀態：提案），其演算法選型與參數表非現行契約；實作以其引用的 operation registry 為準。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；通用契約（驗證鏈、錯誤集、事件投遞）不在本文件重複。
