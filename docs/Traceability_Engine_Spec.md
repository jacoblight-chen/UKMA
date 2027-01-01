# Traceability Engine 規格書（Traceability Engine Domain Specification）

| 項目         | 內容                                                                                                                             |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-27 程式碼實作掃描為基線；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`） |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                             |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                                |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格）                                                                                    |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為 Traceability Engine 網域的系統性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。

---

## 1. 系統說明

**Traceability Engine** 是 UKMA 的可追溯性網域（L3 網域服務層，crate：`crates/traceability-engine`）。它管理 **TraceLink 生命週期**（propose → validate → accept／revoke），建立 Requirement→Component→Symbol→TestCase→Evidence 的追溯链，提供覆蓋率查詢、Derivation Provenance，以及自動失效（staleness）與重驗證佇列。它是 L3 內部的最低網域——`memory-domain` 依賴它，它不依賴任何網域。

### 1.1 核心能力

- **TraceLink 生命週期**：6 態狀態機（`proposed`・`validated`・`accepted`・`rejected`・`stale`・`revoked`；`rejected`/`revoked` 為終態）；`propose_link`（`trace:write`）→ `validate_link`（`trace:verify`・staleness 檢查）→ `accept_link`／`revoke_link`（`trace:approve`）。
- **6 種 TraceKind**：`SPECIFIES`・`IMPLEMENTS`・`VERIFIES`・`REFERENCES`・`CONTRADICTS`・`DERIVED_FROM`（wire 為 SCREAMING_SNAKE 封閉集）。
- **三維有效性模型**（不坍縮為單一 stale 旗標）：workflow `state` ＋ `historical_validity`（valid/invalid/unverified）＋ `current_applicability`（applicable/requires_revalidation/not_applicable/unknown）＋ 索引新鮮度。
- **覆蓋率與缺口**：`query_coverage`・`find_design_gaps`（如 IMPLEMENTS 链的實作覆蓋）；`analyze_change_impact`（变更影響面沿链传播）。
- **DesignVerify（forward/reverse）**：`design_verify`（`trace:read`+`trace:write`）雙向設計一致性驗證。
- **Derivation Provenance（U8）**：`derivation_record`（`trace:approve`）記錄 derive/merge 血緣（method・confidence・source/target hash・producer）；`derivation_get` 讀取；`memory.derivation.recorded` 事件承載。
- **自動失效與重驗證**：來源 revision 變動 → 链入 `stale` → 重驗證佇列（`revalidate_stale`・`get_revalidation_job`・`revalidation_policy_set`）。
- **解釋與證據**：`explain_with_evidence`（accept 後 evidence 不可變）；`compare_revisions`。

### 1.2 規模快照（2026-12-27 實測）

| 量         | 值                                                                                             |
| ---------- | ---------------------------------------------------------------------------------------------- |
| 註冊操作   | **17**（`traceability.*`；TAPI 系列）                                                          |
| Scope      | **4**：`trace:read`・`trace:write`・`trace:verify`・`trace:approve`                            |
| 註冊事件   | **6**：`trace.link.{proposed,validated,accepted,revoked,stale}`・`trace.revalidation.accepted` |
| TraceKind  | **6**（封閉集・`TraceKind::ALL`）                                                              |
| TraceState | **6**（終態 2：rejected・revoked）                                                             |
| 依賴       | 僅 `storage-ports`・`ukma-types`・`ukma-contracts`（**不依賴圖引擎**；L3 最低）                |
| 測試       | `crates/traceability-engine/tests/` 6 檔                                                       |

### 1.3 設計原則

1. **狀態與真值分離**：`TraceState` 只是工作流狀態；链「曾經為真」（historical）與「仍然適用」（current）是獨立維度，永不坍縮為一個 `stale` 旗標（源码 doc 明示）。
2. **接受後不可變**：一經 accept，evidence 不可變；推翻需 revoke（終態）＋新 revision 的新链。
3. **自動失效**：來源 revision 變動自動觸發 staleness 與重驗證佇列，不靠人工巡檢。
4. **最小依賴面**：僅依賴 storage-ports/ukma-types/契約——可作為獨立函式庫被 `memory-domain`（DerivationProvenance）复用。
5. **審慎授權分級**：write（提案）／verify（驗證）／approve（裁決）三個寫入 scope 分離——提案者不能自我批准。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Traceability Engine 位於 **L3 網域服務層**，是 L3 內部依賴鏈的末端（**code → memory → traceability**）：

| 依賴             | 用途                                                                                                                                                                                                                 |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `storage-ports`  | Metadata/Outbox ports（TraceLink・Endpoint・Evidence 持久化）＋正規 6 段 `scope_key`（`tenant␟project␟repo␟workspace␟agent␟session`，U+1F 分隔符、單一契約函式；legacy 舊行於 open 時 rekey，RM-B1..B5，2026-12-31） |
| `ukma-types`     | 共用 wire 型別                                                                                                                                                                                                       |
| `ukma-contracts` | 生成契約型別（schema feature 發 JSON Schema）                                                                                                                                                                        |
| 被依賴           | `memory-domain`（DerivationProvenance・追溯銜接）                                                                                                                                                                    |

### 2.2 架構結構圖

```mermaid
flowchart TB
    GW["ukma-mcp gateway<br/>（驗證鏈後 dispatch 至 handlers）"]

    subgraph CRATE["traceability-engine（L3・最低網域）"]
        direction TB
        DOM["domain.rs<br/>TraceState・TraceKind・EndpointKind・ValidityVector"] --> LINK["link.rs<br/>TraceLink・Evidence・etag（sha256(id+0x00+revision) 前 8 字元）"]
        LINK --> SVC["service.rs<br/>生命週期・覆蓋率・impact・gap・explain・重驗證佇列"]
        SVC --> AN["analysis.rs<br/>DesignVerify（forward/reverse）・coverage 計算"]
        TIME["time.rs<br/>revision 比對與 staleness 判定"]
    end

    GW --> SVC
    SVC --> PORTS["storage-ports（Metadata・Outbox）→ storage-router（fail-closed）→ adapters"]
    PORTS --> STORE[("MetadataStore・Outbox")]
    MD["memory-domain（L3・上游依賴本網域）"] --> DOM
    DOC["document-intelligence・code-intelligence<br/>（endpoint 来源：requirement/symbol/testcase）"] -.->|revision 變動| TIME
```

### 2.3 關鍵架構決策

- **不依賴圖引擎**：覆盖/impact 分析在 metadata 层沿 TraceLink 計算，不走 GraphStore——這使本網域可被最小化部署复用。
- **etag 規則**：`sha256(id + 0x00 + revision)` 前 8 字元；所有狀態轉換以 etag CAS 防失落更新。
- **staleness 是判定不是旗標**：`time.rs` 以 endpoint revision 比對决定 `current_applicability`；heads 未知時回 `unknown`（不猜）。

---

## 3. 工作流程

### 3.1 活動圖：TraceLink 生命週期

```mermaid
flowchart TD
    START(["agent 發起 traceability.propose_link（trace:write）"]) --> VALID["gateway：schema 驗證 → scope → etag CAS"]
    VALID -->|失敗| ERR["錯誤 envelope（封閉錯誤碼集）"]
    VALID -->|通過| P["state=proposed（emit trace.link.proposed）"]
    P --> V{"validate_link（trace:verify）"}
    V -->|staleness 檢查失敗| ST["state=stale → 重驗證佇列（emit trace.link.stale）"]
    V -->|通過| VA["state=validated（emit trace.link.validated）"]
    VA --> A{"accept_link / revoke_link（trace:approve）"}
    A -->|accept| AC["state=accepted・evidence 不可變（emit trace.link.accepted）"]
    A -->|revoke| RV["state=revoked（終態・emit trace.link.revoked）"]
    ST --> RVQ["revalidate_stale → trace.revalidation.accepted"]
    AC --> END(["覆蓋率/impact/gap/explain 可查"])
```

### 3.2 循序圖：自動失效與重驗證

```mermaid
sequenceDiagram
    autonumber
    participant SRC as 上游網域（code/document revision 變動）
    participant TE as traceability-engine service
    participant MS as MetadataStore
    participant OB as Outbox
    participant AG as Agent（重驗證者）

    SRC->>TE: endpoint revision 變動（staleness 判定・time.rs）
    TE->>MS: 链 state → stale（不坍縮 historical/current 維度）
    TE->>OB: emit trace.link.stale
    AG->>TE: traceability.revalidate_stale（scope: trace:verify）
    TE->>OB: emit trace.revalidation.accepted
    TE-->>AG: 重驗證 job（get_revalidation_job 追蹤）
    AG->>TE: validate_link → accept/revoke（依 fresh 事實）
```

### 3.3 補充流程

1. **Derivation Provenance**：`derivation_record` 記錄 U8 血緣（memory 派生鏈的 produced target）；`memory.derivation.recorded` 事件與本網域的 derivation 操作銜接；precondition `derivation_wellformed` 在 gateway 检查。
2. **追溯建链来源**：document 域的需求候選（approved）與 code 域的 symbol 為 endpoint 主要来源；`find_related_tests`（code 域）輔助 VERIFIES 链。
3. **設計缺口闭环**：`find_design_gaps`＋document 域 `design_gaps`／`verify_design` 提供需求↔設計↞實作的雙向缺口報告（document 域兩者屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`，2026-12-31 核准）。

---

## 4. 資料模型

### 4.1 核心實體 ERD

```mermaid
erDiagram
    TRACE_LINK }o--|| ENDPOINT : "source"
    TRACE_LINK }o--|| ENDPOINT : "target"
    TRACE_LINK ||--o{ EVIDENCE : "accept 後不可變"
    TRACE_LINK ||--|| VALIDITY : "多維有效性"

    TRACE_LINK {
        string link_id PK
        string kind "6 種 TraceKind（封閉）"
        string state "proposed・validated・accepted・rejected・stale・revoked"
        string source_revision
        string target_revision
        string etag "sha256(id+revision) 前 8 字元"
        string rationale
    }
    ENDPOINT {
        string id PK
        string kind "requirement・code・test・document・other（EndpointKind）"
        string revision
    }
    EVIDENCE {
        string evidence_id PK
        string source "chunk id・derivation id 等"
    }
    VALIDITY {
        string historical "valid・invalid・unverified"
        string current "applicable・requires_revalidation・not_applicable・unknown"
        string freshness "索引新鮮度"
    }
```

### 4.2 關鍵模型規則

- **狀態非真值**：`TraceState.is_terminal()` 僅 `rejected`/`revoked`；`stale` 可經重驗證回到 validated 路徑。
- **三维獨立**：historical validity 在链被 asserted 的 revision 上判定；current applicability 以 observation heads 判定；heads 未知時 `unknown`（不可決定就說不可決定）。
- **Evidence 不可變**：accept 後 evidence 集合凍結；`DerivedFrom` 類链以 `DerivationProvenance` 記錄為 evidence。
- **CONTRADICTS 特殊語意**：`analysis.rs` 對 `Contradicts` 链做一致性告警（不同於覆蓋率語意）。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（17 操作）

**生命週期**

| 操作                                  | Scope           | 語意                       |
| ------------------------------------- | --------------- | -------------------------- |
| `traceability.propose_link`           | `trace:write`   | 提案新链（state=proposed） |
| `traceability.validate_link`          | `trace:verify`  | 驗證（staleness 檢查）     |
| `traceability.accept_link`            | `trace:approve` | 接受（evidence 凍結）      |
| `traceability.revoke_link`            | `trace:approve` | 撤回（終態）               |
| `traceability.get_link`・`list_links` | `trace:read`    | 讀取與列举                 |

**分析**

| 操作                                 | Scope                      | 語意                            |
| ------------------------------------ | -------------------------- | ------------------------------- |
| `traceability.query_coverage`        | `trace:read`               | Requirement→…→Evidence 覆蓋率   |
| `traceability.analyze_change_impact` | `trace:read`               | 沿链的变更影響面                |
| `traceability.find_design_gaps`      | `trace:read`               | 設計缺口報告                    |
| `traceability.design_verify`         | `trace:read`+`trace:write` | DesignVerify（forward/reverse） |
| `traceability.explain_with_evidence` | `trace:read`               | 以證據解釋链                    |
| `traceability.compare_revisions`     | `trace:read`               | revision 間差異                 |

**重驗證與血緣**

| 操作                                                    | Scope                         | 語意                                                                                                            |
| ------------------------------------------------------- | ----------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `traceability.revalidate_stale`・`get_revalidation_job` | `trace:verify`／`trace:read`  | 重驗證佇列                                                                                                      |
| `traceability.revalidation_policy_set`                  | `trace:approve`               | 重驗證政策（屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`；2026-12-31 wire 語意已核准） |
| `traceability.derivation_record`・`derivation_get`      | `trace:approve`／`trace:read` | Derivation Provenance（U8）                                                                                     |

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證 → scope 授權（4 scopes・deny-by-default）→ precondition → etag CAS（`revision_cas`／`optimistic_etag` 狀態機）→ handler。提案者（write）與裁決者（approve）scope 分離。

### 5.3 錯誤契約

適用碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`INVALID_ARGUMENT`・`CAPABILITY_UNAVAILABLE`（PENDING op）・`INTERNAL`。狀態機不允许的轉換（如對 rejected 链 accept）回明確拒絕（非靜默 no-op）。

### 5.4 事件契約（6 個封閉事件）

`trace.link.proposed`・`trace.link.validated`・`trace.link.accepted`・`trace.link.revoked`・`trace.link.stale`・`trace.revalidation.accepted`。producer：`TraceService`；aggregate：`trace_link`；每事件 required_scopes（如 `trace:approve`）與封閉 payload schema（`contracts/events/trace.link.*/`）。

### 5.5 版本與闸門

`api_major: 1`・`SCHEMA_CLOSED`；`tapi_matrix` 測試為操作矩陣 ratchet；`trace_event_emission` 測試锁定事件發射路徑；contract-check 锁定 counts。

---

## 6. 使用者介面（User Interface）

- **Web Studio**：traceability 链接管理——propose／validate／accept／revoke 表單**依 scope 能見性顯示**；revision diff（`compare_revisions`）；generic op panel。
- **VS Code 擴充**：唯讀查詢面板的「追溯」分頁（`trace.*` 唯讀 op 白名單成員）；交叉搜尋扇面。
- **CLI**：`ukma call traceability.<op> --args <json>`（逃逸閘）。

---

## 7. 應用程式介面（Application Interface）

| 表面 | 進入點               | traceability 網域投影            |
| ---- | -------------------- | -------------------------------- |
| MCP  | `ukma --mcp`         | 17 tools 之 1:1 投影             |
| HTTP | `apps/ukma-server`   | `POST /api/v1/traceability/<op>` |
| CLI  | `ukma call`          | 逃逸閘                           |
| SDK  | go/python/typescript | 與 registry 同步生成的 client    |

不變量：所有表面共用 gateway 驗證鏈；唯讀分析操作不携带 etag/idempotency。

---

## 8. 元件與功能清單

### 8.1 模組（`crates/traceability-engine/src/`）

| 模組          | 職責                                                                                                                            |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `domain.rs`   | TraceState・TraceKind（6・ALL）・EndpointKind・HistoricalValidity・CurrentApplicability・ValidityVector（SCHEMA_VERSION 1.2.3） |
| `link.rs`     | TraceLink・Evidence・etag 派生（sha256(id+0x00+revision) 前 8 字元）                                                            |
| `service.rs`  | 生命週期轉換・覆蓋率・impact・gap・explain・重驗證佇列・derivation                                                              |
| `analysis.rs` | DesignVerify（forward/reverse）・coverage 計算・Contradicts 告警                                                                |
| `time.rs`     | revision 比對與 staleness 判定（heads 未知 → unknown）                                                                          |

### 8.2 測試（`crates/traceability-engine/tests/`，6 檔）

`tapi_matrix`（操作矩陣）・`link_lifecycle_e2e`（propose→validate→accept 端到端）・`tapi17_design_verify`（DesignVerify）・`trace_event_emission`（6 事件發射路徑）・`w22_revalidation_policy`（重驗證政策）・`w24_derivation_provenance`（U8 血緣）。

---

## 9. 目錄結構

```
crates/traceability-engine/
├── Cargo.toml            # 最窄依賴：storage-ports・ukma-types・ukma-contracts
├── src/
│   ├── lib.rs・domain.rs・link.rs・service.rs・analysis.rs・time.rs
└── tests/                # 6 個 contract/e2e 測試檔
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                        | 說明                                          |
| ----------------------------------------------------------------- | --------------------------------------------- |
| `contracts/api/operation-registry.yaml`（`traceability.*` 17 條） | 操作契約权威                                  |
| `contracts/api/scope-registry.yaml`（4 個 trace scopes）          | scope 定义                                    |
| `contracts/events/trace.link.*/`・`trace.revalidation.accepted/`  | 6 個事件的 payload schema                     |
| `contracts/fixtures/v1/traceability.<op>/`                        | fixtures（contract-check 闸門）               |
| `crates/traceability-engine/src/domain.rs`                        | 状态机/型別/三维有效性（源碼 doc 明示不坍縮） |
| `crates/traceability-engine/src/analysis.rs`                      | 覆蓋率・impact・gap・DesignVerify             |
| `crates/memory-domain/`（依賴本網域）                             | DerivationProvenance 消费者（code_link 等）   |
| `crates/document-intelligence/`・`crates/code-intelligence/`      | endpoint 来源（requirement・symbol）          |

---

## 11. 網域專章：有效性模型與 U8 血緣

1. **三维模型（不坍縮）**：源码明示——"`TraceState` is only a workflow state"；historical（链在其 asserted revision 上是否為真）與 current（是否仍適用於 heads）永不合并进一個 `stale` 旗標。这使「历史曾真、现已不适用」与「从来未真」可区分。
2. **unknown 是诚实答案**：heads 未知时 `current_applicability = unknown`——不可决定就声明不可决定，不默认 applicable。
3. **U8 Derivation Provenance**：`derivation_record` 携带 method（extract/compile/derive/merge）・confidence・source/target hash・producer；precondition `derivation_wellformed` 在 gateway 检查；`memory-domain` 以 produced target 消费（memory 派生链的可追溯性由本网域承担）。
4. **CONTRADICTS 链**：分析层对其做一致性告警而非覆盖率计算——矛盾链的存在是信号，不是缺口。
5. **重驗證政策**：`revalidation_policy_set`（`trace:approve`）控制 staleness 后的处理策略；政策变更与链状态变更同为受审计的 approve 级操作。

---

## 附錄：權威與過時声明

- 本文件的數字為 2026-12-27 實測（operation registry `traceability.*` 17 條、scope registry 4 個 trace scopes、event registry 6 個 trace 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- crate 描述字串中的「13 operations（TAPI-01..13）」為歷史版本指涉；現行權威是 operation registry 的 17 條 `traceability.*`。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；通用契約（驗證鏈、錯誤集、事件投遞）不在本文件重複。
