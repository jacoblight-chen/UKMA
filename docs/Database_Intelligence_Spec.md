# Database Intelligence 規格書（Database Intelligence Domain Specification）

| 項目         | 內容                                                                                                                             |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-27 程式碼實作掃描為基線；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`） |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                             |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                                |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格；其第 11 章為本網域原摘述）                                                          |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為 Database Intelligence 網域的系统性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。

---

## 1. 系統說明

**Database Intelligence** 是 UKMA 的外部資料庫網域（L3 網域服務層，crate：`crates/database-intelligence`，操作前綴 `DBAPI-01..06`）。它以執行緒安全的方式管理**動態連線 registry**，對每個連線讀取 live schema 建立 **database profile**，再讓 agent 依據 profile 與問題內容規劃並執行查詢、依查詢結果生成有根據的內容。

### 1.1 核心能力

- **動態連線 registry**：`database.connect`／`disconnect`／`connections`；執行緒安全；caller scope 以精確 `(tenant, project)` 比對隔離。
- **Schema profiling**：`database.profile`（可 `refresh` 重建）；經驅動讀取 table/column schema，組出 database profile。
- **查詢規劃與執行**：`database.query`；兩條確定性路徑——passthrough 驗證（唯讀 SQL 通過計劃驗證）或 profile-match（由 profile 确定性生成 SQL）；row ceiling 由 plan 的 `LIMIT` 強制（預設 50、上限 1,000），超限**拒絕**而非靜默截斷，回報 truncation 旗標。
- **接地生成**：`database.generate`；先查詢再經 `ContentGenerationPort` 生成內容；內容僅由實際 returned rows 接地，回報帶 `generator` 名（dev build 為 `rule-based/1` 确定性渲染器）與實際 plan/rows。

### 1.2 規模快照（2026-12-27 實測）

| 量       | 值                                                                                                                                                        |
| -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 註冊操作 | **6**（`database.connect`・`disconnect`・`connections`・`profile`・`query`・`generate`）                                                                  |
| Scope    | **3**：`database:connect`・`database:read`・`database:query`                                                                                              |
| 註冊事件 | **0**（本網域目前不發布封閉事件；狀態經 wire config 面 SYS-49..52 觀察）                                                                                  |
| 驅動     | `ukma-domain-stores`（L3；物理路徑 `crates/adapters/domain-stores`）：`DatabaseDriverPort` 實作——sqlite（預設 feature）・postgres・mysql（feature-gated） |
| 測試     | `crates/database-intelligence/tests/service_matrix.rs`＋gateway 接線/設定檔/端到端測試（見第 8 章）                                                       |

### 1.3 設計原則

1. **vendor SDK 隔離（ADR-021）**：網域只依賴 `DatabaseDriverPort`／`ContentGenerationPort` traits；驅動位於 `ukma-domain-stores`（L3；物理路徑 `crates/adapters/domain-stores`；原 `adapters/dbclient` 已於 2026-12-31 移除，OP-B1..B3），`ukma-contracts` 不依賴任何資料庫。
2. **fail-closed**：未 attach 驅動時回 `CAPABILITY_UNAVAILABLE`，永不回空 profile／空 rows；query 必須先有 profile（否則 `INVALID_ARGUMENT` 並指明 `database.profile`）。
3. **credential 永不外洩**：credential 不進 wire 型、不進 view、不進錯誤訊息或日誌；設定檔只存環境變數**名稱**（`credential_env`）。
4. **誠實回報**：探測結果（`last_probe`）、truncation、generator 名與實際 rows 如實回報；「尚未設定」是狀態（`configured: false`）不是失敗。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Database Intelligence 位於 **L3 網域服務層**，是依賴面最窄的網域之一（`Cargo.toml` 實測）：僅依賴 `serde`・`serde_json`・`sha2`・`ukma-contracts`（可選 `schemars`）——**不依賴** storage-ports／graph/retrieval 引擎；資料庫連線經 port trait 由 composition 層注入驅動。

| 依賴                       | 用途                                                                                                                          |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `ukma-contracts`           | 生成契約型別（wire schema 閉合，ADR-058）                                                                                     |
| `serde`・`sha2`            | 序列化與 connection id 派生 hash（不含 credential）                                                                           |
| `ukma-domain-stores`（L3） | `DatabaseDriverPort` 實作：sqlite/postgres/mysql 驅動（feature-gated；sqlite 預設；物理路徑 `crates/adapters/domain-stores`） |

### 2.2 架構結構圖

```mermaid
flowchart TB
    GW["ukma-mcp gateway<br/>（驗證鏈後 dispatch・dbclients feature）"]

    subgraph CRATE["database-intelligence（L3）"]
        direction TB
        DOM["domain.rs<br/>ConnectionSpec・DatabaseProfile・QueryPlan"] --> CONN["service/connections.rs<br/>動態連線 registry（執行緒安全・tenant/project 隔離）"]
        CONN --> PROF["service/profile.rs<br/>live schema 探測 → profile"]
        PROF --> PLAN["service/planner.rs<br/>passthrough 驗證・profile-match・LIMIT ceiling"]
        PLAN --> QUERY["service/query.rs<br/>執行＋truncation 回報"]
        QUERY --> GEN["service/generate.rs<br/>接地生成（ContentGenerationPort）"]
        CFG["config.rs<br/>~/.ukma/db.json（deny_unknown_fields・credential_env）"]
    end

    GW --> CONN
    GW --> PROF
    GW --> QUERY
    CFG -.->|"開機自動連線"| CONN
    SVC["composition<br/>attach_drivers_from_env・attach_drivers_from_config"] --> CONN
    CONN --> DRV["DatabaseDriverPort（trait・storage 中立）"]
    DRV --> ADAPTER["ukma-domain-stores（L3）<br/>sqlite・postgres・mysql"]
    ADAPTER --> EXT[("外部資料庫")]
    GEN --> CG["ContentGenerationPort<br/>（dev: rule-based/1・LLM 由 composition 接入）"]
```

### 2.3 關鍵架構決策

- **註冊不需驅動**：開機自動連線（`with_db_connections_from_config`）對 well-formed entries 一律註冊；無驅動的引擎照常註冊，profile/query 回 `CAPABILITY_UNAVAILABLE`——註冊與驅動是兩個獨立失敗面。
- **兩層部署設定**：引擎啟用層（環境變數僅開關：`UKMA_DB_SQLITE_ENDPOINT` 等，值本身不是連線位址）與連線宣告層（`~/.ukma/db.json`，由 `ukma db-setup` 寫入）。
- **row ceiling 是計劃屬性**：上限在 plan 的 `LIMIT` 中強制；超限拒絕（`RESOURCE_LIMIT`），不是查完再截斷。

---

## 3. 工作流程

### 3.1 活動圖：query 的端到端流程

```mermaid
flowchart TD
    START(["agent 發起 database.query"]) --> VALID["gateway：schema 驗證 → scope（database:query）"]
    VALID -->|失敗| ERR["錯誤 envelope（封閉錯誤碼集）"]
    VALID -->|通過| LOOKUP{"連線存在於 caller (tenant, project)？"}
    LOOKUP -->|否| NF["NOT_FOUND（不洩漏存在性・跨 scope）"]
    LOOKUP -->|是| DRIVER{"驅動已 attach？"}
    DRIVER -->|否| CU["CAPABILITY_UNAVAILABLE（fail-closed）"]
    DRIVER -->|是| PLAN["QueryPlanner：passthrough 驗證 或 profile-match 生成"]
    PLAN -->|無 profile| IA["INVALID_ARGUMENT（指明先做 database.profile）"]
    PLAN -->|超限| RL["RESOURCE_LIMIT（拒絕而非靜默截斷）"]
    PLAN -->|通過| EXEC["經驅動執行（credential 由環境變數取名）"]
    EXEC --> RESP["response：rows・truncation 旗標・plan"]
    RESP --> END(["回傳呼叫者"])
```

### 3.2 循序圖：connect → profile → query → generate

```mermaid
sequenceDiagram
    autonumber
    participant AG as Agent（MCP client）
    participant GW as Gateway（ukma-mcp）
    participant DB as database-intelligence service
    participant DRV as domain-stores 驅動（sqlite/postgres/mysql）
    participant CG as ContentGenerationPort

    AG->>GW: database.connect（scope: database:connect）
    GW->>DB: register(connection, credential 不入 wire)
    DB->>DRV: 探測一次（有驅動時）
    DB-->>AG: last_probe 誠實回報（成功或失敗原因）
    AG->>GW: database.profile（scope: database:read・可 refresh）
    GW->>DB: 讀取 live table/column schema
    DB-->>AG: DatabaseProfile
    AG->>GW: database.generate（scope: database:query）
    GW->>DB: plan → query（rows・truncation）
    DB->>CG: generate(prompt, rows)
    CG-->>DB: 內容（僅由 returned rows 接地）
    DB-->>AG: {content, generator, plan, rows}
```

### 3.3 補充流程

1. **開機自動連線**：gateway 啟動（`default_gateway` 與索引 gateway）讀 `~/.ukma/db.json`；well-formed entries 自動註冊；`credential_env` 指名的變數未設時跳過該 entry 並報原因（永不無 credential 連線）；每條結果以 stderr 報告，永不渲染 credential 值。
2. **Wire 設定面（SYS-49..52）**：`system.db_config_get/set` 提供 `db.json` 的 registry 操作表面；wire 視圖依構造無 credential（typed decode 與檔案 `deny_unknown_fields` 在 gate 上拒絕 `credential` 鍵）。web-studio「Models & configuration」頁是其表面。
3. **db-setup CLI**：`ukma db-setup`（show／list-engines／write／remove／check 模式）；`--check` 經本 build 編譯的驅動探測，無驅動的引擎如實報 "no driver"。

---

## 4. 資料模型

### 4.1 核心實體 ERD

```mermaid
erDiagram
    CONNECTION ||--o| PROFILE : "schema snapshot"
    CONNECTION ||--o{ QUERY : "executed via plan"

    CONNECTION {
        string connection_id PK "派生 hash・不含 credential"
        string tenant_id "scope 鍵"
        string project_id "scope 鍵"
        string endpoint_kind "sqlite・postgres・mysql"
        string last_probe "誠實探測結果"
    }
    PROFILE {
        string connection_id FK
        array tables "table・column schema"
        string captured_at
        bool refreshed
    }
    QUERY {
        string sql "passthrough 或 profile-match 生成"
        u32 limit "row ceiling（預設 50・上限 1000）"
        bool truncated
        array rows
    }
```

### 4.2 關鍵模型規則

- **scope 隔離**：連線以 `(tenant_id, project_id, connection_id)` 為鍵；跨 scope 查詢回 `NOT_FOUND`（不洩漏存在性）。
- **credential 三不**：不進 wire 型（`ConnectionSpec` 非 wire-visible）、不進 view、不進錯誤／日誌；`~/.ukma/db.json` entry 只存 `credential_env`（變數名稱）；檔内出現 `credential` 欄位時整個檔案解析失敗（密鑰落盤是被拒絕的，不是被警告的）。
- **接地生成**：`database.generate` 的回報帶 `generator` 名與實際 plan/rows；生成內容不得引用未 returned 的資料。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（6 操作，DBAPI-01..06）

| 操作                   | Scope              | 語意                                                                                   |
| ---------------------- | ------------------ | -------------------------------------------------------------------------------------- |
| `database.connect`     | `database:connect` | 動態註冊（或取代）一個網路連線；有驅動時探測一次並誠實回報 `last_probe`                |
| `database.disconnect`  | `database:connect` | 移除連線（連同其 profile）                                                             |
| `database.connections` | `database:read`    | 列出 caller scope 內的連線（精確 `(tenant, project)` 比對）                            |
| `database.profile`     | `database:read`    | 讀取或（`refresh`）重建 profile：經驅動讀取 table/column schema                        |
| `database.query`       | `database:query`   | 依據 profile 規劃 SQL（passthrough 驗證或确定性 profile-match），執行並回報 truncation |
| `database.generate`    | `database:query`   | 先查詢再經 `ContentGenerationPort` 生成內容；內容僅由實際 returned rows 接地           |

fixtures：`contracts/fixtures/v1/database.*`（contract-check FIXTURES 闸門）。

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證 → scope 授權 → precondition → idempotency → etag CAS → handler。本網域操作均經 `(tenant, project)` scope 鍵過濾，表面層不加碼。

### 5.3 錯誤契約

適用碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`（跨 scope）・`INVALID_ARGUMENT`（缺 profile 等）・`RESOURCE_LIMIT`（row ceiling）・`CAPABILITY_UNAVAILABLE`（無驅動／驅動未 attach）・`INTERNAL`。設定檔未設定回 `configured: false`（狀態非錯誤）。

### 5.4 事件契約

本網域目前**無註冊事件**（event registry 無 `database.*`）；設定變更的生效語意由 wire 設定面的 `restart_required` 宣告承載（寫入在下次 gateway 啟動生效，如實声明）。

### 5.5 版本與闸門

`api_major: 1`・`SCHEMA_CLOSED`；`db.json` 的 wire decode 為 `deny_unknown_fields`（未知鍵＝解析失敗）；contract-check 锁定 fixtures 與 counts。

---

## 6. 使用者介面（User Interface）

- **CLI**：`ukma db-setup`（show／list-engines／write／remove／check；寫入 `~/.ukma/db.json`，永不渲染 credential 值）。
- **Web Studio**：「Models & configuration」頁（SYS-49..52 的 4 個設定操作表面）；generic op panel 可呼叫 6 個 database 操作。
- **VS Code 擴充**：database 域不在唯讀查詢面板五域白名單中（白名單外本地拒絕）；經交叉搜尋或 `ukma call` 逃逸閘取用。

---

## 7. 應用程式介面（Application Interface）

| 表面   | 進入點                                         | database 網域投影                                                                                   |
| ------ | ---------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| MCP    | `ukma --mcp`                                   | 6 tools；驅動位於 `ukma-domain-stores`，需對應 feature（`ukma-mcp` 側 `dbclients` feature，預設關） |
| HTTP   | `apps/ukma-server`                             | `POST /api/v1/database/<op>`                                                                        |
| CLI    | `ukma db-setup`・`ukma call database.<op>`     | 設定精靈＋逃逸閘                                                                                    |
| 設定檔 | `~/.ukma/db.json`（`UKMA_DB_CONFIG` 覆寫路徑） | 開機自動連線宣告                                                                                    |

---

## 8. 元件與功能清單

### 8.1 模組（`crates/database-intelligence/src/`）

| 模組                     | 職責                                                                |
| ------------------------ | ------------------------------------------------------------------- |
| `domain.rs`              | ConnectionSpec・DatabaseProfile・QueryPlan・wire 型                 |
| `config.rs`              | `~/.ukma/db.json` decode（`deny_unknown_fields`・`credential_env`） |
| `service/connections.rs` | 動態連線 registry（執行緒安全・scope 隔離）                         |
| `service/profile.rs`     | live schema 探測與 profile 重建                                     |
| `service/planner.rs`     | SQL 規劃（passthrough 驗證・profile-match・LIMIT ceiling）          |
| `service/query.rs`       | 查詢執行與 truncation 回報                                          |
| `service/generate.rs`    | 接地生成（ContentGenerationPort 接線）                              |

### 8.2 測試

| 測試                                                           | 覆蓋                                              |
| -------------------------------------------------------------- | ------------------------------------------------- |
| `crates/database-intelligence/tests/service_matrix.rs`         | 單元＋service matrix＋config 單元                 |
| `crates/ukma-mcp/tests/db_env_wiring.rs`                       | 環境變數驅動接線（`attach_drivers_from_env`）     |
| `crates/ukma-mcp/tests/db_config_boot.rs`                      | 開機自動連線（`with_db_connections_from_config`） |
| `crates/ukma-mcp/tests/config_files.rs`                        | SYS-49..52：遮罩、credential 拒絕、授權、失敗路徑 |
| `crates/ukma-cli`（db-setup 單元）                             | 設定精靈                                          |
| `crates/ukma-integration/tests/database_surface.rs`            | 經 gateway 的端到端                               |
| `contracts/fixtures/v1/database.*`・`system.{llm,db}_config_*` | contract-check FIXTURES                           |

---

## 9. 目錄結構

```
crates/
├── database-intelligence/
│   ├── Cargo.toml            # 最窄依賴面：serde・sha2・ukma-contracts
│   ├── src/
│   │   ├── lib.rs・domain.rs・config.rs
│   │   └── service/{connections,profile,planner,query,generate}.rs
│   └── tests/service_matrix.rs
└── adapters/domain-stores/   # L3 網域 ports 實作（物理路徑；原 `adapters/dbclient` 已於 2026-12-31 移除，OP-B1..B3）
    ├── Cargo.toml          # 驅動 feature：sqlite（預設）・postgres・mysql
    └── src/{sqlite,postgres,mysql}_driver.rs   # DatabaseDriverPort
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                   | 說明                                                           |
| ------------------------------------------------------------ | -------------------------------------------------------------- |
| `contracts/api/operation-registry.yaml`（`database.*` 6 條） | 操作契約權威                                                   |
| `contracts/api/scope-registry.yaml`（3 個 database scopes）  | scope 定義                                                     |
| `contracts/fixtures/v1/database.<op>/`                       | fixtures（contract-check 闸門）                                |
| `crates/database-intelligence/src/config.rs`                 | `db.json` schema 與 credential_env 規則                        |
| `crates/database-intelligence/src/service/planner.rs`        | row ceiling 與 passthrough 驗證                                |
| `crates/adapters/domain-stores/src/`                         | `DatabaseDriverPort` 實作：外部資料庫驅動（feature-gated；L3） |
| `crates/ukma-mcp/src/`（`dbclients` feature，預設關）        | gateway 側驅動 attach 與 handlers                              |
| `~/.ukma/db.json`                                            | 連線宣告設定檔（只存 `credential_env`）                        |

---

## 11. 網域專章：部署設定與 wire 設定面

**兩層部署設定（composition 接線）**：

1. **引擎啟用層（環境變數，僅開關）**：`UKMA_DB_SQLITE_ENDPOINT`／`UKMA_DB_POSTGRES_ENDPOINT`／`UKMA_DB_MYSQL_ENDPOINT` 設定後（且 `ukma-domain-stores` 對應 feature 開啟；`ukma-mcp` 側為 `dbclients` feature，預設關），gateway 啟動時 attach 該引擎的驅動。變數值本身不是連線位址。
2. **連線宣告層（設定檔）**：`~/.ukma/db.json`；gateway 啟動時自動註冊 well-formed entries（註冊不需驅動）；連線 landing scope 由檔内 `tenant_id`／`project_id` 宣告（預設 `tenant-dev`／`project-dev`）。
3. **Wire 設定面（SYS-49..52）**：`system.db_config_get`／`set`（`system:read`／`system:manage`）。寫入在下次 gateway 啟動生效（response 帶 `restart_required`，如實声明而不靜默吞掉）；malformed／缺檔讀取回 `configured: false`，不是錯誤。

---

## 附錄：權威與過時声明

- 本文件的數字為 2026-12-27 實測（operation registry `database.*` 6 條、scope registry 3 個 database scopes、event registry 無 `database.*` 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；其第 11 章（DBAPI-01..06）為本網域的摘述版本，本文件為完整規格。
