# UKMA

**Supercharge Claude Code, Cursor, Windsurf, Codex, Cline, GitHub Copilot (VS Code / CLI), Gemini CLI, opencode, Kiro, Hermes Agent, and Antigravity with Semantic Code Intelligence**

**預建的 code · 文件 · 記憶 · 追溯知識圖譜 —— 單一本地 Rust 二進位**

[![Rust](https://img.shields.io/badge/kernel-Rust-orange.svg)](#license) [![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE) [![No Node.js required](https://img.shields.io/badge/Node.js-not%20required-brightgreen.svg)](#get-started)

[![Windows](https://img.shields.io/badge/Windows-supported-blue.svg)](#get-started) [![macOS](https://img.shields.io/badge/macOS-supported-blue.svg)](#get-started) [![Linux](https://img.shields.io/badge/Linux-supported-blue.svg)](#get-started)

**UKMA 平台**：337 個註冊操作（registry `SCHEMA_CLOSED`）、4 種 surface（MCP / LSP / CLI / HTTP）＋ 5 種 host（VS Code 擴充 / JetBrains 外掛 / GitHub Action / dsh 外掛 / N-API，重用既有 surface）、7 個 L1 可替換儲存 Adapter（＋`ukma-domain-stores`（L3）：4 個 domain port 實作），所有入口走同一個 gateway。

### [權威規格（Full Spec v0.2.0）→](docs/UKMA_v0.2.0_Full_Spec.md)

### Contents

- [1. 系統介紹](#1-系統介紹)
- [2. 系統架構](#2-系統架構)
- [3. 系統功能](#3-系統功能)
- [目前狀態](#目前狀態)
- [環境要求](#環境要求)
- [Get Started（安裝、接線、初始化、卸載）](#get-started)
- [共享 daemon](#5-共享-daemon)
- [快速開始](#快速開始)
- [啟動與執行](#啟動與執行)
- [Language Support](#language-support)
- [CLI 旗標與 profile](#cli-旗標與-profile)
- [AI 模型設定（LLM / VLM / 媒體 provider）](#ai-模型設定llm--vlm--媒體-provider)
- [環境變數總覽](#環境變數總覽)
- [CodeGraph 對照（parity）](#codegraph-對照-parity)
- [儲存 Profile](#儲存-profile)
- [合約與代碼生成](#合約與代碼生成)
- [驗收命令](#驗收命令)
- [文檔地圖](#文檔地圖)
- [不變式](#不變式)
- [誠實邊界](#誠實邊界)
- [License](#license)

---

## 1. 系統介紹

UKMA（**U**nified **K**nowledge & **M**emory **A**rchitecture）是一個**統一 Intelligence Runtime**：在單一 Rust 進程上，為 AI coding agent 同時提供四種知識域的預建圖譜與上下文組裝能力——

- **Code Intelligence**：38 語言 tree-sitter 結構抽取 → 符號／呼叫／依賴圖，code 48 ＋ pro 41 個操作（含 Tier-3 安全偵測器）；
- **Document Intelligence**：Markdown / PDF（文本層）/ DOCX / HTML 抽取、文件關係與來源版本，29 個操作（含 `generate_architecture_doc`，由代碼事實渲染架構文件）；
- **Fractal Memory（WM / EM / SM / PM）**：working / episodic / semantic / procedural 四層記憶，FSRS 間隔重複、TTL 衰減、三級折疊、RL 驅逐、context budget 與分頁、agent fractal 隔離、跨語言檢索，60 個操作；
- **Traceability Engine**：Requirement → Component → Symbol → TestCase → Evidence 狀態機，結果必然帶來源版本與可信度，17 個操作。

當 agent 需要理解代碼時，通常得用 grep、glob、Read 一個檔案一個檔案地爬，手工重建呼叫路徑與依賴。UKMA 把這些結構預先建好：**agent 問一個問題，一次呼叫就拿到需要的源碼、符號間的呼叫路徑與跨域關聯**（`get_ai_context` / `get_edit_context` / `get_curated_context` / `pr_context` …）。

設計原則（spec §1.3）：

1. **契約優先**：`contracts/`（operation registry、error / scope / event registry、JSON Schema）是唯一事實來源；wire schema 由 Rust 類型生成（ADR-058），漂移由 `ukma-contract-check` 在 Rust 中驗證；
2. **Database-agnostic**：domain 不依賴任何具體資料庫；Graph / Vector / Full-text / Metadata / Artifacts / Outbox 全部經可替換 Storage Ports（ADR-021～024），vendor SDK 只允許出現在 `adapters/*`；
3. **100% 本地**：本體是單一 Rust 二進位，**不需要 Node.js、也不需要 Python**（選用的 `npx` 啟動器只負責下載並 exec 同一個二進位）；
4. **多 surface、同一 gateway**：MCP server、LSP server、CLI、HTTP server 4 種 surface，加上 VS Code 擴充（→ MCP stdio＋內嵌 HTTP）、JetBrains 外掛（→ `ukma --mcp` 啟動＋內嵌 HTTP）、GitHub Action（→ CLI）、dsh 外掛（→ 長命 `ukma --mcp` 子進程）、`ukma-napi`（N-API FFI 橋接，→ HTTP）5 種 host，全部走同一個 gateway；scope／授權／冪等／錯誤碼都由 registry 派生；
5. **安全與隔離**：租戶／項目隔離、單一 Writer Owner（fencing）、樂觀並發（etag CAS）、冪等鍵、outbox 語義、53 個封閉錯誤碼。

**定位（誠實聲明）**：UKMA 是依 [`docs/UKMA_v0.2.0_Full_Spec.md`](docs/UKMA_v0.2.0_Full_Spec.md) 以 Rust 實作的正式工作區，是 Phase 6 的**延伸**，**不是**「已完成」的 CodeGraph 遷移——遷移ledger已於 2026-12 除役（歷史紀錄見 git history；MIG-01 已依 ADR-063 永久決策）。Full Spec 是唯一自足的規範契約：實作不需要取得或閱讀任何 Fractal Memory Architecture 文件、先前 UKMA 版本或舊規格附錄。

**非目標**：

- 不宣稱任意自然語言文件可完全、無誤抽取正式規格；LLM 抽取須有驗證狀態；
- 不要求所有 backend 支援同一原生查詢語言、全域 ACID 或相同效能；
- 不要求 CodeGraph 內部 API / 檔案結構與上游一致；僅保留須保留的外部行為與演算法語義；
- 不將 agent 記憶衰減規則用來刪除權威代碼／文件；不允許未授權自行執行文件中的指令。

## 2. 系統架構

全域架構與依賴方向（spec §2.2，結構圖同源）：L0 契約層 → L1 儲存 adapter → L2 共用核心／共享服務 → L3 網域服務 → L4 編排與閘道 → L5 存取表面；4 種 surface 直接進入 gateway，5 種 host 不擁有獨立 transport、重用既有 surface。

```mermaid
%%{init: {"themeCSS":".edge-thickness-invisible{stroke:none;opacity:0;}","flowchart":{"nodeSpacing":12,"rankSpacing":12,"padding":6}}}%%
flowchart TB
    subgraph L5["L5 存取表面層"]
        direction LR
        CLI["ukma-cli"] ~~~ SERVER["ukma-server"] ~~~ BOT["ukma-bot"] ~~~ STUDIO["web-studio"] ~~~ DESKTOP["desktop"] ~~~ IDE["IDE 外掛<br/>vscode・jetbrains・vs2022"] ~~~ HOSTS["github-action・dsh・npm"] ~~~ SDKS["sdk go/python/ts"]
    end

    subgraph L4["L4 編排與閘道層"]
        direction LR
        GATEWAY["ukma-mcp<br/>gateway・handlers"] ~~~ COMP["composition"] ~~~ HOOKS["hooks"] ~~~ SEC["ukma-security"] ~~~ WORKER["worker・runtime"] ~~~ NAPI["ukma-napi"]
    end

    subgraph L3["L3 網域服務層（網域間不同高度）"]
        direction LR
        CODE["code-intelligence"] ~~~ DBINT["database-intelligence"] ~~~ DOC["document-intelligence"] ~~~ MEM["memory-domain"] ~~~ EXTRACT["memory-extraction"] ~~~ TRACE["traceability-engine"] ~~~ PACK["ukma-pack"] ~~~ DSTORE["ukma-domain-stores"]
    end

    subgraph L2B["L2b 共享服務層（無領域依賴）"]
        direction LR
        RETR["retrieval-engine"] ~~~ EMB["embedding-engine"]
    end

    subgraph L2P["L2-pre 純演算法核心（僅依賴 serde）"]
        direction LR
        CTX["context-engine"] ~~~ IDX["indexing-engine"]
    end

    subgraph L2A["L2a 共用核心層"]
        direction LR
        CORE["intelligence-core"] ~~~ GRAPH["graph-engine"] ~~~ TYPES["ukma-types"] ~~~ PORTS["storage-ports"] ~~~ ROUTER["storage-router"] ~~~ CRYPTO["ukma-crypto"] ~~~ PRIV["ukma-privacy"] ~~~ CFG["ukma-config"]
    end

    subgraph L1["L1 儲存 adapter 層"]
        direction LR
        AEmb["embedded<br/>（A）"] ~~~ AFS["filesystem<br/>（A）"] ~~~ ASQL["sqlite<br/>（B）"] ~~~ APSQL["postgres<br/>（C）"] ~~~ AQD["qdrant<br/>（C）"] ~~~ ANEO["neo4j<br/>（C）"] ~~~ AMYS["mysql<br/>（C）"]
    end

    STORE[("資料儲存")]

    subgraph L0["L0 契約層（唯一事實來源）"]
        direction LR
        REG["contracts/<br/>registries・schemas・fixtures"] ~~~ GEN["codegen<br/>gen_contracts・wire-schema"] ~~~ CHECK["contract-check<br/>闸門"]
    end

    L5 --> L4
    L4 --> L3
    L3 --> L2B
    L3 --> L2P
    L2B --> L2A
    L3 --> L2A
    L2A --> L1
    L1 --> STORE
    L0 -.->|生成型別與 handlers| L4
    L0 -.->|schema 驗證與闸門| L3
    L0 -.->|port parity 契約| L2A
```

> **箭頭約定**：實心箭頭＝真實 crate 依賴（`scripts/audit/layer_graph.py` 實測：203 條 internal edges、0 條層級違規；13 條向上邊全為預期——1 條 dev-only `storage-router→ukma-adapter-sqlite`／`ukma-napi→ukma-server` 類＋12 條 L1→L2a port/adapter 反轉）；虛線箭頭＝「契約／生成」邊（非 crate 依賴）。
>
> **Host 與 surface 的對應**（非獨立節點，重用既有 transport）：VS Code 擴充 → MCP stdio＋HTTP；JetBrains／VS2022 外掛 → `ukma --mcp`（MCP）；GitHub Action → CLI；dsh 外掛 → 長命 `ukma --mcp` 子進程；`ukma-napi` → HTTP。
>
> **維護平面**（L4 成員、非請求路徑、不在 gateway 授權鏈）：`ukma-worker` 驅動持久 job queue 與 checkpoint 續跑；`ukma-hooks` 為 5 個生命週期點（JSON 協議、直接呼叫 MemoryService、非 gateway）；`ukma-pack` 為 portable 容器（resumable import，經 `system.pack_import` / `export`）。

> **織入／組合平面（非獨立節點）**：跨域 AuthZ 由 `ukma-security` 實作（即 Orchestrator 的「AuthZ」與 gateway 的「registry 派生 scope」）；敏感值 placeholder 由 `ukma-privacy` 於 Memory Domain 內執行；at-rest AEAD 由 `ukma-crypto` 包在 domain↔storage 邊界；`ukma-composition` 是組合根，依 profile 組裝具體 storage adapter 與持久化 `MemoryService`（組裝期、非運行期節點）。

依賴方向規則（spec §2）：

- 內層 `ukma-types`、`ukma-contracts` **不得**依賴 domain crates 或 vendor SDK；
- `code-intelligence` / `document-intelligence` / `memory-domain` / `traceability` 只能透過 Shared Core Ports 做跨域資料存取；
- vendor SDK 僅允許在 `adapters/*`；API Gateway 不得繞過 ACL 或直接查底層資料庫；
- Graph DB native query 僅透過具語意等效保證的 adapter 執行。

### Workspace 分層（45 個 members）

| 層         | Crate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- |
| 合約       | `ukma-contracts`（wire 類型 + 生成的 OPERATIONS）、`ukma-types`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| 域引擎     | `code-intelligence`（38 語言註冊表 + parser 端口，code 48 + pro 41 操作；依賴 memory-domain／retrieval／indexing／embedding／graph-engine）、`document-intelligence`（MD / PDF 文本層 / DOCX / HTML，document 29 操作）、`memory-domain`（Fractal Memory：FSRS/TTL、折疊、驅逐、分頁，memory 61 操作 + Namespace 19 / Live 10 / Peers 4 / OAuth 5）、`memory-extraction`（LLM 驅動抽取／merge／review，layered above memory-domain）、`traceability-engine`（TraceLink 狀態機，traceability 17 操作；memory-domain 依賴它）、`ukma-domain-stores`（L3：4 個 domain port 實作——`CodeGraphStore`／`DelegationBackend`／`DocumentPersistencePort`／`DatabaseDriverPort`；物理路徑 `crates/adapters/domain-stores`，滿足 ARC-001；2026-12-31 自 L1 移出，OP-B1..B3） |
| 共享服務   | `retrieval-engine`（混合檢索 + skill 生命週期）、`embedding-engine`（4 profiles + model stamping；無領域依賴，僅依賴 storage-ports／contracts）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| 共用核心   | `graph-engine`（GraphStore + Traversal Planner）、`indexing-engine`（ingest 狀態機・generation 發布）、`context-engine`（預算/驅逐/折疊/分頁；僅依賴 serde）、`intelligence-core`、`ukma-config`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 儲存       | `storage-ports`、`storage-router`、`adapters/{embedded,filesystem,sqlite,postgres,mysql,qdrant,neo4j}`（7 個）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |     |
| 運行時     | `ukma-security`、`ukma-hooks`（agent lifecycle hooks＋冪等 installer）、`ukma-worker`（durable maintenance worker）、`ukma-pack`（portable pack container）、`ukma-privacy`（敏感值 placeholder 化）、`ukma-crypto`（at-rest AEAD）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 表面       | 4 種 surface：`ukma-mcp`（gateway＋MCP stdio 伺服器＋LSP stdio 伺服器＋`@cwd` 工作目錄索引）、`ukma-cli`（單一 `ukma` 二進位）、`apps/ukma-server`（HTTP）；5 種 host（重用既有 surface）：`vscode-extension/`、`jetbrains/`、`github-action/`、`dsh-ukma/`、`ukma-napi/`（N-API 橋接，7 動詞經 HTTP 呼叫 gateway）                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 驗證與工具 | `ukma-integration`（gate：coverage_matrix、claim_level、port_parity、release_evidence…）、`ukma-contract-check`、`ukma-bench`、`ukma-wire-schema`、`ukma-release-evidence`、`ukma-memory-eval`、`ukma-composition`（組合根）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

`code-intelligence` 特性：`parser-rust`（預設）、`parser-s2-batch1/2/4`（預設，共 37 個 tree-sitter 語法）、`schema`（schemars 輸出）。8 個偏差語言的 pinned crate 見 ADR-063。

### Storage Ports 與 Adapters

`storage-ports` 定義 11 個 port trait：`MetadataPort`、`VectorPort`、`FullTextPort`、`ArtifactPort`、`OutboxPort`、`SchemaVersionPort`、`CapabilityProbe`、`Migration`、`SnapshotStore`、`ParseCache`、`MigrationStore`；`GraphStore` 在 `graph-engine`。7 個 adapter（`crates/adapters/`）：`filesystem`（內容位址 artifact）、`embedded`（文件支撐 metadata + durable outbox）、`sqlite`、`postgres`、`mysql`、`qdrant`（REST）、`neo4j`（HTTP 交易 API）。4 個 domain port 實作（sqlite_graph/postgres_graph `CodeGraphStore`、`DelegationBackend`、`DocumentPersistencePort`、`DatabaseDriverPort`）已於 2026-12-31 自 L1 移入 `ukma-domain-stores`（L3；物理路徑 `crates/adapters/domain-stores`；原 `adapters/dbclient` 移除，OP-B1..B3）。缺少可工作的 adapter 時 MUST `UNAVAILABLE_ADAPTER`，不得假裝可用。

### 請求生命週期（單一請求流轉）

> 說明性；規範性約束以 spec §5（介面與執行契約）為準。4 種 surface＋5 種 host 進入同一 gateway；scope／授權／冪等／錯誤碼全由 registry 派生。tenant 與 project 由請求 headers 強制。

```mermaid
sequenceDiagram
    participant S as "Surface: MCP/LSP/CLI/HTTP, hosts: VS Code/JetBrains/GitHub Action/dsh/N-API"
    participant GW as "Gateway (routing + authorization)"
    participant J as "Job (Queued)"
    participant D as Domain Service
    participant SC as Shared Core
    participant SP as Storage Ports + Router
    participant W as "Single Writer Owner (fencing)"
    participant OB as Outbox
    S->>GW: 請求封包 api_version + operation + context + input
    GW->>GW: registry 派生 route/scope；Authorizer require_same_scope
    Note over GW: 跨 tenant/project → CROSS_SCOPE_DENIED
    GW->>J: 變動型操作（index/ingest）建立 Job
    GW->>D: 讀取型操作直接同步進入 domain
    D->>SC: 重活委派（graph / 混合檢索 / budget / 分頁）
    SC->>SP: storage 分派
    SP->>W: 單一權威寫者（fencing lease）
    Note over W: lease 被頂掉 → ETAG_MISMATCH（重新 claim，不 retry）
    W->>OB: 權威 commit＋寫入 Outbox
    OB-->>S: 發布 domain event（71 個 closed payload schema）
    Note over GW: 冪等 replay：同 key 同參數 → changed:false, events:[]
    Note over GW: 同 key 不同參數 → IDEMPOTENCY_CONFLICT
    GW-->>S: 回應 changed + events + data + provenance/revision/freshness/uncertainty
```

1. **Surface 入口**：surface 組裝請求信封（`api_version` + `operation`（registry operation id）+ `context`（`request_id`／`trace_id`／`scope`／`principal_id`／`scopes`／`consistency`／`idempotency_key`）+ `input`）。
2. **路由與授權**：gateway 由 registry 派生 route／scope；domain 的 Authorizer 要求目標 scope 並校驗 same-scope；跨 tenant／project → `CROSS_SCOPE_DENIED`。
3. **Job 或同步**：index／ingest 型操作建立 Job（`Queued`）；讀取／查詢型操作為同步。
4. **Domain 執行 → Shared Core**：domain Service 執行 pipeline（見下方「各域細部架構與工作流程」），重量工作委派 Graph／Retrieval／Indexing／Embedding／Context。
5. **儲存**：Storage Ports + Router + Capability Negotiation 派發至各 backend；單一 Writer Owner（fencing；lease 被蓋過回 `ETAG_MISMATCH`，需重新 claim）。
6. **Commit 與 Outbox**：權威 commit＋Outbox；Outbox 生效後發布 domain 事件（71 個封閉 payload schema；outbox `seq` 原子分配，RM-C5）。
7. **冪等重放**：同一 `idempotency_key` + 相同參數 → `changed: false`、`events: []`；同 key 不同參數 → `IDEMPOTENCY_CONFLICT`。
8. **回應**：`changed` + `events` + data + provenance／revision／freshness／uncertainty。

**讀取路徑**：步驟 1–2 後直接查 Shared Core（不建 job），回傳 hits + provenance + revision；索引 stale 回 `stale`／`INDEX_STALE`，而非虛構最新。**失敗語意**：解析／抽取失敗 → `CAPABILITY_UNAVAILABLE`／`SOURCE_PARSE_FAILED` + diagnostic（絕非空結果）；儲存／commit 失敗 → Job `failed`（絕非靜默 in-memory-only commit）；無法判定 → `unknown`／`partial`／`coverage_incomplete`（不猜測，ADR-022）。

### 資料流（快照 → 解析 → 索引 → 組裝 → 服務）

1. **快照**：`ukma init` / `ukma sync` 把整棵樹的快照寫進 `.ukma/index.db`（SQLite、WAL）：每個檔案一列 `(size, mtime_ns, sha256, content)` + revision metadata；增量 sync 預篩只讀 `(size, mtime)` 變了的檔，parse 結果以**內容雜湊**為鍵持久化（`--verify` 逐檔比對內容雜湊，抓同尺寸＋時間戳被還原的編輯）。
2. **解析**：38 語言註冊表 + 37 個 tree-sitter 語法的宣告式 spec（每語言一個 spec、一個通用引擎——新增語言是資料變更，不是新邏輯）；8 個偏差語言以 pinned 非 baseline crate 實作（ADR-063，golden fixture 量測）。
3. **索引**：圖＋混合索引——static-embedding（詞元統計向量）＋ BM25 全文＋ HNSW 近鄰（`retrieval-engine`），不依賴外部 embedding 模型或 ONNX 執行時；`--watch` / daemon 的 watcher 偵測變更後增量重建。
4. **組裝**：`context-engine` 負責 context budget、三級折疊、RL 驅逐與分頁，把 agent 需要的上下文一次組裝出來；memory 層遵循同一套 budget 契約（spec §8 元件清單・context-engine 條目）。
5. **服務**：gateway 從 registry 派生 scope / 授權 / 冪等 / 錯誤碼；租戶與項目由請求頭強制（`x-ukma-tenant-id`、`x-ukma-project-id`、`x-ukma-principal-id`、`x-ukma-scopes`、`x-ukma-trace-id`）；單一 Writer Owner（同一 `(tenant, project, domain, entity_id)` 同時恰有一個受 fencing 保護的權威 Writer）。

### 各域細部架構與工作流程（說明性）

> 說明性章節；規範性約束以 Full Spec §5（介面與執行契約）、§8（元件與功能清單）與 registry 為準。每個 domain crate 依 Ports（ADR-021）依賴，沒有 DB SDK；跨域資料存取只經 Shared Core；寫入只經單一 Writer Owner；Outbox 生效前 domain 事件不發布。

#### Code Intelligence（`code-intelligence`）

- **模組**：`domain`（canonical 型別：revision／snapshot／job／query 與報告型別）、`parsers`（`ParserPort`＋38 語言註冊表＋宣告式 tree-sitter spec）、`frameworks`＋`synthesis`（synthetic edges）、`search`（`SearchPolicy`＋embedding backend）、`persistence`（`CodeGraphStore`，S03/ADR-092）、`pro`（29 個 CodeGraph Pro 相容操作）、`service`（job + 全部查詢編排）。Port：`ParserPort`、`SourceSnapshotPort`、`CodeGraphStore`、`CodeAuthorizer`、`SearchPolicy`、embedding backend。
- **索引工作流程（`run_analysis`，job-driven）**：
  1. scope 授權；2. `SourceSnapshot` 建立快照；3. `discover`（glob 規則＋ignore rules）；4. `SupportLevel::Ported` 過濾；5. **Restore 或 Build**（S03/ADR-092：匹配的持久 revision 直接 serve；**mismatch 硬失敗，絕不靜默 in-memory 回退**；否則 build：parse → 符號 → 呼叫／import／依賴）；6. Staging（revision 產生）；7. Committing（先持久後 Ready；fencing／storage 失敗 → job 失敗，**絕不靜默 in-memory-only commit**）；8. Ready。Job 狀態：`Queued → Parsing → Staging → Committing → Ready`（`Failed`/`Cancelled`）。
- **誠實規則**：動態呼叫絕不升級 `static_exact`（CODE-001/002）；任一 skip 或未解決 → `completeness=partial`；能力缺口 → 型別化 `CAPABILITY_UNAVAILABLE`，絕非空結果。
- **查詢操作**（同步）：`get_symbol`／`find_symbols`／`find_references`／`query_callers`／`query_callees`／`query_dependencies`／`analyze_impact`／`get_edit_context`／`get_ai_context`／`get_curated_context`／`pr_context`／`compare_revisions`／`analyze_complexity`／`find_circular_deps`／`traverse_graph`／`graph_status`…；混合搜索 = static-embedding＋BM25＋HNSW。

```mermaid
flowchart LR
    subgraph CI [code-intelligence]
        SVC[service：job + 查詢編排]
        PRO[pro：29 個 CodeGraph Pro 相容]
        DOM[domain]
        PAR[parsers：38 語言 registry + tree-sitter spec]
        FW[frameworks / synthesis]
        SRCH[search：SearchPolicy + embedding]
        PERS[persistence：CodeGraphStore]
    end
    subgraph P [Ports（ADR-021）]
        PP[ParserPort]
        SSP[SourceSnapshotPort]
        CGS[CodeGraphStore]
        CA[CodeAuthorizer]
        SP[SearchPolicy]
        EB[Embedding 後端]
    end
    SVC --> PRO
    SVC --> DOM
    SVC --> PAR
    SVC --> FW
    SVC --> SRCH
    SVC --> PERS
    PAR -.-> PP
    PERS -.-> CGS
    SVC -.-> SSP
    SVC -.-> CA
    SRCH -.-> SP
    SRCH -.-> EB
```

```mermaid
flowchart TD
    A([Queued]) --> B[scope 授權]
    B --> C[SourceSnapshot]
    C --> D[discover + SupportLevel::Ported 過濾]
    D --> F{persisted revision？}
    F -->|匹配| G[直接 serve]
    F -->|不符| H[硬性失敗（絕不 in-memory 回退）]
    F -->|無| I[build：parse → 符號 → call/import/依賴]
    G --> J[Staging]
    I --> J
    J --> K[Committing]
    K --> L{fencing / storage 成功？}
    L -->|否| H
    L -->|是| M([Ready])
```

#### Document Intelligence（`document-intelligence`）

- **模組**：`domain`（block/span/parse diagnostic/requirement/relation/consistency/revision/media/job 型別）、`parsers`（`DocumentParserPort`＋格式註冊表：MD 第一層、PDF 文本層／DOCX 第二層，可選 HTML/AsciiDoc/OpenAPI/YAML/Text/Mermaid）、`file_source`（`FileDocumentSourcePort`；dev profile 為 `InMemoryDocuments`）、`media`＋`media_provider`（`MediaProvider`／`CompositeMediaProvider`／派生 artifacts／cost/byte cap）、`service`。Port：`DocumentParserPort`、`DocumentSourcePort`、`OutboxPort`、`ArchitectureFactsPort`、`MediaProvider`、Clock、Authorizer。
- **Ingest 工作流程（`run_ingest`，job-driven）**：scope 授權 → source 取件 → **Parsing**（blocks＋spans＋diagnostics；**不可解析區域 = `unparsed` block＋diagnostic，不省略**）→ Staging → Committing（Outbox 生效＋publish；fencing 失敗 → job 失敗，**絕不靜默 in-memory-only commit**）→ Ready。Job 狀態：`Queued → Parsing → Staging → Committing → Ready`（完整枚舉含 `Extracting`/`Resolving`/`Indexing`；分支 `Cancelled`/`Failed`/`Stale`）。
- **誠實降級（ADR-022/038/073）**：PDF 影像區 = `unparsed` block＋diagnostic；缺 media 能力 = `CAPABILITY_UNAVAILABLE`，**絕非空文件**。
- **分析操作**：`get_document`／`document_manifest`／`parse_preview`／`search`／`extract_requirements`／`extract_relations`／`review_requirement`（proposed→accepted 需授權 review）／`verify_consistency`（保留 version＋規範力＋完整衝突證據）／`compare_revisions`／`describe_media`／`generate_architecture_doc`／watch（`register_watch`／`unwatch`／`refresh_due_watches`）。

```mermaid
flowchart LR
    subgraph DIE [document-intelligence]
        SVC[service：ingest job + 分析 + watch]
        DOM[domain]
        PAR[parsers：MD / PDF text-layer / DOCX / 選配格式]
        FS[file_source：FileDocumentSourcePort]
        MED[media：MediaProvider + DerivedArtifactPort]
    end
    subgraph P [Ports（ADR-021）]
        DPP[DocumentParserPort]
        DSP[DocumentSourcePort]
        OBP[OutboxPort]
        AFP[ArchitectureFactsPort]
        MP[MediaProvider]
        CK[Clock]
        AZ[Authorizer]
    end
    SVC --> DOM
    SVC --> PAR
    SVC --> FS
    SVC --> MED
    PAR -.-> DPP
    FS -.-> DSP
    SVC -.-> OBP
    SVC -.-> AFP
    MED -.-> MP
    SVC -.-> CK
    SVC -.-> AZ
```

```mermaid
flowchart TD
    A([Queued]) --> B[scope 授權]
    B --> C[source 取件]
    C --> D[Parsing：Block + Span + Diagnostic（不可解析 = unparsed，不省略）]
    D --> E[Staging]
    E --> F[Committing：Outbox + publish]
    F --> G{fenced writer 成功？}
    G -->|否| H[Job 失敗]
    G -->|是| I([Ready])
```

#### Fractal Memory（`memory-domain`）

- **模組**：WM/EM/SM/PM 四層；`domain`（＋`BudgetView`/`MemoryView`/`MemoryPatch`）、`episodic`、`extraction`、`facts`（`SemanticFact`/`ClaimRelation`/`PromotionGate`）、`fsrs`、`procedures`、`reconsolidation`、`poisoning`、`trust`（`BetaState`/`KalmanState`/`TrustRank`）、`entropy`、`language`、`scope`、`session`、`skill`、`summary`、`compile`、`query_plan`、`search`、`consolidation`、`jobs`、`index`、`persistence`、`service/`（12 個子模組：mod/lifecycle/live/search_ops/sessions/skills/peers/namespaces/maintenance/knowledge/import_history/governance）。Port：`FractalMemoryPort`、`MemoryService`、Clock、`MemoryAuthorizer`、`OutboxPort`。**絕不第二實作**：context budget／折疊／驅逐／分頁複用 `context-engine`；BM25／cosine／RRF 複用 `retrieval-engine`；domain knowledge 不受 memory TTL／折疊約束。
- **Consolidation 工作流程**（9 階段 DAG，固定順序，`consolidation-v1`）：`Cluster → ExtractFacts → CrossLingualAlign → DetectContradictions → CalibrateConfidence → Promote → WarmTranslationCache → OptimizeMemoryGraph → RescoreImportance`。只有 `Promote` 階段將新 facts 寫入 SM（之前階段只產生候選）；後段 `WarmTranslationCache` 失敗可重試或標記 `DEGRADED`，**絕不回滾已 commit 的 facts**。
- **查詢工作流程**：`HeuristicPlanner` 分類 `Intent`（ChitChat/Recall/Procedure/Lookup）→ 規劃 `QueryKind`（Keyword/Semantic/Identifier）→ RRF 合併（`MAX_PLANNED_QUERIES`/`PLAN_RRF_K`）；ChitChat 不觸發檢索。
- **信任／FSRS**：`BetaState`（α=2，β=2）/`KalmanState`/`TrustRank` 信任推估；`FsrsState`/`RetentionGate` 間隔重複排程；`PoisoningDefender` 投毒防禦。

```mermaid
flowchart LR
    subgraph MEM [memory-domain]
        SVC[service/：12 子模組]
        DOM[domain + BudgetView / MemoryView / MemoryPatch]
        EP[episodic / extraction / facts / fsrs]
        TR[trust / poisoning / entropy]
        QP[query_plan / search]
        CONS[consolidation：9 階段 DAG]
        JOB[jobs / index / persistence]
    end
    subgraph L [四層]
        WM[WM]
        EM[EM]
        SM[SM]
        PM[PM]
    end
    subgraph REUSE [複用 Shared Core]
        CE[context-engine]
        RE[retrieval-engine]
    end
    subgraph P [Ports（ADR-021）]
        FMP[FractalMemoryPort]
        MS[MemoryService]
        CK[Clock]
        MAZ[MemoryAuthorizer]
        OBP[OutboxPort]
    end
    SVC --> DOM
    SVC --> EP
    SVC --> TR
    SVC --> QP
    SVC --> CONS
    SVC --> JOB
    EP -.-> EM
    CONS -.-> SM
    QP -.-> RE
    JOB -.-> CE
    SVC -.-> FMP
    SVC -.-> MS
    SVC -.-> CK
    SVC -.-> MAZ
    SVC -.-> OBP
```

```mermaid
flowchart TD
    S0([episode 批次]) --> C1[1 Cluster]
    C1 --> C2[2 ExtractFacts]
    C2 --> C3[3 CrossLingualAlign]
    C3 --> C4[4 DetectContradictions]
    C4 --> C5[5 CalibrateConfidence]
    C5 --> C6[6 Promote：commit 新 fact 至 SM]
    C6 --> C7[7 WarmTranslationCache]
    C7 --> C8{成功？}
    C8 -->|否| C9[retry 或 DEGRADED（不 rollback 已 commit fact）]
    C9 --> C8
    C8 -->|是| C10[8 OptimizeMemoryGraph]
    C10 --> C11[9 RescoreImportance]
    C11 --> E([完成])
```

#### Traceability（`traceability-engine`）

- **模組**：`domain`（link/validity vector/coverage/gap/evidence/completeness 型別）、`link`（狀態機＋三維 validity）、`analysis`、`service`（17 個操作）、`time`（Clock）。Port：`TraceabilityPort`、`TraceabilityService`、Clock、`Authorizer`、`OutboxPort`。
- **Link 狀態機**：`Proposed → {Validated, Rejected, Revoked}`；`Validated → {Accepted, Rejected, Stale, Revoked}`；`Accepted → {Stale, Revoked}`；`Stale → {Validated, Revoked}`；`Rejected`/`Revoked` 終態。非法轉移 → `LinkStateConflict`；source revision 移動 → `requires_revalidation`，**不直接失效**；`Revoked` 不可恢復為 `Accepted`。
- **三維 Validity（不合一）**：`historical_validity`（revoke 不改寫歷史）／`current_applicability`（`EndpointHeads`：match=Applicable、moved=RequiresRevalidation、unobservable=Unknown、rejected-or-revoked=NotApplicable）／`index_freshness`。Evidence 於 accept 後不可變（追加需新 revision＋重審）。
- **分析工作流程**：`query_coverage`（分母 = 授權＋scope 內的 source；未索引 → `coverage_incomplete`，絕非虛假 100%）／`analyze_change_impact`／`find_design_gaps`／`compare_revisions`／`explain_with_evidence`／`revalidate_stale`（job；期間回傳 `stale`，絕非虛構新值）。無法判定 → `unknown`／`partial`（ADR-022，不猜測）。

```mermaid
flowchart LR
    subgraph TE [traceability-engine]
        SVC[service：17 操作]
        DOM[domain]
        LINK[link：狀態機 + 三維 validity]
        ANA[analysis]
        TIME[time：Clock]
    end
    subgraph P [Ports（ADR-021）]
        TP[TraceabilityPort]
        TS[TraceabilityService]
        CK[Clock]
        AZ[Authorizer]
        OBP[OutboxPort]
    end
    SVC --> DOM
    SVC --> LINK
    SVC --> ANA
    SVC --> TIME
    SVC -.-> TP
    SVC -.-> TS
    SVC -.-> CK
    SVC -.-> AZ
    SVC -.-> OBP
```

```mermaid
stateDiagram-v2
    [*] --> Proposed
    Proposed --> Validated
    Proposed --> Rejected
    Proposed --> Revoked
    Validated --> Accepted
    Validated --> Stale
    Validated --> Rejected
    Validated --> Revoked
    Accepted --> Stale
    Accepted --> Revoked
    Stale --> Validated
    Stale --> Revoked
    Rejected --> [*]
    Revoked --> [*]
```

### E2E 工作流程（四域端到端序列）

> 說明性章節；規範性約束以 Full Spec §3（工作流程）、§5 與 registry 為準。以下四個場景覆蓋「來源變更 → 索引更新 → 跨域查詢 → 結果組裝」的完整路徑，展示各域如何透過 Shared Core 協作。

#### E2E-A：代碼變更 → 影響分析 → 測試候選

```mermaid
sequenceDiagram
    participant Dev as 開發者 / Agent
    participant GW as Gateway
    participant CI as code-intelligence
    participant GE as graph-engine
    participant RE as retrieval-engine
    participant TR as traceability-engine
    Dev->>GW: code.analyze_repository（commit SHA + parser profile）
    GW->>CI: scope 授權（code:index）→ Job(Queued)
    CI->>CI: SourceSnapshot → discover() → SupportLevel::Ported 過濾
    CI->>CI: parse → symbol resolution → call/import/dependency extraction
    CI->>GE: Staging（revision generation）→ Committing（persist to CodeGraphStore）
    GE-->>CI: fenced writer OK
    CI-->>GW: Ready + manifest
    GW-->>Dev: JobView(Ready) + CodeAnalysisManifest
    Note over TR: source revision 變更 → 受影響 TraceLink 標記 stale
    Dev->>GW: code.analyze_impact（changed refs + max_depth）
    GW->>CI: scope 授權（code:read）→ 同步
    CI->>GE: bounded traversal（edge kinds + depth limit）
    GE-->>CI: impacted entities + edge paths + scores
    CI->>RE: 混合檢索（static-embedding + BM25 + HNSW）補全上下文
    RE-->>CI: hits + provenance + freshness
    CI-->>GW: ImpactReport（impacted + paths + test_candidates + uncertainty）
    GW->>TR: 受影響 TraceLink 回傳 stale（絕不虛構最新）
    GW-->>Dev: ImpactReport + stale trace links
```

**關鍵保證**：

- 解析不完整 → completeness=partial＋diagnostics，**絕非空結果**。
- 動態呼叫 → static_possible／unresolved，**絕不升級** static_exact。
- 索引 stale → 回傳 INDEX_STALE＋observed generation，**絕不假裝最新**。
- 跨域：source revision 移動自動觸發 TraceLink
  equires_revalidation（不直接失效）。

#### E2E-B：文件 Ingest → 需求抽取 → 一致性驗證

```mermaid
sequenceDiagram
    participant Dev as 開發者 / Agent
    participant GW as Gateway
    participant DIE as document-intelligence
    participant RE as retrieval-engine
    participant TR as traceability-engine
    Dev->>GW: document.ingest（source_uri + parser profile）
    GW->>DIE: scope 授權（document:index）→ Job(Queued)
    DIE->>DIE: DocumentSourcePort 取件 → Parsing（blocks + spans + diagnostics）
    Note over DIE: 不可解析區域 = unparsed block + diagnostic（不省略）
    DIE->>DIE: Staging → Committing（Outbox + publish）
    DIE-->>GW: Ready + ParsedDocument
    GW-->>Dev: JobView(Ready)
    Dev->>GW: document.extract_requirements（document ref + extractor profile）
    GW->>DIE: scope 授權（document:analyze）→ 同步
    DIE-->>GW: Page<RequirementCandidate>（全部 proposed/unverified）
    Dev->>GW: document.review_requirement（candidate + approve + evidence）
    GW->>DIE: scope 授權（document:review）→ CAS 校驗
    DIE-->>GW: RequirementCandidate(approved) + ChangeReceipt
    GW->>TR: 新 approved requirement → 可建立 TraceLink
    Dev->>GW: document.verify_consistency（doc refs + compare_code）
    GW->>DIE: scope 授權（document:analyze）
    DIE->>RE: 跨域檢索（文件 vs 代碼事實）
    RE-->>DIE: hits + provenance
    DIE-->>GW: ConsistencyReport（findings + completeness）
    GW-->>Dev: ConsistencyReport（保留版本＋規範力＋完整衝突證據）
```

**關鍵保證**：

- PDF 影像區 = unparsed block＋diagnostic；缺 media 能力 = CAPABILITY_UNAVAILABLE，**絕非空文件**。
- LLM 抽取的 Requirement 一律 proposed／unverified；需授權 review 才能 approved。
- 一致性比對保留文件版本、規範效力、互相矛盾的完整證據；SHALL/MUST/MAY 語義不因翻譯合併而消失。

#### E2E-C：Agent 記憶生命週期 → Consolidation → 跨語言檢索

```mermaid
sequenceDiagram
    participant P as Parent Agent
    participant C as "Child Agent (depth 1)"
    participant GW as Gateway
    participant MEM as memory-domain
    participant CE as context-engine
    participant RE as retrieval-engine
    P->>GW: memory.open_agent_scope（delegation grant + budget）
    GW->>MEM: scope 授權（memory:delegate）→ 預算校驗
    MEM-->>GW: scope_id + expires_at
    GW-->>P: AgentScopeGrant confirmed
    C->>GW: memory.store_episode（session + agent + summary）
    GW->>MEM: scope 授權（memory:write）→ idempotency 校驗
    MEM->>CE: budget check（B_eff(d) 分區：WM/Core/Ring）
    CE-->>MEM: 配額確認
    MEM-->>GW: ChangeReceipt + events[memory.episode.committed]
    C->>GW: memory.search（query + scope constraints）
    GW->>MEM: scope 授權（memory:read）
    MEM->>MEM: HeuristicPlanner 分類 Intent（Recall/Lookup）
    MEM->>RE: RRF 合併（BM25 + cosine + HNSW）
    RE-->>MEM: hits + provenance + freshness
    MEM-->>GW: Page<MemoryView>（locale-aware tokenizer：中英日）
    GW-->>C: 結果（含 cross_lingual_links）
    C->>GW: memory.consolidate（episode_refs + policy）
    GW->>MEM: scope 授權（memory:consolidate）→ Job(Queued)
    MEM->>MEM: 9 階段 DAG：Cluster → ExtractFacts → CrossLingualAlign → DetectContradictions → CalibrateConfidence → **Promote**（commit point）→ WarmTranslationCache → OptimizeMemoryGraph → RescoreImportance
    Note over MEM: 只有 Promote 寫 SM；WarmTranslationCache 失敗可 retry/DEGRADED，絕不 rollback 已 commit fact
    MEM-->>GW: JobView(Completed) + SemanticFact(s)
    P->>GW: memory.close_agent_scope（scope_id）
    GW->>MEM: scope 授權（memory:delegate of parent）
    MEM-->>GW: FoldedResult + EvidenceRefs + status
    GW-->>P: sanitized FoldedResult only（無子代理私有 WM/EM）
```

**關鍵保證**：

- 父代理**只接收** FoldedResult＋EvidenceRefs，**絕不取得**子代理私有 WM/EM/未摺疊工具呼叫。
- 領域知識**不受**記憶 TTL／折疊影響（DB-005）。
- Consolidation 九階段固定順序；promotion gate 要求 confidence≥0.65 AND independent_evidence_count≥3。
- 跨語言 facts 以 CROSS_LINGUAL_EQUIVALENT 連結，不直接覆蓋原文或刪除有衝突的不同表述。

#### E2E-D：TraceLink 生命週期 → Coverage → Revalidation

```mermaid
sequenceDiagram
    participant Dev as 開發者 / Agent
    participant GW as Gateway
    participant TR as traceability-engine
    participant CI as code-intelligence
    participant DIE as document-intelligence
    Dev->>GW: traceability.propose_link（requirement → symbol + evidence）
    GW->>TR: scope 授權（trace:write）+ 兩端 read ACL
    TR-->>GW: TraceLink(Proposed)
    Dev->>GW: traceability.validate_link（link + evidence_ids）
    GW->>TR: scope 授權（trace:verify）+ source revisions valid
    TR->>TR: policy / authority 校驗 → Validated（蓋 verified_at）
    TR-->>GW: TraceLink(Validated)
    Dev->>GW: traceability.accept_link（link + accept）
    GW->>TR: scope 授權（trace:approve）→ must validated first
    TR->>TR: Validated → Accepted（evidence 轉為不可變）
    TR-->>GW: TraceLink(Accepted)
    Note over TR: source revision 移動 → requires_revalidation（不直接 invalid）
    Dev->>GW: traceability.query_coverage（requirement scope）
    GW->>TR: scope 授權（trace:read）
    TR-->>GW: CoverageReport（denominator = 授權 in-scope requirements）
    Note over TR: 未索引 / unknown source → coverage_incomplete（絕非虛假 100%）
    Dev->>GW: traceability.revalidate_stale（stale link refs）
    GW->>TR: scope 授權（trace:verify）→ Job(Queued)
    TR->>CI: 重新檢查 code 端 revision
    TR->>DIE: 重新檢查 document 端 revision
    CI-->>TR: 新 revision 狀態
    DIE-->>TR: 新 revision 狀態
    TR-->>GW: JobView(Completed) + revalidated links
    GW-->>Dev: 重驗結果（期間查詢回傳 stale，絕不虛構最新）
```

**關鍵保證**：

- 三維 validity 獨立：historical_validity（revoke 不改寫歷史）／current_applicability（endpoint heads 判定）／index_freshness（索引新鮮度）。
- Accept 後 evidence 不可變；新增 evidence 必須建立新 link revision 並重新 review。
- Coverage denominator 只包含具權限、已明確範圍的 Requirements；unknown 不得視為 covered。
- 無法判定的分析回傳 unknown／partial（ADR-022，不猜測）。

---

## 3. 系統功能

- **337 個註冊操作**（code 48 / compile 2 / database 6 / document 29 / memory 61 / namespace 19 / live 10 / peers 4 / gateway 24 / traceability 17 / system 55 / pro 41 / skill 5 / mcp_tool 4 / kanban 5 / hooks 2 / oauth 5；registry 狀態 `SCHEMA_CLOSED`），全部註冊於 `contracts/api/operation-registry.yaml`；每個操作的 request / response schema、scope、preconditions、狀態機、consistency modes、冪等、並發、錯誤碼、事件、storage ports、測試 ID 都由 registry 定義並代碼生成。
- **Code Intelligence（code 48 ＋ pro 41）**：
  - 38 語言註冊表（37 個 tree-sitter 語法；8 個偏差語言 pinned 並以 golden fixture 量測，ADR-063）；
  - **16 個 CodeGraph parity 操作**：複雜度熱點、循環依賴、熱路徑、死 import、模組摘要、模式 / 錯誤訊息搜尋、依簽名搜尋、進入點、相關測試聯結、增量檔案索引、PR 差異上下文、AI / 編輯 / 策展上下文組裝、文件來源清單、架構文件渲染；
  - **29 個 CodeGraph Pro 相容操作**（10 結構分析＋19 安全分析；重新實作而非原始碼移植；安全為啟發式偵測、標記候選模式，不取代 SAST/DAST/依賴掃瞄；`--online` 走 OSV 遠端依賴查詢，transport 失敗 degrade 為 manifest-only）。
- **Document Intelligence（document 29）**：Markdown / PDF（文本層）/ DOCX / HTML 抽取、文件關係與來源版本追蹤、`list_doc_sources`、`generate_architecture_doc`、watch 子系統。
- **Fractal Memory（memory 61；另 Namespace 19 / Live 10 / Peers 4 / OAuth 5）**：WM / EM / SM / PM 四層；FSRS 間隔重複＋TTL 衰減；三級折疊（**領域知識不受記憶 TTL / 折疊影響**）；RL 驅逐策略；context budget 與分頁；agent fractal 隔離；跨語言檢索；整合 pipeline（consolidation）與 trust 分級。
- **Traceability（traceability 17）**：TraceLink 狀態機；Requirement → Component → Symbol → TestCase → Evidence 全鏈可追溯；結果帶來源版本與可信度；`document.ingest.accepted` / `code.revision.stale` 等事件以 71 個註冊事件（封閉 payload schema；71/71 有實作發佈點，RM-E1）發出。
- **混合搜尋**：static-embedding（詞元統計向量）＋ BM25 全文＋ HNSW 近鄰，離線可用；`--embedding-model` 可選 `bge-m3-int8`（**預設**、1024d、INT8、多語）/ `qwen3-embedding-0.6b-int8`（1024d、INT8、可選）/ `bge-small`（384d）/ `jina-code-v2`（768d）/ `granite-97m`（384d）/ `static-256`（無外部權重）。ONNX 為**真實 runtime**（feature `onnx`，`ort` `load-dynamic` 於運行時載入 ONNX Runtime 並推論），但 UKMA 不自帶 ONNX Runtime 庫與模型權重（由部署側提供）；不可用時語意通道 degrade 至 static fallback。
- **4 種 surface、同一個 gateway（另加 5 種 host）**：
  - **MCP server**：`ukma --mcp`（stdio）；337 個工具的 scope / 授權 / 冪等 / 錯誤碼全由 registry 派生；`--profile` 過濾工具表面（`all` / `core` / `graph` / `memory` / `security`）。
  - **LSP server**：`ukma --lsp`（stdio，LSP 3.16）；同一 gateway、同一 registry 派生的 scope / 授權 / 錯誤碼；`ukma/<operation_id>` 自訂請求，`system.metrics` 與 MCP 共享計數。
  - **CLI**：單一 `ukma` 二進位——讀取／清單 `health` / `capabilities` / `routes` / `tools` / `describe` / `manifest`；操作派遣 `call` / `import` / `--run-tool`；維護 `worker` / `hook`；stdio 伺服器 `--mcp` / `--lsp`；setup（CodeGraph 對等）`init` / `sync` / `status` / `daemon` / `uninit` / `install` / `uninstall` / `upgrade` / `model`。
  - **HTTP server**：`ukma-server`（CLI 的 `--mcp`／`--lsp` 進程內嵌同一台）——無 async runtime；固定 worker 執行緒池（預設 8 執行緒＋256 連線排隊，`--http-workers`／`--queue-capacity` 可調）、**keep-alive**（單連線 ≤32 請求、15s idle 逾時）、每請求 30s 讀取逾時、graceful shutdown（在途請求仍回答）；可選 `--rate-limit`（429＋retry-after）、TLS（`--tls-cert`／`--tls-key`）。REST 面 `POST /api/v1/{domain}/{operation}`（讀取也是 POST）＋ `GET /api/v1/health`、`GET /api/v1/jobs/{job_id}`、`GET /api/v1/jobs/{id}/stream`（NDJSON 進度流）、`GET /metrics`（Prometheus，在 `/api/v1` 外）。
  - **Hosts（無獨立 transport、重用既有 surface）**：**VS Code 擴充**（spawn `ukma --mcp` 說 MCP stdio；memory 面板對同一進程的內嵌 HTTP）、**JetBrains 外掛**（spawn `ukma --mcp`，子進程內嵌 gateway；外掛的 REST client 對該內嵌 HTTP surface 對話——純 client、無業務邏輯；Gradle / IntelliJ build 為 SDK-gated 建置鏈（ADR-099）、未納入本倉庫驗收 gate，**不是** host）、**GitHub Action**（建置並跑 `ukma --index-cwd --run-tool`，即 CLI surface）、**DeepSeek Harness（dsh）外掛**（每專案一份長命 `ukma --mcp --index-cwd` 子進程、MCP JSON-RPC 對話，見下方 dsh 條目）、**N-API 橋接**（`ukma-napi` 的 7 個動詞全部以 HTTP 呼叫 `ukma-server` gateway、不再 in-process）。
- **22 個 agent 接線目標**：`claude-code`、`cursor`、`windsurf`、`codex`、`cline`、`copilot-vscode`、`copilot-cli`、`copilot-jetbrains`、`jetbrains`、`gemini-cli`、`opencode`、`kiro`、`hermes`、`antigravity`、`qwen-code`、`kimi-code`、`qoder`、`pi`、`ibm-bob`、`factory-droid`、`grok-build`、`dsh`——merge 寫入、重跑 no-op。另有獨立的 `ukma hook install --hook-target`（10 個目標、冪等、非阻斷）寫原生 hook 檔：`claude-code`／`cursor`／`copilot` 各得一份原生 hook 設定（Copilot 為 `.github/hooks/ukma.json`，把 4 個生命週期事件映射到 Copilot 的 Preview hook 協定、`timeoutSec` 以整秒計），`codex` 得指令區塊（hook 表面不再給 `copilot` 寫指令區塊，以免與原生 hook 雙重抓取），其餘目標經共享 MCP server 驅動。
- **DeepSeek Harness（dsh）plugin**：[dsh-ukma/](dsh-ukma/)（仿照 `dsh-codegraph`）把 UKMA 的操作（registry 337）暴露為原生 dsh 工具（curated 13 工具＋`full` 再加 17 個結構性直通＋11 個 traceability 直通＋`ukma_call` 逃生艙）。因 UKMA 的 code parse index 是 **per-process**（只有 parse cache 落盤），plugin 對每個專案持有一份**長命 `ukma --mcp --index-cwd` 子進程**並以 MCP JSON-RPC 對話（首次 `code.*` 時在同一進程跑 `analyze_repository` 建立 index），而非 per-call `--run-tool`；另可選 lifecycle hooks（`hooks` 設定旗標）：由 host 事件驅動 `session_start`／`prompt`／`error` 三個 hook（one-shot `ukma hook --platform dsh`、任何失敗皆靜默 no-op），`turn_end`／`session_end` 為誠實偏離（dsh 無原生回調）。見 [dsh-ukma/README.md](dsh-ukma/README.md)。
- **共享 daemon**：每專案一份 warm index，跨 session 共用；只委派 `tools/call`（stdio 仍由各自 session 擁有），失敗必回退、身份驗證（loopback＋bearer token）、事件偵測（Windows `ReadDirectoryChangesW`、其他平台 poll）。
- **契約閉合**：53 個封閉錯誤碼、50 個 scope、71 個事件（2026-12-31）；`ukma-contract-check` 在 Rust 中驗證（含 DOC-01..05 五項檢查）；wire schema 由 Rust 類型生成並 `--check` 驗證。
- **可重現效能量測**：`ukma-bench`（FM-010）走公開 API 存 episodes、做查詢；報告明寫量測了什麼（RSS、磁碟、1M episodes benchmark）**與沒有**量測什麼（VRAM、第二個後端、embedding 模型）。
- **發布鏈**：GitHub Release（SHA-256 驗證資產）＋ npm `ukma-cli`（trusted publishing / OIDC，附 provenance）；SBOM（CycloneDX）以 Ed25519 簽章固定。

## 目前狀態（2026-12-31，全部可機器驗證）

| 項目                                                                                                                                                                                                                  | 狀態                                                                    | 驗證方式                                                                    |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| 337 個操作（code 48 / compile 2 / database 6 / document 29 / memory 61 / namespace 19 / live 10 / peers 4 / gateway 24 / traceability 17 / system 55 / pro 41 / skill 5 / mcp_tool 4 / kanban 5 / hooks 2 / oauth 5） | 全部實作並註冊於 registry（`SCHEMA_CLOSED`）                            | `contracts/api/operation-registry.yaml`、`ukma --operations`                |
| 53 個錯誤碼（封閉集）                                                                                                                                                                                                 | registry 與實作一致                                                     | `cargo run -p ukma-contract-check`（24,975 checks / 0 failed；中位 9.72 s） |
| 29 類行為＋40 項行為 ID（共 69）                                                                                                                                                                                      | `coverage_matrix` gate 全綠                                             | `cargo test -p ukma-integration --test coverage_matrix`                     |
| 聲明層級                                                                                                                                                                                                              | `implementation_compliant` 與 `production_ready` 由證據**推導**為 true  | `claim_level` gate、`docs/implementation-status.yaml`                       |
| 儲存端口                                                                                                                                                                                                              | 11 個 port trait + GraphStore；7 個 adapter＋`ukma-domain-stores`（L3） | `crates/storage-ports`、`crates/adapters/*`、ADR-057/061/062                |
| 測試                                                                                                                                                                                                                  | ≥3,935 passed / 0 failed（281 組；2026-12-31）                          | `cargo test --workspace --all-targets --no-fail-fast`                       |

## 環境要求

- Rust stable（[rustup](https://rustup.rs)）＋ C/C++ 编译器與 linker。
- **Windows**：MSVC 工具鏈，必要時安裝 Visual Studio C++ Build Tools；若 PowerShell 腳本執行被管理員政策限制，可改由 CMD 或 VS Code task 直接執行 `cargo.exe`（無需啟用 PowerShell 腳本）。
- **Linux/macOS**：rustup 安裝 Rust stable，確認 C/C++ 編譯器與 linker 已安裝。
- 建構與運行 Rust **不需要 Python**；`scripts/gen_contracts.py` 僅 CI 的 codegen-reproducibility 步驟需要 python3。

## Get Started（安裝、接線、初始化、卸載，CodeGraph 四步對照）

與 CodeGraph 相同的四步，全部由同一個 `ukma` 二進位提供；**本體不需要 Node.js，也不需要 Python**（只有選用的 `npx` 啟動器需要 Node ≥ 18，而它只是下載並 exec 同一個二進位）。

### 1. 安裝 CLI

```powershell
# Windows (PowerShell)：一行安裝（等同 CodeGraph 的 `irm … | iex`）
irm https://raw.githubusercontent.com/jacoblight-chen/UKMA/main/scripts/install.ps1 | iex

# 或者從 checkout 跑（可帶旗標）
.\scripts\install.ps1                                        # 由 release 下載
.\scripts\install.ps1 -FromFile .\target\release\ukma.exe    # 離線／自行編譯
.\scripts\install.ps1 -Uninstall                             # 反安裝
```

```shell
# Linux / macOS：一行安裝
curl -fsSL https://raw.githubusercontent.com/jacoblight-chen/UKMA/main/scripts/install.sh | sh

# 或者從 checkout 跑（可帶旗標）
sh scripts/install.sh
sh scripts/install.sh --from-file target/release/ukma
sh scripts/install.sh --uninstall
```

```shell
# 已經有 Node？用 npx（等同 CodeGraph 的 `npx @colbymchenry/codegraph`）
npx ukma-cli                   # 下載平台二進位後直接跑 `ukma install`
npx ukma-cli init              # 其他子命令一樣轉發
```

用管線執行時**不能帶旗標**（`iex` 與 `sh` 都不傳參數）；需要 `-FromFile`／`--dir`／`-WhatIf` 等就從 checkout 跑。安裝目錄預設 Windows `%LOCALAPPDATA%\UKMA\bin`、其他 `~/.local/bin`（`-Dir` / `--dir` 可覆寫），並加入使用者 PATH（`-NoPath` / `--no-path` 可略過）。下載路徑會驗證 release 發佈的 SHA-256；**下載失敗不會在 PATH 或磁碟留下任何東西**（安裝目錄若由本次建立且仍為空會一併移除），目標位置若有損壞的舊檔會被視為「未安裝」而不是讓安裝器崩潰。

`npx` 啟動器（[npm/](npm/)）**只有下載與 exec**，沒有任何 code-graph 邏輯：`$UKMA_BIN` 可直接指定現成二進位（不下載），`$UKMA_BIN_DIR`（預設 `~/.ukma/bin`）放快取；SHA-256 不符或下載失敗會清掉半成品並回報。npm 發佈由 release workflow 以 trusted publishing（OIDC，附 provenance）執行，設定了 `NPM_TOKEN` 時退回 token 路徑；細節見 `scripts/publish_npm.ps1` / `scripts/publish_npm.sh`。

升級：`ukma upgrade`（`--check` 只看有無新版；`--from <file> [--sha256 <hex>]` 離線更換；`--dry-run` 只顯示）。固定版本：`ukma upgrade --manifest https://github.com/jacoblight-chen/UKMA/releases/download/v0.2.1/latest.json`。下載走**進程內 HTTP 客戶端**（`ureq`，10s 連線／300s 總逾時），**不需要系統 `curl`**。release 版面契約：`ukma-<triple>.zip`（內含 `ukma` / `ukma.exe`）＋ `ukma-<triple>.zip.sha256`、裸二進位 `ukma-<triple>[.exe]` ＋ `.sha256`（給 `npx` 用），以及 `latest.json`（`{"version": "...", "assets": {"<triple>": {"url": ..., "sha256": ...}}}`），`ukma upgrade` 讀取後者；`.github/workflows/release.yml` 在推送 `v*` tag 時產出這些資產。

### 2. 接線 agent（自動偵測、merge 寫入）

```shell
ukma install                   # 只接偵測到的 agent
ukma install --target cursor   # 指定 agent（可重複；`--target all` 全部支援項）
ukma install --dry-run         # 只顯示會改什麼，不寫檔
ukma install --no-rules        # 只寫 MCP 設定，不寫規則檔
```

每個設定檔都是 **merge**：其他 server、其他金鑰原樣保留；重跑為 no-op。支援 22 個目標：`claude-code`、`cursor`、`windsurf`、`codex`、`cline`、`copilot-vscode`、`copilot-cli`、`gemini-cli`、`opencode`、`kiro`、`hermes`、`antigravity`、`qwen-code`、`kimi-code`、`qoder`、`pi`、`ibm-bob`、`factory-droid`、`grok-build`、`dsh`、`copilot-jetbrains`、`jetbrains`。

- **Hermes Agent**：寫 `$HERMES_HOME/config.yaml`（預設 `~/.hermes/config.yaml`）的 `mcp_servers:` 區塊，其他 server 與鍵原樣保留；`mcp_servers:` 若寫成單行 mapping 會**拒絕修改**並說明原因，而不是把使用者的檔案重排。項目自帶 `command`／`args` 以外的鍵（timeout、env、`enabled`）時視為使用者所有，只回報不覆寫。
- **Antigravity IDE**：寫 Antigravity 的 MCP 設定，且**不加 `type` 欄位**（Antigravity 會拒絕帶 `type` 的項目）。偏好 `~/.gemini/config/mcp_config.json`（已遷移：有 `~/.gemini/config/.migrated` 或該檔存在），否則寫舊路徑 `~/.gemini/antigravity/mcp_config.json`；`ukma uninstall` **兩條路徑都掃**，避免舊位置留下接線。
- `jetbrains` 是 REST client 而非 MCP client，會被標記為 skipped 並說明原因。

Hermes 與 Antigravity 沒有 UKMA 專屬規則檔（Hermes 的行為來自 `$HERMES_HOME` 設定；Antigravity 與 Gemini CLI 共用 `~/.gemini/GEMINI.md`，那是我方不該覆寫的使用者檔案），因此這兩個目標只寫 MCP 設定。

### 3. 初始化專案

```shell
cd your-project
ukma init                      # 建 .ukma/project.json + .ukma/index.db（並回報 revision）
ukma sync                      # 增量刷新：只讀 (size, mtime) 變了的檔
ukma sync --verify             # 逐檔比對內容雜湊（抓同尺寸＋時間戳被還原的編輯）
ukma status                    # 唯讀：目前 revision ＋ 尚未同步的檔案 ＋ daemon 狀態
ukma sync --force              # 丟掉快取、整棵樹重掃
ukma daemon start              # 選用：讓多個 session 共用一份 warm index
```

`ukma init`／`ukma sync` 把整棵樹的快照寫進 `.ukma/index.db`（SQLite、WAL）：每個檔案一列 `(size, mtime_ns, sha256, content)`，另加 snapshot metadata（revision、檔案數、掃描範圍）。`ukma status` 顯示 revision、scope、parse 條目數、`### Pending sync:`、daemon 狀態；daemon 端的 pending 以 `ukma daemon status` 的 revision／syncs 呈現，不逐檔列出。

**MCP 回應 banner**：`tools/call` 回應會附上 pending 檔案的 banner（**只 stat 回應中提到的路徑**，比對快照記錄的 `(size, mtime)`，不做逐次全樹掃描）。這是 **additive** 的 MCP 內容變更（多一個文字區塊），已取得 owner 核准；信封與操作 registry／schema 未改動。取捨與盲點：

- 回應沒提到的 pending 檔案不會被列出（換取每次呼叫零全樹掃描）；要完整清單請用 `ukma status` 的 `### Pending sync:`（`--verify` 可連 stat 沒動的檔案一起驗）。
- stat 判斷本身的盲點（同尺寸＋時間戳被還原）由 `ukma sync --verify`／`ukma status --verify` 補上：它**讀每個檔案**比對內容雜湊。
- 快取新鮮度：預設靠 `(size, mtime_ns)` 判斷（與 `git status` 相同的取捨）；`.ukma/index.db` 只是快取，可隨時刪除（`ukma sync --force` 即重建，parse 條目一併清掉）；**不要提交進版本庫**。

### 4. 卸載

```shell
ukma uninstall --yes            # 解除所有 agent 接線 ＋ 刪掉 ukma 本體（CodeGraph 語意）
ukma uninstall --yes --keep-cli # 只解除接線，保留 CLI
ukma uninstall --dry-run        # 只顯示會刪什麼、改什麼
ukma uninit --yes               # 移除某個專案的 .ukma/（會先停掉該專案的 daemon）
```

`--remove-cli` 仍被接受（等同預設行為的顯式寫法）。刪不到自己的情況有明確處理：Windows 上正在執行的映像不能刪，但可以改名——安裝路徑照樣被清空（留下一個 `.old`，下次安裝／卸載會清掉），報告會寫出實情而不是假裝成功。手動改過的規則檔不會被刪；專案目錄一律留給你用 `ukma uninit` 決定。

### 5. 共享 daemon（多個 session 共用一份 warm index）

每個 `ukma --mcp` 都是一個**獨立進程**：各自載入快取、各自建 gateway。多開幾個 session 就等於多份 in-memory index。共享 daemon 把「已建好的 index」放進**一個**常駐進程，其他 session 只把 `tools/call` 委派過去：

```shell
ukma daemon start               # 背景啟動（挑一個 loopback port，寫 .ukma/daemon.json）
ukma daemon status              # pid / port / revision / watcher / sync 次數 / 請求數
ukma daemon stop                # 關閉並刪掉 handle
UKMA_DAEMON_IDLE_SECS=300 ukma daemon start   # 閒置多久自動結束（10s–24h，預設 1800）
UKMA_DAEMON_POLL_SECS=5 ukma daemon start     # 沒有原生 watcher 時的輪詢間隔（預設 2s）
```

啟動後，在專案內執行的 `ukma --mcp` 會自動委派，stderr 印 `ukma: delegating tool calls to the project daemon`；**沒有 daemon 時行為完全不變**。

- **變更偵測**：Windows 上用 `ReadDirectoryChangesW`（真事件，閒置零成本）；其他平台用 `UKMA_DAEMON_POLL_SECS`（預設 2 秒）的 stat 輪詢。事件有 300ms debounce（編譯器連寫上千檔只觸發一次 refresh），另外 30 秒一次安全輪詢補漏。樹一變就增量 `sync` 並換掉 gateway（不重開 session）。
- **並行**：一個連線一個 thread，慢查詢或沉默的客戶端不會擋住其他 session（warm state 仍由 `Mutex` 序列化，保證同一份 index 不被並改）。
- **誰可以委派**：只有「所有索引／搜尋選項都是預設值」的 session（沒 `--exclude`／`--max-files`／`--index-cwd`／`--workspace`／`--embedding-model`／`--graph-only`／`--no-cache`／`--watch`／`--online`）。否則各自建 gateway——**委派不得改變答案**。
- **失敗一定回退**：daemon 連不上、token 不對、回應壞掉 → 該次呼叫改用 session 自己的 gateway（結果仍然正確，只是沒有加速），stderr 不會靜默。
- **身分驗證**：只綁 `127.0.0.1` 的臨時埠，且每個請求都要帶 `.ukma/daemon.json` 裡的 bearer token（Unix 上檔案權限 `0600`）；token 不對回 `unauthorized`。
- **生命週期**：handle 檔在 `.ukma/daemon.json`；程序被 `kill -9`、重開機留下的**過期 handle 會在下次偵測時自動刪除並可重啟**。`ukma uninit` 會先停掉 daemon（它也持有 `index.db`），再刪 `.ukma/`。daemon 的 stderr 寫在 `.ukma/daemon.log`。閒置判斷只在**沒有請求在飛**時生效。

設計選擇（刻意如此，不是缺口）：

- **不是 MCP transport proxy**：stdio 仍由各自的 session 擁有（`initialize`／`tools/list`／profile 過濾都在本地），只有 `tools/call` 會過 daemon。把整條協議搬進共享進程等於讓一個客戶端的協議狀態影響其他客戶端——與 per-project 隔離的目標相反。
- **per-project**：一個專案一個 daemon，不跨專案共用（tenant／project 隔離優先）。

## 快速開始

```shell
git clone https://github.com/jacoblight-chen/UKMA.git && cd UKMA
cargo check --workspace --all-targets   # 確認編譯
cargo run -p ukma-server -- --health    # 健康負載
cargo run -p ukma-cli -- tools          # 列出 337 個操作
```

### 範例與工具

```shell
cargo run -p code-intelligence --example parsed -- rust <file.rs>   # 解析範例（另有 cst / nodes）
cargo run -p ukma-bench -- --episodes 2000 --queries 500 --out bench.json
cargo run -p ukma-wire-schema -- --check             # wire.schema.json 與 Rust 類型對齊
cargo run -p ukma-release-evidence -- check          # SBOM/inventory 派生文件對齊（drift 時先跑 `cargo run -p ukma-release-evidence` 重新生成）
```

`ukma-bench` 是可重現的效能 harness（FM-010）：走公開 API 存 episodes、做查詢，報告明寫量測了什麼、**沒有**量測什麼（RSS/VRAM、第二個後端、embedding 模型）。

## 啟動與執行

### 1. HTTP 伺服器（開發預設；embedded 儲存後端 profile A）

無 async runtime：固定 worker 執行緒池（預設 8 執行緒）＋有界連線排隊（256），**keep-alive**（單連線 ≤32 請求、15s idle 逾時），每請求 30s 讀取逾時，graceful shutdown（在途請求仍回答而非中斷）；可選 `--rate-limit`（429＋retry-after）、TLS（`--tls-cert`／`--tls-key`）。CLI 的 `--mcp`／`--lsp` 進程內嵌同一台 server（埠由 workspace 根確定性地推出；bind 失敗時 degrade 為 stdio-only）。

```shell
cargo run -p ukma-server                        # 監聽 127.0.0.1:8080
cargo run -p ukma-server -- serve --addr 0.0.0.0:9090
cargo run -p ukma-server -- --manifest          # 輸出 tool-manifest.json
cargo run -p ukma-server -- --operations        # 列出暴露的操作 id
cargo run -p ukma-server -- --help
```

REST 面（spec §7）：

- 所有 domain 操作都是 `POST /api/v1/{domain}/{operation}`（讀取也是 POST）
- `GET /api/v1/health`、`GET /api/v1/jobs/{job_id}`、`GET /api/v1/jobs/{job_id}/stream`（NDJSON 進度流，M9-S17）、`GET /metrics`（Prometheus 抓取面，ADR-072，刻意在 `/api/v1` 外）
- 請求體是**完整的請求封包**（完整欄位契約以 `contracts/schema/v1/wire.schema.json` 與 `contracts/fixtures/v1/` 的 fixture 為準）：`api_version`（即 `"1"`）＋ `operation`（registry 的 operation id，必須與路由相符）＋ `context`（`request_id`／`trace_id`／`scope`／`principal_id`／`scopes`／`consistency`；manifest 標記 `idempotency_key_required` 的 operation 還要有 `idempotency_key`）＋ `input`
- operation 的 POST 以封包 `context` 的分身與 scope 為準（dev 檔案 gateway 信任封包的 `scopes`）；`x-ukma-tenant-id`、`x-ukma-project-id`、`x-ukma-principal-id`、`x-ukma-scopes`（逗號分隔）、`x-ukma-trace-id` 這些請求頭**只有 `GET /api/v1/jobs/{job_id}` 會讀取**
- 完整的真實路由以 `cargo run -p ukma-cli -- routes` 輸出為準；每個操作的路徑、方法、scope 都由 registry 派生，伺服器不另行聲明

示例（`memory.store_episode`，MAPI-06；列舉值用 snake_case；此操作要求 `context.idempotency_key`）。`input` **就是該 operation 的輸入類型本身**（封包不再多包一層）；少數 operation 的輸入類型內部自帶 `input` 欄位（例如 `StoreEpisode` 就有 `input` 欄位，所以此處是 `input.input`）：

```shell
curl -s -X POST http://127.0.0.1:8080/api/v1/memory/store_episode \
  -H "content-type: application/json" \
  -d '{
    "api_version": "1",
    "operation": "memory.store_episode",
    "context": {
      "request_id": "curl-1",
      "trace_id": "trace-curl",
      "scope": { "tenant_id": "tenant-dev", "project_id": "project-dev" },
      "principal_id": "principal-dev",
      "scopes": ["memory:write"],
      "consistency": "eventual",
      "idempotency_key": "episode-1"
    },
    "input": {
      "input": {
        "session_id": "s-1", "agent_id": "agent-dev", "agent_depth": 0,
        "episode_type": "conversation_turn", "summary": "hello ukma",
        "full_text_ref": null, "key_facts": ["ukma is rust-first"],
        "outcome": "success", "source_refs": [], "importance_score": 0.8,
        "language": "en", "evidence": []
      }
    }
  }'
```

首次呼叫回 `changed: true` 與 `events: ["memory.episode.committed"]`；重放同一請求回 `changed: false`、`events: []`（冪等）。

### 2. CLI（與伺服器走同一個 gateway）

CLI 已合併為單一 `ukma` 二進位（`cargo build -p ukma-cli --release` → `target/release/ukma`），與 `ukma-server` 走同一個 gateway：

```shell
cargo run -p ukma-cli -- health               # 健康負載
cargo run -p ukma-cli -- manifest            # tool manifest
cargo run -p ukma-cli -- capabilities        # system.capabilities
cargo run -p ukma-cli -- routes              # 真實 REST 路由
cargo run -p ukma-cli -- tools               # 337 個操作
cargo run -p ukma-cli -- --mcp               # MCP stdio 伺服器
```

## Language Support

38 個語言進入同一個註冊表、同一個通用 tree-sitter 抽取引擎，**不需要逐語言設定**：Rust、Python、Go、Java、JavaScript / TypeScript、C、C++、C#、PHP、Ruby、Scala、Swift、Kotlin、Clojure、CSS、Elixir、Elm、Erlang、Fortran、Bash、Solidity 等。每語言一個宣告式 spec（節點 kind → 符號／呼叫／定義抽取規則），新增語言是資料變更、不是新邏輯。8 個語法偏差語言（7 個 pinned 非 baseline crate ＋ kotlin ng fork）以 golden fixture 量測（ADR-063）。

## CLI 旗標與 profile

**索引選項**（`ukma --mcp`／`ukma init`／`ukma sync` 共用）：

- `--workspace <dir>`：可重複多根；合併多根、path 去重（第一個根勝出）。
- `--exclude <glob>`：可重複，附加在內建排除集（~47 目錄＋二進位/機密 glob）之上。
- `--max-files <n>`：索引檔案數上限（在內建 skip 之後截斷）。
- `--watch`：以 mtime 輪詢（2s）偵測變更並重新索引。**兩種語意**：（a）`--mcp --watch`（含根目錄）→ 建立**可熱切換** gateway，把重新索引**熱切換**到活著的 stdio MCP session（CodeGraph `--watch` parity，已升級為 live hot-swap）；（b）`--watch`（非 MCP，含根目錄）→ 一次指令跑完後輪詢重索引（落盤、非熱切換）。

**Tier 2+ 搜尋/嵌入策略**（CodeGraph `--split-identifiers` / `--full-body-embedding` / `--graph-only` 對齊，僅對索引後的樹生效）：

- `--split-identifiers` / `--no-split-identifiers`：camelCase 識別字切分（`getUserById` → `get user by id`）；**預設切分**（維持既有 tokeniser）。
- `--full-body-embedding` / `--no-full-body-embedding`：把符號的**原始碼函式體**納入語料庫再嵌入（依 `definition` 行範圍自索引來源擷取）；**預設關**（維持既有 name/qualified/signature 語料庫；與 CodeGraph 預設 `true` 不同，為保留既有行為）。
- `--graph-only`：僅結構（keyword/BM25）排序，略過 static-semantic 通道；**預設關**。

**`--profile` 工具表面過濾**（CodeGraph `--profile` 對齊，搭配 `--mcp` 過濾曝露的 MCP 工具；不是 exclude 預設集）：

- `all`（預設）：全部 337 個工具。
- `core`：8 個搜尋/上下文工具（`find_symbols`、`get_symbol`、`get_ai_context`、`get_edit_context`、`get_curated_context`、`search_by_pattern`、`search_by_error`、`find_by_signature`）。
- `graph`：17 個結構/圖/impact/PR 工具（callers/callees/deps/impact/compare/circular/hot/dead/entry/related/complexity/module/index_files/pr_context/analyze_repository/get_analysis_job/find_references）。
- `memory`：28 個 `memory.*` ＋ 17 個 `document.*` 工具。
- `security`：社群版**空**（UKMA 不實作 CodeGraph Pro 的 security 工具）。
- 不在 profile 內的工具：`tools/list` 不列出、`tools/call` 以 `-32602 not in active profile` 拒絕。

**`--embedding-model` 與 memory gate（CodeGraph 對齊）**：CLI 接受 `bge-m3-int8`（**預設**、1024d、INT8 量化、多語）、`qwen3-embedding-0.6b-int8`（1024d、INT8 量化、可選）、`bge-small`（384d）、`jina-code-v2`（768d）、`granite-97m`（384d）、`static-256`（無外部權重、離線）。ONNX 為**真實 runtime**（feature `onnx`，`ort` `load-dynamic` 於運行時載入 ONNX Runtime 並推論），但 UKMA 不自帶 ONNX Runtime 庫與模型權重（由部署側提供）；ONNX 不可用時語意通道 degrade 至 static fallback。`CODEGRAPH_SKIP_MEMORY_CHECK` 為 ONNX ~1.5GB RAM gate 開關：未設定時啟動前探測可用記憶體，不足時 degrade 至 `GraphOnly`；設定後略過 gate（用於已知記憶體充足的部署）。ONNX 模型**按需**以 `ukma model install <name>` provisioning（離線 `--from <dir>` 或已固定 sha256 的網路下載；`ukma model list` / `status` 查狀態）——預設不內含權重，未 provisioning 時 degrade 至 static fallback。

**AI agent 規則檔**（CodeGraph 對齊）：`agent-rules/` 提供 Claude、Cursor、Windsurf、Codex、Cline 五份專屬規則檔，加上 `agent-rules/common/UKMA.md`（供 Copilot CLI、Gemini CLI、opencode、Kiro 使用）；`ukma install` 會把它們寫到各 agent 的規則位置（`--no-rules` 可略過），手動 `cp agent-rules/<agent>/UKMA.md` 仍然可用。用法與 intent→tool 對照表見 `agent-rules/README.md`。

## CodeGraph 對照（parity）

UKMA 實作了 CodeGraph 的核心執行路徑（Tier 0–3）、16 個 CodeGraph parity 操作與 **29 個 CodeGraph Pro 相容 operations**（10 結構分析＋19 安全分析，相容而非移植），使 CodeGraph 的常用人格能在 UKMA 上運行。

**已覆蓋（16 個 parity 操作）**：

| 域       | 操作                                    | 對應 CodeGraph 能力           |
| -------- | --------------------------------------- | ----------------------------- |
| code     | `analyze_complexity`                    | 複雜度報告（圈複雜度熱點）    |
| code     | `find_circular_deps`                    | 循環依賴偵測                  |
| code     | `find_hot_paths`                        | 熱路徑（高扇入/扇出）         |
| code     | `find_dead_imports`                     | 死 import 偵測                |
| code     | `get_module_summary`                    | 模組摘要                      |
| code     | `search_by_pattern` / `search_by_error` | 模式 / 錯誤訊息搜尋           |
| code     | `find_by_signature`                     | 依簽名（參數數/回傳型別）搜尋 |
| code     | `find_entry_points`                     | 進入點偵測                    |
| code     | `find_related_tests`                    | 相關測試聯結                  |
| code     | `index_files`                           | 增量檔案索引                  |
| code     | `pr_context`                            | PR 差異上下文（base→head）    |
| code     | `get_ai_context` / `get_edit_context`   | AI/編輯上下文組裝             |
| code     | `get_curated_context`                   | 策展上下文                    |
| document | `list_doc_sources`                      | 文件來源清單                  |
| document | `generate_architecture_doc`             | 由代碼事實渲染架構文件        |

搜尋以**混合**方式實作：static-embedding（詞元統計向量）＋ BM25 全文 ＋ HNSW 近鄰（`retrieval-engine`），不依賴外部 embedding 模型或 ONNX 執行時。

**CLI 旗標 parity**（CodeGraph CLI 對齊，均已實作＋Rust 測試）：

| 旗標                    | CodeGraph 語意                                     | UKMA 實作                                                                       |
| ----------------------- | -------------------------------------------------- | ------------------------------------------------------------------------------- |
| `--workspace`           | 可重複多根                                         | 合併多根、path 去重（第一個根勝出）；快取／`status`／banner 同樣支援多根        |
| `--exclude`             | 可重複 glob                                        | 附加在內建排除集之上                                                            |
| `--max-files`           | 檔案上限（預設 5000）                              | 索引上限（多根時每個 root 各自計算）                                            |
| `--watch`               | mtime 輪詢重索引                                   | 2s 輪詢、重索引；`--mcp --watch`（含根）→ 從快照快取起跑並 live hot-swap        |
| `--profile`             | **工具表面過濾**（all/core/graph/memory/security） | 同一語意：過濾 MCP 工具表面（core=8、graph=17、memory=45、security=19）         |
| `--split-identifiers`   | camelCase 切分（預設 on）                          | `tokenize`（切分）vs `tokenize_raw`（不切分）                                   |
| `--full-body-embedding` | 函式體嵌入（CodeGraph 預設 on）                    | 依 `definition` 行範圍自來源擷取函式體納入語料庫（UKMA 預設 off，保留既有行為） |
| `--graph-only`          | 僅結構、無嵌入                                     | 僅 keyword/BM25 通道排序                                                        |
| 內建排除集              | ~47 目錄 ＋ 二進位/機密 glob                       | 同集                                                                            |

**Setup 命令 parity**（CodeGraph `install` / `init` / `uninstall` / `uninit` / `upgrade` 對齊，均已實作＋Rust 測試）：

| CodeGraph                                                                 | UKMA                                                                                                                          | 差異（誠實邊界）                                                                                                                                             |
| ------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `install.sh` / `install.ps1` / npm                                        | `scripts/install.sh` / `scripts/install.ps1`（含 SHA-256 驗證、`--from-file` 離線安裝、PATH 設定）＋ `npm/`（`npx ukma-cli`） | 一行安裝與 `npx` 啟動器都有；`npx` 只是下載＋exec 同一個二進位，npm 發佈走 trusted publishing（OIDC，`NPM_TOKEN` 為 fallback，見 `scripts/publish_npm.ps1`） |
| `codegraph upgrade`                                                       | `ukma upgrade [--check] [--from <file>] [--sha256 <hex>]`                                                                     | 下載在進程內完成（`ureq`），**不需要 `curl`**；`--from` 供完全離線的環境                                                                                     |
| `codegraph install`（自動偵測 9+ agent）                                  | `ukma install [--target <id>\|all] [--dry-run] [--no-rules]`                                                                  | 21 個可設定目標（含 `hermes`、`antigravity`、`dsh`、`jetbrains`）                                                                                            |
| `codegraph init`（建 `.codegraph/` 並建圖）                               | `ukma init [dir] [--workspace/--exclude/--max-files]`                                                                         | 建 `.ukma/` manifest ＋ `.ukma/index.db` 快照；索引仍標記為 dirty snapshot                                                                                   |
| `codegraph sync`（增量、只重解析變更檔）                                  | `ukma sync [--force] [--verify]`（stat 預篩 ＋ content hash，只讀變更檔；parse 結果以內容雜湊為鍵持久化）                     | 多根專案同樣走快取；`--verify` 逐檔驗內容；`ukma status` 顯示 pending                                                                                        |
| `codegraph status`（節點/邊/檔案數、pending）                             | `ukma status [--verify]`（revision、scope、parse 條目數、`### Pending sync:`、daemon 狀態）                                   | daemon 端的 pending 以 `ukma daemon status` 的 revision／syncs 呈現，不逐檔列出                                                                              |
| `codegraph daemon`（長駐、跨 session 共用、`CODEGRAPH_NO_DAEMON=1` 關閉） | `ukma daemon start\|stop\|status` ＋ `UKMA_DAEMON_IDLE_SECS`／`UKMA_DAEMON_POLL_SECS`                                         | 只委派 `tools/call`（stdio 仍由各 session 擁有）；環境變數式關閉不需要——沒 daemon 時自動回退                                                                 |
| `codegraph uninstall` / `uninit`                                          | `ukma uninstall --yes [--keep-cli\|--remove-cli]` / `ukma uninit --yes`                                                       | 預設同時刪 CLI（與 CodeGraph 相同），`--keep-cli` 保留；手改規則檔不會被刪；`uninit` 先停 daemon 再刪 `.ukma/`                                               |

**CodeGraph Pro 相容 operations（29 個，相容而非移植）**：

UKMA 以 `pro` domain 提供 29 個 read-only 的 CodeGraph Pro 相容 operations（`code:read` scope、`immutable_snapshot` 並發、`PRO-01...PRO-29` 測試集）。`--profile security` 暴露 19 個安全分析器；`ukma_system_capabilities` 回報 `pro: 29`。

| 類別           | 操作（registry `domain.operation`）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 結構分析（10） | `pro.analyze_coupling`、`pro.find_unused_code`、`pro.find_duplicates`、`pro.find_similar`、`pro.cluster_symbols`、`pro.compare_symbols`、`pro.cross_project_search`、`pro.mine_git_history`、`pro.mine_git_history_for_file`、`pro.search_git_history`                                                                                                                                                                                                                                                                                                                                                                        |
| 安全分析（19） | `pro.scan_security`、`pro.security_control_flow`、`pro.security_trace_data_flow`、`pro.security_generate_sbom`、`pro.security_audit_deps`、`pro.security_check_unchecked_returns`、`pro.security_check_resource_leaks`、`pro.security_check_misconfig`、`pro.security_check_input_validation`、`pro.security_check_error_exposure`、`pro.security_scan_iac`、`pro.security_check_licenses`、`pro.security_check_secrets_entropy`、`pro.security_detect_injection`、`pro.security_check_search_path`、`pro.security_check_crypto`、`pro.security_export_sarif`、`pro.security_orchestrated_scan`、`pro.security_codeql_warmup` |

**限制（外部依賴或刻意選擇，不是待辦）**：

- **CodeGraph Pro**：UKMA 提供 Pro **相容 operations（重新實作，非原始碼移植）**。安全分析為**啟發式偵測**（模式覆蓋較廣，標記候選模式、**不證明**漏洞存在），亦不取代 SAST/DAST/依賴掃瞄；`--online`（feature `osv`）執行 OSV/依賴遠端查詢（網路操作，不在離線範圍），transport 失敗時 degrade 為 manifest-only。UKMA 不實作 CodeGraph Pro 的商業訂閱能力。
- **ONNX embedding 模型**：**真實 runtime**（feature `onnx`，`ort` `load-dynamic`）已實作。模型**按需 provisioning**：`ukma model install <name>` 依 `models/manifest.json`（內嵌、可 `--manifest` 覆蓋）把模型裝進正規目錄（static → `~/.codegraph/static_models/jina-code-static-256`、onnx → `~/.codegraph/onnx_models/<name>`＋`model.json` ledger），**離線** `--from <dir>` 或**已固定 sha256** 的網路下載（無固定 digest 時**拒絕下載**、fail-closed），`LICENSE` 一律由內嵌 Apache-2.0 原文寫入；`ukma model list` / `status` 誠實回報已裝 / 未裝。runtime 在 `UKMA_ONNX_MODEL_PATH` 未設時**自動解析** onnx ledger 目錄。**預設仍為 static fallback**（權重不在預設安裝內）；ONNX Runtime 庫仍由部署側提供（`load-dynamic` 於運行時載入）；不可用時 degrade 至 static fallback。
- **JetBrains 外掛**：提供**完整、可建置結構＋per-tool result rendering**（tool window 顯示 reachability、依 domain 分組的 `ukma_*` 清單、以及每個 `ukma_*` operation 的參數編輯＋結果 pane＋**Run**；action、薄 REST client 皆註冊於 `plugin.xml`，含 `since-build 241`）。`build-plugin.ps1` / `build-plugin.sh` 依 `UKMA_JETBRAINS_SDK` gate 產出 `.zip`＋跑 `smoke.sh`；`DISTRIBUTING.md`＋`marketplace/` 備妥自分发（GitHub Releases）與 Marketplace 素材。Gradle/IntelliJ build **未在本倉庫驗收 gate 執行**（需 IntelliJ SDK 下載，CI gate G-111 無 SDK 時 `sdk: skipped`、不宣稱 parity），可分發 .zip 的宣稱**僅在存在綠色 runner 時成立**；Marketplace **上架**屬營運/品牌決策（JetBrains 帳號、審核、命名、版本策略），非程式碼缺口。
- **不需要新增 crate**：本倉庫的 SBOM 以 Ed25519 簽章固定，私鑰不入庫，因此不能為了「更漂亮的實作」新增套件（例如跨平台 watcher crate）。這正是 daemon 用 Win32 `ReadDirectoryChangesW`（Windows）＋可調輪詢（其他平台）而不是 `notify` 的原因；HTTP 下載則重用已在 workspace 內的 `ureq`。
- **`--watch`（非 MCP）**：沒有活著的 session 可熱切換，因此就是落盤重索引；`--mcp --watch` 才是熱切換，且現在**從快照快取起跑**。
- **耐久性/跨進程**：in-memory 索引是當前樹的 dirty snapshot（無耐久性聲明）；持久化走 Profile B（SQLite）或 Profile C（PostgreSQL＋Qdrant＋Neo4j）。
- **Profile A 的 document source 是 in-memory（dev-only）**：dev gateway 的 `DocumentSourcePort` 是 `InMemoryDocuments`——**不會**從 `source_uri` 拉取內容；artifact 必須先存在於記憶體 store（例如測試透過 `put` 預先灌入）。因此 dev profile 下 `document.ingest` 對未預先灌入的 artifact 會回 `SOURCE_UNAVAILABLE`（registry 未宣告此 code，依 closed-set 契約以 `INTERNAL`＋warning 上報）；要端到端跑 document 域，請接真實的 `DocumentSourcePort` 實作（Profile B/C 部署）或以測試注入 artifact。

## AI 模型設定（LLM / VLM / 媒體 provider）

UKMA **不綁定任何特定模型**；所有 AI 能力都是**可選**的，未配置時誠實 fail-closed（`MODEL_UNAVAILABLE` / `unwired`），其餘功能照常。AI 分三層、彼此獨立：**LLM（chat 生成）**、**VLM（視覺）**、**嵌入模型（on-device 語意檢索）**，加上**媒體 provider**（OCR 等能力，不是 LLM）。

> **統一設定檔（ADR-105）**：所有設定（含以下模型接線）統一收進 `.ukma/ukma.json` / `~/.ukma/ukma.json`；完整範本、逐欄環境變數對映與硬規則見 [docs/UKMA_Configuration_Template.md](docs/UKMA_Configuration_Template.md)。舊的 `~/.ukma/llm.json` / `~/.ukma/db.json` 已棄用（`ukma config migrate` 搬遷）。

### LLM（chat）— 單一 process-wide provider

整個進程**只有一個** LLM provider（`LlmRuntime`，ADR-090），避免同一進程對兩個不同模型；所有 LLM 消費者（`memory.chat`、`memory.extract`、`memory.fold`、`memory.consolidate`、code-intelligence 的 query planner）共用它。

**build feature（誠實邊界，重要）**：LLM chat 路徑是 **`openai` build feature，預設關閉**（`ukma-mcp/chat` 與 `ukma-server/openai` 皆 off by default）。`ukma llm-setup` 只寫設定檔、`--check` 只探測端點（**不經過** binary 的 adapter），所以「設定完成」≠「能跑」——未啟用 `openai` 的 binary 會讓 `LlmRuntime` 誠實停留在 `provider: None`（`system.capabilities` 回報 `unwired`），`memory.chat` 等以 `MODEL_UNAVAILABLE` 回應，而非假裝有模型：

```bash
# 啟用 LLM 的 release build
cargo build --release -p ukma-cli --features ukma-server/openai
```

**配置方式（每欄位：環境變數優先於設定檔）**：

| 欄位         | 環境變數                | 說明                                               |
| ------------ | ----------------------- | -------------------------------------------------- |
| base_url     | `UKMA_LLM_BASE_URL`     | OpenAI 相容端點（`.../v1`）                        |
| api_key      | `UKMA_LLM_API_KEY`      | 憑證（**從不出現在**報告／note／錯誤訊息，INV-18） |
| model        | `UKMA_LLM_MODEL`        | 模型 id                                            |
| timeout_secs | `UKMA_LLM_TIMEOUT_SECS` | 每呼叫逾時（預設 120s）                            |

設定檔：`~/.ukma/llm.json`（或 `UKMA_LLM_CONFIG` 覆寫路徑），由 `ukma llm-setup` 寫入，形狀 `{base_url, api_key, model, timeout_secs}`；**任何 OpenAI 相容的 `/chat/completions` 端點都可**（含自架）。內建 5 個 preset（`ukma llm-setup --list-presets`）：`openai`（gpt-4o-mini）、`deepseek`（deepseek-chat）、`anthropic`（claude-3-5-sonnet）、`openrouter`、`local`（Ollama）。

```bash
ukma llm-setup --base-url https://api.openai.com/v1 \
  --api-key "$OPENAI_API_KEY" --model gpt-4o-mini --check   # 寫入（merge，不清空未傳的欄位）＋探測端點
ukma llm-setup --show                                      # 顯示現況（api_key masked）
```

**能力 block**（`system.capabilities`，需 `system:read` scope）：`{"status":"wired","provider":<id>,"model":...}` 或 `{"status":"unwired"}`（環境變數未設時附 `missing <vars>` note，**不附值**）。

**function-calling 是 best-effort**：模型沒有 tool-calling 能力也能跑（recall-only 路徑），有則 best-effort 解析 `tool_calls`。

**reasoning model 注意**：`OpenAiLlm` 只讀 `choices[0].message.content`；若 model 是 reasoning 型、budget 被 `reasoning_content` 吃光，可見 `content` 可能為空／過短——這**不是** LLM 未接線，應先查 `warnings` 再下結論。

### VLM（vision）

獨立於 LLM 的 `VlmRuntime`；`UKMA_VLM_BASE_URL` / `UKMA_VLM_API_KEY` / `UKMA_VLM_MODEL`（同一 `openai` build feature），同樣 `wired` / `unwired` 能力 block。

### 媒體 provider（非 LLM；`document.describe_media` 的能力）

OCR 等**能力**走選配 `media` feature，**不是** LLM：

| 能力               | 開關                               | 設定                                                              |
| ------------------ | ---------------------------------- | ----------------------------------------------------------------- |
| 本機 Tesseract OCR | feature `media`（`ocr-tesseract`） | `UKMA_TESSERACT_BIN`                                              |
| HTTP 媒體服務      | feature `media`（`http-media`）    | `UKMA_MEDIA_BASE_URL` / `UKMA_MEDIA_API_KEY` / `UKMA_MEDIA_MODEL` |

未部署時 `document.describe_media` 回 `CAPABILITY_UNAVAILABLE no provider offers the 'ocr' capability in this deployment`（誠實邊界）。

### 透過 gateway proxy 路由（ADR-104，opt-in）

預設走直連。opt-in 路由到**本機 loopback gateway proxy**：`UKMA_LLM_VIA_GATEWAY=1` ＋ `UKMA_GATEWAY_KEY`（憑證，絕不渲染）＋ `UKMA_LLM_MODEL`；`UKMA_GATEWAY_PORT`（預設 8787）。未解析時直連路徑不變。

### 嵌入模型（on-device）

語意檢索走 **on-device** 嵌入，不依賴外部 LLM：`--embedding-model`（`bge-m3-int8` **預設**、`qwen3-embedding-0.6b-int8`、`bge-small`、`jina-code-v2`、`granite-97m`、`static-256`）；ONNX 為真實 runtime（feature `onnx`），模型**按需** `ukma model install <name>` provisioning（`bge-m3-int8` / `static-code` / `qwen3-embedding-0.6b-int8`，離線 `--from <dir>` 或已固定 sha256 下載），未 provisioning 時 degrade 至 static fallback。詳見上方「CLI 旗標與 profile」與「CodeGraph 對照」。

### Database Intelligence（外部資料庫，DBAPI-01..06）

外部資料庫網域的設定分兩層，與 LLM 同型的**設定檔 + 環境變數**模式：

**引擎啟用層（環境變數，僅引擎開關）**：`UKMA_DB_SQLITE_ENDPOINT` / `UKMA_DB_POSTGRES_ENDPOINT` / `UKMA_DB_MYSQL_ENDPOINT` — 設定後（且對應 `ukma-domain-stores` feature 開啟）開機 attach 該引擎的驅動；變數值本身**不是**連線位址。驅動 feature 在 `ukma-mcp` 側是 `dbclients`（一次拉全三引擎＝`ukma-domain-stores/{sqlite,postgres,mysql}`；單引擎可只開 `sqlite`（預設）／`postgres`／`mysql`）。

**連線宣告層（設定檔）**：`~/.ukma/db.json`（或 `UKMA_DB_CONFIG` 覆寫路徑），由 `ukma db-setup` 寫入，gateway 啟動時**自動連線** well-formed 的 entries：

```bash
ukma db-setup --engine postgres --endpoint db.example.com:5432 \
  --connection-id prod --database appdb --credential-env UKMA_DB_PROD_PASSWORD --check
ukma db-setup --show           # 顯示現況（credential 只報 set/unset）
ukma db-setup --list-engines   # 本 build 實際編譯了驅動的引擎
```

**credential 永不落盤（與 `llm.json` 的刻意差異）**：`db.json` 的 entry 只存 `credential_env`（環境變數**名稱**），值在連線時從環境讀取；檔案若出現 `credential` 欄位，`deny_unknown_fields` 使整個檔案解析失敗——密鑰寫檔是被拒絕的，不是被警告的。`credential_env` 指名的變數未設時，該 entry 開機跳過並报原因（永不無 credential 連線）。未宣告 `connection_id` 的 entry 用服務同一推導（engine + endpoint hash）產生 id。連線 landing scope 由檔内 `tenant_id`/`project_id` 宣告（預設 `tenant-dev`/`project-dev`）。

**Wire 設定面（SYS-49..52）**：兩個設定檔也有 registry 操作 —— `system.llm_config_get` / `system.llm_config_set`（`system:read` / `system:manage`）與 `system.db_config_get` / `system.db_config_set`。讀取路徑**遮罩** LLM credential（只回 `api_key_set` + 固定遮罩 `***`，密鑰永不回傳）；`db.json` 的 wire 視圖依構造無 credential（`deny_unknown_fields` 在 gate 上同樣拒絕 `credential` 鍵）。**寫入在下次 gateway 啟動生效**（runtime 每行程讀檔一次；response 帶 `restart_required`）。web-studio 的「Models & configuration」頁即這 4 個操作的表面；CLI 嚮導（`ukma llm-setup` / `ukma db-setup`）管理同一批檔案。

### build feature 對照

| feature                                                                                   | 預設 | 啟用的模型路徑                                 |
| ----------------------------------------------------------------------------------------- | ---- | ---------------------------------------------- |
| `openai`（`ukma-server/openai` → `ukma-composition/openai` → `intelligence-core/openai`） | 關   | LLM（chat）＋ VLM 的 `OpenAiLlm` / `OpenAiVlm` |
| `onnx`（`ukma-mcp/onnx` → `embedding-engine/onnx`）                                       | 關   | ONNX 嵌入 runtime（`ort` `load-dynamic`）      |
| `media`（`document-intelligence/http-media` / `ocr-tesseract`）                           | 關   | 媒體能力（HTTP 服務 / 本機 Tesseract）         |
| `dbclients`（`ukma-domain-stores/{sqlite,postgres,mysql}`）                               | 關   | Database Intelligence 的三引擎驅動             |

## 環境變數總覽

UKMA 的所有運行期配置皆以環境變數或設定檔給定（設定檔用於 LLM 與 Database Intelligence：`~/.ukma/llm.json`、`~/.ukma/db.json`）。下表是 `UKMA_*` 環境變數的**完整清單**（誠實：未列出的行為皆由**預設**決定，不需變數）。

| 變數                                                                                  | 用途                                                                                   |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| `UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL` / `UKMA_LLM_TIMEOUT_SECS` | LLM（chat）provider（每欄位優先於 `~/.ukma/llm.json`）                                 |
| `UKMA_LLM_CONFIG`                                                                     | 覆寫 LLM 設定檔路徑（預設 `~/.ukma/llm.json`）                                         |
| `UKMA_DB_CONFIG`                                                                      | 覆寫資料庫設定檔路徑（預設 `~/.ukma/db.json`）                                         |
| `UKMA_DB_SQLITE_ENDPOINT` / `UKMA_DB_POSTGRES_ENDPOINT` / `UKMA_DB_MYSQL_ENDPOINT`    | Database Intelligence 引擎啟用（僅開關，非連線位址；需 `dbclients`／對應驅動 feature） |
| `UKMA_LLM_VIA_GATEWAY` / `UKMA_GATEWAY_KEY` / `UKMA_GATEWAY_PORT`                     | opt-in：LLM 經本機 gateway proxy 路由（預設直連，`UKMA_GATEWAY_PORT` 預設 8787）       |
| `UKMA_VLM_BASE_URL` / `UKMA_VLM_API_KEY` / `UKMA_VLM_MODEL`                           | VLM（vision）provider                                                                  |
| `UKMA_TESSERACT_BIN`                                                                  | 本機 Tesseract OCR 二進位（feature `media`）                                           |
| `UKMA_MEDIA_BASE_URL` / `UKMA_MEDIA_API_KEY` / `UKMA_MEDIA_MODEL`                     | HTTP 媒體服務（feature `media`）                                                       |
| `UKMA_ONNX_MODEL_PATH`                                                                | ONNX 模型路徑（未設時自動解析 onnx ledger 目錄）                                       |
| `UKMA_PROFILE` / `UKMA_DB_PATH`                                                       | 儲存 profile 選擇與 DB 路徑（Profile B/C 持久化）                                      |
| `UKMA_ENCRYPTION_KEY` / `UKMA_ENCRYPTION_REQUIRED`                                    | at-rest AEAD 金鑰／強制加密                                                            |
| `UKMA_ROOT_API_KEY`                                                                   | gateway root 憑證                                                                      |
| `UKMA_USAGE_AUDIT`                                                                    | usage 稽核                                                                             |
| `UKMA_HOOK_QUEUE`                                                                     | hook 佇列路徑                                                                          |
| `UKMA_LOG_JSON`                                                                       | gateway 結構化 JSON 日誌                                                               |
| `UKMA_COMPILE_MODEL`                                                                  | 模型編譯器 model                                                                       |
| `UKMA_DAEMON_IDLE_SECS` / `UKMA_DAEMON_POLL_SECS`                                     | 共享 daemon 閒置／輪詢                                                                 |

**API key 保密（INV-18）**：任何 `UKMA_*_API_KEY` / `UKMA_GATEWAY_KEY` 都不出現在報告、note、錯誤訊息或 `--show`（一律 masked）。

## 儲存 Profile

| Profile   | 後端                                                    | 用途                   |
| --------- | ------------------------------------------------------- | ---------------------- |
| A（開發） | in-memory + `JsonFileAdapter`（僅開發）                 | 本地開發、測試預設     |
| B         | SQLite（`rusqlite` bundled、WAL、真 SQL 交易，ADR-057） | 無需伺服器的單機持久化 |
| C         | PostgreSQL + Qdrant + Neo4j（真實、配置驅動，ADR-061）  | 生產混合部署           |

**JsonFileAdapter 僅供開發**：無跨進程安全/耐久性保證；持久化用 Profile B（SQLite）或 Profile C（PostgreSQL + Qdrant + Neo4j）。**Profile C 三方等價**建立在 ADR-062 一次運行的已檢入證據上（本機無 Docker/psql/Qdrant/Neo4j）。

## 合約與代碼生成

- `contracts/api/operation-registry.yaml` 是唯一事實來源；`scripts/gen_contracts.py` 由 CI（`contract-closure`）執行並 diff 生成物（`sdk/typescript/ukma-operations.ts` 等）；另生成 `ukma-contracts/src/generated/errors.rs`（`retryable` 單一事實來源）與 `contracts/api/test-index.json`（OP-D2：297 個 `tests:` id、112 個真實绑定、`TEST_BINDING_FLOOR = 112` 只升不降，由 contract-check DOC-05 驗證）；generator 執行後須 `cargo fmt --all`。
- `wire.schema.json` 由 Rust 類型生成（ADR-058）：`cargo run -p ukma-wire-schema` 重新生成，`--check` 驗證。
- SBOM / 第三方 inventory 是**派生**文件（ADR-059）：`ukma-release-evidence` 重寫、`--check` 驗證、`sign`/`verify` 處理 Ed25519 摘要（金鑰在倉庫外）。

## 驗收命令（與 CI `contract-closure.yml` 同款）

```shell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets            # 2026-12-31：≥3,935 passed / 0 failed（281 組）
cargo run -p ukma-contract-check              # 24,975 checks / 0 failed（中位 9.72 s）
cargo test -p ukma-integration --test coverage_matrix --test claim_level
cargo test -p code-intelligence --test s2_coverage
```

`scripts/verify_rust.ps1` / `verify_rust.sh` 是上述 cargo gate 的包裝腳本。另有 `scripts/audit/`（9 個審計腳本＋README；versioned、僅靜態量測——絕非 runtime 依賴）：`layer_graph.py` 45 crates / 203 internal edges / 0 violations；`lock_poison.py` 0 sites / 0 files（全 workspace 207 處 lock 取得已統一 `lock_recover`，OP-A1..A3）。

## 文檔地圖

- `docs/UKMA_v0.2.0_Full_Spec.md` — **唯一權威規格**（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-25 掃描為基線；337 個 registry operation、53 個錯誤碼、71 個註冊事件、50 個 scope、11 個 storage port trait）
- `contracts/api/operation-registry.yaml` — 操作註冊表（唯一事實來源；337 個 operation 的完整欄位契約）
- `contracts/schema/v1/wire.schema.json` — wire schema（`$defs` + `x-operations`）
- `contracts/testing/port-parity.json` — 三向等效驗證（`three_way_equivalence.verified = true`）
- `NOTICE` — CodeGraph 上游 commit 鎖定（`590c2ca7dd7b37bd1d41caf45fac535b6522f969`）

- `.github/copilot-instructions.md` — 項目級 Copilot 指引；`.vscode/` — tasks、debugger、擴充建議
- VS Code：開啟 `UKMA-Phase6R.code-workspace`（或 **File → Open Folder** 開工作區根），**Terminal → Run Task → Cargo: Check / Cargo: Test / Cargo: Run Example**

## 不變式（每個新行為都必須維持）

租戶/項目隔離、樂觀並發（etag CAS）、冪等鍵、outbox 語義、錯誤碼封閉集、domain 不依賴 backend SDK（ADR-021）、domain 知識不受記憶 TTL/折疊影響、每個新行為需附 Rust 正/負/授權/版本/失敗路徑測試、層級 gate 自執行（`mc_debt_05`：`KNOWN_UPWARD` 空清單、layer violations 0）、鎖中毒恢復（lock 取得 0 處 poison 點，實測）。

## 誠實邊界

- **JsonFileAdapter 僅供開發**：無跨進程安全/耐久性保證；持久化用 Profile B（SQLite）或 Profile C（PostgreSQL + Qdrant + Neo4j）。
- **Profile C 三方等價**建立在 ADR-062 一次運行的已檢入證據上（本機無 Docker/psql/Qdrant/Neo4j）。
- **8 種語言語法偏差**（7 個 pinned 非 baseline crate + kotlin ng fork）以 golden fixture 量測，非對照上游行為（ADR-063）。
- **PDF 不含 OCR**（ADR-048：明確 partial）；**VRAM 未量測**（已量測 RSS 與磁碟）。
- **SBOM 簽章**：SBOM digest 與 Ed25519 簽名在 2026-10-27 過期（`release_evidence` 2 個測試因此失敗）；簽章金鑰不在本倉庫，需以金鑰重新簽章後恢復 0 failed。
- **Gateway v1 非 streaming**：LLM proxy（S04）v1 誠實拒絕 streaming（`not-supported-v1`）；streaming 為後續版本範圍。
- **Snapshot 不是備份**：它提供 content-addressed 的 revision 歷史與 restore（S05–S07），但與 live 資料共用同一 storage，不是跨裝置/跨故障的獨立資料副本。
- **Reindex 決定性條件**：reindex 的 byte-identical 決定性**成立條件是 LLM 未接線**（S08 決定性臂）；接線 embedder/LLM 後語意通道可能非決定性。
- **User freeze 是 soft lock**（S14）：被 freeze 的 user 寫入被拒（`USER_FROZEN`），讀取與既有資料不受影響；unfreeze 恢復——它鎖定寫入，而非刪除/撤回資料。
- **Python SDK 為 stdlib-only**（S15, ADR-113）：runtime 僅 `urllib` + `json`（零 runtime 依賴）；artifacts 由 registry codegen（非手寫）；非 managed/SaaS。
- **13 個未實作操作是 `PENDING_WID_OPS`**：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`（2026-12-31 wire 語意核准；`retryable = false`）；自我強制測試清單只可單調遞縮。
- **誠實縫合（deliberately unwired，不是功能）**：`memory-extraction` 進程內 pipeline（ExtractionService/ProposalQueue/SessionCommitHook/BatchMerger）UNWIRED（test-only）——唯一生產抽取路徑是 caller 提交的 `memory.extract`；`BootstrapSource` 為 test-only `FakeSource`；re-embed queue 已移除（option C）——profile 切換為誠實計數。（`TranslationCachePort` **已不在本清單**：2027-01-01 ML-A6 實作 `InMemoryTranslationCache` 並接進 composition root——由 `review_extraction` 核准譯本餵入、`translation_cache_warm` 可用；快取為 derived projection，`put` 拒絕不\_fail review。）
- **live DB（postgres/mysql DSN）與 Go 測試**：本機未執行（無 DB 服務／無 Go toolchain）——從不宣稱已執行。
- **postgres CJK 分詞（2027-01-01 ML-B5 落地——adapter 端分段）**：`segment_cjk`（每個 CJK run 補其字元 bigram＋整個 run、兩側補空格）於 index 時寫入文件層級 `search_text` 欄位（connect 時回填）；搜尋在新宣告 `postgres-simple-cjk-bigram-v1` 下用分段查詢（`postgres-simple` 保留）；**live 路徑未執行**（本機無 PostgreSQL 服務——檢核以純函式單元測試＋宣告測試為準）；`zhparser`／`pg_jieba` 仍屬外部映像依賴（超出範圍）。
- **多語檢索邊界（2027-01-01，L0–L5 計畫）**：變音符號折疊為**保守表**（`storage-ports::fold`，預設 **off**；fold ≠ transliteration——`Schönbrunn`→`schonbrunn`、非 `schoenbrunn`；å／æ／ø／đ／ł／ð／þ／ß、鼻音 ogonek、土耳其 ı／İ 不折）；標籤正規化**只做浅正規化**（trim／小寫／`_`→`-`、**無前綴匹配**——`zh` 不比對 `zh-Hant`）；`document.search.languages` 以**呼叫端宣告**的 `language_hint` 過濾（無 hint→fail-closed 不命中；document 域無偵測器——「不猜」原則）；**語意翻譯不作為預設查詢路徑**（跨語言命中走已核准譯本 `review_extraction`＋翻譯快取）；語言偵測為 **best-effort**（vocabulary／script-unique→decided；`und-*`／undetermined→誠實 absence、永不猜）；語言分片生產者**只在 decided 時寫 `ukma.language`**（undetermined→無 key→shard 0）；`system.capabilities` 投影 `language` 塊（`analyzer` name/version 或 null、`detection_languages` decided 集、`embedding_model` active profile 或 null、`multilingual` bool；`[WIRE]` 已核准、additive——`language` 未入 `data.required`；見 `docs/UKMA_v0.2.0_Full_Spec.md` §8.4）。
- **`RM-F6` 已關閉**：原擬修復目標已有 HTTP response buffering（無需修復）；觀察：`read_line` 的 header 行沒有長度上限 → 未來 [WIRE] 類。

## License

Apache-2.0（見 [LICENSE](LICENSE) 與 [NOTICE](NOTICE)）；SBOM（CycloneDX）以 Ed25519 簽章固定於 release evidence。
