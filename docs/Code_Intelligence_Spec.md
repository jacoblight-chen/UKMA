# Code Intelligence 規格書（Code Intelligence Domain Specification）

| 項目         | 內容                                                                                                                             |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-27 程式碼實作掃描為基線；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`） |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                             |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                                |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格）                                                                                    |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為 Code Intelligence 網域的系统性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。

---

## 1. 系統說明

**Code Intelligence** 是 UKMA 的程式碼知識網域（L3 網域服務層，crate：`crates/code-intelligence`）。它以 tree-sitter 多語言解析為基底，將程式碼仓库索引為 **Symbol／CodeEdge 圖譜**，並讓 AI agent 以結構化查詢（符號、呼叫、匯入、實作、影響面）取代 grep/glob/read 式的盲搜。它是四大網域中依賴高度最高的網域。

### 1.1 核心能力

- **多語言解析**：38 語言註冊表（37 個 tree-sitter 語法，版本鎖定了 CodeGraph 上游基線 S2-rust；tree-sitter 0.25.10）＋誠實支援等級（honest support levels）；`code.parse_file` 單檔解析、`code.index_files`／`code.index_directory` 批量入庫。
- **圖譜查詢**：`code.get_symbol`・`find_symbols`・`find_references`・`query_callers`・`query_callees`・`query_dependencies`・`find_implementors`・`find_importers`・`find_by_imports`・`find_by_signature`・`traverse`・`get_detailed_symbol`。
- **分析**：影響面（`analyze_impact`・`affected_cross_tier`・`parameter_flow`・`control_flow`）、死碼（`dead_code`・`find_dead_imports`）、環繞依賴（`find_circular_deps`）、複雜度（`analyze_complexity`）、熱點路徑（`find_hot_paths`）、入口點（`find_entry_points`）、變更分類（`change_classify`）。
- **上下文組裝**：唯讀的 `get_read_context`／`get_ai_context`／`get_curated_context`／`get_edit_context`／`get_module_summary`／`list_routes`／`list_file_tree`；檢索走 `retrieval-engine`（RRF 融合）＋ `context-engine` budget。
- **Git 歷史挖掘**：`mining_history`・`mining_history_file`・`search_git_history`・`compare_revisions`・`branch_rescan`・`pr_context`／`pr_review_workflow`。
- **Synthesis passes（tri-stream 移植）**：B2 = colbymchenry/codegraph（MIT）19/19 slices；C2 = volcengine/OpenViking（AGPL-3.0）clean-room design port 6/6；`tristream.rs`＋`copy_detection.rs`（複製偵測 primitive；原 `copy_detection_gate` 測試已於 2026-12 退役，provenance 記錄於 `NOTICE`）；合成 pass：`synthesis/{boundary,sfc,tb2}.rs`＋`synthesis/tb3/` 模組群（**OP-D4，2026-12-31**：`tb3` 拆為 `mod`・`common`・`part1..part6`＋`tests/{mod,t1..t3}.rs`，最大檔 1,583 行；`pub use partN::*` 保持 `synthesis::tb3::*` 路徑穩定）（router/test-request/cross-tier 等）。
- **Pro 安全偵測器**：`pro/{scanner,finding,vuln,suppress,service}.rs`；含 4 支 harness-only Tier-3 偵測器；VS2022 表面策略（`vs2022_surface.rs`）。
- **延伸**：SFC／liquid／DFM／MyBatis 專用抽引器、`federation`／`federation_bridge`、`connector_delegation`、`llm_planner`、`edge_identity`、`index_freshness`、`parse_budget`。

### 1.2 規模快照（2026-12-27 實測）

| 量         | 值                                                                                                                |
| ---------- | ----------------------------------------------------------------------------------------------------------------- |
| 註冊操作   | **48**（`code.*`；17 網域共 337 ops 中佔比最大）                                                                  |
| Scope      | **3**：`code:read`・`code:index`・`code:index_admin`                                                              |
| 註冊事件   | **4**：`code.analysis.accepted`・`code.analysis.cancelled`・`code.revision.stale`・`code.index.partial_committed` |
| 語言註冊表 | 38 語言（37 tree-sitter 語法，optional features，bundled C toolchain）                                            |
| Scope 分佈 | `code:read` 42・`code:index` 5・`code:index_admin` 1                                                              |
| 測試       | `crates/code-intelligence/tests/` 24 檔（golden、parity matrix、B2/C2 gate、pro matrix 等）                       |

### 1.3 設計原則

1. **誠實支援等級**：語言註冊表如實回報每個語言的支援層級；不支援的查詢誠實拒絕，不靜默降級。
2. **鎖定的上游基線**：tree-sitter 語法版本鎖定（`Cargo.toml` 逐一 pin；kotlin 以 `tree-sitter-kotlin-ng` fork 替代，記錄於 ADR-049 O-08 與 kotlin ledger），使解析基底與 CodeGraph 使用的語法版本一致。
3. **一條錯邊 worse than 缺邊（D6）**：遠端來源／credential 守衛复用 `memory-domain` 的共享實作（git-source classification、SHA gate、credential hygiene），絕不二次實作。
4. **移植 provenance**：tri-stream 上游移植的上游 commit、來源路徑、授權與測試對照記錄於 `NOTICE`（migration ledger 已於 2026-12 除役，見 git history）（B2 MIT 需 attribution；C2 AGPL 僅 clean-room design port）。原 `copy_detection_gate` 閘門測試已退役；專案不自帶上游源碼，build／test 亦不要求上游 checkout。
5. **唯讀上下文**：context 組裝操作全部唯讀（無 etag／idempotency），且如實回報檢索 mode（lexical vs semantic）。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Code Intelligence 位於 **L3 網域服務層**，是四大網域中橫向依賴最高者（`Cargo.toml` 實測）：

| 依賴                           | 用途                                                                                                                       |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `memory-domain`                | 共享遠端來源／credential 守衛（skill/remote ingestion 的 owning domain）；本網域是 L3 內最高依賴                           |
| `retrieval-engine`             | 混合檢索（vector/lexical/graph fusion、RRF）                                                                               |
| `indexing-engine`              | ingest 狀態機與 generation 管理                                                                                            |
| `embedding-engine`             | 程式碼 embedder（model stamping、split_identifiers flags）                                                                 |
| `graph-engine`                 | 圖儲存型別（EdgeType 等）與圖匯出                                                                                          |
| `ukma-domain-stores`（L3）     | `CodeGraphStore` 持久化實作（sqlite/postgres；物理路徑 `crates/adapters/domain-stores`，2026-12-31 自 L1 移出，OP-B1..B3） |
| `ukma-types`・`ukma-contracts` | 共用 wire 型別與生成契約型別                                                                                               |
| `tree-sitter` 0.25.10          | 解析基底（硬依賴）；37 個語言語法 crates 為 optional features                                                              |

L3 內部正確依賴方向：**code → memory → traceability**（本網域對下游單向，下游不回指）。

### 2.2 架構結構圖

```mermaid
flowchart TB
    GW["ukma-mcp gateway<br/>（驗證鏈後 dispatch 至 handlers）"]

    subgraph CRATE["code-intelligence（L3）"]
        direction TB
        PARSERS["parsers/<br/>tree-sitter 38 語言註冊表"] --> DOM["domain.rs・models.rs<br/>Symbol・CodeEdge・SymbolKind"]
        DOM --> RES["resolution.rs・resolution_specs/<br/>符號解析（static_exact・static_possible・unresolved）"]
        RES --> SVC["service/<br/>analysis・impact・context・mining・queries・symbols・revisions…"]
        SVC --> SYN["synthesis/<br/>boundary・sfc・tb2・tb3/ 模組群（OP-D4）"]
        SVC --> PRO["pro/<br/>安全偵測器（scanner・finding・vuln・suppress）"]
        SVC --> TS["tristream.rs・copy_detection.rs<br/>B2/C2 移植 provenance・複製偵測"]
        SVC --> EXT["dfm・liquid・mybatis・sfc_extractor<br/>federation・connector_delegation・llm_planner"]
    end

    GW --> SVC
    SVC --> RETR["retrieval-engine（L2b）"]
    SVC --> IDX["indexing-engine（L2-pre）"]
    SVC --> EMB["embedding-engine（L2b）"]
    SVC --> GRAPH["graph-engine（L2a）"]
    SVC --> MD["memory-domain（L3・共享守衛）"]
    IDX --> PORTS["storage-ports → storage-router → adapters"]
    RETR --> PORTS
    GRAPH --> PORTS
    PORTS --> STORE[("GraphStore・Vector・FTS・Metadata")]
```

### 2.3 關鍵架構決策

- **解析基底硬依賴、語法 optional**：`tree-sitter` 本體與 `grammar_for` 永遠編譯；各語言語法為 optional features，避免「至少一個語法 feature 才能 build」的耦合。
- **Windows C toolchain**：tree-sitter 語法為 C 實作；Windows 上需 bundled MinGW（`CC`/`CXX`/`AR`/`RANLIB` 指向 `mingw64\bin`）才可建置。
- **索引快照快取**：`ukma init` 產生 `.ukma/index.db`；重啟僅重扫 `(size, mtime)` 變動的檔案；`--watch` 模式下 gateway 熱替換索引（live hot-swap）。
- **表面策略分離**：`vscode_surface.rs`・`jetbrains_parity.rs`・`vs2022_surface.rs` 各自定義 IDE 表面的查詢策略，不進 gateway 驗證鏈。
- **鎖中毒恢復（OP-A1..A3，2026-12-31）**：本 crate 的鎖取得一律經 `ukma_types::lock::lock_recover`（recover-and-count；全 workspace 207 處統一後實測 0 處）；順帶修復 `IdGenerator` 缺 `: Send` bound——`GraphEngine` 因此為 `Send + Sync`。

---

## 3. 工作流程

### 3.1 活動圖：索引與查詢的端到端流程

```mermaid
flowchart TD
    START(["agent 或 CLI 發起請求"]) --> VALID["gateway：schema 驗證 → scope（code:read/index/index_admin）→ precondition（repository_revision_exists）"]
    VALID -->|失敗| ERR["錯誤 envelope（封閉錯誤碼集）"]
    VALID -->|通過| KIND{"索引或查詢？"}
    KIND -->|索引| PARSE["tree-sitter 解析（38 語言註冊表・parse_budget）"]
    PARSE --> EXTRACT["Symbol/CodeEdge 抽取 → resolution passes"]
    EXTRACT --> SYNTH["synthesis passes（boundary・sfc・tb2・tb3）"]
    SYNTH --> COMMIT["圖譜入 GraphStore → generation 發布（code.index.partial_committed）"]
    KIND -->|查詢| RETR["混合檢索（vector + lexical + graph・RRF）＋ context budget 組裝"]
    RETR --> PORTS["storage-ports → storage-router（fail-closed）→ adapter"]
    COMMIT --> PORTS
    PORTS --> STORE[("儲存層")]
    STORE --> RESP["response envelope（data・revision・etag）"]
    RESP --> END(["回傳呼叫者"])
    ERR --> END
```

### 3.2 循序圖：索引建置（code.index_files）

```mermaid
sequenceDiagram
    autonumber
    participant AG as Agent（MCP client）
    participant GW as Gateway（ukma-mcp）
    participant CI as code-intelligence service
    participant IDX as indexing-engine
    participant GS as GraphStore
    participant OB as Outbox

    AG->>GW: tools/call code.index_files（scope: code:index）
    GW->>GW: schema 驗證 → scope → idempotency
    GW->>CI: index_files(paths, revision)
    CI->>CI: tree-sitter 解析 → Symbol/CodeEdge
    CI->>IDX: ingest 狀態機（generation 管理）
    IDX->>GS: 寫入 symbol/edge（解析器合成 passes）
    IDX-->>CI: generation committed
    CI->>OB: emit code.index.partial_committed
    CI-->>GW: IndexResult（indexed・skipped・errors 誠實回報）
    GW-->>AG: response envelope
```

### 3.3 補充流程

1. **追溯建链銜接**：索引產出的 symbol revision 是 `traceability` 域 endpoint 的来源；revision 變動經 `code.invalidate_revision`（`code:index_admin`）觸發下游 `code.revision.stale` 事件。
2. **PR 審查**：`code.pr_context`／`pr_review_workflow.rs` 以 branch diff 為輸入組裝審查上下文（`compare_revisions`）。
3. **分支重扫**：`code.branch_rescan` 對指定 branch 重建索引切片，不污染主線 generation（`code.branch_rescan` 屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`，2026-12-31 核准）。

---

## 4. 資料模型

### 4.1 核心實體 ERD

```mermaid
erDiagram
    SYMBOL ||--o{ CODE_EDGE : "source"
    SYMBOL ||--o{ CODE_EDGE : "target（可為 null）"
    SYMBOL }o--|| REVISION : "materialized at"

    SYMBOL {
        string id PK
        string name
        string qualified_name
        string kind "SymbolKind"
        string language
        string resolution "static_exact・static_possible・unresolved"
        string signature
        u32 start_line
        u32 end_line
    }
    CODE_EDGE {
        string source FK
        string target "可為 null（unresolved）"
        string kind "calls・imports・depends_on・implements・references・defines"
        string resolution "static_exact・static_possible・unresolved"
        float confidence
        string edge_identity "edge_identity.rs 穩定身分"
    }
    REVISION {
        string revision PK
        string repository "scan 根"
        u64 generation "indexing-engine 發布"
        string published_at
    }
```

### 4.2 關鍵模型規則

- **解析誠實性**：每條 CodeEdge 攜帶 `resolution`（`static_exact`／`static_possible`／`unresolved`）與 `confidence`；unresolved 邊保留（缺邊比錯邊糟，但偽造的確定性更糟）。
- **edge identity**：`edge_identity.rs` 為每條邊提供跨重掃stable的身分，供增量索引與 diff 使用。
- **generation 物化**：索引以 generation 為單位發布（`indexing-engine`）；查詢讀快照，不讀進行中的寫入。
- **檢索分數尺度**：融合分數為 RRF shares（rank 0 = 1/(k+1)），下游消費方不得假設 `[0,1]` 正規化分數。
- **搜尋正規化（ML-B4，2027-01-01）**：符號搜尋用 Unicode 小寫（`to_lowercase`，涵蓋非 ASCII）；`tokenize`／`tokenize_raw` 補 CJK 字元 bigram——CJK 符號／模式文字搜尋以字元 bigram 命中。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（48 操作）

每個操作在 `contracts/api/operation-registry.yaml` 携带 15 欄位（`operation_id`・`api_major`・`domain`・`request_schema`・`response_schema`・`required_scopes`・`preconditions`・`state_machine`・`consistency_modes`・`idempotency`・`concurrency`・`error_codes`・`events`・`storage_ports`・`tests`）；fixtures 為 `contracts/fixtures/v1/code.<op>/`。

**索引與生命週期（`code:index`・`code:index_admin`）**

| 操作                       | Scope              | 語意                                                                              |
| -------------------------- | ------------------ | --------------------------------------------------------------------------------- |
| `code.analyze_repository`  | `code:index`       | 提交全仓索引分析 job                                                              |
| `code.get_analysis_job`    | `code:read`        | 讀取分析 job 狀態                                                                 |
| `code.cancel_analysis_job` | `code:index`       | 取消分析 job                                                                      |
| `code.index_files`         | `code:index`       | 批量索引檔案（idempotent）                                                        |
| `code.index_directory`     | `code:index`       | 索引目錄（含排除規則）                                                            |
| `code.branch_rescan`       | `code:index`       | 分支重扫（屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`） |
| `code.invalidate_revision` | `code:index_admin` | 作廢 revision（觸發下游 stale）                                                   |

**圖譜查詢與分析（`code:read`）**

| 操作                                                                                                                                                                                                                   | 語意                     |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| `code.get_symbol`・`find_symbols`・`get_detailed_symbol`                                                                                                                                                               | 符號讀取與搜尋           |
| `code.find_references`・`query_callers`・`query_callees`・`query_dependencies`・`find_importers`・`find_by_imports`・`find_implementors`・`find_by_signature`・`traverse`                                              | 圖遍歷                   |
| `code.analyze_impact`・`affected_cross_tier`・`parameter_flow`・`control_flow`・`analyze_complexity`・`find_circular_deps`・`find_hot_paths`・`dead_code`・`find_dead_imports`・`find_entry_points`・`change_classify` | 靜態分析                 |
| `code.get_read_context`・`get_ai_context`・`get_curated_context`・`get_edit_context`・`get_module_summary`・`list_routes`・`list_file_tree`・`export_graph`                                                            | 上下文組裝（唯讀）       |
| `code.search_by_pattern`・`search_by_error`・`parse_file`・`find_related_tests`                                                                                                                                        | 文字/錯誤/測試搜尋       |
| `code.mining_history`・`mining_history_file`・`search_git_history`・`compare_revisions`・`pr_context`                                                                                                                  | Git 歷史挖掘與 PR 上下文 |

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證（`deny_unknown_fields`）→ scope 授權（deny-by-default）→ precondition（如 `repository_revision_exists`）→ idempotency → etag CAS → handler。表面層不實作授權。

### 5.3 錯誤契約

封閉錯誤碼集（全域 53 碼）中適用的常見碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`IDEMPOTENCY_CONFLICT`・`RESOURCE_LIMIT`・`CAPABILITY_UNAVAILABLE`（未接線能力／PENDING op）・`INTERNAL`。語法不支援的語言查詢回明確的 refusal（誠實支援等級），非空結果。

### 5.4 事件契約（4 個封閉事件）

| 事件                           | 說明                               |
| ------------------------------ | ---------------------------------- |
| `code.analysis.accepted`       | 索引分析 job 被接受                |
| `code.analysis.cancelled`      | 分析 job 被取消                    |
| `code.revision.stale`          | revision 失效（下游追溯/記憶消費） |
| `code.index.partial_committed` | 部分索引 commit（增量索引）        |

投遞：at-least-once・OutboxPort（fail-closed：無 outbox 時純記憶體 no-op）；每事件有封閉 payload schema（`contracts/events/<event_type>/`）。

### 5.5 版本與闸門

`api_major: 1`・`SCHEMA_CLOSED`：新增操作須走完整註冊流程（wire $defs → registry 15 欄位 → fixtures → counts 更新 → codegen → `ukma-contract-check`）。上游移植 provenance：`NOTICE` 與 migration ledger（git history；pin 上游 commit、來源路徑、授權與測試）。

---

## 6. 使用者介面（User Interface）

- **CLI**：`ukma analyze`（索引建置）、`ukma parse`（單檔解析）、`ukma call code.<op> --args <json>`（逃逸閘）；快取狀態（read/reused/full rescan）印於 stderr。
- **VS Code 擴充**：唯讀查詢面板的「程式碼」分頁（28 op 白名單的一部分）；交叉搜尋 `ukma.querySearch` 的 code 扇面。
- **Web Studio**：generic op panel 可呼叫全部 48 個 code 操作；scope 能見性控制表單顯示。
- **IDE 表面**：`vscode_surface`・`jetbrains_parity`・`vs2022_surface` 策略模組；JetBrains/VS2022 外掛經 `ukma --mcp` line-delimited JSON-RPC 2.0 取用。

---

## 7. 應用程式介面（Application Interface）

| 表面 | 進入點             | code 網域投影                                      |
| ---- | ------------------ | -------------------------------------------------- |
| MCP  | `ukma --mcp`       | 48 tools（1:1 操作投影）；`--index-cwd .` 自動索引 |
| HTTP | `apps/ukma-server` | `POST /api/v1/code/<op>`；`GET /api/v1/health`     |
| CLI  | `ukma <command>`   | `analyze`・`parse`・`call`                         |
| LSP  | `ukma --lsp`       | 語言伺服器表面                                     |

不變量：所有表面共用 gateway 驗證鏈；唯讀操作不携带 etag/idempotency；HTTP 動詞與操作語意由 registry 決定，表面不加碼。

---

## 8. 元件與功能清單

### 8.1 模組（`crates/code-intelligence/src/`）

| 模組                                                                                 | 職責                                                                                                                                                                           |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `domain.rs`・`models.rs`                                                             | Symbol・CodeEdge・SymbolKind・語言註冊表（誠實支援等級）                                                                                                                       |
| `parsers/`・`build.rs`・`grammars/`                                                  | tree-sitter 語法接線與 vendored grammars                                                                                                                                       |
| `resolution.rs`・`resolution_specs/`                                                 | 符號解析規則（exact/possible/unresolved）                                                                                                                                      |
| `service/`                                                                           | 14 個服務模組：`analysis`・`advanced`・`classify`・`complexity`・`context`・`graph_ops`・`impact`・`indexing`・`inmemory_sources`・`mining`・`queries`・`revisions`・`symbols` |
| `synthesis/{boundary,sfc,tb2,tb3}.rs`                                                | 合成 passes（tri-stream 移植產物）                                                                                                                                             |
| `tristream.rs`・`copy_detection.rs`・`extract_gate.rs`                               | 上游移植 provenance 與複製偵測                                                                                                                                                 |
| `pro/`                                                                               | 安全偵測器：`scanner`・`finding`・`vuln`・`suppress`・`service`・`wire`                                                                                                        |
| `*_extractor.rs`                                                                     | 專用抽引器：`dfm`・`liquid`・`mybatis`・`sfc`                                                                                                                                  |
| `edge_identity.rs`・`index_freshness.rs`・`parse_budget.rs`・`persistence.rs`        | 邊身分・索引新鮮度・解析預算・持久化                                                                                                                                           |
| `federation.rs`・`federation_bridge.rs`・`connector_delegation.rs`・`llm_planner.rs` | federated 索引與 delegation                                                                                                                                                    |
| `retrieval.rs`・`search.rs`                                                          | 檢索接線（retrieval-engine）與搜尋                                                                                                                                             |
| `pr_review_workflow.rs`・`compile.rs`                                                | PR 審查工作流・compile 支援                                                                                                                                                    |
| `vscode_surface.rs`・`jetbrains_parity.rs`・`vs2022_surface.rs`                      | IDE 表面策略                                                                                                                                                                   |
| `frameworks/`                                                                        | 框架特化規則                                                                                                                                                                   |

### 8.2 測試（`crates/code-intelligence/tests/`，24 檔）

`advanced_ops`・`b2_languages`・`b2_sfc_languages`・`capi_matrix`・`change_classify_ops`・`cross_tier`・`dynamic_boundary_ops`・`edge_identity_ops`・`extract_gate_ops`・`gap_closure`・`golden/`・`index_freshness_ops`・`mining_ops`・`parity_matrix`・`pro_matrix`・`pro_parity`・`revision_materialize`・`routes_golden`・`s2_languages`・`s2_rust_parity`・`synthesis_honesty`・`synthesis_perf`・`tb2_resolution_engine`・`wp3_ingestion`。

---

## 9. 目錄結構

```
crates/code-intelligence/
├── Cargo.toml            # tree-sitter 0.25.10 + 37 語法 optional features
├── build.rs              # 語法接線建置腳本
├── grammars/             # vendored tree-sitter 語法資產
├── examples/
├── src/
│   ├── lib.rs・domain.rs・models.rs・resolution.rs
│   ├── parsers/・frameworks/・resolution_specs/
│   ├── service/          # 14 個服務模組
│   ├── synthesis/・pro/
│   ├── tristream.rs・copy_detection.rs・extract_gate.rs
│   └── *_extractor.rs・federation*.rs・*_surface.rs
└── tests/                # 24 個整合測試檔（golden + parity matrices）
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                       | 說明                                          |
| ---------------------------------------------------------------- | --------------------------------------------- |
| `contracts/api/operation-registry.yaml`（`code.*` 48 條）        | 操作契約權威（15 欄位）                       |
| `contracts/fixtures/v1/code.<op>/`                               | 每操作 valid/invalid fixtures                 |
| `contracts/events/code.*/`                                       | 4 個事件的 payload schema                     |
| `crates/code-intelligence/src/domain.rs`                         | Symbol・CodeEdge・語言註冊表                  |
| `crates/code-intelligence/src/tristream.rs`・`copy_detection.rs` | B2/C2 移植 provenance・複製偵測               |
| `crates/code-intelligence/src/service/`                          | 48 操作的服務實作                             |
| `crates/code-intelligence/src/pro/`                              | Pro 安全偵測器（含 4 支 harness-only Tier-3） |
| `crates/code-intelligence/src/synthesis/`                        | 合成 passes（tb2/tb3/sfc/boundary）           |
| `crates/indexing-engine/`                                        | ingest 狀態機與 generation（下游共用）        |
| `crates/retrieval-engine/`                                       | RRF 混合檢索（下游共用）                      |
| `crates/ukma-mcp/src/handlers/`                                  | code 域 handler bind（gateway 側）            |

---

## 11. 網域專章：tri-stream 移植與誠實性闸門

1. **B2（codegraph）**：MIT 授權，19/19 slices 移植；上游 commit 與來源路徑記錄於 `NOTICE`（migration ledger 已於 2026-12 除役，見 git history）。
2. **C2（OpenViking）**：AGPL-3.0，僅 clean-room design port（6/6）；不複製源码。
3. **合成 honesty**：`synthesis_honesty` 測試鎖定合成結果的誠實性（不確定性如實標示）；`synthesis_perf` 鎖定效能回退。
4. **Pro 偵測器矩陣**：`pro_matrix`／`pro_parity` 測試鎖定 41 個 `pro` 域操作與偵測器輸出的 parity；Tier-3 harness-only 偵測器不接線產品路徑。
5. **語言 parity**：`parity_matrix`・`s2_languages`・`b2_languages`・`capi_matrix` 以 golden fixtures 鎖定各語言解析結果的跨實作一致性。

---

## 附錄：權威與過時声明

- 本文件的數字為 2026-12-27 實測（operation registry `code.*` 48 條、scope registry 3 個 code scopes、event registry 4 個 code 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- 上游移植的權威記錄是 `NOTICE` 與 migration ledger（git history），不是本文件。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；其第 11 章以前的通用契約（驗證鏈、錯誤集、事件投遞）不在本文件重複。
