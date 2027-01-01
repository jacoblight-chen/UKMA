# Document Intelligence 規格書（Document Intelligence Domain Specification）

| 項目         | 內容                                                                                                                             |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態     | 現行版本（2026-12-31 依兩輪修正與最佳化計畫改寫；2026-12-27 程式碼實作掃描為基線；章節規劃比照 `docs/UKMA_v0.2.0_Full_Spec.md`） |
| 契約版本     | `spec_version 0.2.1`・`api_major 1`・`SCHEMA_CLOSED`                                                                             |
| 機器可讀權威 | `contracts/`（operation / error / scope / event registry、JSON Schema、fixtures）                                                |
| 上位文件     | `docs/UKMA_v0.2.0_Full_Spec.md`（系統總規格）                                                                                    |

> **權威順序**：契約以 `contracts/` 目錄為準；本文件為 Document Intelligence 網域的系统性說明規格。兩者不一致時，以 registry 與 schemas 為準（ADR：契約先於文件）。

---

## 1. 系統說明

**Document Intelligence** 是 UKMA 的文件知識網域（L3 網域服務層，crate：`crates/document-intelligence`）。它解析 Markdown／PDF（僅文本層，無 OCR）／DOCX／HTML 為結構化區塊，抽取需求候選，並從程式碼事實渲染架構文件，讓需求與文件成為可追溯、可檢索的一級知識資產。

### 1.1 核心能力

- **多格式解析**：4 種 parsers（`parsers/{markdown,pdf,docx,html}.rs`；PDF 用 lopdf 取文本層、DOCX 用 zip+quick-xml 解 container）；區塊化（heading／paragraph／list／code）與 `content_hash`（sha256）指紋。
- **Ingest 工作流**：`document.ingest`（非同步 job）→ `get_ingest_job`／`cancel_ingest_job`；`reindex`・`remove_source`・`invalidate_revision` 生命週期。
- **需求抽取與 review**：`extract_requirements`・`list_requirements`・`review_requirement`（approved/rejected lifecycle）；`extract_relations`（文件間關係候選）。
- **檢索與 span**：`document.search`（混合檢索；tokenize 為 Unicode 小寫——ML-B3；**語言過濾（ML-D1，2027-01-01）**：可選 `languages` 以**呼叫端宣告**的 `language_hint` 經浅正規化（ML-A2：trim／小寫／`_`→`-`）後**精確比對**；**無 hint→不命中**（fail-closed、誠實 absence）；空 `languages`＝no-op；document 域無語言偵測器——自動偵測違反「不猜」原則）・`get_document`・`get_source_span`・`parse_preview`・`list_doc_sources`。
- **架構文件渲染**：`document.generate_architecture_doc` 從 `ArchitectureFactsPort`（程式碼事實）渲染；**未接線 port 時誠實拒絕**（不產出虛構文件）。
- **設計一致性**：`verify_consistency`・`design_gaps`・`verify_design`（與 traceability 域的 design gap 分析銜接；`design_gaps`／`verify_design` 屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`，2026-12-31 核准）。
- **媒體與 watch**：`describe_media`・`download`・`watch`／`unwatch`／`watch_list`（URL 來源 watching）；`layers`（多層視圖）。
- **標籤與屬性**：`set_tags`・`batch_set_tags`・`set_attrs`（metadata 面）。

### 1.2 規模快照（2026-12-27 實測）

| 量         | 值                                                                                                                                                                                   |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 註冊操作   | **29**（`document.*`）                                                                                                                                                               |
| Scope      | **5**：`document:read`・`document:index`・`document:analyze`・`document:review`・`document:index_admin`                                                                              |
| Scope 分佈 | `document:read` 10・`document:index` 9・`document:analyze` 7・`document:review` 1・`document:index_admin` 2                                                                          |
| 註冊事件   | **11**（ingest.accepted/cancelled・extraction.proposed・relation.proposed・requirement.reviewed・revision.stale・index.rebuilt・tags.updated・attrs.updated・watch.refreshed/stale） |
| Features   | `ocr-tesseract`・`http-media`（皆預設關；http(s) 來源 fail-closed）                                                                                                                  |
| 測試       | `crates/document-intelligence/tests/` 11 檔                                                                                                                                          |

### 1.3 設計原則

1. **僅文本層 PDF**：PDF 解析取文本層（lopdf），無 OCR；OCR（tesseract）與 HTTP 媒體轉錄（VLM/whisper）為 opt-in features，未開啟時如實拒絕。
2. **fail-closed 媒體來源**：`apps/ukma-server` 預設不啟用 `http-media`，`FileDocumentSourcePort::read()` 對 `http(s)://` `artifact_ref` **fail-closed by design**——不嘗試連線，回 `SOURCE_UNAVAILABLE`；成功路徑用本地檔案路徑或 `file://` URI。
3. **不可信來源闸門**：`service/untrusted_gate.rs` 對不可信來源的抽取結果施加额外審查（review 流程）。
4. **誠實渲染**：架構文件僅由實際的程式碼事實接地；缺 port、缺事實時拒絕，不產生幻覺內容。
5. **依賴最窄**：只依賴 `indexing-engine`・`ukma-types`・`storage-ports`・`ukma-contracts`（`Cargo.toml` 實測）。

---

## 2. 系統架構

### 2.1 層級定位與依賴

Document Intelligence 位於 **L3 網域服務層**；`Cargo.toml` 實測依賴：

| 依賴                           | 用途                                                             |
| ------------------------------ | ---------------------------------------------------------------- |
| `indexing-engine`              | ingest 狀態機（job 生命周期・generation）                        |
| `storage-ports`                | ArtifactPort・MetadataPort・FullTextPort・VectorPort・OutboxPort |
| `ukma-types`・`ukma-contracts` | 共用 wire 型別與生成契約型別                                     |
| `lopdf`・`zip`・`quick-xml`    | PDF 文本層・DOCX container・XML 解析                             |
| `mime_guess`                   | watched URL 來源的 MIME 偵測                                     |
| `ureq`・`base64`（optional）   | `http-media` feature：OpenAI 相容 HTTP 媒體轉錄/描述             |

### 2.2 架構結構圖

```mermaid
flowchart TB
    GW["ukma-mcp gateway<br/>（驗證鏈後 dispatch 至 handlers）"]

    subgraph CRATE["document-intelligence（L3）"]
        direction TB
        SRC["file_source.rs・media_provider.rs<br/>artifact_ref 解析（path/file:// ；http(s) 依 feature）"] --> PARSE["parsers/<br/>markdown・pdf（文本層）・docx・html"]
        PARSE --> DOM["domain.rs<br/>DocumentSource・DocumentBlock・RequirementCandidate"]
        DOM --> ING["service/ingest.rs<br/>job 工作流（accepted → ready → committed）"]
        ING --> REQ["service/requirements.rs・relations.rs<br/>需求候選抽取與 review"]
        ING --> ARCH["service/architecture_doc.rs<br/>ArchitectureFactsPort 渲染（誠實拒絕）"]
        ING --> CONS["service/consistency.rs<br/>verify_consistency・design_gaps・verify_design"]
        META["service/metadata.rs・watches.rs・media.rs"]
    end

    GW --> ING
    ING --> IDX["indexing-engine（L2-pre）"]
    REQ --> PORTS["storage-ports → storage-router（fail-closed）→ adapters"]
    ING --> PORTS
    META --> PORTS
    PORTS --> STORE[("Artifact・Metadata・FTS・Vector・Outbox")]
```

### 2.3 關鍵架構決策

- **job 化 ingest**：ingest 為非同步 job（`job_submit` 狀態機）；job 狀態經 `get_ingest_job` 觀察、Outbox 事件（`document.ingest.accepted`）廣播；HTTP 表面另有 SSE stream。
- **media provider 分層**：本地來源走 `FileDocumentSourcePort`；`describe_media` 的轉錄/VLM 描述走 `http-media` feature 的 OpenAI 相容 adapter（預設關，關閉時拒絕）。
- **in-memory artifacts**：`service/inmemory_artifacts.rs` 供測試與無 adapter 部署；產品部署用 ArtifactPort adapter。
- **Outbox seq 原子性（RM-C5，2026-12-31）**：outbox `seq` 原子分配——sqlite 單句 `INSERT … SELECT COALESCE(MAX(seq),0)+1 … ON CONFLICT(scope,event_id) DO NOTHING`（不再以 `INSERT OR IGNORE` 靜默丟失）；postgres 用 `pg_advisory_xact_lock`；mysql 用 `ON DUPLICATE KEY UPDATE seq = seq`。冪等重投不重新編號、也不丟事件。

---

## 3. 工作流程

### 3.1 活動圖：ingest 端到端流程

```mermaid
flowchart TD
    START(["agent 或 studio 提交 document.ingest"]) --> VALID["gateway：schema 驗證 → scope（document:index）→ idempotency"]
    VALID -->|失敗| ERR["錯誤 envelope（封閉錯誤碼集）"]
    VALID -->|通過| RESOLVE["artifact_ref 解析：本地 path/file:// 讀取；http(s) 需 http-media feature（預設 fail-closed → SOURCE_UNAVAILABLE）"]
    RESOLVE --> JOB["job accepted（emit document.ingest.accepted）"]
    JOB --> PARSE["parser 分流（markdown/pdf/docx/html）→ DocumentBlock 區塊化"]
    PARSE --> STORE["入 Artifact/Metadata/FTS/Vector → revision 物化"]
    STORE --> EMIT["emit document.index.rebuilt"]
    EMIT --> READY["job ready · committed（get_ingest_job 可查）"]
    READY --> END(["後續：search・extract_requirements・review"])
```

### 3.2 循序圖：需求抽取與 review

```mermaid
sequenceDiagram
    autonumber
    participant AG as Agent（MCP client）
    participant GW as Gateway（ukma-mcp）
    participant DI as document-intelligence service
    participant MS as MetadataStore
    participant OB as Outbox

    AG->>GW: document.extract_requirements（scope: document:analyze）
    GW->>DI: 抽取需求候選（RequirementCandidate・lifecycle=proposed）
    DI->>OB: emit document.extraction.proposed
    DI-->>AG: 候選清單
    AG->>GW: document.review_requirement（scope: document:review）
    GW->>DI: approve / reject
    DI->>MS: 更新 lifecycle_state
    DI->>OB: emit document.requirement.reviewed
    DI-->>AG: review 結果
```

### 3.3 補充流程

1. **watch**：`document.watch` 對 URL／本地來源註冊 watching；來源變動 emit `document.watch.stale`，重取後 `document.watch.refreshed`。
2. **追溯銜接**：需求候選（approved 後）與 traceability 域的 requirement endpoint 對接，供 `traceability.propose_link` 建链。
3. **架構文件**：`generate_architecture_doc` 讀 `ArchitectureFactsPort`（由 code 域事實供給）；未接線時回明確 refusal。

---

## 4. 資料模型

### 4.1 核心實體 ERD

```mermaid
erDiagram
    DOCUMENT_SOURCE ||--o{ DOCUMENT_BLOCK : "解析區塊"
    DOCUMENT_SOURCE ||--o{ REQUIREMENT_CANDIDATE : "抽取"
    DOCUMENT_SOURCE }o--|| ARTIFACT : "artifact_ref"

    DOCUMENT_SOURCE {
        string document_id PK
        string source_uri
        string media_type "markdown・pdf・docx・html"
        string content_hash "sha256"
        string revision
        string artifact_ref FK
        array tags
        map attrs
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
        string lifecycle_state "proposed・approved・rejected"
    }
    ARTIFACT {
        string artifact_ref PK
        bytes content
        string sha256
    }
```

### 4.2 關鍵模型規則

- **content_hash 指紋**：sha256；`compare_revisions`／`invalidate_revision` 以此為變動偵測基礎；變動 emit `document.revision.stale`。
- **區塊層級**：`DocumentBlock` 以 `parent_id`＋`level` 表達文件樹；heading level 為 u8（封閉上限）。
- **需求 lifecycle**：候選預設 `proposed`；只有 `document:review` scope 可 approve/reject；`document.extraction.proposed`／`document.requirement.reviewed` 事件如實廣播。

---

## 5. 介面與執行契約（Interface & Runtime Contract）

### 5.1 操作契約（29 操作）

**ingest 與生命週期**

| 操作                                               | Scope                             | 語意                                     |
| -------------------------------------------------- | --------------------------------- | ---------------------------------------- |
| `document.ingest`                                  | `document:index`                  | 提交 ingest job（idempotent）            |
| `document.reindex`                                 | `document:index`                  | 重建索引（非唯讀面操作）                 |
| `document.get_ingest_job`・`cancel_ingest_job`     | `document:read`／`document:index` | job 狀態                                 |
| `document.remove_source`                           | `document:index_admin`            | 移除來源                                 |
| `document.invalidate_revision`                     | `document:index_admin`            | 作廢 revision                            |
| `document.watch`・`unwatch`・`watch_list`          | `document:index`／`document:read` | URL／來源 watching                       |
| `document.set_tags`・`batch_set_tags`・`set_attrs` | `document:index`                  | metadata 更新（emit tags/attrs.updated） |

**解析與檢索**

| 操作                                                                                                                                 | Scope                               | 語意                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------- | ----------------------------------------------------- |
| `document.get_document`・`search`・`get_source_span`・`list_doc_sources`・`parse_preview`・`download`・`layers`・`compare_revisions` | `document:read`／`document:analyze` | 文件讀取、檢索、span、預覽                            |
| `document.describe_media`                                                                                                            | `document:index`                    | 媒體轉錄/VLM 描述（http-media feature；預設關時拒絕） |

**抽取與分析**

| 操作                                                                                                                                    | Scope              | 語意                                                                                                                           |
| --------------------------------------------------------------------------------------------------------------------------------------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------ |
| `document.extract_requirements`・`extract_relations`・`verify_consistency`・`generate_architecture_doc`・`design_gaps`・`verify_design` | `document:analyze` | 抽取／一致性／架構渲染（`design_gaps`／`verify_design` 屬 `PENDING_WID_OPS`：handler 落地前誠實回報 `CAPABILITY_UNAVAILABLE`） |
| `document.list_requirements`                                                                                                            | `document:read`    | 需求清單                                                                                                                       |
| `document.review_requirement`                                                                                                           | `document:review`  | approve/reject 候選                                                                                                            |

### 5.2 驗證鏈

沿用 gateway 統一驗證鏈（上位文件第 5 章）：schema 驗證 → scope 授權（5 個 document scopes・deny-by-default）→ precondition → idempotency（寫入操作）→ etag CAS → handler。

### 5.3 錯誤契約

適用碼：`INVALID_SCHEMA`・`FORBIDDEN`・`NOT_FOUND`・`ETAG_MISMATCH`・`IDEMPOTENCY_CONFLICT`・`RESOURCE_LIMIT`・`SOURCE_UNAVAILABLE`（http(s) fail-closed 等）・`CAPABILITY_UNAVAILABLE`（未接線 port／未開 feature／PENDING op）・`INTERNAL`。

### 5.4 事件契約（11 個封閉事件）

`document.ingest.accepted`・`document.ingest.cancelled`・`document.extraction.proposed`・`document.relation.proposed`・`document.requirement.reviewed`・`document.revision.stale`・`document.index.rebuilt`・`document.tags.updated`・`document.attrs.updated`・`document.watch.refreshed`・`document.watch.stale`。投遞：at-least-once・OutboxPort・封閉 payload schema（`contracts/events/<event_type>/`）。

### 5.5 版本與闸門

`api_major: 1`・`SCHEMA_CLOSED`；fixtures：`contracts/fixtures/v1/document.*`；`layers_contract` 測試鎖定分層契約；contract-check 锁定 counts 與投影。

---

## 6. 使用者介面（User Interface）

- **Web Studio**：文件浏览、ingest 表單（`artifact_ref` 對應本地路徑或 `file://`；裸 `Url` 會落入 fail-closed 路徑）、etag 編輯、revision diff、需求 review 表單。
- **CLI**：`ukma call document.<op> --args <json>`（逃逸閘）。
- **MCP**：29 tools 之 1:1 投影（agent 主表面）。
- **VS Code 擴充**：文件域在唯讀查詢面板的五域扇面中（28 op 白名單成員）。

---

## 7. 應用程式介面（Application Interface）

| 表面 | 進入點               | document 網域投影                                                                 |
| ---- | -------------------- | --------------------------------------------------------------------------------- |
| MCP  | `ukma --mcp`         | 29 tools                                                                          |
| HTTP | `apps/ukma-server`   | `POST /api/v1/document/<op>`；ingest job 進度走 SSE（`/api/v1/jobs/{id}/stream`） |
| CLI  | `ukma call`          | 逃逸閘                                                                            |
| SDK  | go/python/typescript | 與 registry 同步生成的 client                                                     |

不變量：所有表面共用 gateway 驗證鏈；`reindex` 雖看似讀取但明確排除在唯讀面之外（有寫入副作用）。

---

## 8. 元件與功能清單

### 8.1 模組（`crates/document-intelligence/src/`）

| 模組                                                             | 職責                                                                 |
| ---------------------------------------------------------------- | -------------------------------------------------------------------- |
| `domain.rs`                                                      | DocumentSource・DocumentBlock・RequirementCandidate・MediaProvenance |
| `parsers/{markdown,pdf,docx,html}.rs`                            | 4 種格式 parser                                                      |
| `file_source.rs`・`media_provider.rs`                            | artifact_ref 解析與媒體 provider（http(s) fail-closed）              |
| `media.rs`                                                       | 媒體描述/轉錄接線（http-media feature）                              |
| `service/ingest.rs`                                              | ingest job 工作流                                                    |
| `service/{requirements,relations}.rs`                            | 需求與關係抽取、review                                               |
| `service/architecture_doc.rs`                                    | 架構文件渲染（ArchitectureFactsPort・誠實拒絕）                      |
| `service/consistency.rs`                                         | verify_consistency・design_gaps・verify_design                       |
| `service/{sources,metadata,reindex,revisions,search,queries}.rs` | 來源／metadata／重索引／revision／檢索                               |
| `service/watches.rs`                                             | watch 生命週期                                                       |
| `service/untrusted_gate.rs`                                      | 不可信來源闸門                                                       |
| `service/inmemory_artifacts.rs`                                  | 測試／無 adapter 部署用 in-memory artifacts                          |

### 8.2 測試（`crates/document-intelligence/tests/`，11 檔）

`dapi_matrix`・`p4_markdown`・`p4_pdf_docx`・`html_golden`・`media`・`layers_contract`・`parity_matrix`・`reindex`・`requirements_lifecycle_e2e`・`untrusted_gate_ops`・`architecture_doc_ops`。

---

## 9. 目錄結構

```
crates/document-intelligence/
├── Cargo.toml            # lopdf・zip・quick-xml・mime_guess；ocr-tesseract/http-media features
├── src/
│   ├── lib.rs・domain.rs・file_source.rs・media.rs・media_provider.rs
│   ├── parsers/{markdown,pdf,docx,html}.rs
│   └── service/          # 17 個服務模組
└── tests/                # 11 個整合測試檔
```

---

## 10. 檔案與元件對照表

| 檔案／路徑                                                    | 說明                            |
| ------------------------------------------------------------- | ------------------------------- |
| `contracts/api/operation-registry.yaml`（`document.*` 29 條） | 操作契約权威                    |
| `contracts/api/scope-registry.yaml`（5 個 document scopes）   | scope 定义                      |
| `contracts/events/document.*/`                                | 11 個事件的 payload schema      |
| `contracts/fixtures/v1/document.<op>/`                        | fixtures（contract-check 闸門） |
| `crates/document-intelligence/src/parsers/`                   | 4 種 parser 實作                |
| `crates/document-intelligence/src/service/untrusted_gate.rs`  | 不可信來源闸門                  |
| `crates/indexing-engine/`                                     | ingest 狀態機（下游共用）       |
| `crates/ukma-mcp/src/`（ingest 8 adapters）                   | gateway 側 ingest 接線          |
| `apps/ukma-server/src/`（sse・stream）                        | job 進度串流表面                |

---

## 11. 網域專章：媒體來源與 fail-closed 契約

1. **本地來源是預設成功路徑**：`artifact_ref` = 檔案系統路徑或 `file://` URI；端到端驗證路徑為本地 `.md` 檔 → job accepted → `ready · committed`。
2. **http(s) fail-closed**：`http-media` feature（非預設）未啟用時，`FileDocumentSourcePort::read()` 對 `http(s)://` 直接拒絕（`SOURCE_UNAVAILABLE`），**不嘗試任何連線**——studio 的 ingest 表單把裸 `Url` 映射到 `artifact_ref`，這正是 E2E 觸發 fail-closed 路徑的方式。
3. **OCR 邊界**：PDF 僅文本層；`ocr-tesseract` feature 為本地 Tesseract adapter（M9-S15-T5），未啟用時扫描件如實回報無法解析。
4. **MediaProvenance**：媒體處理結果携带來源指紋（MediaProvenance），供追溯域引用。

---

## 附錄：權威與過時声明

- 本文件的數字為 2026-12-27 實測（operation registry `document.*` 29 條、scope registry 5 個 document scopes、event registry 11 個 document 事件）。契約成長時以 `contracts/` 為準並同步更新本文件。
- crate 描述字串中的「14 operations（DAPI-01..14）」為歷史版本指涉；現行權威是 operation registry 的 29 條 `document.*`。
- 上位系統規格為 `docs/UKMA_v0.2.0_Full_Spec.md`；通用契約（驗證鏈、錯誤集、事件投遞）不在本文件重複。
