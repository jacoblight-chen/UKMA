# UKMA 系統規格（UKMA System Specification）

| 項目         | 內容                                                                                                                          |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-25 程式碼實作掃描為基線）                                            |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                          |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures、MCP manifest）                               |
| 歷史版本     | 旧版 v0.2.0 Full Spec（43 節結構）保留於 git 歷史；各 registry 後設資料中殘留的舊 §N 引用屬歷史指涉，機器闸門不以本文件為輸入 |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為系統性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。

---

## 1. 系統說明

**UKMA（Unified Knowledge & Memory Architecture）**是為 AI coding agent 打造語意知識執行時期的純 Rust 系統。它將 **程式碼知識（Code Intelligence）**、**文件知識（Document Intelligence）**、**分形記憶（Fractal Memory）**與**可追溯性（Traceability）**收斂為單一契約驅動的知識產物層，讓 agent 以結構化查詢取代 grep/glob/read 式的盲搜。

### 1.1 核心能力

- **Code Intelligence**：tree-sitter 多語言解析，符號／呼叫／匯入／實作圖譜、影響面分析、唯讀上下文組裝（`get_read_context` 等）、Pro 安全偵測器。
- **Document Intelligence**：Markdown／PDF（僅文本層，無 OCR）／DOCX／HTML 解析、區塊化、需求候選抽取、從程式碼事實渲染架構文件（`generate_architecture_doc`，未接線 port 時誠實拒絕）。
- **Fractal Memory**：Working／Episodic／Semantic／Procedural 四層記憶；FSRS 排程 + TTL 衰減；三級折疊與 context budget；九階段 consolidations；bi-temporal 有效性模型；不可變 session turns 與保留政策。
- **Traceability Engine**：TraceLink 生命週期（propose → validate → accept/revoke）、Requirement→Component→Symbol→TestCase→Evidence 追溯、覆蓋率查詢、Derivation Provenance、自動失效（staleness）與重驗證佇列。
- **延伸網域**：Namespace（`ukma://` 命名空間 + ACL + WebDAV）、Skill、MCP Tool registry、Kanban、Gateway 編排、Live context、Peers、Compile、Hooks、OAuth。

### 1.2 規模快照（2026-12-31 實測）

| 量                  | 值                                                                                                         |
| ------------------- | ---------------------------------------------------------------------------------------------------------- |
| 註冊操作            | **337**（282 domain + 55 system；17 個網域）                                                               |
| Scope               | **50**（deny-by-default）                                                                                  |
| 封閉錯誤碼          | **53**                                                                                                     |
| 註冊事件            | **71**（closed registry，outbox 投遞；**71/71 有真實 publish point**，RM-E1 實測；payload 閉合依 ADR-066） |
| JSON Schema         | 676 檔（337×2 request/response + shared + wire）                                                           |
| MCP tools           | 337（每操作 1:1 投影）                                                                                     |
| Rust crate          | **45**（`scripts/audit/layer_graph.py` 實測；含 7 個儲存 adapter＋`ukma-domain-stores` 網域 ports crate）  |
| Storage port traits | 11                                                                                                         |
| Rust 測試           | 281 組／≥3,935 passed／0 failed（2026-12-31）                                                              |
| contract-check      | 24,975 checks／0 failed（中位 9.72 s，SchemaCache 指紋快取）                                               |

網域操作分佈：`code 48`・`database 6`・`document 29`・`memory 60`・`namespace 19`・`live 10`・`peers 4`・`gateway 24`・`traceability 17`・`system 53`・`pro 41`・`skill 5`・`mcp_tool 4`・`kanban 5`・`hooks 2`・`oauth 5`・`compile 2`。

### 1.3 設計原則

1. **契約先於實作**：`contracts/` 是唯一事實來源；wire schema 產生 Rust／MCP／TS／Go／Python 碼（ADR-058）；`ukma-contract-check` 是纯 Rust 闸門。
2. **資料庫不可知**：domain 只依賴 11 個 Storage Port traits；Graph／Vector／Full-text／Metadata／Artifact／Outbox 各自可換 adapter（ADR-021~024）；vendor SDK 隔離於 `crates/adapters/*`。
3. **100% Rust**：無 Node.js／Python 執行期依賴；單一二進位 `ukma` 承載 MCP／LSP／CLI。
4. **多表面、單 gateway**：MCP／LSP／CLI／HTTP／WebDAV／IDE／N-API 全部經同一 gateway 的 scope 驗證鏈；封閉registry 決定一切投影。
5. **Fail-closed 安全**：deny-by-default scope、fail-closed storage-router、fail-closed URL 媒體來源、誠實拒絕優於靜默降級。
6. **來源指紋**：Writer Owner fencing、revision 鏈、etag CAS、Outbox 事件審計、Derivation Provenance（U8）。
7. **Tri-stream 上游移植**：B2 = colbymchenry/codegraph（MIT，19/19 slices 移植）；C2 = volcengine/OpenViking（AGPL-3.0，clean-room design port，6/6）。移植 provenance（上游 commit、來源路徑、授權、測試對照）記錄於 `NOTICE`（migration ledger 已於 2026-12 除役，見 git history）；專案本身不自帶上游源碼，build／test 亦不要求任何上游 checkout。

---

## 2. 系統架構

UKMA 為六層式架構；每一層包含多個模組（crate）或元件，依賴方向單向向下。

### 2.1 分層說明

| 層     | 名稱                   | 職責                                                                                                                                   | 成員                                                                                                                                                                                                                                                                                                                  |
| ------ | ---------------------- | -------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| L5     | 存取表面層             | 協定適配、使用者互動；不含業務邏輯                                                                                                     | `ukma-cli`、`apps/ukma-server`、`apps/ukma-bot`、`web-studio`、`desktop`、`vscode-extension`、`jetbrains`、`vs2022-extension`、`dsh-ukma`、`github-action`、`npm`、`sdk/{go,python,typescript}`                                                                                                                       |
| L4     | 編排與閘道層           | 驗證鏈、服務接線、生命週期                                                                                                             | `ukma-mcp`（gateway + 337 handlers）、`ukma-composition`、`ukma-hooks`、`ukma-security`、`ukma-worker`、`ukma-napi`                                                                                                                                                                                                   |
| L3     | 網域服務層             | 知識網域與記憶抽取；網域之間**不同高度**（實測：`code-intelligence` 依賴 `memory-domain`；`memory-domain` 依賴 `traceability-engine`） | `code-intelligence`、`database-intelligence`、`document-intelligence`、`memory-domain`、`memory-extraction`、`traceability-engine`、`ukma-pack`（portable pack container，依賴 `memory-domain`）、`ukma-domain-stores`（網域 ports 實作；物理路徑 `crates/adapters/domain-stores`，2026-12-31 自 L1 移出，OP-B1..B3） |
| L2b    | 共享服務層             | 無領域依賴、供多網域共用；只依賴 storage-ports／契約                                                                                   | `retrieval-engine`、`embedding-engine`                                                                                                                                                                                                                                                                                |
| L2a    | 共用核心層             | 型別、圖引擎、儲存埠與路由、CRYPTO、隱私目錄、設定                                                                                     | `intelligence-core`、`graph-engine`、`ukma-types`、`storage-ports`、`storage-router`、`ukma-crypto`、`ukma-privacy`、`ukma-config`                                                                                                                                                                                    |
| L2-pre | 純演算法核心（最低）   | 僅依賴 serde／sha2，連 storage-ports 都不依賴                                                                                          | `context-engine`（budget・折疊・淘汰・gateway loop）、`indexing-engine`（ingest 狀態機・generation）                                                                                                                                                                                                                  |
| L1     | 儲存 adapter 層        | vendor SDK 隔離；Profiles A/B/C                                                                                                        | `adapters/{embedded,filesystem,sqlite,postgres,mysql,qdrant,neo4j}`（7 個；原 `dbclient` 已移除，取代為 L3 `ukma-domain-stores`）                                                                                                                                                                                     |
| L0     | 契約層（唯一事實來源） | registries、schemas、fixtures、codegen、闸門                                                                                           | `contracts/`、`crates/ukma-contracts`（生成物）、`tools/wire-schema`、`scripts/gen_contracts.py`、`crates/ukma-contract-check`                                                                                                                                                                                        |

> **多語產物落位（2027-01-01，L0–L5 計畫）**：折疊表 `crates/storage-ports/src/fold.rs`（L2a 共用核心層）；語言偵測／浅正規化／分片路由 `crates/memory-domain/src/language.rs`（L3）；CJK 分析器與折疊接線 `crates/ukma-composition/src/{cjk,attach}.rs`（L4）；`[language]` 設定區段 `crates/ukma-config`（L2a）；postgres CJK 分段 `crates/adapters/postgres`（L1）；契約產物在 `contracts/`（L0——schemas 仍 preliminary；`system.capabilities` 語言塊 `[WIRE]` 已核准並實作（additive），見 §8.4）。

### 2.2 架構結構圖

```mermaid
%%{init: {"themeCSS":".edge-thickness-invisible{stroke:none;opacity:0;}","flowchart":{"nodeSpacing":12,"rankSpacing":12,"padding":6}}}%%
flowchart TB
    subgraph L5["L5 存取表面層"]
        direction LR
        CLI["ukma-cli"] ~~~ SERVER["ukma-server"] ~~~ BOT["ukma-bot"] ~~~ STUDIO["web-studio"] ~~~ DESKTOP["desktop"] ~~~ IDE["IDE 外掛<br/>vscode・jetbrains・vs2022"] ~~~ HOSTS["github-action・dsh・npm"] ~~~ SDKS["sdk go/python/ts"]
    end

    subgraph L4["L4 編排與閘道層"]
        direction LR
        GATEWAY["ukma-mcp<br/>gateway・handlers"] ~~~ COMP["composition"] ~~~ HOOKS["hooks"] ~~~ SEC["security"] ~~~ WORKER["worker・runtime"] ~~~ NAPI["ukma-napi"]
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
        AEmb["embedded<br/>（A）"] ~~~ AFS["filesystem<br/>（A）"] ~~~ ASQL["sqlite<br/>（B）"] ~~~ APSQL["postgres<br/>（C）"] ~~~ AQD["qdrant<br/>（C）"] ~~~ ANEO["neo4j<br/>（C）"] ~~~ AMYSQL["mysql<br/>（C SQL）"]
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
    L1 -->|實作 L2a 的 port| L2A
    L1 --> STORE
    L0 -.->|生成型別與 handlers| L4
    L0 -.->|schema 驗證與闸門| L3
    L0 -.->|port parity 契約| L2A
```

> **版面說明**：每個 layer 是一個子圖（`direction LR`），內部模組以隱形鏈（`~~~`）單列排列、不再分列；每層只有一個外框，無列層次的框線（實測整圖 2164×673px）。分形記憶網域 = `memory-domain` + `memory-extraction`（一個網域、兩個 crate：domain 零 LLM，extraction 持有 LLM 能力，見 §8.1）；2026-12-31 起 L1 移除 `dbclient`、L3 新增 `ukma-domain-stores`（網域 ports 實作）。

> **箭頭方向慣例**：`A --> B` 讀作「**A 依賴 B**」。唯一逆著層級編號的邊是 `L1 -->|實作 L2a 的 port| L2A`（port/adapter 反轉：adapter 必須實作 `storage-ports` 的 trait，也會用共用核心如 `ukma-types` 的鎖 helper）；越過 L2a 去依賴網域（`L1 → L3`）才是違反。這條規則由 `crates/memory-domain/tests/architecture.rs` 的 `mc_debt_05`（table-driven LAYERS，`[dependencies]` 為界、排除 `[dev-dependencies]`；L1→L2a 允許）守門——2026-12-31 起 `KNOWN_UPWARD` 為**空陣列**（自執行：新增越層邊即測試紅）。2026-12-31 實測（`scripts/audit/layer_graph.py`）：**45 crates／203 internal edges／0 violations**；13 條 upward 邊 = dev-only 類（`storage-router → ukma-adapter-sqlite`、`ukma-napi → ukma-server`）＋ 12 條 L1→L2a port/adapter 反轉，皆為預期。

> **實測橫向依賴**（`Cargo.toml` 層級，2026-12-25）：`code-intelligence` 依賴 `memory-domain`、`retrieval-engine`、`indexing-engine`、`embedding-engine`、`graph-engine`（四大網域中最高）；`memory-domain` 依賴 `context-engine`、`embedding-engine`、`retrieval-engine`、`traceability-engine`；`document-intelligence` 只依賴 `indexing-engine`；`traceability-engine` 只依賴 `storage-ports`／`ukma-types`／契約（不依賴圖引擎）；`retrieval-engine` 只依賴 `storage-ports`／契約。因此 L3 內部的正確依賴方向為 code → memory → traceability。

### 2.3 關鍵架構決策

- **單一二進位、多協定**：`ukma` 同時承載 MCP stdio server（`--mcp`）、LSP stdio server（`--lsp`）、單次工具執行（`--run-tool`）與 CLI client 模式。
- **驗證鏈集中於 gateway**：schema 驗證 → scope 授權 → precondition → etag/idempotency → handler；表面層不實作授權。
- **快取優先索引**：`ukma init` 產生 `.ukma/` 專案manifest 與 `.ukma/index.db` 快照；重啟僅重扫 `(size, mtime)` 變動的檔案；`--watch` 模式下 gateway 熱替換（live hot-swap）。
- **embedding 可選**：未接線 embedder 時檢索誠實回報 `mode: lexical`，語意／詞法永不混淆。
- **層級守門自執行（OP-B1..B3，2026-12-31）**：`crates/memory-domain/tests/architecture.rs` 的 `mc_debt_05` 為 `[dependencies]` 層級守門（`[dev-dependencies]` 排除；L1→L2a 允許）；`KNOWN_UPWARD` 已清空——新增越層依賴即測試紅。`ukma-adapter-dbclient` 已移除，其職責由 L3 `ukma-domain-stores` 承接（物理路徑 `crates/adapters/domain-stores`，满足 ARC-001 SDK 位置守衛）。
- **鎖中毒恢復（OP-A1..A3）**：全 workspace 207 處 `.lock().unwrap()/expect()` 統一為 `ukma_types::lock::lock_recover`（recover-and-count 語意；`poison_recovered_count()`／`POISON_RECOVERED` 計數；gateway 在 response `warnings` 推送，不新增 wire 欄位）；實測 lock poison 0 處。範圍僅限鎖取得路徑，其餘 `unwrap()` 未強改。

---

## 3. 工作流程

### 3.1 活動圖：查詢與寫入的端到端流程

```mermaid
flowchart TD
    START(["agent 或使用者發起請求"]) --> RECV["表面層接收（MCP stdio・HTTP・CLI・IDE・WebDAV）"]
    RECV --> VALID["gateway：request_schema 驗證（deny_unknown_fields）"]
    VALID -->|驗證失敗| ERR1["錯誤 envelope：INVALID_SCHEMA（封閉 53 碼集）"]
    VALID -->|通過| SCOPE["scope 授權檢查（deny-by-default・50 scopes）"]
    SCOPE -->|拒絕| ERR2["錯誤 envelope：FORBIDDEN"]
    SCOPE -->|通過| PRE["precondition 檢查（如 revision 存在・derivation wellformed）"]
    PRE --> IDEM{"寫入操作？"}
    IDEM -->|是| CAS["idempotency key 比對 + etag CAS（ETAG_MISMATCH 拒絕）"]
    IDEM -->|否| DISPATCH

    CAS --> DISPATCH["路由至 domain handler（337 ops・1:1 投影）"]

    DISPATCH --> KIND{"讀或寫？"}
    KIND -->|讀| RETRIEVE["檢索：vector + full-text + graph 融合（retrieval-engine・context-engine budget 組裝）"]
    KIND -->|寫| WRITE["領域寫入：revision 鏈 append + 重 embed + vector 同步"]

    RETRIEVE --> PORTS["storage-ports → storage-router（fail-closed）→ adapter"]
    WRITE --> PORTS
    PORTS --> STORE[("儲存層")]

    STORE --> OUTBOX{"操作註冊了 events？"}
    OUTBOX -->|是| EMIT["Outbox 投遞註冊事件（at-least-once・71 事件封閉集）"]
    OUTBOX -->|否| RESP
    EMIT --> RESP["組裝 response envelope（data・etag・revision）"]
    RESP --> END(["回傳呼叫者"])
    ERR1 --> END
    ERR2 --> END
```

### 3.2 循序圖：記憶寫入與召回（memory 域典型路徑）

```mermaid
sequenceDiagram
    autonumber
    participant AG as Agent（MCP client）
    participant SF as 表面層（--mcp / HTTP）
    participant GW as Gateway（ukma-mcp）
    participant MD as memory-domain
    participant ME as memory-extraction
    participant EE as embedding-engine
    participant VS as Vector/FTS Index
    participant MS as MetadataStore
    participant OB as Outbox

    Note over AG,OB: 寫入路徑 — memory.store_episode
    AG->>SF: tools/call memory.store_episode
    SF->>GW: JSON-RPC 2.0 轉發
    GW->>GW: schema 驗證 → scope（memory:write）→ idempotency
    GW->>MD: store_episode(payload, key_facts)
    MD->>MD: append MemoryRevision（revision 鏈）
    MD->>EE: embed(summary + content)
    EE-->>MD: 向量（model stamping：schema-model-body flags）
    MD->>VS: upsert 向量（write 重 embed・同步）
    MD->>MS: commit metadata（etag 更新）
    MD->>OB: emit memory.stored（封閉 payload schema）
    MD-->>GW: MemoryRef（id・revision・etag）
    GW-->>AG: response envelope {data}

    Note over AG,OB: 讀取路徑 — memory.search
    AG->>SF: tools/call memory.search
    SF->>GW: JSON-RPC 2.0 轉發
    GW->>GW: schema 驗證 → scope（memory:read）→ precondition
    GW->>MD: search(query, detail, kinds, max_results)
    MD->>EE: embed(query)
    MD->>VS: 混合檢索（vector + lexical + graph proximity）
    VS-->>MD: 候選 hits（真實分數尺度：RRF shares）
    MD->>MD: FSRS/TTL 排序加權 → validity 過濾 → budget 截斷
    MD-->>GW: SearchHits（mode: semantic 或 lexical 誠實標註）
    GW-->>AG: response envelope {data}
    GW->>OB: emit memory.searched
```

### 3.3 補充流程：代碼索引與追溯

1. **索引建置**：`ukma analyze`／`--mcp --index-cwd` → tree-sitter 解析（38 語言註冊表、37 個 tree-sitter 語法，bundled C toolchain）→ Symbol/CodeEdge 抽取 → 解析器合成 passes（router/test-request/cross-tier 等）→ 圖譜入 GraphStore → 索引 generation 發布（`code.index.publish`）。
2. **追溯建链**：`traceability.propose_link`（state=proposed）→ `validate_link`（trace:verify，staleness 檢查）→ `accept_link`／`revoke_link`（trace:approve）→ 接受後 evidence 不可變；來源 revision 變動觸發自動失效（`trace.link.stale`）與重驗證佇列。
3. **Session 生命週期**：`session_create` → 不可變 turns `session_append`（idempotent）→ `session_commit`（封存）→ archive；delete = tombstone；retention policy 控管 body 可见性。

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
    TRACE_LINK }o--|| ENDPOINT : "source"
    TRACE_LINK }o--|| ENDPOINT : "target"
    TRACE_LINK ||--o{ EVIDENCE : "accept 後不可變"
    TRACE_LINK ||--|| VALIDITY_VECTOR : "三維有效性"
    DOCUMENT_SOURCE ||--o{ DOCUMENT_BLOCK : "解析區塊"
    DOCUMENT_SOURCE ||--o{ REQUIREMENT_CANDIDATE : "抽取"
    DOCUMENT_SOURCE }o--|| ARTIFACT : "artifact_ref"
    SYMBOL ||--o{ CODE_EDGE : "source"
    SYMBOL ||--o{ CODE_EDGE : "target（可為 null）"
    SKILL }o--o| ARTIFACT : "body_ref（可選）"
    KANBAN_BOARD ||--o{ KANBAN_CARD : "isolated unit"

    SESSION {
        string session_id PK
        string state "active・archived・deleted"
        u32 turn_count
        u32 archived_through
        string etag
        string created_at
    }
    TURN {
        u32 index PK
        string role
        string text "retention 控管・可 redacted"
        string created_at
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
    }
    EPISODE {
        string episode_id PK
        array key_facts
        string ts
    }
    TRACE_LINK {
        string link_id PK
        string kind "6 種 TraceKind"
        string state "proposed・valid・accepted・revoked・stale"
        string source_revision
        string target_revision
        string etag
        string rationale
    }
    ENDPOINT {
        string id PK
        string kind "requirement・component・symbol・testcase・evidence・document"
        string revision
    }
    EVIDENCE {
        string evidence_id PK
        string source "chunk id・derivation id 等"
    }
    VALIDITY_VECTOR {
        string historical
        string current
        string index
    }
    DOCUMENT_SOURCE {
        string document_id PK
        string source_uri
        string media_type "markdown・pdf・docx・html"
        string content_hash "sha256"
        string revision
        string artifact_ref FK
    }
    DOCUMENT_BLOCK {
        string id PK
        string kind "heading・paragraph・list・code"
        string text
        string parent_id FK
        u32 order
        u8 level
    }
    REQUIREMENT_CANDIDATE {
        string requirement_id PK
        string text
        string lifecycle_state
    }
    SYMBOL {
        string id PK
        string name
        string qualified_name
        string kind "SymbolKind"
        string language
        string resolution
        string signature
    }
    CODE_EDGE {
        string source FK
        string target "可為 null"
        string kind "calls・imports・depends_on・implements・references・defines"
        string resolution "static_exact・static_possible・unresolved"
        float confidence
    }
    ARTIFACT {
        string artifact_ref PK
        bytes content
        string sha256
    }
    SKILL {
        string name PK
        string description
        u32 version
        array requires
        string digest
    }
    DERIVATION_PROVENANCE {
        string derivation_id PK
        string method "extract・compile・derive・merge"
        float confidence
        string source_hash
        string target_hash
        string producer
    }
    NAMESPACE_ENTRY {
        string uri PK "ukma:// scheme・foreign 拒絕"
        string kind "memory・session・skill・rule・document・live・code(唯讀)"
        string acl "READ・WRITE・MANAGE"
    }
    MCP_TOOL {
        string tool_ref PK
        string operation_id "executor 綁定・可為 null"
        bool deleted "tombstone"
        string etag
    }
    KANBAN_BOARD {
        string board_id PK
    }
    KANBAN_CARD {
        string card_id PK
        string state "open・in_progress・needs_user・blocked・done・cancelled"
        string owner_agent
    }
```

### 4.2 關鍵模型規則

- **租戶/專案 scope 隔離（RM-B1..B5，2026-12-31）**：idempotency key 統一於單一投影點 `OpContext::to_request_context()` 投出 `tenant␟project␟key`（57 個 domain 位點覆蓋）；儲存隔離一律經 `storage_ports::scope_key` 的**正規 6 段鍵** `tenant␟project␟repo␟workspace␟agent␟session`（U+1F 分隔符，單一契約函式）；legacy 2/3 段舊行於 open 時 rekey（postgres `INSERT…ON CONFLICT DO NOTHING`＋`DELETE`、mysql `INSERT IGNORE`＋`DELETE`、sqlite `UPDATE OR IGNORE`）。`begin_turn`／token 計數以 `(tenant, project)` 為界；quarantine 鍵為 `tenant␟project␟source_group`。
- **Fact 讀取 scope 限定（RM-B4）**：`scoped_fact`／`scoped_facts` 對 foreign tenant id 回 `NOT_FOUND`（不洩漏存在性）；`verify_fact` 跨 scope 回 `CROSS_SCOPE_DENIED`（handler 映射為 `NOT_FOUND`）。
- **記憶沙箱**：Episodic 記錄以 `(tenant, project, session, agent)` 四元組隔離；查詢 ctx 的身分必須與Stored 記錄完全相符（無比對時誠實回空集合，不報錯）。
- **Revision 鏈**：`MemoryRevision` 為 append-only；transaction time（`created_at`→`superseded_at`）與 valid time（bi-temporal `ValidityVector`：historical/current/index）為兩個獨立維度；validity 不進入 FSRS。
- **etag 規則**：`sha256(id + 0x00 + revision)` 前 8 字元（traceability 域）；所有寫入操作以 etag CAS 防失落更新。
- **Namespace**：自有 `ukma://` scheme；foreign scheme（如 `viking://`）以 INVALID_ARGUMENT 拒絕（golden test 鎖定）；`~` 為 home alias；vector 同步：write 重 embed、move 改 uri、remove 刪、copy 兩階段。
- **TraceLink evidence**：一經 accept 不可變；`DerivedFrom` 類链接以 `DerivationProvenance` 記錄為 evidence。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（15 欄位）

每個註冊操作在 `contracts/api/operation-registry.yaml` 必須携带全部 15 欄位：

`operation_id`・`api_major`・`domain`・`request_schema`・`response_schema`・`required_scopes`・`preconditions`・`state_machine`・`consistency_modes`・`idempotency`・`concurrency`・`error_codes`・`events`・`storage_ports`・`tests`

plus 投影欄位：`operation_uri`（`ukma.<op>.v1`）、`mcp_tool`、`server_method`、`declaration_section`。

### 5.2 驗證鏈（每次呼叫必須依序通過）

1. **Schema 驗證**：request 以 JSON Schema 驗證，`deny_unknown_fields`；失敗 → `INVALID_SCHEMA`。
2. **Scope 授權**：deny-by-default；每操作至少一個 scope；read/write/graph-hop/snippet/evidence 皆受檢。
3. **Preconditions**：如 `repository_revision_exists`、`derivation_wellformed`、`tool_registered`。
4. **Idempotency**：`required` 的操作必須携带 idempency key；重放回傳快取結果，衝突 → `IDEMPOTENCY_CONFLICT`。
5. **ETag CAS**：樂觀併發控制；不匹配 → `ETAG_MISMATCH`（封閉碼集中**無**裸 `CONFLICT`）。
6. **Consistency 與 precondition 複核（RM-E5）**：`RequestGate::verify` 複核 `consistency ∈ spec.consistency_modes`（違反 → `CONSISTENCY_UNSUPPORTED`，retryable=false）與 `etag_matches` 型 precondition。

### 5.3 狀態機與一致性

- `state_machine` 封閉集：`read_only`・`create`・`update`・`upsert_versioned`・`revision_cas`・`optimistic_etag`・`create/delete_tombstone`・`job_submit`・`job_cancel`。
- `concurrency` 封閉集：`expected_etag`・`immutable_snapshot`・`not_applicable`。
- `consistency_modes`：`eventual`・`read_your_writes`・`snapshot`・`strict_generation`。

### 5.4 錯誤契約

- **53 個封閉錯誤碼**；未列出數值必須拒絕或映射至列出碼（ADR-035）；本地錯誤枚舉不可新增值。
- retryable 欄位：`true`・`false`・`conditional`；值一律來自生成物 `ukma-contracts/src/generated/errors.rs`（`RETRYABILITY` 表＋`is_retryable`；conditional 視同 false）——**單一事實來源**。
- 常見碼：`INVALID_SCHEMA`・`UNAUTHENTICATED`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`IDEMPOTENCY_CONFLICT`・`RESOURCE_LIMIT`・`SOURCE_UNAVAILABLE`・`CAPABILITY_UNAVAILABLE`・`INTERNAL`。

### 5.5 事件契約

- **71 個註冊事件**（closed）；未註冊事件型別不得發布。**71/71 皆有真實 publish point**（RM-E1 實測；payload 閉合依 ADR-066——identity/counts only）。
- 投遞：at-least-once；消费者以 `(event_id, consumer_id)` 去重；經 OutboxPort 投遞（fail-closed：無 outbox 時純記憶體 no-op）。
- 每事件有封閉 payload schema（`contracts/events/<event_type>/`）與 required_scopes。

### 5.6 版本與闸門

- `api_major: 1`；breaking change 僅經新版本；`SCHEMA_CLOSED` 下新增操作須走完整註冊流程（wire $defs → registry 15 欄位 → 4 fixtures → event 註冊 → counts 更新 → codegen 再生 → contract-check）。
- 闸門：`ukma-contract-check`（DOC-01 計數 ratchet、DOC-05 tests 綁定、SCHEMA-01/02、PROP-10；2026-12-31 實測 **24,975 checks／0 failed**，中位 **9.72 s**，SchemaCache 指紋快取：collision → 具名錯誤、不編譯的 schema 不入快取）；codegen 再現性（兩趟 gen + fmt hash 相同；跑完 generator 後必須 `cargo fmt --all`）；port-parity（`contracts/testing/port-parity.json`）。
- **DOC-05 tests 綁定（OP-D2）**：`scripts/gen_contracts.py generate_test_index()` 產生 `contracts/api/test-index.json`（versioned）；2026-12-31 實測 297 個真實 `tests:` id／112 個綁定；`TEST_BINDING_FLOOR = 112` **只可棘輪上調**；index 與 live registry 的 DRIFT、未綁定 id 皆具名。
- **Audit 量測（`scripts/audit/`，9 個腳本）**：layer_graph・risk_scan・lock_poison・l1_ports2・port_impl_crates・dead_public・l0_checks・op_coverage・find_callers；versioned、純靜態量測（**永不進 runtime 依賴**）。2026-12-31 實測：層級 45 crates／203 internal edges／0 violations；lock poison 0 處（曾 207 處／39 檔）；dead public 22 個零引用 `pub fn`（保留並標註，OP-D3）。

---

## 6. 使用者介面（User Interface）

### 6.1 CLI（終端機使用者介面）

- 互動式設定：`ukma init`／`uninit`／`install`／`uninstall`／`upgrade`（ installer 支援多 agent 目標）。
- 查詢輸出：`ukma health`・`ukma tools`・`ukma call <op> --args <json>`（逃逸閘）・`ukma chat`・`ukma parse`・`ukma diagnostics`・worker/hook 管理命令。
- 進度與誠實回報：快照快取狀態（read/reused/full rescan）印於 stderr；LLM provider 設定精靈（`llm-setup`）、資料庫設定精靈（`db-setup`，§11）。

### 6.2 VS Code 擴充功能

- 樹狀視圖：知識資產瀏覽（多域）+ **唯讀查詢面板**（五域：程式碼／文件／記憶／追溯／系統）。歷史唯讀白名單記錄 30 個 op（`vscode-extension/src/readonly.ts` 的 `READONLY_OPS`，由 fixture drift gate 錨定）；本地拒絕已於 2026-12-26 解除——擴充功能可發出完整操作集，gateway 的 scope 驗證與授權是實際邊界。
- 交叉搜尋（`ukma.querySearch`）：五域並行讀搜尋，部分失敗逐域記錄。
- 設定：`ukma.serverPath` 指向二進位；server 子進程管理。

### 6.3 Web Studio（瀏覽器 UI）

- v0.2.0：知識浏览、etag 編輯、revision diff、review extraction、traceability 链接管理（propose/validate/accept/revoke 表單依 scope 能見性顯示）、generic op panel（任意註冊操作）。
- 由 `apps/ukma-server` 的 studio feature 供 serv。

### 6.4 其他表面 UI

- **JetBrains／VS2022 外掛**：Explore／MemorySearch／Status 命令（spawn `ukma --mcp`，line-delimited JSON-RPC 2.0）。
- **desktop**：in-process core（ADR-086）、SHA-256 驗證 bundle asset、loopback 子進程、unsigned 披露。

---

## 7. 應用程式介面（Application Interface，API）

### 7.1 表面矩陣

| 表面          | 協定                | 進入點                                                           | 說明                                                                                                                                                                    |
| ------------- | ------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| MCP           | JSON-RPC 2.0 stdio  | `ukma --mcp`                                                     | 337 tools，1:1 操作投影；`--watch` 熱替換索引                                                                                                                           |
| LSP           | JSON-RPC 2.0 stdio  | `ukma --lsp`                                                     | 語言伺服器表面                                                                                                                                                          |
| HTTP          | REST                | `apps/ukma-server`                                               | `POST /api/v1/<domain>/<op>`（337 routes）+ `GET /api/v1/health`；features：tls/webdav/openai/pgqdrant/mysqlprofile/neo4jprofile/onnx/media/dbclients/federation-bridge |
| SSE           | `text/event-stream` | `GET /api/v1/jobs/{id}/stream`・`/api/v1/llm/chat/stream`        | 進度／聊天串流                                                                                                                                                          |
| WebDAV        | HTTP methods        | `/dav`（ADR-083）                                                | 6 個 WebDAV 方法映射 namespace ops                                                                                                                                      |
| CLI           | argv                | `ukma <command>`                                                 | client + setup；`--run-tool` 單次執行                                                                                                                                   |
| N-API         | FFI                 | `ukma-napi`                                                      | 宿主內嵌（cdylib；核心邏輯為 plain fns）                                                                                                                                |
| SDK           | 函式庫              | `sdk/go`・`sdk/python`（stdlib-only，ADR-113）・`sdk/typescript` | 與 registry 同步生成                                                                                                                                                    |
| GitHub Action | workflow            | `github-action/action.yaml`                                      | CI 整合                                                                                                                                                                 |
| dsh 外掛      | 子進程              | `dsh-ukma`                                                       | 長命 `ukma --mcp`；47 native tools（13 core + 17 structural + 11 traceability + 6 database）+ `ukma call` 逃逸閘                                                        |
| npm           | installer           | `npm/`                                                           | 免 Node 執行期；bin 分發                                                                                                                                                |

### 7.2 API 不變量

- 所有表面共用同一 gateway 驗證鏈（§5.2）；表面不實作授權。
- MCP tool schema 由 canonical 契約生成（`contracts/mcp/tools/<tool>.input.schema.json`）；wire $defs 經 `gen_contracts.py` inline + namespace + prune。
- 唯讀語義：唯讀 op 不携带 etag/idempotency；「看似唯讀實則寫」的操作（`namespace.classify`、`namespace.abstract.generate`、`document.reindex`）明確排除在唯讀面之外。
- Staged 註冊誠實性（SCHEMA_CLOSED）：337 個註冊操作中，13 個先行註冊、隨 W-ID 逐一落地 handler（`PENDING_WID_OPS` ratchet test 錨定；集合**單調遞縮**，handler 落地即須移出）。在 handler 落地前，呼叫這些 op 誠實回報 **`CAPABILITY_UNAVAILABLE`**（retryable=false，具名錯誤；2026-12-31 wire 語意已核准，其中 11 個已把該碼加入 registry `error_codes`），不偽造結果。

---

## 8. 元件與功能清單

### 8.1 Rust crates（`crates/`）

| Crate                   | 功能                                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `memory-domain`         | 分形記憶核心：WM/EM/SM/PM、FSRS/TTL、consolidation、validity（bi-temporal）、session、namespace（`ukma://`）、ACL、skill/rule、bootstrap inject                                                                                                                                                                                                                                                           |
| `memory-extraction`     | LLM 記憶抽取、merge engine（Insert/Update/Merge/Skip，相似度閾值 0.92/0.80）、chat agent；in-process pipeline（`ExtractionService`／`ProposalQueue`／`SessionCommitHook`／`BatchMerger`）**test-only**（OP-C2，2026-12-31）——生產抽取路徑為 caller 提交的 `memory.extract`，`on_session_end` 只 commit session、不抽取（測試鎖定）                                                                        |
| `code-intelligence`     | tree-sitter 解析、Symbol/CodeEdge、影響面分析、read-context、B2/C2 tri-stream 移植、pro 安全偵測器（含 4 支 harness-only Tier-3）、VS2022 表面策略                                                                                                                                                                                                                                                        |
| `document-intelligence` | MD/PDF/DOCX/HTML parsers、DocumentBlock、需求抽取、`generate_architecture_doc`（ArchitectureFactsPort）、MediaProvenance                                                                                                                                                                                                                                                                                  |
| `traceability-engine`   | TraceLink 生命週期、覆蓋率、DesignVerify（forward/reverse）、DerivationProvenance、重驗證政策、Outbox 事件                                                                                                                                                                                                                                                                                                |
| `retrieval-engine`      | 混合檢索（vector/lexical/graph fusion、RRF）、skill 生命週期（4-source gate）                                                                                                                                                                                                                                                                                                                             |
| `context-engine`        | context budget（B_eff=min(C_usable,131072)）、三級折疊、eviction/paging、gateway loop 11-step 編排                                                                                                                                                                                                                                                                                                        |
| `embedding-engine`      | 4 個 embedder profiles（uge-small/jina-code-v2/granite-97m/model2vec）、model stamping、full_body/split_identifiers flags                                                                                                                                                                                                                                                                                 |
| `indexing-engine`       | 索引建置、generation 管理、revision 物化                                                                                                                                                                                                                                                                                                                                                                  |
| `graph-engine`          | 圖儲存型別（EdgeType 等）、圖匯出                                                                                                                                                                                                                                                                                                                                                                         |
| `intelligence-core`     | 共用 intelligence 型別與traits                                                                                                                                                                                                                                                                                                                                                                            |
| `storage-ports`         | 11 個 port traits：Artifact/Metadata/FullText/Outbox/Vector/Graph + CapabilityProbe + SchemaVersion/Migration/MigrationStore + SnapshotStore/ParseCache                                                                                                                                                                                                                                                   |
| `storage-router`        | 多後端路由，fail-closed                                                                                                                                                                                                                                                                                                                                                                                   |
| `ukma-types`            | 共用 wire 型別                                                                                                                                                                                                                                                                                                                                                                                            |
| `ukma-crypto`           | 雜湊/加密原語（sha256、etag、簽章）                                                                                                                                                                                                                                                                                                                                                                       |
| `ukma-mcp`              | gateway、337 handlers（bind! 巨集）、manifest 計數 ratchet、McpToolRegistry、ingest 8 adapters、stdio 安全 profile、delegation token 驗證、`POISON_RECOVERED` warning（response `warnings`，不新增 wire 欄位）                                                                                                                                                                                            |
| `ukma-composition`      | 服務接線（Services 結構）、usage 審計                                                                                                                                                                                                                                                                                                                                                                     |
| `ukma-hooks`            | 5 個生命週期點（session_start/prompt/turn_end/session_end/error，非阻斷、installer 冪等）                                                                                                                                                                                                                                                                                                                 |
| `ukma-privacy`          | 隱私政策、PII 處理                                                                                                                                                                                                                                                                                                                                                                                        |
| `ukma-security`         | 安全 guards：API key／OAuth 憑證一律 CSPRNG（`OsRng` 32 B → 64 hex，無序號；熵失敗→具名錯誤、不半寫）；`SpanHandle` = `Arc<SpanState>`（raw pointer／unsafe 已清除）；delegation token（`delegation.rs`，wire 形 `ukma1:<hex>`：expired→`DELEGATION_EXPIRED`、foreign tenant／超發 scope→`FORBIDDEN`）；metrics/logs 以 `operation_label()` 為鍵（unknown op 入單一 `unknown` 桶，log 欄位上限 128 字元） |
| `ukma-worker`           | 背景 worker（索引/embedding 任務）                                                                                                                                                                                                                                                                                                                                                                        |
| `ukma-napi`             | N-API FFI bindings（`#[napi]` 薄包装）                                                                                                                                                                                                                                                                                                                                                                    |
| `ukma-cli`              | 二進位入口：--mcp/--lsp/--run-tool/commands/setup/快取/watch                                                                                                                                                                                                                                                                                                                                              |
| `ukma-contracts`        | 生成契約工件（Rust 型別）                                                                                                                                                                                                                                                                                                                                                                                 |
| `ukma-contract-check`   | 契約闸門（DOC-01..05、SCHEMA-01/02、PROP-10；DOC-05 tests 綁定：floor 112 棘輪＋DRIFT＋未綁定具名；SchemaCache 指紋快取——2026-12-31 實測 24,975 checks／0 failed、中位 9.72 s）                                                                                                                                                                                                                           |
| `ukma-bench`            | benchmark harness                                                                                                                                                                                                                                                                                                                                                                                         |
| `ukma-integration`      | 整合／e2e 測試（40+ 測試檔：gateway、persistence、disaster recovery、multilingual 等）                                                                                                                                                                                                                                                                                                                    |
| `ukma-pack`             | 封裝／發行工具                                                                                                                                                                                                                                                                                                                                                                                            |
| `ukma-config`           | 設定載入（L2a 共用核心；`~/.ukma/ukma.json` 統一設定面）                                                                                                                                                                                                                                                                                                                                                  |
| `ukma-domain-stores`    | 網域 ports 實作（L3；物理路徑 `crates/adapters/domain-stores`，满足 ARC-001 SDK 位置守衛）：sqlite/postgres `CodeGraphStore`、sqlite `DelegationBackend`、sqlite `DocumentPersistencePort`、`DatabaseDriverPort`（sqlite/postgres/mysql）——2026-12-31 自 L1 `dbclient` 移出（OP-B1..B3）                                                                                                                  |

### 8.2 儲存 adapters（`crates/adapters/`）

| Adapter              | Profile | 實作埠                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `embedded`           | A       | 全埠（單檔）                                                                                                                                                                                                                                                                                                                                                                   |
| `filesystem`         | A       | Artifact/Metadata                                                                                                                                                                                                                                                                                                                                                              |
| `sqlite`             | B       | Metadata/FullText/Outbox 等                                                                                                                                                                                                                                                                                                                                                    |
| `postgres`           | C       | Metadata                                                                                                                                                                                                                                                                                                                                                                       |
| `mysql`              | C       | Metadata/Outbox（SQL 替代；FullText/Vector 由 postgres/qdrant 承担）                                                                                                                                                                                                                                                                                                           |
| `qdrant`             | C       | Vector                                                                                                                                                                                                                                                                                                                                                                         |
| `neo4j`              | C       | Graph                                                                                                                                                                                                                                                                                                                                                                          |
| `ukma-domain-stores` | —       | 網域 ports 實作（**非儲存 profile 埠**；L3、物理路徑 `crates/adapters/domain-stores`）：`CodeGraphStore`（sqlite/postgres）・`DelegationBackend`（sqlite）・`DocumentPersistencePort`（sqlite）・`DatabaseDriverPort`（sqlite/postgres/mysql；`UKMA_DB_*_ENDPOINT` 逐引擎接線，供 `database.connect` 使用）——原 `adapters/dbclient` 已於 2026-12-31 移除（OP-B1..B3 分層決定） |

> **Neo4j 接線（postgres profile 的選填圖附加元件）**：`profile.neo4j_url`（或 `UKMA_NEO4J_URL`）設定時，`postgres` profile 的 Graph 埠改由 Neo4j 承擔（PostgreSQL 仍负责 Metadata/Outbox/FullText，Qdrant 负责 Vector）；需 `--features pgqdrant,neo4jprofile` 組建，未接線組建在啟動探測前即拒絕（build-time refusal）。憑證僅經環境變數（`UKMA_NEO4J_USER` / `UKMA_NEO4J_PASSWORD` / `UKMA_NEO4J_DATABASE`），永不寫入設定檔。未設定時 Graph 埠由 PostgreSQL graph 表承担，行為不變。

### 8.3 應用與表面（`apps/` 與根目錄）

| 元件                                                         | 功能                                                                                       |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| `apps/ukma-server`                                           | HTTP 表面：registry-driven routes、pool、ratelimit、sse、stream、webdav、tls、studio、turn |
| `apps/ukma-bot`                                              | chat harness + evolution loop（非多步自主 agent，INV-13）                                  |
| `web-studio`                                                 | 瀏覽器操作 UI（§6.3）                                                                      |
| `desktop`                                                    | in-process 桌面 host（ADR-086）                                                            |
| `vscode-extension`                                           | VS Code 擴充（唯讀查詢面 + 知識樹）                                                        |
| `jetbrains`・`vs2022-extension`                              | IDE 插件（MCP 通道）                                                                       |
| `dsh-ukma`                                                   | DSH 插件                                                                                   |
| `sdk/{go,python,typescript}`                                 | 三語言 SDK                                                                                 |
| `github-action`・`npm`                                       | CI action 與 installer 分發                                                                |
| `tools/{wire-schema,release-evidence,memory-eval,profile-c}` | wire 型別表、發行證據（SBOM/Ed25519）、記憶評測、Profile C 環境                            |

### 8.4 誠實縫合與具名偏離（2026-12-31）

以下為**目前誠實狀態**（刻意未接線／有意選擇），非功能、亦非待修缺口：

- **`TranslationCachePort`（翻譯快取，2027-01-01 已接線——ML-A6）**：`InMemoryTranslationCache` 實作並接進 composition root——由 `review_extraction` 核准譯本餵入（`put` 拒絕不\_fail review；canonical `translations[]` 是記錄），`translation_cache_warm` 可用（預熱用已核准譯本、不呼叫 LLM）；快取為 derived projection。OP-C1 的舊 gap 訊息釘樁斷言轉正向（「棘輪編碼舊限制」的預期修正）。`with_translation_cache` 保留為 seam。
- **`memory-extraction` in-process pipeline**：`ExtractionService`／`ProposalQueue`／`SessionCommitHook`／`BatchMerger` 為 **test-only**（OP-C2）；生產抽取唯一路徑為 caller 提交的 `memory.extract`（`ukma-mcp` handler 綁定 `store_extraction`）；`on_session_end` 只 commit session、不抽取（測試鎖定）。
- **`BootstrapSource`**：test-only `FakeSource`，0 個產品呼叫位點（已記錄，無行為變更）。
- **重 embed 佇列已移除（OP-C3 選項 C）**：`VectorSpaceManager` 不再持有 `ReembedJob`／`pending_reembeds()`／`complete_reembed()`；profile 切換 = `switched_profiles += 1` 計數；產品「切換 profile」的答案為**重建＋全量重 embed**（維度變動時）。
- **22 個零引用 `pub fn` 保留**：標註「OP-D3（2026-12-31）：此 workspace 無呼叫者……保留為 public 表面——<用途>；移除屬 API 變更決定」（例：`fuzzy_score`、`with_endpoint`、`mutation_event`、`privacy_document`、`rules_matching_batch`、`to_json_lines`、`key_fingerprint`、`is_planned`、`with_content_generator`、`blocks_of`）；`context-engine` 5 個零引用項已刪除、33 個僅內部項目保留；**W-5.5 compact backoff 無 producer**（註記不再聲稱 60 s）。
- **13 個未實作 op 是新功能**：不靜默實作；現誠實回報 `CAPABILITY_UNAVAILABLE`（retryable=false，wire 語意 2026-12-31 已核准，見 §7.2）。
- **無 wire 語意變更**：2026-12-31 的 [WIRE] 類變更（RM-E5/E8）僅收緊／補完已宣告語意——`deny_unknown_fields` 對應預先宣告的 `additionalProperties: false`（13 個 wire-facing request 型；6 個內部型別刻意不改）；`CAPABILITY_UNAVAILABLE` 本就在封閉錯誤碼集。
- **Postgres CJK tokenize（2027-01-01 ML-B5 選項 A 落地——adapter 端分段）**：`segment_cjk` 純函式（每個 CJK run 補其字元 bigram＋整個 run、兩側補空格避免與相鄰拉丁字符合併成單一 `simple` lexeme）；index 時存文件層級 `search_text`（`ALTER TABLE ... ADD COLUMN IF NOT EXISTS`＋connect 時對 NULL 行回填）；搜尋在新宣告 `postgres-simple-cjk-bigram-v1`（`postgres-simple` 保留）下用 `to_tsvector('simple', COALESCE(search_text, all_text))` 對 `plainto_tsquery('simple', 分段查詢)`。具名偏差：field 於 CJK analyzer 不套用（分段索引是文件層級）；RM-E11 釘樁斷言反轉（now 宣告雙 id）；**live 路徑未執行**（本機無 PostgreSQL 服務）。`zhparser`／`pg_jieba` 仍屬外部 image 依賴（超出範圍）。
- **多語計畫（L0–L5，2027-01-01）具名偏離**：(1) 標籤正規化**只做浅正規化**、無前綴匹配（`zh`→`zh-Hant` 是 `[WIRE]` 未核准；ML-A2）；(2) `head_language` 對非 episode item 仍回 `"en"`（回應值語義變更＝`[WIRE]` 未核准；ML-A3 選項 B）；(3) `document.search.languages` 的語言來源＝**呼叫端宣告的 `language_hint`**（無偵測器＋「不猜」原則；無 hint→fail-closed 不命中；ML-D1）；(4) `system.capabilities` 投影 `language` 塊（`[WIRE]` 已核准、additive 加 `data.properties.language`；`language` 未入 `data.required`；ML-D2）；(5) `config.get` 不投影 `language`（response schema 凍結；CLI `config show`＋樣板＋`config_set` 執行期合併履約 `UkmaConfigFile.language`；ML-E2）；(6) diacritic fold 為保守表、**預設 off**、fold≠transliteration（ML-B7）；(7) analyzer 宣告誠實化（`unicode-lower-v1`／`cjk-bigram-v1`；`cjk-jieba-v1` 只有在jieba 真的接進 adapter 才能再用；ML-B2）；(8) `cross_lingual_expansion`／`detection` 為保留位（ML-E1）。
- **Capability 宣告誠實**：`backup_restore` 於 9 檔／10 位點皆為 false（無 port 能證明）；`acl_filtering` 僅在有行為測試處為 true；`delete_tombstone` 於 tombstoned-marker 語意下為 true；`assert_ready` 在 4 條 profile 路徑 fail-closed。
- **`skill_find` 投影含 body**：`skill_projection_text()`（`SKILL_FIND_BODY_CHARS = 4096`）；body 於 `skill_register` 即經 `mask_on_write` 遮罩。
- **Go SDK 測試已寫、未執行**（本環境無 Go toolchain；不宣稱已執行）；live-DB（postgres/mysql DSN）測試同為本地 skip。
- **`RM-F6` 已結**：HTTP 緩衝於 RM-D2 後已存在；觀察——`read_line` 無 header 行長度上限，若日後收緊屬 [WIRE] 類任務。
- **`store_episode` 的 `key_facts` 經 `mask_on_write` 遮罩**（與 summary 同一遮罩；遮罩失敗 → 整筆記錄拒絕；遮罩值進入 fingerprint/revision，RM-B4）。
- **`begin_turn` 簽名 `(ctx, session_id, agent_id)`**，以 `(tenant, project)` 為界（RM-B5）。

---

## 9. 目錄結構

```
UKMA/
├── contracts/                  # L0 契約層（唯一事實來源）
│   ├── api/                    #   operation / error / scope registry（YAML）
│   ├── events/                 #   event registry + 71 事件 payload schemas
│   ├── schema/v1/              #   650 JSON Schemas + wire.schema.json
│   ├── fixtures/v1/            #   每操作 valid/invalid fixtures（權威 op id 目錄）
│   ├── mcp/                    #   tool-manifest.json + tools/*.input.schema.json
│   └── testing/                #   port-parity.json・test-coverage.json・third-party-inventory.json
├── crates/                     # L0–L4 Rust crates（45 個，含 adapters/）
│   ├── adapters/{embedded,filesystem,sqlite,postgres,mysql,qdrant,neo4j}/   # 7 個 L1 儲存 adapter
│   ├── adapters/domain-stores/ # ukma-domain-stores（L3 網域 ports 實作）
│   ├── memory-domain/  code-intelligence/  document-intelligence/  traceability-engine/
│   ├── retrieval-engine/  context-engine/  embedding-engine/  indexing-engine/
│   ├── storage-ports/  storage-router/  graph-engine/  intelligence-core/
│   ├── ukma-mcp/  ukma-cli/  ukma-server…（見 §8.1）
├── apps/
│   ├── ukma-server/            # HTTP/SSE/WebDAV/studio 表面
│   └── ukma-bot/               # chat harness
├── sdk/{go,python,typescript}/ # 三語言 SDK（生成同步）
├── web-studio/                 # 瀏覽器操作 UI
├── desktop/                    # in-process 桌面 host
├── vscode-extension/           # VS Code 擴充（唯讀查詢面）
├── jetbrains/  vs2022-extension/  dsh-ukma/   # IDE／外掛表面
├── github-action/  npm/        # CI action 與 installer
├── tools/{wire-schema,release-evidence,memory-eval,profile-c}/
├── scripts/                    # gen_contracts.py 等生成器與闸門腳本（含 audit/：9 個靜態量測腳本）
├── tests/                      # workspace 級整合測試資源
├── models/                     # embedding 模型資產（fastembed-src、manifest、licenses）
├── deploy/                     # helm 等部署資產
├── agent-rules/                # agent 規則資產
├── benchmark/  bench.json      # benchmark 定義
├── docs/                       # 本文件（唯一文件）
└── Cargo.toml                  # workspace（45 members + tools）
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                            | 元件    | 說明                                                                                                                                        |
| --------------------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `contracts/api/operation-registry.yaml`                               | L0 契約 | 337 操作・15 欄位・counts（权威）                                                                                                           |
| `contracts/api/error-registry.yaml`                                   | L0 契約 | 53 封閉錯誤碼                                                                                                                               |
| `contracts/api/scope-registry.yaml`                                   | L0 契約 | 50 scopes（deny-by-default）                                                                                                                |
| `contracts/events/event-registry.yaml`                                | L0 契約 | 71 註冊事件                                                                                                                                 |
| `contracts/schema/v1/wire.schema.json`                                | L0 契約 | wire $defs（domain 型別鏡像）                                                                                                               |
| `contracts/fixtures/v1/<op>/`                                         | L0 契約 | op id 權威目錄名（dot-form）                                                                                                                |
| `contracts/mcp/tool-manifest.json`                                    | L0 契約 | 337 MCP tools 投影                                                                                                                          |
| `scripts/gen_contracts.py`                                            | codegen | rust/mcp/ts/go/python 生成＋`generated/errors.rs`（retryable 單一來源）＋`contracts/api/test-index.json`（OP-D2）                           |
| `tools/wire-schema/src/main.rs`                                       | codegen | `wire_table!` 型別映射                                                                                                                      |
| `crates/ukma-contract-check/src/main.rs`                              | 闸門    | DOC-01..05 + SCHEMA-01/02 + PROP-10（2026-12-31 實測 24,975 checks／0 failed，中位 9.72 s）                                                 |
| `crates/ukma-contracts/src/generated/`                                | 生成物  | Rust 契約型別（不可手改）                                                                                                                   |
| `crates/ukma-mcp/src/gateway.rs`・`handlers/`                         | L4      | 驗證鏈與 337 handler bind                                                                                                                   |
| `crates/ukma-mcp/src/manifest.rs`                                     | L4      | 域計數 ratchet 常量                                                                                                                         |
| `crates/ukma-mcp/src/handlers/{kanban,mcp_tool,skill,hooks}.rs`       | L4      | 延伸網域 handlers                                                                                                                           |
| `crates/ukma-cli/src/main.rs`・`parse.rs`・`setup/`                   | L5      | 二進位入口・參數解析・專案初始化                                                                                                            |
| `crates/memory-domain/src/domain/types.rs`                            | L3      | MemoryKind・WorkingState・生命周期枚举                                                                                                      |
| `crates/memory-domain/src/fsrs.rs`・`consolidation.rs`・`validity.rs` | L3      | FSRS・九階段鞏固・bi-temporal                                                                                                               |
| `crates/memory-domain/src/service/namespaces.rs`                      | L3      | `ukma://` namespace 服務                                                                                                                    |
| `crates/memory-domain/src/domain/sessions.rs`                         | L3      | Session/Turn wire 型                                                                                                                        |
| `crates/code-intelligence/src/tristream.rs`・`synthesis/`             | L3      | B2/C2 移植闸門與合成 passes（`tb3` 已拆為 `synthesis/tb3/` 模組群：mod・common・part1..6＋`tests/{mod,t1..t3}.rs`，最大檔 1,583 行，OP-D4） |
| `crates/traceability-engine/src/domain.rs`・`service.rs`              | L3      | TraceLink・ValidityVector・生命週期                                                                                                         |
| `crates/document-intelligence/src/domain.rs`・`parsers/`              | L3      | 文件模型與 4 種 parsers                                                                                                                     |
| `crates/database-intelligence/src/{domain,config,service}.rs`         | L3      | 連線 registry・設定檔・profile・查詢規劃                                                                                                    |
| `crates/adapters/domain-stores/src/`                                  | L3      | 網域 ports 實作（`CodeGraphStore`・`DelegationBackend`・`DocumentPersistencePort`・`DatabaseDriverPort`；原 `dbclient` 已移除，OP-B1..B3）  |
| `crates/context-engine/src/gateway_loop.rs`                           | L3      | 11-step gateway 編排                                                                                                                        |
| `crates/storage-ports/src/{ports,migration,snapshot,capabilities}.rs` | L2      | 11 個 port traits                                                                                                                           |
| `apps/ukma-server/src/{lib,webdav,sse,stream,studio,tls}.rs`          | L5      | HTTP 表面全組件                                                                                                                             |
| `web-studio/src/render.js`                                            | L5      | 操作面板渲染（scope 能見性）                                                                                                                |
| `vscode-extension/src/{readonly,queryTree,queryPanel,crossSearch}.ts` | L5      | 查詢面（歷史唯讀白名單記錄 30 op；本地拒絕已解除）                                                                                          |
| `crates/storage-ports/src/fold.rs`                                    | L2      | 保守 diacritic 折疊表（ML-B7：default off；fold ≠ transliteration——Schönbrunn → schonbrunn）                                                |
| `crates/memory-domain/src/language.rs`                                | L3      | 語言偵測（vocabulary/script-unique→decided）＋浅正規化＋分片路由 `shard_of`（ML-A1/A2/C2）                                                  |
| `crates/ukma-composition/src/attach.rs`                               | L4      | `[language]` 設定接線：`attach_cjk_analyzer`／`attach_diacritic_fold`（ML-B1/B7/E1/E2）                                                     |

---

## 11. Database Intelligence 網域（DBAPI-01..06）

`database-intelligence` 是 L3 網域服務層的外部資料庫網域：以執行緒安全的方式管理**動態連線 registry**，對每個連線讀取 live schema 建立 **database profile**，再讓 agent 依據 profile 與問題內容規劃並執行查詢、依查詢結果生成有根據的內容。

| 操作                   | Scope              | 語意                                                                                     |
| ---------------------- | ------------------ | ---------------------------------------------------------------------------------------- |
| `database.connect`     | `database:connect` | 動態註冊（或取代）一個網路連線；有驅動時探測一次並誠實回報 `last_probe`                  |
| `database.disconnect`  | `database:connect` | 移除連線（連同其 profile）                                                               |
| `database.connections` | `database:read`    | 列出 caller scope 內的連線（精確 `(tenant, project)` 比對）                              |
| `database.profile`     | `database:read`    | 讀取或（`refresh`）重建 profile：經驅動讀取 table/column schema                          |
| `database.query`       | `database:query`   | 依據 profile 規劃 SQL（passthrough 驗證 或 确定性 profile-match），執行並回報 truncation |
| `database.generate`    | `database:query`   | 先查詢再經 `ContentGenerationPort` 生成內容；內容僅由實際returned rows 接地              |

不變式（由實作強制，非僅文件）：

1. **vendor SDK 隔離（ADR-021）**：網域只依賴 `DatabaseDriverPort`／`ContentGenerationPort` traits；sqlite/postgres/mysql 驅動位於 `ukma-domain-stores`（L3；物理路徑 `crates/adapters/domain-stores`，feature-gated，`sqlite` 為預設）。
2. **fail-closed**：engine 未 attached 驅動時回報 `CAPABILITY_UNAVAILABLE`，永不回空 profile／空 rows；query 必須先有 profile（否則 `INVALID_ARGUMENT` 並指明 `database.profile`）；row ceiling（預設 50、上限 1,000）由 plan 的 `LIMIT` 強制，超限拒絕而非靜默截斷。
3. **scope 隔離（§40.7）**：連線以 `(tenant_id, project_id, connection_id)` 為鍵；跨 scope 的查詢回報 `NOT_FOUND`（不洩漏存在性）。
4. **credential 永不外洩**：credential 不進 wire 型（`ConnectionSpec` 非 wire-visible）、不進 view、不進錯誤訊息或日誌；派生 connection id 的 hash 不含 credential。設定檔路徑上同樣成立：`~/.ukma/db.json` 的 entry 只存 `credential_env`（環境變數**名稱**），檔内出現 `credential` 欄位時 `deny_unknown_fields` 使整個檔案解析失敗——密鑰落盤是被拒絕的，不是被警告的；`credential_env` 指名的變數未設時，開機自動連線跳過該 entry 並报原因（永不無 credential 連線）。
5. **接地生成**：`database.generate` 的回報帶 `generator` 名（dev build 為 `rule-based/1` 确定性渲染器）與實際 plan/rows；LLM 產生器由 composition 層经 `attach_content_generator` 接入。

**部署設定（composition 接線，兩層）**：

1. **引擎啟用層（環境變數，僅開關）**：`UKMA_DB_SQLITE_ENDPOINT` / `UKMA_DB_POSTGRES_ENDPOINT` / `UKMA_DB_MYSQL_ENDPOINT` 設定後（且 `ukma-domain-stores` 對應 feature 開啟；`ukma-mcp` 側為 `dbclients` feature，預設關），gateway 啟動時 attach 該引擎的驅動（`attach_drivers_from_env`）。變數值本身不是連線位址。
2. **連線宣告層（設定檔）**：`~/.ukma/db.json`（`UKMA_DB_CONFIG` 可覆寫路徑），由 `ukma db-setup` 寫入（show / list-engines / write / remove / check 模式；`--check` 經本 build 編譯的驅動探測，無驅動的引擎如實报 "no driver"）。gateway 啟動時（`with_db_connections_from_config`，接進 `default_gateway` 與索引 gateway）自動註冊 well-formed entries；註冊不需驅動——無驅動引擎照常註冊，profile/query 回 `CAPABILITY_UNAVAILABLE`。每條結果以 stderr 報告，永不渲染 credential 值。連線 landing scope 由檔内 `tenant_id`/`project_id` 宣告（預設 `tenant-dev`/`project-dev`）。
3. **Wire 設定面（SYS-49..52）**：兩個設定檔的 registry 操作表面：`system.llm_config_get` / `system.llm_config_set`（`system:read` / `system:manage`）與 `system.db_config_get` / `system.db_config_set`（同 scopes）。讀取路徑遮罩 LLM credential：wire 視圖只帶 `api_key_set` + 固定遮罩 `***`，密鑰永不回傳（寫入時經 request 送達 host 檔案，之後不再出现在任何回應）；`db.json` 的 wire 視圖依構造無 credential（typed decode 與檔案自身的 `deny_unknown_fields` 在 gate 上同樣拒絕 `credential` 鍵）。**寫入在下次 gateway 啟動生效**（LLM runtime 是行程級 `OnceLock`、開機自動連線只在啟動跑一次；response 帶 `restart_required`，如實声明而不靜默吞掉）。malformed / 缺檔讀取回 `configured: false`，不是錯誤（"尚未設定" 是狀態不是失敗，與 CLI 嚮導同契約）。web-studio 的「Models & configuration」頁是這 4 個操作的表面。

測試：`crates/database-intelligence`（單元 + service matrix + config 單元）、`crates/ukma-mcp/tests/{db_env_wiring,db_config_boot}.rs`（env 接線與開機自動連線）、`crates/ukma-mcp/tests/config_files.rs`（SYS-49..52：遮罩、credential 拒絕、授權、失敗路徑）、`crates/ukma-cli`（db-setup 單元）、`crates/ukma-integration/tests/database_surface.rs`（經 gateway 的端到端）、`contracts/fixtures/v1/database.*` 與 `contracts/fixtures/v1/system.{llm,db}_config_*`（contract-check FIXTURES）。

---

## 附錄：權威與過時声明

- 本文件數字為 2026-12-31 實測（registry `counts.total: 337`、scope 50、error 53、event 71／71 有 publish point；contract-check 24,975 checks／0 failed、中位 9.72 s；層級 45 crates／0 violations；lock poison 0 處）。契約成長時以 `contracts/` 為準並同步更新本文件。
- `README.md` 中引用的舊版 spec 節號（§1/§6/§14 等）指向 git 歷史中的 v0.2.0 Full Spec；registry 後設資料的 `source:` 欄位同屬歷史指涉。機器闸門（`ukma-contract-check`）不讀本文件。
- 旧版 43 節全文可由 `git log --follow docs/UKMA_v0.2.0_Full_Spec.md` 追溯。
